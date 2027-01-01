use alloc::{borrow::Cow, boxed::Box, string::String};
use mayoli_core::{
    Access, Action, ActionFailure, Core, CoreSnapshot, DialogueStep, DrawStrategy, Event,
    FixedList, ListenId, ListeningIndicator, MAX_STEP_ACTIONS, MicState, PhaseKind, QuizConfig,
    Reauthenticated, ReplyId, RequestAttempt, StartError, StepOutput, TargetCapabilities,
    TurnContext, TurnStageKind, Verdict, VoiceLink,
};

use crate::{Answer, Block, Error, Game, Package, Registry, quiz};

#[derive(Clone, Copy)]
pub struct Limits {
    pub file: usize,
    pub storage: usize,
    pub fuel: u64,
}

type Actions = FixedList<Action, MAX_STEP_ACTIONS>;

enum Pending<'a> {
    Closing {
        listen_id: ListenId,
        indicator: ListeningIndicator,
        after: Actions,
    },
    Stopping {
        indicator: ListeningIndicator,
        actions: Actions,
        candidate: Option<Box<Package<'a>>>,
    },
}

pub struct Slot<'a> {
    id: String,
    author: Option<[u8; 32]>,
    limits: Limits,
    registry: Registry,
    active: Option<Package<'a>>,
    chosen: Option<QuizConfig>,
    pending: Option<Pending<'a>>,
    core: Core,
}

fn settings(package: &Package<'_>, chosen: Option<QuizConfig>) -> Option<QuizConfig> {
    match package.manifest().game {
        Game::Quiz { settings, .. } => Some(chosen.unwrap_or(settings)),
        Game::Dialogue { .. } => None,
    }
}

fn start(
    config: QuizConfig,
    target: TargetCapabilities,
    draw: DrawStrategy,
) -> Result<Core, Error> {
    Core::new(config, target, draw).map_err(|error| match error {
        StartError::MissingEssentialCapability(cap) => Error::Missing(cap),
        StartError::InvalidConfig(_) => Error::Manifest,
    })
}

impl<'a> Slot<'a> {
    pub fn new(
        id: &str,
        target: TargetCapabilities,
        draw: DrawStrategy,
        limits: Limits,
        registry: Registry,
    ) -> Result<Self, Error> {
        Ok(Self {
            id: id.into(),
            author: None,
            limits,
            registry,
            active: None,
            chosen: None,
            pending: None,
            core: start(QuizConfig::v1_preset(), target, draw)?,
        })
    }

    pub fn restore(
        bytes: impl Into<Cow<'a, [u8]>>,
        target: TargetCapabilities,
        draw: DrawStrategy,
        limits: Limits,
        registry: Registry,
    ) -> Result<Self, Error> {
        let bytes = bytes.into();
        if bytes.len() > limits.file {
            return Err(Error::Resources);
        }
        let package = Package::open(bytes, limits.fuel > 0)?;
        package.check_target(target)?;
        let mut slot = Self::new(&package.manifest().id, target, draw, limits, registry)?;
        slot.author = Some(package.author_key());
        slot.active = Some(package);
        slot.apply_settings();
        Ok(slot)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn author(&self) -> Option<[u8; 32]> {
        self.author
    }

    pub(crate) fn bind(&mut self, author: [u8; 32]) -> Result<(), Error> {
        if *self.author.get_or_insert(author) != author {
            return Err(Error::Author);
        }
        Ok(())
    }

    pub(crate) fn clear(&mut self) {
        self.active = None;
        self.chosen = None;
    }

    pub fn settings(&self) -> Option<QuizConfig> {
        settings(self.active()?, self.chosen)
    }

    pub fn configure(&mut self, settings: QuizConfig) {
        self.chosen = Some(settings);
    }

    fn apply_settings(&mut self) {
        if let Some(settings) = self.settings() {
            self.core.configure(settings);
        }
    }

    pub fn is_idle(&self) -> bool {
        self.pending.is_none() && self.core.is_idle()
    }

    pub fn can_launch(&self) -> bool {
        self.core.can_launch()
    }

    pub fn adopt(&mut self, previous: &mut Self) -> bool {
        self.is_idle() && previous.is_idle() && self.core.adopt(&mut previous.core)
    }

    pub fn block(&self) -> Option<Block<'_>> {
        self.registry.block(&self.active()?.fingerprint())
    }

