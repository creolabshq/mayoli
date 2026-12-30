use super::{
    ADULT, Result, dispatch, listen, manifest,
    quiz::{propose, quiz_source},
    settle, signed, slot,
    support::{computing, connect, connected_slot, mayoli_key, registry},
    voice::LAN,
};
use ed25519_dalek::{Signer, SigningKey};
use mayoli_core::{
    Action, Capability, DrawStrategy, Effect, Event, LinkFailure, MicState, PhaseKind,
    RequestAttempt, SpokenPrompt, TargetCapabilities, Verdict,
};
use mayoli_modules::{
    Answer, Block, Compatible, Error, Limits, MAX_NOTICES_BYTES, Package, Registry, Slot, Target,
    pack, sign_notices,
};
use serde_json::{Value, json};

const LIMITS: Limits = Limits {
    file: 3_000_000,
    storage: 6_000_000,
    fuel: 0,
};

fn hex(bytes: &[u8]) -> std::result::Result<String, Error> {
    Ok(Package::verify(bytes)?
        .fingerprint()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn notices(revision: u32, recalls: &[&[u8]], others: Value) -> Result<Vec<u8>> {
    let recalls: Vec<_> = recalls
        .iter()
        .map(|file| Ok(json!({"fingerprint": hex(file)?, "reason": "Consigne dangereuse"})))
        .collect::<std::result::Result<_, Error>>()?;
    let list = json!({"revision": revision, "recalls": recalls, "incompatibilities": others});
    Ok(sign_notices(&mayoli_key(), &list.to_string())?)
}

fn incompatible(file: &[u8], target: &str, compatible: Option<&[u8]>) -> Result<Value> {
    let compatible = compatible
        .map(|file| {
            let version = Package::verify(file)?.manifest().version;
            Ok::<_, Error>(json!({"version": version, "fingerprint": hex(file)?}))
        })
        .transpose()?;
    Ok(json!({
        "fingerprint": hex(file)?, "target": target,
        "reason": "Le son se coupe", "compatible": compatible
    }))
}

fn known(list: &[u8]) -> Result<Registry> {
    Ok(registry(Target::Desktop).apply(list)?)
}

fn restart(file: &[u8], list: &[u8]) -> Result<Slot<'static>> {
    let mut slot = Slot::restore(
        file.to_vec(),
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
        LIMITS,
        known(list)?,
    )?;
    connect(&mut slot)?;
    Ok(slot)
}

fn skip_every_question(slot: &mut Slot<'_>) -> Result<Vec<SpokenPrompt>> {
    let mut spoken = Vec::new();
    while slot.snapshot().phase == PhaseKind::InQuestion {
        let question = slot.snapshot().current_question.ok_or(Error::Launch)?;
        let reply = mayoli_core::reveal_skipped(question).ok_or(Error::Launch)?;
        spoken = propose(
            slot,
            Verdict::Command(mayoli_core::Command::Skip),
            &[Effect::Speak { reply }, Effect::AdvanceQuestion],
        )?;
    }
    Ok(spoken)
}

#[test]
fn a_recall_stops_the_game_and_survives_an_offline_restart() -> Result {
    let safe = signed(1, 1, 800)?;
    let dangerous = signed(2, 1, 800)?;
    let fixed = signed(3, 1, 800)?;
    let mut slot = slot()?;
    slot.install(ADULT, &dangerous, |_, _| Ok(()))?;
    let listening = listen(&mut slot)?;
    let list = notices(1, &[&dangerous], json!([]))?;

    let mut performed = Vec::new();
    slot.enforce(&known(&list)?, |_, action| {
        performed.push(action);
        Ok(())
    })?;
    assert_eq!(
        performed.first(),
        Some(&Action::CloseMic {
            listen_id: Some(listening)
        })
    );
    assert!(performed.contains(&Action::ClearExchange {
        listen_id: Some(listening)
    }));
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert_eq!(slot.snapshot().phase, PhaseKind::Resting);

    let mut restarted = restart(&dangerous, &list)?;
    for slot in [&mut slot, &mut restarted] {
        assert_eq!(slot.active().ok_or(Error::Launch)?.bytes(), dangerous);
        assert_eq!(
            slot.block(),
            Some(Block::Recalled {
                reason: "Consigne dangereuse"
            })
        );
        assert!(slot.handle(Event::Ready).is_none());
        assert!(slot.handle(Event::WakeGesture).is_none());
        assert_eq!(
            slot.install(ADULT, dangerous.clone(), |_, _| Ok(())),
            Err(Error::Recalled)
        );
        assert_eq!(slot.snapshot().mic, MicState::Off);
    }

    restarted.install(ADULT, safe.clone(), |_, _| Ok(()))?;
    assert_eq!(restarted.block(), None);
    listen(&mut restarted)?;
    assert_eq!(
        restarted.install(ADULT, dangerous.clone(), |_, _| Err(Error::Launch)),
        Err(Error::Recalled)
    );
    restarted.install(ADULT, fixed, |_, _| Ok(()))?;
    assert_eq!(
        restarted.install(ADULT, safe, |_, _| Ok(())),
        Err(Error::Version)
    );
    listen(&mut restarted)?;
    Ok(())
}

#[test]
fn a_bundled_official_game_is_recalled_like_any_other_file() -> Result {
    let bundled = std::fs::read("../../modules/bebes-animaux/quiz.mayoli")?;
    let mut slot = restart(&bundled, &notices(1, &[], json!([]))?)?;
    dispatch(&mut slot, Event::Ready)?;
    dispatch(&mut slot, Event::WakeGesture)?;
    assert_eq!(slot.snapshot().mic, MicState::Open);
    let list = notices(2, &[&bundled], json!([]))?;
    slot.enforce(&known(&list)?, |_, _| Ok(()))?;
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert!(slot.handle(Event::WakeGesture).is_none());
    assert!(
        restart(&bundled, &list)?
            .handle(Event::WakeGesture)
            .is_none()
    );
    Ok(())
}

#[test]
fn a_failed_recall_shutdown_is_retried_until_the_sound_stops() -> Result {
    let game = signed(1, 1, 800)?;
    let mut slot = slot()?;
    slot.install(ADULT, &game, |_, _| Ok(()))?;
    let speaking = slot.handle(Event::WakeGesture).ok_or(Error::Launch)?;
    assert!(
        speaking
            .actions
            .iter()
            .any(|action| matches!(action, Action::Speak { .. }))
    );
    let recall = known(&notices(1, &[&game], json!([]))?)?;
    for (works, expected) in [(false, Err(Error::Shutdown)), (true, Ok(()))] {
        let mut attempts = 0;
        let result = slot.enforce(&recall, |_, action| {
            attempts += usize::from(action == Action::StopSpeech);
            if works || action != Action::StopSpeech {
                Ok(())
            } else {
                Err(Error::Shutdown)
            }
        });
        assert_eq!((result, attempts), (expected, 1));
        assert!(slot.handle(Event::WakeGesture).is_none());
    }
    Ok(())
}

#[test]
fn a_recall_during_capture_still_waits_for_the_microphone_to_close() -> Result {
    let game = signed(1, 1, 800)?;
    let mut slot = slot()?;
    slot.install(ADULT, &game, |_, _| Ok(()))?;
    let listen_id = listen(&mut slot)?;
    assert!(slot.handle(Event::SpeechCaptured { listen_id }).is_some());
    let recall = known(&notices(1, &[&game], json!([]))?)?;
    let unplugged = slot.enforce(&recall, |_, action| match action {
        Action::CloseMic { .. } => Err(Error::Shutdown),
        _ => Ok(()),
    });
    assert_eq!(unplugged, Err(Error::Shutdown));
    assert_eq!(slot.snapshot().mic, MicState::Open);
    slot.enforce(&recall, |_, action| {
        assert!(!matches!(action, Action::RequestHostTurn(_)));
        Ok(())
    })?;
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert!(slot.mic_closed(listen_id).is_none());
    assert!(slot.handle(Event::WakeGesture).is_none());
    Ok(())
}

#[test]
fn an_incompatibility_lets_the_game_finish_then_blocks_only_its_target() -> Result {
    let older = signed(1, 1, 800)?;
    let broken = signed(2, 1, 800)?;
    let list = notices(
        1,
        &[],
        json!([incompatible(&broken, "desktop", Some(&older))?]),
    )?;
    let mut slot = slot()?;
    slot.install(ADULT, &broken, |_, _| Ok(()))?;
    let listening = listen(&mut slot)?;
    slot.enforce(&known(&list)?, |_, _| Err(Error::Shutdown))?;
    assert_eq!(slot.snapshot().active_listen_id, Some(listening));
    let finish = slot
        .answer(LAN, listening, RequestAttempt::Initial, Answer::Word(0))
        .ok_or(Error::Launch)?;
    settle(&mut slot, finish)?;
    assert_eq!(slot.snapshot().games_completed, 1);

    let mut restarted = restart(&broken, &list)?;
    let compatible = Compatible {
        version: 1,
        fingerprint: Package::verify(&older)?.fingerprint(),
    };
    for slot in [&mut slot, &mut restarted] {
        assert!(slot.handle(Event::WakeGesture).is_none());
        assert_eq!(
            slot.block(),
            Some(Block::Incompatible {
                reason: "Le son se coupe",
                compatible: Some(&compatible)
            })
        );
        assert_eq!(
            slot.install(ADULT, broken.clone(), |_, _| Ok(())),
            Err(Error::Incompatible)
        );
    }
    restarted.install(ADULT, older, |_, _| Ok(()))?;
    listen(&mut restarted)?;

    let robot = registry(Target::K151).apply(&list)?;
    assert_eq!(robot.block(&Package::verify(&broken)?.fingerprint()), None);
    Ok(())
}

fn quiz_slot(bytes: &[u8]) -> Result<Slot<'_>> {
    let mut slot = connected_slot("bebes-animaux", LIMITS)?;
    slot.install(ADULT, bytes, |_, _| Ok(()))?;
    Ok(slot)
}

