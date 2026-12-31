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
use mayoli_host::{Cancel, Error, Host, Judge, Transcriber};
use mayoli_modules::{Hex, Package};
use x25519_dalek::StaticSecret;

use super::{Message, Platform, dial};
use crate::Trouble;
use crate::channel::{Line, Purpose};

type Ears = Box<dyn Transcriber + Send>;
pub type Engines = (Ears, Box<dyn Judge + Send>);
type Loaded = line::Engines<Ears, Mind>;
type Service = line::Service<Ears, Mind>;

const LOADED: u64 = 1_500_000_000;
const RESERVE: u64 = 100_000_000;
const ERASURE: Duration = Duration::from_secs(20);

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

#[derive(Clone)]
pub(super) struct Call {
    pub robot: Hex,
    pub addresses: Vec<String>,
    pub links: Vec<VoiceLink>,
    pub game: Option<Hex>,
}

impl Call {
    fn connect(&self, secret: &StaticSecret) -> Option<(Line, VoiceLink, HostLink)> {
        self.addresses.iter().find_map(|address| {
            let mut line = dial(address).ok()?;
            let ip = line.stream().local_addr().ok()?.ip();
            let route = match ip.is_loopback() {
                true => Route::Lan,
                false => route_of(ip)?,
            };
            let link = *self.links.iter().find(|link| link.route == route)?;
            line.announce(Purpose::Voice).ok()?;
            let host = greet(line.stream(), link, secret, &self.robot.0.into())?;
            Some((line, link, host))
        })
    }
}

struct Wire {
    open: AtomicBool,
    call: Mutex<Call>,
    held: Mutex<Option<(VoiceLink, TcpStream)>>,
}

impl Wire {
    fn hold(&self, link: VoiceLink, stream: &TcpStream) -> bool {
        let Ok(stream) = stream.try_clone() else {
            return false;
        };
        *lock(&self.held) = Some((link, stream));
        self.open.load(Ordering::Acquire) && lock(&self.call).links.contains(&link)
    }

    fn follow(&self, call: Call) {
        let links = call.links.clone();
        *lock(&self.call) = call;
        self.cut(|link| !links.contains(link));
    }

    fn close(&self) {
        self.open.store(false, Ordering::Release);
        self.cut(|_| true);
    }

    fn cut(&self, unwanted: impl Fn(&VoiceLink) -> bool) {
        if let Some((_, stream)) = lock(&self.held).take_if(|(link, _)| unwanted(link)) {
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
    game: Option<Hex>,
    wire: Arc<Wire>,
    service: Arc<Service>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.wire.close();
    }
}

impl Seat {
    fn take(call: Call, service: Service, desk: Arc<Desk>) -> Self {
        let seat = Self {
            robot: call.robot,
            game: call.game,
            wire: Arc::new(Wire {
                open: AtomicBool::new(true),
                call: Mutex::new(call),
                held: Mutex::default(),
            }),
            service: Arc::new(service),
        };
        let (wire, waiting) = (seat.wire.clone(), Arc::downgrade(&seat.service));
        thread::spawn(move || {
            while wire.open.load(Ordering::Acquire) {
                let call = lock(&wire.call).clone();
                if let Some((line, link, host_link)) = call.connect(&desk.secret) {
                    let service = waiting.upgrade();
                    if let Some(service) = service.filter(|_| wire.hold(link, line.stream())) {
                        let ended = host(line.stream(), host_link, &service, &wire.open);
                        if ended == Err(Error::OutOfMemory) {
                            desk.run_out_of_memory();
                            drop(desk.outbox.send(Message::Voice));
                        }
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
    engines: Option<Arc<Loaded>>,
    loading: Arc<Cancel>,
    memory: Weak<()>,
    seats: Vec<Seat>,
}

impl Room {
    fn clear(&mut self) {
        self.seats.clear();
        self.loading.interrupt();
        self.engines = None;
    }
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
        lock(&self.room).open = true;
    }

    pub fn close(&self) -> Erasure {
        let mut room = lock(&self.room);
        room.open = false;
        room.clear();
        Erasure(room.memory.clone())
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
        match (room.trouble, room.engines.as_deref().map(Loaded::get)) {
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
        game: impl Fn(Option<&Hex>) -> Option<Package<'static>>,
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
            Some(Err(_)) => {}
            _ if self.platform.free_memory() < RESERVE => {
                drop(room);
                return self.run_out_of_memory();
            }
            None => return,
            Some(Ok(_)) => {}
        }
        room.seats.retain(|seat| {
            let kept = |call: &Call| call.robot == seat.robot && call.game == seat.game;
            calls.iter().any(kept)
        });
        for call in calls {
            if let Some(seat) = room.seats.iter().find(|seat| seat.robot == call.robot) {
                seat.wire.follow(call);
            } else if let Some(game) = game(call.game.as_ref()) {
                let service = Service {
                    engines: engines.clone(),
                    game,
                };
                room.seats.push(Seat::take(call, service, self.clone()));
            }
        }
    }

    fn load(self: &Arc<Self>, room: &mut Room) {
        let (engines, memory) = (Arc::new(Loaded::new()), Arc::new(()));
        let loading = Arc::new(Cancel::default());
        let previous = std::mem::replace(&mut room.memory, Arc::downgrade(&memory));
        room.engines = Some(engines.clone());
        room.loading = loading.clone();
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
            drop(engines.set(host));
            drop(engines);
            drop(desk.outbox.send(Message::Voice));
        });
    }
}
