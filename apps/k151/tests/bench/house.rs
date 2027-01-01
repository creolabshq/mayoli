use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use mayoli_core::{
    CoreSnapshot, CriticalIncident, DrawStrategy, HeadMotion, ListeningIndicator, SpokenPrompt,
    TargetCapabilities, TurnStageKind,
};
use mayoli_k151::body::{Hardware, Mayoli};
use mayoli_k151::display::{Page, Place};
use mayoli_k151::gestures::Controls;
use mayoli_k151::vault::{ROOM, Vault, Wifi};
use mayoli_k151::{Board, FRAMES, Fault};
use mayoli_modules::Hex;
use mayoli_setup::robot::Profile;
use mayoli_setup::{Service, Trouble};
use tempfile::TempDir;
use zeroize::Zeroizing;

use crate::phone::{self, Phone, QUIZ, Result, lock, mayoli};

pub const WIFI_PASSWORD: &str = "wifi-de-la-maison";
pub const HEAD: Controls = Controls {
    head: true,
    screen: false,
};
pub const SCREEN: Controls = Controls {
    head: false,
    screen: true,
};
pub const BOTH: Controls = Controls {
    head: true,
    screen: true,
};
const STEP_MS: u64 = 10;
const PATIENCE: usize = 8_000;
const SPOKEN_FRAMES: usize = 40;

#[derive(Default)]
pub struct Room {
    pub touched: Controls,
    pub blind: bool,
    pub sign: Option<ListeningIndicator>,
    pub page: Option<Page>,
    pub dark: bool,
    pub hotspot: Option<(String, String)>,
    pub wifi: Option<Wifi>,
    pub stubborn_wifi: bool,
    pub home: Option<SocketAddr>,
    pub mic: bool,
    pub mic_setup_ms: u64,
    pub jammed_mic: bool,
    pub voice: usize,
    pub speaking: bool,
    pub long_speech: bool,
    pub said: Vec<Vec<u8>>,
    pub motion: Option<HeadMotion>,
    pub incidents: Vec<CriticalIncident>,
}

pub struct Toy {
    clock: Arc<AtomicU64>,
    room: Arc<Mutex<Room>>,
}

impl Board for Toy {
    fn now_ms(&self) -> u64 {
        self.clock.load(Ordering::Acquire)
    }

    fn controls(&mut self) -> Result<Controls, Fault> {
        let room = lock(&self.room);
        (!room.blind).then_some(room.touched).ok_or(Fault::Hardware)
    }

    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault> {
        let mut room = lock(&self.room);
        assert!(indicator != ListeningIndicator::MicOff || !room.mic);
        (room.sign, room.page) = (Some(indicator), None);
        Ok(())
    }

    fn play(&mut self, _: SpokenPrompt) -> Result<(), Fault> {
        Err(Fault::Protocol)
    }

    fn playback_finished(&mut self) -> Result<bool, Fault> {
        Ok(!lock(&self.room).long_speech)
    }

    fn prepare_mic(&mut self) -> Result<(), Fault> {
        let setup_ms = lock(&self.room).mic_setup_ms;
        self.clock.fetch_add(setup_ms, Ordering::AcqRel);
        Ok(())
    }

    fn open_mic(&mut self) -> Result<(), Fault> {
        let mut room = lock(&self.room);
        assert!(!room.speaking && room.sign != Some(ListeningIndicator::MicOff));
        room.mic = true;
        Ok(())
    }

    fn sample(&mut self) -> Result<Zeroizing<[i16; FRAMES]>, Fault> {
        let mut room = lock(&self.room);
        assert!(room.mic);
        let loud = room.voice > 0;
        room.voice = room.voice.saturating_sub(1);
        Ok(Zeroizing::new([if loud { 12_000 } else { 0 }; FRAMES]))
    }

    fn stop_audio(&mut self) -> Result<(), Fault> {
        let mut room = lock(&self.room);
        if room.mic && room.jammed_mic {
            return Err(Fault::Hardware);
        }
        (room.mic, room.speaking) = (false, false);
        Ok(())
    }

