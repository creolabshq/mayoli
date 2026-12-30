use crate::voice::{self, CONTROLLER, LAN};
use mayoli_core::{
    Action, DrawStrategy, Event, GameVisibility, HostTurnRequest, MicState, Reauthenticated,
    SpokenPrompt, StepOutput, TargetCapabilities,
};
use mayoli_modules::{Error, Gesture, Limits, Slot};

pub const ADULT: Reauthenticated = Reauthenticated(CONTROLLER);

pub fn echo_slot<'a>() -> Result<Slot<'a>, Error> {
    connected_slot(
        "echo",
        Limits {
            file: 400_000,
            storage: 800_000,
        },
    )
}

pub fn connected_slot<'a>(id: &str, limits: Limits) -> std::result::Result<Slot<'a>, Error> {
    let mut slot = Slot::new(
        id,
        TargetCapabilities::desktop(),
        DrawStrategy::CatalogOrder,
        limits,
    )?;
    dispatch(&mut slot, Event::TimeAdvanced { now_ms: 0 })?;
    for event in voice::pair_and_select(LAN.host) {
        dispatch(&mut slot, event)?;
    }
    let grant = voice::grant(slot.access(), CONTROLLER, LAN);
    dispatch(&mut slot, grant)?;
    dispatch(&mut slot, Event::GameVisibility(GameVisibility::Visible))?;
    dispatch(&mut slot, Event::HostReady(LAN))?;
    Ok(slot)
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
