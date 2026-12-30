use alloc::{borrow::Cow, boxed::Box, string::String};
use mayoli_core::{
    Access, Action, ActionFailure, Core, CoreSnapshot, DialogueStep, DrawStrategy, Event,
    FixedList, ListenId, ListeningIndicator, MAX_STEP_ACTIONS, MicState, QuizConfig,
    Reauthenticated, ReplyId, RequestAttempt, StartError, StepOutput, TargetCapabilities, Verdict,
    VoiceLink,
};

use crate::{Answer, Error, Game, Package, quiz};

pub struct Limits {
    pub file: usize,
    pub storage: usize,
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
    active: Option<Package<'a>>,
    pending: Option<Pending<'a>>,
    core: Core,
}

impl<'a> Slot<'a> {
    pub fn new(
        id: &str,
        target: TargetCapabilities,
        draw: DrawStrategy,
        limits: Limits,
    ) -> Result<Self, Error> {
        let core =
            Core::new(QuizConfig::v1_preset(), target, draw).map_err(|error| match error {
                StartError::MissingEssentialCapability(cap) => Error::Missing(cap),
                StartError::InvalidConfig(_) => Error::Manifest,
            })?;
        Ok(Self {
            id: id.into(),
            author: None,
            limits,
            active: None,
            pending: None,
            core,
        })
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
        let package = Package::verify(bytes)?;
        let manifest = package.manifest();
        if manifest.id != self.id {
            return Err(Error::Identity);
        }
        if self.author.is_some_and(|key| key != package.author_key()) {
            return Err(Error::Author);
        }
        if self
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
        let config = match candidate.manifest().game {
            Game::Quiz { settings, .. } => settings,
            Game::Dialogue { .. } => QuizConfig::v1_preset(),
        };
        let launch = self.core.stage_replacement(config).ok_or(Error::Launch)?;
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
        self.active = None;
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
