mod library;
mod models;
mod state;
mod voice;

use std::borrow::Cow;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mayoli_core::QuizConfig;
use mayoli_host::line::{DECISION_LIMIT, lock};
use mayoli_host::models::Model;
use mayoli_host::{Cancel, Error};
use mayoli_modules::{Hex, Package, Registry, Target};
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

use crate::channel::{Channel, Line, Purpose};
use crate::wire::{Answer, Envelope, Install, Request, Status, Trouble, Welcome, voice_link};
use crate::{PORT, hostname};
use library::Library;
use models::{Copies, Models};
pub use state::{
    Change, Command, Offer, Pairing, Plan, Reach, Rehearsal, RobotView, Sheet, Stage, State, Voice,
};
pub use voice::Engines;
use voice::{Call, Desk};

pub const ROBOT_WIFI: &str = "Mayoli-";
pub const ROBOT_ADDRESS: &str = "192.168.4.1";
const POLL: Duration = Duration::from_secs(2);
const DIAL: Duration = Duration::from_secs(2);
const SLOW: Duration = DECISION_LIMIT.saturating_add(Duration::from_secs(10));
const APPROVAL: Duration = Duration::from_secs(130);

pub trait Platform: Send + Sync + 'static {
    fn load(&self) -> Result<Option<Vec<u8>>, Trouble>;
    fn save(&self, settings: &[u8]) -> Result<(), Trouble>;
    fn authenticate(&self, reason: &str) -> bool;
    fn join_wifi(&self, prefix: &str, password: &str) -> bool;
    fn leave_wifi(&self);
    fn changed(&self, state: &str);
    fn download(&self, url: &str, file: &Path) -> Result<(), Trouble>;
    fn stop_download(&self);
    fn free_memory(&self) -> u64;
    fn runs_engines(&self) -> bool;
    fn engines(&self, models: &Path, cancel: &Cancel) -> Result<Engines, Error>;
}

pub struct Folders {
    pub games: PathBuf,
    pub models: PathBuf,
}

#[derive(Clone, Copy)]
pub struct Catalog {
    pub mayoli_key: [u8; 32],
    pub game: &'static [u8],
    pub notices: Option<&'static [u8]>,
    pub models: &'static [Model],
}

enum Message {
    Command(Command),
    Visible(bool),
    Waiting(u32, Option<Line>),
    Joined(u32, Result<(Hex, String), Trouble>),
    Linked(Hex, Result<Channel, Trouble>),
    Prepared(Result<(), Trouble>),
    Rehearsed(Hex, Setup, Result<Status, Trouble>),
    Voice,
    Close,
}

pub struct Adult {
    inbox: Sender<Message>,
    state: Arc<Mutex<String>>,
    desk: Arc<Desk>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Adult {
    fn drop(&mut self) {
        self.desk.close();
        drop(self.inbox.send(Message::Close));
    }
}

impl Adult {
    pub fn open(
        platform: Arc<dyn Platform>,
        catalog: Catalog,
        folders: Folders,
    ) -> Result<Self, Trouble> {
        let (inbox, messages) = channel();
        let state = Arc::new(Mutex::new(String::new()));
        let mut worker = Worker::open(platform, catalog, folders, inbox.clone(), state.clone())?;
        let desk = worker.desk.clone();
        desk.open();
        worker.publish();
        let worker = Some(thread::spawn(move || worker.run(&messages)));
        Ok(Self {
            inbox,
            state,
            desk,
            worker,
        })
    }

    pub fn close(mut self) {
        let (worker, erasure) = (self.worker.take(), self.desk.close());
        drop(self);
        worker.map(JoinHandle::join);
        erasure.finish();
    }

    pub fn send(&self, command: Command) -> Result<(), Trouble> {
        self.tell(Message::Command(command))
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), Trouble> {
        if visible {
            self.desk.open();
            return self.tell(Message::Visible(true));
        }
        let erasure = self.desk.close();
        let told = self.tell(Message::Visible(false));
        erasure.finish();
        told
    }

    pub fn run_out_of_memory(&self) -> Result<(), Trouble> {
        self.desk.run_out_of_memory();
        self.tell(Message::Voice)
    }

    pub fn state(&self) -> String {
        lock(&self.state).clone()
    }

