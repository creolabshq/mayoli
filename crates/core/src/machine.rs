mod continuity;
mod dialogue;

use crate::access::{Access, VoiceLink};
use crate::collections::FixedList;
use crate::ids::{ActionId, ActionIdGenerator, ListenId, ListenIdGenerator, QuestionId, ReplyId};
use crate::protocol::{
    Action, ActionFailure, BatchRejection, CriticalIncident, Event, HostProposal, HostTurnRequest,
    LinkFailure, ListenMode, ListeningIndicator, MicState, PhaseKind, RequestAttempt, StartError,
    StepNotice, StepOutput, TargetCapabilities, TurnContext, TurnStageKind,
};
use crate::quiz::{DrawStrategy, MAX_QUESTIONS, QuizConfig, draw_questions, question_bit};
use crate::replies::{
    BRIEF_INSTRUCTIONS, OFFER_GAME, PAUSED_PROMPT, SILENCE_REPROMPT, STOP_ACK, SpokenPrompt,
    TRY_AGAIN_AFTER_FAILURE, WAKE_INVITATION, ask_question,
};
use crate::validator::{BatchTransition, ValidatedBatch, ValidationPhase, validate_proposal};
use continuity::{Connection, Interruption};

pub use dialogue::DialogueStep;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreSnapshot {
    pub phase: PhaseKind,
    pub dialogue_turn: Option<u8>,
    pub connected: Option<VoiceLink>,
    pub incident: Option<CriticalIncident>,
    pub stage: TurnStageKind,
    pub mic: MicState,
    pub indicator: ListeningIndicator,
    pub active_listen_id: Option<ListenId>,
    pub current_question: Option<QuestionId>,
    pub question_index: u8,
    pub total_questions: u8,
    pub attempts_used: u8,
    pub attempts_remaining: u8,
    pub hints_used: u8,
    pub hints_remaining: u8,
    pub score: u16,
    pub awaiting_confirmation: bool,
    pub games_completed: u32,
    pub wake_invitation_spoken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QuizProgress {
    questions: [QuestionId; MAX_QUESTIONS],
    total_questions: u8,
    current_index: u8,
    attempts_used: u8,
    hints_used: u8,
    score: u16,
    awaiting_confirmation: bool,
    silence_reprompts: u8,
}

impl QuizProgress {
    fn new(questions: FixedList<QuestionId, MAX_QUESTIONS>) -> Self {
        let mut order = [QuestionId(0); MAX_QUESTIONS];
        for (slot, question) in order.iter_mut().zip(&questions) {
            *slot = *question;
        }
        Self {
            questions: order,
            total_questions: questions.len() as u8,
            current_index: 0,
            attempts_used: 0,
            hints_used: 0,
            score: 0,
            awaiting_confirmation: false,
            silence_reprompts: 0,
        }
    }

    fn questions(&self) -> &[QuestionId] {
        &self.questions[..usize::from(self.total_questions)]
    }

    fn current_question(&self) -> Option<QuestionId> {
        self.questions()
            .get(usize::from(self.current_index))
            .copied()
    }

    fn has_next_question(&self) -> bool {
        self.current_index.saturating_add(1) < self.total_questions
    }

    fn advance_to_next(&mut self) {
        self.current_index = self.current_index.saturating_add(1);
        self.attempts_used = 0;
        self.hints_used = 0;
        self.awaiting_confirmation = false;
        self.silence_reprompts = 0;
    }

    fn question_mask(&self) -> u64 {
        let mut mask = 0u64;
        for id in self.questions() {
            mask |= question_bit(*id);
        }
        mask
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnStage {
    Speaking {
        speech_action: ActionId,
        prompt: SpokenPrompt,
        queued_prompt: Option<SpokenPrompt>,
    },
    WaitingForMicOff,
    ArmingListening {
        indicator_action: ActionId,
    },
    Listening {
        listen_id: ListenId,
        mic_action: ActionId,
    },
    AwaitingHost {
        listen_id: ListenId,
        attempt: RequestAttempt,
    },
    PausedMicOff,
    Interrupted {
        reason: Interruption,
        speech_action: Option<ActionId>,
        pending_reply: Option<ReplyId>,
    },
    WaitingForRetryGesture {
        speech_action: Option<ActionId>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Booting,
    SpeakingWakeInvitation {
        speech_action: ActionId,
        replacement: Option<QuizConfig>,
    },
    SpeakingClosing {
        speech_action: ActionId,
    },
    Resting,
    OfferPlay {
        stage: TurnStage,
    },
    ExplainingRules {
        progress: QuizProgress,
        stage: TurnStage,
    },
    InQuestion {
        progress: QuizProgress,
        stage: TurnStage,
    },
    Dialogue {
        turn: u8,
        prompt: ReplyId,
        stage: TurnStage,
    },
    Paused {
        started_ms: u64,
        progress: QuizProgress,
        stage: TurnStage,
    },
    OfferReplay {
        last_score: u16,
        total_questions: u8,
        stage: TurnStage,
    },
}

impl State {
    fn turn_stage_and_mode(&self) -> Option<(TurnStage, ListenMode)> {
        match *self {
            Self::OfferPlay { stage } => Some((stage, ListenMode::OfferPlay)),
            Self::ExplainingRules { stage, .. } | Self::InQuestion { stage, .. } => {
                Some((stage, ListenMode::QuizAnswer))
            }
            Self::Dialogue { stage, .. } => Some((stage, ListenMode::Dialogue)),
            Self::Paused { stage, .. } => Some((stage, ListenMode::PauseCommandsOnly)),
            Self::OfferReplay { stage, .. } => Some((stage, ListenMode::OfferReplay)),
            Self::Booting
            | Self::SpeakingWakeInvitation { .. }
            | Self::SpeakingClosing { .. }
            | Self::Resting => None,
        }
    }

    fn set_turn_stage(&mut self, next: TurnStage) {
        match self {
            Self::OfferPlay { stage }
            | Self::ExplainingRules { stage, .. }
            | Self::InQuestion { stage, .. }
            | Self::Dialogue { stage, .. }
            | Self::Paused { stage, .. }
            | Self::OfferReplay { stage, .. } => *stage = next,
            Self::Booting
            | Self::SpeakingWakeInvitation { .. }
            | Self::SpeakingClosing { .. }
            | Self::Resting => {}
        }
    }
}

pub struct Core {
    access: Access,
    connection: Connection,
    now_ms: u64,
    game_visible: bool,
    config: QuizConfig,
    capabilities: TargetCapabilities,
    draw_strategy: DrawStrategy,
    state: State,
    action_ids: ActionIdGenerator,
    listen_ids: ListenIdGenerator,
    pending_mic_off_indicator: Option<ActionId>,
    pending_head_motion: Option<ActionId>,
    previous_round_mask: u64,
    rounds_started: u32,
    games_completed: u32,
    wake_invitation_spoken: bool,
}

impl Core {
    pub fn new(
        config: QuizConfig,
        capabilities: TargetCapabilities,
        draw_strategy: DrawStrategy,
    ) -> Result<Self, StartError> {
        if let Some(missing) = capabilities.missing_essential() {
            return Err(StartError::MissingEssentialCapability(missing));
        }
        Ok(Self {
            access: Access::default(),
            connection: Connection::default(),
            now_ms: 0,
            game_visible: !capabilities.requires_visible_window,
            config,
            capabilities,
            draw_strategy,
            state: State::Booting,
            action_ids: ActionIdGenerator::new(),
            listen_ids: ListenIdGenerator::new(),
            pending_mic_off_indicator: None,
            pending_head_motion: None,
            previous_round_mask: 0,
            rounds_started: 0,
            games_completed: 0,
            wake_invitation_spoken: false,
        })
    }

    #[must_use]
    pub fn access(&self) -> &Access {
        &self.access
    }

    #[must_use]
    pub fn config(&self) -> QuizConfig {
        self.config
    }

    #[must_use]
    pub fn can_launch(&self) -> bool {
        self.game_visible && self.access.incident.is_none()
    }

    pub fn stage_replacement(&mut self, config: QuizConfig) -> Option<StepOutput> {
        if !self.can_launch() || !self.is_idle() {
            return None;
        }
        Some(self.invite(Some(config)))
    }

    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.pending_mic_off_indicator.is_none()
            && matches!(self.state, State::Resting | State::Booting)
    }

    pub fn configure(&mut self, config: QuizConfig) {
        if self.state.turn_stage_and_mode().is_none() {
            self.config = config;
        }
    }

    pub fn adopt(&mut self, previous: &mut Self) -> bool {
        let ready = self.is_idle() && previous.is_idle();
        if ready {
            self.access = core::mem::take(&mut previous.access);
            self.connection = Connection::Offline;
            previous.connection = Connection::Offline;
            self.now_ms = previous.now_ms;
            self.game_visible = previous.game_visible;
            self.action_ids = previous.action_ids;
            self.listen_ids = previous.listen_ids;
        }
        ready
    }

    #[must_use]
    pub fn capabilities(&self) -> TargetCapabilities {
        self.capabilities
    }

    #[must_use]
    pub fn snapshot(&self) -> CoreSnapshot {
        let (phase, stage, mic, indicator, active_listen_id) = self.stage_fields();
        let (
            current_question,
            question_index,
            total_questions,
            attempts_used,
            attempts_remaining,
            hints_used,
            hints_remaining,
            score,
            awaiting_confirmation,
        ) = match &self.state {
            State::ExplainingRules { progress, .. }
            | State::InQuestion { progress, .. }
            | State::Paused { progress, .. } => (
                progress.current_question(),
                progress.current_index,
                progress.total_questions,
                progress.attempts_used,
                self.config
                    .attempts_per_question()
                    .saturating_sub(progress.attempts_used),
                progress.hints_used,
                self.config
                    .max_hints_per_question()
                    .saturating_sub(progress.hints_used),
                progress.score,
                progress.awaiting_confirmation,
            ),
            State::OfferReplay {
                last_score,
                total_questions,
                ..
            } => (
                None,
                *total_questions,
                *total_questions,
                0,
                0,
                0,
                0,
                *last_score,
                false,
            ),
            State::Booting
            | State::SpeakingWakeInvitation { .. }
            | State::SpeakingClosing { .. }
            | State::Resting
            | State::OfferPlay { .. }
            | State::Dialogue { .. } => (None, 0, 0, 0, 0, 0, 0, 0, false),
        };

        CoreSnapshot {
            phase,
            dialogue_turn: match self.state {
                State::Dialogue { turn, .. } => Some(turn),
                _ => None,
            },
            connected: self.connection.ready(),
            incident: self.access.incident,
            stage,
            mic,
            indicator,
            active_listen_id,
            current_question,
            question_index,
            total_questions,
            attempts_used,
            attempts_remaining,
            hints_used,
            hints_remaining,
            score,
            awaiting_confirmation,
            games_completed: self.games_completed,
            wake_invitation_spoken: self.wake_invitation_spoken,
        }
    }

    pub fn handle(&mut self, event: Event) -> StepOutput {
        match event {
            Event::Ready => self.on_ready(),
            Event::TimeAdvanced { now_ms } => self.on_time_advanced(now_ms),
            Event::Access(event) => self.on_access(event),
            Event::HostReady(link) => self.on_host_ready(link),
            Event::CriticalIncident(incident) => self.on_critical_incident(incident),
            Event::ProtectionRestored => {
                if self.access.incident.take().is_some() {
                    self.access.revoke_voice();
                }
                StepOutput::empty()
            }
            Event::LinkLost { link, cause } => self.on_link_lost(link, cause),
            Event::GameVisibility(visibility) => self.on_game_visibility(visibility),
            Event::WakeGesture => self.on_wake_gesture(None),
            Event::StopGesture => self.on_stop_gesture(),
            Event::ActionCompleted { action_id } => self.on_action_completed(action_id),
            Event::ActionFailed { action_id, reason } => self.on_action_failed(action_id, reason),
            Event::SpeechCaptured { listen_id } => self.on_speech_captured(listen_id),
            Event::SilenceTimeout { listen_id } => self.on_silence_timeout(listen_id),
            Event::HostProposal(proposal) => self.on_host_proposal(proposal),
            Event::HostMalformed {
                source,
                listen_id,
                attempt,
            } => self.on_host_malformed(source, listen_id, attempt),
            Event::HostOutOfMemory {
                source,
                listen_id,
                attempt,
            } => match self.check_host_envelope(listen_id, attempt) {
                Ok(_) => self.on_link_lost(source, LinkFailure::HostOutOfMemory),
                Err(notice) => StepOutput::with_notice(notice),
            },
            Event::HostTimeout { listen_id, attempt } => self.on_host_timeout(listen_id, attempt),
        }
    }

    fn stage_fields(
        &self,
    ) -> (
        PhaseKind,
        TurnStageKind,
        MicState,
        ListeningIndicator,
        Option<ListenId>,
    ) {
        let phase = match self.state {
            State::Booting => PhaseKind::Booting,
            State::SpeakingWakeInvitation { .. }
            | State::SpeakingClosing { .. }
            | State::Resting => PhaseKind::Resting,
            State::OfferPlay { .. } => PhaseKind::OfferPlay,
            State::ExplainingRules { .. } => PhaseKind::ExplainingRules,
            State::InQuestion { .. } => PhaseKind::InQuestion,
            State::Dialogue { .. } => PhaseKind::Dialogue,
            State::Paused { .. } => PhaseKind::Paused,
            State::OfferReplay { .. } => PhaseKind::OfferReplay,
        };
        if let Some((stage, mode)) = self.state.turn_stage_and_mode() {
            let (kind, mic, indicator, listen_id) =
                turn_stage_fields(stage, listening_indicator_for(mode));
            return (phase, kind, mic, indicator, listen_id);
        }
        let stage_kind = match self.state {
            State::SpeakingWakeInvitation { .. } | State::SpeakingClosing { .. } => {
                TurnStageKind::Speaking
            }
            _ => TurnStageKind::Idle,
        };
        (
            phase,
            stage_kind,
            MicState::Off,
            ListeningIndicator::MicOff,
            None,
        )
    }

    fn on_ready(&mut self) -> StepOutput {
        if !self.can_launch() || self.wake_invitation_spoken || self.state != State::Booting {
            return StepOutput::empty();
        }
        self.invite(None)
    }

    fn invite(&mut self, replacement: Option<QuizConfig>) -> StepOutput {
        let mut output = StepOutput::empty();
        self.emit_indicator(&mut output, ListeningIndicator::MicOff);
        let speech_action = self.emit_speak(&mut output, SpokenPrompt::Reply(WAKE_INVITATION));
        self.state = State::SpeakingWakeInvitation {
            speech_action,
            replacement,
        };
        output
    }

    fn on_stop_gesture(&mut self) -> StepOutput {
        let mut output = StepOutput::empty();
        if matches!(self.connection, Connection::Lost { .. }) {
            self.connection = Connection::Offline;
        }
        self.pending_head_motion = None;
        match self.state {
            State::Booting | State::Resting => return output,
            State::SpeakingWakeInvitation { .. } | State::SpeakingClosing { .. } => {
                output.push_action(Action::StopSpeech);
                self.state = State::Resting;
                return output;
            }
            _ => {
                if let Some((stage, _)) = self.state.turn_stage_and_mode() {
                    self.teardown_turn_stage(stage, &mut output);
                }
            }
        }
        self.emit_indicator(&mut output, ListeningIndicator::MicOff);
        self.state = State::Resting;
        output
    }

    fn on_action_completed(&mut self, action_id: ActionId) -> StepOutput {
        if self.pending_mic_off_indicator == Some(action_id) {
            self.pending_mic_off_indicator = None;
            let mut output = StepOutput::empty();
            if let Some((TurnStage::WaitingForMicOff, mode)) = self.state.turn_stage_and_mode() {
                let stage = self.arm_listening(mode, &mut output);
                self.state.set_turn_stage(stage);
            }
            return output;
        }
        if self.pending_head_motion == Some(action_id) {
            self.pending_head_motion = None;
            return StepOutput::empty();
        }

        let mut output = StepOutput::empty();
        match self.state {
            State::SpeakingWakeInvitation {
                speech_action,
                replacement,
            } if speech_action == action_id => {
                if let Some(config) = replacement {
                    self.config = config;
                    self.reset_history();
                }
                self.wake_invitation_spoken = true;
                self.state = State::Resting;
                return output;
            }
            State::SpeakingClosing { speech_action } if speech_action == action_id => {
                self.state = State::Resting;
                return output;
            }
            State::ExplainingRules {
                progress,
                stage: TurnStage::Speaking { speech_action, .. },
            } if speech_action == action_id => {
                self.ask_current_question(progress, None, false, &mut output);
                return output;
            }
            _ => {}
        }

        let Some((stage, mode)) = self.state.turn_stage_and_mode() else {
            return StepOutput::with_notice(StepNotice::IgnoredStaleActionId(action_id));
        };
        if let TurnStage::Interrupted {
            reason,
            speech_action: Some(expected),
            pending_reply,
        } = stage
        {
            if action_id == expected {
                self.finish_interruption_speech(reason, pending_reply, true, &mut output);
                return output;
            }
        }
        let Some(next_stage) =
            self.advance_turn_stage_on_complete(stage, action_id, mode, &mut output)
        else {
            return StepOutput::with_notice(StepNotice::IgnoredStaleActionId(action_id));
        };
        self.state.set_turn_stage(next_stage);
        output
    }

    fn indicator_failed(&mut self, action_id: ActionId) -> StepOutput {
        let mut output = self.on_critical_incident(CriticalIncident::ListeningIndicator);
        output.notice = Some(StepNotice::ListeningIndicatorFailed(action_id));
        output
    }

    fn on_action_failed(&mut self, action_id: ActionId, _reason: ActionFailure) -> StepOutput {
        if self.pending_head_motion == Some(action_id) {
            self.pending_head_motion = None;
            return StepOutput::empty();
        }
        if self.pending_mic_off_indicator == Some(action_id) {
            self.pending_mic_off_indicator = None;
            return self.indicator_failed(action_id);
        }

        let mut output = StepOutput::empty();
        match self.state {
            State::SpeakingWakeInvitation { speech_action, .. } if speech_action == action_id => {
                output.push_action(Action::StopSpeech);
                self.state = if self.wake_invitation_spoken {
                    State::Resting
                } else {
                    State::Booting
                };
                return output;
            }
            State::SpeakingClosing { speech_action } if speech_action == action_id => {
                self.state = State::Resting;
                return output;
            }
            _ => {}
        }

        let Some((stage, mode)) = self.state.turn_stage_and_mode() else {
            return StepOutput::with_notice(StepNotice::IgnoredStaleActionId(action_id));
        };
        let is_paused = mode == ListenMode::PauseCommandsOnly;
        match stage {
            TurnStage::Interrupted {
                reason,
                speech_action: Some(expected),
                pending_reply,
            } if action_id == expected => {
                self.finish_interruption_speech(reason, pending_reply, false, &mut output);
            }
            TurnStage::Speaking { speech_action, .. } if speech_action == action_id => {
                output.push_action(Action::ClearExchange { listen_id: None });
                self.emit_indicator(&mut output, ListeningIndicator::MicOff);
                self.state.set_turn_stage(if is_paused {
                    TurnStage::PausedMicOff
                } else {
                    TurnStage::WaitingForRetryGesture {
                        speech_action: None,
                    }
                });
            }
            TurnStage::ArmingListening { indicator_action } if indicator_action == action_id => {
                return self.indicator_failed(action_id);
            }
            TurnStage::Listening {
                listen_id,
                mic_action,
            } if mic_action == action_id => {
                output.push_action(Action::ClearExchange {
                    listen_id: Some(listen_id),
                });
                self.emit_indicator(&mut output, ListeningIndicator::MicOff);
                if is_paused {
                    self.state.set_turn_stage(TurnStage::PausedMicOff);
                } else {
                    let speech_action =
                        self.emit_speak(&mut output, SpokenPrompt::Reply(TRY_AGAIN_AFTER_FAILURE));
                    self.state
                        .set_turn_stage(TurnStage::WaitingForRetryGesture {
                            speech_action: Some(speech_action),
                        });
                }
            }
            TurnStage::WaitingForRetryGesture {
                speech_action: Some(expected),
            } if expected == action_id => {
                self.state.set_turn_stage(if is_paused {
                    TurnStage::PausedMicOff
                } else {
                    TurnStage::WaitingForRetryGesture {
                        speech_action: None,
                    }
                });
            }
            _ => {
                output.notice = Some(StepNotice::IgnoredStaleActionId(action_id));
            }
        }
        output
    }

    fn on_speech_captured(&mut self, listen_id: ListenId) -> StepOutput {
        let Some(destination) = self.connection.ready() else {
            return StepOutput::with_notice(StepNotice::IgnoredStaleListenId(listen_id));
        };
        if self.listening_listen_id() != Some(listen_id) {
            return StepOutput::with_notice(StepNotice::IgnoredStaleListenId(listen_id));
        }

        let mut output = StepOutput::empty();
        output.push_action(Action::CloseMic {
            listen_id: Some(listen_id),
        });
        self.emit_indicator(&mut output, ListeningIndicator::MicOff);

        self.request_host(destination, listen_id, None, &mut output);
        output
    }

    fn request_host(
        &mut self,
        destination: VoiceLink,
        listen_id: ListenId,
        previous_rejection: Option<BatchRejection>,
        output: &mut StepOutput,
    ) {
        let attempt = if previous_rejection.is_some() {
            RequestAttempt::Retry
        } else {
            RequestAttempt::Initial
        };
        self.state
            .set_turn_stage(TurnStage::AwaitingHost { listen_id, attempt });
        if matches!(self.state, State::Paused { .. }) {
            output.push_action(Action::RequestPauseCommand {
                destination,
                listen_id,
                attempt,
            });
        } else {
            output.push_action(Action::RequestHostTurn(HostTurnRequest {
                destination,
                listen_id,
                attempt,
                context: self.turn_context(),
                previous_rejection,
            }));
        }
    }

    fn on_silence_timeout(&mut self, listen_id: ListenId) -> StepOutput {
        if self.listening_listen_id() != Some(listen_id) {
            return StepOutput::with_notice(StepNotice::IgnoredStaleListenId(listen_id));
        }

        if matches!(self.state, State::Paused { .. }) {
            return StepOutput::empty();
        }
        let mut output = StepOutput::empty();
        output.push_action(Action::CloseMic {
            listen_id: Some(listen_id),
        });
        output.push_action(Action::ClearExchange {
            listen_id: Some(listen_id),
        });
        self.emit_indicator(&mut output, ListeningIndicator::MicOff);

        match self.state {
            State::OfferPlay { .. } | State::OfferReplay { .. } | State::Dialogue { .. } => {
                self.state = State::Resting;
            }
            State::InQuestion { mut progress, .. } => {
                if progress.silence_reprompts == 0 {
                    progress.silence_reprompts = 1;
                    self.ask_current_question(progress, Some(SILENCE_REPROMPT), false, &mut output);
                } else {
                    progress.silence_reprompts = 0;
                    self.enter_pause(progress, PAUSED_PROMPT, false, &mut output);
                }
            }
            State::Paused { .. }
            | State::Booting
            | State::SpeakingWakeInvitation { .. }
            | State::SpeakingClosing { .. }
            | State::Resting
            | State::ExplainingRules { .. } => {}
        }
        output
    }

    fn on_host_proposal(&mut self, proposal: HostProposal) -> StepOutput {
        let mic_was_open =
            match self.check_host_response(proposal.source, proposal.listen_id, proposal.attempt) {
                Ok(info) => info,
                Err(notice) => return StepOutput::with_notice(notice),
            };

        let Some(validation_phase) = self.validation_phase() else {
            return StepOutput::with_notice(StepNotice::IgnoredStaleListenId(proposal.listen_id));
        };

        match validate_proposal(&proposal, validation_phase, self.capabilities) {
            Ok(validated) => {
                let mut output = StepOutput::empty();
                if mic_was_open {
                    output.push_action(Action::CloseMic {
                        listen_id: Some(proposal.listen_id),
                    });
                }
                output.push_action(Action::ClearExchange {
                    listen_id: Some(proposal.listen_id),
                });
                self.apply_validated_batch(validated, mic_was_open, &mut output);
                output
            }
            Err(reason) => self.handle_rejected_turn(
                proposal.source,
                proposal.listen_id,
                proposal.attempt,
                mic_was_open,
                reason,
            ),
        }
    }

    fn on_host_malformed(
        &mut self,
        source: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
    ) -> StepOutput {
        let mic_was_open = match self.check_host_response(source, listen_id, attempt) {
            Ok(info) => info,
            Err(notice) => return StepOutput::with_notice(notice),
        };
        self.handle_rejected_turn(
            source,
            listen_id,
            attempt,
            mic_was_open,
            BatchRejection::MalformedProposal,
        )
    }

    fn on_host_timeout(&mut self, listen_id: ListenId, attempt: RequestAttempt) -> StepOutput {
        let mic_was_open = match self.check_host_envelope(listen_id, attempt) {
            Ok(info) => info,
            Err(notice) => return StepOutput::with_notice(notice),
        };
        let mut output = StepOutput::empty();
        self.enter_retry_gesture_after_failure(listen_id, mic_was_open, &mut output);
        output
    }

    fn check_host_response(
        &mut self,
        source: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
    ) -> Result<bool, StepNotice> {
        let open = self.check_host_envelope(listen_id, attempt)?;
        if !self.connection.confirm_presence(source, self.now_ms) {
            return Err(StepNotice::AccessDenied);
        }
        Ok(open)
    }

    fn check_host_envelope(
        &self,
        listen_id: ListenId,
        attempt: RequestAttempt,
    ) -> Result<bool, StepNotice> {
        let Some((stage, _)) = self.state.turn_stage_and_mode() else {
            return Err(StepNotice::IgnoredStaleListenId(listen_id));
        };
        let active = match stage {
            TurnStage::Listening {
                listen_id: active, ..
            } => Some((active, RequestAttempt::Initial, true)),
            TurnStage::AwaitingHost {
                listen_id: active,
                attempt: expected,
            } => Some((active, expected, false)),
            TurnStage::Speaking { .. }
            | TurnStage::WaitingForMicOff
            | TurnStage::ArmingListening { .. }
            | TurnStage::PausedMicOff
            | TurnStage::Interrupted { .. }
            | TurnStage::WaitingForRetryGesture { .. } => None,
        };
        let Some((active_id, expected_attempt, mic_was_open)) = active else {
            return Err(StepNotice::IgnoredStaleListenId(listen_id));
        };
        if active_id != listen_id {
            return Err(StepNotice::IgnoredStaleListenId(listen_id));
        }
        if attempt != expected_attempt {
            return Err(StepNotice::IgnoredStaleAttempt {
                listen_id,
                got: attempt,
                expected: expected_attempt,
            });
        }
        Ok(mic_was_open)
    }

    fn handle_rejected_turn(
        &mut self,
        destination: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
        mic_was_open: bool,
        reason: BatchRejection,
    ) -> StepOutput {
        let mut output = StepOutput::with_notice(StepNotice::BatchRejected {
            listen_id,
            attempt,
            reason,
        });

        match attempt {
            RequestAttempt::Initial => {
                if mic_was_open {
                    output.push_action(Action::CloseMic {
                        listen_id: Some(listen_id),
                    });
                    self.emit_indicator(&mut output, ListeningIndicator::MicOff);
                }
                self.request_host(destination, listen_id, Some(reason), &mut output);
            }
            RequestAttempt::Retry => {
                self.enter_retry_gesture_after_failure(listen_id, mic_was_open, &mut output);
            }
        }
        output
    }

    fn finish_exchange(
        &mut self,
        listen_id: ListenId,
        mic_was_open: bool,
        output: &mut StepOutput,
    ) {
        if mic_was_open {
            output.push_action(Action::CloseMic {
                listen_id: Some(listen_id),
            });
            self.emit_indicator(output, ListeningIndicator::MicOff);
        }
        output.push_action(Action::ClearExchange {
            listen_id: Some(listen_id),
        });
    }

    fn enter_retry_gesture_after_failure(
        &mut self,
        listen_id: ListenId,
        mic_was_open: bool,
        output: &mut StepOutput,
    ) {
        self.finish_exchange(listen_id, mic_was_open, output);
        let speech_action = self.emit_speak(output, SpokenPrompt::Reply(TRY_AGAIN_AFTER_FAILURE));
        self.state
            .set_turn_stage(TurnStage::WaitingForRetryGesture {
                speech_action: Some(speech_action),
            });
    }

    fn apply_validated_batch(
        &mut self,
        batch: ValidatedBatch,
        mic_was_open: bool,
        output: &mut StepOutput,
    ) {
        if let Some(reaction) = batch.express {
            output.push_action(Action::Express(reaction));
        }
        if let Some(motion) = batch.head_motion {
            let action_id = self.action_ids.allocate();
            self.pending_head_motion = Some(action_id);
            output.push_action(Action::HeadMotion { action_id, motion });
        }

        match batch.transition {
            BatchTransition::StartGame => {
                if mic_was_open {
                    self.emit_indicator(output, ListeningIndicator::MicOff);
                }
                let progress = self.start_new_round();
                self.explain_rules(progress, output);
            }
            BatchTransition::RestartGameWithoutInstructions => {
                let progress = self.start_new_round();
                self.ask_current_question(progress, batch.speak, mic_was_open, output);
            }
            BatchTransition::FinishToRest => {
                self.pending_head_motion = None;
                if mic_was_open {
                    self.emit_indicator(output, ListeningIndicator::MicOff);
                }
                let closing_reply = batch.speak.or_else(|| {
                    matches!(self.state, State::InQuestion { .. } | State::Paused { .. })
                        .then_some(STOP_ACK)
                });
                if let Some(reply) = closing_reply {
                    let speech_action = self.emit_speak(output, SpokenPrompt::Reply(reply));
                    self.state = State::SpeakingClosing { speech_action };
                } else {
                    self.state = State::Resting;
                }
            }
            BatchTransition::EnterPause => {
                if let State::InQuestion { mut progress, .. } = self.state {
                    progress.silence_reprompts = 0;
                    let reply = batch.speak.unwrap_or(PAUSED_PROMPT);
                    self.enter_pause(progress, reply, mic_was_open, output);
                }
            }
            BatchTransition::ResumeFromPause => {
                if let State::Paused { mut progress, .. } = self.state {
                    progress.silence_reprompts = 0;
                    self.ask_current_question(progress, batch.speak, mic_was_open, output);
                }
            }
            BatchTransition::AdvanceQuestion => {
                if let State::InQuestion { mut progress, .. } = self.state {
                    progress.attempts_used =
                        progress.attempts_used.saturating_add(batch.consume_attempt);
                    progress.hints_used = progress.hints_used.saturating_add(batch.consume_hint);
                    progress.score = progress.score.saturating_add(u16::from(batch.award_points));
                    progress.silence_reprompts = 0;
                    if let Some(awaiting) = batch.awaiting_confirmation {
                        progress.awaiting_confirmation = awaiting;
                    }

                    if progress.has_next_question() {
                        progress.advance_to_next();
                        self.ask_current_question(progress, batch.speak, mic_was_open, output);
                    } else {
                        self.games_completed = self.games_completed.saturating_add(1);
                        let score = progress.score;
                        let total = progress.total_questions;
                        self.start_offer_replay(score, total, batch.speak, mic_was_open, output);
                    }
                }
            }
            BatchTransition::Stay => match self.state {
                State::OfferPlay { .. } => {
                    if mic_was_open {
                        self.emit_indicator(output, ListeningIndicator::MicOff);
                    }
                    self.start_offer_play(batch.speak, output);
                }
                State::OfferReplay {
                    last_score,
                    total_questions,
                    ..
                } => {
                    let lead_in = if batch.repeat_prompt && batch.speak.is_none() {
                        None
                    } else {
                        batch.speak
                    };
                    self.start_offer_replay(
                        last_score,
                        total_questions,
                        lead_in,
                        mic_was_open,
                        output,
                    );
                }
                State::InQuestion { mut progress, .. } => {
                    if mic_was_open {
                        self.emit_indicator(output, ListeningIndicator::MicOff);
                    }
                    progress.attempts_used =
                        progress.attempts_used.saturating_add(batch.consume_attempt);
                    progress.hints_used = progress.hints_used.saturating_add(batch.consume_hint);
                    progress.score = progress.score.saturating_add(u16::from(batch.award_points));
                    progress.silence_reprompts = 0;
                    if let Some(awaiting) = batch.awaiting_confirmation {
                        progress.awaiting_confirmation = awaiting;
                    }
                    let reply = batch.speak.unwrap_or_else(|| {
                        progress
                            .current_question()
                            .and_then(ask_question)
                            .unwrap_or(OFFER_GAME)
                    });
                    let stage = self.speak_turn(SpokenPrompt::Reply(reply), None, output);
                    self.state = State::InQuestion { progress, stage };
                }
                State::Paused { .. }
                | State::Booting
                | State::Dialogue { .. }
                | State::SpeakingWakeInvitation { .. }
                | State::SpeakingClosing { .. }
                | State::Resting
                | State::ExplainingRules { .. } => {}
            },
        }
    }

    fn explain_rules(&mut self, progress: QuizProgress, output: &mut StepOutput) {
        let stage = self.speak_turn(SpokenPrompt::Reply(BRIEF_INSTRUCTIONS), None, output);
        self.state = State::ExplainingRules { progress, stage };
    }

    fn start_offer_play(&mut self, reply: Option<ReplyId>, output: &mut StepOutput) {
        let prompt = SpokenPrompt::Reply(reply.unwrap_or(OFFER_GAME));
        let stage = self.speak_turn(prompt, None, output);
        self.state = State::OfferPlay { stage };
    }

    fn start_new_round(&mut self) -> QuizProgress {
        let drawn = draw_questions(
            self.config.difficulty(),
            self.config.question_count(),
            self.previous_round_mask,
            self.draw_strategy,
            self.rounds_started,
        );
        self.rounds_started = self.rounds_started.saturating_add(1);
        let progress = QuizProgress::new(drawn);
        self.previous_round_mask = progress.question_mask();
        progress
    }

    fn ask_current_question(
        &mut self,
        progress: QuizProgress,
        lead_in: Option<ReplyId>,
        emit_mic_off: bool,
        output: &mut StepOutput,
    ) {
        let Some(question_reply) = progress.current_question().and_then(ask_question) else {
            self.state = State::Resting;
            return;
        };
        let question_prompt = SpokenPrompt::Reply(question_reply);
        if emit_mic_off {
            self.emit_indicator(output, ListeningIndicator::MicOff);
        }
        let stage = self.speak_turn(question_prompt, lead_in, output);
        self.state = State::InQuestion { progress, stage };
    }

    fn enter_pause(
        &mut self,
        progress: QuizProgress,
        reply: ReplyId,
        emit_mic_off: bool,
        output: &mut StepOutput,
    ) {
        if emit_mic_off {
            self.emit_indicator(output, ListeningIndicator::MicOff);
        }
        let stage = self.speak_turn(SpokenPrompt::Reply(reply), None, output);
        self.state = State::Paused {
            started_ms: match self.state {
                State::Paused { started_ms, .. } => started_ms,
                _ => self.now_ms,
            },
            progress,
            stage,
        };
    }

    fn start_offer_replay(
        &mut self,
        last_score: u16,
        total_questions: u8,
        lead_in: Option<ReplyId>,
        emit_mic_off: bool,
        output: &mut StepOutput,
    ) {
        let recap_prompt = SpokenPrompt::ScoreAndOfferReplay {
            score: last_score,
            total: total_questions,
        };
        if emit_mic_off {
            self.emit_indicator(output, ListeningIndicator::MicOff);
        }
        let stage = self.speak_turn(recap_prompt, lead_in, output);
        self.state = State::OfferReplay {
            last_score,
            total_questions,
            stage,
        };
    }

    fn speak_turn(
        &mut self,
        prompt: SpokenPrompt,
        lead_in: Option<ReplyId>,
        output: &mut StepOutput,
    ) -> TurnStage {
        let (prompt, queued_prompt) = match lead_in {
            Some(reply) => (SpokenPrompt::Reply(reply), Some(prompt)),
            None => (prompt, None),
        };
        TurnStage::Speaking {
            speech_action: self.emit_speak(output, prompt),
            prompt,
            queued_prompt,
        }
    }

    fn arm_listening(&mut self, mode: ListenMode, output: &mut StepOutput) -> TurnStage {
        if self.pending_mic_off_indicator.is_some() {
            return TurnStage::WaitingForMicOff;
        }
        let indicator_action = self.emit_indicator(output, listening_indicator_for(mode));
        TurnStage::ArmingListening { indicator_action }
    }

    fn advance_turn_stage_on_complete(
        &mut self,
        stage: TurnStage,
        action_id: ActionId,
        mode: ListenMode,
        output: &mut StepOutput,
    ) -> Option<TurnStage> {
        match stage {
            TurnStage::Speaking {
                speech_action,
                queued_prompt,
                ..
            } if speech_action == action_id => Some(match queued_prompt {
                Some(prompt) => self.speak_turn(prompt, None, output),
                None => self.arm_listening(mode, output),
            }),
            TurnStage::ArmingListening { indicator_action } if indicator_action == action_id => {
                let listen_id = self.listen_ids.allocate();
                let mic_action = self.action_ids.allocate();
                output.push_action(Action::OpenMic {
                    destination: self.connection.ready()?,
                    action_id: mic_action,
                    listen_id,
                    mode,
                });
                Some(TurnStage::Listening {
                    listen_id,
                    mic_action,
                })
            }
            TurnStage::Listening {
                listen_id,
                mic_action,
            } if mic_action == action_id => Some(TurnStage::Listening {
                listen_id,
                mic_action,
            }),
            TurnStage::WaitingForRetryGesture {
                speech_action: Some(expected),
            } if expected == action_id => Some(TurnStage::WaitingForRetryGesture {
                speech_action: None,
            }),
            _ => None,
        }
    }

    fn teardown_turn_stage(&self, stage: TurnStage, output: &mut StepOutput) {
        match stage {
            TurnStage::Speaking { .. }
            | TurnStage::Interrupted {
                speech_action: Some(_),
                ..
            }
            | TurnStage::WaitingForRetryGesture {
                speech_action: Some(_),
            } => {
                output.push_action(Action::StopSpeech);
                output.push_action(Action::ClearExchange { listen_id: None });
            }
            TurnStage::Listening { listen_id, .. } => {
                output.push_action(Action::CloseMic {
                    listen_id: Some(listen_id),
                });
                output.push_action(Action::ClearExchange {
                    listen_id: Some(listen_id),
                });
            }
            TurnStage::AwaitingHost { listen_id, .. } => {
                output.push_action(Action::ClearExchange {
                    listen_id: Some(listen_id),
                });
            }
            TurnStage::WaitingForMicOff
            | TurnStage::ArmingListening { .. }
            | TurnStage::PausedMicOff
            | TurnStage::Interrupted {
                speech_action: None,
                ..
            }
            | TurnStage::WaitingForRetryGesture {
                speech_action: None,
            } => {
                output.push_action(Action::ClearExchange { listen_id: None });
            }
        }
        output.push_action(Action::StopSending);
    }

    fn listening_listen_id(&self) -> Option<ListenId> {
        match self.state.turn_stage_and_mode() {
            Some((TurnStage::Listening { listen_id, .. }, _)) => Some(listen_id),
            _ => None,
        }
    }

    fn validation_phase(&self) -> Option<ValidationPhase> {
        match self.state {
            State::OfferPlay { .. } => Some(ValidationPhase::OfferPlay),
            State::OfferReplay { .. } => Some(ValidationPhase::OfferReplay),
            State::Paused { .. } => Some(ValidationPhase::Paused),
            State::InQuestion { progress, .. } => Some(ValidationPhase::InQuestion {
                config: self.config,
                current_question: progress.current_question()?,
                attempts_used: progress.attempts_used,
                hints_used: progress.hints_used,
            }),
            State::Booting
            | State::Dialogue { .. }
            | State::SpeakingWakeInvitation { .. }
            | State::SpeakingClosing { .. }
            | State::Resting
            | State::ExplainingRules { .. } => None,
        }
    }

    fn turn_context(&self) -> TurnContext {
        let snapshot = self.snapshot();
        let max_points_this_question = match self.state {
            State::InQuestion { progress, .. } => self
                .config
                .points_for_correct_answer(progress.hints_used > 0),
            _ => 0,
        };
        TurnContext {
            phase: snapshot.phase,
            dialogue_turn: snapshot.dialogue_turn,
            current_question: snapshot.current_question,
            question_index: snapshot.question_index,
            total_questions: snapshot.total_questions,
            attempts_used: snapshot.attempts_used,
            attempts_remaining: snapshot.attempts_remaining,
            hints_used: snapshot.hints_used,
            hints_remaining: snapshot.hints_remaining,
            score: snapshot.score,
            max_points_this_question,
            awaiting_confirmation: snapshot.awaiting_confirmation,
            capabilities: self.capabilities,
        }
    }

    fn emit_speak(&mut self, output: &mut StepOutput, prompt: SpokenPrompt) -> ActionId {
        let action_id = self.action_ids.allocate();
        output.push_action(Action::Speak { action_id, prompt });
        action_id
    }

    fn emit_indicator(
        &mut self,
        output: &mut StepOutput,
        indicator: ListeningIndicator,
    ) -> ActionId {
        if let (ListeningIndicator::MicOff, Some(pending)) =
            (indicator, self.pending_mic_off_indicator)
        {
            return pending;
        }
        let action_id = self.action_ids.allocate();
        if indicator == ListeningIndicator::MicOff {
            self.pending_mic_off_indicator = Some(action_id);
        }
        output.push_action(Action::SetIndicator {
            action_id,
            indicator,
        });
        action_id
    }
}

const fn listening_indicator_for(mode: ListenMode) -> ListeningIndicator {
    match mode {
        ListenMode::PauseCommandsOnly => ListeningIndicator::PausedListening,
        ListenMode::OfferPlay
        | ListenMode::QuizAnswer
        | ListenMode::Dialogue
        | ListenMode::OfferReplay => ListeningIndicator::Attentive,
    }
}

fn turn_stage_fields(
    stage: TurnStage,
    active_indicator: ListeningIndicator,
) -> (
    TurnStageKind,
    MicState,
    ListeningIndicator,
    Option<ListenId>,
) {
    match stage {
        TurnStage::Speaking { .. } => (
            TurnStageKind::Speaking,
            MicState::Off,
            ListeningIndicator::MicOff,
            None,
        ),
        TurnStage::WaitingForMicOff => (
            TurnStageKind::ArmingListening,
            MicState::Off,
            ListeningIndicator::MicOff,
            None,
        ),
        TurnStage::ArmingListening { .. } => (
            TurnStageKind::ArmingListening,
            MicState::Off,
            active_indicator,
            None,
        ),
        TurnStage::Listening { listen_id, .. } => (
            TurnStageKind::Listening,
            MicState::Open,
            active_indicator,
            Some(listen_id),
        ),
        TurnStage::AwaitingHost { listen_id, .. } => (
            TurnStageKind::AwaitingHost,
            MicState::Off,
            ListeningIndicator::MicOff,
            Some(listen_id),
        ),
        TurnStage::PausedMicOff => (
            TurnStageKind::PausedMicOff,
            MicState::Off,
            ListeningIndicator::MicOff,
            None,
        ),
        TurnStage::Interrupted { reason, .. } => (
            match reason {
                Interruption::AwaitingHost | Interruption::Disconnected { .. } => {
                    TurnStageKind::WaitingForHost
                }
                Interruption::Gesture => TurnStageKind::WaitingForResumeGesture,
                Interruption::Resuming => TurnStageKind::Speaking,
            },
            MicState::Off,
            ListeningIndicator::MicOff,
            None,
        ),
        TurnStage::WaitingForRetryGesture { .. } => (
            TurnStageKind::WaitingForRetryGesture,
            MicState::Off,
            ListeningIndicator::MicOff,
            None,
        ),
    }
}
