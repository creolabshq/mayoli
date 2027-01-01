use std::collections::BTreeSet;
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use mayoli_core::{Event, VoiceLink};
use mayoli_host::models::Models;
use mayoli_host::{Cancel, Error};
use mayoli_modules::Hex;
use mayoli_setup::adult::{
    Adult, Catalog, Command, Engines, Pairing, Platform, Reach, RobotView, State,
};
use mayoli_setup::{Installed, Service, Status, Trouble};
use tempfile::TempDir;

use crate::Result;
use crate::support::{Flash, Toy, VoiceDoor, WIFI_PASSWORD, lock, say};
use crate::voice::{Mind, voice_models};

pub const QUIZ: &[u8] = include_bytes!("../../../../modules/bebes-animaux/quiz.mayoli");
const PATIENCE: Duration = Duration::from_secs(10);

pub fn mayoli() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

pub struct Home {
    pub flash: Arc<Mutex<Flash>>,
    clock: Arc<AtomicU64>,
    pub toy: Toy,
    pub setup_wifi: Option<Service>,
    pub setup_address: SocketAddr,
    voice: Option<VoiceDoor>,
    pub lan: Option<Service>,
    lan_address: SocketAddr,
}

impl Home {
    pub fn new() -> Result<Self> {
        let (clock, flash) = (Arc::default(), Arc::<Mutex<Flash>>::default());
        let any = SocketAddr::from(([127, 0, 0, 1], 0));
        let lan = TcpListener::bind(any)?;
        let lan_address = lan.local_addr()?;
        let neighbours = || {
            let voice = TcpListener::bind(any).ok()?;
            let next = voice.local_addr().ok()?.port().checked_add(1)?;
            let setup = TcpListener::bind((any.ip(), next)).ok()?;
            Some((voice, setup))
        };
        let (voice, setup) = (0..50).find_map(|_| neighbours()).ok_or("ports")?;
        let toy = Toy::wake(
            Arc::clone(&clock),
            flash.clone(),
            lan_address,
            mayoli().verifying_key().to_bytes(),
        )?;
        Ok(Self {
            flash,
            clock,
            setup_address: setup.local_addr()?,
            setup_wifi: Some(Service::start(setup, toy.robot.clone())?),
            voice: Some(VoiceDoor::open(toy.robot.clone(), voice)?),
            lan: Some(Service::start(lan, toy.robot.clone())?),
            lan_address,
            toy,
        })
    }

    pub fn restart(&mut self) -> Result {
        self.switch_off();
        self.toy = Toy::wake(
            self.clock.clone(),
            self.flash.clone(),
            self.lan_address,
            mayoli().verifying_key().to_bytes(),
        )?;
        self.switch_on()
    }

    pub fn switch_off(&mut self) {
        self.setup_wifi = None;
        self.voice = None;
        self.lan = None;
    }

    pub fn switch_on(&mut self) -> Result {
        self.lan = Some(self.toy.listen(self.lan_address)?.0);
        Ok(())
    }

    pub fn open_setup_wifi(&self) -> Result<(Option<Service>, SocketAddr)> {
        let any = SocketAddr::from(([127, 0, 0, 1], 0));
        let (service, address) = self.toy.listen(any)?;
        Ok((Some(service), address))
    }

    pub fn key(&self) -> Hex {
        Hex(lock(&self.toy.robot).key().to_bytes())
    }

    pub fn later(&self, milliseconds: u64) {
        self.clock.fetch_add(milliseconds, Ordering::AcqRel);
    }

    pub fn gesture(&self) -> Result<String> {
        let mut robot = lock(&self.toy.robot);
        robot.pairing_gesture()?;
        Ok(robot.board().screen.clone().ok_or(Trouble::Gesture)?)
    }

    pub fn screen(&self) -> Option<String> {
        lock(&self.toy.robot).board().screen.clone()
    }

    pub fn event(&self, event: Event) -> Result {
        Ok(lock(&self.toy.robot).event(event)?)
    }

