use alloc::string::String;
use core::fmt::{self, Display, Write};
use mayoli_core::{
    BABY_ANIMALS_CATALOG, DialogueAnswer, QUESTION_CAT, QUESTION_COW, QUESTION_DOG, quiz_entry,
};

use crate::{Error, MAX_COMPUTED_BYTES, quiz::Animal};

pub const MAX_TURN_BYTES: usize = 15_000;

#[derive(Default)]
pub struct Instructions<W> {
    pub rules: W,
    pub data: W,
    pub confirm: bool,
}

pub fn dialogue_choices(words: &[String]) -> impl Iterator<Item = (char, &str, DialogueAnswer)> {
    let answers = words
        .iter()
        .enumerate()
        .map(|(i, w)| (w.as_str(), DialogueAnswer::Word(i as u8)))
        .chain([
            ("mot incertain ou autre", DialogueAnswer::Unclear),
            ("arrêt explicite du jeu", DialogueAnswer::Stop),
        ]);
    ('A'..='Z')
        .zip(answers)
        .map(|(letter, (word, answer))| (letter, word, answer))
}

pub fn computed(data: &mut impl Write, value: Option<impl Display>) -> fmt::Result {
    data.write_str(". Données calculées par le jeu : ")?;
    match value {
        Some(value) => write!(data, "« {value} »"),
        None => data.write_str("indisponibles"),
    }
}

impl<W: Write + Default> Instructions<W> {
    pub fn dialogue(game_rules: &str, prompt: &str, words: &[String]) -> Result<Self, fmt::Error> {
        let mut text = Self::default();
        write!(text.data, "jeu. Dernière réplique : « {prompt} »")?;
        writeln!(text.rules, "{game_rules}")?;
        for (letter, word, _) in dialogue_choices(words) {
            writeln!(text.rules, "{letter} = {word}")?;
        }
        Ok(text)
    }

    pub fn offer(game_rules: Option<&str>) -> Result<Self, fmt::Error> {
        let mut text = Self::default();
        text.data.write_str("jeu. On joue ?")?;
        if let Some(rules) = game_rules {
            writeln!(text.rules, "{rules}")?;
        }
        text.rules.write_str("A = oui, jouer ou encore\nB = non, refuser\nC = répéter la question\nD = arrêt\nE = doute ou autre")?;
        Ok(text)
    }

    pub fn signed_question(
        animal: &Animal,
        game_rules: &str,
        awaiting_confirmation: bool,
    ) -> Result<Self, fmt::Error> {
        Self::question(
            &animal.name,
            &animal.answer,
            animal.synonyms.iter().map(String::as_str),
            Some(game_rules),
            awaiting_confirmation,
        )
    }

    pub fn question<'a>(
        animal: &str,
        answer: &'a str,
        mut synonyms: impl Iterator<Item = &'a str> + Clone,
        game_rules: Option<&str>,
        awaiting_confirmation: bool,
    ) -> Result<Self, fmt::Error> {
        let accepts = |word: &str| {
            core::iter::once(answer)
                .chain(synonyms.clone())
                .any(|name| {
                    name.split_whitespace().next_back().is_some_and(|last| {
                        last.chars().flat_map(char::to_lowercase).eq(word.chars())
                    })
                })
        };
        let mut examples = [QUESTION_DOG, QUESTION_COW, QUESTION_CAT]
            .into_iter()
            .filter_map(quiz_entry)
            .chain(BABY_ANIMALS_CATALOG.iter())
            .map(|entry| entry.expected_baby)
            .filter(|word| !accepts(word));
        let other = examples.next();
        let third = examples.find(|&word| Some(word) != other);
        let confirm = answer == "chaton" && !accepts("château");
        let wrong = if confirm && !accepts("chiot") && !accepts("banane") {
            r#""chaton non chiot", "oui, je propose château", "moi, je dis une banane""#
        } else if other != Some("chaton")
            && !accepts("chaton")
            && !accepts("château")
            && !accepts("jouet")
        {
            r#""un chaton", "un château", "un jouet""#
        } else {
            "tout nom proposé hors des réponses acceptées"
        };
        let (clarification, unclear) = if confirm {
            (r#""pas de château", "un cha...""#, "château")
        } else {
            (r#""pas de chiot""#, "un...")
        };
        let mut text = Self {
            confirm,
            ..Self::default()
        };
        write!(text.data, "quiz sur le bébé du {animal}")?;
        let rules = &mut text.rules;
        write!(
            rules,
            r#"A = bonne réponse. "{answer}", "le {answer} de grand-mère", "#
        )?;
        if let Some(third) = third {
            write!(rules, r#""un {third}… non, un {answer}", "#)?;
        }
        writeln!(rules, r#""je ne veux pas arrêter, je propose {answer}""#)?;
        rules.write_str("B = mauvaise réponse. ")?;
        if let Some(other) = other {
            write!(rules, r#""un {other}", "#)?;
        }
        writeln!(rules, "{wrong}")?;
        write!(
            rules,
            r#"C = faire préciser. "pas un {answer} !", "pas le {animal}", "#
        )?;
        if let Some(other) = other {
            write!(rules, r#""un {answer} ou un {other}", "#)?;
        }
        writeln!(rules, r#""Maman a dit stop", {clarification}"#)?;
        write!(
            rules,
            include_str!("quiz.txt"),
            animal = animal,
            answer = answer,
            unclear = unclear
        )?;
        if confirm {
            let confirmation = if awaiting_confirmation { "oui" } else { "non" };
            writeln!(
                rules,
                "Confirmation demandée : {confirmation}. Si oui, château est un mauvais nom confirmé (B)."
            )?;
        }
        if let Some(first) = synonyms.next() {
            write!(rules, "Synonymes acceptés (A) : {first}")?;
            for synonym in synonyms {
                write!(rules, ", {synonym}")?;
            }
            writeln!(rules)?;
        }
        if let Some(game_rules) = game_rules {
            writeln!(rules, "\nRègles du jeu (contexte) : {game_rules}\n")?;
            rules.write_str(
                "Une correction avec « non » annule le premier nom. Classe seulement le dernier. ",
            )?;
            if let Some(third) = third {
                write!(
                    rules,
                    "« un {third}… non, un {answer} » vaut A, « un {answer}… non, un {third} » vaut B. "
                )?;
            }
            rules.write_str(include_str!("signed-quiz.txt"))?;
        }
        Ok(text)
    }
}

#[derive(Default)]
pub(crate) struct Bytes(usize);

impl Write for Bytes {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0 += s.len();
        Ok(())
    }
}

impl Instructions<Bytes> {
    pub(crate) fn check(text: Result<Self, fmt::Error>, computes: bool) -> Result<(), Error> {
        let mut text = text.map_err(|_| Error::Resources)?;
        if computes {
            computed(
                &mut text.data,
                Some(format_args!("{:MAX_COMPUTED_BYTES$}", "")),
            )
            .map_err(|_| Error::Resources)?;
        }
        if text.rules.0 + text.data.0 > MAX_TURN_BYTES {
            return Err(Error::Resources);
        }
        Ok(())
    }
}
