use std::cell::OnceCell;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use mayoli_core::{Action, DeviceId, HostProposal, Route, VoiceLink};
use mayoli_modules::{Hex, Package};

use crate::link::{
    Capture, FRAME, HELLO, HostLink, PORT, PRESENCE_LIMIT, PublicKey, StaticSecret, TRANSFER_LIMIT,
    TargetLink, announce, deadlines,
};
use crate::{Cancel, Error, Game, Host, Judge, Module, Transcriber};

pub const HEARTBEAT: Duration = Duration::from_secs(2);
pub const RETRY: Duration = Duration::from_secs(1);
pub const POLL: Duration = Duration::from_millis(50);

pub fn route_of(ip: IpAddr) -> Option<Route> {
    let IpAddr::V4(ip) = ip.to_canonical() else {
        return None;
    };
    match ip.octets() {
        [100, 64..=127, ..] => Some(Route::Tailscale),
        _ if ip.is_private() || ip.is_link_local() => Some(Route::Lan),
        _ => None,
    }
}

pub fn hang_up(stream: &TcpStream) {
    drop(stream.shutdown(Shutdown::Both));
}

pub fn timed_out(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn resolve(address: &str, port: u16) -> io::Result<impl Iterator<Item = SocketAddr> + use<>> {
    if address.contains(':') {
        address.to_socket_addrs()
    } else {
        (address, port).to_socket_addrs()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    ThisComputer(SocketAddr),
    Other(String),
}

impl Place {
    fn dial(&self, accepted: impl Fn(Route) -> bool) -> impl Iterator<Item = TcpStream> {
        let addresses = match self {
            Self::ThisComputer(address) => vec![*address],
            Self::Other(address) => resolve(address, PORT)
                .into_iter()
                .flatten()
                .filter(|address| route_of(address.ip()).is_some_and(&accepted))
                .collect(),
        };
        addresses
            .into_iter()
            .filter_map(|address| TcpStream::connect_timeout(&address, TRANSFER_LIMIT).ok())
    }

    pub fn connect(&self, route: Route) -> Option<TcpStream> {
        self.dial(|other| other == route).next()
    }

    fn reach(&self, route: Route) -> Option<TcpStream> {
        let stream = self.dial(|_| true).find(|stream| match self {
            Self::ThisComputer(_) => true,
            Self::Other(_) => stream
                .local_addr()
                .is_ok_and(|address| route_of(address.ip()) == Some(route)),
        })?;
        deadlines(&stream, TRANSFER_LIMIT).ok()?;
        announce(&stream, route).ok()?;
        Some(stream)
    }
}

pub trait Games: Send + Sync {
    fn find(&self, game: &[u8; 32]) -> Option<Arc<Package<'static>>>;
}

type Engines<S, J> = Result<Arc<Host<S, J>>, Error>;

pub struct Service<S, J> {
    engines: Mutex<Option<Engines<S, J>>>,
    games: Arc<dyn Games>,
}

impl<S, J> Service<S, J> {
    pub fn new(games: Arc<dyn Games>) -> Self {
        Self {
            engines: Mutex::new(None),
            games,
        }
    }

    pub fn load(&self, load: impl FnOnce() -> Result<Host<S, J>, Error>) -> Result<(), Error> {
        self.replace(None);
        let engines = load();
        let health = engines.as_ref().map(drop).map_err(|error| *error);
        self.replace(Some(engines));
        health
    }

    pub fn replace(&self, engines: Option<Result<Host<S, J>, Error>>) {
        *lock(&self.engines) = engines.map(|engines| engines.map(Arc::new));
    }

    pub fn engines(&self) -> Option<Engines<S, J>> {
        lock(&self.engines).clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub robot: Hex,
    pub places: Vec<Place>,
    pub routes: Vec<Route>,
}

pub struct Attendance {
    open: Arc<AtomicBool>,
    visit: Arc<Mutex<Option<Arc<TcpStream>>>>,
}

impl Drop for Attendance {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
        if let Some(stream) = lock(&self.visit).take() {
            hang_up(&stream);
        }
    }
}

pub fn attend<S, J>(
    contact: Contact,
    secret: StaticSecret,
    service: Arc<Service<S, J>>,
    health: impl Fn(Result<(), Error>) + Send + 'static,
) -> Attendance
where
    S: Transcriber + Send + 'static,
    J: Judge + Send + 'static,
{
    let attendance = Attendance {
        open: Arc::new(AtomicBool::new(true)),
        visit: Arc::default(),
    };
    let (open, visit) = (attendance.open.clone(), attendance.visit.clone());
    thread::spawn(move || {
        let robot = contact.robot.0.into();
        while open.load(Ordering::Acquire) {
            let met = contact.routes.iter().find_map(|&route| {
                let link = VoiceLink {
                    host: DeviceId(0),
                    route,
                };
                contact.places.iter().find_map(|place| {
                    let stream = Arc::new(place.reach(route)?);
                    *lock(&visit) = Some(stream.clone());
                    let link = greet(&stream, link, &secret, &robot)?;
                    Some((stream, link))
                })
            });
            health(met.as_ref().map(drop).ok_or(Error::Link));
            let ended = met.map(|(stream, link)| host(&stream, link, &service, &open));
            *lock(&visit) = None;
            match ended {
                Some(Ok(Visit::Game)) => continue,
                Some(Err(error)) => health(Err(error)),
                Some(Ok(Visit::Presence)) | None => {}
            }
            thread::sleep(RETRY);
        }
    });
    attendance
}

pub fn greet(
    mut stream: &TcpStream,
    link: VoiceLink,
    secret: &StaticSecret,
    target: &PublicKey,
) -> Option<HostLink> {
    stream.set_nonblocking(false).ok()?;
    deadlines(stream, TRANSFER_LIMIT).ok()?;
    let here = stream.local_addr().ok()?;
    let (waiting, hello) = HostLink::initiate(secret, target, link, here).ok()?;
    stream.write_all(&hello).ok()?;
    let mut answer = [0; 80];
    stream.read_exact(&mut answer).ok()?;
    let (link, confirmation) = waiting.finish(&answer).ok()?;
    stream.write_all(&confirmation).ok()?;
    Some(link)
}

pub fn accept(
    mut stream: &TcpStream,
    secret: &StaticSecret,
    host: &PublicKey,
    link: VoiceLink,
    game: [u8; 32],
) -> io::Result<Result<TargetLink, Error>> {
    deadlines(stream, PRESENCE_LIMIT)?;
    let there = stream.peer_addr()?;
    let mut hello = [0; HELLO];
    stream.read_exact(&mut hello)?;
    let (waiting, answer) = match TargetLink::accept(secret, host, link, there, game, &hello) {
        Ok(accepted) => accepted,
        Err(error) => return Ok(Err(error)),
    };
    stream.write_all(&answer)?;
    let mut confirmation = [0; 16];
    stream.read_exact(&mut confirmation)?;
    Ok(waiting.finish(&confirmation))
}

fn send(
    stream: &TcpStream,
    link: &Mutex<HostLink>,
    encrypt: impl FnOnce(&mut HostLink) -> Result<[u8; FRAME], Error>,
) -> Result<(), Error> {
    let mut link = lock(link);
    let frame = encrypt(&mut link)?;
    (&*stream).write_all(&frame).map_err(|_| Error::Link)
}

struct Turn {
    capture: Capture,
    cancel: Arc<Cancel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visit {
    Presence,
    Game,
}

pub fn host<S: Transcriber + Send, J: Judge + Send>(
    stream: &TcpStream,
    link: HostLink,
    service: &Service<S, J>,
    open: &AtomicBool,
) -> Result<Visit, Error> {
    let game = link.game();
    let link = Mutex::new(link);
    let package = OnceLock::new();
    let playing = AtomicBool::new(false);
    let deciding = AtomicBool::new(false);
    thread::scope(|scope| {
        let (turns, inbox) = channel();
        let (package, playing, deciding, link) = (&package, &playing, &deciding, &link);
        let decisions = scope.spawn(move || {
            let ended = decide_turns(stream, link, service, package, playing, deciding, inbox);
            if ended.is_err() {
                hang_up(stream);
            }
            ended
        });
        let mut cancel = Arc::new(Cancel::default());
        while open.load(Ordering::Acquire) {
            if package.get().is_none() {
                if let Some(found) = service.games.find(&game) {
                    package.get_or_init(|| found);
                }
            }
            let presence = match service.engines() {
                _ if package.get().is_none() => Some(Err(Error::Game)),
                Some(Ok(engines)) if !playing.load(Ordering::Acquire) => {
                    Some(take_over(&engines).map(drop))
                }
                Some(Ok(_)) => Some(Ok(())),
                Some(Err(error)) => Some(Err(error)),
                None => None,
            };
            if let Some(presence) = presence {
                if send(stream, link, |link| link.presence(presence)).is_err() {
                    break;
                }
            }
            if stream.set_read_timeout(Some(HEARTBEAT)).is_err() {
                break;
            }
            match stream.peek(&mut [0]) {
                Ok(1..) if !deciding.swap(true, Ordering::AcqRel) => {}
                Err(error) if timed_out(&error) => continue,
                _ => break,
            }
            if stream.set_read_timeout(Some(TRANSFER_LIMIT)).is_err() {
                break;
            }
            let Ok(capture) = lock(link).receive(stream) else {
                break;
            };
            cancel = Arc::new(Cancel::default());
            let turn = Turn {
                capture,
                cancel: cancel.clone(),
            };
            if turns.send(turn).is_err() {
                break;
            }
        }
        cancel.interrupt();
        hang_up(stream);
        drop(turns);
        match decisions.join() {
            Ok(Err(Error::OutOfMemory)) => Err(Error::OutOfMemory),
            _ if playing.load(Ordering::Acquire) => Ok(Visit::Game),
            _ => Ok(Visit::Presence),
        }
    })
}

fn decide_turns<S: Transcriber, J: Judge>(
    stream: &TcpStream,
    link: &Mutex<HostLink>,
    service: &Service<S, J>,
    package: &OnceLock<Arc<Package<'_>>>,
    playing: &AtomicBool,
    deciding: &AtomicBool,
    turns: Receiver<Turn>,
) -> Result<(), Error> {
    let held = OnceCell::new();
    let mut game = None;
    for mut turn in turns {
        let package = package.get().ok_or(Error::Game)?;
        if game.is_none() {
            let engines = service.engines().unwrap_or(Err(Error::Engine));
            match engines.and_then(|engines| take_over(held.get_or_init(|| engines))) {
                Ok(started) => {
                    playing.store(true, Ordering::Release);
                    game = Some(started);
                }
                Err(error) => {
                    deciding.store(false, Ordering::Release);
                    send(stream, link, |link| link.presence(Err(error)))?;
                    continue;
                }
            }
        }
        let game = game.as_mut().ok_or(Error::Engine)?;
        let decision = decide(game, package, &mut turn).map_err(|error| match error {
            Error::Engine => Error::Malformed,
            error => error,
        });
        deciding.store(false, Ordering::Release);
        let sent = send(stream, link, |link| {
            link.reply(turn.capture.action, decision)
        });
        if decision == Err(Error::OutOfMemory) {
            return Err(Error::OutOfMemory);
        }
        sent?;
    }
    Ok(())
}

fn take_over<S, J>(engines: &Host<S, J>) -> Result<Game<'_, S, J>, Error> {
    for _ in 0..10 {
        match engines.start() {
            Err(Error::Busy) => thread::sleep(POLL),
            started => return started,
        }
    }
    engines.start()
}

fn decide<S: Transcriber, J: Judge>(
    game: &mut Game<'_, S, J>,
    package: &Package<'_>,
    turn: &mut Turn,
) -> Result<HostProposal, Error> {
    let action = turn.capture.action;
    match action {
        Action::RequestHostTurn(request) => {
            let module = Module::from_package(package, request.context, &turn.capture.computed)?;
            game.turn(request, &module, turn.capture.input(), &turn.cancel)
        }
        _ => game.pause_command(action, turn.capture.input(), &turn.cancel),
    }
}
