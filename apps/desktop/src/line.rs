use std::cell::OnceCell;
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mayoli_core::{
    Action, CriticalIncident, Event, HostProposal, LinkFailure, Route, TargetCapabilities,
    VoiceLink,
};
pub use mayoli_host::link::PORT;
use mayoli_host::link::{
    Capture, DECISION_LIMIT, FRAME, HostLink, PRESENCE_LIMIT, PublicKey, Recording, StaticSecret,
    TRANSFER_LIMIT, TargetLink, announce, deadlines,
};
use mayoli_host::{Cancel, Error, Game, Host, Judge, Module, Transcriber};
use mayoli_modules::{Hex, Package};

use crate::library::Library;
use crate::target::{Input, remote};

const HEARTBEAT: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(50);
const CALLERS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Unreachable,
    Stranger,
    Host(Error),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable => f.write_str("L’hôte ne répond pas"),
            Self::Stranger => f.write_str("L’identité de l’hôte ne correspond pas"),
            Self::Host(error) => error.fmt(f),
        }
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    ThisComputer(SocketAddr),
    Other(String),
}

impl Place {
    fn dial(&self, accepted: impl Fn(Route) -> bool) -> impl Iterator<Item = TcpStream> {
        let addresses = match self {
            Self::ThisComputer(address) => vec![*address],
            Self::Other(name) => (name.as_str(), PORT)
                .to_socket_addrs()
                .into_iter()
                .flatten()
                .filter(|address| route_of(address.ip()).is_some_and(&accepted))
                .collect(),
        };
        addresses
            .into_iter()
            .filter_map(|address| TcpStream::connect_timeout(&address, TRANSFER_LIMIT).ok())
    }

    fn connect(&self, route: Route) -> Option<TcpStream> {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub robot: Hex,
    pub places: Vec<Place>,
    pub routes: Vec<Route>,
}

#[derive(Clone)]
pub struct Dial {
    pub place: Place,
    pub link: VoiceLink,
    pub secret: StaticSecret,
    pub host: PublicKey,
}

fn hang_up(stream: &TcpStream) {
    drop(stream.shutdown(Shutdown::Both));
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Dial {
    pub fn rehearse(&self, package: &Package<'_>) -> Result<(), Trouble> {
        let connection = self.connect(package.fingerprint())?;
        let result = connection.rehearse(self.link, package);
        hang_up(&connection.stream);
        result
    }

    fn connect(&self, game: [u8; 32]) -> Result<Connection, Trouble> {
        let unreachable = |_| Trouble::Unreachable;
        let stranger = |_| Trouble::Stranger;
        let stream = self
            .place
            .connect(self.link.route)
            .ok_or(Trouble::Unreachable)?;
        deadlines(&stream, PRESENCE_LIMIT).map_err(unreachable)?;
        let mut hello = [0; 48];
        (&stream).read_exact(&mut hello).map_err(unreachable)?;
        let (waiting, answer) =
            TargetLink::accept(&self.secret, &self.host, self.link, game, &hello)
                .map_err(stranger)?;
        (&stream).write_all(&answer).map_err(unreachable)?;
        let mut confirmation = [0; 16];
        (&stream)
            .read_exact(&mut confirmation)
            .map_err(unreachable)?;
        let link = waiting.finish(&confirmation).map_err(stranger)?;
        Ok(Connection {
            stream: Arc::new(stream),
            link: Arc::new(Mutex::new(link)),
            confirmed: Arc::default(),
        })
    }
}

#[derive(Clone)]
struct Connection {
    stream: Arc<TcpStream>,
    link: Arc<Mutex<TargetLink>>,
    confirmed: Arc<AtomicBool>,
}

impl Connection {
    fn next(&self) -> Result<Event, Trouble> {
        let mut frame = [0; FRAME];
        (&*self.stream)
            .read_exact(&mut frame)
            .map_err(|_| Trouble::Unreachable)?;
        lock(&self.link).result(&frame).map_err(Trouble::Host)
    }

    fn rehearse(&self, link: VoiceLink, package: &Package<'_>) -> Result<(), Trouble> {
        let wait = |limit| {
            let set = self.stream.set_read_timeout(Some(limit));
            set.map_err(|_| Trouble::Unreachable)
        };
        wait(DECISION_LIMIT)?;
        self.next()?;
        wait(PRESENCE_LIMIT)?;
        let capabilities = TargetCapabilities::desktop();
        let (action, recording) =
            Recording::rehearsal(package, link, capabilities).map_err(Trouble::Host)?;
        lock(&self.link)
            .send(action, "", &recording, &*self.stream)
            .map_err(Trouble::Host)?;
        for _ in 0..DECISION_LIMIT.as_secs() / HEARTBEAT.as_secs() {
            match self.next()? {
                Event::HostReady(_) => {}
                Event::HostProposal(_) => return Ok(()),
                Event::HostOutOfMemory { .. } => return Err(Trouble::Host(Error::OutOfMemory)),
                _ => return Err(Trouble::Host(Error::Malformed)),
            }
        }
        Err(Trouble::Unreachable)
    }
}

#[derive(Default)]
struct Current {
    connection: Option<Connection>,
    released: bool,
    closed: bool,
}

struct Shared {
    inputs: Sender<Input>,
    current: Mutex<Current>,
}

impl Shared {
    fn report(&self, input: Input) -> bool {
        let current = lock(&self.current);
        !current.closed && self.inputs.send(input).is_ok()
    }
}

pub struct Line {
    link: VoiceLink,
    shared: Arc<Shared>,
}

impl Line {
    pub fn open(
        dial: Dial,
        game: [u8; 32],
        inputs: Sender<Input>,
        health: impl Fn(Result<(), Trouble>) + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            inputs,
            current: Mutex::default(),
        });
        let line = Self {
            link: dial.link,
            shared: shared.clone(),
        };
        thread::spawn(move || keep_connected(&dial, game, &shared, &health));
        line
    }

