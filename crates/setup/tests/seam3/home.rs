use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mayoli_core::{Event, VoiceLink};
use mayoli_modules::Hex;
use mayoli_setup::adult::{Command, Pairing};
use mayoli_setup::{Service, Trouble};

use crate::phone::{House, Phone, Result, mayoli, set_wifi};
use crate::support::{Flash, Toy, VoiceDoor, WIFI_PASSWORD, lock, say};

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

    pub fn later(&self, milliseconds: u64) {
        self.clock.fetch_add(milliseconds, Ordering::AcqRel);
    }

    pub fn gesture(&self) -> Result<String> {
        let mut robot = lock(&self.toy.robot);
        robot.pairing_gesture()?;
        Ok(robot.board().screen.clone().ok_or(Trouble::Gesture)?)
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

impl House for Home {
    fn key(&self) -> Hex {
        Hex(lock(&self.toy.robot).key().to_bytes())
    }

    fn setup_address(&self) -> String {
        self.setup_address.to_string()
    }

    fn screen(&self) -> Option<String> {
        lock(&self.toy.robot).board().screen.clone()
    }
}

pub fn home_wifi(home: &Home) -> Command {
    set_wifi(home, WIFI_PASSWORD)
}