#[test]
fn an_incompatible_quiz_finishes_its_round_without_offering_another() -> Result {
    let bytes = std::fs::read("../../modules/bebes-animaux/quiz.mayoli")?;
    let list = notices(1, &[], json!([incompatible(&bytes, "desktop", None)?]))?;
    for blocked in [false, true] {
        let mut slot = quiz_slot(&bytes)?;
        dispatch(&mut slot, Event::WakeGesture)?;
        propose(&mut slot, Verdict::AcceptPlay, &[Effect::StartGame])?;
        if blocked {
            slot.enforce(&known(&list)?, |_, _| Err(Error::Shutdown))?;
        }
        assert!(matches!(
            skip_every_question(&mut slot)?.last(),
            Some(SpokenPrompt::ScoreAndOfferReplay { .. })
        ));
        assert_eq!(slot.snapshot().games_completed, 1);
        let (phase, mic) = if blocked {
            (PhaseKind::Resting, MicState::Off)
        } else {
            (PhaseKind::OfferReplay, MicState::Open)
        };
        assert_eq!((slot.snapshot().phase, slot.snapshot().mic), (phase, mic));
        slot.enforce(&known(&list)?, |_, _| Ok(()))?;
        assert_eq!(slot.snapshot().phase, PhaseKind::Resting);
        assert_eq!(slot.snapshot().mic, MicState::Off);
        assert!(slot.handle(Event::WakeGesture).is_none());
    }
    Ok(())
}