    fn revoke(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn alert_adult(&mut self, incident: CriticalIncident) {
        lock(&self.room).incidents.push(incident);
    }

    fn start_motion(&mut self, motion: HeadMotion) -> Result<(), Fault> {
        let mut room = lock(&self.room);
        assert!(!room.mic);
        room.motion = Some(motion);
        Ok(())
    }

    fn motion_finished(&mut self) -> Result<bool, Fault> {
        Ok(true)
    }

    fn disarm(&mut self) -> Result<(), Fault> {
        self.stop_audio()
    }
}

impl Hardware for Toy {
    fn rest(&mut self) {
        self.clock.fetch_add(STEP_MS, Ordering::AcqRel);
    }

    fn say(&mut self, clip: Vec<u8>) -> Result<(), Fault> {
        let mut room = lock(&self.room);
        assert!(!room.mic);
        if room.speaking {
            return Err(Fault::Hardware);
        }
        room.speaking = true;
        room.said.push(clip);
        Ok(())
    }

    fn show_page(&mut self, page: &Page) -> Result<(), Fault> {
        let mut room = lock(&self.room);
        assert!(!room.mic);
        if room.dark {
            return Err(Fault::Hardware);
        }
        (room.sign, room.page) = (Some(ListeningIndicator::MicOff), Some(page.clone()));
        Ok(())
    }

    fn release_head(&mut self) -> Result<(), Fault> {
        Ok(())
    }

    fn open_hotspot(&mut self, name: &str, password: &str) -> Result<(), Fault> {
        lock(&self.room).hotspot = Some((name.to_owned(), password.to_owned()));
        Ok(())
    }

    fn close_hotspot(&mut self) -> Result<(), Fault> {
        lock(&self.room).hotspot = None;
        Ok(())
    }

    fn join(&mut self, wifi: Option<&Wifi>) -> Result<(), Fault> {
        let mut room = lock(&self.room);
        if room.stubborn_wifi {
            return Err(Fault::Hardware);
        }
        room.wifi = wifi.cloned();
        Ok(())
    }

    fn address(&self) -> Option<String> {
        let room = lock(&self.room);
        let wifi = room.wifi.as_ref()?;
        (wifi.password == WIFI_PASSWORD).then_some(room.home?.to_string())
    }

    fn shelter<T: Send>(&self, work: impl FnOnce() -> io::Result<T> + Send) -> io::Result<T> {
        thread::scope(|scope| scope.spawn(work).join()).map_err(|_| ErrorKind::Other)?
    }
}

pub struct House {
    clock: Arc<AtomicU64>,
    room: Arc<Mutex<Room>>,
    folder: TempDir,
    fuel: u64,
    mayoli: Option<Mayoli<Toy>>,
    services: Option<[Service; 2]>,
    pub adults: SocketAddr,
    pub hosts: SocketAddr,
}

impl House {
    pub fn new() -> Result<Self> {
        Self::with_fuel(0)
    }

    pub fn with_fuel(fuel: u64) -> Result<Self> {
        let here = || TcpListener::bind((Ipv4Addr::LOCALHOST, 0));
        let doors = [here()?, here()?];
        let adults = doors[0].local_addr()?;
        let mut house = Self {
            clock: Arc::default(),
            room: Arc::default(),
            folder: TempDir::new()?,
            fuel,
            mayoli: None,
            services: None,
            adults,
            hosts: doors[1].local_addr()?,
        };
        house.room().home = Some(adults);
        house.mayoli = Some(house.wake()?);
        house.open(doors)?;
        Ok(house)
    }

    pub fn folder(&self) -> PathBuf {
        self.folder.path().join("vault")
    }

    pub fn switch_off(&mut self) {
        self.isolate();
        self.mayoli = None;
        *self.room() = Room {
            home: Some(self.adults),
            ..Room::default()
        };
        self.clock.store(0, Ordering::Release);
    }

    pub fn wake(&self) -> Result<Mayoli<Toy>, Trouble> {
        let toy = Toy {
            clock: self.clock.clone(),
            room: self.room.clone(),
        };
        let profile = Profile {
            capabilities: TargetCapabilities {
                requires_visible_window: false,
                head_motion: true,
                ..TargetCapabilities::desktop()
            },
            draw: DrawStrategy::CatalogOrder,
            file: QUIZ.len(),
            storage: ROOM + QUIZ.len(),
            fuel: self.fuel,
            mayoli_key: mayoli().verifying_key().to_bytes(),
        };
        let vault = Vault::open(self.folder()).map_err(|_| Trouble::Storage)?;
        Mayoli::wake(toy, vault, profile, QUIZ)
    }

