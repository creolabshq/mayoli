use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use mayoli_core::{
    AccessEvent, Action, ActionFailure, ActionId, CodeId, Configuration, CoreSnapshot, DeviceId,
    Event, GameVisibility, LinkFailure, ListenId, ListeningIndicator, PhaseKind, Reauthenticated,
    RequestAttempt, Route, SpokenPrompt, StepNotice, StepOutput, VoiceLink,
};
use mayoli_host::link::{DECISION_LIMIT, Recording};
use mayoli_host::sound::{Hearing, Speech};
use mayoli_modules::quiz::Settings;
use mayoli_modules::{Error, Gesture, Package, Shelf, Slot};

use crate::line::Dial;
use crate::sound::for_host;

const THIS_COMPUTER: DeviceId = DeviceId(1);
const OTHER_COMPUTER: DeviceId = DeviceId(2);
pub const INTEGRATED: VoiceLink = VoiceLink {
    host: THIS_COMPUTER,
    route: Route::Lan,
};
const LAUNCH_STEP_LIMIT_MS: u64 = 20_000;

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
    Manage(Change),
    Rehearse,
    Rehearsed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Install(Vec<u8>),
    Remove(String),
    PlayNext(String),
    Configure(String, Settings),
}

pub trait Devices {
    fn now_ms(&self) -> u64;
    fn show(&mut self, action_id: ActionId, indicator: ListeningIndicator);
    fn play(&mut self, action_id: ActionId, clips: &[&[u8]]);
    fn silence(&mut self);
    fn spoken(&mut self, action_id: ActionId);
    fn open_mic(&mut self, action_id: ActionId, listen_id: ListenId) -> bool;
    fn lose_mic(&mut self);
    fn close_mic(&mut self) -> Option<Speech>;
    fn leave_host(&mut self);
    fn dial(&mut self, dial: Dial, game: [u8; 32]);
    fn rehearse(&mut self, dial: Option<(Dial, [u8; 32])>);
    fn ask(&mut self, action: Action, computed: String, recording: Arc<Recording>);
    fn hang_up(&mut self);
    fn publish(&mut self, state: CoreSnapshot, step: &StepOutput);
    fn shelved(&mut self, shelf: &Shelf<'static>, change: Option<Result<(), Error>>);
}

struct Asked {
    at_ms: u64,
    listen_id: ListenId,
    attempt: RequestAttempt,
}

pub struct Target<D> {
    shelf: Shelf<'static>,
    devices: D,
    inbox: Receiver<Input>,
    waiting: VecDeque<Input>,
    changes: VecDeque<Change>,
    last_code: u32,
    chosen: Option<Dial>,
    dialled: Option<[u8; 32]>,
    capture: Option<Speech>,
    recording: Option<Arc<Recording>>,
    asked: Option<Asked>,
    host_engaged: bool,
}

impl<D: Devices> Target<D> {
    pub fn new(devices: D, inbox: Receiver<Input>, shelf: Shelf<'static>) -> Self {
        let mut target = Self {
            shelf,
            devices,
            inbox,
            waiting: VecDeque::new(),
            changes: VecDeque::new(),
            last_code: 0,
            chosen: None,
            dialled: None,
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
        target.devices.shelved(&target.shelf, None);
        target
    }

    fn slot(&self) -> &Slot<'static> {
        self.shelf.current()
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        self.slot().snapshot()
    }

    pub fn shelf(&self) -> &Shelf<'static> {
        &self.shelf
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
        let open = match input {
            Ok(input) => self.receive(input),
            Err(RecvTimeoutError::Timeout) => {
                self.check_decision_deadline();
                true
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.receive(Input::Visibility(GameVisibility::Closed))
            }
        };
        if open {
            self.apply_changes();
            self.name_game();
        }
        open
    }

    fn leave_host(&mut self) {
        self.devices.leave_host();
        self.waiting.extend(self.inbox.try_iter());
        self.waiting
            .retain(|input| !matches!(input, Input::Host(Event::HostReady(_))));
        if let Some(link) = self.chosen.as_ref().map(|dial| dial.link) {
            self.advance(Event::LinkLost {
                link,
                cause: LinkFailure::Disconnected,
            });
        }
    }

    fn name_game(&mut self) {
        let game = self.slot().active().map(Package::fingerprint);
        if game == self.dialled {
            return;
        }
        self.leave_host();
        self.dialled = game;
        self.devices.shelved(&self.shelf, None);
        if let Some((dial, game)) = self.chosen.clone().zip(game) {
            self.devices.dial(dial, game);
        }
    }

    fn rehearse(&mut self) {
        let free = self.slot().is_idle();
        let dial = self.chosen.clone().zip(self.dialled).filter(|_| free);
        if dial.is_some() {
            self.leave_host();
        }
        self.devices.rehearse(dial);
    }

    fn apply_changes(&mut self) {
        while let Some(change) = self.changes.front() {
            let ends_the_game = match change {
                Change::Install(_) => true,
                Change::Remove(id) => self.slot().id() == id,
                Change::PlayNext(_) | Change::Configure(..) => false,
            };
            let launches =
                matches!(change, Change::Install(_)) && self.snapshot().incident.is_none();
            if ends_the_game && !self.slot().is_idle() {
                self.advance(Event::StopGesture);
            }
            if (ends_the_game && !self.slot().is_idle()) || (launches && !self.slot().can_launch())
            {
                return;
            }
            let Some(change) = self.changes.pop_front() else {
                return;
            };
            self.apply(change);
        }
    }

