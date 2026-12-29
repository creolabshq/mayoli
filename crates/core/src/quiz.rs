use core::fmt;
use core::num::NonZeroU8;

use crate::collections::FixedList;
use crate::ids::QuestionId;

pub const MAX_QUESTIONS: usize = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintPolicy {
    Disabled,
    Enabled {
        max_hints_per_question: NonZeroU8,
        points_after_hint: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    ZeroQuestions,
    ZeroAttempts,
    ZeroPointsPerAnswer,
    PointsAfterHintExceedsBase {
        points_after_hint: u8,
        base_points: u8,
    },
    NotEnoughQuestionsForDifficulty {
        difficulty: Difficulty,
        requested: u8,
        available: usize,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroQuestions => f.write_str("question count must be at least 1"),
            Self::ZeroAttempts => f.write_str("attempts per question must be at least 1"),
            Self::ZeroPointsPerAnswer => {
                f.write_str("points per correct answer must be at least 1")
            }
            Self::PointsAfterHintExceedsBase {
                points_after_hint,
                base_points,
            } => write!(
                f,
                "points after hint ({points_after_hint}) cannot exceed base points ({base_points})"
            ),
            Self::NotEnoughQuestionsForDifficulty {
                difficulty,
                requested,
                available,
            } => write!(
                f,
                "requested {requested} questions for {difficulty:?}, only {available} available"
            ),
        }
    }
}

impl core::error::Error for ConfigError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuizConfig {
    question_count: NonZeroU8,
    difficulty: Difficulty,
    attempts_per_question: NonZeroU8,
    points_per_correct_answer: NonZeroU8,
    hint_policy: HintPolicy,
}

impl QuizConfig {
    pub fn new(
        question_count: u8,
        difficulty: Difficulty,
        attempts_per_question: u8,
        points_per_correct_answer: u8,
        hint_policy: HintPolicy,
    ) -> Result<Self, ConfigError> {
        let Some(question_count) = NonZeroU8::new(question_count) else {
            return Err(ConfigError::ZeroQuestions);
        };
        let Some(attempts_per_question) = NonZeroU8::new(attempts_per_question) else {
            return Err(ConfigError::ZeroAttempts);
        };
        let Some(points_per_correct_answer) = NonZeroU8::new(points_per_correct_answer) else {
            return Err(ConfigError::ZeroPointsPerAnswer);
        };
        if let HintPolicy::Enabled {
            points_after_hint, ..
        } = hint_policy
        {
            if points_after_hint > points_per_correct_answer.get() {
                return Err(ConfigError::PointsAfterHintExceedsBase {
                    points_after_hint,
                    base_points: points_per_correct_answer.get(),
                });
            }
        }
        let available = questions_for_difficulty_count(difficulty);
        if usize::from(question_count.get()) > available {
            return Err(ConfigError::NotEnoughQuestionsForDifficulty {
                difficulty,
                requested: question_count.get(),
                available,
            });
        }
        Ok(Self {
            question_count,
            difficulty,
            attempts_per_question,
            points_per_correct_answer,
            hint_policy,
        })
    }

    #[must_use]
    pub const fn v1_preset() -> Self {
        Self {
            question_count: NonZeroU8::MIN.saturating_add(4),
            difficulty: Difficulty::Easy,
            attempts_per_question: NonZeroU8::MIN.saturating_add(1),
            points_per_correct_answer: NonZeroU8::MIN,
            hint_policy: HintPolicy::Enabled {
                max_hints_per_question: NonZeroU8::MIN,
                points_after_hint: 1,
            },
        }
    }

    #[must_use]
    pub const fn question_count(&self) -> u8 {
        self.question_count.get()
    }

    #[must_use]
    pub const fn difficulty(&self) -> Difficulty {
        self.difficulty
    }

    #[must_use]
    pub const fn attempts_per_question(&self) -> u8 {
        self.attempts_per_question.get()
    }

    #[must_use]
    pub const fn points_per_correct_answer(&self) -> u8 {
        self.points_per_correct_answer.get()
    }

    #[must_use]
    pub const fn hint_policy(&self) -> HintPolicy {
        self.hint_policy
    }

    #[must_use]
    pub const fn max_hints_per_question(&self) -> u8 {
        match self.hint_policy {
            HintPolicy::Disabled => 0,
            HintPolicy::Enabled {
                max_hints_per_question,
                ..
            } => max_hints_per_question.get(),
        }
    }

