use std::io::Read;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mayoli_core::{Action, Event, LinkFailure, ListenId, RequestAttempt, VoiceLink};
use mayoli_host::Error;
use mayoli_host::line::{DECISION_LIMIT, PRESENCE_LIMIT, accept, hang_up, lock, timed_out};
use mayoli_host::link::{FRAME, Recording, TargetLink};
use mayoli_modules::{Hex, Slot};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use super::{Board, Robot};
use crate::Trouble;
use crate::channel::Line;
use crate::wire::{NETWORKS, voice_link};

pub struct Heard {
    pub samples: Zeroizing<Vec<i16>>,
    pub clipped: bool,
}

pub(crate) struct Visit {
    line: Line,
    link: Mutex<TargetLink>,
    route: VoiceLink,
}

impl Visit {
    pub fn answer(
        line: Line,
        secret: &StaticSecret,
        host: &PublicKey,
        links: &[VoiceLink],
    ) -> Result<Arc<Self>, Trouble> {
        let link = accept(line.stream(), secret, host, links)
            .map_err(|_| Trouble::Unreachable)?
            .map_err(|_| Trouble::Access)?;
        Ok(Arc::new(Self {
            line,
            route: link.voice_link(),
            link: Mutex::new(link),
        }))
    }

    pub fn read(&self) -> Result<[u8; FRAME], LinkFailure> {
        let mut frame = [0; FRAME];
        match self.line.stream().read_exact(&mut frame) {
            Ok(()) => Ok(frame),
            Err(error) if timed_out(&error) => Err(LinkFailure::PresenceExpired),
            Err(_) => Err(LinkFailure::Disconnected),
        }
    }

    pub fn understand(&self, frame: &[u8; FRAME], game: Option<Hex>) -> Result<Event, Error> {
        let mut link = lock(&self.link);
        if let Some(game) = game {
            link.select(game.0);
        }
        link.result(frame)
    }

    fn send(&self, action: Action, computed: &str, recording: &Recording) {
        let sent = lock(&self.link).send(action, computed, recording, self.line.stream());
        if sent.is_err_and(|error| error != Error::Interrupted) {
            hang_up(self.line.stream());
        }
    }
}

struct Asked {
    at_ms: u64,
    action: Action,
    computed: String,
    sent: bool,
    rehearsal: Option<Sender<Result<(), Trouble>>>,
}

#[derive(Default)]
pub(super) struct Voice {
    visit: Option<Arc<Visit>>,
    confirmed: Option<Hex>,
    seen: Option<(VoiceLink, u64)>,
    recording: Option<Arc<Recording>>,
    asked: Option<Asked>,
    engaged: bool,
    pub trouble: Option<Trouble>,
}

fn request(action: Action) -> Option<(VoiceLink, ListenId, RequestAttempt)> {
    match action {
        Action::RequestHostTurn(turn) => Some((turn.destination, turn.listen_id, turn.attempt)),
        Action::RequestPauseCommand {
            destination,
            listen_id,
            attempt,
        } => Some((destination, listen_id, attempt)),
        _ => None,
    }
}

fn decision(event: Event) -> Option<(VoiceLink, ListenId, RequestAttempt)> {
    match event {
        Event::HostProposal(proposal) => {
            Some((proposal.source, proposal.listen_id, proposal.attempt))
        }
        Event::HostMalformed {
            source,
            listen_id,
            attempt,
        }
        | Event::HostOutOfMemory {
            source,
            listen_id,
            attempt,
        } => Some((source, listen_id, attempt)),
        _ => None,
    }
}

impl Voice {
    pub fn follow(&mut self, action: &Action) {
        if let Some(recording) = &self.recording {
            recording.follow([action]);
        }
        if matches!(action, Action::StopSending | Action::ClearExchange { .. }) {
            self.recording = None;
            if self.asked.is_some() {
                self.release();
            }
        }
    }

    fn release(&mut self) {
        self.end_rehearsal(Err(Trouble::Host));
        self.asked = None;
        self.engaged = false;
        self.confirmed = None;
        if let Some(visit) = self.visit.take() {
            hang_up(visit.line.stream());
        }
    }

    fn hand_over(&mut self, asked: Asked) {
        if self.asked.is_some() {
            self.release();
        }
        self.engaged = asked.rehearsal.is_none();
        self.asked = Some(asked);
        self.deliver();
    }

