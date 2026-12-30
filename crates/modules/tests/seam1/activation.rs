use super::{
    ADULT, Result, dispatch, listen, manifest, settle, signed, slot, support::registry, voice::LAN,
};
use ed25519_dalek::{Signer, SigningKey};
use mayoli_core::{
    Action, Capability, CriticalIncident, DrawStrategy, Event, HOST_NOT_READY, ListeningIndicator,
    MicState, RequestAttempt, SpokenPrompt, StepNotice, TargetCapabilities,
};
use mayoli_modules::{Answer, Error, Limits, Slot, Target, pack};
use serde_json::json;

#[test]
fn incompatible_or_incomplete_transfer_keeps_the_active_game() -> Result {
    let a = signed(1, 1, 800)?;
    let b = signed(2, 1, 800)?;
    let other = signed(2, 2, 800)?;
    let big = signed(2, 1, 2000)?;
    let oversized = signed(2, 1, 3000)?;
    let mut incompatible = b.clone();
    let (signature, payload) = incompatible.split_at_mut(64);
    let field = br#""contract":1"#;
    let index = payload
        .windows(field.len())
        .position(|v| v == field)
        .ok_or(Error::Manifest)?;
    payload[index + field.len() - 1] = b'3';
    signature.copy_from_slice(&SigningKey::from_bytes(&[1; 32]).sign(payload).to_bytes());
    let mut slot = slot()?;
    slot.install(ADULT, &a, |_, _| Ok(()))?;
    let listening = listen(&mut slot)?;
    for (bytes, error) in [
        (&b[..b.len() - 1], Error::Signature),
        (&other[..], Error::Author),
        (&big[..], Error::Space),
        (&oversized[..], Error::Resources),
        (&incompatible[..], Error::Contract),
        (&a[..], Error::Version),
    ] {
        assert_eq!(
            slot.install(ADULT, bytes, |_, _| Err(Error::Launch)),
            Err(error)
        );
        assert_eq!(slot.active().ok_or(Error::Launch)?.bytes(), a);
        assert_eq!(slot.snapshot().active_listen_id, Some(listening));
    }
    let step = slot
        .answer(LAN, listening, RequestAttempt::Initial, Answer::Word(0))
        .ok_or(Error::Launch)?;
    settle(&mut slot, step)?;
    assert_eq!(slot.snapshot().games_completed, 1);
    Ok(())
}

#[test]
fn a_later_oversized_prompt_cannot_replace_a_playing_game() -> Result {
    let mut slot = slot()?;
    slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
    let listen_id = listen(&mut slot)?;
    let mut input = manifest();
    input["version"] = json!(2);
    input["rules"] = json!("é".repeat(4000));
    input["replies"]
        .as_array_mut()
        .ok_or(Error::Manifest)?
        .push(json!({"id": 31, "text": "a".repeat(6990)}));
    input["game"]["dialogue"]["turns"] = json!([
        {"prompt": 30, "next": [1]},
        {"prompt": 30, "next": [null]}
    ]);
    let key = SigningKey::from_bytes(&[1; 32]);
    let mut bytes = pack(&key, &input.to_string(), |_| Ok(vec![1]))?;
    let (signature, payload) = bytes.split_at_mut(64);
    let field = br#""prompt":30"#;
    let pos = payload
        .windows(field.len())
        .rposition(|v| v == field)
        .ok_or(Error::Manifest)?;
    payload[pos + field.len() - 1] = b'1';
    signature.copy_from_slice(&key.sign(payload).to_bytes());
    assert_eq!(
        slot.install(ADULT, bytes, |_, _| Err(Error::Launch)),
        Err(Error::Resources)
    );
    assert_eq!(slot.snapshot().active_listen_id, Some(listen_id));
    Ok(())
}