    fn tell(&self, message: Message) -> Result<(), Trouble> {
        self.inbox.send(message).map_err(|_| Trouble::Launch)
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    secret: [u8; 32],
    robots: Vec<SavedRobot>,
    last_change: u32,
}

impl Drop for Saved {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedRobot {
    key: Hex,
    address: String,
    status: Option<Status>,
    changes: Vec<Change>,
}

type Setup = (u64, Option<Hex>);

struct Contact {
    robot: SavedRobot,
    reach: Reach,
    link: Option<Channel>,
    dialing: bool,
    rehearsing: bool,
    rehearsed: Option<Setup>,
}

impl SavedRobot {
    fn addresses(&self) -> impl Iterator<Item = String> {
        let known = self.status.as_ref().and_then(|s| s.address.clone());
        [known, Some(self.address.clone()), Some(hostname(&self.key))]
            .into_iter()
            .flatten()
    }

    fn call(&self, secret: &StaticSecret) -> Result<Channel, Trouble> {
        let robot = PublicKey::from(self.key.0);
        self.addresses()
            .find_map(|address| Channel::call(dial(&address).ok()?, secret, &robot).ok())
            .ok_or(Trouble::Unreachable)
    }
}

impl Contact {
    fn new(robot: SavedRobot) -> Self {
        Self {
            robot,
            reach: Reach::Searching,
            link: None,
            dialing: false,
            rehearsing: false,
            rehearsed: None,
        }
    }

    fn connect(&mut self, link: Channel) -> &mut Channel {
        self.link.insert(link)
    }

    fn lose(&mut self, reach: Reach) {
        self.reach = reach;
        self.link = None;
        self.robot.status = self.robot.status.take().map(Status::at_rest);
    }

    fn exchange(
        &mut self,
        secret: &StaticSecret,
        envelope: &Envelope,
        file: &[u8],
    ) -> Result<Status, Trouble> {
        let link = match self.link.take() {
            Some(link) => self.link.insert(link),
            None => {
                let link = self.robot.call(secret)?;
                self.connect(link)
            }
        };
        link.send(envelope)?;
        link.wait(envelope.request.is_slow().then_some(SLOW))?;
        let mut answer: Result<Answer, Trouble> = link.receive()?;
        if let Ok(Answer::SendFile) = answer {
            link.send_file(file)?;
            answer = link.receive()?;
        }
        link.wait(None)?;
        match answer? {
            Answer::Status(status) => Ok(*status),
            Answer::SendFile => Err(Trouble::Unreachable),
        }
    }

    fn ask(
        &mut self,
        secret: &StaticSecret,
        envelope: &Envelope,
        file: &[u8],
    ) -> Result<(), Trouble> {
        let answer = self.exchange(secret, envelope, file);
        match answer {
            Err(Trouble::Unreachable) => self.lose(Reach::Offline),
            Err(Trouble::Access) => self.lose(Reach::Removed),
            _ => self.reach = Reach::Online,
        }
        self.robot.status = Some(answer?);
        Ok(())
    }
}

impl Status {
    fn setup(&self) -> Setup {
        (self.revision, self.voice_game)
    }

