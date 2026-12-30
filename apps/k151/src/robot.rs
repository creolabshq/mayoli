use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mayoli_core::{
    AccessEvent, Action, ActionFailure, CODE_LIFETIME_MS, CodeId, Configuration, DeviceId, Event,
    LinkFailure, MicState, Reauthenticated, Route, StepNotice, StepOutput, VoiceLink,
};
use mayoli_host::Error;
use mayoli_host::link::control::{
    Channel, Code, DECISION_LIMIT, Done, Identity, Network, PRESENCE_LIMIT, Purpose, Refusal,
    Reply, Request, Shelved, Status, TRANSFER_LIMIT, deadlines,
};
use mayoli_host::link::{FRAME, Recording, StaticSecret, TargetLink};
use mayoli_modules::{Block, MAX_FILE_BYTES, Package, Registry, Shelf, Slot};

const UNFINISHED: &str = "Mayoli doit d’abord finir d’enregistrer la dernière liste de rappels";

type Outcome = Result<Done, Refusal>;

pub trait Body {
    fn perform(
        &mut self,
        package: &Package<'_>,
        action: Action,
    ) -> Result<(), mayoli_modules::Error>;
    fn show_code(&mut self, code: Option<&Code>);
    fn join(&mut self, network: &str, password: &str) -> Option<String>;
    fn reduce_motion(&mut self, reduced: bool);
    fn store_notices(&mut self, list: &[u8]) -> bool;
}

struct Shown {
    purpose: Purpose,
    id: CodeId,
    code: Code,
    device: DeviceId,
    at_ms: u64,
}

struct Voice {
    link: VoiceLink,
    game: [u8; 32],
    stream: Arc<TcpStream>,
    target: Arc<Mutex<TargetLink>>,
    engaged: bool,
    released: bool,
    rehearsal: Option<Sender<Result<(), Refusal>>>,
}

pub struct Robot<B> {
    pub body: B,
    secret: StaticSecret,
    shelf: Shelf<'static>,
    registry: Registry,
    unfinished: Option<Vec<u8>>,
    mic_stuck: bool,
    now_ms: u64,
    last_device: u16,
    last_code: u32,
    controllers: Vec<(DeviceId, Identity)>,
    host: Option<(DeviceId, Identity)>,
    shown: Option<Shown>,
    asking: Option<(Shown, Identity)>,
    voice: Option<Voice>,
    trouble: Option<(DeviceId, Error)>,
    home: bool,
    reduced_motion: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed(error: mayoli_modules::Error) -> Refusal {
    Refusal::Failed(error.to_string())
}

impl<B: Body> Robot<B> {
    pub fn new(body: B, secret: StaticSecret, shelf: Shelf<'static>, registry: Registry) -> Self {
        Self {
            body,
            secret,
            shelf,
            registry,
            unfinished: None,
            mic_stuck: false,
            now_ms: 0,
            last_device: 0,
            last_code: 0,
            controllers: Vec::new(),
            host: None,
            shown: None,
            asking: None,
            voice: None,
            trouble: None,
            home: false,
            reduced_motion: false,
        }
    }

    pub fn identity(&self) -> Identity {
        Identity::of(&self.secret)
    }

    pub fn shelf(&self) -> &Shelf<'static> {
        &self.shelf
    }

    pub fn tick(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        if self.mic_stuck {
            let body = &mut self.body;
            let slot = self.shelf.current_mut();
            let stopped = slot.stop(|package, action| body.perform(package, action));
            self.mic_stuck = stopped.is_err();
        }
        self.advance(Event::TimeAdvanced { now_ms });
        let expired = |shown: &Shown| now_ms.saturating_sub(shown.at_ms) >= CODE_LIFETIME_MS;
        if self.shown.as_ref().is_some_and(expired) {
            self.shown = None;
            self.body.show_code(None);
        }
        if self
            .asking
            .as_ref()
            .is_some_and(|(shown, _)| expired(shown))
        {
            self.asking = None;
        }
    }

    pub fn advance(&mut self, event: Event) {
        if let Some(step) = self.shelf.handle(event) {
            self.act(step);
        }
        self.review();
    }

