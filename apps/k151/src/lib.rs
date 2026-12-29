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
    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault>;
    fn play(&mut self, prompt: SpokenPrompt) -> Result<(), Fault>;
    fn playback_finished(&mut self) -> Result<bool, Fault>;
    fn open_mic(&mut self) -> Result<(), Fault>;
    fn sample(&mut self) -> Result<(), Fault>;
    fn stop_audio(&mut self) -> Result<(), Fault>;
    fn revoke(&mut self) -> Result<(), Fault>;
    fn move_head(&mut self, motion: HeadMotion) -> Result<(), Fault>;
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
    touch: Touch,
    fault: Option<Fault>,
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
            touch: Touch::Up,
            fault: None,
        };
        if let Err(fault) = bench.dispatch(board, 0, Event::Ready) {
            board.revoke()?;
            return Err(fault);
        }
        Ok(bench)
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        self.core.snapshot()
    }

    pub fn tick(
        &mut self,
        board: &mut impl Board,
        now_ms: u64,
        head: bool,
        withdraw: bool,
    ) -> Result<(), Fault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        let result = if withdraw {
            Err(Fault::Withdrawn)
        } else if let Some(event) = self.touch.update(now_ms, head) {
            self.dispatch(board, now_ms, event)
        } else {
            self.poll_audio(board, now_ms)
        };
        let result = if result == Err(Fault::HeadContact) {
            self.dispatch(board, now_ms, Event::StopGesture)
        } else {
            result
        };
        if let Err(fault) = result {
            self.fault = Some(fault);
            let stop = self.dispatch(board, now_ms, Event::StopGesture);
            let silence = board.stop_audio();
            board.revoke()?;
            silence?;
            stop?;
        }
        result
    }

    fn poll_audio(&mut self, board: &mut impl Board, now: u64) -> Result<(), Fault> {
        let event = match self.audio {
            Audio::Idle => return Ok(()),
            Audio::Playing(action_id) => match board.playback_finished() {
                Ok(false) => return Ok(()),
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
                if now < deadline {
                    return board.sample();
                }
                if pause {
                    Event::PauseListenElapsed { listen_id }
                } else {
                    Event::SpeechCaptured { listen_id }
                }
            }
        };
        self.dispatch(board, now, event)
    }

    fn dispatch(&mut self, board: &mut impl Board, now: u64, event: Event) -> Result<(), Fault> {
        let mut actions = self.core.handle(event).actions;
        let mut failure = match event {
            Event::ActionFailed { reason, .. } => Some(Fault::Action(reason)),
            _ => None,
        };
        while let Some(action) = actions.pop_front() {
            let feedback = match action {
                Action::SetIndicator {
                    action_id,
                    indicator,
                } => feedback(
                    action_id,
                    board.show(indicator),
                    ActionFailure::IndicatorDisplay,
                ),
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
                        self.audio = Audio::Capturing {
                            listen_id,
                            pause,
                            deadline: now.saturating_add(if pause { 29_900 } else { 3_000 }),
                        };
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
                        None => board.move_head(motion),
                        Some(fault) => Err(fault),
                    };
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
