mod activation;
mod compute;
mod continuity;
#[cfg(feature = "cli")]
mod proof;
mod quiz;
mod recalls;
mod shelf;
#[path = "../support/mod.rs"]
pub mod support;
#[path = "../../../core/tests/support/voice.rs"]
mod voice;

use ed25519_dalek::SigningKey;
use mayoli_core::{Event, ReplyId, TargetCapabilities};
use mayoli_modules::{Error, Limits, Package, Slot, pack};
use serde_json::{Value, json};
use support::{ADULT, connected_slot, dispatch, settle};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn slot<'a>() -> std::result::Result<Slot<'a>, Error> {
    connected_slot(
        "echo",
        Limits {
            file: 30_000,
            storage: 30_000,
            fuel: 10_000,
        },
    )
}

fn signed(version: u32, key: u8, samples: usize) -> std::result::Result<Vec<u8>, Error> {
    let mut input = manifest();
    input["version"] = json!(version);
    pack(
        &SigningKey::from_bytes(&[key; 32]),
        &input.to_string(),
        |_| Ok(vec![20; samples]),
    )
}

fn listen(slot: &mut Slot<'_>) -> std::result::Result<mayoli_core::ListenId, Error> {
    dispatch(slot, Event::WakeGesture)?;
    slot.snapshot().active_listen_id.ok_or(Error::Launch)
}

fn manifest() -> Value {
    let mut replies = vec![json!({"id":30,"text":"Bonjour !"})];
    for id in mayoli_modules::quiz::DIALOGUE_REPLIES {
        replies.push(json!({"id": id.raw(), "text": "Annonce"}));
    }
    json!({
        "contract": 1, "id": "echo", "version": 1, "title": "Écho", "author": "Camille",
        "changes": "Premier essai", "minimum_age": 5, "language": "fr", "reading_required": false,
        "hardware": "Micro, haut-parleur, repère d’écoute et hôte local",
        "rules": "Répète le mot.",
        "capabilities": {"voice_input":"required", "voice_output":"required",
            "listening_indicator":"required", "head_motion":"voice"},
        "game": {"dialogue": {"words":["bonjour"], "turns":[{"prompt":30, "next":[null]}]}},
        "replies": replies
    })
}

#[test]
fn offline_import_authenticates_metadata_and_sound() -> Result {
    let key = SigningKey::from_bytes(&[1; 32]);
    let bytes = pack(&key, &manifest().to_string(), |_| Ok(vec![12; 800]))?;
    let package = Package::verify(&bytes)?;
    assert_eq!(package.author_key(), key.verifying_key().to_bytes());
    assert_eq!(package.manifest().title, "Écho");
    assert_eq!(package.clip(ReplyId(30)), Some([12; 800].as_slice()));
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
        ("/game/dialogue/turns/0/prompt", json!(16), Error::Reply(16)),
        ("/game/dialogue/turns/0/next", json!([1]), Error::Manifest),
        ("/replies/0/id", json!(4), Error::Reply(4)),
        ("/replies/5/id", json!(45), Error::Reply(16)),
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