    fn act(&mut self, step: StepOutput) {
        for &action in &step.actions {
            let performed = self
                .shelf
                .current()
                .active()
                .is_some_and(|package| self.body.perform(package, action).is_ok());
            let (action_id, reason) = match action {
                Action::Speak { action_id, .. } => (action_id, ActionFailure::SpeechPlayback),
                Action::SetIndicator { action_id, .. } => {
                    (action_id, ActionFailure::IndicatorDisplay)
                }
                Action::OpenMic { action_id, .. } => (action_id, ActionFailure::MicrophoneCapture),
                Action::HeadMotion { action_id, .. } => (action_id, ActionFailure::HeadActuator),
                Action::CloseMic {
                    listen_id: Some(listen_id),
                } => {
                    self.mic_stuck |= !performed;
                    let slot = self.shelf.current_mut();
                    if let Some(after) = performed.then(|| slot.mic_closed(listen_id)).flatten() {
                        self.act(after);
                    }
                    continue;
                }
                _ => continue,
            };
            let event = if performed {
                Event::ActionCompleted { action_id }
            } else {
                Event::ActionFailed { action_id, reason }
            };
            if let Some(step) = self.shelf.handle(event) {
                self.act(step);
            }
        }
    }

    fn access(&mut self, event: AccessEvent) -> Result<(), Refusal> {
        let step = self
            .shelf
            .handle(Event::Access(event))
            .ok_or(Refusal::Denied)?;
        let notice = step.notice;
        self.act(step);
        match notice {
            None => Ok(()),
            Some(StepNotice::ControllerLimitReached) => Err(Refusal::TooMany),
            Some(_) => Err(Refusal::Denied),
        }
    }

    fn configure(&mut self, by: Reauthenticated, change: Configuration) -> Result<(), Refusal> {
        self.access(AccessEvent::Configure { by, change })
    }

    fn device(&mut self) -> DeviceId {
        self.last_device += 1;
        DeviceId(self.last_device)
    }

    fn show(&mut self, purpose: Purpose) -> Shown {
        self.last_code += 1;
        self.asking = None;
        Shown {
            purpose,
            id: CodeId(self.last_code),
            code: Code::random(),
            device: self.device(),
            at_ms: self.now_ms,
        }
    }

    pub fn pairing_gesture(&mut self) {
        let shown = self.show(Purpose::Pairing);
        if self.access(AccessEvent::PairingGesture(shown.id)).is_ok() {
            self.body.show_code(Some(&shown.code));
            self.shown = Some(shown);
        }
    }

    fn code_for(&self, purpose: Purpose) -> Option<Code> {
        let shown = self.shown.as_ref()?;
        (shown.purpose == purpose).then(|| shown.code.clone())
    }

    fn greet(&mut self, used: &Code, visitor: Identity) -> Outcome {
        let shown = self.shown.take_if(|shown| shown.code == *used);
        let mut shown = shown.ok_or(Refusal::Denied)?;
        self.body.show_code(None);
        if self.controller(visitor).is_some() {
            return match shown.purpose {
                Purpose::Pairing => Ok(Done::Applied),
                _ => Err(Refusal::Denied),
            };
        }
        if shown.purpose == Purpose::Invitation {
            self.access(AccessEvent::HostConfirmed {
                host: shown.device,
                invitation: shown.id,
            })?;
            self.host = Some((shown.device, visitor));
            return Ok(Done::Applied);
        }
        if let Some((device, _)) = self.host.filter(|(_, host)| *host == visitor) {
            shown.device = device;
        }
        if self.controllers.is_empty() {
            self.pair(&shown, visitor, None)?;
            return Ok(Done::Applied);
        }
        self.asking = Some((shown, visitor));
        Ok(Done::Waiting)
    }

    fn pair(
        &mut self,
        shown: &Shown,
        visitor: Identity,
        approved_by: Option<Reauthenticated>,
    ) -> Result<(), Refusal> {
        self.access(AccessEvent::PairController {
            device: shown.device,
            code: shown.id,
            approved_by,
        })?;
        self.controllers.push((shown.device, visitor));
        Ok(())
    }

