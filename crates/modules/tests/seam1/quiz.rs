use ed25519_dalek::SigningKey;
use mayoli_core::{
    BABY_ANIMALS_CATALOG, Difficulty, Effect, EffectBatch, Event, HeadMotion, HostProposal,
    QUESTION_CAT, QUESTION_DOG, QUESTION_HORSE, QuizConfig, SpokenPrompt, Verdict, WAKE_INVITATION,
    confirm_correct, reply_text,
};
use mayoli_modules::{
    Error, Game, Gesture, Limits, Package, Slot, instructions::Instructions, pack, quiz::Settings,
};
use serde_json::Value;
use std::fs;

use super::{
    Result,
    support::{ADULT, capture, connected_slot, dispatch},
};

pub fn quiz_source() -> std::result::Result<Value, Box<dyn std::error::Error>> {
    let quiz = Package::verify(fs::read("../../modules/bebes-animaux/quiz.mayoli")?)?;
    Ok(serde_json::from_slice(quiz.manifest_json())?)
}

#[test]
fn quiz_accepts_any_catalog_order_but_requires_each_id_once() -> Result {
    let mut input = quiz_source()?;
    let animals = &mut input["game"]["quiz"]["animals"];
    animals.as_array_mut().ok_or(Error::Manifest)?.reverse();
    let key = SigningKey::from_bytes(&[1; 32]);
    let sign = |manifest: &Value| pack(&key, &manifest.to_string(), |_| Ok(vec![1]));
    Package::verify(sign(&input)?)?;
    let animals = &mut input["game"]["quiz"]["animals"];
    animals[0]["id"] = animals[1]["id"].clone();
    assert_eq!(sign(&input), Err(Error::Manifest));
    input["game"]["quiz"]["animals"][0]["id"] = Value::from(u16::MAX);
    assert_eq!(sign(&input), Err(Error::Manifest));
    Ok(())
}

#[test]
fn quiz_counts_substitutions_and_synonyms_in_the_turn_budget() -> Result {
    let mut input = quiz_source()?;
    let animal = &mut input["game"]["quiz"]["animals"][0];
    animal["answer"] = Value::from("a".repeat(1400));
    animal["synonyms"] = serde_json::json!(["é".repeat(2000)]);
    let key = SigningKey::from_bytes(&[1; 32]);
    let json = input.to_string();
    assert!(json.len() < mayoli_modules::MAX_MANIFEST_BYTES);
    assert_eq!(
        pack(&key, &json, |_| Ok(vec![1])).err(),
        Some(Error::Resources)
    );
    Ok(())
}

#[test]
fn remapping_an_animal_excludes_its_answer_and_synonyms_from_wrong_examples() -> Result {
    let mut input = quiz_source()?;
    let cat = input["game"]["quiz"]["animals"]
        .as_array_mut()
        .ok_or(Error::Manifest)?
        .iter_mut()
        .find(|entry| entry["id"] == QUESTION_CAT.raw())
        .ok_or(Error::Manifest)?;
    *cat = serde_json::json!({
        "id": QUESTION_CAT.raw(),
        "name": "chien",
        "answer": "chiot",
        "synonyms": ["un Veau", "chaton", "château"],
    });
    let key = SigningKey::from_bytes(&[1; 32]);
    let package = Package::verify(pack(&key, &input.to_string(), |_| Ok(vec![1]))?)?;
    let Game::Quiz { animals, .. } = &package.manifest().game else {
        return Err(Error::Manifest.into());
    };
    let remapped = animals
        .iter()
        .find(|entry| entry.id == QUESTION_CAT.raw())
        .ok_or(Error::Manifest)?;
    let text = Instructions::<String>::signed_question(remapped, &package.manifest().rules, false)?;
    assert!(!text.confirm);
    assert!(
        text.rules
            .contains("Synonymes acceptés (A) : un Veau, chaton, château")
    );
    check_wrong_examples(&text.rules, ["chiot", "veau", "chaton", "château"])?;
    Ok(())
}

#[test]
fn quiz_examples_stay_consistent_with_one_or_no_wrong_names_left() -> Result {
    for available in [0, 1] {
        let synonyms = BABY_ANIMALS_CATALOG[available..]
            .iter()
            .map(|entry| entry.expected_baby)
            .chain(["nom différent"]);
        let text = Instructions::<String>::question(
            "chat",
            "autre nom",
            synonyms.clone(),
            Some("Nommer le bébé"),
            false,
        )?;
        assert!(text.rules.contains("Nommer le bébé"));
        let wrong = check_wrong_examples(&text.rules, synonyms.chain(["autre nom"]))?;
        for entry in &BABY_ANIMALS_CATALOG[..available] {
            assert_eq!(wrong.matches(entry.expected_baby).count(), 1, "{wrong}");
        }
    }
    Ok(())
}

