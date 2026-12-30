use super::{Core, State, TurnStage};
use crate::{
    AccessEvent, Action, CriticalIncident, GameVisibility, HOST_DISCONNECTED, HOST_NOT_READY,
    LinkFailure, ListeningIndicator, PAUSED_PROMPT, RESUME_ACK, RESUME_GESTURE, ReplyId, ReplyKind,
    SpokenPrompt, StepNotice, StepOutput, VoiceLink, reply_kind,
};

const PAUSE_LIMIT_MS: u64 = 30_000;
const AUTOMATIC_RESUME_LIMIT_MS: u64 = 60_000;

#[derive(Default, Clone, Copy)]
pub(super) enum Connection {
    #[default]
    Offline,
    Ready {
        link: VoiceLink,
        last_seen_ms: u64,
    },
    Lost {
        link: VoiceLink,
        since_ms: u64,
    },
}

impl Connection {
    pub(super) fn confirm_presence(&mut self, source: VoiceLink, now_ms: u64) -> bool {
        match self {
            Self::Ready { link, last_seen_ms } if *link == source => {
                *last_seen_ms = now_ms;
                true
            }
            _ => false,
        }
    }

    pub(super) fn ready(self) -> Option<VoiceLink> {
        match self {
            Self::Ready { link, .. } => Some(link),
            _ => None,
        }
    }