    pub fn ask(&self, action: Action, computed: String, recording: Arc<Recording>) {
        let (link, shared) = (self.link, self.shared.clone());
        thread::spawn(move || {
            let Some(connection) = wait_for_host(&shared.current) else {
                shared.report(lost(link, LinkFailure::Disconnected));
                return;
            };
            let sent =
                lock(&connection.link).send(action, &computed, &recording, &*connection.stream);
            if sent.is_err_and(|error| error != Error::Interrupted) {
                hang_up(&connection.stream);
            }
        });
    }

    pub fn release(&self) {
        let mut current = lock(&self.shared.current);
        if let Some(connection) = current.connection.take() {
            current.released = true;
            hang_up(&connection.stream);
        }
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        lock(&self.shared.current).closed = true;
        self.release();
    }
}

fn wait_for_host(current: &Mutex<Current>) -> Option<Connection> {
    for _ in 0..TRANSFER_LIMIT.as_millis() / POLL.as_millis() {
        let current = lock(current);
        if current.closed {
            return None;
        }
        let connection = current.connection.clone();
        let confirmed = connection.filter(|c| c.confirmed.load(Ordering::Acquire));
        if confirmed.is_some() {
            return confirmed;
        }
        drop(current);
        thread::sleep(POLL);
    }
    None
}

fn lost(link: VoiceLink, cause: LinkFailure) -> Input {
    Input::Host(Event::LinkLost { link, cause })
}

fn keep_connected(
    dial: &Dial,
    game: [u8; 32],
    shared: &Shared,
    health: &impl Fn(Result<(), Trouble>),
) {
    let mut present = false;
    let mut recognized = false;
    loop {
        let failure = match dial.connect(game) {
            Ok(connection) => {
                {
                    let mut current = lock(&shared.current);
                    if current.closed {
                        return hang_up(&connection.stream);
                    }
                    current.released = false;
                    current.connection = Some(connection.clone());
                }
                recognized = true;
                if !shared.report(Input::Authenticated(dial.link)) {
                    return hang_up(&connection.stream);
                }
                let failure = listen(&connection, dial.link, shared, &mut present, health);
                hang_up(&connection.stream);
                let mut current = lock(&shared.current);
                current.connection = None;
                if current.released && !current.closed {
                    continue;
                }
                failure
            }
            Err(trouble) => {
                if trouble == Trouble::Stranger && recognized {
                    let incident = CriticalIncident::HostIdentity(dial.link);
                    shared.report(Input::Host(Event::CriticalIncident(incident)));
                }
                if lock(&shared.current).closed {
                    return;
                }
                health(Err(trouble));
                LinkFailure::Disconnected
            }
        };
        if std::mem::take(&mut present) && !shared.report(lost(dial.link, failure)) {
            return;
        }
        thread::sleep(RETRY);
    }
}