#[test]
fn an_incompatible_quiz_drops_the_offer_that_no_one_accepted() -> Result {
    let bytes = std::fs::read("../../modules/bebes-animaux/quiz.mayoli")?;
    let list = known(&notices(
        1,
        &[],
        json!([incompatible(&bytes, "desktop", None)?]),
    )?)?;

    let mut listening = quiz_slot(&bytes)?;
    dispatch(&mut listening, Event::WakeGesture)?;
    assert_eq!(listening.snapshot().mic, MicState::Open);
    assert_eq!(
        listening.enforce(&list, |_, _| Err(Error::Shutdown)),
        Err(Error::Shutdown)
    );
    listening.enforce(&list, |_, _| Ok(()))?;

    let mut waiting = quiz_slot(&bytes)?;
    dispatch(&mut waiting, Event::WakeGesture)?;
    dispatch(
        &mut waiting,
        Event::LinkLost {
            link: LAN,
            cause: LinkFailure::Disconnected,
        },
    )?;
    waiting.enforce(&list, |_, _| Ok(()))?;
    dispatch(&mut waiting, Event::HostReady(LAN))?;

    let mut speaking = quiz_slot(&bytes)?;
    let offer = speaking.handle(Event::WakeGesture).ok_or(Error::Launch)?;
    speaking.enforce(&list, |_, _| Err(Error::Shutdown))?;
    settle(&mut speaking, offer)?;

    for slot in [&mut listening, &mut waiting, &mut speaking] {
        assert_eq!(slot.snapshot().phase, PhaseKind::Resting);
        assert_eq!(slot.snapshot().mic, MicState::Off);
        assert!(slot.active_core().is_some());
        assert!(slot.handle(Event::WakeGesture).is_none());
    }
    Ok(())
}

