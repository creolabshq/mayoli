#![forbid(unsafe_code)]

mod budget;
pub mod display;
mod servo;

pub use budget::{Budget, Heap, Sample, Trial};
pub use servo::Calibration;

use mayoli_core::{
    Action, ActionFailure, ActionId, Command, Core, CoreSnapshot, DrawStrategy, Effect,
    EffectBatch, Event, HeadMotion, HostProposal, HostTurnRequest, ListenId, ListenMode,
    ListeningIndicator, PAUSED_PROMPT, PhaseKind, QuizConfig, SpokenPrompt, TargetCapabilities,
    Verdict,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Withdrawn,
    HeadContact,
    Action(ActionFailure),
    Driver(i32),
    Hardware,
    Protocol,
}

pub trait Board {
    fn now_ms(&self) -> u64;
    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault>;
    fn play(&mut self, prompt: SpokenPrompt) -> Result<(), Fault>;
    fn playback_finished(&mut self) -> Result<bool, Fault>;
    fn open_mic(&mut self) -> Result<(), Fault>;
    fn sample(&mut self) -> Result<(), Fault>;
    fn stop_audio(&mut self) -> Result<(), Fault>;
    fn revoke(&mut self) -> Result<(), Fault>;
    fn start_motion(&mut self, motion: HeadMotion) -> Result<(), Fault>;
    fn motion_finished(&mut self) -> Result<bool, Fault>;
    fn disarm(&mut self) -> Result<(), Fault>;
}

#[derive(Default)]
enum Touch {
    #[default]
    Up,
    Down(u64),
    Held,
}

impl Touch {
    fn update(&mut self, now: u64, down: bool) -> Option<Event> {
        match *self {
            Self::Up if down => *self = Self::Down(now),
            Self::Down(start) if now.saturating_sub(start) >= 1_000 => {
                *self = if down { Self::Held } else { Self::Up };
                return Some(Event::StopGesture);
            }
            Self::Down(start) if !down => {
                *self = Self::Up;
                return (now.saturating_sub(start) >= 40).then_some(Event::WakeGesture);
            }
            Self::Held if !down => *self = Self::Up,
            _ => {}
        }
        None
    }
}

#[derive(Clone, Copy)]
enum Audio {
    Idle,
    Playing(ActionId),
    Capturing {
        listen_id: ListenId,
        deadline: u64,
        pause: bool,
    },
}

pub struct Bench {
    core: Core,
    audio: Audio,
    motion: Option<ActionId>,
    touch: Touch,
    outcome: Option<Result<(), Fault>>,
}

impl Bench {
    pub fn start(board: &mut impl Board, motion: bool) -> Result<Self, Fault> {
        let capabilities = TargetCapabilities {
            head_motion: motion,
            ..TargetCapabilities::full_robot()
        };
        let mut bench = Self {
            core: Core::new(
                QuizConfig::v1_preset(),
                capabilities,
                DrawStrategy::CatalogOrder,
            )
            .map_err(|_| Fault::Protocol)?,
            audio: Audio::Idle,
            motion: None,
            touch: Touch::Up,
            outcome: None,
        };
        if let Err(fault) = bench.dispatch(board, Event::Ready) {
            bench.stop(board, fault)?;
        }
        Ok(bench)
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        self.core.snapshot()
    }

    pub fn stopped(&self) -> bool {
        self.outcome.is_some()
    }

    pub fn tick(
        &mut self,
        board: &mut impl Board,
        head: bool,
        withdraw: bool,
    ) -> Result<(), Fault> {
        if let Some(result) = self.outcome {
            return result;
        }
        let result = if withdraw {
            Err(Fault::Withdrawn)
        } else if head && self.motion.is_some() {
            Err(Fault::HeadContact)
        } else {
            match self.touch.update(board.now_ms(), head) {
                Some(Event::StopGesture) => Err(Fault::HeadContact),
                Some(event) => self.dispatch(board, event),
                None => self.poll(board),
            }
        };
        if let Err(fault) = result {
            let outcome = self.stop(board, fault);
            self.outcome = Some(outcome);
            return outcome;
        }
        Ok(())
    }

    fn stop(&mut self, board: &mut impl Board, cause: Fault) -> Result<(), Fault> {
        let disarmed = board.disarm();
        let outcome = if cause == Fault::HeadContact {
            Ok(())
        } else {
            board.revoke().and(Err(cause))
        };
        if let Some(action_id) = self.motion.take() {
            let _cancelled = self.core.handle(Event::ActionFailed {
                action_id,
                reason: ActionFailure::HeadActuator,
            });
        }
        let stop = self.dispatch(board, Event::StopGesture);
        disarmed?;
        stop?;
        outcome
    }

