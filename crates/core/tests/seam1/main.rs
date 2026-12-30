#![allow(clippy::expect_used, clippy::panic)]

mod access;
mod adapter_feedback;
mod commands;
mod continuity;
mod full_quiz;
mod validation_and_recovery;

use std::collections::VecDeque;

use mayoli_core::{
    AccessEvent, Action, ActionId, CodeId, Configuration, Core, CoreSnapshot, DeviceId,
    DrawStrategy, Effect, EffectBatch, Event, GameVisibility, HostProposal, HostTurnRequest,
    ListenId, ListenMode, ListeningIndicator, MicState, PhaseKind, QuestionId, QuizConfig,
    Reauthenticated, ReplyId, RequestAttempt, Route, SpokenPrompt, StepNotice, StepOutput,
    TargetCapabilities, TurnStageKind, Verdict, VoiceLink, ask_question, confirm_correct,
    give_hint, reply_text, reveal_after_errors, reveal_skipped,
};

const CONTROLLER: DeviceId = DeviceId(1);
const LAN: VoiceLink = VoiceLink {
    host: CONTROLLER,
    route: Route::Lan,
};
const TAILSCALE: VoiceLink = VoiceLink {
    route: Route::Tailscale,
    ..LAN
};

fn configure(by: DeviceId, change: Configuration) -> Event {
    Event::Access(AccessEvent::Configure {
        by: Reauthenticated(by),
        change,
    })
}

pub struct SimulatedTarget {
    pub core: Core,
    pub spoken: Vec<SpokenPrompt>,
    pub indicators: Vec<ListeningIndicator>,
    pub host_requests: Vec<HostTurnRequest>,
    pub cleared_exchanges: Vec<Option<ListenId>>,
    pub stop_speech_count: usize,
    pub notices: Vec<StepNotice>,
    pub trace: Vec<(CoreSnapshot, StepOutput)>,
    pending_actions: VecDeque<ActionId>,
    pending_speech: Option<ActionId>,
    pending_mic: Option<ActionId>,
}

impl SimulatedTarget {
    pub fn new(
        config: QuizConfig,
        capabilities: TargetCapabilities,
        draw_strategy: DrawStrategy,
    ) -> Self {
        let core = Core::new(config, capabilities, draw_strategy).expect("valid core setup");
        let mut target = Self::from_core(core);
        target.connect(LAN);
        if capabilities.requires_visible_window {
            target.step(Event::GameVisibility(GameVisibility::Visible));
        }
        target
    }

    fn unpaired(capabilities: TargetCapabilities) -> Self {
        Self::from_core(
            Core::new(
                QuizConfig::v1_preset(),
                capabilities,
                DrawStrategy::CatalogOrder,
            )
            .expect("valid core setup"),
        )
    }

    fn grant(&self, by: DeviceId, link: VoiceLink) -> Event {
        configure(
            by,
            Configuration::Authorize {
                link,
                revision: self.core.access().revision(),
            },
        )
    }

    fn connect(&mut self, link: VoiceLink) {
        self.configure_voice(link);
        self.step(Event::HostReady(link));
    }

    fn configure_voice(&mut self, link: VoiceLink) {
        let code = CodeId(2);
        self.step(Event::Access(AccessEvent::PairingGesture(code)));
        self.step(Event::Access(AccessEvent::PairController {
            device: CONTROLLER,
            code,
            approved_by: None,
        }));
        self.step(configure(CONTROLLER, Configuration::SelectHost(link.host)));
        self.step(self.grant(CONTROLLER, link));
    }

    fn from_core(core: Core) -> Self {
        Self {
            core,
            spoken: Vec::new(),
            indicators: Vec::new(),
            host_requests: Vec::new(),
            cleared_exchanges: Vec::new(),
            stop_speech_count: 0,
            notices: Vec::new(),
            trace: Vec::new(),
            pending_actions: VecDeque::new(),
            pending_speech: None,
            pending_mic: None,
        }
    }

    fn v1_desktop() -> Self {
        Self::new(
            QuizConfig::v1_preset(),
            TargetCapabilities::desktop(),
            DrawStrategy::CatalogOrder,
        )
    }