#[test]
fn a_restored_game_keeps_its_settings_and_author_binding() -> Result {
    let empty = notices(1, &[], json!([]))?;
    let mut source = quiz_source()?;
    source["game"]["quiz"]["settings"]["questions"] = json!(3);
    let quiz = pack(
        &SigningKey::from_bytes(&[1; 32]),
        &source.to_string(),
        |_| Ok(vec![1]),
    )?;
    let mut slot = restart(&quiz, &empty)?;
    dispatch(&mut slot, Event::WakeGesture)?;
    propose(&mut slot, Verdict::AcceptPlay, &[Effect::StartGame])?;
    assert_eq!(slot.snapshot().total_questions, 3);

    let mut slot = restart(&signed(1, 1, 800)?, &empty)?;
    assert_eq!(
        slot.install(ADULT, signed(2, 2, 800)?, |_, _| Ok(())),
        Err(Error::Author)
    );
    let calculation = computing(&manifest(), include_str!("../../examples/tour.wat"))?;
    let mut servo = manifest();
    servo["capabilities"]["head_motion"] = json!("required");
    let servo = pack(&mayoli_key(), &servo.to_string(), |_| Ok(vec![1]))?;
    let oversized = signed(1, 1, 120_000)?;
    assert!(oversized.len() < LIMITS.file);
    let restore = |file: &[u8], limits| {
        Slot::restore(
            file.to_vec(),
            TargetCapabilities::desktop(),
            DrawStrategy::CatalogOrder,
            limits,
            registry(Target::Desktop),
        )
        .err()
    };
    assert_eq!(restore(&calculation, LIMITS), Some(Error::Resources));
    assert_eq!(
        restore(&servo, LIMITS),
        Some(Error::Missing(Capability::HeadMotion))
    );
    assert_eq!(restore(&oversized, LIMITS), None);
    let small = Limits {
        file: oversized.len() - 1,
        ..LIMITS
    };
    assert_eq!(restore(&oversized, small), Some(Error::Resources));
    Ok(())
}

#[test]
fn a_withdrawn_game_stays_playable_and_installable() -> Result {
    let withdrawn = signed(1, 1, 800)?;
    let other = signed(1, 2, 800)?;
    let list = notices(1, &[&other], json!([]))?;
    let mut slot = restart(&withdrawn, &list)?;
    assert_eq!(slot.block(), None);
    listen(&mut slot)?;
    slot.remove(ADULT, |_, _| Ok(()))?;
    slot.install(ADULT, withdrawn, |_, _| Ok(()))?;
    listen(&mut slot)?;
    Ok(())
}

#[test]
fn one_registry_protects_every_present_and_future_slot() -> Result {
    let game = signed(1, 1, 800)?;
    let recall = known(&notices(2, &[&game], json!([]))?)?;
    let mut slot = slot()?;
    slot.install(ADULT, &game, |_, _| Ok(()))?;
    listen(&mut slot)?;
    for list in [&recall, &registry(Target::Desktop), &recall] {
        slot.enforce(list, |_, _| Ok(()))?;
        assert!(slot.block().is_some());
        assert_eq!(slot.snapshot().mic, MicState::Off);
    }
    let mut later = Slot::new(
        "echo",
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
        LIMITS,
        recall.clone(),
    )?;
    connect(&mut later)?;
    assert_eq!(
        later.install(ADULT, &game, |_, _| Ok(())),
        Err(Error::Recalled)
    );
    Ok(())
}