fn check_wrong_examples<'a, 'b>(
    rules: &'a str,
    accepted: impl IntoIterator<Item = &'b str>,
) -> std::result::Result<&'a str, Error> {
    let wrong = rules
        .lines()
        .find(|line| line.starts_with("B ="))
        .ok_or(Error::Manifest)?;
    for name in accepted {
        assert!(!wrong.contains(name), "{wrong}");
        assert!(!rules.contains(&format!("non, un {name} » vaut B")));
    }
    Ok(wrong)
}

#[test]
fn supplied_quiz_plays_on_a_target_without_servos() -> Result {
    let bytes = fs::read("../../modules/bebes-animaux/quiz.mayoli")?;
    let quiz = Package::verify(&bytes)?;
    let Game::Quiz { settings, animals } = &quiz.manifest().game else {
        return Err(Error::Manifest.into());
    };
    assert_eq!(*settings, QuizConfig::v1_preset());
    let animal = |id| {
        animals
            .iter()
            .find(|entry| entry.id == id)
            .ok_or(Error::Manifest)
    };
    assert_eq!(animal(QUESTION_CAT.raw())?.answer, "chaton");
    assert_eq!(animal(QUESTION_HORSE.raw())?.synonyms, ["pouliche"]);
    for reply in &quiz.manifest().replies {
        if let Some(text) = reply_text(mayoli_core::ReplyId(reply.id)) {
            assert_eq!(text, reply.text);
        }
    }
    let wake = SpokenPrompt::Reply(WAKE_INVITATION);
    assert_ne!(
        quiz.playback(wake, Gesture::Head)?.next(),
        quiz.playback(wake, Gesture::Character)?.next()
    );
    assert_eq!(
        quiz.playback(
            SpokenPrompt::ScoreAndOfferReplay { score: 3, total: 5 },
            Gesture::Head
        )?
        .count(),
        2
    );
    let mut slot = connected_slot(
        "bebes-animaux",
        Limits {
            file: bytes.len(),
            storage: bytes.len(),
            fuel: 0,
        },
    )?;
    slot.install(ADULT, &bytes, |_, _| Ok(()))?;
    dispatch(&mut slot, Event::WakeGesture)?;
    propose(&mut slot, Verdict::AcceptPlay, &[Effect::StartGame])?;
    assert_eq!(slot.snapshot().current_question, Some(QUESTION_CAT));
    let confirmation = confirm_correct(QUESTION_CAT).ok_or(Error::Manifest)?;
    let spoken = propose(
        &mut slot,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 1 },
            Effect::HeadMotion(HeadMotion::Nod),
            Effect::Speak {
                reply: confirmation,
            },
            Effect::AdvanceQuestion,
        ],
    )?;
    assert_eq!(spoken.first(), Some(&SpokenPrompt::Reply(confirmation)));
    assert_eq!(slot.snapshot().score, 1);
    assert_eq!(slot.snapshot().current_question, Some(QUESTION_DOG));
    Ok(())
}

pub fn propose(
    slot: &mut Slot<'_>,
    verdict: Verdict,
    items: &[Effect],
) -> std::result::Result<Vec<SpokenPrompt>, Error> {
    let request = capture(slot)?;
    let mut effects = EffectBatch::new();
    for &item in items {
        effects.push(item).map_err(|_| Error::Resources)?;
    }
    dispatch(
        slot,
        Event::HostProposal(HostProposal {
            source: request.destination,
            listen_id: request.listen_id,
            attempt: request.attempt,
            verdict,
            effects,
        }),
    )
}

#[test]
fn an_adult_can_tune_the_quiz_only_between_games() -> Result {
    let bytes = std::fs::read("../../modules/bebes-animaux/quiz.mayoli")?;
    let mut slot = connected_slot(
        "bebes-animaux",
        Limits {
            file: 3_000_000,
            storage: 3_000_000,
            fuel: 0,
        },
    )?;
    let short = QuizConfig::try_from(Settings {
        questions: 2,
        difficulty: Difficulty::Hard,
        attempts: 1,
        hints: 0,
        points_after_hint: 0,
    })?;
    assert_eq!(slot.tune(short), Err(Error::Launch));
    slot.install(ADULT, &bytes, |_, _| Ok(()))?;
    slot.tune(short)?;
    assert_eq!(slot.tuning(), Some(short));
    dispatch(&mut slot, Event::WakeGesture)?;
    assert_eq!(slot.tune(QuizConfig::v1_preset()), Err(Error::Launch));
    propose(&mut slot, Verdict::AcceptPlay, &[Effect::StartGame])?;
    assert_eq!(slot.snapshot().total_questions, 2);
    assert_eq!(slot.snapshot().attempts_remaining, 1);
    Ok(())
}