    pub fn v1_robot() -> Self {
        Self::new(
            QuizConfig::v1_preset(),
            TargetCapabilities::full_robot(),
            DrawStrategy::CatalogOrder,
        )
    }

    pub fn dispatch(&mut self, event: Event) -> StepOutput {
        if let Event::ActionCompleted { action_id } | Event::ActionFailed { action_id, .. } = event
        {
            self.remove_pending(action_id);
        }
        let output = self.core.handle(event);
        let snapshot = self.core.snapshot();
        self.assert_invariants(&snapshot, &output);
        if let Some(notice) = output.notice {
            self.notices.push(notice);
        }
        for action in &output.actions {
            match *action {
                Action::Speak { action_id, prompt } => {
                    if let SpokenPrompt::Reply(reply) = prompt {
                        assert!(reply_text(reply).is_some(), "missing text for {reply:?}");
                    }
                    self.spoken.push(prompt);
                    self.pending_speech = Some(action_id);
                    self.pending_actions.push_back(action_id);
                }
                Action::StopSpeech => {
                    self.stop_speech_count += 1;
                    if let Some(speech_id) = self.pending_speech.take() {
                        self.remove_pending(speech_id);
                    }
                }
                Action::SetIndicator {
                    action_id,
                    indicator,
                } => {
                    self.indicators.push(indicator);
                    self.pending_actions.push_back(action_id);
                }
                Action::OpenMic {
                    action_id,
                    destination,
                    ..
                } => {
                    assert_eq!(snapshot.connected, Some(destination));
                    assert!(self.core.access().allows(destination));
                    assert!(snapshot.incident.is_none());
                    self.pending_mic = Some(action_id);
                    self.pending_actions.push_back(action_id);
                }
                Action::CloseMic { .. } => {
                    if let Some(mic_id) = self.pending_mic.take() {
                        self.remove_pending(mic_id);
                    }
                }
                Action::RequestHostTurn(request) => {
                    assert_eq!(snapshot.connected, Some(request.destination));
                    assert_ne!(snapshot.phase, PhaseKind::Paused);
                    self.host_requests.push(request);
                }
                Action::ClearExchange { listen_id } => {
                    self.cleared_exchanges.push(listen_id);
                }
                Action::RequestPauseCommand {
                    listen_id,
                    destination,
                    ..
                } => {
                    assert_eq!(snapshot.connected, Some(destination));
                    assert_eq!(snapshot.phase, PhaseKind::Paused);
                    assert_eq!(snapshot.active_listen_id, Some(listen_id));
                }
                Action::Express(_) | Action::StopSending | Action::AlertAdult(_) => {}
                Action::HeadMotion { action_id, .. } => {
                    self.pending_actions.push_back(action_id);
                }
            }
        }
        self.trace.push((snapshot, output));
        output
    }

    pub fn step(&mut self, event: Event) {
        let output = self.dispatch(event);
        assert!(
            output.notice.is_none(),
            "unexpected notice: {:?}",
            output.notice
        );
    }

    pub fn settle_adapter(&mut self) {
        for _ in 0..32 {
            let Some(action_id) = self.pending_actions.pop_front() else {
                break;
            };
            self.step(Event::ActionCompleted { action_id });
        }
        assert!(
            self.pending_actions.is_empty(),
            "unsettled pending actions: {:?}",
            self.pending_actions
        );
    }

    pub fn boot_and_start_quiz(&mut self) {
        self.step(Event::Ready);
        self.settle_adapter();
        self.step(Event::WakeGesture);
        self.settle_adapter();
        self.submit_turn(Verdict::AcceptPlay, &[Effect::StartGame]);
    }

    pub fn submit_turn(&mut self, verdict: Verdict, effects: &[Effect]) {
        let listen_id = self.active_listen_id();
        self.step(Event::SpeechCaptured { listen_id });
        self.settle_adapter();
        self.step(Event::HostProposal(HostProposal {
            source: self.snapshot().connected.expect("voice link"),
            ..proposal(listen_id, RequestAttempt::Initial, verdict, effects)
        }));
        self.settle_adapter();
    }

