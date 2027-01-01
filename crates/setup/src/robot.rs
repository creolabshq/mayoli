mod voice;

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::io;

use mayoli_core::{
    Access, AccessEvent, Action, CODE_LIFETIME_MS, CodeId, Configuration, Core, CriticalIncident,
    DeviceId, DrawStrategy, Event, HeadMotion, LinkFailure, ListenId, MicState, PhaseKind,
    QuizConfig, Reauthenticated, Route, StepNotice, StepOutput, TargetCapabilities, TurnStageKind,
    VoiceLink,
};
use mayoli_modules::{Block, Error, Hex, Package, Registry, Slot, Target, quiz::Settings};
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroize;

use crate::Trouble;
use crate::channel::Purpose;
use crate::wire::{
    Candidate, Device, Envelope, HostTrouble, Install, Installed, Invitation, Limits, NETWORKS,
    Network, Request, Routes, Status, Trial, voice_link,
};

use voice::Voice;
pub use voice::{Heard, Turn};

const ATTEMPTS: u8 = 3;
const TRIAL_MS: u64 = 60_000;
const LONGEST_NAME: usize = 40;

type Setup = (u64, Option<[u8; 32]>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum File<'a> {
    Record,
    Notices,
    Staged(&'a str),
}

pub trait Board: Send + 'static {
    fn now_ms(&self) -> u64;
    fn show_code(&mut self, code: Option<&str>);
    fn join_wifi(&mut self, ssid: &str, password: &str) -> Option<String>;
    fn store(&mut self, file: File<'_>, bytes: &[u8]) -> io::Result<()>;
    fn promote(&mut self, game: &str) -> io::Result<()>;
    fn erase_game(&mut self, game: &str) -> io::Result<()>;
    fn perform(&mut self, game: &Package<'_>, action: Action) -> Result<(), Error>;
}

#[derive(Clone, Copy)]
pub struct Profile {
    pub capabilities: TargetCapabilities,
    pub draw: DrawStrategy,
    pub file: usize,
    pub storage: usize,
    pub fuel: u64,
    pub mayoli_key: [u8; 32],
}

#[derive(Default)]
pub struct Stored {
    pub record: Option<Vec<u8>>,
    pub notices: Option<Vec<u8>>,
    pub games: Vec<Cow<'static, [u8]>>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    secret: [u8; 32],
    devices: Vec<Device>,
    last_device: u16,
    host: Option<u16>,
    routes: Routes,
    next: Option<String>,
    settings: BTreeMap<String, Settings>,
    authors: BTreeMap<String, Hex>,
    calm: bool,
    address: Option<String>,
}

impl Drop for Record {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

struct Window {
    id: CodeId,
    code: String,
    host: Option<DeviceId>,
    attempts: u8,
    issued_ms: u64,
    candidate: Option<Candidate>,
}

struct Shelf {
    id: String,
    slot: Slot<'static>,
    supplied: bool,
}

trait Gate {
    fn access(&self) -> &Access;
    fn enter(&mut self, event: AccessEvent) -> Option<StepOutput>;
}

impl Gate for Core {
    fn access(&self) -> &Access {
        self.access()
    }

    fn enter(&mut self, event: AccessEvent) -> Option<StepOutput> {
        Some(self.handle(Event::Access(event)))
    }
}

impl Gate for Slot<'_> {
    fn access(&self) -> &Access {
        self.access()
    }

    fn enter(&mut self, event: AccessEvent) -> Option<StepOutput> {
        self.handle(Event::Access(event))
    }
}

#[derive(Default)]
struct Codes(u32);

impl Codes {
    fn next(&mut self) -> CodeId {
        self.0 += 1;
        CodeId(self.0)
    }
}

fn access_events(record: &Record, access: &Access, codes: &mut Codes) -> Vec<AccessEvent> {
    let controllers: Vec<_> = record.devices.iter().filter(|d| d.controller).collect();
    let Some(first) = controllers.first() else {
        return vec![AccessEvent::ConfirmedLocalReset];
    };
    let by = Reauthenticated(DeviceId(first.id));
    let configure = |change| AccessEvent::Configure { by, change };
    let mut events = Vec::new();
    for device in &controllers {
        let id = DeviceId(device.id);
        if !access.controllers().contains(&id) {
            let code = codes.next();
            events.push(AccessEvent::PairingGesture(code));
            events.push(AccessEvent::PairController {
                device: id,
                code,
                approved_by: access.controllers().get(0).copied().map(Reauthenticated),
            });
            return events;
        }
    }
    for id in access.controllers() {
        if !controllers.iter().any(|device| device.id == id.0) {
            events.push(configure(Configuration::Remove(*id)));
        }
    }
    let host = record.host.map(DeviceId);
    if access.host() != host {
        match (host, access.host()) {
            (Some(host), _) if access.controllers().contains(&host) => {
                events.push(configure(Configuration::SelectHost(host)));
            }
            (Some(host), _) => {
                let invitation = codes.next();
                events.push(configure(Configuration::InviteHost { host, invitation }));
                events.push(AccessEvent::HostConfirmed { host, invitation });
            }
            (None, Some(old)) => events.push(configure(Configuration::Remove(old))),
            (None, None) => {}
        }
        return events;
    }
    if let Some(host) = record.host {
        for network in NETWORKS {
            let link = voice_link(host, network);
            match (record.routes.allows(network), access.allows(link)) {
                (true, false) => events.push(configure(Configuration::Authorize {
                    link,
                    revision: access.revision(),
                })),
                (false, true) => events.push(configure(Configuration::Revoke(link))),
                _ => {}
            }
        }
    }
    events
}

fn align(gate: &mut impl Gate, record: &Record, codes: &mut Codes) -> Vec<Action> {
    let mut actions = Vec::new();
    loop {
        let events = access_events(record, gate.access(), codes);
        if events.is_empty() {
            return actions;
        }
        for event in events {
            let Some(step) = gate.enter(event) else {
                return actions;
            };
            actions.extend(step.actions.iter().copied());
            if step.notice.is_some() || event == AccessEvent::ConfirmedLocalReset {
                return actions;
            }
        }
    }
}

fn playing(slot: &Slot<'_>) -> bool {
    !matches!(
        slot.snapshot().phase,
        PhaseKind::Booting | PhaseKind::Resting
    )
}

fn at_rest(slot: &Slot<'_>) -> bool {
    !playing(slot) && slot.snapshot().stage == TurnStageKind::Idle && slot.active_core().is_some()
}

fn only_stops(action: &Action) -> bool {
    matches!(
        action,
        Action::CloseMic { .. }
            | Action::ClearExchange { .. }
            | Action::StopSending
            | Action::StopSpeech
            | Action::AlertAdult(_)
    )
}

fn queue<'a>(
    waiting: &mut VecDeque<Action>,
    voice: &mut Voice,
    actions: impl IntoIterator<Item = &'a Action>,
) {
    for action in actions {
        voice.follow(action);
        waiting.push_back(*action);
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct VoiceCall {
    pub link: VoiceLink,
    pub host: PublicKey,
    pub game: [u8; 32],
}

pub(crate) enum Entry {
    Accepted,
    AwaitApproval,
}

pub struct Robot<B> {
    board: B,
    profile: Profile,
    record: Record,
    codes: Codes,
    gate: Core,
    window: Option<Window>,
    registry: Registry,
    unfinished_recall: Option<Vec<u8>>,
    unsaved: bool,
    stuck: bool,
    host_trouble: Option<HostTrouble>,
    trial: Option<Trial>,
    trial_ms: u64,
    tried: Setup,
    shelves: Vec<Shelf>,
    supplied: usize,
    unfinished: Option<Slot<'static>>,
    current: Option<String>,
    actions: VecDeque<Action>,
    voice: Voice,
}

impl<B: Board> Robot<B> {
    pub fn open(mut board: B, profile: Profile, stored: Stored) -> Result<Self, Trouble> {
        let mut registry = Registry::new(profile.mayoli_key, Target::K151);
        if let Some(notices) = &stored.notices {
            registry = registry.apply(notices)?;
        }
        let record = match &stored.record {
            Some(bytes) => serde_json::from_slice(bytes).map_err(|_| Trouble::Storage)?,
            None => {
                let record = Record {
                    secret: StaticSecret::random().to_bytes(),
                    devices: Vec::new(),
                    last_device: 0,
                    host: None,
                    routes: Routes::default(),
                    next: None,
                    settings: BTreeMap::new(),
                    authors: BTreeMap::new(),
                    calm: false,
                    address: None,
                };
                save(&mut board, &record)?;
                record
            }
        };
        let gate = Core::new(QuizConfig::v1_preset(), profile.capabilities, profile.draw)
            .map_err(|_| Trouble::Capability)?;
        let mut robot = Self {
            board,
            profile,
            record,
            codes: Codes::default(),
            gate,
            window: None,
            registry,
            unfinished_recall: None,
            unsaved: false,
            stuck: false,
            host_trouble: None,
            trial: None,
            trial_ms: 0,
            tried: Setup::default(),
            shelves: Vec::new(),
            supplied: 0,
            unfinished: None,
            current: None,
            actions: VecDeque::new(),
            voice: Voice::default(),
        };
        align(&mut robot.gate, &robot.record, &mut robot.codes);
        for game in stored.games {
            let supplied = match game {
                Cow::Borrowed(bytes) => bytes.len(),
                Cow::Owned(_) => 0,
            };
            robot.supplied += supplied;
            let restored = Slot::restore(
                game,
                profile.capabilities,
                profile.draw,
                robot.slot_limits(),
                robot.registry.clone(),
            );
            if let Ok(slot) = restored {
                robot.shelve(slot, supplied > 0)?;
            }
        }
        robot.keep_next();
        robot.current = robot.record.next.clone();
        robot.event(Event::Ready)?;
        Ok(robot)
    }

    pub fn board(&mut self) -> &mut B {
        &mut self.board
    }

    pub fn key(&self) -> PublicKey {
        PublicKey::from(&self.secret())
    }

    pub fn voice_host(&self) -> Option<u16> {
        self.record.host
    }

    pub fn secret(&self) -> StaticSecret {
        self.record.secret.into()
    }

    pub fn voice_call(&self, route: Route) -> Option<VoiceCall> {
        let id = self.record.host?;
        let link = VoiceLink {
            host: DeviceId(id),
            route,
        };
        let host = self.record.devices.iter().find(|device| device.id == id)?;
        let slot = if self.is_playing() {
            self.playing_slot()
        } else {
            self.next_slot()
        };
        let game = slot?.active()?.fingerprint();
        self.gate.access().allows(link).then(|| VoiceCall {
            link,
            host: host.key.0.into(),
            game,
        })
    }

    pub fn host_failed(&mut self, link: VoiceLink, trouble: HostTrouble) -> Result<(), Trouble> {
        if self.rehearsing() {
            self.rehearsed(Err(trouble));
        }
        self.host_trouble = Some(trouble);
        self.event(Event::LinkLost {
            link,
            cause: LinkFailure::Disconnected,
        })
    }

    fn setup(&self) -> Setup {
        let game = self.next_slot().and_then(Slot::active);
        let revision = self.gate.access().revision();
        (revision, game.map(Package::fingerprint))
    }

    fn trial(&self) -> Option<Trial> {
        self.trial.filter(|_| self.tried == self.setup())
    }

    pub fn rehearsing(&self) -> bool {
        self.trial() == Some(Trial::Running)
    }

    pub fn rehearsed(&mut self, result: Result<(), HostTrouble>) {
        self.trial = Some(result.map_or_else(Trial::Failed, |()| Trial::Passed));
    }

    fn connected(&self) -> Option<VoiceLink> {
        let mut slots = self.shelves.iter().map(|shelf| &shelf.slot);
        slots.find_map(|slot| slot.snapshot().connected)
    }

    fn rehearse(&mut self) -> Result<(), Trouble> {
        if self.is_playing() {
            return Err(Trouble::Playing);
        }
        self.connected().ok_or(Trouble::Host)?;
        self.trial = Some(Trial::Running);
        self.trial_ms = self.board.now_ms();
        self.tried = self.setup();
        Ok(())
    }

    fn slot_limits(&self) -> mayoli_modules::Limits {
        mayoli_modules::Limits {
            file: self.profile.file,
            storage: self.profile.storage,
            fuel: self.profile.fuel,
        }
    }

    fn shelve(&mut self, mut slot: Slot<'static>, supplied: bool) -> Result<(), Trouble> {
        let (id, author) = slot
            .active()
            .map(|game| (game.manifest().id.clone(), Hex(game.author_key())))
            .ok_or(Trouble::Launch)?;
        self.record.authors.insert(id.clone(), author);
        self.brief(&mut slot);
        let settings = self.record.settings.get(&id);
        if let Some(settings) = settings.filter(|_| slot.settings().is_some()) {
            slot.configure(QuizConfig::try_from(*settings)?);
        }
        match self.shelves.iter_mut().find(|shelf| shelf.id == id) {
            Some(shelf) => (shelf.slot, shelf.supplied) = (slot, supplied),
            None => self.shelves.push(Shelf { id, slot, supplied }),
        }
        Ok(())
    }

    fn brief(&mut self, slot: &mut Slot<'_>) {
        slot.handle(Event::TimeAdvanced {
            now_ms: self.board.now_ms(),
        });
        align(slot, &self.record, &mut self.codes);
    }

    fn keep_next(&mut self) {
        let mut playable = self.shelves.iter().filter(|s| s.slot.block().is_none());
        let next = self.record.next.as_deref();
        if !playable
            .clone()
            .any(|shelf| Some(shelf.id.as_str()) == next)
        {
            self.record.next = playable.next().map(|shelf| shelf.id.clone());
        }
    }

    fn save(&mut self) -> Result<(), Trouble> {
        let saved = save(&mut self.board, &self.record);
        self.unsaved = saved.is_err();
        saved
    }

    fn slot(&self, id: &str) -> Option<&Slot<'static>> {
        let shelf = self.shelves.iter().find(|shelf| shelf.id == id)?;
        Some(&shelf.slot)
    }

    pub fn playing_slot(&self) -> Option<&Slot<'static>> {
        self.slot(self.current.as_deref()?)
    }

    pub fn next_slot(&self) -> Option<&Slot<'static>> {
        self.slot(self.record.next.as_deref()?)
    }

    pub fn is_playing(&self) -> bool {
        self.playing_slot().is_some_and(playing)
    }

    pub fn is_idle(&self) -> bool {
        self.unfinished.is_none() && self.shelves.iter().all(|shelf| at_rest(&shelf.slot))
    }

    fn tick(&mut self) {
        let clock = Event::TimeAdvanced {
            now_ms: self.board.now_ms(),
        };
        self.tell_gate(clock);
        self.broadcast(clock);
        if self.window.as_ref().is_some_and(|w| self.expired(w)) {
            self.close_window();
        }
        if self.unsaved {
            self.save().unwrap_or_default();
        }
        let waited = self.board.now_ms().saturating_sub(self.trial_ms);
        if self.rehearsing() && waited >= TRIAL_MS {
            self.rehearsed(Err(HostTrouble::Silent));
        }
        if self.stuck {
            self.stop_games().unwrap_or_default();
        } else {
            self.finish_launch().unwrap_or_default();
        }
    }

    fn tell_gate(&mut self, event: Event) -> Option<StepNotice> {
        self.gate.handle(event).notice
    }

    fn broadcast(&mut self, event: Event) {
        for shelf in &mut self.shelves {
            let known = shelf.slot.snapshot().incident;
            if known.is_some_and(|incident| event == Event::CriticalIncident(incident)) {
                continue;
            }
            let step = shelf.slot.handle(event);
            if self.current.as_deref() == Some(&shelf.id) {
                let actions = step.iter().flat_map(|step| &step.actions);
                queue(&mut self.actions, &mut self.voice, actions);
            }
        }
    }

    pub fn event(&mut self, event: Event) -> Result<(), Trouble> {
        self.tick();
        match event {
            Event::HostReady(_) => self.host_trouble = None,
            Event::LinkLost { .. } if self.rehearsing() => {
                self.rehearsed(Err(HostTrouble::Silent));
            }
            _ => {}
        }
        match event {
            Event::HostReady(_) | Event::LinkLost { .. } => {
                self.broadcast(event);
                return self.share_alert(None);
            }
            Event::ProtectionRestored | Event::CriticalIncident(_) => {
                self.broadcast(event);
                self.tell_gate(event);
                return self.follow_gate();
            }
            Event::WakeGesture if self.is_idle() => {
                self.current.clone_from(&self.record.next);
                self.trial = self.trial.filter(|trial| *trial != Trial::Running);
            }
            _ => {}
        }
        self.tell_current(event);
        self.share_alert(None)
    }

    fn tell_current(&mut self, event: Event) {
        let current = self.current.as_deref();
        let shelf = self
            .shelves
            .iter_mut()
            .find(|shelf| Some(shelf.id.as_str()) == current);
        if let Some(step) = shelf.and_then(|shelf| shelf.slot.handle(event)) {
            queue(&mut self.actions, &mut self.voice, &step.actions);
        }
    }

    fn share_alert(&mut self, raised: Option<CriticalIncident>) -> Result<(), Trouble> {
        let mut incidents = self.shelves.iter().map(|s| s.slot.snapshot().incident);
        let raised = raised.or_else(|| incidents.find_map(|incident| incident));
        match raised {
            Some(incident) if self.gate.snapshot().incident.is_none() => {
                let event = Event::CriticalIncident(incident);
                self.broadcast(event);
                self.tell_gate(event);
                self.follow_gate()
            }
            _ => Ok(()),
        }
    }

    pub fn mic_closed(&mut self, listen_id: ListenId) {
        let current = self.current.as_deref();
        for shelf in &mut self.shelves {
            if Some(shelf.id.as_str()) == current {
                if let Some(step) = shelf.slot.mic_closed(listen_id) {
                    queue(&mut self.actions, &mut self.voice, &step.actions);
                }
            }
        }
    }

    pub fn next_action(&mut self) -> Option<Action> {
        loop {
            match self.actions.pop_front()? {
                Action::Express(_) if self.record.calm => {}
                Action::HeadMotion {
                    action_id,
                    motion: HeadMotion::Nod | HeadMotion::Tilt,
                } if self.record.calm => self.tell_current(Event::ActionCompleted { action_id }),
                action => return Some(action),
            }
        }
    }

    pub fn pairing_gesture(&mut self) -> Result<(), Trouble> {
        self.open_window(None).map(drop)
    }

    pub fn withdraw_voice(&mut self) -> Result<(), Trouble> {
        self.tick();
        self.tell_gate(Event::Access(AccessEvent::RevokeVoiceLocally));
        self.follow_gate()
    }

    pub fn reset(&mut self) -> Result<(), Trouble> {
        self.tick();
        self.close_window();
        self.tell_gate(Event::Access(AccessEvent::ConfirmedLocalReset));
        self.record.address = None;
        self.follow_gate()
    }

    fn follow_gate(&mut self) -> Result<(), Trouble> {
        let access = self.gate.access();
        let host = access.host();
        self.record.devices.retain(|device| {
            let id = DeviceId(device.id);
            access.controllers().contains(&id) || host == Some(id)
        });
        let chosen = host.map(|id| id.0);
        if self.record.host != chosen {
            (self.record.host, self.host_trouble, self.trial) = (chosen, None, None);
        }
        let allows = |network| host.is_some_and(|id| access.allows(voice_link(id.0, network)));
        self.record.routes = Routes {
            lan: allows(Network::Lan),
            tailscale: allows(Network::Tailscale),
        };
        for shelf in &mut self.shelves {
            let actions = align(&mut shelf.slot, &self.record, &mut self.codes);
            if self.current.as_deref() == Some(&shelf.id) {
                queue(&mut self.actions, &mut self.voice, &actions);
            }
        }
        self.save()
    }

    fn enter(&mut self, event: AccessEvent) -> Result<(), Trouble> {
        match self.tell_gate(Event::Access(event)) {
            None => Ok(()),
            Some(StepNotice::ControllerLimitReached) => Err(Trouble::Full),
            Some(_) => Err(Trouble::Outdated),
        }
    }

    fn configure(&mut self, by: u16, change: Configuration) -> Result<(), Trouble> {
        self.enter(AccessEvent::Configure {
            by: Reauthenticated(DeviceId(by)),
            change,
        })?;
        self.follow_gate()
    }

    fn open_window(&mut self, invited_by: Option<u16>) -> Result<(), Trouble> {
        self.tick();
        self.close_window();
        let id = self.codes.next();
        let mut random = [0; 4];
        getrandom::getrandom(&mut random).map_err(|_| Trouble::Storage)?;
        let code = format!("{:06}", u32::from_le_bytes(random) % 1_000_000);
        let host = match invited_by {
            Some(by) => {
                let host = DeviceId(self.new_device());
                self.enter(AccessEvent::Configure {
                    by: Reauthenticated(DeviceId(by)),
                    change: Configuration::InviteHost {
                        host,
                        invitation: id,
                    },
                })?;
                Some(host)
            }
            None => {
                self.enter(AccessEvent::PairingGesture(id))?;
                self.board.show_code(Some(&code));
                None
            }
        };
        self.window = Some(Window {
            id,
            code,
            host,
            attempts: ATTEMPTS,
            issued_ms: self.board.now_ms(),
            candidate: None,
        });
        Ok(())
    }

    pub(crate) fn turn_away(&mut self, key: &Hex) {
        let candidate = self.window.as_ref().and_then(|w| w.candidate.as_ref());
        if candidate.is_some_and(|candidate| candidate.key == *key) {
            self.close_window();
        }
    }

    fn close_window(&mut self) {
        if self.window.take().is_some_and(|w| w.host.is_none()) {
            self.board.show_code(None);
        }
    }

    fn expired(&self, window: &Window) -> bool {
        self.board.now_ms().saturating_sub(window.issued_ms) >= CODE_LIFETIME_MS
    }

    fn new_device(&mut self) -> u16 {
        self.record.last_device = self.record.last_device.wrapping_add(1);
        self.record.last_device
    }

    pub(crate) fn take_attempt(&mut self, purpose: Purpose) -> Option<(CodeId, String)> {
        self.tick();
        let window = self.window.as_mut()?;
        if window.host.is_some() != (purpose == Purpose::Host) || window.candidate.is_some() {
            return None;
        }
        window.attempts = window.attempts.checked_sub(1)?;
        Some((window.id, window.code.clone()))
    }

    pub(crate) fn introduce(
        &mut self,
        code: CodeId,
        key: Hex,
        name: &str,
    ) -> Result<Entry, Trouble> {
        self.tick();
        let window = self
            .window
            .as_mut()
            .filter(|window| window.id == code && window.candidate.is_none())
            .ok_or(Trouble::Refused)?;
        let controller = window.host.is_none();
        if self.record.devices.iter().any(|device| device.key == key) {
            self.close_window();
            return if controller && self.controller(&key).is_some() {
                Ok(Entry::Accepted)
            } else {
                Err(Trouble::Refused)
            };
        }
        let name = name
            .chars()
            .filter(|c| !c.is_control())
            .take(LONGEST_NAME)
            .collect();
        window.candidate = Some(Candidate {
            name,
            key,
            controller,
        });
        if controller && self.gate.access().controllers().is_empty() {
            self.approve(key, None)?;
            return Ok(Entry::Accepted);
        }
        Ok(Entry::AwaitApproval)
    }

    pub(crate) fn admitted(&mut self, key: &Hex) -> Result<bool, Trouble> {
        self.tick();
        if self.record.devices.iter().any(|device| device.key == *key) {
            return Ok(true);
        }
        let waiting = self
            .window
            .as_ref()
            .and_then(|window| window.candidate.as_ref())
            .is_some_and(|candidate| candidate.key == *key);
        waiting.then_some(false).ok_or(Trouble::Refused)
    }

    fn approve(&mut self, key: Hex, by: Option<u16>) -> Result<(), Trouble> {
        let window = self
            .window
            .take_if(|w| w.candidate.as_ref().is_some_and(|c| c.key == key))
            .ok_or(Trouble::Outdated)?;
        let Some(candidate) = window.candidate else {
            return Err(Trouble::Outdated);
        };
        let id = match window.host {
            Some(host) => {
                self.enter(AccessEvent::HostConfirmed {
                    host,
                    invitation: window.id,
                })?;
                host.0
            }
            None => {
                self.board.show_code(None);
                let device = self.new_device();
                self.enter(AccessEvent::PairController {
                    device: DeviceId(device),
                    code: window.id,
                    approved_by: by.map(|id| Reauthenticated(DeviceId(id))),
                })?;
                device
            }
        };
        self.record.devices.push(Device {
            id,
            name: candidate.name,
            key,
            controller: candidate.controller,
        });
        self.follow_gate()
    }

    fn controller(&self, key: &Hex) -> Option<u16> {
        self.record
            .devices
            .iter()
            .find(|device| device.controller && device.key == *key)
            .map(|device| device.id)
    }

    fn check_change(
        &self,
        id: &str,
        expected: Option<Hex>,
        interrupt: bool,
    ) -> Result<(), Trouble> {
        let installed = self
            .slot(id)
            .and_then(Slot::active)
            .map(|game| Hex(game.fingerprint()));
        if installed != expected {
            return Err(Trouble::Changed);
        }
        if self.unfinished_recall.is_some() {
            return Err(Trouble::Launch);
        }
        if self.is_playing() && !interrupt {
            return Err(Trouble::Playing);
        }
        Ok(())
    }

    fn occupied(&self) -> usize {
        let imported = self.shelves.iter().filter(|shelf| !shelf.supplied);
        let games = imported.filter_map(|shelf| shelf.slot.active());
        self.supplied + games.map(|game| game.bytes().len()).sum::<usize>()
    }

    fn check_install(&self, install: &Install) -> Result<(), Trouble> {
        self.check_change(&install.id, install.expected, install.interrupt)?;
        if self.gate.snapshot().incident.is_some() {
            return Err(Trouble::Launch);
        }
        if install.size > self.profile.file {
            return Err(Trouble::Size);
        }
        if install.size > self.profile.storage.saturating_sub(self.occupied()) {
            return Err(Trouble::Space);
        }
        unblocked(self.registry.block(&install.fingerprint.0))
    }

    pub(crate) fn file_size(
        &mut self,
        key: &Hex,
        envelope: &Envelope,
    ) -> Result<Option<usize>, Trouble> {
        self.tick();
        self.controller(key).ok_or(Trouble::Access)?;
        if envelope.request.needs_consent() && !envelope.consent {
            return Err(Trouble::Consent);
        }
        match &envelope.request {
            Request::Install(install) => {
                self.check_install(install)?;
                Ok(Some(install.size))
            }
            Request::Notices { size } if *size > mayoli_modules::MAX_NOTICES_BYTES => {
                Err(Trouble::Size)
            }
            Request::Notices { size } => Ok(Some(*size)),
            _ => Ok(None),
        }
    }

    pub(crate) fn execute(
        &mut self,
        key: &Hex,
        request: Request,
        file: Vec<u8>,
    ) -> Result<Status, Trouble> {
        self.tick();
        let by = self.controller(key).ok_or(Trouble::Access)?;
        let done = self.carry_out(by, request, file);
        done.and(self.share_alert(None))?;
        Ok(self.status())
    }

    fn carry_out(&mut self, by: u16, request: Request, file: Vec<u8>) -> Result<(), Trouble> {
        match request {
            Request::Status => {}
            Request::JoinWifi { ssid, password } => self.join_wifi(&ssid, &password)?,
            Request::Approve(candidate) => self.approve(candidate, Some(by))?,
            Request::Refuse(candidate) => self.turn_away(&candidate),
            Request::InviteHost => self.open_window(Some(by))?,
            Request::SelectHost(host) => {
                self.configure(by, Configuration::SelectHost(DeviceId(host)))?;
            }
            Request::Authorize {
                host,
                network,
                revision,
            } => self.configure(
                by,
                Configuration::Authorize {
                    link: voice_link(host, network),
                    revision,
                },
            )?,
            Request::Revoke { host, network } => {
                if self.record.host == Some(host) {
                    self.configure(by, Configuration::Revoke(voice_link(host, network)))?;
                } else {
                    self.save()?;
                }
            }
            Request::RemoveDevice(device) => {
                if self.record.devices.iter().any(|d| d.id == device) {
                    self.configure(by, Configuration::Remove(DeviceId(device)))?;
                } else {
                    self.save()?;
                }
            }
            Request::Rehearse => self.rehearse()?,
            Request::RestoreProtection => self.event(Event::ProtectionRestored)?,
            Request::Install(install) => self.install(by, &install, file)?,
            Request::RemoveGame {
                id,
                expected,
                interrupt,
            } => self.remove_game(&id, expected, interrupt)?,
            Request::Next(id) => {
                unblocked(self.slot(&id).ok_or(Trouble::Changed)?.block())?;
                self.record.next = Some(id);
                self.save()?;
            }
            Request::Tune(id, settings) => {
                let config = QuizConfig::try_from(settings).map_err(|_| Trouble::Settings)?;
                let shelf = self
                    .shelves
                    .iter_mut()
                    .find(|shelf| shelf.id == id && shelf.slot.settings().is_some())
                    .ok_or(Trouble::Changed)?;
                shelf.slot.configure(config);
                self.record.settings.insert(id, settings);
                self.save()?;
            }
            Request::Calm(calm) => {
                self.record.calm = calm;
                self.save()?;
            }
            Request::Notices { .. } => self.learn_notices(&file)?,
        }
        Ok(())
    }

    fn join_wifi(&mut self, ssid: &str, password: &str) -> Result<(), Trouble> {
        if self.is_playing() {
            return Err(Trouble::Playing);
        }
        let address = self.board.join_wifi(ssid, password).ok_or(Trouble::Wifi)?;
        self.record.address = Some(address);
        self.save()
    }

    fn finish_launch(&mut self) -> Result<(), Trouble> {
        if let Some(slot) = &mut self.unfinished {
            slot.enforce(&self.registry, |game, action| {
                self.board.perform(game, action)
            })?;
        }
        self.unfinished = None;
        Ok(())
    }

    fn stop_games(&mut self) -> Result<(), Trouble> {
        self.finish_launch()?;
        self.stuck = true;
        for shelf in &mut self.shelves {
            if !at_rest(&shelf.slot) {
                self.actions.retain(only_stops);
                shelf.slot.stop(|game, action| {
                    self.voice.follow(&action);
                    self.board.perform(game, action)
                })?;
            }
        }
        self.stuck = false;
        Ok(())
    }

    fn install(&mut self, by: u16, install: &Install, file: Vec<u8>) -> Result<(), Trouble> {
        self.check_install(install)?;
        let id = &install.id;
        let mut slot = Slot::new(
            id,
            self.profile.capabilities,
            self.profile.draw,
            self.slot_limits(),
            self.registry.clone(),
        )?;
        let package = self.slot(id).unwrap_or(&slot).prepare(file.as_slice())?;
        if Hex(package.fingerprint()) != install.fingerprint {
            return Err(Trouble::Damaged);
        }
        let author = Hex(package.author_key());
        drop(package);
        if *self.record.authors.get(id).unwrap_or(&author) != author {
            return Err(Trouble::Author);
        }
        self.stop_games()?;
        self.board
            .store(File::Staged(id), &file)
            .map_err(|_| Trouble::Storage)?;
        self.brief(&mut slot);
        let by = Reauthenticated(DeviceId(by));
        let launched = slot.install(by, file, |game, action| self.board.perform(game, action));
        let alerted = self.share_alert(slot.snapshot().incident);
        if let Err(error) = launched {
            self.unfinished = Some(slot);
            return alerted.and(Err(error.into()));
        }
        alerted?;
        self.board.promote(id).map_err(|_| Trouble::Storage)?;
        self.shelve(slot, false)?;
        self.keep_next();
        self.save()
    }

    fn remove_game(&mut self, id: &str, expected: Hex, interrupt: bool) -> Result<(), Trouble> {
        self.check_change(id, Some(expected), interrupt)?;
        self.stop_games()?;
        self.board.erase_game(id).map_err(|_| Trouble::Storage)?;
        self.shelves.retain(|shelf| shelf.id != id);
        self.record.settings.remove(id);
        self.keep_next();
        self.save()
    }

    fn learn_notices(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        let next = match self.registry.apply(bytes) {
            Err(Error::Version) => return Ok(()),
            next => next?,
        };
        if let Some(unfinished) = &self.unfinished_recall {
            if unfinished != bytes {
                self.registry
                    .apply(unfinished)
                    .and_then(|pending| pending.apply(bytes))
                    .map_err(|_| Trouble::Launch)?;
            }
        }
        let stored = self.board.store(File::Notices, bytes);
        let mut enforced = Ok(());
        for shelf in &mut self.shelves {
            let was_playing = playing(&shelf.slot);
            let result = shelf.slot.enforce(&next, |game, action| {
                self.voice.follow(&action);
                self.board.perform(game, action)
            });
            if was_playing && !playing(&shelf.slot) {
                self.actions.retain(only_stops);
            }
            enforced = enforced.and(result);
        }
        self.keep_next();
        self.stuck |= enforced.is_err();
        self.unfinished_recall = Some(bytes.to_vec());
        stored.map_err(|_| Trouble::Storage)?;
        enforced?;
        (self.registry, self.unfinished_recall) = (next, None);
        Ok(())
    }

    fn status(&self) -> Status {
        let snapshot = self.playing_slot().map(Slot::snapshot);
        let window = self.window.as_ref();
        Status {
            devices: self.record.devices.clone(),
            host: self.record.host,
            routes: self.record.routes,
            revision: self.gate.access().revision(),
            answering: self.connected().map(|link| link.route.into()),
            host_trouble: self.host_trouble,
            trial: self.trial(),
            listening: snapshot.is_some_and(|s| s.mic == MicState::Open),
            playing: self.is_playing(),
            alert: self.gate.snapshot().incident.is_some(),
            address: self.record.address.clone(),
            candidate: window.and_then(|window| window.candidate.clone()),
            invitation: window
                .filter(|window| window.host.is_some() && window.candidate.is_none())
                .map(|window| Invitation {
                    code: window.code.clone(),
                    seconds: (CODE_LIFETIME_MS
                        .saturating_sub(self.board.now_ms().saturating_sub(window.issued_ms))
                        / 1000) as u32,
                }),
            games: self
                .shelves
                .iter()
                .filter_map(|shelf| Installed::of(&shelf.slot))
                .collect(),
            next: self.record.next.clone(),
            calm: self.record.calm,
            notices: self.registry.revision(),
            limits: Limits {
                file: clamp(self.profile.file),
                free: clamp(self.profile.storage.saturating_sub(self.occupied())),
                computes: self.profile.fuel > 0,
                motion: self.profile.capabilities.head_motion,
            },
        }
    }
}

pub(crate) fn unblocked(block: Option<Block<'_>>) -> Result<(), Trouble> {
    match block {
        Some(Block::Recalled { .. }) => Err(Trouble::Recalled),
        Some(Block::Incompatible { .. }) => Err(Trouble::Incompatible),
        None => Ok(()),
    }
}

fn clamp(bytes: usize) -> u32 {
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

fn save(board: &mut impl Board, record: &Record) -> Result<(), Trouble> {
    let bytes = serde_json::to_vec(record).map_err(|_| Trouble::Storage)?;
    board
        .store(File::Record, &zeroize::Zeroizing::new(bytes))
        .map_err(|_| Trouble::Storage)
}