    fn controller(&self, identity: Identity) -> Option<DeviceId> {
        let known = self
            .controllers
            .iter()
            .find(|(_, other)| *other == identity);
        known.map(|(device, _)| *device)
    }

    fn answer(&mut self, peer: Identity, request: Request, file: Vec<u8>) -> Reply {
        let Some(device) = self.controller(peer) else {
            return Reply {
                outcome: Err(Refusal::Denied),
                status: None,
            };
        };
        let outcome = self.carry_out(Reauthenticated(device), request, file);
        self.review();
        Reply {
            outcome,
            status: self.controller(peer).map(|_| self.status()),
        }
    }

    fn carry_out(&mut self, by: Reauthenticated, request: Request, file: Vec<u8>) -> Outcome {
        match request {
            Request::Status | Request::Rehearse => {}
            Request::JoinWifi { name, password } => {
                let address = self.body.join(&name, &password).ok_or(Refusal::Wifi)?;
                self.home = true;
                return Ok(Done::Joined(address));
            }
            Request::Accept(identity) => {
                let asking = self.asking.take_if(|(_, visitor)| *visitor == identity);
                let (shown, visitor) = asking.ok_or(Refusal::Changed)?;
                self.pair(&shown, visitor, Some(by))?;
            }
            Request::Dismiss(identity) => {
                self.asking.take_if(|(_, visitor)| *visitor == identity);
            }
            Request::RemoveDevice(identity) => {
                if let Some(device) = self.controller(identity) {
                    self.configure(by, Configuration::RemoveController(device))?;
                }
            }
            Request::SelectHost(identity) => {
                let device = self.controller(identity).ok_or(Refusal::Changed)?;
                self.configure(by, Configuration::SelectHost(device))?;
                self.host = Some((device, identity));
            }
            Request::InviteHost => {
                let shown = self.show(Purpose::Invitation);
                self.configure(
                    by,
                    Configuration::InviteHost {
                        host: shown.device,
                        invitation: shown.id,
                    },
                )?;
                self.body.show_code(None);
                let code = shown.code.clone();
                self.shown = Some(shown);
                return Ok(Done::Invited(code));
            }
            Request::Authorize {
                host,
                network,
                revision,
            } => {
                let link = self.link_to(host, network).ok_or(Refusal::Changed)?;
                if !self.shelf.access().allows(link) {
                    self.configure(by, Configuration::Authorize { link, revision })?;
                }
            }
            Request::Revoke { host, network } => {
                if let Some(link) = self.link_to(host, network) {
                    self.configure(by, Configuration::Revoke(link))?;
                }
            }
            Request::RestoreProtection => self.advance(Event::ProtectionRestored),
            Request::Install {
                replaces,
                interrupt,
            } => self.install(by, replaces, interrupt, file)?,
            Request::Remove {
                id,
                game,
                interrupt,
            } => {
                let installed = self.installed(&id);
                if installed.is_some_and(|installed| installed != game) {
                    return Err(Refusal::Changed);
                }
                if installed.is_some() {
                    self.may_interrupt(interrupt)?;
                    let body = &mut self.body;
                    let removed = self
                        .shelf
                        .remove(by, &id, |package, action| body.perform(package, action));
                    self.settle(removed)?;
                }
            }
            Request::PlayNext(id) => self.shelf.choose(&id).map_err(failed)?,
            Request::Configure { id, settings } => {
                let settings = settings.config().map_err(failed)?;
                self.shelf.configure(&id, settings).map_err(failed)?;
            }
            Request::ReduceMotion(reduced) => {
                self.reduced_motion = reduced;
                self.body.reduce_motion(reduced);
            }
            Request::Notices => self.enforce(&file)?,
        }
        Ok(Done::Applied)
    }

    fn may_interrupt(&self, interrupt: bool) -> Result<(), Refusal> {
        if self.shelf.is_playing() && !interrupt {
            return Err(Refusal::Playing);
        }
        Ok(())
    }

