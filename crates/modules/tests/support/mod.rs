use crate::voice::{self, CONTROLLER, LAN};
use ed25519_dalek::SigningKey;
use mayoli_core::{
    Action, DrawStrategy, Event, GameVisibility, HostTurnRequest, MicState, Reauthenticated,
    SpokenPrompt, StepOutput, TargetCapabilities,
};
use mayoli_modules::{Error, Gesture, Limits, Part, Registry, Slot, Target, pack};
use serde_json::Value;

pub const ADULT: Reauthenticated = Reauthenticated(CONTROLLER);

pub fn echo_slot<'a>() -> Result<Slot<'a>, Error> {
    connected_slot(
        "echo",
        Limits {
            file: 400_000,
            storage: 800_000,
            fuel: 10_000,
        },
    )
}

pub fn mayoli_key() -> SigningKey {
    SigningKey::from_bytes(&[9; 32])
}

pub fn registry(target: Target) -> Registry {
    Registry::new(mayoli_key().verifying_key().to_bytes(), target)
}

pub fn connected_slot<'a>(id: &str, limits: Limits) -> std::result::Result<Slot<'a>, Error> {
    let mut slot = Slot::new(
        id,
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
        limits,
        registry(Target::Desktop),
    )?;
    connect(&mut slot)?;
    Ok(slot)
}

pub fn connect(slot: &mut Slot<'_>) -> Result<(), Error> {
    dispatch(slot, Event::TimeAdvanced { now_ms: 0 })?;
    for event in voice::pair_and_select(LAN.host) {
        dispatch(slot, event)?;
    }
    let grant = voice::grant(slot.access(), CONTROLLER, LAN);
    dispatch(slot, grant)?;
    dispatch(slot, Event::GameVisibility(GameVisibility::Visible))?;
    dispatch(slot, Event::HostReady(LAN))?;
    Ok(())
}

pub fn computing(manifest: &Value, wat: &str) -> Result<Vec<u8>, Error> {
    let mut manifest = manifest.clone();
    manifest["contract"] = Value::from(2);
    let wasm = wat::parse_str(wat).map_err(|_| Error::Compute)?;
    pack(
        &SigningKey::from_bytes(&[1; 32]),
        &manifest.to_string(),
        |part| {
            Ok(match part {
                Part::Compute => wasm.clone(),
                Part::Reply(_) => vec![20; 800],
            })
        },
    )
}

pub fn capture(slot: &mut Slot<'_>) -> Result<HostTurnRequest, Error> {
    let listen_id = slot.snapshot().active_listen_id.ok_or(Error::Launch)?;
    let closing = slot
        .handle(Event::SpeechCaptured { listen_id })
        .ok_or(Error::Launch)?;
    assert!(slot.active_core().is_none());
    assert_eq!(
        closing.actions.get(0),
        Some(&Action::CloseMic {
            listen_id: Some(listen_id)
        })
    );
    let captured = slot.mic_closed(listen_id).ok_or(Error::Shutdown)?;
    assert!(slot.mic_closed(listen_id).is_none());
    let request = captured
        .actions
        .iter()
        .find_map(|a| match a {
            Action::RequestHostTurn(r) => Some(*r),
            _ => None,
        })
        .ok_or(Error::Launch)?;
    assert_eq!(request.context.dialogue_turn, slot.snapshot().dialogue_turn);
    assert_eq!(request.destination, LAN);
    settle(slot, captured)?;
    Ok(request)
}

pub fn dispatch(
    slot: &mut Slot<'_>,
    event: Event,
) -> std::result::Result<Vec<SpokenPrompt>, Error> {
    let step = slot.handle(event).ok_or(Error::Launch)?;
    settle(slot, step)
}

pub fn settle(
    slot: &mut Slot<'_>,
    step: StepOutput,
) -> std::result::Result<Vec<SpokenPrompt>, Error> {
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
            Action::OpenMic {
                action_id,
                destination,
                ..
            } => {
                assert_eq!(slot.snapshot().connected, Some(destination));
                assert!(slot.access().allows(destination));
                assert!(slot.snapshot().incident.is_none());
                action_id
            }
            Action::RequestHostTurn(request) => {
                assert_eq!(slot.snapshot().connected, Some(request.destination));
                continue;
            }
            Action::SetIndicator { action_id, .. } => action_id,
            _ => continue,
        };
        spoken.extend(dispatch(slot, Event::ActionCompleted { action_id: id })?);
    }
    Ok(spoken)
}
