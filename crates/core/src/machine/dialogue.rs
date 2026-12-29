use super::{Core, State, TurnStage};
use crate::{
    Action, ListenId, ListeningIndicator, ReplyId, RequestAttempt, SpokenPrompt, StepNotice,
    StepOutput,
};

pub enum DialogueStep {
    Play { turn: u8, prompt: ReplyId },
    Finish,
    Stop,
}

impl Core {
    pub fn start_dialogue(&mut self, prompt: ReplyId) -> StepOutput {
        let mut output = StepOutput::empty();
        if matches!(self.state, State::Resting | State::Booting) {
            self.play_turn(0, prompt, &mut output);
        }
        output
    }

    pub fn advance_dialogue(
        &mut self,
        listen_id: ListenId,
        attempt: RequestAttempt,
        next: DialogueStep,
    ) -> StepOutput {
        if !matches!(self.state, State::Dialogue { .. }) {
            return StepOutput::with_notice(StepNotice::IgnoredStaleListenId(listen_id));
        }
        let mic_open = match self.check_host_envelope(listen_id, attempt) {
            Ok((_, open)) => open,
            Err(notice) => return StepOutput::with_notice(notice),
        };
        let mut output = StepOutput::empty();
        if mic_open {
            output.push_action(Action::CloseMic {
                listen_id: Some(listen_id),
            });
            self.emit_indicator(&mut output, ListeningIndicator::MicOff);
        }
        output.push_action(Action::ClearExchange {
            listen_id: Some(listen_id),
        });
        match next {
            DialogueStep::Play { turn, prompt } => self.play_turn(turn, prompt, &mut output),
            DialogueStep::Finish | DialogueStep::Stop => {
                if matches!(next, DialogueStep::Finish) {
                    self.games_completed = self.games_completed.saturating_add(1);
                }
                self.state = State::Resting;
            }
        }
        output
    }

    pub(super) fn play_turn(&mut self, turn: u8, prompt: ReplyId, output: &mut StepOutput) {
        let speech_action = self.emit_speak(output, SpokenPrompt::Reply(prompt));
        self.state = State::Dialogue {
            turn,
            prompt,
            stage: TurnStage::Speaking {
                speech_action,
                queued_prompt: None,
            },
        };
    }
}