    fn settle(&mut self, change: Result<(), mayoli_modules::Error>) -> Result<(), Refusal> {
        self.mic_stuck |= change == Err(mayoli_modules::Error::Shutdown);
        self.mic_stuck &= self.shelf.current().snapshot().mic == MicState::Open;
        change.map_err(failed)
    }

    fn installed(&self, id: &str) -> Option<[u8; 32]> {
        let package = self.shelf.slot(id).and_then(Slot::active);
        package.map(Package::fingerprint)
    }

    fn game_to_hear(&self) -> Option<[u8; 32]> {
        self.installed(if self.shelf.is_playing() {
            self.shelf.current().id()
        } else {
            self.shelf.next()
        })
    }

    fn trouble(&self) -> Option<Error> {
        let (host, _) = self.host?;
        let (_, error) = self.trouble.filter(|(source, _)| *source == host)?;
        Some(error)
    }

    fn install(
        &mut self,
        by: Reauthenticated,
        replaces: Option<[u8; 32]>,
        interrupt: bool,
        file: Vec<u8>,
    ) -> Result<(), Refusal> {
        if self.unfinished.is_some() {
            return Err(Refusal::Failed(UNFINISHED.to_owned()));
        }
        let candidate = Package::verify(&file).map_err(failed)?;
        let installed = self.installed(&candidate.manifest().id);
        if installed == Some(candidate.fingerprint()) {
            return Ok(());
        }
        if installed != replaces {
            return Err(Refusal::Changed);
        }
        self.shelf.prepare(&file).map_err(failed)?;
        self.may_interrupt(interrupt)?;
        let body = &mut self.body;
        let installed = self
            .shelf
            .install(by, file, |package, action| body.perform(package, action));
        self.settle(installed)
    }

    fn enforce(&mut self, list: &[u8]) -> Result<(), Refusal> {
        let next = match self.registry.apply(list) {
            Err(mayoli_modules::Error::Version) => return Ok(()),
            next => next.map_err(failed)?,
        };
        if self.unfinished.as_ref().is_some_and(|unfinished| {
            let pending = self.registry.apply(unfinished);
            unfinished != list && pending.and_then(|pending| pending.apply(list)).is_err()
        }) {
            return Err(Refusal::Failed(UNFINISHED.to_owned()));
        }
        let stored = self.body.store_notices(list);
        let body = &mut self.body;
        let enforced = self
            .shelf
            .enforce(&next, |package, action| body.perform(package, action))
            .and(stored.then_some(()).ok_or(mayoli_modules::Error::Space));
        if let Err(refusal) = self.settle(enforced) {
            self.unfinished = Some(list.to_vec());
            return Err(refusal);
        }
        (self.registry, self.unfinished) = (next, None);
        Ok(())
    }

    fn link_to(&self, host: Identity, network: Network) -> Option<VoiceLink> {
        let (device, identity) = self.host?;
        (identity == host).then_some(VoiceLink {
            host: device,
            route: network.into(),
        })
    }

    fn status(&self) -> Status {
        let access = self.shelf.access();
        let state = self.shelf.current().snapshot();
        let host = self.host.map(|(_, identity)| identity);
        Status {
            home: self.home,
            devices: self.controllers.iter().map(|(_, id)| *id).collect(),
            asking: self.asking.as_ref().map(|(_, identity)| *identity),
            host,
            networks: [Network::Lan, Network::Tailscale]
                .into_iter()
                .filter(|&network| {
                    host.and_then(|host| self.link_to(host, network))
                        .is_some_and(|link| access.allows(link))
                })
                .collect(),
            revision: access.revision(),
            answering: self.answering().map(|voice| voice.link.route.into()),
            trouble: self.trouble().map(|error| error.to_string()),
            listening: state.mic == MicState::Open,
            playing: self.shelf.is_playing(),
            incident: state.incident.is_some(),
            games: self.shelf.slots().filter_map(Shelved::of).collect(),
            next: self.shelf.next().to_owned(),
            reduced_motion: self.reduced_motion,
            notices: self.registry.revision(),
        }
    }

