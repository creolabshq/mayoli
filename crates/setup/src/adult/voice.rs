use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

use mayoli_core::{Route, VoiceLink};
use mayoli_host::line::{self, POLL, RETRY, greet, hang_up, host, lock, route_of};
use mayoli_host::link::HostLink;
use mayoli_host::{Error, Host, Judge, Transcriber};
use mayoli_modules::{Hex, Package};
use x25519_dalek::StaticSecret;

use super::{Message, Platform, dial};
use crate::Trouble;
use crate::channel::{Line, Purpose};

type Ears = Box<dyn Transcriber + Send>;
type Mind = Box<dyn Judge + Send>;
pub type VoiceHost = Host<Ears, Mind>;
type Engines = line::Engines<Ears, Mind>;
type Service = line::Service<Ears, Mind>;

const LOADED: u64 = 1_500_000_000;
const RESERVE: u64 = 100_000_000;
const ERASURE: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub(super) struct Call {
    pub robot: Hex,
    pub addresses: Vec<String>,
    pub links: Vec<VoiceLink>,
    pub game: Hex,
}

impl Call {
    fn connect(&self, secret: &StaticSecret) -> Option<(Line, HostLink)> {
        self.addresses.iter().find_map(|address| {
            let mut line = dial(address).ok()?;
            let ip = line.stream().local_addr().ok()?.ip();
            let route = match ip.is_loopback() {
                true => Route::Lan,
                false => route_of(ip)?,
            };
            let link = *self.links.iter().find(|link| link.route == route)?;
            line.announce(Purpose::Voice).ok()?;
            let link = greet(line.stream(), link, secret, &self.robot.0.into())?;
            Some((line, link))
        })
    }
}

struct Wire {
    open: AtomicBool,
    stream: Mutex<Option<TcpStream>>,
}

impl Wire {
    fn hold(&self, stream: &TcpStream) -> bool {
        let mut held = lock(&self.stream);
        *held = stream.try_clone().ok();
        held.is_some() && self.open.load(Ordering::Acquire)
    }

    fn cut(&self) {
        self.open.store(false, Ordering::Release);
        if let Some(stream) = lock(&self.stream).take() {
            hang_up(&stream);
        }
    }

    fn rest(&self) {
        for _ in 0..RETRY.as_millis() / POLL.as_millis() {
            if self.open.load(Ordering::Acquire) {
                thread::sleep(POLL);
            }
        }
    }
}

struct Seat {
    robot: Hex,
    call: Arc<Mutex<Call>>,
    game: Hex,
    wire: Arc<Wire>,
    service: Arc<Service>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.wire.cut();
    }
}

impl Seat {
    fn take(call: Call, service: Service, secret: StaticSecret) -> Self {
        let seat = Self {
            robot: call.robot,
            game: call.game,
            call: Arc::new(Mutex::new(call)),
            wire: Arc::new(Wire {
                open: AtomicBool::new(true),
                stream: Mutex::default(),
            }),
            service: Arc::new(service),
        };
        let (call, wire) = (seat.call.clone(), seat.wire.clone());
        let waiting = Arc::downgrade(&seat.service);
        thread::spawn(move || {
            while wire.open.load(Ordering::Acquire) {
                let current = lock(&call).clone();
                if let Some((line, link)) = current.connect(&secret) {
                    if let Some(service) = waiting.upgrade().filter(|_| wire.hold(line.stream())) {
                        host(line.stream(), link, &service, &wire.open);
                    }
                }
                wire.rest();
            }
        });
        seat
    }
}

#[derive(Default)]
struct Room {
    open: bool,
    trouble: Option<Trouble>,
    engines: Option<Arc<Engines>>,
    last: Weak<Engines>,
    seats: Vec<Seat>,
}

impl Room {
    fn clear(&mut self) {
        self.seats.clear();
        self.engines = None;
    }
}

pub(super) struct Erasure(Weak<Engines>);