    pub fn enforce(
        &mut self,
        registry: &Registry,
        perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if registry.revision() > self.registry.revision() {
            self.registry = registry.clone();
        }
        if matches!(self.pending, Some(Pending::Stopping { .. }))
            || matches!(self.block(), Some(Block::Recalled { .. }))
            || self
                .blocked_offer()
                .is_some_and(|stage| stage != TurnStageKind::Speaking)
        {
            return self.stop(perform);
        }
        Ok(())
    }

    fn blocked_offer(&self) -> Option<TurnStageKind> {
        let CoreSnapshot { phase, stage, .. } = self.core.snapshot();
        (self.block().is_some() && matches!(phase, PhaseKind::OfferPlay | PhaseKind::OfferReplay))
            .then_some(stage)
    }

    pub fn active(&self) -> Option<&Package<'a>> {
        self.active.as_ref()
    }

    pub fn access(&self) -> &Access {
        self.core.access()
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        let mut snapshot = self.core.snapshot();
        let indicator = match &self.pending {
            Some(Pending::Closing { indicator, .. }) => *indicator,
            Some(Pending::Stopping {
                indicator, actions, ..
            }) if actions.iter().any(|a| matches!(a, Action::CloseMic { .. })) => *indicator,
            _ => return snapshot,
        };
        snapshot.mic = MicState::Open;
        snapshot.indicator = indicator;
        snapshot
    }

    pub fn compute(&self, context: &TurnContext) -> Result<String, Error> {
        self.active()
            .ok_or(Error::Launch)?
            .compute(context, self.limits.fuel)
    }

    pub fn active_core(&self) -> Option<&Core> {
        (self.active.is_some() && self.pending.is_none()).then_some(&self.core)
    }

    fn feedback(core: &mut Core, action: Action, success: bool) -> Result<StepOutput, Error> {
        let (action_id, reason) = match action {
            Action::Speak { action_id, .. } => (action_id, ActionFailure::SpeechPlayback),
            Action::SetIndicator { action_id, .. } => (action_id, ActionFailure::IndicatorDisplay),
            _ => return Err(Error::Launch),
        };
        Ok(core.handle(if success {
            Event::ActionCompleted { action_id }
        } else {
            Event::ActionFailed { action_id, reason }
        }))
    }

    fn shutdown(&mut self) -> Result<(), Error> {
        if matches!(self.pending, Some(Pending::Stopping { .. })) {
            return Ok(());
        }
        let indicator = self.snapshot().indicator;
        let stop = self.core.handle(Event::StopGesture);
        let mut actions = Actions::new();
        if let Some(Pending::Closing {
            listen_id, after, ..
        }) = &self.pending
        {
            actions
                .push(Action::CloseMic {
                    listen_id: Some(*listen_id),
                })
                .map_err(|_| Error::Shutdown)?;
            for &action in stop.actions.iter().chain(
                after
                    .iter()
                    .filter(|a| matches!(a, Action::SetIndicator { .. })),
            ) {
                actions.push(action).map_err(|_| Error::Shutdown)?;
            }
        } else {
            actions = stop.actions;
        }
        self.pending = Some(Pending::Stopping {
            indicator,
            actions,
            candidate: None,
        });
        Ok(())
    }

    pub fn prepare<'b>(&self, bytes: impl Into<Cow<'b, [u8]>>) -> Result<Package<'b>, Error> {
        if matches!(
            self.pending,
            Some(Pending::Stopping {
                candidate: Some(_),
                ..
            })
        ) {
            return Err(Error::Shutdown);
        }
        let bytes = bytes.into();
        if bytes.len() > self.limits.file {
            return Err(Error::Resources);
        }
        let occupied = self.active().map_or(0, |p| p.bytes().len());
        if bytes.len() > self.limits.storage.saturating_sub(occupied) {
            return Err(Error::Space);
        }
        let package = Package::open(bytes, self.limits.fuel > 0)?;
        match self.registry.block(&package.fingerprint()) {
            Some(Block::Recalled { .. }) => return Err(Error::Recalled),
            Some(Block::Incompatible { .. }) => return Err(Error::Incompatible),
            None => {}
        }
        let manifest = package.manifest();
        if manifest.id != self.id {
            return Err(Error::Identity);
        }
        if self.author.is_some_and(|key| key != package.author_key()) {
            return Err(Error::Author);
        }
        if self.block().is_none()
            && self
                .active()
                .is_some_and(|p| manifest.version <= p.manifest().version)
        {
            return Err(Error::Version);
        }
        package.check_target(self.core.capabilities())?;
        Ok(package)
    }

    pub fn install(
        &mut self,
        by: Reauthenticated,
        bytes: impl Into<Cow<'a, [u8]>>,
        mut perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !self.access().can_configure(by) {
            return Err(Error::AccessDenied);
        }
        let candidate = self.prepare(bytes)?;
        if !self.core.can_launch() {
            return Err(Error::Launch);
        }
        self.stop(&mut perform)?;
        let settings = settings(&candidate, self.chosen).unwrap_or_else(|| self.core.config());
        let launch = self.core.stage_replacement(settings).ok_or(Error::Launch)?;
        for &action in &launch.actions {
            let result = perform(&candidate, action);
            let feedback = Self::feedback(&mut self.core, action, result.is_ok())?;
            if let Err(error) = result {
                self.pending = Some(Pending::Stopping {
                    indicator: ListeningIndicator::MicOff,
                    actions: feedback.actions,
                    candidate: Some(Box::new(candidate)),
                });
                self.stop(&mut perform)?;
                return Err(error);
            }
        }
        self.author = Some(candidate.author_key());
        self.active = Some(candidate);
        Ok(())
    }

    pub fn remove(
        &mut self,
        by: Reauthenticated,
        mut perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !self.access().can_configure(by) {
            return Err(Error::AccessDenied);
        }
        self.stop(&mut perform)?;
        self.clear();
        Ok(())
    }

    pub fn stop(
        &mut self,
        mut perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.shutdown()?;
        let Some(Pending::Stopping {
            actions, candidate, ..
        }) = &mut self.pending
        else {
            return Err(Error::Shutdown);
        };
        let mut retry = Actions::new();
        let mut indicator_failed = false;
        while let Some(action) = actions.pop_front() {
            if matches!(action, Action::SetIndicator { .. }) && !retry.is_empty() {
                retry.push(action).map_err(|_| Error::Shutdown)?;
                continue;
            }
            let package = candidate
                .as_deref()
                .or(self.active.as_ref())
                .ok_or(Error::Shutdown)?;
            let success = perform(package, action).is_ok();
            if let Action::SetIndicator { .. } = action {
                let feedback = Self::feedback(&mut self.core, action, success)?;
                indicator_failed |= !success || feedback.notice.is_some();
                for &cleanup in &feedback.actions {
                    actions.push(cleanup).map_err(|_| Error::Shutdown)?;
                }
            } else if !success {
                retry.push(action).map_err(|_| Error::Shutdown)?;
            }
        }
        if !retry.is_empty() {
            *actions = retry;
            return Err(Error::Shutdown);
        }
        self.pending = None;
        if indicator_failed {
            return Err(Error::Shutdown);
        }
        Ok(())
    }

    fn step(&mut self, advance: impl FnOnce(&mut Core) -> StepOutput) -> Option<StepOutput> {
        let indicator = self.core.snapshot().indicator;
        let mut output = advance(&mut self.core);
        if self.blocked_offer() == Some(TurnStageKind::ArmingListening) {
            output = self.core.handle(Event::StopGesture);
        }
        if let Some(Action::CloseMic {
            listen_id: Some(id),
        }) = output.actions.get(0)
        {
            self.pending = Some(Pending::Closing {
                listen_id: *id,
                indicator,
                after: Actions::new(),
            });
        }
        let Some(Pending::Closing { after, .. }) = &mut self.pending else {
            return Some(output);
        };
        if output.actions.is_empty() {
            return Some(output);
        }
        if output.actions.contains(&Action::StopSending)
            || output.actions.contains(&Action::StopSpeech)
        {
            let indicator = after
                .iter()
                .find(|a| matches!(a, Action::SetIndicator { .. }))
                .copied();
            after.clear();
            if let Some(action) = indicator {
                after.push(action).ok()?;
            }
        }
        let actions = core::mem::take(&mut output.actions);
        for &action in &actions {
            match action {
                Action::CloseMic { .. }
                | Action::ClearExchange { .. }
                | Action::StopSending
                | Action::StopSpeech
                | Action::AlertAdult(_) => output.actions.push(action).ok()?,
                _ => after.push(action).ok()?,
            }
        }
        Some(output)
    }

    pub fn mic_closed(&mut self, id: ListenId) -> Option<StepOutput> {
        if !matches!(self.pending, Some(Pending::Closing { listen_id, .. }) if listen_id == id) {
            return None;
        }
        let Some(Pending::Closing { after, .. }) = self.pending.take() else {
            return None;
        };
        Some(StepOutput {
            actions: after,
            notice: None,
        })
    }

    pub fn handle(&mut self, event: Event) -> Option<StepOutput> {
        match event {
            Event::TimeAdvanced { .. }
            | Event::Access(_)
            | Event::HostReady(_)
            | Event::CriticalIncident(_)
            | Event::ProtectionRestored
            | Event::LinkLost { .. }
            | Event::GameVisibility(_)
            | Event::StopGesture
            | Event::ActionCompleted { .. }
            | Event::ActionFailed { .. } => return self.step(|core| core.handle(event)),
            _ if self.active_core().is_none() => return None,
            _ => {}
        }
        if self.block().is_some()
            && matches!(event, Event::Ready | Event::WakeGesture)
            && matches!(
                self.core.snapshot().phase,
                PhaseKind::Booting | PhaseKind::Resting
            )
        {
            return None;
        }
        if event == Event::WakeGesture {
            self.apply_settings();
        }
        let game = &self.active.as_ref()?.manifest().game;
        let event = match (game, event) {
            (Game::Dialogue { turns, .. }, Event::WakeGesture) => {
                let prompt = ReplyId(turns.first()?.prompt);
                return self.step(|core| core.start_dialogue(prompt));
            }
            (Game::Dialogue { .. }, Event::HostProposal(proposal)) => {
                if let Verdict::Dialogue(answer) = proposal.verdict {
                    if proposal.effects.is_empty() {
                        return self.answer(
                            proposal.source,
                            proposal.listen_id,
                            proposal.attempt,
                            answer,
                        );
                    }
                }
                Event::HostMalformed {
                    source: proposal.source,
                    listen_id: proposal.listen_id,
                    attempt: proposal.attempt,
                }
            }
            (Game::Quiz { .. }, Event::HostProposal(proposal))
                if !self.core.capabilities().head_motion =>
            {
                Event::HostProposal(quiz::voice_confirmation(proposal))
            }
            _ => event,
        };
        self.step(|core| core.handle(event))
    }

    pub fn answer(
        &mut self,
        source: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
        answer: Answer,
    ) -> Option<StepOutput> {
        let current = self.active_core()?.snapshot().dialogue_turn?;
        let Game::Dialogue { turns, .. } = &self.active.as_ref()?.manifest().game else {
            return None;
        };
        let turn = turns.get(usize::from(current))?;
        let next = match answer {
            Answer::Word(word) => match turn.next.get(usize::from(word)) {
                Some(next) => *next,
                None => {
                    return self.handle(Event::HostMalformed {
                        source,
                        listen_id,
                        attempt,
                    });
                }
            },
            Answer::Unclear => Some(current),
            Answer::Stop => {
                return self.step(|core| {
                    core.advance_dialogue(source, listen_id, attempt, DialogueStep::Stop)
                });
            }
        };
        let step = match next {
            Some(index) => DialogueStep::Play {
                turn: index,
                prompt: ReplyId(turns.get(usize::from(index))?.prompt),
            },
            None => DialogueStep::Finish,
        };
        self.step(|core| core.advance_dialogue(source, listen_id, attempt, step))
    }
}