    fn at_rest(self) -> Self {
        Self {
            host_ready: false,
            host_trouble: None,
            listening: false,
            playing: false,
            candidate: None,
            invitation: None,
            ..self
        }
    }
}

pub(crate) fn dial(address: &str) -> Result<Line, Trouble> {
    let address = address.trim();
    let named = if address.contains(':') {
        address.to_socket_addrs()
    } else {
        (address, PORT).to_socket_addrs()
    };
    let stream = named
        .map_err(|_| Trouble::Unreachable)?
        .find_map(|address| TcpStream::connect_timeout(&address, DIAL).ok())
        .ok_or(Trouble::Unreachable)?;
    Line::new(stream)
}

fn join(
    address: &str,
    purpose: Purpose,
    secret: &StaticSecret,
    code: &str,
    name: &str,
    waiting: impl FnOnce(&Channel),
) -> Result<Hex, Trouble> {
    let digits: String = code.chars().filter(char::is_ascii_digit).collect();
    let (mut channel, robot) =
        Channel::join(dial(address)?, purpose, &digits, secret, name.trim())?;
    let mut welcome: Result<Welcome, Trouble> = channel.receive()?;
    if let Ok(Welcome::AwaitApproval) = welcome {
        waiting(&channel);
        channel.wait(Some(APPROVAL))?;
        welcome = channel.receive()?;
    }
    welcome.map(|_| Hex(robot.to_bytes()))
}

pub fn join_as_host(
    address: &str,
    secret: &StaticSecret,
    code: &str,
    name: &str,
) -> Result<Hex, Trouble> {
    join(address, Purpose::Host, secret, code, name, |_| {})
}

struct Worker {
    platform: Arc<dyn Platform>,
    secret: StaticSecret,
    last_change: u32,
    contacts: Vec<Contact>,
    library: Library,
    models: Models,
    desk: Arc<Desk>,
    registry: Registry,
    notices: Option<&'static [u8]>,
    saved: Zeroizing<Vec<u8>>,
    pairing: Option<Pairing>,
    attempt: u32,
    awaiting: Option<Line>,
    trouble: Option<Trouble>,
    busy: bool,
    visible: bool,
    hosts: bool,
    outbox: Sender<Message>,
    published: Arc<Mutex<String>>,
}

impl Worker {
    fn open(
        platform: Arc<dyn Platform>,
        catalog: Catalog,
        folders: Folders,
        outbox: Sender<Message>,
        published: Arc<Mutex<String>>,
    ) -> Result<Self, Trouble> {
        let mut registry = Registry::new(catalog.mayoli_key, Target::K151);
        if let Some(notices) = catalog.notices {
            registry = registry.apply(notices)?;
        }
        let stored = platform.load()?.map(Zeroizing::new);
        let saved: Saved = match &stored {
            Some(bytes) => serde_json::from_slice(bytes).map_err(|_| Trouble::Storage)?,
            None => Saved {
                secret: StaticSecret::random().to_bytes(),
                robots: Vec::new(),
                last_change: 0,
            },
        };
        let secret = StaticSecret::from(saved.secret);
        let models = Models::open(
            platform.clone(),
            folders.models,
            catalog.models,
            outbox.clone(),
        )?;
        let desk = Arc::new(Desk::new(
            platform.clone(),
            models.folder.clone(),
            secret.clone(),
            outbox.clone(),
        ));
        let mut worker = Self {
            platform,
            secret,
            last_change: saved.last_change,
            contacts: saved.robots.iter().cloned().map(Contact::new).collect(),
            library: Library::open(folders.games, catalog.game)?,
            models,
            desk,
            registry,
            notices: catalog.notices,
            saved: stored.unwrap_or_default(),
            pairing: None,
            attempt: 0,
            awaiting: None,
            trouble: None,
            busy: false,
            visible: true,
            hosts: false,
            outbox,
            published,
        };
        worker.persist()?;
        Ok(worker)
    }

    fn run(&mut self, messages: &Receiver<Message>) {
        loop {
            let message = if self.visible {
                messages.recv_timeout(POLL)
            } else {
                messages.recv().map_err(RecvTimeoutError::from)
            };
            match message {
                Ok(Message::Close) | Err(RecvTimeoutError::Disconnected) => {
                    self.models.stop();
                    return self.platform.leave_wifi();
                }
                Ok(Message::Linked(key, link)) => self.linked(key, link),
                Ok(Message::Prepared(result)) => self.prepared(result),
                Ok(Message::Rehearsed(key, setup, result)) => self.rehearsed(key, setup, result),
                Ok(Message::Voice) => {}
                Ok(message) => {
                    self.receive(message);
                    self.attend_robots();
                    self.poll();
                }
                Err(RecvTimeoutError::Timeout) => self.poll(),
            }
            if let Err(trouble) = self.persist() {
                self.trouble = Some(trouble);
            }
            self.attend_robots();
            self.publish();
        }
    }

    fn prepared(&mut self, result: Result<(), Trouble>) {
        match self.models.finish(result) {
            Err(trouble) => self.trouble = Some(trouble),
            Ok(()) if self.desk.has_failed() => self.desk.retry(),
            Ok(()) => {}
        }
        if self.visible {
            self.models.resume();
        }
    }

    fn rehearsed(&mut self, key: Hex, setup: Setup, result: Result<Status, Trouble>) {
        let Ok(index) = self.contact(key) else {
            return;
        };
        let contact = &mut self.contacts[index];
        contact.rehearsing = false;
        match result {
            Ok(status) => contact.rehearsed = Some(status.setup()).filter(|tried| *tried == setup),
            Err(trouble) => self.trouble = Some(trouble),
        }
    }