    #[must_use]
    pub const fn points_for_correct_answer(&self, used_hint: bool) -> u8 {
        if !used_hint {
            return self.points_per_correct_answer.get();
        }
        match self.hint_policy {
            HintPolicy::Disabled => self.points_per_correct_answer.get(),
            HintPolicy::Enabled {
                points_after_hint, ..
            } => points_after_hint,
        }
    }

    #[must_use]
    pub const fn max_possible_score(&self) -> u16 {
        (self.question_count.get() as u16) * (self.points_per_correct_answer.get() as u16)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuizEntry {
    pub id: QuestionId,
    pub difficulty: Difficulty,
    pub animal: &'static str,
    pub expected_baby: &'static str,
    pub synonyms: &'static [&'static str],
    pub question_text: &'static str,
    pub hint_text: &'static str,
    pub confirm_text: &'static str,
    pub reveal_after_errors_text: &'static str,
    pub reveal_skipped_text: &'static str,
}

pub const QUESTION_CAT: QuestionId = QuestionId(1);
pub const QUESTION_DOG: QuestionId = QuestionId(2);
pub const QUESTION_COW: QuestionId = QuestionId(3);
pub const QUESTION_HORSE: QuestionId = QuestionId(4);
pub const QUESTION_SHEEP: QuestionId = QuestionId(5);
pub const QUESTION_HEN: QuestionId = QuestionId(6);
pub const QUESTION_PIG: QuestionId = QuestionId(7);
pub const QUESTION_DUCK: QuestionId = QuestionId(8);
pub const QUESTION_RABBIT: QuestionId = QuestionId(9);
pub const QUESTION_LION: QuestionId = QuestionId(10);
pub const QUESTION_BEAR: QuestionId = QuestionId(11);
pub const QUESTION_WOLF: QuestionId = QuestionId(12);
pub const QUESTION_GOAT: QuestionId = QuestionId(13);
pub const QUESTION_DONKEY: QuestionId = QuestionId(14);
pub const QUESTION_ELEPHANT: QuestionId = QuestionId(15);
pub const QUESTION_FOX: QuestionId = QuestionId(16);
pub const QUESTION_DEER: QuestionId = QuestionId(17);
pub const QUESTION_EAGLE: QuestionId = QuestionId(18);
pub const QUESTION_BOAR: QuestionId = QuestionId(19);
pub const QUESTION_GOOSE: QuestionId = QuestionId(20);
pub const QUESTION_HARE: QuestionId = QuestionId(21);
pub const QUESTION_SEAL: QuestionId = QuestionId(22);

pub const BABY_ANIMALS_CATALOG: [QuizEntry; MAX_QUESTIONS] = [
    QuizEntry {
        id: QUESTION_CAT,
        difficulty: Difficulty::Easy,
        animal: "chat",
        expected_baby: "chaton",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du chat ?",
        hint_text: "Un indice : il miaule tout doucement et son nom commence par cha.",
        confirm_text: "Oui, le bébé du chat, c’est le chaton !",
        reveal_after_errors_text: "Le bébé du chat, c’est le chaton.",
        reveal_skipped_text: "On passe ! Le bébé du chat, c’est le chaton.",
    },
    QuizEntry {
        id: QUESTION_DOG,
        difficulty: Difficulty::Easy,
        animal: "chien",
        expected_baby: "chiot",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du chien ?",
        hint_text: "Un indice : il aboie tout petit et son nom commence par chi.",
        confirm_text: "Oui, le bébé du chien, c’est le chiot !",
        reveal_after_errors_text: "Le bébé du chien, c’est le chiot.",
        reveal_skipped_text: "On passe ! Le bébé du chien, c’est le chiot.",
    },
    QuizEntry {
        id: QUESTION_COW,
        difficulty: Difficulty::Easy,
        animal: "vache",
        expected_baby: "veau",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé de la vache ?",
        hint_text: "Un indice : il vit à la ferme et son nom commence par le son v.",
        confirm_text: "Oui, le bébé de la vache, c’est le veau !",
        reveal_after_errors_text: "Le bébé de la vache, c’est le veau.",
        reveal_skipped_text: "On passe ! Le bébé de la vache, c’est le veau.",
    },
    QuizEntry {
        id: QUESTION_HORSE,
        difficulty: Difficulty::Easy,
        animal: "cheval",
        expected_baby: "poulain",
        synonyms: &["pouliche"],
        question_text: "Comment s’appelle le bébé du cheval ?",
        hint_text: "Un indice : il galope dans le pré et son nom commence par pou.",
        confirm_text: "Oui, le bébé du cheval, c’est le poulain !",
        reveal_after_errors_text: "Le bébé du cheval, c’est le poulain.",
        reveal_skipped_text: "On passe ! Le bébé du cheval, c’est le poulain.",
    },
    QuizEntry {
        id: QUESTION_SHEEP,
        difficulty: Difficulty::Easy,
        animal: "mouton",
        expected_baby: "agneau",
        synonyms: &["agnelet"],
        question_text: "Comment s’appelle le bébé du mouton ?",
        hint_text: "Un indice : il a de la laine toute douce et son nom commence par a.",
        confirm_text: "Oui, le bébé du mouton, c’est l’agneau !",
        reveal_after_errors_text: "Le bébé du mouton, c’est l’agneau.",
        reveal_skipped_text: "On passe ! Le bébé du mouton, c’est l’agneau.",
    },
    QuizEntry {
        id: QUESTION_HEN,
        difficulty: Difficulty::Easy,
        animal: "poule",
        expected_baby: "poussin",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé de la poule ?",
        hint_text: "Un indice : il sort de l’œuf tout jaune et son nom commence par pou.",
        confirm_text: "Oui, le bébé de la poule, c’est le poussin !",
        reveal_after_errors_text: "Le bébé de la poule, c’est le poussin.",
        reveal_skipped_text: "On passe ! Le bébé de la poule, c’est le poussin.",
    },
    QuizEntry {
        id: QUESTION_PIG,
        difficulty: Difficulty::Easy,
        animal: "cochon",
        expected_baby: "porcelet",
        synonyms: &["cochonnet"],
        question_text: "Comment s’appelle le bébé du cochon ?",
        hint_text: "Un indice : il a un petit groin rose et son nom commence par por.",
        confirm_text: "Oui, le bébé du cochon, c’est le porcelet !",
        reveal_after_errors_text: "Le bébé du cochon, c’est le porcelet.",
        reveal_skipped_text: "On passe ! Le bébé du cochon, c’est le porcelet.",
    },
    QuizEntry {
        id: QUESTION_DUCK,
        difficulty: Difficulty::Easy,
        animal: "canard",
        expected_baby: "caneton",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du canard ?",
        hint_text: "Un indice : il nage derrière sa maman et son nom commence par ca.",
        confirm_text: "Oui, le bébé du canard, c’est le caneton !",
        reveal_after_errors_text: "Le bébé du canard, c’est le caneton.",
        reveal_skipped_text: "On passe ! Le bébé du canard, c’est le caneton.",
    },
    QuizEntry {
        id: QUESTION_RABBIT,
        difficulty: Difficulty::Easy,
        animal: "lapin",
        expected_baby: "lapereau",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du lapin ?",
        hint_text: "Un indice : il a de grandes oreilles et son nom commence par la.",
        confirm_text: "Oui, le bébé du lapin, c’est le lapereau !",
        reveal_after_errors_text: "Le bébé du lapin, c’est le lapereau.",
        reveal_skipped_text: "On passe ! Le bébé du lapin, c’est le lapereau.",
    },
    QuizEntry {
        id: QUESTION_LION,
        difficulty: Difficulty::Easy,
        animal: "lion",
        expected_baby: "lionceau",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du lion ?",
        hint_text: "Un indice : il rugit dans la savane et son nom commence par li.",
        confirm_text: "Oui, le bébé du lion, c’est le lionceau !",
        reveal_after_errors_text: "Le bébé du lion, c’est le lionceau.",
        reveal_skipped_text: "On passe ! Le bébé du lion, c’est le lionceau.",
    },
    QuizEntry {
        id: QUESTION_BEAR,
        difficulty: Difficulty::Medium,
        animal: "ours",
        expected_baby: "ourson",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé de l’ours ?",
        hint_text: "Un indice : il aime le miel et son nom commence par our.",
        confirm_text: "Oui, le bébé de l’ours, c’est l’ourson !",
        reveal_after_errors_text: "Le bébé de l’ours, c’est l’ourson.",
        reveal_skipped_text: "On passe ! Le bébé de l’ours, c’est l’ourson.",
    },
    QuizEntry {
        id: QUESTION_WOLF,
        difficulty: Difficulty::Medium,
        animal: "loup",
        expected_baby: "louveteau",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du loup ?",
        hint_text: "Un indice : il vit en meute et son nom commence par lou.",
        confirm_text: "Oui, le bébé du loup, c’est le louveteau !",
        reveal_after_errors_text: "Le bébé du loup, c’est le louveteau.",
        reveal_skipped_text: "On passe ! Le bébé du loup, c’est le louveteau.",
    },
    QuizEntry {
        id: QUESTION_GOAT,
        difficulty: Difficulty::Medium,
        animal: "chèvre",
        expected_baby: "chevreau",
        synonyms: &["cabri"],
        question_text: "Comment s’appelle le bébé de la chèvre ?",
        hint_text: "Un indice : il saute sur les rochers et son nom commence par che.",
        confirm_text: "Oui, le bébé de la chèvre, c’est le chevreau !",
        reveal_after_errors_text: "Le bébé de la chèvre, c’est le chevreau.",
        reveal_skipped_text: "On passe ! Le bébé de la chèvre, c’est le chevreau.",
    },
    QuizEntry {
        id: QUESTION_DONKEY,
        difficulty: Difficulty::Medium,
        animal: "âne",
        expected_baby: "ânon",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé de l’âne ?",
        hint_text: "Un indice : il a de longues oreilles grises et son nom commence par â.",
        confirm_text: "Oui, le bébé de l’âne, c’est l’ânon !",
        reveal_after_errors_text: "Le bébé de l’âne, c’est l’ânon.",
        reveal_skipped_text: "On passe ! Le bébé de l’âne, c’est l’ânon.",
    },
    QuizEntry {
        id: QUESTION_ELEPHANT,
        difficulty: Difficulty::Medium,
        animal: "éléphant",
        expected_baby: "éléphanteau",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé de l’éléphant ?",
        hint_text: "Un indice : il a une petite trompe et son nom commence par élé.",
        confirm_text: "Oui, le bébé de l’éléphant, c’est l’éléphanteau !",
        reveal_after_errors_text: "Le bébé de l’éléphant, c’est l’éléphanteau.",
        reveal_skipped_text: "On passe ! Le bébé de l’éléphant, c’est l’éléphanteau.",
    },
    QuizEntry {
        id: QUESTION_FOX,
        difficulty: Difficulty::Medium,
        animal: "renard",
        expected_baby: "renardeau",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du renard ?",
        hint_text: "Un indice : il a une queue rousse et son nom commence par re.",
        confirm_text: "Oui, le bébé du renard, c’est le renardeau !",
        reveal_after_errors_text: "Le bébé du renard, c’est le renardeau.",
        reveal_skipped_text: "On passe ! Le bébé du renard, c’est le renardeau.",
    },
    QuizEntry {
        id: QUESTION_DEER,
        difficulty: Difficulty::Hard,
        animal: "cerf",
        expected_baby: "faon",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du cerf ?",
        hint_text: "Un indice : son pelage a des taches blanches et son nom commence par f.",
        confirm_text: "Oui, le bébé du cerf, c’est le faon !",
        reveal_after_errors_text: "Le bébé du cerf, c’est le faon.",
        reveal_skipped_text: "On passe ! Le bébé du cerf, c’est le faon.",
    },
    QuizEntry {
        id: QUESTION_EAGLE,
        difficulty: Difficulty::Hard,
        animal: "aigle",
        expected_baby: "aiglon",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé de l’aigle ?",
        hint_text: "Un indice : il grandit dans un nid en hauteur et son nom commence par ai.",
        confirm_text: "Oui, le bébé de l’aigle, c’est l’aiglon !",
        reveal_after_errors_text: "Le bébé de l’aigle, c’est l’aiglon.",
        reveal_skipped_text: "On passe ! Le bébé de l’aigle, c’est l’aiglon.",
    },
    QuizEntry {
        id: QUESTION_BOAR,
        difficulty: Difficulty::Hard,
        animal: "sanglier",
        expected_baby: "marcassin",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du sanglier ?",
        hint_text: "Un indice : il a des rayures sur le dos et son nom commence par mar.",
        confirm_text: "Oui, le bébé du sanglier, c’est le marcassin !",
        reveal_after_errors_text: "Le bébé du sanglier, c’est le marcassin.",
        reveal_skipped_text: "On passe ! Le bébé du sanglier, c’est le marcassin.",
    },
    QuizEntry {
        id: QUESTION_GOOSE,
        difficulty: Difficulty::Hard,
        animal: "oie",
        expected_baby: "oison",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé de l’oie ?",
        hint_text: "Un indice : il marche en file indienne et son nom commence par oi.",
        confirm_text: "Oui, le bébé de l’oie, c’est l’oison !",
        reveal_after_errors_text: "Le bébé de l’oie, c’est l’oison.",
        reveal_skipped_text: "On passe ! Le bébé de l’oie, c’est l’oison.",
    },
    QuizEntry {
        id: QUESTION_HARE,
        difficulty: Difficulty::Hard,
        animal: "lièvre",
        expected_baby: "levraut",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du lièvre ?",
        hint_text: "Un indice : il court très vite dans les champs et son nom commence par le.",
        confirm_text: "Oui, le bébé du lièvre, c’est le levraut !",
        reveal_after_errors_text: "Le bébé du lièvre, c’est le levraut.",
        reveal_skipped_text: "On passe ! Le bébé du lièvre, c’est le levraut.",
    },
    QuizEntry {
        id: QUESTION_SEAL,
        difficulty: Difficulty::Hard,
        animal: "phoque",
        expected_baby: "blanchon",
        synonyms: &[],
        question_text: "Comment s’appelle le bébé du phoque ?",
        hint_text: "Un indice : sa fourrure est toute blanche et son nom commence par blan.",
        confirm_text: "Oui, le bébé du phoque, c’est le blanchon !",
        reveal_after_errors_text: "Le bébé du phoque, c’est le blanchon.",
        reveal_skipped_text: "On passe ! Le bébé du phoque, c’est le blanchon.",
    },
];

#[must_use]
pub fn quiz_entry(id: QuestionId) -> Option<&'static QuizEntry> {
    BABY_ANIMALS_CATALOG.iter().find(|entry| entry.id == id)
}