fn listen(
    connection: &Connection,
    link: VoiceLink,
    shared: &Shared,
    present: &mut bool,
    health: &impl Fn(Result<(), Trouble>),
) -> LinkFailure {
    loop {
        let mut frame = [0; FRAME];
        if let Err(error) = (&*connection.stream).read_exact(&mut frame) {
            return if timed_out(&error) {
                LinkFailure::PresenceExpired
            } else {
                LinkFailure::Disconnected
            };
        }
        let result = lock(&connection.link).result(&frame);
        let input = match result {
            Ok(event) => {
                if event == Event::HostReady(link) {
                    *present = true;
                    connection.confirmed.store(true, Ordering::Release);
                }
                health(Ok(()));
                Input::Host(event)
            }
            Err(Error::Link) => return LinkFailure::Disconnected,
            Err(error) => {
                connection.confirmed.store(false, Ordering::Release);
                health(Err(Trouble::Host(error)));
                if !std::mem::take(present) {
                    continue;
                }
                lost(link, LinkFailure::Disconnected)
            }
        };
        if !shared.report(input) {
            return LinkFailure::Disconnected;
        }
    }
}

fn timed_out(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

type Engines<S, J> = Result<Arc<Host<S, J>>, Error>;

pub struct Service<S, J> {
    engines: Mutex<Option<Engines<S, J>>>,
    games: Arc<Library>,
}

impl<S, J> Service<S, J> {
    pub fn new(games: Arc<Library>) -> Self {
        Self {
            engines: Mutex::new(None),
            games,
        }
    }

    pub fn load(&self, load: impl FnOnce() -> Result<Host<S, J>, Error>) -> Result<(), Error> {
        *lock(&self.engines) = None;
        let engines = load().map(Arc::new);
        let health = engines.as_ref().map(drop).map_err(|error| *error);
        *lock(&self.engines) = Some(engines);
        health
    }

    pub fn engines(&self) -> Option<Engines<S, J>> {
        lock(&self.engines).clone()
    }
}

pub struct Door {
    pub listener: TcpListener,
    pub link: VoiceLink,
    pub secret: StaticSecret,
    pub target: PublicKey,
}

#[derive(Default)]
struct Visitors {
    callers: Vec<Arc<TcpStream>>,
    guest: Option<Arc<TcpStream>>,
}

impl Visitors {
    fn wait(&mut self, caller: Arc<TcpStream>) {
        if self.callers.len() == CALLERS {
            hang_up(&self.callers.remove(0));
        }
        self.callers.push(caller);
    }

    fn place(&self, caller: &Arc<TcpStream>) -> Option<usize> {
        self.callers.iter().position(|c| Arc::ptr_eq(c, caller))
    }

    fn admit(&mut self, caller: &Arc<TcpStream>) -> bool {
        let Some(place) = self.place(caller) else {
            return false;
        };
        let mut earlier = self.callers.drain(..=place);
        let guest = earlier.next_back();
        earlier.chain(self.guest.take()).for_each(|s| hang_up(&s));
        self.guest = guest;
        true
    }

    fn turn_away(&mut self, caller: &Arc<TcpStream>) {
        hang_up(caller);
        if let Some(place) = self.place(caller) {
            self.callers.remove(place);
        }
    }
}

pub struct OpenDoor {
    open: Arc<AtomicBool>,
    visitors: Arc<Mutex<Visitors>>,
    porter: Option<JoinHandle<()>>,
}

impl Drop for OpenDoor {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
        let visitors = lock(&self.visitors);
        let everyone = visitors.callers.iter().chain(&visitors.guest);
        everyone.for_each(|s| hang_up(s));
        drop(visitors);
        if let Some(porter) = self.porter.take() {
            drop(porter.join());
        }
    }
}

