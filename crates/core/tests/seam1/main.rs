#![allow(clippy::expect_used, clippy::panic)]

mod access;
mod adapter_feedback;
mod commands;
mod continuity;
mod full_quiz;
mod validation_and_recovery;

#[path = "../support/mod.rs"]
mod support;
use mayoli_core::{
    Core, QuestionId, ask_question, confirm_correct, give_hint, reveal_after_errors, reveal_skipped,
};
pub use support::*;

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
