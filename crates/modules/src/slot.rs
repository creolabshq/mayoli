use alloc::{borrow::Cow, string::String};
use mayoli_core::{
    Action, ActionFailure, Core, CoreSnapshot, DialogueStep, DrawStrategy, Event, FixedList,
    ListenId, MAX_STEP_ACTIONS, MicState, PhaseKind, QuizConfig, ReplyId, RequestAttempt,
    StartError, StepOutput, TargetCapabilities,
};

use crate::{Error, Game, Package, quiz};

pub struct Limits {
    pub file: usize,
    pub storage: usize,
}

pub enum Answer {
    Word(u8),
    Unclear,
    Stop,
}

enum Pending<'a> {
    Closing {
        listen_id: ListenId,
        next: Core,
        after: StepOutput,
    },
    Stopping {
        before: CoreSnapshot,
        actions: FixedList<Action, MAX_STEP_ACTIONS>,
        candidate: Option<Package<'a>>,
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

    pub fn snapshot(&self) -> CoreSnapshot {
        match &self.pending {
            Some(Pending::Stopping { before, .. }) => *before,
            _ => self.core.snapshot(),
        }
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
        bytes: impl Into<Cow<'a, [u8]>>,
        mut perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let candidate = self.prepare(bytes)?;
        self.stop(&mut perform)?;
        let config = match candidate.manifest().game {
            Game::Quiz { settings, .. } => settings,
            Game::Dialogue { .. } => QuizConfig::v1_preset(),
        };
        let (mut core, launch) = self.core.stage_replacement(config).ok_or(Error::Launch)?;
        for &action in &launch.actions {
            let (action_id, reason) = match action {
                Action::Speak { action_id, .. } => (action_id, ActionFailure::SpeechPlayback),
                Action::SetIndicator { action_id, .. } => {
                    (action_id, ActionFailure::IndicatorDisplay)
                }
                _ => return Err(Error::Launch),
            };
            let result = perform(&candidate, action);
            let feedback = core.handle(if result.is_ok() {
                Event::ActionCompleted { action_id }
            } else {
                Event::ActionFailed { action_id, reason }
            });
            if let Err(error) = result {
                self.pending = Some(Pending::Stopping {
                    before: self.core.snapshot(),
                    actions: feedback.actions,
                    candidate: Some(candidate),
                });
                self.stop(&mut perform)?;
                return Err(error);
            }
        }
        self.core = core;
        self.author = Some(candidate.author_key());
        self.active = Some(candidate);
        Ok(())
    }

    pub fn remove(
        &mut self,
        mut perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.stop(&mut perform)?;
        self.active = None;
        Ok(())
    }

    pub fn stop(
        &mut self,
        mut perform: impl FnMut(&Package<'_>, Action) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if !matches!(self.pending, Some(Pending::Stopping { .. })) {
            self.pending = Some(Pending::Stopping {
                before: self.core.snapshot(),
                actions: self.core.handle(Event::StopGesture).actions,
                candidate: None,
            });
        }
        let Some(Pending::Stopping {
            actions, candidate, ..
        }) = &mut self.pending
        else {
            return Err(Error::Shutdown);
        };
        while let Some(&action) = actions.get(0) {
            let package = candidate
                .as_ref()
                .or(self.active.as_ref())
                .ok_or(Error::Shutdown)?;
            perform(package, action).map_err(|_| Error::Shutdown)?;
            actions.pop_front().ok_or(Error::Shutdown)?;
            if let Action::SetIndicator { action_id, .. } = action {
                let feedback = self.core.handle(Event::ActionCompleted { action_id });
                if feedback.notice.is_some() {
                    return Err(Error::Shutdown);
                }
            }
        }
        self.pending = None;
        Ok(())
    }

    fn step(&mut self, advance: impl FnOnce(&mut Core) -> StepOutput) -> Option<StepOutput> {
        if self.pending.is_some() {
            return None;
        }
        if self.core.snapshot().mic == MicState::Off {
            return Some(advance(&mut self.core));
        }
        let mut next = self.core.clone();
        let mut after = advance(&mut next);
        let Some(
            &close @ Action::CloseMic {
                listen_id: Some(listen_id),
            },
        ) = after.actions.get(0)
        else {
            self.core = next;
            return Some(after);
        };
        after.actions.pop_front()?;
        let mut actions = FixedList::new();
        actions.push(close).ok()?;
        let notice = after.notice.take();
        self.pending = Some(Pending::Closing {
            listen_id,
            next,
            after,
        });
        Some(StepOutput { actions, notice })
    }

    pub fn mic_closed(&mut self, id: ListenId) -> Option<StepOutput> {
        if !matches!(self.pending, Some(Pending::Closing { listen_id, .. }) if listen_id == id) {
            return None;
        }
        let Some(Pending::Closing { next, after, .. }) = self.pending.take() else {
            return None;
        };
        self.core = next;
        Some(after)
    }

    pub fn handle(&mut self, event: Event) -> Option<StepOutput> {
        let game = &self.active.as_ref()?.manifest().game;
        let event = match (game, event) {
            (Game::Dialogue { turns, .. }, Event::WakeGesture)
                if matches!(
                    self.core.snapshot().phase,
                    PhaseKind::Resting | PhaseKind::Booting
                ) =>
            {
                let prompt = ReplyId(turns.first()?.prompt);
                return self.step(|core| core.start_dialogue(prompt));
            }
            (Game::Dialogue { .. }, Event::HostProposal(proposal)) => Event::HostMalformed {
                listen_id: proposal.listen_id,
                attempt: proposal.attempt,
            },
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
        listen_id: ListenId,
        attempt: RequestAttempt,
        answer: Answer,
    ) -> Option<StepOutput> {
        let Game::Dialogue { turns, .. } = &self.active.as_ref()?.manifest().game else {
            return None;
        };
        let current = self.core.snapshot().dialogue_turn?;
        let turn = turns.get(usize::from(current))?;
        let next = match answer {
            Answer::Word(word) => match turn.next.get(usize::from(word)) {
                Some(next) => *next,
                None => {
                    return self.handle(Event::HostMalformed { listen_id, attempt });
                }
            },
            Answer::Unclear => Some(current),
            Answer::Stop => {
                return self
                    .step(|core| core.advance_dialogue(listen_id, attempt, DialogueStep::Stop));
            }
        };
        let step = match next {
            Some(index) => DialogueStep::Play {
                turn: index,
                prompt: ReplyId(turns.get(usize::from(index))?.prompt),
            },
            None => DialogueStep::Finish,
        };
        self.step(|core| core.advance_dialogue(listen_id, attempt, step))
    }
}
