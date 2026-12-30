use super::{Core, State};
use crate::{ListenId, ReplyId, RequestAttempt, SpokenPrompt, StepNotice, StepOutput, VoiceLink};

pub enum DialogueStep {
    Play { turn: u8, prompt: ReplyId },
    Finish,
    Stop,
}

impl Core {
    pub fn start_dialogue(&mut self, prompt: ReplyId) -> StepOutput {
        self.on_wake_gesture(Some(prompt))
    }

    pub fn advance_dialogue(
        &mut self,
        source: VoiceLink,
        listen_id: ListenId,
        attempt: RequestAttempt,
        next: DialogueStep,
    ) -> StepOutput {
        if !matches!(self.state, State::Dialogue { .. }) {
            return StepOutput::with_notice(StepNotice::IgnoredStaleListenId(listen_id));
        }
        let mic_open = match self.check_host_response(source, listen_id, attempt) {
            Ok(open) => open,
            Err(notice) => return StepOutput::with_notice(notice),
        };
        let mut output = StepOutput::empty();
        self.finish_exchange(listen_id, mic_open, &mut output);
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
        self.state = State::Dialogue {
            turn,
            prompt,
            stage: self.speak_turn(SpokenPrompt::Reply(prompt), None, output),
        };
    }
}