    fn apply(&mut self, change: Change) {
        let result = self.change(change);
        self.devices.shelved(&self.shelf, Some(result));
    }

    fn change(&mut self, change: Change) -> Result<(), Error> {
        let by = Reauthenticated(THIS_COMPUTER);
        let mut launch = Launch {
            devices: &mut self.devices,
            inbox: &self.inbox,
            waiting: &mut self.waiting,
        };
        let perform = |package: &Package<'_>, action| launch.perform(package, action);
        match change {
            Change::PlayNext(id) => self.shelf.choose(&id),
            Change::Configure(id, settings) => self.shelf.configure(&id, settings.try_into()?),
            Change::Install(file) => self.shelf.install(by, file, perform),
            Change::Remove(id) => self.shelf.remove(by, &id, perform),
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
                let lost = self.shelf.handle(Event::ActionFailed {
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
                self.leave_host();
                self.waiting
                    .retain(|input| !matches!(input, Input::Authenticated(_) | Input::Host(_)));
                self.chosen = Some(dial);
                self.dialled = None;
            }
            Input::Manage(change @ (Change::PlayNext(_) | Change::Configure(..))) => {
                self.apply(change);
            }
            Input::Manage(Change::Install(file)) => {
                match self.shelf.prepare(file.as_slice()).map(drop) {
                    Ok(()) => self.changes.push_back(Change::Install(file)),
                    refused => self.devices.shelved(&self.shelf, Some(refused)),
                }
            }
            Input::Manage(change) => self.changes.push_back(change),
            Input::Rehearse => self.rehearse(),
            Input::Rehearsed => self.dialled = None,
            Input::Authenticated(link) => {
                if self.chosen.as_ref().is_some_and(|dial| dial.link == link) {
                    self.authorize(link);
                }
            }
            Input::Host(event) => {
                if let Some(step) = self.shelf.handle(event) {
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
        if self.shelf.access().allows(link) || self.snapshot().incident.is_some() {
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
            revision: self.shelf.access().revision(),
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
        if let Some(step) = self.shelf.handle(event) {
            self.perform(step);
        }
    }

    fn perform(&mut self, step: StepOutput) {
        self.devices.publish(self.snapshot(), &step);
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
                    let package = self.shelf.current().active();
                    match package.and_then(|package| clips(package, prompt)) {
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
                    let open = self.shelf.access().allows(destination)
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
        if let Some(after) =
            closed.and_then(|listen_id| self.shelf.current_mut().mic_closed(listen_id))
        {
            self.perform(after);
        }
        if self.host_engaged && self.snapshot().phase == PhaseKind::Resting {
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
        if let Some(speech) = self.capture.take().and_then(for_host) {
            self.recording = self
                .slot()
                .active_core()
                .and_then(|core| {
                    Recording::new(core, listen_id, speech.samples, speech.clipped).ok()
                })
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
                self.slot().compute(&request.context).unwrap_or_default()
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

fn clips<'a>(package: &'a Package<'_>, prompt: SpokenPrompt) -> Option<Vec<&'a [u8]>> {
    let clips = package.playback(prompt, Gesture::Character).ok()?;
    Some(clips.collect())
}

struct Launch<'a, D> {
    devices: &'a mut D,
    inbox: &'a Receiver<Input>,
    waiting: &'a mut VecDeque<Input>,
}

impl<D: Devices> Launch<'_, D> {
    fn perform(&mut self, package: &Package<'_>, action: Action) -> Result<(), Error> {
        let action_id = match action {
            Action::SetIndicator {
                action_id,
                indicator,
            } => {
                self.devices.show(action_id, indicator);
                action_id
            }
            Action::Speak { action_id, prompt } => {
                let clips = clips(package, prompt).ok_or(Error::Launch)?;
                self.devices.play(action_id, &clips);
                action_id
            }
            Action::CloseMic { .. } => {
                self.devices.lose_mic();
                return Ok(());
            }
            Action::StopSpeech => {
                self.devices.silence();
                return Ok(());
            }
            _ => return Ok(()),
        };
        let deadline = self.devices.now_ms().saturating_add(LAUNCH_STEP_LIMIT_MS);
        let speaks = matches!(action, Action::Speak { .. });
        let abandons = |input: &Input| match input {
            Input::Stop => speaks,
            Input::Visibility(GameVisibility::Closed) => true,
            Input::Visibility(visibility) => speaks && *visibility != GameVisibility::Visible,
            _ => false,
        };
        while !self.waiting.iter().any(abandons) {
            let left = deadline.saturating_sub(self.devices.now_ms());
            let input = self
                .inbox
                .recv_timeout(Duration::from_millis(left))
                .map_err(|_| Error::Launch)?;
            match input {
                Input::Done {
                    action_id: done,
                    failure,
                } if done == action_id => {
                    self.devices.spoken(action_id);
                    return failure.map_or(Ok(()), |_| Err(Error::Launch));
                }
                input => self.waiting.push_back(input),
            }
        }
        Err(Error::Launch)
    }
}