#[test]
fn failed_shutdown_must_finish_before_switching() -> Result {
    let a = signed(1, 1, 800)?;
    let b = signed(2, 1, 800)?;
    let mut slot = slot()?;
    slot.install(ADULT, &a, |_, _| Ok(()))?;
    let id = listen(&mut slot)?;
    assert_eq!(
        slot.install(ADULT, &b, |_, action| {
            assert!(!matches!(action, Action::SetIndicator { .. }));
            if matches!(action, Action::CloseMic { .. }) {
                Err(Error::Shutdown)
            } else {
                Ok(())
            }
        }),
        Err(Error::Shutdown)
    );
    assert!(slot.handle(Event::WakeGesture).is_none());
    assert_eq!(slot.snapshot().mic, MicState::Open);
    assert_eq!(slot.snapshot().indicator, ListeningIndicator::Attentive);
    assert!(
        slot.answer(LAN, id, RequestAttempt::Initial, Answer::Stop)
            .is_none()
    );
    let mut closed = false;
    slot.install(ADULT, &b, |_, action| {
        if let Action::CloseMic { listen_id } = action {
            closed = listen_id == Some(id);
        }
        if matches!(action, Action::Speak { .. } | Action::SetIndicator { .. }) {
            assert!(closed);
        }
        Ok(())
    })?;
    assert!(closed);
    Ok(())
}

#[test]
fn removal_drains_a_close_already_requested_by_capture() -> Result {
    let mut slot = slot()?;
    slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
    let id = listen(&mut slot)?;
    let capture = slot
        .handle(Event::SpeechCaptured { listen_id: id })
        .ok_or(Error::Launch)?;
    assert_eq!(capture.actions.len(), 1);
    let close = Action::CloseMic {
        listen_id: Some(id),
    };
    assert_eq!(capture.actions.get(0), Some(&close));
    assert_eq!(slot.snapshot().mic, MicState::Open);
    assert!(
        slot.answer(LAN, id, RequestAttempt::Initial, Answer::Stop)
            .is_none()
    );
    let mut actions = Vec::new();
    assert_eq!(
        slot.remove(ADULT, |_, action| {
            actions.push(action);
            if action == close {
                Err(Error::Shutdown)
            } else {
                Ok(())
            }
        }),
        Err(Error::Shutdown)
    );
    assert_eq!(actions.first(), Some(&close));
    assert!(actions.contains(&Action::StopSending));
    assert!(actions.contains(&Action::ClearExchange {
        listen_id: Some(id)
    }));
    assert!(slot.active().is_some());
    actions.clear();
    slot.remove(ADULT, |_, action| {
        actions.push(action);
        Ok(())
    })?;
    assert!(
        matches!(actions.as_slice(), [first, Action::SetIndicator {indicator: ListeningIndicator::MicOff, ..}] if first == &close)
    );
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert!(slot.active().is_none());
    Ok(())
}

#[test]
fn failed_launch_cleanup_blocks_use_until_the_candidate_stops() -> Result {
    for first_install in [true, false] {
        let mut slot = slot()?;
        if !first_install {
            slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
        }
        let result = slot.install(ADULT, signed(2, 1, 800)?, |_, action| match action {
            Action::SetIndicator { .. } if first_install => Err(Error::Launch),
            Action::Speak { .. } => Err(Error::Launch),
            Action::StopSpeech => Err(Error::Shutdown),
            _ => Ok(()),
        });
        assert_eq!(result, Err(Error::Shutdown));
        assert_eq!(slot.active().is_none(), first_install);
        assert!(slot.handle(Event::WakeGesture).is_none());
        let mut stopped = false;
        slot.stop(|package, action| {
            assert_eq!(package.manifest().version, 2);
            assert_eq!(action, Action::StopSpeech);
            stopped = true;
            Ok(())
        })?;
        assert!(stopped);
        if first_install {
            assert_eq!(
                slot.snapshot().incident,
                Some(CriticalIncident::ListeningIndicator)
            );
            assert!(!slot.access().allows(LAN));
            assert_eq!(
                slot.install(ADULT, signed(2, 1, 800)?, |_, _| Ok(())),
                Err(Error::Launch)
            );
            dispatch(&mut slot, Event::ProtectionRestored)?;
            slot.install(ADULT, signed(2, 1, 800)?, |_, _| Ok(()))?;
            assert_eq!(
                dispatch(&mut slot, Event::WakeGesture)?,
                [SpokenPrompt::Reply(HOST_NOT_READY)]
            );
            assert_eq!(slot.snapshot().mic, MicState::Off);
        } else {
            listen(&mut slot)?;
        }
    }
    Ok(())
}