    fn deliver(&mut self) {
        let (Some(visit), Some(asked), Some(recording)) =
            (&self.visit, &mut self.asked, &self.recording)
        else {
            return;
        };
        if self.confirmed.is_some() && !asked.sent {
            asked.sent = true;
            let (visit, recording) = (visit.clone(), recording.clone());
            let (action, computed) = (asked.action, std::mem::take(&mut asked.computed));
            thread::spawn(move || visit.send(action, &computed, &recording));
        }
    }

    fn end_rehearsal(&mut self, outcome: Result<(), Trouble>) -> bool {
        let asked = self.asked.take_if(|asked| asked.rehearsal.is_some());
        let Some(report) = asked.and_then(|asked| asked.rehearsal) else {
            return false;
        };
        self.recording = None;
        report.send(outcome).unwrap_or_default();
        true
    }

    pub fn give_way(&mut self) {
        if self.end_rehearsal(Err(Trouble::Playing)) {
            self.release();
        }
    }

    pub fn withdraw(&mut self, allows: impl Fn(VoiceLink) -> bool) {
        self.trouble = None;
        if self
            .visit
            .as_ref()
            .is_some_and(|visit| !allows(visit.route))
        {
            self.release();
            self.seen = None;
        }
    }
}

impl<B: Board> Robot<B> {
    pub(crate) fn voice_caller(&self) -> Option<(PublicKey, Vec<VoiceLink>)> {
        let host = self.record.host?;
        let device = self.record.devices.iter().find(|d| d.id == host)?;
        let allowed = NETWORKS
            .into_iter()
            .filter(|&network| self.record.routes.allows(network));
        let links = allowed.map(|network| voice_link(host, network));
        Some((device.key.0.into(), links.collect()))
    }

    pub(super) fn voice_shelf(&self) -> Option<&str> {
        match self.is_playing() {
            true => self.current.as_deref(),
            false => self.record.next.as_deref(),
        }
    }

