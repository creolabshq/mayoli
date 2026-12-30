use alloc::{string::String, vec::Vec};
use mayoli_core::{QuizConfig, ReplyId};
use serde::Deserialize;

use crate::{Error, instructions::Instructions, quiz};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub contract: u16,
    pub id: String,
    pub version: u32,
    pub title: String,
    pub author: String,
    pub changes: String,
    pub minimum_age: u8,
    pub language: String,
    pub reading_required: bool,
    pub hardware: String,
    pub report_url: Option<String>,
    pub rules: String,
    pub capabilities: Capabilities,
    pub game: Game,
    pub replies: Vec<Reply>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub voice_input: Required,
    pub voice_output: Required,
    pub listening_indicator: Required,
    pub head_motion: Motion,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Required {
    Required,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    Required,
    Voice,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Game {
    Quiz {
        #[serde(deserialize_with = "quiz::settings")]
        settings: QuizConfig,
        animals: Vec<quiz::Animal>,
    },
    Dialogue {
        words: Vec<String>,
        turns: Vec<Turn>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub prompt: u16,
    pub next: Vec<Option<u8>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub id: u16,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Compute,
    Reply(u16),
}

pub(crate) fn text(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains(char::is_control)
}

impl Manifest {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let manifest: Self = serde_json::from_slice(bytes).map_err(|_| Error::Manifest)?;
        if !matches!(manifest.contract, 1 | 2) {
            return Err(Error::Contract);
        }
        let id = &manifest.id;
        if id.len() > 64
            || id.split('-').any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
        {
            return Err(Error::Identity);
        }
        if manifest.version == 0 {
            return Err(Error::Version);
        }
        if [
            &manifest.title,
            &manifest.author,
            &manifest.changes,
            &manifest.language,
            &manifest.hardware,
            &manifest.rules,
        ]
        .iter()
        .any(|value| !text(value))
            || manifest.report_url.as_ref().is_some_and(|url| {
                !url.starts_with("https://")
                    || url.len() <= 8
                    || url.contains(char::is_whitespace)
                    || !text(url)
            })
        {
            return Err(Error::Manifest);
        }
        if manifest.replies.len() > 192 {
            return Err(Error::Resources);
        }
        for (index, reply) in manifest.replies.iter().enumerate() {
            if reply.id == 0
                || !text(&reply.text)
                || manifest.replies[..index]
                    .iter()
                    .any(|other| other.id == reply.id)
            {
                return Err(Error::Reply(reply.id));
            }
        }
        let computes = manifest.computes();
        match &manifest.game {
            Game::Quiz { animals, .. } => {
                quiz::check_animals(animals)?;
                Instructions::check(Instructions::offer(Some(&manifest.rules)), computes)?;
                for animal in animals {
                    for confirming in [false, true] {
                        Instructions::check(
                            Instructions::signed_question(animal, &manifest.rules, confirming),
                            computes,
                        )?;
                    }
                }
                for id in quiz::replies() {
                    manifest.reply_text(id.raw())?;
                }
            }
            Game::Dialogue { words, turns } => {
                for id in quiz::DIALOGUE_REPLIES {
                    manifest.reply_text(id.raw())?;
                }
                if !(1..=16).contains(&words.len()) || !(1..=64).contains(&turns.len()) {
                    return Err(Error::Resources);
                }
                for (index, word) in words.iter().enumerate() {
                    if !text(word) || words[..index].contains(word) {
                        return Err(Error::Manifest);
                    }
                }
                for turn in turns {
                    if quiz::DIALOGUE_REPLIES.contains(&ReplyId(turn.prompt)) {
                        return Err(Error::Reply(turn.prompt));
                    }
                    let prompt = manifest.reply_text(turn.prompt)?;
                    Instructions::check(
                        Instructions::dialogue(&manifest.rules, prompt, words),
                        computes,
                    )?;
                    if turn.next.len() != words.len()
                        || turn
                            .next
                            .iter()
                            .flatten()
                            .any(|&next| usize::from(next) >= turns.len())
                    {
                        return Err(Error::Manifest);
                    }
                }
            }
        }
        Ok(manifest)
    }

    pub fn computes(&self) -> bool {
        self.contract == 2
    }

    pub fn parts(&self) -> impl Iterator<Item = Part> {
        self.computes()
            .then_some(Part::Compute)
            .into_iter()
            .chain(self.replies.iter().map(|reply| Part::Reply(reply.id)))
    }

    pub fn reply_text(&self, id: u16) -> Result<&str, Error> {
        self.replies
            .iter()
            .find(|reply| reply.id == id)
            .map(|reply| reply.text.as_str())
            .ok_or(Error::Reply(id))
    }
}
