use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use mayoli_core::{
    AccessEvent, Action, ActionFailure, ActionId, CodeId, Configuration, CoreSnapshot, DeviceId,
    DrawStrategy, Event, GameVisibility, ListenId, ListeningIndicator, PhaseKind, Reauthenticated,
    RequestAttempt, Route, StepNotice, StepOutput, TargetCapabilities, VoiceLink,
};
use mayoli_host::line::DECISION_LIMIT;
use mayoli_host::link::Recording;
use mayoli_modules::{Error, Gesture, Limits, Package, Registry, Slot, Target as Platform};

use crate::ear::{Capture, Hearing};
use crate::line::Dial;

pub const GAME: &[u8] = include_bytes!("../../../modules/bebes-animaux/quiz.mayoli");
const LIMITS: Limits = Limits {
    file: 16 << 20,
    storage: 32 << 20,
    fuel: 0,
};
const THIS_COMPUTER: DeviceId = DeviceId(1);
const OTHER_COMPUTER: DeviceId = DeviceId(2);
pub const INTEGRATED: VoiceLink = VoiceLink {
    host: THIS_COMPUTER,
    route: Route::Lan,
};

pub fn remote(route: Route) -> VoiceLink {
    VoiceLink {
        host: OTHER_COMPUTER,
        route,
    }
}

pub enum Input {
    Tap,
    Stop,
    Visibility(GameVisibility),
    Done {
        action_id: ActionId,
        failure: Option<ActionFailure>,
    },
    Heard(ListenId, Hearing),
    MicLost(ActionId),
    HostChosen(Dial),
    Authenticated(VoiceLink),
    Host(Event),
}

pub trait Devices {
    fn now_ms(&self) -> u64;
    fn show(&mut self, action_id: ActionId, indicator: ListeningIndicator);
    fn play(&mut self, action_id: ActionId, clips: &[&[u8]]);
    fn silence(&mut self);
    fn spoken(&mut self, action_id: ActionId);
    fn open_mic(&mut self, action_id: ActionId, listen_id: ListenId) -> bool;
    fn lose_mic(&mut self);
    fn close_mic(&mut self) -> Option<Capture>;
    fn leave_host(&mut self);
    fn dial(&mut self, dial: Dial);
    fn ask(&mut self, action: Action, computed: String, recording: Arc<Recording>);
    fn hang_up(&mut self);
    fn publish(&mut self, state: CoreSnapshot, step: &StepOutput);
}

struct Asked {
    at_ms: u64,
    listen_id: ListenId,
    attempt: RequestAttempt,
}

pub struct Target<D> {
    slot: Slot<'static>,
    devices: D,
    inbox: Receiver<Input>,
    waiting: VecDeque<Input>,
    last_code: u32,
    chosen: Option<VoiceLink>,
    capture: Option<Capture>,
    recording: Option<Arc<Recording>>,
    asked: Option<Asked>,
    host_engaged: bool,
}

impl<D: Devices> Target<D> {
    pub fn new(devices: D, inbox: Receiver<Input>, draw: DrawStrategy) -> Result<Self, Error> {
        let registry = Registry::new(Package::verify(GAME)?.author_key(), Platform::Desktop);
        let mut target = Self {
            slot: Slot::restore(GAME, TargetCapabilities::desktop(), draw, LIMITS, registry)?,
            devices,
            inbox,
            waiting: VecDeque::new(),
            last_code: 0,
            chosen: None,
            capture: None,
            recording: None,
            asked: None,
            host_engaged: false,
        };
        let code = target.next_code();
        target.access(AccessEvent::PairingGesture(code));
        target.access(AccessEvent::PairController {
            device: THIS_COMPUTER,
            code,
            approved_by: None,
        });
        Ok(target)
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        self.slot.snapshot()
    }

    pub fn devices(&mut self) -> &mut D {
        &mut self.devices
    }