    fn selected(self) -> Option<VoiceLink> {
        match self {
            Self::Ready { link, .. } | Self::Lost { link, .. } => Some(link),
            Self::Offline => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Interruption {
    AwaitingHost,
    Disconnected { needs_gesture: bool },
    Gesture,
    Resuming,
}

impl Core {
    fn pause_expired(&self) -> bool {
        matches!(self.state, State::Paused { started_ms, .. }
            if self.now_ms.saturating_sub(started_ms) >= PAUSE_LIMIT_MS)
    }

    pub(super) fn on_time_advanced(&mut self, now_ms: u64) -> StepOutput {
        self.now_ms = self.now_ms.max(now_ms);
        let mut output = StepOutput::empty();
        let State::Paused { stage, .. } = self.state else {
            return output;
        };
        if !self.pause_expired()
            || matches!(
                stage,
                TurnStage::PausedMicOff
                    | TurnStage::Interrupted {
                        reason: Interruption::Disconnected { .. } | Interruption::Gesture,
                        ..
                    }
            )
        {
            return output;
        }
        self.teardown_turn_stage(stage, &mut output);
        self.emit_indicator(&mut output, ListeningIndicator::MicOff);
        self.state.set_turn_stage(TurnStage::PausedMicOff);
        output
    }

    pub(super) fn on_access(&mut self, event: AccessEvent) -> StepOutput {
        let host = self.access.host();
        if let Err(notice) = self.access.apply(event, self.now_ms) {
            return StepOutput::with_notice(notice);
        }
        if matches!(
            event,
            AccessEvent::ConfirmedLocalReset | AccessEvent::RevokeVoiceLocally
        ) || (host.is_some() && self.access.host() != host)
            || self
                .connection
                .selected()
                .is_some_and(|link| !self.access.allows(link))
        {
            return self.clear_game();
        }
        StepOutput::empty()
    }

    fn accepts_link(&self, link: VoiceLink) -> bool {
        self.access.allows(link)
            && self
                .connection
                .selected()
                .is_none_or(|active| active == link)
    }

    pub(super) fn on_critical_incident(&mut self, incident: CriticalIncident) -> StepOutput {
        if let CriticalIncident::HostIdentity(link) = incident {
            if !self.access.allows(link) {
                return StepOutput::with_notice(StepNotice::AccessDenied);
            }
        }
        self.access.incident = Some(incident);
        self.access.revoke_voice();
        let mut output = self.clear_game();
        output.push_action(Action::AlertAdult(incident));
        output
    }

    pub(super) fn reset_history(&mut self) {
        self.games_completed = 0;
        self.rounds_started = 0;
        self.previous_round_mask = 0;
    }

    fn clear_game(&mut self) -> StepOutput {
        self.connection = Connection::Offline;
        self.reset_history();
        let mut output = self.on_stop_gesture();
        if !output.actions.contains(&Action::StopSending) {
            output.push_action(Action::StopSending);
        }
        output
    }

    pub(super) fn on_wake_gesture(&mut self, dialogue: Option<ReplyId>) -> StepOutput {
        let mut output = StepOutput::empty();
        if !self.can_launch() {
            return output;
        }
        let Some((stage, _)) = self.state.turn_stage_and_mode() else {
            if matches!(
                self.state,
                State::SpeakingWakeInvitation { .. } | State::SpeakingClosing { .. }
            ) {
                output.push_action(Action::StopSpeech);
            }
            self.wake_invitation_spoken = true;
            self.emit_indicator(&mut output, ListeningIndicator::MicOff);
            if self.connection.ready().is_some() {
                match dialogue {
                    Some(prompt) => self.play_turn(0, prompt, &mut output),
                    None => self.start_offer_play(None, &mut output),
                }
                return output;
            }
            let speech_action = self.emit_speak(&mut output, SpokenPrompt::Reply(HOST_NOT_READY));
            let stage = TurnStage::Interrupted {
                reason: Interruption::AwaitingHost,
                speech_action: Some(speech_action),
                pending_reply: None,
            };
            self.state = match dialogue {
                Some(prompt) => State::Dialogue {
                    turn: 0,
                    prompt,
                    stage,
                },
                None => State::OfferPlay { stage },
            };
            return output;
        };
        if self.connection.ready().is_none() {
            return output;
        }
        match (self.state, stage) {
            (_, TurnStage::WaitingForRetryGesture { speech_action }) => {
                if speech_action.is_some() {
                    output.push_action(Action::StopSpeech);
                }
                self.resume_turn(None, &mut output);
            }
            (State::Paused { progress, .. }, _) => {
                let needs_mic_off = matches!(
                    stage,
                    TurnStage::Listening { .. } | TurnStage::ArmingListening { .. }
                );
                self.teardown_turn_stage(stage, &mut output);
                self.ask_current_question(progress, None, needs_mic_off, &mut output);
            }
            (
                _,
                TurnStage::Interrupted {
                    reason: Interruption::Gesture,
                    speech_action,
                    pending_reply,
                },
            ) => {
                if speech_action.is_some() {
                    output.push_action(Action::StopSpeech);
                }
                self.resume_turn(pending_reply, &mut output);
            }
            _ => {}
        }
        output
    }

    pub(super) fn on_link_lost(&mut self, link: VoiceLink, cause: LinkFailure) -> StepOutput {
        let Connection::Ready {
            link: active,
            last_seen_ms,
        } = self.connection
        else {
            return StepOutput::empty();
        };
        if active != link {
            return StepOutput::with_notice(StepNotice::AccessDenied);
        }
        let Some((stage, _)) = self.state.turn_stage_and_mode() else {
            self.connection = Connection::Offline;
            return StepOutput::empty();
        };
        let since_ms = match cause {
            LinkFailure::PresenceExpired => last_seen_ms,
            LinkFailure::Disconnected | LinkFailure::HostOutOfMemory => self.now_ms,
        };
        self.connection = Connection::Lost { link, since_ms };
        if !self.game_visible {
            return StepOutput::empty();
        }
        let needs_gesture = matches!(
            stage,
            TurnStage::PausedMicOff
                | TurnStage::WaitingForRetryGesture { .. }
                | TurnStage::Interrupted {
                    reason: Interruption::Gesture,
                    ..
                }
        );
        self.interrupt(stage, Interruption::Disconnected { needs_gesture })
    }

    pub(super) fn on_host_ready(&mut self, link: VoiceLink) -> StepOutput {
        if !self.accepts_link(link) {
            return StepOutput::with_notice(StepNotice::AccessDenied);
        }
        let previous = self.connection;
        self.connection = Connection::Ready {
            link,
            last_seen_ms: self.now_ms,
        };
        let mut output = StepOutput::empty();
        let Some((
            TurnStage::Interrupted {
                reason,
                speech_action,
                pending_reply,
            },
            _,
        )) = self.state.turn_stage_and_mode()
        else {
            return output;
        };
        if !self.game_visible
            || !matches!(
                reason,
                Interruption::AwaitingHost | Interruption::Disconnected { .. }
            )
        {
            return output;
        }
        if speech_action.is_some() {
            output.push_action(Action::StopSpeech);
        }
        if let (Interruption::Disconnected { needs_gesture }, Connection::Lost { since_ms, .. }) =
            (reason, previous)
        {
            let (reason, reply) = if !needs_gesture
                && !self.pause_expired()
                && self.now_ms.saturating_sub(since_ms) < AUTOMATIC_RESUME_LIMIT_MS
            {
                (Interruption::Resuming, RESUME_ACK)
            } else {
                (Interruption::Gesture, RESUME_GESTURE)
            };
            let speech_action = self.emit_speak(&mut output, SpokenPrompt::Reply(reply));
            self.state.set_turn_stage(TurnStage::Interrupted {
                reason,
                speech_action: Some(speech_action),
                pending_reply,
            });
        } else {
            self.resume_turn(None, &mut output);
        }
        output
    }

    pub(super) fn on_game_visibility(&mut self, visibility: GameVisibility) -> StepOutput {
        let was_visible = self.game_visible;
        self.game_visible = visibility == GameVisibility::Visible;
        match visibility {
            GameVisibility::Closed => self.clear_game(),
            GameVisibility::Hidden | GameVisibility::Minimized | GameVisibility::Locked
                if was_visible =>
            {
                if let Some((stage, _)) = self.state.turn_stage_and_mode() {
                    self.interrupt(stage, Interruption::Gesture)
                } else {
                    self.on_stop_gesture()
                }
            }
            _ => StepOutput::empty(),
        }
    }

    fn interrupt(&mut self, stage: TurnStage, reason: Interruption) -> StepOutput {
        let mut output = StepOutput::empty();
        self.pending_head_motion = None;
        self.teardown_turn_stage(stage, &mut output);
        self.emit_indicator(&mut output, ListeningIndicator::MicOff);
        let pending_reply = match stage {
            TurnStage::Speaking {
                prompt: SpokenPrompt::Reply(reply),
                ..
            } if !matches!(
                reply_kind(reply),
                Some(ReplyKind::AskQuestion(_) | ReplyKind::ResumeAck)
            ) =>
            {
                Some(reply)
            }
            TurnStage::Interrupted { pending_reply, .. } => pending_reply,
            _ => None,
        };
        let speech_action = matches!(reason, Interruption::Disconnected { .. })
            .then(|| self.emit_speak(&mut output, SpokenPrompt::Reply(HOST_DISCONNECTED)));
        self.state.set_turn_stage(TurnStage::Interrupted {
            reason,
            speech_action,
            pending_reply,
        });
        output
    }

    pub(super) fn finish_interruption_speech(
        &mut self,
        reason: Interruption,
        pending_reply: Option<ReplyId>,
        completed: bool,
        output: &mut StepOutput,
    ) {
        if reason == Interruption::Resuming && completed {
            self.resume_turn(pending_reply, output);
        } else {
            self.state.set_turn_stage(TurnStage::Interrupted {
                reason: if reason == Interruption::Resuming {
                    Interruption::Gesture
                } else {
                    reason
                },
                speech_action: None,
                pending_reply,
            });
        }
    }

    fn resume_turn(&mut self, pending_reply: Option<ReplyId>, output: &mut StepOutput) {
        match self.state {
            State::OfferPlay { .. } => self.start_offer_play(pending_reply, output),
            State::Dialogue { turn, prompt, .. } => self.play_turn(turn, prompt, output),
            State::ExplainingRules { progress, .. } => self.explain_rules(progress, output),
            State::InQuestion { progress, .. } => {
                self.ask_current_question(progress, pending_reply, false, output)
            }
            State::Paused { progress, .. } => {
                self.enter_pause(progress, PAUSED_PROMPT, false, output)
            }
            State::OfferReplay {
                last_score,
                total_questions,
                ..
            } => {
                self.start_offer_replay(last_score, total_questions, pending_reply, false, output);
            }
            State::Booting
            | State::Resting
            | State::SpeakingWakeInvitation { .. }
            | State::SpeakingClosing { .. } => {}
        }
    }
}