#[test]
fn protection_and_voice_are_mandatory_even_with_a_fallback() {
    let desktop = TargetCapabilities::desktop();
    for (target, missing) in [
        (
            TargetCapabilities {
                voice_input: false,
                ..desktop
            },
            Capability::VoiceInput,
        ),
        (
            TargetCapabilities {
                voice_output: false,
                ..desktop
            },
            Capability::VoiceOutput,
        ),
        (
            TargetCapabilities {
                listening_indicator: false,
                ..desktop
            },
            Capability::ListeningIndicator,
        ),
    ] {
        let result = Slot::new(
            "echo",
            target,
            DrawStrategy::CatalogOrder,
            Limits {
                file: 8192,
                storage: 8192,
                fuel: 0,
            },
            registry(Target::Desktop),
        );
        assert_eq!(result.err(), Some(Error::Missing(missing)));
    }
}

#[test]
fn target_checks_game_identity_and_declared_servo_requirement() -> Result {
    let key = SigningKey::from_bytes(&[1; 32]);
    let mut input = manifest();
    input["capabilities"]["head_motion"] = json!("required");
    let mut slot = slot()?;
    let required = pack(&key, &input.to_string(), |_| Ok(vec![12; 800]))?;
    assert_eq!(
        slot.install(ADULT, required, |_, _| Ok(())),
        Err(Error::Missing(Capability::HeadMotion))
    );
    input["id"] = json!("another-game");
    let other = pack(&key, &input.to_string(), |_| Ok(vec![12; 800]))?;
    assert_eq!(
        slot.install(ADULT, other, |_, _| Ok(())),
        Err(Error::Identity)
    );
    assert!(slot.active().is_none());
    Ok(())
}

#[test]
fn first_playback_failure_rolls_back_and_stale_events_cannot_reopen_the_mic() -> Result {
    let a = signed(1, 1, 800)?;
    let b = signed(2, 1, 800)?;
    let mut slot = slot()?;
    slot.install(ADULT, &a, |_, _| Ok(()))?;
    let completed = listen(&mut slot)?;
    let finish = slot
        .answer(LAN, completed, RequestAttempt::Initial, Answer::Word(0))
        .ok_or(Error::Launch)?;
    settle(&mut slot, finish)?;
    let resting = slot.snapshot();
    assert_eq!(resting.games_completed, 1);
    let first = listen(&mut slot)?;
    let mut closed = false;
    let mut cleared = false;
    let mut failed_speech = None;
    let result = slot.install(ADULT, &b, |package, action| {
        match action {
            Action::CloseMic { listen_id } => closed = listen_id == Some(first),
            Action::ClearExchange { listen_id } => cleared = listen_id == Some(first),
            Action::Speak { action_id, .. } => {
                assert!(closed && cleared);
                assert_eq!(package.manifest().version, 2);
                failed_speech = Some(action_id);
                return Err(Error::Launch);
            }
            _ => {}
        }
        Ok(())
    });
    assert_eq!(result, Err(Error::Launch));
    assert_eq!(slot.active().ok_or(Error::Launch)?.bytes(), a);
    assert_eq!(slot.snapshot(), resting);
    let wake = slot.handle(Event::WakeGesture).ok_or(Error::Launch)?;
    let action_id = wake
        .actions
        .iter()
        .find_map(|action| match action {
            Action::Speak { action_id, .. } => Some(*action_id),
            _ => None,
        })
        .ok_or(Error::Launch)?;
    assert!(action_id > failed_speech.ok_or(Error::Launch)?);
    settle(&mut slot, wake)?;
    let second = slot.snapshot().active_listen_id.ok_or(Error::Launch)?;
    assert_ne!(first, second);
    slot.install(ADULT, &b, |_, _| Ok(()))?;
    assert_eq!(slot.snapshot().games_completed, 0);
    let third = listen(&mut slot)?;
    let stale = slot
        .handle(Event::SpeechCaptured { listen_id: second })
        .ok_or(Error::Launch)?;
    assert_eq!(stale.notice, Some(StepNotice::IgnoredStaleListenId(second)));
    assert_eq!(slot.snapshot().active_listen_id, Some(third));
    let mut stopped = false;
    slot.remove(ADULT, |_, action| {
        stopped |= matches!(action, Action::CloseMic { listen_id: Some(id) } if id == third);
        Ok(())
    })?;
    assert!(stopped);
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert!(slot.handle(Event::WakeGesture).is_none());
    assert_eq!(
        slot.install(ADULT, signed(3, 2, 800)?, |_, _| Ok(())),
        Err(Error::Author)
    );
    Ok(())
}
