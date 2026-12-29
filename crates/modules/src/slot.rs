use alloc::{borrow::Cow, string::String, vec::Vec};
use mayoli_core::{
    Action, ActionFailure, Core, CoreSnapshot, DialogueStep, DrawStrategy, Event, ListenId,
    PhaseKind, QuizConfig, ReplyId, RequestAttempt, StartError, StepOutput, TargetCapabilities,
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

pub struct Slot<'a> {
    id: String,
    author: Option<[u8; 32]>,
    limits: Limits,
    active: Option<Package<'a>>,
    pending_shutdown: Vec<Action>,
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
            pending_shutdown: Vec::new(),
            core,
        })
    }

    pub fn active(&self) -> Option<&Package<'a>> {
        self.active.as_ref()
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        self.core.snapshot()
    }

    pub fn prepare<'b>(&self, bytes: impl Into<Cow<'b, [u8]>>) -> Result<Package<'b>, Error> {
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
        let previous = self.core.config();
        let config = match candidate.manifest().game {
            Game::Quiz { settings, .. } => settings,
            Game::Dialogue { .. } => QuizConfig::v1_preset(),
        };
        if !self.core.configure_at_rest(config) {
            return Err(Error::Launch);
        }
        let launch = self.core.handle(Event::Ready);
        for &action in &launch.actions {
            let (action_id, reason) = match action {
                Action::Speak { action_id, .. } => (action_id, ActionFailure::SpeechPlayback),
                Action::SetIndicator { action_id, .. } => {
                    (action_id, ActionFailure::IndicatorDisplay)
                }
                _ => return Err(Error::Launch),
            };
            let result = perform(&candidate, action);
            let feedback = self.core.handle(if result.is_ok() {
                Event::ActionCompleted { action_id }
            } else {
                Event::ActionFailed { action_id, reason }
            });
            if result.is_err() && !self.core.configure_at_rest(previous) {
                return Err(Error::Launch);
            }
            for &cleanup in &feedback.actions {
                perform(&candidate, cleanup)?;
            }
            result?;
        }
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
        let Some(active) = &self.active else {
            return Ok(());
        };
        if self.pending_shutdown.is_empty() {
            let output = self.core.handle(Event::StopGesture);
            self.pending_shutdown.extend(output.actions.iter().copied());
        }
        self.pending_shutdown.retain(|&action| {
            if perform(active, action).is_err() {
                return true;
            }
            if let Action::SetIndicator { action_id, .. } = action {
                let feedback = self.core.handle(Event::ActionCompleted { action_id });
                debug_assert!(feedback.actions.is_empty());
            }
            false
        });
        if self.pending_shutdown.is_empty() {
            Ok(())
        } else {
            Err(Error::Shutdown)
        }
    }

    pub fn handle(&mut self, event: Event) -> Option<StepOutput> {
        if !self.pending_shutdown.is_empty() {
            return None;
        }
        let game = &self.active.as_ref()?.manifest().game;
        let event = match (game, event) {
            (Game::Dialogue { turns, .. }, Event::WakeGesture)
                if matches!(
                    self.core.snapshot().phase,
                    PhaseKind::Resting | PhaseKind::Booting
                ) =>
            {
                return Some(self.core.start_dialogue(ReplyId(turns.first()?.prompt)));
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
        Some(self.core.handle(event))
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
                    return Some(
                        self.core
                            .handle(Event::HostMalformed { listen_id, attempt }),
                    );
                }
            },
            Answer::Unclear => Some(current),
            Answer::Stop => {
                return Some(
                    self.core
                        .advance_dialogue(listen_id, attempt, DialogueStep::Stop),
                );
            }
        };
        let step = match next {
            Some(index) => DialogueStep::Play {
                turn: index,
                prompt: ReplyId(turns.get(usize::from(index))?.prompt),
            },
            None => DialogueStep::Finish,
        };
        Some(self.core.advance_dialogue(listen_id, attempt, step))
    }
}
