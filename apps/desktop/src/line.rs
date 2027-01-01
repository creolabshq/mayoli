use std::fmt;
use std::io::{self, Read};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use mayoli_core::{Action, CriticalIncident, Event, LinkFailure, TargetCapabilities, VoiceLink};
use mayoli_host::line::{
    HEARTBEAT, POLL, Place, RETRY, Service, accept, greet, hang_up, host, lock, route_of, timed_out,
};
use mayoli_host::link::{
    DECISION_LIMIT, FRAME, PRESENCE_LIMIT, PublicKey, Recording, StaticSecret, TRANSFER_LIMIT,
    TargetLink,
};
use mayoli_host::{Error, Judge, Transcriber};
use mayoli_modules::Package;

use crate::target::Input;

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

#[derive(Clone)]
pub struct Dial {
    pub place: Place,
    pub link: VoiceLink,
    pub secret: StaticSecret,
    pub host: PublicKey,
}

impl Dial {
    pub fn rehearse(&self, package: &Package<'_>) -> Result<(), Trouble> {
        let connection = self.connect(package.fingerprint())?;
        let result = connection.rehearse(self.link, package);
        hang_up(&connection.stream);
        result
    }

    fn connect(&self, game: [u8; 32]) -> Result<Connection, Trouble> {
        let stream = self
            .place
            .connect(self.link.route)
            .ok_or(Trouble::Unreachable)?;
        let link = accept(&stream, &self.secret, &self.host, self.link, game)
            .map_err(|_| Trouble::Unreachable)?
            .map_err(|_| Trouble::Stranger)?;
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
                            host(&stream, link, &service, &open)
                                .map(drop)
                                .unwrap_or_default();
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
