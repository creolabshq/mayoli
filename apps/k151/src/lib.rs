#![forbid(unsafe_code)]

mod budget;
pub mod display;
mod host;
#[cfg(feature = "link")]
pub mod robot;
mod servo;

pub use budget::{Budget, Heap, Sample, Trial};
pub use servo::Calibration;

use mayoli_core::{
    Access, AccessEvent, Action, ActionFailure, ActionId, Command, Core, CoreSnapshot,
    CriticalIncident, DrawStrategy, Event, FixedList, HeadMotion, ListenId, ListenMode,
    ListeningIndicator, MAX_STEP_ACTIONS, QuizConfig, SpokenPrompt, StepNotice, TargetCapabilities,
};

type Actions = FixedList<Action, MAX_STEP_ACTIONS>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Withdrawn,
    HeadContact,
    Action(ActionFailure),
    Incident(CriticalIncident),
    Driver(i32),
    Hardware,
    Protocol,
}

pub trait Board {
    fn now_ms(&self) -> u64;
    fn show(&mut self, indicator: ListeningIndicator) -> Result<(), Fault>;
    fn play(&mut self, prompt: SpokenPrompt) -> Result<(), Fault>;
    fn playback_finished(&mut self) -> Result<bool, Fault>;
    fn prepare_mic(&mut self) -> Result<(), Fault>;
    fn open_mic(&mut self) -> Result<(), Fault>;
    fn sample(&mut self) -> Result<(), Fault>;
    fn stop_audio(&mut self) -> Result<(), Fault>;
    fn revoke(&mut self) -> Result<(), Fault>;
    fn alert_adult(&mut self, incident: CriticalIncident);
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
        capture_until: Option<u64>,
    },
}

