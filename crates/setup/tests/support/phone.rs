use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use ed25519_dalek::SigningKey;
use mayoli_core::{DeviceId, VoiceLink};
use mayoli_host::models::Models;
use mayoli_host::{Cancel, Error};
use mayoli_modules::quiz::DIALOGUE_REPLIES;
use mayoli_modules::{Hex, Package, Part, pack, sign_notices};
use mayoli_setup::adult::{
    Adult, Catalog, Command, Engines, Platform, Reach, RobotView, State, join_as_host,
};
use mayoli_setup::{Installed, Network, StaticSecret, Status, Trouble};
use serde_json::json;
use tempfile::TempDir;

use crate::mind::{Mind, voice_models};

pub const QUIZ: &[u8] = include_bytes!("../../../../modules/bebes-animaux/quiz.mayoli");
pub const HOTSPOT_PASSWORD: &str = "provisoire";
const PATIENCE: Duration = Duration::from_secs(10);

pub type Result<T = (), E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

pub fn mayoli() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub trait House {
    fn key(&self) -> Hex;
    fn setup_address(&self) -> String;
    fn screen(&self) -> Option<String>;
}

#[derive(Default)]
pub struct Vault {
    pub hotspot: Mutex<String>,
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
        let joined = prefix == "Mayoli-" && password == *lock(&self.vault.hotspot);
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
        let vault = Vault {
            hotspot: Mutex::new(HOTSPOT_PASSWORD.to_owned()),
            ..Vault::default()
        };
        Self::open(Arc::new(vault), Arc::new(TempDir::new()?), None)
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

    pub fn pair(&self, house: &impl House, code: &str) -> Result {
        let pairing = self.ask(Command::Pair {
            address: Some(house.setup_address()),
            code: code.to_owned(),
            name: "Téléphone de Camille".to_owned(),
        });
        pairing.map(drop)
    }

    pub fn robot(
        &self,
        house: &impl House,
        expected: impl Fn(&RobotView) -> bool,
    ) -> Result<RobotView> {
        let key = house.key();
        let found = |state: &State| state.robots.iter().find(|r| r.key == key).cloned();
        let state = self.wait(|state| found(state).is_some_and(|robot| expected(&robot)))?;
        Ok(found(&state).ok_or(Trouble::Unreachable)?)
    }

    pub fn status(&self, house: &impl House, expected: impl Fn(&Status) -> bool) -> Result<Status> {
        let online = |robot: &RobotView| robot.reach == Reach::Online;
        let robot = self.robot(house, |robot| {
            online(robot) && robot.status.as_ref().is_some_and(&expected)
        })?;
        Ok(robot.status.ok_or(Trouble::Unreachable)?)
    }

    pub fn online(&self, house: &impl House) -> Result<Status> {
        self.status(house, |_| true)
    }

    pub fn installed(&self, house: &impl House, id: &str) -> Result<Installed> {
        let found = |status: &Status| status.games.iter().find(|game| game.id == id).cloned();
        let status = self.status(house, |status| found(status).is_some())?;
        Ok(found(&status).ok_or(Trouble::File)?)
    }

    pub fn prompts(&self) -> BTreeSet<String> {
        lock(&self.vault.prompts).drain(..).collect()
    }
}

pub fn set_wifi(house: &impl House, password: &str) -> Command {
    Command::SetWifi {
        robot: house.key(),
        ssid: "Maison".to_owned(),
        password: password.to_owned(),
    }
}

pub fn fingerprint(file: &[u8]) -> Result<Hex> {
    Ok(Hex(Package::verify(file)?.fingerprint()))
}

pub fn install(house: &impl House, file: &[u8]) -> Result<Command> {
    Ok(Command::Install {
        robot: house.key(),
        fingerprint: fingerprint(file)?,
    })
}

pub fn recall(revision: u32, file: Hex) -> Result<Vec<u8>> {
    recalls(revision, &[file])
}

pub fn recalls(revision: u32, files: &[Hex]) -> Result<Vec<u8>> {
    let recalls: Vec<_> = files
        .iter()
        .map(|file| json!({"fingerprint": file, "reason": "Consigne dangereuse"}))
        .collect();
    let list = json!({"revision": revision, "recalls": recalls, "incompatibilities": []});
    Ok(sign_notices(&mayoli(), &list.to_string())?)
}

pub fn authorize(phone: &Phone, house: &impl House, network: Network) -> Result<VoiceLink> {
    let status = phone.online(house)?;
    let host = match status.host {
        Some(host) => host,
        None => {
            let me = phone.robot(house, |robot| robot.me.is_some())?.me;
            let device = me.ok_or(Trouble::Access)?;
            let robot = house.key();
            phone.ask(Command::SelectHost { robot, device })?;
            device
        }
    };
    let revision = phone
        .status(house, |status| status.host.is_some())?
        .revision;
    let answer = phone.ask(Command::Authorize {
        robot: house.key(),
        host,
        network,
        revision,
    })?;
    assert_eq!(answer.trouble, None);
    Ok(VoiceLink {
        host: DeviceId(host),
        route: network.into(),
    })
}

pub fn invite(
    phone: &Phone,
    house: &impl House,
    secret: &StaticSecret,
    name: &'static str,
) -> Result<Status> {
    phone.ask(Command::InviteHost { robot: house.key() })?;
    let status = phone.status(house, |status| status.invitation.is_some())?;
    let code = status.invitation.ok_or(Trouble::Code)?.code;
    assert_eq!(house.screen(), None);
    let (address, secret) = (house.setup_address(), secret.clone());
    let host = thread::spawn(move || join_as_host(&address, &secret, &code, name));
    let status = phone.status(house, |status| status.candidate.is_some())?;
    let candidate = status.candidate.ok_or(Trouble::Outdated)?;
    assert_eq!(
        (candidate.name.as_str(), candidate.controller),
        (name, false)
    );
    let known = status.devices.len();
    phone.ask(Command::Approve {
        robot: house.key(),
        key: candidate.key,
    })?;
    let robot = host.join().map_err(|_| Trouble::Refused)??;
    assert_eq!(robot, house.key());
    phone.status(house, |status| {
        status.devices.len() > known || status.host.is_some()
    })
}

pub fn echo(version: u32, author: u8, computes: bool) -> Result<Vec<u8>> {
    let mut replies = vec![json!({"id": 30, "text": "Bonjour !"})];
    for id in DIALOGUE_REPLIES {
        replies.push(json!({"id": id.raw(), "text": "Annonce"}));
    }
    let manifest = json!({
        "contract": if computes { 2 } else { 1 },
        "id": "echo", "version": version, "title": "Écho", "author": "Camille",
        "changes": "Nouveaux mots", "minimum_age": 5, "language": "fr", "reading_required": false,
        "hardware": "Micro, haut-parleur, repère d’écoute et hôte local",
        "rules": "Répète le mot.",
        "capabilities": {"voice_input": "required", "voice_output": "required",
            "listening_indicator": "required", "head_motion": "voice"},
        "game": {"dialogue": {"words": ["bonjour"], "turns": [{"prompt": 30, "next": [null]}]}},
        "replies": replies
    });
    let program = wat::parse_str(include_str!("../../../modules/examples/tour.wat"))?;
    let key = SigningKey::from_bytes(&[author; 32]);
    Ok(pack(&key, &manifest.to_string(), |part| {
        Ok(match part {
            Part::Compute => program.clone(),
            Part::Reply(_) => vec![20; 40_000],
        })
    })?)
}