impl Erasure {
    pub fn finish(&self) {
        let beats = ERASURE.as_millis() / POLL.as_millis();
        for _ in (0..beats).take_while(|_| self.0.strong_count() > 0) {
            thread::sleep(POLL);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Readiness {
    Idle,
    Loading,
    Ready,
    Failed(Trouble),
}

pub(super) struct Desk {
    pub platform: Arc<dyn Platform>,
    pub models: PathBuf,
    pub secret: StaticSecret,
    pub outbox: Sender<Message>,
    room: Mutex<Room>,
}

impl Desk {
    pub fn new(
        platform: Arc<dyn Platform>,
        models: PathBuf,
        secret: StaticSecret,
        outbox: Sender<Message>,
    ) -> Self {
        Self {
            platform,
            models,
            secret,
            outbox,
            room: Mutex::default(),
        }
    }

    pub fn open(&self) {
        let mut room = lock(&self.room);
        room.open = true;
        room.trouble = None;
    }

    pub fn close(&self) -> Erasure {
        let mut room = lock(&self.room);
        room.open = false;
        room.clear();
        Erasure(room.last.clone())
    }

    pub fn retry(&self) {
        let mut room = lock(&self.room);
        room.clear();
        room.trouble = None;
    }

    pub fn run_out_of_memory(&self) {
        let mut room = lock(&self.room);
        if room.engines.is_some() {
            room.clear();
            room.trouble = Some(Trouble::Memory);
        }
    }

    pub fn has_failed(&self) -> bool {
        matches!(self.readiness(), Readiness::Failed(_))
    }

    pub fn readiness(&self) -> Readiness {
        let room = lock(&self.room);
        match (room.trouble, room.engines.as_deref().map(Engines::get)) {
            (Some(trouble), _) => Readiness::Failed(trouble),
            (None, None) => Readiness::Idle,
            (None, Some(None)) => Readiness::Loading,
            (None, Some(Some(Ok(_)))) => Readiness::Ready,
            (None, Some(Some(Err(error)))) => Readiness::Failed((*error).into()),
        }
    }

    pub fn serve(
        self: &Arc<Self>,
        calls: Vec<Call>,
        game: impl Fn(&Hex) -> Option<Package<'static>>,
    ) {
        let mut room = lock(&self.room);
        if calls.is_empty() {
            return room.clear();
        }
        if !room.open || room.trouble.is_some() {
            return;
        }
        let Some(engines) = room.engines.clone() else {
            return self.load(&mut room);
        };
        match engines.get() {
            None => return,
            Some(Ok(_)) if self.platform.free_memory() < RESERVE => {
                drop(room);
                return self.run_out_of_memory();
            }
            Some(_) => {}
        }
        room.seats.retain(|seat| {
            let kept = |call: &Call| call.robot == seat.robot && call.game == seat.game;
            calls.iter().any(kept)
        });
        for call in calls {
            if let Some(seat) = room.seats.iter().find(|seat| seat.robot == call.robot) {
                *lock(&seat.call) = call;
            } else if let Some(game) = game(&call.game) {
                let service = Service {
                    engines: engines.clone(),
                    game,
                };
                room.seats
                    .push(Seat::take(call, service, self.secret.clone()));
            }
        }
    }

    fn load(self: &Arc<Self>, room: &mut Room) {
        let engines = Arc::new(Engines::new());
        let previous = std::mem::replace(&mut room.last, Arc::downgrade(&engines));
        room.engines = Some(engines.clone());
        let desk = self.clone();
        thread::spawn(move || {
            while previous.strong_count() > 0 {
                thread::sleep(POLL);
            }
            if Arc::strong_count(&engines) == 1 {
                return;
            }
            let loaded = match desk.platform.free_memory() {
                ..LOADED => Err(Error::OutOfMemory),
                _ => desk.platform.engines(&desk.models),
            };
            drop(engines.set(loaded));
            drop(engines);
            drop(desk.outbox.send(Message::Voice));
        });
    }
}