    fn poll(&mut self, board: &mut impl Board) -> Result<(), Fault> {
        if let Some(action_id) = self.motion {
            if board.motion_finished()? {
                self.motion = None;
                self.dispatch(board, Event::ActionCompleted { action_id })?;
            }
        }
        let event = match self.audio {
            Audio::Idle => return Ok(()),
            Audio::Playing(action_id) => match board.playback_finished() {
                Ok(false) => return Ok(()),
                Ok(true) if self.motion.is_some() => return Err(Fault::Hardware),
                Ok(true) => {
                    self.audio = Audio::Idle;
                    Event::ActionCompleted { action_id }
                }
                Err(_) => {
                    self.audio = Audio::Idle;
                    Event::ActionFailed {
                        action_id,
                        reason: ActionFailure::SpeechPlayback,
                    }
                }
            },
            Audio::Capturing {
                listen_id,
                deadline,
                pause,
            } => {
                if board.now_ms() < deadline {
                    return board.sample();
                }
                if pause {
                    Event::PauseListenElapsed { listen_id }
                } else {
                    Event::SpeechCaptured { listen_id }
                }
            }
        };
        self.dispatch(board, event)
    }

    fn dispatch(&mut self, board: &mut impl Board, event: Event) -> Result<(), Fault> {
        let mut actions = self.core.handle(event).actions;
        let transition_at = board.now_ms();
        let mut failure = match event {
            Event::ActionFailed { reason, .. } => Some(Fault::Action(reason)),
            _ => None,
        };
        while let Some(action) = actions.pop_front() {
            let feedback = match action {
                Action::SetIndicator {
                    action_id,
                    indicator,
                } => {
                    let result = if indicator == ListeningIndicator::MicOff {
                        board.stop_audio().and_then(|()| board.show(indicator))
                    } else {
                        board.show(indicator)
                    };
                    feedback(action_id, result, ActionFailure::IndicatorDisplay)
                }
                Action::Speak { action_id, prompt } => {
                    if failure.is_none() && board.play(prompt).is_ok() {
                        self.audio = Audio::Playing(action_id);
                        continue;
                    }
                    Event::ActionFailed {
                        action_id,
                        reason: ActionFailure::SpeechPlayback,
                    }
                }
                Action::OpenMic {
                    action_id,
                    listen_id,
                    mode,
                } => {
                    let pause = mode == ListenMode::PauseCommandsOnly;
                    let result = match failure {
                        None => board.open_mic(),
                        Some(fault) => Err(fault),
                    };
                    if result.is_ok() {
                        let deadline = if pause {
                            transition_at.saturating_add(29_900)
                        } else {
                            board.now_ms().saturating_add(3_000)
                        };
                        self.audio = Audio::Capturing {
                            listen_id,
                            pause,
                            deadline,
                        };
                    } else if let Err(fault) = board.stop_audio() {
                        failure.get_or_insert(fault);
                    } else if result == Err(Fault::Withdrawn) {
                        failure.get_or_insert(Fault::Withdrawn);
                    }
                    feedback(action_id, result, ActionFailure::MicrophoneCapture)
                }
                Action::CloseMic { .. } | Action::StopSpeech => {
                    if let Err(fault) = board.stop_audio() {
                        failure.get_or_insert(fault);
                    }
                    let previous = std::mem::replace(&mut self.audio, Audio::Idle);
                    if let Audio::Playing(action_id) = previous {
                        let _cancelled = self.core.handle(Event::ActionFailed {
                            action_id,
                            reason: ActionFailure::SpeechPlayback,
                        });
                    }
                    continue;
                }
                Action::RequestHostTurn(_) if failure.is_some() => continue,
                Action::RequestHostTurn(request) => synthetic_turn(request)?,
                Action::HeadMotion { action_id, motion } => {
                    let result = match failure {
                        None => board.start_motion(motion),
                        Some(fault) => Err(fault),
                    };
                    if result.is_ok() {
                        self.motion = Some(action_id);
                        continue;
                    }
                    if let Err(fault @ (Fault::HeadContact | Fault::Withdrawn)) = result {
                        failure.get_or_insert(fault);
                    }
                    feedback(action_id, result, ActionFailure::HeadActuator)
                }
                Action::ClearExchange { .. } | Action::Express(_) => continue,
            };
            if let Event::ActionFailed { reason, .. } = feedback {
                failure.get_or_insert(Fault::Action(reason));
            }
            let output = self.core.handle(feedback);
            for &next in &output.actions {
                actions.push(next).map_err(|_| Fault::Protocol)?;
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

fn feedback(action_id: ActionId, result: Result<(), Fault>, reason: ActionFailure) -> Event {
    match result {
        Ok(()) => Event::ActionCompleted { action_id },
        Err(_) => Event::ActionFailed { action_id, reason },
    }
}

fn synthetic_turn(request: HostTurnRequest) -> Result<Event, Fault> {
    let mut effects = EffectBatch::new();
    let mut push = |effect| effects.push(effect).map_err(|_| Fault::Protocol);
    let verdict = match request.context.phase {
        PhaseKind::OfferPlay => {
            if request.context.capabilities.head_motion {
                push(Effect::HeadMotion(HeadMotion::Nod))?;
            }
            push(Effect::StartGame)?;
            Verdict::AcceptPlay
        }
        PhaseKind::InQuestion => {
            if request.context.capabilities.head_motion {
                push(Effect::HeadMotion(HeadMotion::Tilt))?;
            }
            push(Effect::Speak {
                reply: PAUSED_PROMPT,
            })?;
            push(Effect::EnterPause)?;
            Verdict::Command(Command::Pause)
        }
        _ => return Err(Fault::Protocol),
    };
    Ok(Event::HostProposal(HostProposal {
        listen_id: request.listen_id,
        attempt: request.attempt,
        verdict,
        effects,
    }))
}