    fn attend_robots(&mut self) {
        let hosts = (0..self.contacts.len()).any(|index| self.is_host(index));
        if self.hosts && !hosts {
            self.models.stop();
        }
        self.hosts = hosts;
        let mut calls = Vec::new();
        if self.models.stored() {
            let indices = 0..self.contacts.len();
            calls.extend(indices.filter_map(|index| self.voice_call(index)));
        }
        self.desk.serve(calls, |game| {
            let file = game.and_then(|game| self.library.read(game).ok());
            Package::verify(file.map_or(self.library.bundled.into(), Cow::Owned)).ok()
        });
    }

    fn is_host(&self, index: usize) -> bool {
        let status = self.contacts[index].robot.status.as_ref();
        let host = status.and_then(|status| status.host);
        host.is_some() && host == self.own_id(index)
    }

    fn voice_call(&self, index: usize) -> Option<Call> {
        let robot = &self.contacts[index].robot;
        let status = robot.status.as_ref().filter(|_| self.is_host(index))?;
        let mut links = status.voice_links();
        for change in &robot.changes {
            if let Plan::Revoke { host, network } = change.plan {
                links.retain(|link| *link != voice_link(host, network));
            }
        }
        let sheet = self.library.sheet(&status.voice_game?);
        (!links.is_empty()).then_some(Call {
            robot: robot.key,
            addresses: robot.addresses().collect(),
            links,
            game: sheet.map(|sheet| sheet.fingerprint),
        })
    }

    fn poll(&mut self) {
        if !self.visible {
            return;
        }
        for index in 0..self.contacts.len() {
            let contact = &mut self.contacts[index];
            if contact.link.is_some() {
                self.refresh(index);
            } else if !contact.dialing {
                contact.dialing = true;
                let (robot, secret) = (contact.robot.clone(), self.secret.clone());
                let outbox = self.outbox.clone();
                thread::spawn(move || {
                    let link = robot.call(&secret);
                    outbox.send(Message::Linked(robot.key, link)).is_ok()
                });
            }
        }
    }

    fn linked(&mut self, key: Hex, link: Result<Channel, Trouble>) {
        let Ok(index) = self.contact(key) else {
            return;
        };
        let contact = &mut self.contacts[index];
        contact.dialing = false;
        if contact.link.is_some() || !self.visible {
            return;
        }
        match link {
            Ok(link) => {
                contact.connect(link);
                self.refresh(index);
            }
            Err(_) => contact.lose(Reach::Offline),
        }
    }

    fn receive(&mut self, message: Message) {
        match message {
            Message::Command(command) => {
                self.trouble = None;
                self.busy = true;
                self.publish();
                self.trouble = self.execute(command).err();
                self.busy = false;
            }
            Message::Visible(visible) => {
                self.visible = visible;
                if !visible {
                    self.hang_up();
                    self.models.pause();
                } else {
                    self.models.resume();
                }
            }
            Message::Joined(attempt, Ok((key, address))) => {
                let known = self.contacts.iter().position(|c| c.robot.key == key);
                let changes = known.map(|index| self.contacts.remove(index).robot.changes);
                self.contacts.push(Contact::new(SavedRobot {
                    key,
                    address,
                    status: None,
                    changes: changes.unwrap_or_default(),
                }));
                self.follow_pairing(attempt, Pairing::Joined(key), None);
            }
            Message::Joined(attempt, Err(trouble)) => {
                self.follow_pairing(attempt, Pairing::Failed(trouble), None);
            }
            Message::Waiting(attempt, line) => {
                self.follow_pairing(attempt, Pairing::Waiting, line);
            }
            Message::Linked(..)
            | Message::Prepared(_)
            | Message::Rehearsed(..)
            | Message::Voice
            | Message::Close => {}
        }
    }

    fn new_attempt(&mut self, pairing: Option<Pairing>) -> u32 {
        self.attempt = self.attempt.wrapping_add(1);
        self.awaiting = None;
        self.pairing = pairing;
        self.attempt
    }

    fn follow_pairing(&mut self, attempt: u32, pairing: Pairing, awaiting: Option<Line>) {
        if attempt == self.attempt {
            self.pairing = Some(pairing);
            self.awaiting = awaiting;
        }
    }

    fn hang_up(&mut self) {
        for contact in &mut self.contacts {
            contact.link = None;
        }
    }