    fn invited(&self, route: Route) -> Option<(VoiceLink, Identity, [u8; 32])> {
        let (host, identity) = self.host?;
        let link = VoiceLink { host, route };
        let game = self.game_to_hear()?;
        (self.voice.is_none() && self.shelf.access().allows(link)).then_some((link, identity, game))
    }

    fn answering(&self) -> Option<&Voice> {
        let connected = self.shelf.current().snapshot().connected;
        let voice = self.voice.as_ref();
        voice.filter(|voice| connected == Some(voice.link))
    }

    fn review(&mut self) {
        let access = self.shelf.access();
        let known = self.controllers.len();
        self.controllers
            .retain(|(device, _)| access.controllers().contains(device));
        self.host
            .take_if(|(device, _)| access.host() != Some(*device));
        if known > 0 && self.controllers.is_empty() {
            (self.shown, self.asking) = (None, None);
            self.body.show_code(None);
        }
        let (playing, game) = (self.shelf.is_playing(), self.game_to_hear());
        let Some(voice) = &mut self.voice else { return };
        let ended = std::mem::replace(&mut voice.engaged, playing) && !playing;
        if ended || game != Some(voice.game) || !self.shelf.access().allows(voice.link) {
            self.release_voice();
        }
    }

    fn release_voice(&mut self) {
        let voice = self.voice.as_mut().filter(|voice| !voice.released);
        let Some(voice) = voice else { return };
        voice.released = true;
        drop(voice.stream.shutdown(Shutdown::Both));
        let link = voice.link;
        self.lose(link);
    }

    fn lose(&mut self, link: VoiceLink) {
        self.advance(Event::LinkLost {
            link,
            cause: LinkFailure::Disconnected,
        });
    }

    fn hear(&mut self, heard: Result<Event, Error>) -> bool {
        let voice = self.voice.as_mut().filter(|voice| !voice.released);
        let Some(voice) = voice else { return false };
        let event = match heard {
            Err(Error::Link) => return false,
            Err(error) => {
                self.trouble = Some((voice.link.host, error));
                if let Some(rehearsal) = voice.rehearsal.take() {
                    drop(rehearsal.send(Err(Refusal::Failed(error.to_string()))));
                }
                let link = voice.link;
                self.lose(link);
                return true;
            }
            Ok(event @ Event::HostReady(_)) => {
                self.trouble = None;
                event
            }
            Ok(event) => {
                if let Some(rehearsal) = voice.rehearsal.take() {
                    let failure = match event {
                        Event::HostProposal(_) => None,
                        Event::HostOutOfMemory { .. } => Some(Error::OutOfMemory),
                        _ => Some(Error::Malformed),
                    };
                    let result =
                        failure.map_or(Ok(()), |error| Err(Refusal::Failed(error.to_string())));
                    drop(rehearsal.send(result));
                    return true;
                }
                event
            }
        };
        self.advance(event);
        true
    }

    fn lose_voice(&mut self) {
        if let Some(voice) = self.voice.take() {
            self.lose(voice.link);
        }
    }
}

pub fn serve<B: Body>(robot: &Mutex<Robot<B>>, stream: TcpStream) -> Result<(), Error> {
    deadlines(&stream, TRANSFER_LIMIT).map_err(|_| Error::Link)?;
    match Purpose::hear(&stream)? {
        Purpose::Control => control(robot, &stream),
        Purpose::Voice(route) => voice(robot, stream, route),
        purpose => meet(robot, &stream, purpose),
    }
}

fn meet<B: Body>(
    robot: &Mutex<Robot<B>>,
    stream: &TcpStream,
    purpose: Purpose,
) -> Result<(), Error> {
    let (secret, code) = {
        let robot = lock(robot);
        (robot.secret.clone(), robot.code_for(purpose))
    };
    let code = code.ok_or(Error::Link)?;
    let mut channel = Channel::welcome(stream, purpose, &secret, &code)?;
    let outcome = lock(robot).greet(&code, channel.peer());
    let reply = Reply {
        outcome,
        status: None,
    };
    channel.send(&reply, &[])
}