    pub fn restart(&mut self) -> Result {
        self.switch_off();
        let doors = self.doors()?;
        self.mayoli = Some(self.wake()?);
        self.open(doors)
    }

    pub fn isolate(&mut self) {
        self.services = None;
    }

    pub fn return_home(&mut self) -> Result {
        let doors = self.doors()?;
        self.open(doors)
    }

    fn doors(&self) -> io::Result<[TcpListener; 2]> {
        Ok([
            TcpListener::bind(self.adults)?,
            TcpListener::bind(self.hosts)?,
        ])
    }

    fn open(&mut self, [adults, hosts]: [TcpListener; 2]) -> Result {
        self.services = Some(self.mayoli().receive(adults, hosts)?);
        Ok(())
    }

    pub fn mayoli(&self) -> &Mayoli<Toy> {
        self.mayoli.as_ref().expect("the robot is on")
    }

    pub fn room(&self) -> MutexGuard<'_, Room> {
        lock(&self.room)
    }

    pub fn now(&self) -> u64 {
        self.clock.load(Ordering::Acquire)
    }

    pub fn beat(&self) {
        self.clock.fetch_add(STEP_MS, Ordering::AcqRel);
        self.mayoli().beat();
    }

    pub fn jump_to(&self, now_ms: u64) {
        assert!(now_ms >= self.now());
        self.clock.store(now_ms, Ordering::Release);
        self.mayoli().beat();
    }

    pub fn until(&self, expected: impl Fn(&CoreSnapshot) -> bool) -> CoreSnapshot {
        self.until_house(|house| expected(&house.state()));
        self.state()
    }

    pub fn until_house(&self, expected: impl Fn(&Self) -> bool) {
        for _ in 0..PATIENCE {
            if expected(self) {
                return;
            }
            self.beat();
            thread::sleep(Duration::from_millis(1));
        }
        panic!("still {:?}", self.state());
    }

    pub fn meanwhile(&self, expected: impl Fn(&CoreSnapshot) -> bool) {
        let arrives = |_| {
            thread::sleep(Duration::from_millis(1));
            expected(&self.state())
        };
        assert!((0..PATIENCE).any(arrives), "still {:?}", self.state());
    }

    pub fn hold(&self, touched: Controls, milliseconds: u64) {
        let end = self.now() + milliseconds;
        self.room().touched = touched;
        while self.now() < end {
            self.beat();
        }
        self.room().touched = Controls::default();
        self.beat();
    }

    pub fn wave(&self) {
        self.hold(HEAD, 100);
    }

    pub fn speak(&self) {
        self.until(|state| state.stage == TurnStageKind::Listening);
        self.room().voice = SPOKEN_FRAMES;
    }

    pub fn state(&self) -> CoreSnapshot {
        let robot = self.mayoli().robot();
        let slot = robot.playing_slot().or_else(|| robot.next_slot());
        slot.expect("a game is installed").snapshot()
    }

    pub fn playing(&self) -> Option<(String, u32)> {
        let robot = self.mayoli().robot();
        let game = robot.playing_slot()?.active()?.manifest();
        robot.is_playing().then(|| (game.id.clone(), game.version))
    }

    pub fn code(&self) -> Result<String> {
        self.hold(BOTH, 300);
        Ok(phone::House::screen(self).ok_or(Trouble::Gesture)?)
    }

    pub fn place(&self) -> Option<Place> {
        match self.room().page.clone()? {
            Page::Code { place, .. } => place,
            _ => None,
        }
    }

    pub fn adopted() -> Result<(Self, Phone)> {
        let (house, phone) = (Self::new()?, Phone::new()?);
        house.adopt(&phone)?;
        Ok((house, phone))
    }

    pub fn adopt(&self, phone: &Phone) -> Result {
        phone.pair(self, &self.code()?)?;
        phone.online(self)?;
        let joined = phone.ask(phone::set_wifi(self, WIFI_PASSWORD))?;
        assert_eq!(joined.trouble, None);
        Ok(())
    }
}

impl Drop for House {
    fn drop(&mut self) {
        self.isolate();
    }
}

impl phone::House for House {
    fn key(&self) -> Hex {
        Hex(self.mayoli().robot().key().to_bytes())
    }

    fn setup_address(&self) -> String {
        self.adults.to_string()
    }

    fn screen(&self) -> Option<String> {
        match self.room().page.clone()? {
            Page::Code { code, .. } => Some(code),
            _ => None,
        }
    }
}