    pub fn step(&mut self, wait: Duration) -> bool {
        let input = match self.waiting.pop_front() {
            Some(input) => Ok(input),
            None => self.inbox.recv_timeout(wait),
        };
        self.advance(Event::TimeAdvanced {
            now_ms: self.devices.now_ms(),
        });
        match input {
            Ok(input) => self.receive(input),
            Err(RecvTimeoutError::Timeout) => {
                self.check_decision_deadline();
                true
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.receive(Input::Visibility(GameVisibility::Closed))
            }
        }
    }

    fn receive(&mut self, input: Input) -> bool {
        match input {
            Input::Tap => self.advance(Event::WakeGesture),
            Input::Stop => self.advance(Event::StopGesture),
            Input::Visibility(visibility) => {
                self.advance(Event::GameVisibility(visibility));
                if visibility == GameVisibility::Closed {
                    return false;
                }
                self.advance(Event::Ready);
            }
            Input::Done { action_id, failure } => {
                self.devices.spoken(action_id);
                self.advance(match failure {
                    None => Event::ActionCompleted { action_id },
                    Some(reason) => Event::ActionFailed { action_id, reason },
                });
            }
            Input::Heard(listen_id, Hearing::Speech) => {
                self.advance(Event::SpeechCaptured { listen_id });
            }
            Input::Heard(listen_id, Hearing::Silence) => {
                self.advance(Event::SilenceTimeout { listen_id });
            }
            Input::MicLost(action_id) => {
                let lost = self.slot.handle(Event::ActionFailed {
                    action_id,
                    reason: ActionFailure::MicrophoneCapture,
                });
                if let Some(step) = lost.filter(|step| step.notice.is_none()) {
                    self.devices.lose_mic();
                    self.perform(step);
                }
            }
            Input::HostChosen(dial) => {
                self.advance(Event::ProtectionRestored);
                self.access(AccessEvent::RevokeVoiceLocally);
                self.devices.leave_host();
                self.waiting.extend(self.inbox.try_iter());
                self.waiting
                    .retain(|input| !matches!(input, Input::Authenticated(_) | Input::Host(_)));
                self.chosen = Some(dial.link);
                self.devices.dial(dial);
            }
            Input::Authenticated(link) => {
                if self.chosen == Some(link) {
                    self.authorize(link);
                }
            }
            Input::Host(event) => {
                if let Some(step) = self.slot.handle(event) {
                    let ignored = matches!(
                        step.notice,
                        Some(
                            StepNotice::AccessDenied
                                | StepNotice::IgnoredStaleListenId(_)
                                | StepNotice::IgnoredStaleAttempt { .. }
                        )
                    );
                    if !ignored && !matches!(event, Event::HostReady(_)) {
                        self.asked = None;
                    }
                    self.perform(step);
                }
            }
        }
        true
    }

    fn next_code(&mut self) -> CodeId {
        self.last_code += 1;
        CodeId(self.last_code)
    }

    fn access(&mut self, event: AccessEvent) {
        self.advance(Event::Access(event));
    }

    fn configure(&mut self, change: Configuration) {
        self.access(AccessEvent::Configure {
            by: Reauthenticated(THIS_COMPUTER),
            change,
        });
    }

    fn authorize(&mut self, link: VoiceLink) {
        if self.slot.access().allows(link) || self.slot.snapshot().incident.is_some() {
            return;
        }
        if link.host == THIS_COMPUTER {
            self.configure(Configuration::SelectHost(link.host));
        } else {
            let invitation = self.next_code();
            self.configure(Configuration::InviteHost {
                host: link.host,
                invitation,
            });
            self.access(AccessEvent::HostConfirmed {
                host: link.host,
                invitation,
            });
        }
        self.configure(Configuration::Authorize {
            link,
            revision: self.slot.access().revision(),
        });
    }