fn control<B: Body>(robot: &Mutex<Robot<B>>, stream: &TcpStream) -> Result<(), Error> {
    let secret = lock(robot).secret.clone();
    let mut channel = Channel::answer(stream, &secret)?;
    let peer = channel.peer();
    loop {
        let known = lock(robot).controller(peer).is_some();
        let limit = if known { MAX_FILE_BYTES } else { 0 };
        let (request, file) = channel.receive(limit)?;
        let rehearsed = match request {
            Request::Rehearse => rehearse(robot, peer),
            _ => Ok(()),
        };
        let mut reply = lock(robot).answer(peer, request, file);
        reply.outcome = reply.outcome.and_then(|done| rehearsed.map(|()| done));
        channel.send(&reply, &[])?;
    }
}

fn rehearse<B: Body>(robot: &Mutex<Robot<B>>, peer: Identity) -> Result<(), Refusal> {
    let (answered, answer) = channel();
    let broken = |error: Error| Refusal::Failed(error.to_string());
    let (action, recording, target, stream) = {
        let mut robot = lock(robot);
        if robot.controller(peer).is_none() {
            return Err(Refusal::Denied);
        }
        if robot.shelf.is_playing() {
            return Err(Refusal::Playing);
        }
        let trouble = robot.trouble().map_or(Refusal::NoHost, broken);
        let next = robot.shelf.slot(robot.shelf.next());
        let next = next.ok_or(Refusal::NoHost)?;
        if let Some(Block::Recalled { reason } | Block::Incompatible { reason, .. }) = next.block()
        {
            return Err(Refusal::Failed(format!("Jeu bloqué : {reason}")));
        }
        let package = next.active().ok_or(Refusal::NoHost)?;
        let voice = robot.answering().ok_or(trouble)?;
        if voice.rehearsal.is_some() {
            return Err(broken(Error::Busy));
        }
        let capabilities = mayoli_core::TargetCapabilities::full_robot();
        let (action, recording) =
            Recording::rehearsal(package, voice.link, capabilities).map_err(broken)?;
        let voice = robot.voice.as_mut().ok_or(Refusal::NoHost)?;
        voice.rehearsal = Some(answered);
        (
            action,
            recording,
            voice.target.clone(),
            voice.stream.clone(),
        )
    };
    let sent = lock(&target).send(action, "", &recording, &*stream);
    let result = sent.map_err(broken).and_then(|()| {
        answer
            .recv_timeout(DECISION_LIMIT)
            .unwrap_or(Err(Refusal::NoHost))
    });
    lock(robot).release_voice();
    result
}

fn voice<B: Body>(robot: &Mutex<Robot<B>>, stream: TcpStream, route: Route) -> Result<(), Error> {
    let (secret, invited) = {
        let robot = lock(robot);
        (robot.secret.clone(), robot.invited(route))
    };
    let (link, host, game) = invited.ok_or(Error::Link)?;
    let broken = |_| Error::Link;
    let mut hello = [0; 48];
    (&stream).read_exact(&mut hello).map_err(broken)?;
    let (waiting, answer) = TargetLink::accept(&secret, &host.key(), link, game, &hello)?;
    (&stream).write_all(&answer).map_err(broken)?;
    let mut confirmation = [0; 16];
    (&stream).read_exact(&mut confirmation).map_err(broken)?;
    let target = Arc::new(Mutex::new(waiting.finish(&confirmation)?));
    stream
        .set_read_timeout(Some(PRESENCE_LIMIT))
        .map_err(broken)?;
    let stream = Arc::new(stream);
    {
        let mut robot = lock(robot);
        if robot.invited(route) != Some((link, host, game)) {
            return Err(Error::Link);
        }
        robot.voice = Some(Voice {
            link,
            game,
            stream: stream.clone(),
            target: target.clone(),
            engaged: false,
            released: false,
            rehearsal: None,
        });
    }
    let mut frame = [0; FRAME];
    while (&*stream).read_exact(&mut frame).is_ok() {
        let heard = lock(&target).result(&frame);
        if !lock(robot).hear(heard) {
            break;
        }
    }
    lock(robot).lose_voice();
    Ok(())
}