    pub fn play(&self, link: VoiceLink) -> Result {
        self.event(Event::HostReady(link))?;
        self.event(Event::WakeGesture)
    }

    pub fn say(&self, words: &str) -> Result {
        let samples = words.encode_utf16().map(|unit| unit as i16).collect();
        Ok(say(&mut lock(&self.toy.robot), samples)?)
    }

    pub fn joined_by(&self, phone: &Phone) -> Result {
        phone.pair(self, &self.gesture()?)?;
        phone.wait(|state| state.pairing == Some(Pairing::Joined(self.key())))?;
        phone.online(self).map(drop)
    }
}

#[derive(Default)]
pub struct Vault {
    pub saved: Mutex<Option<Vec<u8>>>,
    pub refuses: Mutex<bool>,
    pub prompts: Mutex<Vec<String>>,
    pub robot_wifi: Mutex<bool>,
    pub mind: Arc<Mind>,
    pub internet: Mutex<Vec<&'static [u8]>>,
    pub old: Mutex<bool>,
}

struct Handset {
    vault: Arc<Vault>,
    states: Sender<String>,
}

impl Platform for Handset {
    fn load(&self) -> Result<Option<Vec<u8>>, Trouble> {
        Ok(lock(&self.vault.saved).clone())
    }

    fn save(&self, settings: &[u8]) -> Result<(), Trouble> {
        *lock(&self.vault.saved) = Some(settings.to_vec());
        Ok(())
    }

    fn authenticate(&self, reason: &str) -> bool {
        lock(&self.vault.prompts).push(reason.to_owned());
        !*lock(&self.vault.refuses)
    }

    fn join_wifi(&self, prefix: &str, password: &str) -> bool {
        let joined = prefix == "Mayoli-" && password == "provisoire";
        *lock(&self.vault.robot_wifi) = joined;
        joined
    }

    fn leave_wifi(&self) {
        *lock(&self.vault.robot_wifi) = false;
    }

    fn changed(&self, state: &str) {
        drop(self.states.send(state.to_owned()));
    }

    fn runs_engines(&self) -> bool {
        !*lock(&self.vault.old)
    }

    fn free_memory(&self) -> u64 {
        lock(&self.vault.mind.free).unwrap_or(u64::MAX)
    }

    fn download(&self, url: &str, file: &Path) -> Result<(), Error> {
        let part = lock(&self.vault.internet).pop().ok_or(Error::Link)?;
        assert!(url.ends_with("voix.bin") || url.ends_with("jeu.bin"));
        let mut bytes = std::fs::read(file).unwrap_or_default();
        bytes.extend_from_slice(part);
        std::fs::write(file, bytes).map_err(|_| Error::Storage)
    }

    fn engines(&self, models: &Path, cancel: &Cancel) -> Result<Engines, Error> {
        for model in voice_models() {
            model.open(models)?;
        }
        self.vault.mind.engines(cancel)
    }
}

pub struct Phone {
    adult: Option<Adult>,
    states: Receiver<String>,
    pub vault: Arc<Vault>,
    folder: Arc<TempDir>,
    notices: Option<Arc<[u8]>>,
}

impl Phone {
    pub fn new() -> Result<Self> {
        Self::open(Arc::default(), Arc::new(TempDir::new()?), None)
    }

    pub fn update(mut self, notices: Vec<u8>) -> Result<Self> {
        self.notices = Some(notices.into());
        self.restart()
    }

    fn open(vault: Arc<Vault>, folder: Arc<TempDir>, notices: Option<Arc<[u8]>>) -> Result<Self> {
        let (sender, states) = channel();
        let handset = Handset {
            vault: vault.clone(),
            states: sender,
        };
        let catalog = Catalog {
            mayoli_key: mayoli().verifying_key().to_bytes(),
            game: QUIZ,
            notices: notices.clone(),
            models: Models {
                folder: folder.path().join("models"),
                needed: voice_models(),
            },
        };
        let adult = Adult::open(Arc::new(handset), catalog, folder.path().join("games"))?;
        Ok(Self {
            adult: Some(adult),
            states,
            vault,
            folder,
            notices,
        })
    }

