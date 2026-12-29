use crate::ids::{QuestionId, ReplyId};
use crate::protocol::{
    BatchRejection, Capability, Command, Effect, HeadMotion, HostProposal, Reaction,
    TargetCapabilities, Verdict,
};
use crate::quiz::QuizConfig;
use crate::replies::{ReplyKind, reply_kind, reply_question_scope};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationPhase {
    OfferPlay,
    InQuestion {
        config: QuizConfig,
        current_question: QuestionId,
        attempts_used: u8,
        hints_used: u8,
    },
    Paused,
    OfferReplay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchTransition {
    Stay,
    StartGame,
    AdvanceQuestion,
    EnterPause,
    ResumeFromPause,
    RestartGameWithoutInstructions,
    FinishToRest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedBatch {
    pub consume_attempt: u8,
    pub consume_hint: u8,
    pub award_points: u8,
    pub awaiting_confirmation: Option<bool>,
    pub speak: Option<ReplyId>,
    pub repeat_prompt: bool,
    pub express: Option<Reaction>,
    pub head_motion: Option<HeadMotion>,
    pub transition: BatchTransition,
}

struct ParsedEffects {
    consume_attempt: Option<u8>,
    consume_hint: Option<u8>,
    award_points: Option<u8>,
    awaiting_confirmation: Option<bool>,
    speak: Option<(ReplyId, ReplyKind)>,
    repeat_prompt: bool,
    express: Option<Reaction>,
    head_motion: Option<HeadMotion>,
    transition: Option<BatchTransition>,
}

impl ParsedEffects {
    const fn empty() -> Self {
        Self {
            consume_attempt: None,
            consume_hint: None,
            award_points: None,
            awaiting_confirmation: None,
            speak: None,
            repeat_prompt: false,
            express: None,
            head_motion: None,
            transition: None,
        }
    }

    fn set_transition(&mut self, transition: BatchTransition) -> Result<(), BatchRejection> {
        if self.transition.is_some() {
            return Err(BatchRejection::DuplicateEffect);
        }
        self.transition = Some(transition);
        Ok(())
    }

    fn speak_reply(&self) -> Option<ReplyId> {
        self.speak.map(|(reply, _)| reply)
    }
}

pub fn validate_proposal(
    proposal: &HostProposal,
    phase: ValidationPhase,
    capabilities: TargetCapabilities,
) -> Result<ValidatedBatch, BatchRejection> {
    if proposal.effects.is_empty() {
        return Err(BatchRejection::EmptyBatch);
    }

    let parsed = parse_effects(proposal, phase, capabilities)?;

    match phase {
        ValidationPhase::OfferPlay => validate_offer_play(proposal.verdict, parsed),
        ValidationPhase::OfferReplay => validate_offer_replay(proposal.verdict, parsed),
        ValidationPhase::Paused => validate_paused(proposal.verdict, parsed),
        ValidationPhase::InQuestion {
            config,
            current_question,
            attempts_used,
            hints_used,
        } => validate_in_question(
            proposal.verdict,
            parsed,
            config,
            current_question,
            attempts_used,
            hints_used,
        ),
    }
}

fn parse_effects(
    proposal: &HostProposal,
    phase: ValidationPhase,
    capabilities: TargetCapabilities,
) -> Result<ParsedEffects, BatchRejection> {
    let mut parsed = ParsedEffects::empty();
    let expected_question = match phase {
        ValidationPhase::InQuestion {
            current_question, ..
        } => Some(current_question),
        ValidationPhase::OfferPlay | ValidationPhase::Paused | ValidationPhase::OfferReplay => None,
    };

    for effect in &proposal.effects {
        match *effect {
            Effect::ConsumeAttempt { count } => {
                if count == 0 {
                    return Err(BatchRejection::InvalidCounterDelta);
                }
                if parsed.consume_attempt.is_some() {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.consume_attempt = Some(count);
            }
            Effect::ConsumeHint { count } => {
                if count == 0 {
                    return Err(BatchRejection::InvalidCounterDelta);
                }
                if parsed.consume_hint.is_some() {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.consume_hint = Some(count);
            }
            Effect::AwardPoints { points } => {
                if parsed.award_points.is_some() {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.award_points = Some(points);
            }
            Effect::SetAwaitingConfirmation(value) => {
                if parsed.awaiting_confirmation.is_some() {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.awaiting_confirmation = Some(value);
            }
            Effect::Speak { reply } => {
                if !capabilities.supports(Capability::VoiceOutput) {
                    return Err(BatchRejection::MissingCapability(Capability::VoiceOutput));
                }
                let Some(kind) = reply_kind(reply) else {
                    return Err(BatchRejection::UnknownReply(reply));
                };
                if let Some(scoped_question) = reply_question_scope(reply) {
                    let Some(expected) = expected_question else {
                        return Err(BatchRejection::InvalidForPhase);
                    };
                    if scoped_question != expected {
                        return Err(BatchRejection::ReplyQuestionMismatch {
                            reply,
                            expected,
                            got: scoped_question,
                        });
                    }
                }
                if parsed.speak.is_some() || parsed.repeat_prompt {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.speak = Some((reply, kind));
            }
            Effect::RepeatPrompt => {
                if !capabilities.supports(Capability::VoiceOutput) {
                    return Err(BatchRejection::MissingCapability(Capability::VoiceOutput));
                }
                if parsed.repeat_prompt || parsed.speak.is_some() {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.repeat_prompt = true;
            }
            Effect::Express(reaction) => {
                if parsed.express.is_some() {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.express = Some(reaction);
            }
            Effect::HeadMotion(motion) => {
                if !capabilities.supports(Capability::HeadMotion) {
                    return Err(BatchRejection::MissingCapability(Capability::HeadMotion));
                }
                if parsed.head_motion.is_some() {
                    return Err(BatchRejection::DuplicateEffect);
                }
                parsed.head_motion = Some(motion);
            }
            Effect::AdvanceQuestion => parsed.set_transition(BatchTransition::AdvanceQuestion)?,
            Effect::EnterPause => parsed.set_transition(BatchTransition::EnterPause)?,
            Effect::ResumeFromPause => parsed.set_transition(BatchTransition::ResumeFromPause)?,
            Effect::FinishToRest => parsed.set_transition(BatchTransition::FinishToRest)?,
            Effect::StartGame => parsed.set_transition(BatchTransition::StartGame)?,
            Effect::RestartGameWithoutInstructions => {
                parsed.set_transition(BatchTransition::RestartGameWithoutInstructions)?
            }
        }
    }

    Ok(parsed)
}

fn forbid_quiz_counters(parsed: &ParsedEffects) -> Result<(), BatchRejection> {
    if parsed.consume_attempt.is_some() || parsed.consume_hint.is_some() {
        return Err(BatchRejection::ForbiddenEffectForVerdict);
    }
    if parsed.award_points.is_some() {
        return Err(BatchRejection::PointsNotAllowedForVerdict);
    }
    if parsed.awaiting_confirmation.is_some() {
        return Err(BatchRejection::ForbiddenEffectForVerdict);
    }
    Ok(())
}

fn require_reply_kind(
    speak: Option<(ReplyId, ReplyKind)>,
    allowed: impl FnOnce(ReplyKind) -> bool,
) -> Result<ReplyId, BatchRejection> {
    let Some((reply, kind)) = speak else {
        return Err(BatchRejection::MissingRequiredEffect);
    };
    if !allowed(kind) {
        return Err(BatchRejection::ReplyNotAllowedForVerdict(reply));
    }
    Ok(reply)
}

fn check_optional_reply_kind(
    speak: Option<(ReplyId, ReplyKind)>,
    allowed: impl FnOnce(ReplyKind) -> bool,
) -> Result<Option<ReplyId>, BatchRejection> {
    let Some((reply, kind)) = speak else {
        return Ok(None);
    };
    if !allowed(kind) {
        return Err(BatchRejection::ReplyNotAllowedForVerdict(reply));
    }
    Ok(Some(reply))
}

fn validate_offer_play(
    verdict: Verdict,
    parsed: ParsedEffects,
) -> Result<ValidatedBatch, BatchRejection> {
    forbid_quiz_counters(&parsed)?;
    match verdict {
        Verdict::AcceptPlay => {
            if parsed.transition != Some(BatchTransition::StartGame) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.speak.is_some() || parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: None,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::StartGame,
            })
        }
        Verdict::DeclinePlay => {
            if parsed.transition != Some(BatchTransition::FinishToRest) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let speak =
                check_optional_reply_kind(parsed.speak, |kind| kind == ReplyKind::DeclineAck)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::FinishToRest,
            })
        }
        Verdict::Command(Command::Stop) => {
            if parsed.transition != Some(BatchTransition::FinishToRest) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let speak = check_optional_reply_kind(parsed.speak, |kind| kind == ReplyKind::StopAck)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::FinishToRest,
            })
        }
        Verdict::Command(Command::Repeat) | Verdict::OffTopic => {
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if !parsed.repeat_prompt {
                let _ = require_reply_kind(parsed.speak, |kind| kind == ReplyKind::OfferGame)?;
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: parsed.speak_reply(),
                repeat_prompt: parsed.repeat_prompt,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::AskClarification | Verdict::AskRepeatUnclear => {
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if !parsed.repeat_prompt {
                let _ = require_reply_kind(parsed.speak, |kind| {
                    matches!(kind, ReplyKind::AskRepeatUnclear | ReplyKind::OfferGame)
                })?;
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: parsed.speak_reply(),
                repeat_prompt: parsed.repeat_prompt,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::CorrectAnswer
        | Verdict::WrongAnswer
        | Verdict::AcceptReplay
        | Verdict::DeclineReplay
        | Verdict::Command(Command::Skip | Command::Pause | Command::Resume | Command::DontKnow) => {
            Err(BatchRejection::InvalidForPhase)
        }
    }
}

fn validate_offer_replay(
    verdict: Verdict,
    parsed: ParsedEffects,
) -> Result<ValidatedBatch, BatchRejection> {
    forbid_quiz_counters(&parsed)?;
    match verdict {
        Verdict::AcceptReplay => {
            if parsed.transition != Some(BatchTransition::RestartGameWithoutInstructions) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.speak.is_some() || parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: None,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::RestartGameWithoutInstructions,
            })
        }
        Verdict::DeclineReplay => {
            if parsed.transition != Some(BatchTransition::FinishToRest) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let speak =
                check_optional_reply_kind(parsed.speak, |kind| kind == ReplyKind::DeclineAck)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::FinishToRest,
            })
        }
        Verdict::Command(Command::Stop) => {
            if parsed.transition != Some(BatchTransition::FinishToRest) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let speak = check_optional_reply_kind(parsed.speak, |kind| kind == ReplyKind::StopAck)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::FinishToRest,
            })
        }
        Verdict::Command(Command::Repeat) => {
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if !parsed.repeat_prompt {
                return Err(if let Some((reply, _)) = parsed.speak {
                    BatchRejection::ReplyNotAllowedForVerdict(reply)
                } else {
                    BatchRejection::MissingRequiredEffect
                });
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: None,
                repeat_prompt: true,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::AskClarification | Verdict::AskRepeatUnclear | Verdict::OffTopic => {
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if !parsed.repeat_prompt {
                let _ =
                    require_reply_kind(parsed.speak, |kind| kind == ReplyKind::AskRepeatUnclear)?;
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: parsed.speak_reply(),
                repeat_prompt: parsed.repeat_prompt,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::AcceptPlay
        | Verdict::DeclinePlay
        | Verdict::CorrectAnswer
        | Verdict::WrongAnswer
        | Verdict::Command(Command::Skip | Command::Pause | Command::Resume | Command::DontKnow) => {
            Err(BatchRejection::InvalidForPhase)
        }
    }
}

fn validate_paused(
    verdict: Verdict,
    parsed: ParsedEffects,
) -> Result<ValidatedBatch, BatchRejection> {
    forbid_quiz_counters(&parsed)?;
    match verdict {
        Verdict::Command(Command::Resume) => {
            if parsed.transition != Some(BatchTransition::ResumeFromPause) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let speak =
                check_optional_reply_kind(parsed.speak, |kind| kind == ReplyKind::ResumeAck)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::ResumeFromPause,
            })
        }
        Verdict::Command(Command::Stop) => {
            if parsed.transition != Some(BatchTransition::FinishToRest) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let speak = check_optional_reply_kind(parsed.speak, |kind| kind == ReplyKind::StopAck)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::FinishToRest,
            })
        }
        Verdict::AskClarification | Verdict::AskRepeatUnclear => {
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if !parsed.repeat_prompt {
                let _ = require_reply_kind(parsed.speak, |kind| {
                    matches!(kind, ReplyKind::AskRepeatUnclear | ReplyKind::PausedPrompt)
                })?;
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: parsed.speak_reply(),
                repeat_prompt: parsed.repeat_prompt,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::AcceptPlay
        | Verdict::DeclinePlay
        | Verdict::CorrectAnswer
        | Verdict::WrongAnswer
        | Verdict::OffTopic
        | Verdict::AcceptReplay
        | Verdict::DeclineReplay
        | Verdict::Command(Command::Repeat | Command::Skip | Command::Pause | Command::DontKnow) => {
            Err(BatchRejection::InvalidForPhase)
        }
    }
}

fn validate_in_question(
    verdict: Verdict,
    parsed: ParsedEffects,
    config: QuizConfig,
    current_question: QuestionId,
    attempts_used: u8,
    hints_used: u8,
) -> Result<ValidatedBatch, BatchRejection> {
    let max_attempts = config.attempts_per_question();
    let max_hints = config.max_hints_per_question();

    match verdict {
        Verdict::CorrectAnswer => {
            if parsed.repeat_prompt || parsed.awaiting_confirmation.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.consume_attempt != Some(1) {
                return Err(if parsed.consume_attempt.is_none() {
                    BatchRejection::MissingRequiredEffect
                } else {
                    BatchRejection::InvalidCounterDelta
                });
            }
            if attempts_used >= max_attempts {
                return Err(BatchRejection::AttemptsExhausted);
            }
            if parsed.consume_hint.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.transition != Some(BatchTransition::AdvanceQuestion) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            let reply = require_reply_kind(parsed.speak, |kind| {
                kind == ReplyKind::ConfirmCorrect(current_question)
            })?;
            let expected_points = config.points_for_correct_answer(hints_used > 0);
            let proposed = parsed.award_points.unwrap_or(0);
            if proposed != expected_points {
                return Err(BatchRejection::PointsOutOfBounds {
                    proposed,
                    max_allowed: expected_points,
                });
            }
            Ok(ValidatedBatch {
                consume_attempt: 1,
                consume_hint: 0,
                award_points: proposed,
                awaiting_confirmation: Some(false),
                speak: Some(reply),
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::AdvanceQuestion,
            })
        }
        Verdict::WrongAnswer => {
            if parsed.repeat_prompt || parsed.awaiting_confirmation.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.consume_attempt != Some(1) {
                return Err(if parsed.consume_attempt.is_none() {
                    BatchRejection::MissingRequiredEffect
                } else {
                    BatchRejection::InvalidCounterDelta
                });
            }
            if attempts_used >= max_attempts {
                return Err(BatchRejection::AttemptsExhausted);
            }
            if let Some(points) = parsed.award_points {
                if points > 0 {
                    return Err(BatchRejection::PointsNotAllowedForVerdict);
                }
            }

            let is_last_attempt = attempts_used.saturating_add(1) == max_attempts;
            if is_last_attempt {
                if parsed.consume_hint.is_some() {
                    return Err(BatchRejection::ForbiddenEffectForVerdict);
                }
                if parsed.transition != Some(BatchTransition::AdvanceQuestion) {
                    return Err(BatchRejection::MissingRequiredEffect);
                }
                let reply = require_reply_kind(parsed.speak, |kind| {
                    kind == ReplyKind::RevealAfterErrors(current_question)
                })?;
                Ok(ValidatedBatch {
                    consume_attempt: 1,
                    consume_hint: 0,
                    award_points: 0,
                    awaiting_confirmation: Some(false),
                    speak: Some(reply),
                    repeat_prompt: false,
                    express: parsed.express,
                    head_motion: parsed.head_motion,
                    transition: BatchTransition::AdvanceQuestion,
                })
            } else {
                if parsed.transition.is_some() {
                    return Err(BatchRejection::ForbiddenEffectForVerdict);
                }
                let must_give_hint = attempts_used == 0 && hints_used < max_hints;
                let (consume_hint, reply) = match parsed.consume_hint {
                    None => {
                        let reply = require_reply_kind(parsed.speak, |kind| {
                            kind == ReplyKind::WrongTryAgain
                        })?;
                        if must_give_hint {
                            return Err(BatchRejection::MissingRequiredEffect);
                        }
                        (0, reply)
                    }
                    Some(1) => {
                        if hints_used >= max_hints {
                            return Err(BatchRejection::NoHintsRemaining);
                        }
                        let reply = require_reply_kind(parsed.speak, |kind| {
                            kind == ReplyKind::GiveHint(current_question)
                        })?;
                        (1, reply)
                    }
                    Some(_) => return Err(BatchRejection::InvalidCounterDelta),
                };
                Ok(ValidatedBatch {
                    consume_attempt: 1,
                    consume_hint,
                    award_points: 0,
                    awaiting_confirmation: Some(false),
                    speak: Some(reply),
                    repeat_prompt: false,
                    express: parsed.express,
                    head_motion: parsed.head_motion,
                    transition: BatchTransition::Stay,
                })
            }
        }
        Verdict::AskClarification => {
            if parsed.consume_attempt.is_some() || parsed.consume_hint.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.award_points.is_some() {
                return Err(BatchRejection::PointsNotAllowedForVerdict);
            }
            if parsed.transition.is_some() || parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let reply = require_reply_kind(parsed.speak, |kind| {
                matches!(kind, ReplyKind::AskWhichName | ReplyKind::AskBabyName)
            })?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: parsed.awaiting_confirmation,
                speak: Some(reply),
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::AskRepeatUnclear => {
            if parsed.consume_attempt.is_some() || parsed.consume_hint.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.award_points.is_some() {
                return Err(BatchRejection::PointsNotAllowedForVerdict);
            }
            if parsed.transition.is_some() || parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let reply =
                require_reply_kind(parsed.speak, |kind| kind == ReplyKind::AskRepeatUnclear)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: parsed.awaiting_confirmation,
                speak: Some(reply),
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::OffTopic => {
            if parsed.consume_attempt.is_some()
                || parsed.consume_hint.is_some()
                || parsed.awaiting_confirmation.is_some()
            {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.award_points.is_some() {
                return Err(BatchRejection::PointsNotAllowedForVerdict);
            }
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if !parsed.repeat_prompt {
                let _ = require_reply_kind(parsed.speak, |kind| {
                    kind == ReplyKind::AskQuestion(current_question)
                })?;
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: parsed.speak_reply(),
                repeat_prompt: parsed.repeat_prompt,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::Command(Command::DontKnow) => {
            if parsed.repeat_prompt || parsed.awaiting_confirmation.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.consume_attempt.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.award_points.is_some() {
                return Err(BatchRejection::PointsNotAllowedForVerdict);
            }
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            let hints_remaining = max_hints.saturating_sub(hints_used);
            let (consume_hint, reply) = if hints_remaining > 0 {
                match parsed.consume_hint {
                    Some(1) => {
                        let reply = require_reply_kind(parsed.speak, |kind| {
                            kind == ReplyKind::GiveHint(current_question)
                        })?;
                        (1, reply)
                    }
                    None => return Err(BatchRejection::MissingRequiredEffect),
                    Some(_) => return Err(BatchRejection::InvalidCounterDelta),
                }
            } else if parsed.consume_hint.is_some() {
                return Err(BatchRejection::NoHintsRemaining);
            } else {
                let reply = require_reply_kind(parsed.speak, |kind| kind == ReplyKind::OfferSkip)?;
                (0, reply)
            };
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint,
                award_points: 0,
                awaiting_confirmation: Some(false),
                speak: Some(reply),
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::Command(Command::Repeat) => {
            forbid_quiz_counters(&parsed)?;
            if parsed.transition.is_some() {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if !parsed.repeat_prompt {
                let _ = require_reply_kind(parsed.speak, |kind| {
                    kind == ReplyKind::AskQuestion(current_question)
                })?;
            }
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: parsed.speak_reply(),
                repeat_prompt: parsed.repeat_prompt,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::Stay,
            })
        }
        Verdict::Command(Command::Skip) => {
            forbid_quiz_counters(&parsed)?;
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.transition != Some(BatchTransition::AdvanceQuestion) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            let reply = require_reply_kind(parsed.speak, |kind| {
                kind == ReplyKind::RevealSkipped(current_question)
            })?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: Some(false),
                speak: Some(reply),
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::AdvanceQuestion,
            })
        }
        Verdict::Command(Command::Pause) => {
            forbid_quiz_counters(&parsed)?;
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.transition != Some(BatchTransition::EnterPause) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            let reply = require_reply_kind(parsed.speak, |kind| kind == ReplyKind::PausedPrompt)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak: Some(reply),
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::EnterPause,
            })
        }
        Verdict::Command(Command::Stop) => {
            forbid_quiz_counters(&parsed)?;
            if parsed.repeat_prompt {
                return Err(BatchRejection::ForbiddenEffectForVerdict);
            }
            if parsed.transition != Some(BatchTransition::FinishToRest) {
                return Err(BatchRejection::MissingRequiredEffect);
            }
            let speak = check_optional_reply_kind(parsed.speak, |kind| kind == ReplyKind::StopAck)?;
            Ok(ValidatedBatch {
                consume_attempt: 0,
                consume_hint: 0,
                award_points: 0,
                awaiting_confirmation: None,
                speak,
                repeat_prompt: false,
                express: parsed.express,
                head_motion: parsed.head_motion,
                transition: BatchTransition::FinishToRest,
            })
        }
        Verdict::AcceptPlay
        | Verdict::DeclinePlay
        | Verdict::AcceptReplay
        | Verdict::DeclineReplay
        | Verdict::Command(Command::Resume) => Err(BatchRejection::InvalidForPhase),
    }
}