    fn persist(&mut self) -> Result<(), Trouble> {
        let saved = Saved {
            secret: self.secret.to_bytes(),
            robots: self
                .contacts
                .iter()
                .map(|contact| SavedRobot {
                    status: contact.robot.status.clone().map(Status::at_rest),
                    ..contact.robot.clone()
                })
                .collect(),
            last_change: self.last_change,
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&saved).map_err(|_| Trouble::Storage)?);
        if *bytes != *self.saved {
            self.platform.save(&bytes)?;
            self.saved = bytes;
        }
        Ok(())
    }

    fn publish(&self) {
        let state = State::of(self);
        let Ok(state) = serde_json::to_string(&state) else {
            return;
        };
        let mut published = lock(&self.published);
        if *published != state {
            published.clone_from(&state);
            drop(published);
            self.platform.changed(&state);
        }
    }

    fn contact(&mut self, robot: Hex) -> Result<usize, Trouble> {
        self.contacts
            .iter()
            .position(|contact| contact.robot.key == robot)
            .ok_or(Trouble::Changed)
    }

    fn ask(
        &mut self,
        index: usize,
        request: Request,
        consent: bool,
        file: &[u8],
    ) -> Result<(), Trouble> {
        let envelope = Envelope { consent, request };
        self.contacts[index].ask(&self.secret, &envelope, file)
    }

    fn refresh(&mut self, index: usize) {
        if self.ask(index, Request::Status, false, &[]).is_ok() {
            self.relay_notices(index);
            let changes = self.contacts[index].robot.changes.clone();
            for change in changes.iter().filter(|change| change.retries_alone()) {
                if self.contacts[index].reach == Reach::Online {
                    self.apply(index, change, false);
                }
            }
        }
    }

    fn relay_notices(&mut self, index: usize) {
        let status = self.contacts[index].robot.status.as_ref();
        let acknowledged = status.map(|status| status.notices);
        if let Some(notices) = self.notices {
            if acknowledged < Some(self.registry.revision()) {
                let size = notices.len();
                self.ask(index, Request::Notices { size }, false, notices)
                    .unwrap_or_default();
            }
        }
    }

    fn apply(&mut self, index: usize, change: &Change, interrupt: bool) {
        let result = self.attempt(index, &change.plan, interrupt);
        let changes = &mut self.contacts[index].robot.changes;
        match result {
            Ok(()) => changes.retain(|other| other.id != change.id),
            Err(Trouble::Playing | Trouble::Unreachable | Trouble::Access) => {}
            Err(trouble) => {
                for other in changes.iter_mut().filter(|other| other.id == change.id) {
                    other.trouble = Some(trouble);
                }
            }
        }
    }

    fn attempt(&mut self, index: usize, plan: &Plan, interrupt: bool) -> Result<(), Trouble> {
        let status = self.status(index)?;
        match plan {
            Plan::Install {
                fingerprint,
                game,
                expected,
                ..
            } => {
                let installed = status.game(game).map(|game| game.fingerprint);
                if installed == Some(*fingerprint) {
                    return Ok(());
                }
                if installed != *expected {
                    return Err(Trouble::Changed);
                }
                let sheet = self.library.sheet(fingerprint).ok_or(Trouble::File)?;
                if let Some(trouble) = sheet.obstacle(&self.registry, status) {
                    return Err(trouble);
                }
                if status.playing && !interrupt {
                    return Err(Trouble::Playing);
                }
                let file = self.library.read(fingerprint)?;
                let request = Request::Install(Install {
                    id: game.clone(),
                    fingerprint: *fingerprint,
                    size: file.len(),
                    expected: *expected,
                    interrupt,
                });
                self.ask(index, request, true, &file)
            }
            Plan::RemoveGame { game, expected, .. } => {
                match status.game(game).map(|game| game.fingerprint) {
                    None => return Ok(()),
                    installed if installed != Some(*expected) => return Err(Trouble::Changed),
                    _ if status.playing && !interrupt => return Err(Trouble::Playing),
                    _ => {}
                }
                let request = Request::RemoveGame {
                    id: game.clone(),
                    expected: *expected,
                    interrupt,
                };
                self.ask(index, request, true, &[])
            }
            Plan::Revoke { host, network } => {
                let request = Request::Revoke {
                    host: *host,
                    network: *network,
                };
                self.ask(index, request, true, &[])
            }
            Plan::RemoveDevice { device, .. } => {
                self.ask(index, Request::RemoveDevice(*device), true, &[])
            }
        }
    }