    pub fn restart(mut self) -> Result<Self> {
        if let Some(adult) = self.adult.take() {
            adult.close();
        }
        Self::open(self.vault.clone(), self.folder.clone(), self.notices.take())
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<String> {
        let path = self.folder.path().join(name);
        std::fs::write(&path, bytes)?;
        Ok(path.to_string_lossy().into_owned())
    }

    fn adult(&self) -> Result<&Adult> {
        Ok(self.adult.as_ref().ok_or(Trouble::Launch)?)
    }

    fn adult_state(&self) -> String {
        self.adult.as_ref().map(Adult::state).unwrap_or_default()
    }

    pub fn state(&self) -> Result<State> {
        Ok(serde_json::from_str(&self.adult_state())?)
    }

    pub fn run_out_of_memory(&self) -> Result {
        Ok(self.adult()?.run_out_of_memory()?)
    }

    pub fn set_visible(&self, visible: bool) -> Result {
        Ok(self.adult()?.set_visible(visible)?)
    }

    pub fn wait(&self, expected: impl Fn(&State) -> bool) -> Result<State> {
        self.follow(self.state()?, expected)
    }

    fn follow(&self, mut state: State, expected: impl Fn(&State) -> bool) -> Result<State> {
        while !expected(&state) {
            let next = self.states.recv_timeout(PATIENCE);
            state =
                serde_json::from_str(&next.map_err(|_| format!("still {}", self.adult_state()))?)?;
        }
        Ok(state)
    }

    pub fn send(&self, command: Command) -> Result {
        Ok(self.adult()?.send(command)?)
    }

    pub fn ask(&self, command: Command) -> Result<State> {
        while self.states.try_recv().is_ok() {}
        let before = self.state()?;
        self.send(command)?;
        let working = self.follow(before, |state| state.busy)?;
        self.follow(working, |state| !state.busy)
    }

    pub fn pair(&self, home: &Home, code: &str) -> Result {
        let pairing = self.ask(Command::Pair {
            address: Some(home.setup_address.to_string()),
            code: code.to_owned(),
            name: "Téléphone de Camille".to_owned(),
        });
        pairing.map(drop)
    }

    pub fn robot(&self, home: &Home, expected: impl Fn(&RobotView) -> bool) -> Result<RobotView> {
        let key = home.key();
        let found = |state: &State| state.robots.iter().find(|r| r.key == key).cloned();
        let state = self.wait(|state| found(state).is_some_and(|robot| expected(&robot)))?;
        Ok(found(&state).ok_or(Trouble::Unreachable)?)
    }

    pub fn status(&self, home: &Home, expected: impl Fn(&Status) -> bool) -> Result<Status> {
        let online = |robot: &RobotView| robot.reach == Reach::Online;
        let robot = self.robot(home, |robot| {
            online(robot) && robot.status.as_ref().is_some_and(&expected)
        })?;
        Ok(robot.status.ok_or(Trouble::Unreachable)?)
    }

    pub fn online(&self, home: &Home) -> Result<Status> {
        self.status(home, |_| true)
    }

    pub fn installed(&self, home: &Home, id: &str) -> Result<Installed> {
        let found = |status: &Status| status.games.iter().find(|game| game.id == id).cloned();
        let status = self.status(home, |status| found(status).is_some())?;
        Ok(found(&status).ok_or(Trouble::File)?)
    }

    pub fn prompts(&self) -> BTreeSet<String> {
        lock(&self.vault.prompts).drain(..).collect()
    }
}

pub fn set_wifi(home: &Home, password: &str) -> Command {
    Command::SetWifi {
        robot: home.key(),
        ssid: "Maison".to_owned(),
        password: password.to_owned(),
    }
}

pub fn home_wifi(home: &Home) -> Command {
    set_wifi(home, WIFI_PASSWORD)
}