    pub fn active_listen_id(&self) -> ListenId {
        self.core
            .snapshot()
            .active_listen_id
            .expect("expected active listen id")
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        self.core.snapshot()
    }

    fn remove_pending(&mut self, action_id: ActionId) {
        self.pending_actions.retain(|id| *id != action_id);
        if self.pending_speech == Some(action_id) {
            self.pending_speech = None;
        }
        if self.pending_mic == Some(action_id) {
            self.pending_mic = None;
        }
    }

    fn assert_invariants(&self, snapshot: &CoreSnapshot, output: &StepOutput) {
        match snapshot.stage {
            TurnStageKind::Listening => {
                assert_eq!(snapshot.mic, MicState::Open);
                assert!(snapshot.active_listen_id.is_some());
                match snapshot.phase {
                    PhaseKind::Paused => {
                        assert_eq!(snapshot.indicator, ListeningIndicator::PausedListening);
                    }
                    PhaseKind::OfferPlay | PhaseKind::InQuestion | PhaseKind::OfferReplay => {
                        assert_eq!(snapshot.indicator, ListeningIndicator::Attentive);
                    }
                    _ => panic!("listening in unexpected phase: {:?}", snapshot.phase),
                }
            }
            TurnStageKind::Idle
            | TurnStageKind::Speaking
            | TurnStageKind::ArmingListening
            | TurnStageKind::AwaitingHost
            | TurnStageKind::WaitingForResumeGesture
            | TurnStageKind::WaitingForHost
            | TurnStageKind::PausedMicOff
            | TurnStageKind::WaitingForRetryGesture => {
                assert_eq!(snapshot.mic, MicState::Off);
            }
        }

        for action in &output.actions {
            if let Action::OpenMic { mode, .. } = *action {
                assert_eq!(snapshot.mic, MicState::Open);
                match snapshot.phase {
                    PhaseKind::OfferPlay => assert_eq!(mode, ListenMode::OfferPlay),
                    PhaseKind::InQuestion => assert_eq!(mode, ListenMode::QuizAnswer),
                    PhaseKind::Paused => assert_eq!(mode, ListenMode::PauseCommandsOnly),
                    PhaseKind::OfferReplay => assert_eq!(mode, ListenMode::OfferReplay),
                    other => panic!("OpenMic emitted in invalid phase {other:?}"),
                }
            }
        }
    }
}

pub fn effects(items: &[Effect]) -> EffectBatch {
    let mut batch = EffectBatch::new();
    for item in items {
        batch.push(*item).expect("test effect batch fits capacity");
    }
    batch
}

pub fn proposal(
    listen_id: ListenId,
    attempt: RequestAttempt,
    verdict: Verdict,
    items: &[Effect],
) -> HostProposal {
    HostProposal {
        source: LAN,
        listen_id,
        attempt,
        verdict,
        effects: effects(items),
    }
}

pub fn ask(question: QuestionId) -> ReplyId {
    ask_question(question).expect("valid question reply")
}

pub fn confirm(question: QuestionId) -> ReplyId {
    confirm_correct(question).expect("valid confirm reply")
}

pub fn hint(question: QuestionId) -> ReplyId {
    give_hint(question).expect("valid hint reply")
}

pub fn reveal_err(question: QuestionId) -> ReplyId {
    reveal_after_errors(question).expect("valid reveal-after-errors reply")
}

pub fn reveal_skip(question: QuestionId) -> ReplyId {
    reveal_skipped(question).expect("valid reveal-skipped reply")
}

#[test]
fn core_fits_small_embedded_memory_budget() {
    assert!(core::mem::size_of::<Core>() <= 256);
}

#[test]
fn invalid_question_ids_return_none_without_overflow_or_aliasing() {
    assert_eq!(ask_question(QuestionId(0)), None);
    assert_eq!(ask_question(QuestionId(1001)), None);
    assert_eq!(ask_question(QuestionId(u16::MAX)), None);
    assert_eq!(confirm_correct(QuestionId(u16::MAX)), None);
    assert_eq!(give_hint(QuestionId(u16::MAX)), None);
    assert_eq!(reveal_after_errors(QuestionId(u16::MAX)), None);
    assert_eq!(reveal_skipped(QuestionId(u16::MAX)), None);
}
