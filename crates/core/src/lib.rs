#![no_std]

pub mod access;
pub mod collections;
pub mod ids;
pub mod machine;
pub mod protocol;
pub mod quiz;
pub mod replies;
mod validator;

pub use access::{
    Access, AccessEvent, CODE_LIFETIME_MS, CodeId, Configuration, DeviceId, MAX_CONTROLLERS,
    Reauthenticated, Route, VoiceLink,
};
pub use collections::{CapacityExceeded, FixedList, FixedListIter};
pub use ids::{ActionId, ListenId, QuestionId, ReplyId};
pub use machine::{Core, CoreSnapshot, DialogueStep};
pub use protocol::{
    Action, ActionFailure, BatchRejection, Capability, Command, CriticalIncident, DialogueAnswer,
    Effect, EffectBatch, Event, GameVisibility, HeadMotion, HostProposal, HostTurnRequest,
    LinkFailure, ListenMode, ListeningIndicator, MAX_EFFECTS_PER_BATCH, MAX_STEP_ACTIONS, MicState,
    PhaseKind, Reaction, RequestAttempt, StartError, StepNotice, StepOutput, TargetCapabilities,
    TurnContext, TurnStageKind, Verdict,
};
pub use quiz::{
    BABY_ANIMALS_CATALOG, ConfigError, Difficulty, DrawStrategy, HintPolicy, MAX_QUESTIONS,
    QUESTION_BEAR, QUESTION_BOAR, QUESTION_CAT, QUESTION_COW, QUESTION_DEER, QUESTION_DOG,
    QUESTION_DONKEY, QUESTION_DUCK, QUESTION_EAGLE, QUESTION_ELEPHANT, QUESTION_FOX, QUESTION_GOAT,
    QUESTION_GOOSE, QUESTION_HARE, QUESTION_HEN, QUESTION_HORSE, QUESTION_LION, QUESTION_PIG,
    QUESTION_RABBIT, QUESTION_SEAL, QUESTION_SHEEP, QUESTION_WOLF, QuizConfig, QuizEntry,
    draw_questions, questions_for_difficulty_count, quiz_entry,
};
pub use replies::{
    ASK_BABY_NAME, ASK_REPEAT_UNCLEAR, ASK_WHICH_NAME, BRIEF_INSTRUCTIONS, DECLINE_ACK,
    HOST_DISCONNECTED, HOST_NOT_READY, OFFER_GAME, OFFER_SKIP, PAUSED_PROMPT, RESUME_ACK,
    RESUME_GESTURE, ReplyKind, SILENCE_REPROMPT, STOP_ACK, SpokenPrompt, TRY_AGAIN_AFTER_FAILURE,
    WAKE_INVITATION, WRONG_TRY_AGAIN, ask_question, catalog_contains, confirm_correct, give_hint,
    reply_kind, reply_question_scope, reply_text, reveal_after_errors, reveal_skipped,
};