pub struct Bench {
    core: Core,
    audio: Audio,
    pending_command: Option<(ListenId, Command)>,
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
            pending_command: None,
            motion: None,
            touch: Touch::Up,
            outcome: None,
        };
        bench.input(board, Event::Ready)?;
        Ok(bench)
    }

    pub fn access(&self) -> &Access {
        self.core.access()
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
                Some(event) => self.dispatch(board, Some(event)),
                None => self.poll(board),
            }
        };
        self.finish_step(board, result)
    }

    fn input(&mut self, board: &mut impl Board, event: Event) -> Result<(), Fault> {
        if let Some(result) = self.outcome {
            return result;
        }
        let result = self.dispatch(board, Some(event));
        self.finish_step(board, result)
    }

    fn finish_step(
        &mut self,
        board: &mut impl Board,
        result: Result<(), Fault>,
    ) -> Result<(), Fault> {
        let Err(cause) = result else { return Ok(()) };
        let disarmed = board.disarm();
        let stop = if self.snapshot().incident.is_some() {
            Ok(())
        } else if cause == Fault::HeadContact {
            self.dispatch(board, Some(Event::StopGesture))
        } else {
            self.dispatch(board, Some(Event::Access(AccessEvent::RevokeVoiceLocally)))
        };
        let revoked = if cause == Fault::HeadContact && self.snapshot().incident.is_none() {
            Ok(())
        } else {
            board.revoke().and(Err(cause))
        };
        let outcome = disarmed.and(stop).and(revoked);
        self.outcome = Some(outcome);
        outcome
    }

    fn poll(&mut self, board: &mut impl Board) -> Result<(), Fault> {
        self.dispatch(board, None)?;
        if let Some(action_id) = self.motion {
            if board.motion_finished()? {
                self.motion = None;
                self.dispatch(board, Some(Event::ActionCompleted { action_id }))?;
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
                Err(_) => return Err(Fault::Action(ActionFailure::SpeechPlayback)),
            },
            Audio::Capturing {
                listen_id,
                capture_until,
            } => {
                if capture_until.is_none_or(|end| board.now_ms() < end) {
                    board.sample()?;
                    return self.dispatch(board, None);
                }
                Event::SpeechCaptured { listen_id }
            }
        };
        self.dispatch(board, Some(event))
    }

    fn enqueue(
        &mut self,
        board: &impl Board,
        event: Option<Event>,
        actions: &mut Actions,
    ) -> Result<(), Fault> {
        let clock = Event::TimeAdvanced {
            now_ms: board.now_ms(),
        };
        for input in [Some(clock), event].into_iter().flatten() {
            let mut output = self.core.handle(input);
            match (output.notice, input) {
                (Some(StepNotice::AccessDenied), Event::CriticalIncident(_)) => continue,
                (
                    Some(StepNotice::IgnoredStaleActionId(_)),
                    Event::ActionFailed {
                        reason: ActionFailure::IndicatorDisplay,
                        ..
                    },
                ) => {
                    output = self.core.handle(Event::CriticalIncident(
                        CriticalIncident::ListeningIndicator,
                    ));
                }
                (
                    Some(
                        StepNotice::AccessDenied
                        | StepNotice::ControllerLimitReached
                        | StepNotice::BatchRejected { .. },
                    ),
                    _,
                ) => return Err(Fault::Protocol),
                _ => {}
            }
            for &next in &output.actions {
                actions.push(next).map_err(|_| Fault::Protocol)?;
            }
        }
        Ok(())
    }

    fn disarm(&mut self, board: &mut impl Board, actions: &mut Actions) -> Result<(), Fault> {
        let result = board.disarm();
        if let Some(action_id) = self.motion.take() {
            self.enqueue(
                board,
                Some(Event::ActionFailed {
                    action_id,
                    reason: ActionFailure::HeadActuator,
                }),
                actions,
            )?;
        }
        result
    }

    fn dispatch(&mut self, board: &mut impl Board, event: Option<Event>) -> Result<(), Fault> {
        let mut actions = Actions::new();
        self.enqueue(board, event, &mut actions)?;
        let mut alerted = None;
        let mut failure = None;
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
                    destination,
                } => {
                    let result = match failure {
                        Some(fault) => Err(fault),
                        None if !self.can_send_to(destination) => Err(Fault::Protocol),
                        None => board.prepare_mic(),
                    };
                    let result = if result.is_ok() {
                        self.enqueue(board, None, &mut actions)?;
                        if self.snapshot().active_listen_id != Some(listen_id) {
                            self.enqueue(
                                board,
                                Some(Event::ActionFailed {
                                    action_id,
                                    reason: ActionFailure::MicrophoneCapture,
                                }),
                                &mut actions,
                            )?;
                            continue;
                        }
                        board.open_mic()
                    } else {
                        result
                    };
                    if result.is_ok() {
                        self.audio = Audio::Capturing {
                            listen_id,
                            capture_until: (mode != ListenMode::PauseCommandsOnly)
                                .then(|| board.now_ms().saturating_add(3_000)),
                        };
                    } else if let Err(fault) = board.stop_audio() {
                        failure.get_or_insert(fault);
                    } else if result == Err(Fault::Withdrawn) {
                        failure.get_or_insert(Fault::Withdrawn);
                    }
                    feedback(action_id, result, ActionFailure::MicrophoneCapture)
                }
                Action::CloseMic { .. } | Action::StopSpeech => {
                    let stopped = if self.motion.is_some() {
                        self.disarm(board, &mut actions)
                    } else {
                        board.stop_audio()
                    };
                    if let Err(fault) = stopped {
                        failure.get_or_insert(fault);
                    }
                    let previous = std::mem::replace(&mut self.audio, Audio::Idle);
                    if let Audio::Playing(action_id) = previous {
                        self.enqueue(
                            board,
                            Some(Event::ActionFailed {
                                action_id,
                                reason: ActionFailure::SpeechPlayback,
                            }),
                            &mut actions,
                        )?;
                    }
                    continue;
                }
                Action::RequestHostTurn(_) | Action::RequestPauseCommand { .. }
                    if failure.is_some() =>
                {
                    continue;
                }
                Action::RequestHostTurn(request) => self.synthetic_turn(request)?,
                Action::RequestPauseCommand {
                    destination,
                    listen_id,
                    attempt,
                } => {
                    if self.snapshot().active_listen_id != Some(listen_id) {
                        continue;
                    }
                    self.synthetic_pause(destination, listen_id, attempt)?
                }
                Action::AlertAdult(incident) => {
                    if alerted != Some(incident) {
                        board.alert_adult(incident);
                        alerted = Some(incident);
                    }
                    failure.get_or_insert(Fault::Incident(incident));
                    continue;
                }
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
                Action::StopSending | Action::ClearExchange { .. } => {
                    self.pending_command = None;
                    continue;
                }
                Action::Express(_) => continue,
            };
            if let Event::ActionFailed { reason, .. } = feedback {
                if reason == ActionFailure::HeadActuator || self.motion.is_some() {
                    if let Err(fault) = self.disarm(board, &mut actions) {
                        failure.get_or_insert(fault);
                    }
                }
                failure.get_or_insert(Fault::Action(reason));
            }
            self.enqueue(board, Some(feedback), &mut actions)?;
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