    fn plan(&mut self, index: usize, plan: Plan) {
        self.last_change = self.last_change.wrapping_add(1);
        let changes = &mut self.contacts[index].robot.changes;
        changes.retain(|change| !change.plan.concerns_same(&plan));
        changes.push(Change {
            id: self.last_change,
            plan,
            trouble: None,
        });
    }

    fn status(&self, index: usize) -> Result<&Status, Trouble> {
        self.contacts[index]
            .robot
            .status
            .as_ref()
            .ok_or(Trouble::Unreachable)
    }

    fn execute(&mut self, command: Command) -> Result<(), Trouble> {
        let reason = command.consent_reason();
        let consent = reason.is_some();
        if let Some(reason) = reason {
            self.hang_up();
            if !self.platform.authenticate(reason) {
                return Err(Trouble::Consent);
            }
        }
        match command {
            Command::JoinRobotWifi { password } => {
                let joined = self.platform.join_wifi(ROBOT_WIFI, password.trim());
                joined.then_some(()).ok_or(Trouble::Wifi)
            }
            Command::Pair {
                address,
                code,
                name,
            } => {
                let attempt = self.new_attempt(Some(Pairing::Connecting));
                let (secret, outbox) = (self.secret.clone(), self.outbox.clone());
                let address = address.unwrap_or_else(|| ROBOT_ADDRESS.to_owned());
                thread::spawn(move || {
                    let waiting = |channel: &Channel| {
                        drop(outbox.send(Message::Waiting(attempt, channel.handle())));
                    };
                    let purpose = Purpose::Controller;
                    let joined = join(&address, purpose, &secret, &code, &name, waiting);
                    outbox
                        .send(Message::Joined(attempt, joined.map(|key| (key, address))))
                        .is_ok()
                });
                Ok(())
            }
            Command::ClosePairing => {
                self.new_attempt(None);
                self.platform.leave_wifi();
                Ok(())
            }
            Command::SetWifi {
                robot,
                ssid,
                password,
            } => {
                let index = self.contact(robot)?;
                let request = Request::JoinWifi { ssid, password };
                self.ask(index, request, consent, &[])?;
                self.contacts[index].link = None;
                self.platform.leave_wifi();
                Ok(())
            }
            Command::SetAddress { robot, address } => {
                let index = self.contact(robot)?;
                let contact = &mut self.contacts[index];
                contact.robot.address = address.trim().to_owned();
                contact.link = None;
                Ok(())
            }
            Command::Forget { robot } => {
                let index = self.contact(robot)?;
                let left = match self.own_id(index) {
                    Some(me) => self.ask(index, Request::RemoveDevice(me), consent, &[]),
                    None => Ok(()),
                };
                if !matches!(left, Err(Trouble::Access | Trouble::Unreachable)) {
                    left?;
                }
                self.contacts.remove(index);
                Ok(())
            }
            Command::Approve { robot, key } => {
                let index = self.contact(robot)?;
                self.ask(index, Request::Approve(key), consent, &[])
            }
            Command::Refuse { robot, key } => {
                let index = self.contact(robot)?;
                self.ask(index, Request::Refuse(key), consent, &[])
            }
            Command::InviteHost { robot } => {
                let index = self.contact(robot)?;
                self.ask(index, Request::InviteHost, consent, &[])
            }
            Command::SelectHost { robot, device } => {
                let index = self.contact(robot)?;
                self.ask(index, Request::SelectHost(device), consent, &[])
            }
            Command::Authorize {
                robot,
                host,
                network,
                revision,
            } => {
                let index = self.contact(robot)?;
                let request = Request::Authorize {
                    host,
                    network,
                    revision,
                };
                self.ask(index, request, consent, &[])
            }
            Command::Revoke {
                robot,
                host,
                network,
            } => {
                let index = self.contact(robot)?;
                self.plan(index, Plan::Revoke { host, network });
                Ok(())
            }
            Command::RemoveDevice { robot, device } => {
                let index = self.contact(robot)?;
                let devices = &self.status(index)?.devices;
                let name = devices
                    .iter()
                    .find(|other| other.id == device)
                    .map(|device| device.name.clone())
                    .ok_or(Trouble::Changed)?;
                self.plan(index, Plan::RemoveDevice { device, name });
                Ok(())
            }
            Command::Import { path } => self.library.import(&PathBuf::from(path)),
            Command::Discard { fingerprint } => {
                let planned = |change: &Change| matches!(&change.plan, Plan::Install { fingerprint: other, .. } if *other == fingerprint);
                if self
                    .contacts
                    .iter()
                    .any(|contact| contact.robot.changes.iter().any(planned))
                {
                    return Err(Trouble::Planned);
                }
                self.library.discard(&fingerprint)
            }
            Command::Install { robot, fingerprint } => {
                let index = self.contact(robot)?;
                let status = self.status(index)?;
                let sheet = self.library.sheet(&fingerprint).ok_or(Trouble::File)?;
                if let Some(trouble) = sheet.obstacle(&self.registry, status) {
                    return Err(trouble);
                }
                let plan = Plan::Install {
                    fingerprint,
                    game: sheet.id.clone(),
                    title: sheet.title.clone(),
                    version: sheet.version,
                    expected: status.game(&sheet.id).map(|game| game.fingerprint),
                };
                self.plan(index, plan);
                Ok(())
            }
            Command::RemoveGame { robot, game } => {
                let index = self.contact(robot)?;
                let installed = self.status(index)?.game(&game).ok_or(Trouble::Changed)?;
                let plan = Plan::RemoveGame {
                    title: installed.title.clone(),
                    expected: installed.fingerprint,
                    game,
                };
                self.plan(index, plan);
                Ok(())
            }
            Command::Apply {
                robot,
                change,
                stop,
            } => {
                let index = self.contact(robot)?;
                self.ask(index, Request::Status, false, &[])?;
                let robot = &mut self.contacts[index].robot;
                let status = robot.status.as_ref().ok_or(Trouble::Unreachable)?;
                let change = robot
                    .changes
                    .iter_mut()
                    .find(|other| other.id == change)
                    .ok_or(Trouble::Changed)?;
                change.plan.renew(status);
                change.trouble = None;
                let change = change.clone();
                self.apply(index, &change, stop);
                Ok(())
            }
            Command::Cancel { robot, change } => {
                let index = self.contact(robot)?;
                let changes = &mut self.contacts[index].robot.changes;
                changes.retain(|other| other.id != change);
                Ok(())
            }
            Command::ChooseNext { robot, game } => {
                let index = self.contact(robot)?;
                self.ask(index, Request::Next(game), consent, &[])
            }
            Command::Tune {
                robot,
                game,
                settings,
            } => {
                QuizConfig::try_from(settings).map_err(|_| Trouble::Settings)?;
                let index = self.contact(robot)?;
                self.ask(index, Request::Tune(game, settings), consent, &[])
            }
            Command::PrepareVoice => self.models.prepare(),
            Command::StopPreparing => {
                self.models.stop();
                Ok(())
            }
            Command::ImportVoice { paths } => {
                let copies = Copies(paths.into_iter().map(PathBuf::from).collect());
                self.models.import(copies)
            }
            Command::RetryVoice => {
                self.desk.retry();
                Ok(())
            }
            Command::Rehearse { robot } => {
                let index = self.contact(robot)?;
                let setup = self.status(index)?.setup();
                let contact = &mut self.contacts[index];
                if contact.rehearsing {
                    return Err(Trouble::Busy);
                }
                contact.rehearsing = true;
                contact.rehearsed = None;
                let mut caller = Contact::new(contact.robot.clone());
                let (secret, outbox) = (self.secret.clone(), self.outbox.clone());
                let request = Request::Rehearse;
                thread::spawn(move || {
                    let envelope = Envelope { consent, request };
                    let result = caller.exchange(&secret, &envelope, &[]);
                    outbox
                        .send(Message::Rehearsed(robot, setup, result))
                        .is_ok()
                });
                Ok(())
            }
            Command::SetCalm { robot, calm } => {
                let index = self.contact(robot)?;
                self.ask(index, Request::Calm(calm), consent, &[])
            }
        }
    }

    fn own_id(&self, index: usize) -> Option<u16> {
        let key = Hex(PublicKey::from(&self.secret).to_bytes());
        let status = self.contacts[index].robot.status.as_ref()?;
        let device = status.devices.iter().find(|device| device.key == key)?;
        Some(device.id)
    }
}