#[test]
fn an_untrusted_stale_or_shrinking_list_is_refused() -> Result {
    let game = signed(1, 1, 800)?;
    let recalled = signed(2, 1, 800)?;
    let fingerprint = |file: &[u8]| Ok::<_, Error>(Package::verify(file)?.fingerprint());
    let registry = known(&notices(4, &[&recalled], json!([]))?)?;
    let recall = json!([
        {"fingerprint": hex(&game)?, "reason": "Danger"},
        {"fingerprint": hex(&recalled)?, "reason": "Danger"}
    ]);
    let list = json!({"revision": 5, "recalls": recall, "incompatibilities": []}).to_string();
    let valid = sign_notices(&mayoli_key(), &list)?;
    let mut damaged = valid.clone();
    damaged[80] ^= 1;
    for (bytes, error) in [
        (
            sign_notices(&SigningKey::from_bytes(&[1; 32]), &list)?,
            Error::Signature,
        ),
        (damaged, Error::Signature),
        (valid[..valid.len() - 1].to_vec(), Error::Signature),
        (valid[..40].to_vec(), Error::Format),
        (game.clone(), Error::Signature),
        (signed(1, 9, 800)?, Error::Format),
        (vec![0; MAX_NOTICES_BYTES + 1], Error::Resources),
        (notices(3, &[&game, &recalled], json!([]))?, Error::Version),
        (notices(4, &[&game, &recalled], json!([]))?, Error::Version),
        (notices(5, &[&game], json!([]))?, Error::Notices),
    ] {
        assert_eq!(registry.apply(&bytes).err(), Some(error));
    }
    for _ in 0..2 {
        let next = registry.apply(&valid)?;
        assert_eq!(next.revision(), 5);
        assert!(next.block(&fingerprint(&game)?).is_some());
        assert_eq!(registry.revision(), 4);
    }
    Ok(())
}

#[test]
fn a_list_must_be_coherent_and_may_name_targets_added_later() -> Result {
    let game = signed(1, 1, 800)?;
    let next = signed(2, 1, 800)?;
    let sign = |list: Value| sign_notices(&mayoli_key(), &list.to_string());
    let entry = |target, compatible| incompatible(&game, target, compatible);
    let recall = |fingerprint: &str| json!({"fingerprint": fingerprint, "reason": "Danger"});
    let mut unversioned = entry("k151", Some(&next))?;
    unversioned["compatible"]["version"] = json!(0);
    for list in [
        json!({"revision": 0, "recalls": [], "incompatibilities": []}),
        json!({"revision": 1, "recalls": []}),
        json!({"revision": 1, "recalls": [{"fingerprint": hex(&game)?, "reason": " "}], "incompatibilities": []}),
        json!({"revision": 1, "recalls": [recall(&"+a".repeat(32))], "incompatibilities": []}),
        json!({"revision": 1, "recalls": [recall(&"é".repeat(32))], "incompatibilities": []}),
        json!({"revision": 1, "recalls": [recall("ab")], "incompatibilities": []}),
        json!({"revision": 1, "recalls": [], "incompatibilities": [entry("k-151", None)?]}),
        json!({"revision": 1, "recalls": [], "incompatibilities": [entry("k151", Some(&game))?]}),
        json!({"revision": 1, "recalls": [], "incompatibilities": [unversioned]}),
        json!({"revision": 1, "recalls": [recall(&hex(&next)?)], "incompatibilities": [entry("k151", Some(&next))?]}),
    ] {
        assert_eq!(sign(list.clone()), Err(Error::Notices), "{list}");
    }
    let danger = signed(3, 1, 800)?;
    let mut future = sign(json!({
        "revision": 1, "recalls": [recall(&hex(&danger)?)],
        "incompatibilities": [
            entry("k151", Some(&next))?,
            incompatible(&next, "desktop", None)?
        ]
    }))?;
    for (name, unknown) in [
        (b"k151".as_slice(), b"k999".as_slice()),
        (b"desktop", b"tablets"),
    ] {
        let start = future
            .windows(name.len())
            .position(|bytes| bytes == name)
            .ok_or(Error::Notices)?;
        future[start..start + name.len()].copy_from_slice(unknown);
    }
    let (signature, content) = future.split_at_mut(64);
    signature.copy_from_slice(&mayoli_key().sign(content).to_bytes());
    let registry = known(&future)?;
    assert!(
        registry
            .block(&Package::verify(&danger)?.fingerprint())
            .is_some()
    );
    assert_eq!(registry.block(&Package::verify(&game)?.fingerprint()), None);
    Ok(())
}
