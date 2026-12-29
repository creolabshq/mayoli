use mayoli_core::{
    DrawStrategy, Effect, EffectBatch, Event, HeadMotion, HostProposal, QUESTION_CAT, QUESTION_DOG,
    QuizConfig, RequestAttempt, SpokenPrompt, TargetCapabilities, Verdict, WAKE_INVITATION,
    confirm_correct, reply_text,
};
use mayoli_modules::{Error, Game, Gesture, Limits, Package, Slot};
use std::fs;

use super::{Result, dispatch};

#[test]
fn supplied_quiz_plays_on_a_target_without_servos() -> Result {
    let bytes = fs::read("../../modules/bebes-animaux/quiz.mayoli")?;
    let quiz = Package::verify(&bytes)?;
    let Game::Quiz { settings, animals } = &quiz.manifest().game else {
        return Err(Error::Manifest.into());
    };
    assert_eq!(*settings, QuizConfig::v1_preset());
    assert_eq!(animals[0].answer, "chaton");
    assert_eq!(animals[3].synonyms, ["pouliche"]);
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
    let mut slot = Slot::new(
        "bebes-animaux",
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
        Limits {
            file: bytes.len(),
            storage: bytes.len(),
        },
    )?;
    slot.install(&bytes, |_, _| Ok(()))?;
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

fn propose(
    slot: &mut Slot<'_>,
    verdict: Verdict,
    items: &[Effect],
) -> std::result::Result<Vec<SpokenPrompt>, Error> {
    let listen_id = slot.snapshot().active_listen_id.ok_or(Error::Launch)?;
    dispatch(slot, Event::SpeechCaptured { listen_id })?;
    let mut effects = EffectBatch::new();
    for &item in items {
        effects.push(item).map_err(|_| Error::Resources)?;
    }
    dispatch(
        slot,
        Event::HostProposal(HostProposal {
            listen_id,
            attempt: RequestAttempt::Initial,
            verdict,
            effects,
        }),
    )
}