    fn check_decision_deadline(&mut self) {
        let now_ms = self.devices.now_ms();
        if let Some(&Asked {
            at_ms,
            listen_id,
            attempt,
        }) = self.asked.as_ref()
            && Duration::from_millis(now_ms.saturating_sub(at_ms)) >= DECISION_LIMIT
        {
            self.advance(Event::HostTimeout { listen_id, attempt });
        }
    }

    fn advance(&mut self, event: Event) {
        if let Some(step) = self.slot.handle(event) {
            self.perform(step);
        }
    }

    fn perform(&mut self, step: StepOutput) {
        self.devices.publish(self.slot.snapshot(), &step);
        if let Some(recording) = &self.recording {
            recording.handle(&step);
        }
        let mut closed = None;
        for &action in &step.actions {
            match action {
                Action::CloseMic { listen_id } => {
                    self.capture = self.devices.close_mic();
                    closed = listen_id;
                }
                Action::StopSpeech => self.devices.silence(),
                Action::StopSending | Action::ClearExchange { .. } => self.forget_exchange(),
                Action::SetIndicator {
                    action_id,
                    indicator,
                } => self.devices.show(action_id, indicator),
                Action::Speak { action_id, prompt } => {
                    let clips = self.slot.active().and_then(|package| {
                        let clips = package.playback(prompt, Gesture::Character).ok()?;
                        Some(clips.collect::<Vec<_>>())
                    });
                    match clips {
                        Some(clips) => self.devices.play(action_id, &clips),
                        None => self.finish(action_id, Some(ActionFailure::SpeechPlayback)),
                    }
                }
                Action::OpenMic {
                    action_id,
                    destination,
                    listen_id,
                    ..
                } => {
                    let open = self.slot.access().allows(destination)
                        && self.devices.open_mic(action_id, listen_id);
                    let failure = (!open).then_some(ActionFailure::MicrophoneCapture);
                    self.finish(action_id, failure);
                }
                Action::RequestHostTurn(request) => {
                    self.ask(
                        action,
                        request.destination,
                        request.listen_id,
                        request.attempt,
                    );
                }
                Action::RequestPauseCommand {
                    destination,
                    listen_id,
                    attempt,
                } => self.ask(action, destination, listen_id, attempt),
                Action::HeadMotion { action_id, .. } => {
                    self.finish(action_id, Some(ActionFailure::HeadActuator));
                }
                Action::Express(_) | Action::AlertAdult(_) => {}
            }
        }
        if let Some(after) = closed.and_then(|listen_id| self.slot.mic_closed(listen_id)) {
            self.perform(after);
        }
        if self.host_engaged && self.slot.snapshot().phase == PhaseKind::Resting {
            self.release_host();
        }
    }

    fn finish(&mut self, action_id: ActionId, failure: Option<ActionFailure>) {
        self.waiting.push_back(Input::Done { action_id, failure });
    }

    fn ask(
        &mut self,
        action: Action,
        source: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
    ) {
        if let Some((samples, clipped)) = self.capture.take().and_then(Capture::for_host) {
            self.recording = self
                .slot
                .active_core()
                .and_then(|core| Recording::new(core, listen_id, samples, clipped).ok())
                .map(Arc::new);
        }
        let Some(recording) = &self.recording else {
            self.waiting.push_back(Input::Host(Event::HostMalformed {
                source,
                listen_id,
                attempt,
            }));
            return;
        };
        self.asked = Some(Asked {
            at_ms: self.devices.now_ms(),
            listen_id,
            attempt,
        });
        self.host_engaged = true;
        let computed = match action {
            Action::RequestHostTurn(request) => {
                self.slot.compute(&request.context).unwrap_or_default()
            }
            _ => String::new(),
        };
        self.devices.ask(action, computed, recording.clone());
    }

    fn forget_exchange(&mut self) {
        self.capture = None;
        self.recording = None;
        if self.asked.take().is_some() {
            self.release_host();
        }
    }

    fn release_host(&mut self) {
        self.host_engaged = false;
        self.devices.hang_up();
    }
}