    pub(super) fn voice_slot(&self) -> Option<&Slot<'static>> {
        self.slot(self.voice_shelf()?)
    }

    pub(crate) fn voice_game(&self) -> Option<Hex> {
        let game = self.voice_slot()?.active()?;
        Some(Hex(game.fingerprint()))
    }

    pub(crate) fn receive_host(&mut self, visit: &Arc<Visit>) -> Result<(), Trouble> {
        self.tick();
        if !self.gate.access().allows(visit.route) {
            return Err(Trouble::Access);
        }
        let elsewhere = |(link, _)| link != visit.route;
        if self.voice.visit.is_some() || self.voice.seen.is_some_and(elsewhere) {
            self.voice.release();
            self.lose_host(LinkFailure::Disconnected);
        }
        self.voice.visit = Some(visit.clone());
        Ok(())
    }

    fn is_current(&self, visit: &Arc<Visit>) -> bool {
        let current = self.voice.visit.as_ref();
        current.is_some_and(|current| Arc::ptr_eq(current, visit))
    }

    pub(crate) fn hear(
        &mut self,
        visit: &Arc<Visit>,
        game: Option<Hex>,
        heard: Result<Event, Error>,
    ) -> Result<(), Trouble> {
        self.tick();
        if !self.is_current(visit) {
            return Err(Trouble::Outdated);
        }
        match heard {
            Ok(Event::HostReady(_)) if game != self.voice_game() => Ok(()),
            Ok(event @ Event::HostReady(link)) => {
                self.event(event)?;
                let slot = self.playing_slot().filter(|_| self.is_playing());
                if slot.is_some_and(|slot| slot.snapshot().connected != Some(link)) {
                    return Err(Trouble::Host);
                }
                if self.voice.confirmed.is_none() {
                    self.voice.trouble = None;
                }
                self.voice.confirmed = game;
                self.voice.seen = Some((link, self.board.now_ms()));
                self.voice.deliver();
                Ok(())
            }
            Ok(event) => self.decide(event),
            Err(Error::Link) => Err(Trouble::Unreachable),
            Err(error) => {
                self.voice.confirmed = None;
                self.voice.trouble = Some(error.into());
                self.voice.end_rehearsal(Err(error.into()));
                self.lose_host(LinkFailure::Disconnected);
                Ok(())
            }
        }
    }

    fn decide(&mut self, event: Event) -> Result<(), Trouble> {
        let answers = |asked: &Asked| request(asked.action) == decision(event);
        if !self.voice.asked.as_ref().is_some_and(answers) {
            return Ok(());
        }
        let outcome = match event {
            Event::HostProposal(_) => Ok(()),
            Event::HostOutOfMemory { .. } => {
                self.voice.trouble = Some(Trouble::Memory);
                Err(Trouble::Memory)
            }
            _ => Err(Trouble::Engine),
        };
        if self.voice.end_rehearsal(outcome) {
            self.voice.release();
            return Ok(());
        }
        self.voice.asked = None;
        self.event(event)
    }

    pub(crate) fn see_off(&mut self, visit: &Arc<Visit>, cause: LinkFailure) {
        if self.is_current(visit) {
            self.voice.release();
            self.voice
                .trouble
                .take_if(|&mut trouble| trouble != Trouble::Memory);
            self.lose_host(cause);
        }
    }

    fn lose_host(&mut self, cause: LinkFailure) {
        if let Some((link, _)) = self.voice.seen.take() {
            self.event(Event::LinkLost { link, cause })
                .unwrap_or_default();
        }
    }

    pub(super) fn watch_host(&mut self) {
        let now_ms = self.board.now_ms();
        let past = |since_ms: u64, limit: Duration| {
            Duration::from_millis(now_ms.saturating_sub(since_ms)) >= limit
        };
        let late = |asked: &Asked| past(asked.at_ms, DECISION_LIMIT);
        if self.voice.asked.as_ref().is_some_and(late) {
            let turn = self.voice.asked.take_if(|asked| asked.rehearsal.is_none());
            self.voice.release();
            if let Some((_, listen_id, attempt)) = turn.and_then(|turn| request(turn.action)) {
                self.tell_current(Event::HostTimeout { listen_id, attempt });
            }
        }
        if self.voice.engaged && !self.is_playing() {
            self.voice.release();
        }
        let absent = self.voice.visit.is_none();
        if absent
            && self
                .voice
                .seen
                .is_some_and(|(_, at)| past(at, PRESENCE_LIMIT))
        {
            self.lose_host(LinkFailure::PresenceExpired);
        }
    }

    pub fn ask(&mut self, action: Action, heard: Option<Heard>) -> Result<(), Trouble> {
        let Some((source, listen_id, attempt)) = request(action) else {
            return Ok(());
        };
        let slot = self.playing_slot();
        if let Some(Heard { samples, clipped }) = heard {
            let core = slot.and_then(Slot::active_core);
            let recording =
                core.and_then(|core| Recording::new(core, listen_id, samples, clipped).ok());
            self.voice.recording = recording.map(Arc::new);
        }
        if self.voice.recording.is_none() {
            return self.event(Event::HostMalformed {
                source,
                listen_id,
                attempt,
            });
        }
        let computed = self.compute(action, self.playing_slot());
        self.voice.hand_over(Asked {
            at_ms: self.board.now_ms(),
            action,
            computed,
            sent: false,
            rehearsal: None,
        });
        Ok(())
    }

    fn compute(&self, action: Action, slot: Option<&Slot<'_>>) -> String {
        match (action, slot) {
            (Action::RequestHostTurn(turn), Some(slot)) => {
                slot.compute(&turn.context).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    pub(crate) fn rehearse(&mut self) -> Result<Receiver<Result<(), Trouble>>, Trouble> {
        if !self.is_at_rest() {
            return Err(Trouble::Playing);
        }
        if self.voice.asked.is_some() {
            return Err(Trouble::Busy);
        }
        let game = self.voice_game();
        let confirmed = game.is_some() && self.voice.confirmed == game;
        let visit = self.voice.visit.as_ref().filter(|_| confirmed);
        let Some(visit) = visit else {
            return Err(self.voice.trouble.unwrap_or(Trouble::Host));
        };
        let slot = self.voice_slot();
        let game = slot.and_then(Slot::active).ok_or(Trouble::Game)?;
        let (action, recording) =
            Recording::rehearsal(game, visit.route, self.profile.capabilities)?;
        let computed = self.compute(action, slot);
        let (report, outcome) = channel();
        self.voice.recording = Some(Arc::new(recording));
        self.voice.hand_over(Asked {
            at_ms: self.board.now_ms(),
            action,
            computed,
            sent: false,
            rehearsal: Some(report),
        });
        Ok(outcome)
    }
}
