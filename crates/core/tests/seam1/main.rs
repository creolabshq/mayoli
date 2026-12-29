#![allow(clippy::expect_used, clippy::panic)]

mod adapter_feedback;
mod commands;
mod full_quiz;
mod validation_and_recovery;

use mayoli_core::{
    Action, ActionId, Core, CoreSnapshot, DrawStrategy, Effect, EffectBatch, Event, HostProposal,
    HostTurnRequest, ListenId, ListenMode, ListeningIndicator, MicState, PhaseKind, QuizConfig,
    RequestAttempt, SpokenPrompt, StepNotice, StepOutput, TargetCapabilities, TurnStageKind,
    Verdict, reply_text,
};

pub struct SimulatedTarget {
    pub core: Core,
    pub spoken: Vec<SpokenPrompt>,
    pub indicators: Vec<ListeningIndicator>,
    pub host_requests: Vec<HostTurnRequest>,
    pub cleared_exchanges: Vec<Option<ListenId>>,
    pub stop_speech_count: usize,
    pub notices: Vec<StepNotice>,
    pub trace: Vec<(CoreSnapshot, StepOutput)>,
    pending_speech: Option<ActionId>,
    pending_indicator: Option<ActionId>,
    pending_mic: Option<ActionId>,
    pending_head_motion: Option<ActionId>,
}

impl SimulatedTarget {
    pub fn new(
        config: QuizConfig,
        capabilities: TargetCapabilities,
        draw_strategy: DrawStrategy,
    ) -> Self {
        let core = Core::new(config, capabilities, draw_strategy).expect("valid core setup");
        Self {
            core,
            spoken: Vec::new(),
            indicators: Vec::new(),
            host_requests: Vec::new(),
            cleared_exchanges: Vec::new(),
            stop_speech_count: 0,
            notices: Vec::new(),
            trace: Vec::new(),
            pending_speech: None,
            pending_indicator: None,
            pending_mic: None,
            pending_head_motion: None,
        }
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
            if self.pending_speech == Some(action_id) {
                self.pending_speech = None;
            }
            if self.pending_indicator == Some(action_id) {
                self.pending_indicator = None;
            }
            if self.pending_mic == Some(action_id) {
                self.pending_mic = None;
            }
            if self.pending_head_motion == Some(action_id) {
                self.pending_head_motion = None;
            }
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
                }
                Action::StopSpeech => {
                    self.stop_speech_count += 1;
                    self.pending_speech = None;
                }
                Action::SetIndicator {
                    action_id,
                    indicator,
                } => {
                    self.indicators.push(indicator);
                    self.pending_indicator = Some(action_id);
                }
                Action::OpenMic { action_id, .. } => {
                    self.pending_mic = Some(action_id);
                }
                Action::CloseMic { .. } => {
                    self.pending_mic = None;
                }
                Action::RequestHostTurn(request) => {
                    self.host_requests.push(request);
                }
                Action::ClearExchange { listen_id } => {
                    self.cleared_exchanges.push(listen_id);
                }
                Action::Express(_) => {}
                Action::HeadMotion { action_id, .. } => {
                    self.pending_head_motion = Some(action_id);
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
        for _ in 0..16 {
            if let Some(action_id) = self.pending_head_motion.take() {
                self.step(Event::ActionCompleted { action_id });
                continue;
            }
            if let Some(action_id) = self.pending_speech.take() {
                self.step(Event::ActionCompleted { action_id });
                continue;
            }
            if let Some(action_id) = self.pending_indicator.take() {
                self.step(Event::ActionCompleted { action_id });
                continue;
            }
            if let Some(action_id) = self.pending_mic.take() {
                self.step(Event::ActionCompleted { action_id });
                continue;
            }
            break;
        }
    }

    pub fn boot_and_start_quiz(&mut self) {
        self.step(Event::Ready);
        self.settle_adapter();
        self.step(Event::WakeGesture);
        self.settle_adapter();
        let listen_id = self.active_listen_id();
        self.step(Event::SpeechCaptured { listen_id });
        self.step(Event::HostProposal(proposal(
            listen_id,
            RequestAttempt::Initial,
            Verdict::AcceptPlay,
            &[Effect::StartGame],
        )));
        self.settle_adapter();
    }

    pub fn submit_turn(&mut self, verdict: Verdict, effects: &[Effect]) {
        let listen_id = self.active_listen_id();
        self.step(Event::SpeechCaptured { listen_id });
        self.step(Event::HostProposal(proposal(
            listen_id,
            RequestAttempt::Initial,
            verdict,
            effects,
        )));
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
        listen_id,
        attempt,
        verdict,
        effects: effects(items),
    }
}

#[test]
fn core_fits_small_embedded_memory_budget() {
    assert!(core::mem::size_of::<Core>() <= 256);
}
