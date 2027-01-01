use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

use mayoli_host::line::{self, Attendance, Contact, Games, POLL, Place, attend, lock};
use mayoli_host::link;
use mayoli_host::{Cancel, Error, Host, Judge, Transcriber};
use x25519_dalek::StaticSecret;

use super::state::Stage;
use super::{Message, Platform};
use crate::PORT;

type Ears = Box<dyn Transcriber + Send>;
pub type Engines = (Ears, Box<dyn Judge + Send>);

const LOADED: u64 = 1_500_000_000;
const RESERVE: u64 = 100_000_000;
const ERASURE: Duration = Duration::from_secs(20);

pub fn voice_place(address: &str) -> Place {
    let Some((name, setup)) = address.rsplit_once(':') else {
        return Place::Other(address.to_owned());
    };
    let port = setup.parse().unwrap_or(PORT);
    let port = port.saturating_sub(PORT - link::PORT);
    match name.parse::<IpAddr>() {
        Ok(ip) if ip.is_loopback() => Place::ThisComputer((ip, port).into()),
        _ => Place::Other(format!("{name}:{port}")),
    }
}

struct Mind {
    judge: Box<dyn Judge + Send>,
    _memory: Arc<()>,
}

impl Judge for Mind {
    fn choose(
        &mut self,
        instructions: &str,
        words: &str,
        choices: u8,
        cancel: &Cancel,
    ) -> Result<u8, Error> {
        self.judge.choose(instructions, words, choices, cancel)
    }
}

#[derive(Default)]
struct Room {
    open: bool,
    loading: Option<Arc<Cancel>>,
    memory: Weak<()>,
    visits: Vec<(Contact, Attendance)>,
}

pub(super) struct Erasure(Weak<()>);

impl Erasure {
    pub fn finish(&self) {
        let beats = ERASURE.as_millis() / POLL.as_millis();
        for _ in (0..beats).take_while(|_| self.0.strong_count() > 0) {
            thread::sleep(POLL);
        }
    }
}

pub(super) struct Desk {
    platform: Arc<dyn Platform>,
    models: PathBuf,
    secret: StaticSecret,
    outbox: Sender<Message>,
    service: Arc<line::Service<Ears, Mind>>,
    room: Mutex<Room>,
}

impl Desk {
    pub fn new(
        platform: Arc<dyn Platform>,
        models: PathBuf,
        secret: StaticSecret,
        outbox: Sender<Message>,
        games: Arc<dyn Games>,
    ) -> Self {
        Self {
            platform,
            models,
            secret,
            outbox,
            service: Arc::new(line::Service::new(games)),
            room: Mutex::default(),
        }
    }

    pub fn open(&self) {
        lock(&self.room).open = true;
    }

    pub fn close(&self) -> Erasure {
        let mut room = lock(&self.room);
        room.open = false;
        self.rest(&mut room);
        Erasure(room.memory.clone())
    }

    pub fn retry(&self) {
        let mut room = lock(&self.room);
        self.unload(&mut room, None);
    }

    pub fn run_out_of_memory(&self) {
        let mut room = lock(&self.room);
        if matches!(self.stage_in(&room), Stage::Loading | Stage::Ready) {
            self.unload(&mut room, Some(Error::OutOfMemory));
        }
    }

    pub fn stage(&self) -> Stage {
        self.stage_in(&lock(&self.room))
    }

    fn stage_in(&self, room: &Room) -> Stage {
        match self.service.engines() {
            None if room.loading.is_some() => Stage::Loading,
            None => Stage::Stored,
            Some(Ok(_)) => Stage::Ready,
            Some(Err(error)) => Stage::Failed(error.into()),
        }
    }

    fn unload(&self, room: &mut Room, trouble: Option<Error>) {
        room.visits.clear();
        if let Some(loading) = room.loading.take() {
            loading.interrupt();
        }
        self.service.replace(trouble.map(Err));
    }

    fn rest(&self, room: &mut Room) {
        if matches!(self.stage_in(room), Stage::Failed(_)) {
            room.visits.clear();
        } else {
            self.unload(room, None);
        }
    }

    pub fn serve(self: &Arc<Self>, contacts: Vec<Contact>) {
        let mut room = lock(&self.room);
        if contacts.is_empty() {
            return self.rest(&mut room);
        }
        if !room.open {
            return;
        }
        match self.stage_in(&room) {
            Stage::Stored => return self.load(&mut room),
            Stage::Loading | Stage::Ready if self.platform.free_memory() < RESERVE => {
                self.unload(&mut room, Some(Error::OutOfMemory));
            }
            Stage::Loading => return,
            _ => {}
        }
        room.visits.retain(|(known, _)| contacts.contains(known));
        for contact in contacts {
            if room.visits.iter().all(|(known, _)| *known != contact) {
                let (secret, service) = (self.secret.clone(), self.service.clone());
                let desk = self.clone();
                let visit = attend(contact.clone(), secret, service, move |health| {
                    if health == Err(Error::OutOfMemory) {
                        desk.run_out_of_memory();
                        drop(desk.outbox.send(Message::Voice));
                    }
                });
                room.visits.push((contact, visit));
            }
        }
    }

    fn load(self: &Arc<Self>, room: &mut Room) {
        let (loading, memory) = (Arc::new(Cancel::default()), Arc::new(()));
        let previous = std::mem::replace(&mut room.memory, Arc::downgrade(&memory));
        room.loading = Some(loading.clone());
        let desk = self.clone();
        thread::spawn(move || {
            while previous.strong_count() > 0 {
                thread::sleep(POLL);
            }
            let loaded = match desk.platform.free_memory() {
                ..LOADED => Err(Error::OutOfMemory),
                _ => desk.platform.engines(&desk.models, &loading),
            };
            let host = loaded.map(|(speech, judge)| {
                let mind = Mind {
                    judge,
                    _memory: memory,
                };
                Host::new(speech, mind)
            });
            let mut room = lock(&desk.room);
            if loading.check().is_ok() {
                room.loading = None;
                desk.service.replace(Some(host));
            }
            drop(room);
            drop(desk.outbox.send(Message::Voice));
        });
    }
}
