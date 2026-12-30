use alloc::{string::String, vec::Vec};
use core::num::NonZeroU8;

use mayoli_core::{
    BABY_ANIMALS_CATALOG, Difficulty, Effect, EffectBatch, HOST_DISCONNECTED, HOST_NOT_READY,
    HeadMotion, HintPolicy, HostProposal, PAUSED_PROMPT, QuizConfig, RESUME_ACK, RESUME_GESTURE,
    ReplyId, SpokenPrompt, TRY_AGAIN_AFTER_FAILURE, Verdict, WAKE_INVITATION, ask_question,
    confirm_correct, give_hint, questions_for_difficulty_count, reveal_after_errors,
    reveal_skipped,
};
use serde::{Deserialize, Deserializer, Serialize, de};

use crate::{Error, Game, Package, manifest::text};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Animal {
    pub id: u16,
    pub name: String,
    pub answer: String,
    pub synonyms: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Difficulty", rename_all = "snake_case")]
enum Level {
    Easy,
    Medium,
    Hard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub questions: u8,
    #[serde(with = "Level")]
    pub difficulty: Difficulty,
    pub attempts: u8,
    pub hints: u8,
    pub points_after_hint: u8,
}

impl TryFrom<Settings> for QuizConfig {
    type Error = Error;

    fn try_from(value: Settings) -> Result<Self, Error> {
        let policy = match NonZeroU8::new(value.hints) {
            Some(max_hints_per_question) => HintPolicy::Enabled {
                max_hints_per_question,
                points_after_hint: value.points_after_hint,
            },
            None if value.points_after_hint == 0 => HintPolicy::Disabled,
            None => return Err(Error::Manifest),
        };
        Self::new(value.questions, value.difficulty, value.attempts, 1, policy)
            .map_err(|_| Error::Manifest)
    }
}

impl From<QuizConfig> for Settings {
    fn from(config: QuizConfig) -> Self {
        Self {
            questions: config.question_count(),
            difficulty: config.difficulty(),
            attempts: config.attempts_per_question(),
            hints: config.max_hints_per_question(),
            points_after_hint: match config.hint_policy() {
                HintPolicy::Disabled => 0,
                HintPolicy::Enabled {
                    points_after_hint, ..
                } => points_after_hint,
            },
        }
    }
}

pub(crate) fn settings<'de, D: Deserializer<'de>>(input: D) -> Result<QuizConfig, D::Error> {
    Settings::deserialize(input)?
        .try_into()
        .map_err(de::Error::custom)
}

pub(crate) fn check_animals(animals: &[Animal]) -> Result<(), Error> {
    if animals.len() != BABY_ANIMALS_CATALOG.len() {
        return Err(Error::Manifest);
    }
    for entry in &BABY_ANIMALS_CATALOG {
        let animal = animals
            .iter()
            .find(|animal| animal.id == entry.id.raw())
            .ok_or(Error::Manifest)?;
        if !text(&animal.name) || !text(&animal.answer) || !animal.synonyms.iter().all(|s| text(s))
        {
            return Err(Error::Manifest);
        }
    }
    Ok(())
}

pub(crate) fn voice_confirmation(proposal: HostProposal) -> HostProposal {
    if proposal.verdict != Verdict::CorrectAnswer {
        return proposal;
    }
    let mut nod = false;
    let mut effects = EffectBatch::new();
    for &effect in &proposal.effects {
        if effect == Effect::HeadMotion(HeadMotion::Nod) && !nod {
            nod = true;
        } else if effects.push(effect).is_err() {
            return proposal;
        }
    }
    HostProposal {
        effects,
        ..proposal
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Head,
    Character,
}

pub const CHARACTER_WAKE: ReplyId = ReplyId(21);
pub const CHARACTER_RETRY: ReplyId = ReplyId(24);
pub const CHARACTER_PAUSE: ReplyId = ReplyId(25);
pub const CHARACTER_DISCONNECTED: ReplyId = ReplyId(26);
pub const CHARACTER_RESUME: ReplyId = ReplyId(27);
pub const DIALOGUE_REPLIES: [ReplyId; 10] = [
    WAKE_INVITATION,
    TRY_AGAIN_AFTER_FAILURE,
    RESUME_ACK,
    HOST_NOT_READY,
    HOST_DISCONNECTED,
    RESUME_GESTURE,
    CHARACTER_WAKE,
    CHARACTER_RETRY,
    CHARACTER_DISCONNECTED,
    CHARACTER_RESUME,
];
pub const POINTS: u16 = 100;
pub const TOTAL: u16 = 200;

fn max_questions() -> u16 {
    [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard]
        .map(questions_for_difficulty_count)
        .into_iter()
        .max()
        .unwrap_or(0) as u16
}

pub fn replies() -> impl Iterator<Item = ReplyId> {
    let maximum = max_questions();
    (WAKE_INVITATION.raw()..=RESUME_GESTURE.raw())
        .map(ReplyId)
        .chain([
            CHARACTER_WAKE,
            CHARACTER_RETRY,
            CHARACTER_PAUSE,
            CHARACTER_DISCONNECTED,
            CHARACTER_RESUME,
        ])
        .chain((POINTS..=POINTS + maximum).map(ReplyId))
        .chain((TOTAL + 1..=TOTAL + maximum).map(ReplyId))
        .chain(BABY_ANIMALS_CATALOG.iter().flat_map(|entry| {
            [
                ask_question,
                confirm_correct,
                give_hint,
                reveal_after_errors,
                reveal_skipped,
            ]
            .into_iter()
            .filter_map(|reply| reply(entry.id))
        }))
}

impl Package<'_> {
    pub fn playback(
        &self,
        prompt: SpokenPrompt,
        gesture: Gesture,
    ) -> Result<impl Iterator<Item = &[u8]>, Error> {
        let quiz = matches!(self.manifest().game, Game::Quiz { .. });
        let (first, last) = match prompt {
            SpokenPrompt::Reply(id) if gesture == Gesture::Character => (
                match id {
                    WAKE_INVITATION => CHARACTER_WAKE,
                    TRY_AGAIN_AFTER_FAILURE => CHARACTER_RETRY,
                    PAUSED_PROMPT if quiz => CHARACTER_PAUSE,
                    HOST_DISCONNECTED => CHARACTER_DISCONNECTED,
                    RESUME_GESTURE => CHARACTER_RESUME,
                    other => other,
                },
                None,
            ),
            SpokenPrompt::Reply(id) => (id, None),
            SpokenPrompt::ScoreAndOfferReplay { score, total }
                if quiz && score <= u16::from(total) && u16::from(total) <= max_questions() =>
            {
                (
                    ReplyId(POINTS + score),
                    Some(ReplyId(TOTAL + u16::from(total))),
                )
            }
            _ => return Err(Error::Manifest),
        };
        let samples = |id: ReplyId| self.clip(id).ok_or(Error::Reply(id.raw()));
        Ok(core::iter::once(samples(first)?).chain(last.map(samples).transpose()?))
    }
}
