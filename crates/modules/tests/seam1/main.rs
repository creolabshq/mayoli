mod activation;
#[cfg(feature = "cli")]
mod proof;
mod quiz;

use ed25519_dalek::SigningKey;
use mayoli_core::{Action, Event, MicState, ReplyId, SpokenPrompt, StepOutput, TargetCapabilities};
use mayoli_modules::{Error, Gesture, Package, Slot, pack};
use serde_json::{Value, json};

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn manifest() -> Value {
    json!({
        "contract": 1, "id": "echo", "version": 1, "title": "Écho", "author": "Camille",
        "changes": "Premier essai", "minimum_age": 5, "language": "fr", "reading_required": false,
        "hardware": "Micro, haut-parleur, repère d’écoute et hôte local",
        "rules": "Répète le mot.",
        "capabilities": {"voice_input":"required", "voice_output":"required",
            "listening_indicator":"required", "head_motion":"voice"},
        "game": {"dialogue": {"words":["bonjour"], "turns":[{"prompt":16, "next":[null]}]}},
        "replies": [{"id":1,"text":"Touche-moi pour jouer."},{"id":4,"text":"Réessaie."}, {"id":16,"text":"Bonjour !"}]
    })
}

#[test]
fn offline_import_authenticates_metadata_and_sound() -> Result {
    let key = SigningKey::from_bytes(&[1; 32]);
    let bytes = pack(&key, &manifest().to_string(), |_| Ok(vec![12; 800]))?;
    let package = Package::verify(&bytes)?;
    assert_eq!(package.author_key(), key.verifying_key().to_bytes());
    assert_eq!(package.manifest().title, "Écho");
    assert_eq!(package.clip(ReplyId(16)), Some([12; 800].as_slice()));
    assert_eq!(package.clip(ReplyId(99)), None);
    package.check_target(TargetCapabilities::desktop())?;
    for index in [0, 75, 120, bytes.len() - 1] {
        let mut damaged = bytes.clone();
        damaged[index] ^= 1;
        assert!(matches!(Package::verify(&damaged), Err(Error::Signature)));
    }
    assert!(Package::verify(&bytes[..bytes.len() - 1]).is_err());
    Ok(())
}

#[test]
fn invalid_capabilities_replies_and_transitions_cannot_be_packed() -> Result {
    let key = SigningKey::from_bytes(&[1; 32]);
    for (path, value, error) in [
        ("/id", json!("../echo"), Error::Identity),
        (
            "/capabilities/head_motion",
            json!("network"),
            Error::Manifest,
        ),
        (
            "/capabilities/listening_indicator",
            json!("optional"),
            Error::Manifest,
        ),
        ("/game/dialogue/turns/0/prompt", json!(42), Error::Reply(42)),
        ("/game/dialogue/turns/0/next", json!([1]), Error::Manifest),
        ("/replies/2/id", json!(4), Error::Reply(4)),
    ] {
        let mut input = manifest();
        *input.pointer_mut(path).ok_or(Error::Manifest)? = value;
        assert_eq!(
            pack(&key, &input.to_string(), |_| Ok(vec![42])),
            Err(error),
            "{path}"
        );
    }
    Ok(())
}

fn dispatch(slot: &mut Slot<'_>, event: Event) -> std::result::Result<Vec<SpokenPrompt>, Error> {
    let step = slot.handle(event).ok_or(Error::Launch)?;
    settle(slot, step)
}

fn settle(slot: &mut Slot<'_>, step: StepOutput) -> std::result::Result<Vec<SpokenPrompt>, Error> {
    assert!(step.notice.is_none());
    let mut spoken = Vec::new();
    for &action in &step.actions {
        let id = match action {
            Action::Speak { action_id, prompt } => {
                assert_eq!(slot.snapshot().mic, MicState::Off);
                assert!(
                    slot.active()
                        .ok_or(Error::Launch)?
                        .playback(prompt, Gesture::Character)?
                        .all(|samples| !samples.is_empty())
                );
                spoken.push(prompt);
                action_id
            }
            Action::HeadMotion { .. } => return Err(Error::Launch),
            Action::CloseMic {
                listen_id: Some(id),
            } => {
                assert_eq!(slot.snapshot().mic, MicState::Open);
                let after = slot.mic_closed(id).ok_or(Error::Shutdown)?;
                spoken.extend(settle(slot, after)?);
                continue;
            }
            Action::SetIndicator { action_id, .. } | Action::OpenMic { action_id, .. } => action_id,
            _ => continue,
        };
        spoken.extend(dispatch(slot, Event::ActionCompleted { action_id: id })?);
    }
    Ok(spoken)
}