#[must_use]
pub fn questions_for_difficulty_count(difficulty: Difficulty) -> usize {
    BABY_ANIMALS_CATALOG
        .iter()
        .filter(|entry| entry.difficulty == difficulty)
        .count()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawStrategy {
    CatalogOrder,
    Seeded(u64),
}

#[must_use]
pub fn question_bit(id: QuestionId) -> u64 {
    let shift = u32::from(id.raw());
    if shift >= 64 {
        return 0;
    }
    1u64 << shift
}

#[must_use]
pub fn draw_questions(
    difficulty: Difficulty,
    count: u8,
    previous_mask: u64,
    strategy: DrawStrategy,
    round_index: u32,
) -> FixedList<QuestionId, MAX_QUESTIONS> {
    let mut unseen = [QuestionId(0); MAX_QUESTIONS];
    let mut unseen_len = 0usize;
    let mut seen = [QuestionId(0); MAX_QUESTIONS];
    let mut seen_len = 0usize;

    for entry in &BABY_ANIMALS_CATALOG {
        if entry.difficulty != difficulty {
            continue;
        }
        let bit = question_bit(entry.id);
        if (previous_mask & bit) == 0 {
            if let Some(slot) = unseen.get_mut(unseen_len) {
                *slot = entry.id;
                unseen_len += 1;
            }
        } else if let Some(slot) = seen.get_mut(seen_len) {
            *slot = entry.id;
            seen_len += 1;
        }
    }

    if let DrawStrategy::Seeded(seed) = strategy {
        let mut rng =
            SplitMix64::new(seed ^ u64::from(round_index).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        if let Some(slice) = unseen.get_mut(..unseen_len) {
            shuffle(slice, &mut rng);
        }
        if let Some(slice) = seen.get_mut(..seen_len) {
            shuffle(slice, &mut rng);
        }
    }

    let target = usize::from(count);
    let mut drawn = FixedList::new();
    for id in unseen.iter().take(unseen_len) {
        if drawn.len() >= target || drawn.push(*id).is_err() {
            break;
        }
    }
    for id in seen.iter().take(seen_len) {
        if drawn.len() >= target || drawn.push(*id).is_err() {
            break;
        }
    }
    drawn
}

fn shuffle<T>(slice: &mut [T], rng: &mut SplitMix64) {
    let mut index = slice.len();
    while index > 1 {
        index -= 1;
        let bound = (index + 1) as u64;
        let swap_index = (rng.next_u64() % bound) as usize;
        slice.swap(index, swap_index);
    }
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}