impl Door {
    pub fn open<S, J>(self, service: Arc<Service<S, J>>) -> io::Result<OpenDoor>
    where
        S: Transcriber + Send + 'static,
        J: Judge + Send + 'static,
    {
        let Self {
            listener,
            link,
            secret,
            target,
        } = self;
        listener.set_nonblocking(true)?;
        let local = listener.local_addr()?.ip().is_loopback();
        let open = Arc::new(AtomicBool::new(true));
        let visitors = Arc::<Mutex<Visitors>>::default();
        let (still_open, waiting) = (open.clone(), visitors.clone());
        let porter = thread::spawn(move || {
            while still_open.load(Ordering::Acquire) {
                let Ok((stream, peer)) = listener.accept() else {
                    thread::sleep(POLL);
                    continue;
                };
                if !local && route_of(peer.ip()) != Some(link.route) {
                    continue;
                }
                let stream = Arc::new(stream);
                {
                    let mut visitors = lock(&waiting);
                    if !still_open.load(Ordering::Acquire) {
                        return;
                    }
                    visitors.wait(stream.clone());
                }
                let (service, open) = (service.clone(), still_open.clone());
                let (visitors, secret) = (waiting.clone(), secret.clone());
                thread::spawn(move || match greet(&stream, link, &secret, &target) {
                    Some(link) => {
                        if lock(&visitors).admit(&stream) {
                            host(&stream, link, &service, &open);
                        }
                    }
                    None => lock(&visitors).turn_away(&stream),
                });
            }
        });
        Ok(OpenDoor {
            open,
            visitors,
            porter: Some(porter),
        })
    }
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
    heard: impl Fn(bool) + Send + 'static,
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
                contact.places.iter().find_map(|place| {
                    let stream = Arc::new(place.reach(route)?);
                    *lock(&visit) = Some(stream.clone());
                    let link = greet(&stream, remote(route), &secret, &robot)?;
                    Some((stream, link))
                })
            });
            heard(met.is_some());
            if let Some((stream, link)) = met {
                host(&stream, link, &service, &open);
            }
            *lock(&visit) = None;
            thread::sleep(RETRY);
        }
    });
    attendance
}

fn greet(
    mut stream: &TcpStream,
    link: VoiceLink,
    secret: &StaticSecret,
    target: &PublicKey,
) -> Option<HostLink> {
    stream.set_nonblocking(false).ok()?;
    deadlines(stream, TRANSFER_LIMIT).ok()?;
    let (waiting, hello) = HostLink::initiate(secret, target, link).ok()?;
    stream.write_all(&hello).ok()?;
    let mut answer = [0; 80];
    stream.read_exact(&mut answer).ok()?;
    let (link, confirmation) = waiting.finish(&answer).ok()?;
    stream.write_all(&confirmation).ok()?;
    Some(link)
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

fn host<S: Transcriber + Send, J: Judge + Send>(
    stream: &TcpStream,
    link: HostLink,
    service: &Service<S, J>,
    open: &AtomicBool,
) {
    let game = link.game();
    let link = Mutex::new(link);
    let playing = AtomicBool::new(false);
    let deciding = AtomicBool::new(false);
    thread::scope(|scope| {
        let (turns, inbox) = channel();
        let (playing, deciding, link) = (&playing, &deciding, &link);
        scope.spawn(move || {
            if decide_turns(stream, link, service, game, playing, deciding, inbox).is_err() {
                hang_up(stream);
            }
        });
        let mut cancel = Arc::new(Cancel::default());
        while open.load(Ordering::Acquire) {
            let presence = match service.engines() {
                _ if service.games.find(&game).is_none() => Some(Err(Error::Game)),
                Some(Ok(engines)) if !playing.load(Ordering::Acquire) => {
                    Some(take_over(&engines).map(drop))
                }
                Some(Ok(_)) => Some(Ok(())),
                Some(Err(error)) => Some(Err(error)),
                None => None,
            };
            if let Some(presence) = presence
                && send(stream, link, |link| link.presence(presence)).is_err()
            {
                break;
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
    });
}

fn decide_turns<S: Transcriber, J: Judge>(
    stream: &TcpStream,
    link: &Mutex<HostLink>,
    service: &Service<S, J>,
    fingerprint: [u8; 32],
    playing: &AtomicBool,
    deciding: &AtomicBool,
    turns: Receiver<Turn>,
) -> Result<(), Error> {
    let held = OnceCell::new();
    let mut game = None;
    for mut turn in turns {
        let package = service.games.find(&fingerprint).ok_or(Error::Game)?;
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
        let decision = decide(game, &package, &mut turn).map_err(|error| match error {
            Error::Engine => Error::Malformed,
            error => error,
        });
        deciding.store(false, Ordering::Release);
        send(stream, link, |link| {
            link.reply(turn.capture.action, decision)
        })?;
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
