use crate::ids::{QuestionId, ReplyId};
use crate::quiz::quiz_entry;

pub const WAKE_INVITATION: ReplyId = ReplyId(1);
pub const OFFER_GAME: ReplyId = ReplyId(2);
pub const BRIEF_INSTRUCTIONS: ReplyId = ReplyId(3);
pub const TRY_AGAIN_AFTER_FAILURE: ReplyId = ReplyId(4);
pub const PAUSED_PROMPT: ReplyId = ReplyId(5);
pub const RESUME_ACK: ReplyId = ReplyId(6);
pub const STOP_ACK: ReplyId = ReplyId(7);
pub const DECLINE_ACK: ReplyId = ReplyId(8);
pub const ASK_WHICH_NAME: ReplyId = ReplyId(9);
pub const ASK_BABY_NAME: ReplyId = ReplyId(10);
pub const ASK_REPEAT_UNCLEAR: ReplyId = ReplyId(11);
pub const WRONG_TRY_AGAIN: ReplyId = ReplyId(12);
pub const OFFER_SKIP: ReplyId = ReplyId(13);
pub const SILENCE_REPROMPT: ReplyId = ReplyId(14);
pub const HOST_NOT_READY: ReplyId = ReplyId(15);

const ASK_QUESTION_BASE: u16 = 1000;
const CONFIRM_CORRECT_BASE: u16 = 2000;
const GIVE_HINT_BASE: u16 = 3000;
const REVEAL_AFTER_ERRORS_BASE: u16 = 4000;
const REVEAL_SKIPPED_BASE: u16 = 5000;
const QUESTION_RANGE_SPAN: u16 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpokenPrompt {
    Reply(ReplyId),
    ScoreAndOfferReplay { score: u8, total: u8 },
}

#[must_use]
pub const fn ask_question(question: QuestionId) -> ReplyId {
    ReplyId(ASK_QUESTION_BASE + question.raw())
}

#[must_use]
pub const fn confirm_correct(question: QuestionId) -> ReplyId {
    ReplyId(CONFIRM_CORRECT_BASE + question.raw())
}

#[must_use]
pub const fn give_hint(question: QuestionId) -> ReplyId {
    ReplyId(GIVE_HINT_BASE + question.raw())
}

#[must_use]
pub const fn reveal_after_errors(question: QuestionId) -> ReplyId {
    ReplyId(REVEAL_AFTER_ERRORS_BASE + question.raw())
}

#[must_use]
pub const fn reveal_skipped(question: QuestionId) -> ReplyId {
    ReplyId(REVEAL_SKIPPED_BASE + question.raw())
}

#[must_use]
pub fn reply_question_scope(reply: ReplyId) -> Option<QuestionId> {
    let raw = reply.raw();
    let offset = if (ASK_QUESTION_BASE..ASK_QUESTION_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        raw - ASK_QUESTION_BASE
    } else if (CONFIRM_CORRECT_BASE..CONFIRM_CORRECT_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        raw - CONFIRM_CORRECT_BASE
    } else if (GIVE_HINT_BASE..GIVE_HINT_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        raw - GIVE_HINT_BASE
    } else if (REVEAL_AFTER_ERRORS_BASE..REVEAL_AFTER_ERRORS_BASE + QUESTION_RANGE_SPAN)
        .contains(&raw)
    {
        raw - REVEAL_AFTER_ERRORS_BASE
    } else if (REVEAL_SKIPPED_BASE..REVEAL_SKIPPED_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        raw - REVEAL_SKIPPED_BASE
    } else {
        return None;
    };
    let question = QuestionId(offset);
    quiz_entry(question).map(|entry| entry.id)
}

#[must_use]
pub fn reply_text(reply: ReplyId) -> Option<&'static str> {
    match reply {
        WAKE_INVITATION => Some("Touche-moi la tête pour jouer"),
        OFFER_GAME => Some("On joue aux bébés animaux ?"),
        BRIEF_INSTRUCTIONS => Some(
            "Je te donne un animal, tu me dis comment s’appelle son bébé. Tu peux me demander de répéter, de passer ou d’arrêter quand tu veux.",
        ),
        TRY_AGAIN_AFTER_FAILURE => Some("Je n’ai pas réussi. Touche-moi pour réessayer"),
        PAUSED_PROMPT => Some("Dis-moi quand tu veux reprendre ou touche-moi la tête."),
        RESUME_ACK => Some("On reprend !"),
        STOP_ACK => Some("D’accord, on arrête."),
        DECLINE_ACK => Some("D’accord, à bientôt !"),
        ASK_WHICH_NAME => Some("Quel nom tu proposes ?"),
        ASK_BABY_NAME => Some("Comment s’appelle le bébé de cet animal ?"),
        ASK_REPEAT_UNCLEAR => Some("Je n’ai pas bien compris, tu peux répéter ?"),
        WRONG_TRY_AGAIN => Some("Ce n’est pas encore ça, essaie encore !"),
        OFFER_SKIP => Some(
            "Je n’ai plus d’indice pour celui-là. Tu peux essayer un nom ou me dire de passer.",
        ),
        SILENCE_REPROMPT => Some("Tu es toujours là ?"),
        HOST_NOT_READY => Some("Je ne peux pas encore t’entendre. Demande à un grand de m’aider."),
        other => question_reply_text(other),
    }
}

#[must_use]
pub fn catalog_contains(reply: ReplyId) -> bool {
    reply_text(reply).is_some()
}

fn question_reply_text(reply: ReplyId) -> Option<&'static str> {
    let raw = reply.raw();
    if (ASK_QUESTION_BASE..ASK_QUESTION_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        return quiz_entry(QuestionId(raw - ASK_QUESTION_BASE)).map(|entry| entry.question_text);
    }
    if (CONFIRM_CORRECT_BASE..CONFIRM_CORRECT_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        return quiz_entry(QuestionId(raw - CONFIRM_CORRECT_BASE)).map(|entry| entry.confirm_text);
    }
    if (GIVE_HINT_BASE..GIVE_HINT_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        return quiz_entry(QuestionId(raw - GIVE_HINT_BASE)).map(|entry| entry.hint_text);
    }
    if (REVEAL_AFTER_ERRORS_BASE..REVEAL_AFTER_ERRORS_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        return quiz_entry(QuestionId(raw - REVEAL_AFTER_ERRORS_BASE))
            .map(|entry| entry.reveal_after_errors_text);
    }
    if (REVEAL_SKIPPED_BASE..REVEAL_SKIPPED_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        return quiz_entry(QuestionId(raw - REVEAL_SKIPPED_BASE))
            .map(|entry| entry.reveal_skipped_text);
    }
    None
}
