use crate::ids::{QuestionId, ReplyId};
use crate::quiz::{MAX_QUESTIONS, quiz_entry};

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
pub const HOST_DISCONNECTED: ReplyId = ReplyId(16);
pub const RESUME_GESTURE: ReplyId = ReplyId(17);

const ASK_QUESTION_BASE: u16 = 1000;
const CONFIRM_CORRECT_BASE: u16 = 2000;
const GIVE_HINT_BASE: u16 = 3000;
const REVEAL_AFTER_ERRORS_BASE: u16 = 4000;
const REVEAL_SKIPPED_BASE: u16 = 5000;
const QUESTION_RANGE_SPAN: u16 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpokenPrompt {
    Reply(ReplyId),
    ScoreAndOfferReplay { score: u16, total: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReplyKind {
    WakeInvitation,
    OfferGame,
    BriefInstructions,
    TryAgainAfterFailure,
    PausedPrompt,
    ResumeAck,
    StopAck,
    DeclineAck,
    AskWhichName,
    AskBabyName,
    AskRepeatUnclear,
    WrongTryAgain,
    OfferSkip,
    SilenceReprompt,
    HostNotReady,
    HostDisconnected,
    ResumeGesture,
    AskQuestion(QuestionId),
    ConfirmCorrect(QuestionId),
    GiveHint(QuestionId),
    RevealAfterErrors(QuestionId),
    RevealSkipped(QuestionId),
}

const fn encode_question_reply(base: u16, question: QuestionId) -> Option<ReplyId> {
    let raw = question.raw();
    if raw == 0 || raw > MAX_QUESTIONS as u16 {
        return None;
    }
    Some(ReplyId(base + raw))
}

#[must_use]
pub const fn ask_question(question: QuestionId) -> Option<ReplyId> {
    encode_question_reply(ASK_QUESTION_BASE, question)
}

#[must_use]
pub const fn confirm_correct(question: QuestionId) -> Option<ReplyId> {
    encode_question_reply(CONFIRM_CORRECT_BASE, question)
}

#[must_use]
pub const fn give_hint(question: QuestionId) -> Option<ReplyId> {
    encode_question_reply(GIVE_HINT_BASE, question)
}

#[must_use]
pub const fn reveal_after_errors(question: QuestionId) -> Option<ReplyId> {
    encode_question_reply(REVEAL_AFTER_ERRORS_BASE, question)
}

#[must_use]
pub const fn reveal_skipped(question: QuestionId) -> Option<ReplyId> {
    encode_question_reply(REVEAL_SKIPPED_BASE, question)
}

#[must_use]
pub fn reply_kind(reply: ReplyId) -> Option<ReplyKind> {
    match reply {
        WAKE_INVITATION => Some(ReplyKind::WakeInvitation),
        OFFER_GAME => Some(ReplyKind::OfferGame),
        BRIEF_INSTRUCTIONS => Some(ReplyKind::BriefInstructions),
        TRY_AGAIN_AFTER_FAILURE => Some(ReplyKind::TryAgainAfterFailure),
        PAUSED_PROMPT => Some(ReplyKind::PausedPrompt),
        RESUME_ACK => Some(ReplyKind::ResumeAck),
        STOP_ACK => Some(ReplyKind::StopAck),
        DECLINE_ACK => Some(ReplyKind::DeclineAck),
        ASK_WHICH_NAME => Some(ReplyKind::AskWhichName),
        ASK_BABY_NAME => Some(ReplyKind::AskBabyName),
        ASK_REPEAT_UNCLEAR => Some(ReplyKind::AskRepeatUnclear),
        WRONG_TRY_AGAIN => Some(ReplyKind::WrongTryAgain),
        OFFER_SKIP => Some(ReplyKind::OfferSkip),
        SILENCE_REPROMPT => Some(ReplyKind::SilenceReprompt),
        HOST_NOT_READY => Some(ReplyKind::HostNotReady),
        HOST_DISCONNECTED => Some(ReplyKind::HostDisconnected),
        RESUME_GESTURE => Some(ReplyKind::ResumeGesture),
        other => question_reply_kind(other),
    }
}

#[must_use]
pub fn reply_question_scope(reply: ReplyId) -> Option<QuestionId> {
    match reply_kind(reply)? {
        ReplyKind::AskQuestion(id)
        | ReplyKind::ConfirmCorrect(id)
        | ReplyKind::GiveHint(id)
        | ReplyKind::RevealAfterErrors(id)
        | ReplyKind::RevealSkipped(id) => Some(id),
        _ => None,
    }
}

#[must_use]
pub fn reply_text(reply: ReplyId) -> Option<&'static str> {
    match reply_kind(reply)? {
        ReplyKind::WakeInvitation => Some("Touche-moi la tête pour jouer"),
        ReplyKind::OfferGame => Some("On joue aux bébés animaux ?"),
        ReplyKind::BriefInstructions => Some(
            "Je te donne un animal, tu me dis comment s’appelle son bébé. Tu peux me demander de répéter, de passer ou d’arrêter quand tu veux.",
        ),
        ReplyKind::TryAgainAfterFailure => Some("Je n’ai pas réussi. Touche-moi pour réessayer"),
        ReplyKind::PausedPrompt => Some("Dis-moi quand tu veux reprendre ou touche-moi la tête."),
        ReplyKind::ResumeAck => Some("On reprend !"),
        ReplyKind::StopAck => Some("D’accord, on arrête."),
        ReplyKind::DeclineAck => Some("D’accord, à bientôt !"),
        ReplyKind::AskWhichName => Some("Quel nom tu proposes ?"),
        ReplyKind::AskBabyName => Some("Comment s’appelle le bébé de cet animal ?"),
        ReplyKind::AskRepeatUnclear => Some("Je n’ai pas bien compris, tu peux répéter ?"),
        ReplyKind::WrongTryAgain => Some("Ce n’est pas encore ça, essaie encore !"),
        ReplyKind::OfferSkip => Some(
            "Je n’ai plus d’indice pour celui-là. Tu peux essayer un nom ou me dire de passer.",
        ),
        ReplyKind::SilenceReprompt => Some("Tu es toujours là ?"),
        ReplyKind::HostNotReady => {
            Some("Je ne peux pas encore t’entendre. Demande à un grand de m’aider.")
        }
        ReplyKind::HostDisconnected => Some(
            "Je ne peux plus t’entendre. Je garde ta partie. Pour arrêter, garde ta main sur ma tête.",
        ),
        ReplyKind::ResumeGesture => Some("Je suis là. Touche ma tête pour continuer."),
        ReplyKind::AskQuestion(id) => quiz_entry(id).map(|entry| entry.question_text),
        ReplyKind::ConfirmCorrect(id) => quiz_entry(id).map(|entry| entry.confirm_text),
        ReplyKind::GiveHint(id) => quiz_entry(id).map(|entry| entry.hint_text),
        ReplyKind::RevealAfterErrors(id) => {
            quiz_entry(id).map(|entry| entry.reveal_after_errors_text)
        }
        ReplyKind::RevealSkipped(id) => quiz_entry(id).map(|entry| entry.reveal_skipped_text),
    }
}

#[must_use]
pub fn catalog_contains(reply: ReplyId) -> bool {
    reply_kind(reply).is_some()
}

fn question_reply_kind(reply: ReplyId) -> Option<ReplyKind> {
    let raw = reply.raw();
    if (ASK_QUESTION_BASE..ASK_QUESTION_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        let id = QuestionId(raw - ASK_QUESTION_BASE);
        return quiz_entry(id).map(|entry| ReplyKind::AskQuestion(entry.id));
    }
    if (CONFIRM_CORRECT_BASE..CONFIRM_CORRECT_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        let id = QuestionId(raw - CONFIRM_CORRECT_BASE);
        return quiz_entry(id).map(|entry| ReplyKind::ConfirmCorrect(entry.id));
    }
    if (GIVE_HINT_BASE..GIVE_HINT_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        let id = QuestionId(raw - GIVE_HINT_BASE);
        return quiz_entry(id).map(|entry| ReplyKind::GiveHint(entry.id));
    }
    if (REVEAL_AFTER_ERRORS_BASE..REVEAL_AFTER_ERRORS_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        let id = QuestionId(raw - REVEAL_AFTER_ERRORS_BASE);
        return quiz_entry(id).map(|entry| ReplyKind::RevealAfterErrors(entry.id));
    }
    if (REVEAL_SKIPPED_BASE..REVEAL_SKIPPED_BASE + QUESTION_RANGE_SPAN).contains(&raw) {
        let id = QuestionId(raw - REVEAL_SKIPPED_BASE);
        return quiz_entry(id).map(|entry| ReplyKind::RevealSkipped(entry.id));
    }
    None
}
