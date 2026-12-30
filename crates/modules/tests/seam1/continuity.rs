use super::{
    ADULT, Result, connected_slot, dispatch, listen, settle, signed, slot,
    voice::{self, LAN, TAILSCALE},
};
use mayoli_core::{
    AccessEvent, Action, CodeId, Configuration, DeviceId, Event, GameVisibility, HOST_DISCONNECTED,
    HOST_NOT_READY, LinkFailure, ListeningIndicator, MicState, RESUME_ACK, RESUME_GESTURE,
    Reauthenticated, ReplyId, RequestAttempt, SpokenPrompt, StepNotice, VoiceLink,
};
use mayoli_modules::{Answer, Error, Limits};

#[test]
fn a_voice_host_can_answer_only_on_its_route_and_cannot_install_or_remove() -> Result {
    let mut slot = slot()?;
    let host = DeviceId(2);
    let link = VoiceLink { host, ..LAN };
    let invitation = CodeId(3);
    dispatch(
        &mut slot,
        voice::configure(ADULT.0, Configuration::InviteHost { host, invitation }),
    )?;
    dispatch(
        &mut slot,
        Event::Access(AccessEvent::HostConfirmed { host, invitation }),
    )?;
    let grant = voice::grant(slot.access(), ADULT.0, link);
    dispatch(&mut slot, grant)?;
    let game = signed(1, 1, 800)?;
    assert_eq!(
        slot.install(Reauthenticated(host), &game, |_, _| Ok(())),
        Err(Error::AccessDenied)
    );
    slot.install(ADULT, &game, |_, _| Ok(()))?;
    assert_eq!(
        dispatch(&mut slot, Event::WakeGesture)?,
        [SpokenPrompt::Reply(HOST_NOT_READY)]
    );
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert_eq!(
        dispatch(&mut slot, Event::HostReady(link))?,
        [SpokenPrompt::Reply(ReplyId(30))]
    );
    let id = slot.snapshot().active_listen_id.ok_or(Error::Launch)?;
    assert_eq!(
        slot.remove(Reauthenticated(host), |_, _| Ok(())),
        Err(Error::AccessDenied)
    );
    for source in [LAN, VoiceLink { host, ..TAILSCALE }] {
        let denied = slot
            .answer(source, id, RequestAttempt::Initial, Answer::Word(0))
            .ok_or(Error::Launch)?;
        assert_eq!(denied.notice, Some(StepNotice::AccessDenied));
        assert!(denied.actions.is_empty());
    }
    let finish = slot
        .answer(link, id, RequestAttempt::Initial, Answer::Word(0))
        .ok_or(Error::Launch)?;
    settle(&mut slot, finish)?;
    assert_eq!(slot.snapshot().games_completed, 1);
    Ok(())
}

#[test]
fn revocation_during_close_discards_the_unsent_request_and_survives_replacement() -> Result {
    let mut slot = slot()?;
    slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
    let id = listen(&mut slot)?;
    let capture = slot
        .handle(Event::SpeechCaptured { listen_id: id })
        .ok_or(Error::Launch)?;
    assert_eq!(capture.actions.len(), 1);
    let revoke = slot
        .handle(Event::Access(AccessEvent::RevokeVoiceLocally))
        .ok_or(Error::Launch)?;
    assert!(revoke.actions.contains(&Action::StopSending));
    assert!(revoke.actions.contains(&Action::ClearExchange {
        listen_id: Some(id)
    }));
    assert_eq!(slot.snapshot().mic, MicState::Open);
    let after = slot.mic_closed(id).ok_or(Error::Shutdown)?;
    assert_eq!(after.actions.len(), 1);
    assert!(matches!(
        after.actions.get(0),
        Some(Action::SetIndicator {
            indicator: ListeningIndicator::MicOff,
            ..
        })
    ));
    settle(&mut slot, after)?;
    slot.install(ADULT, signed(2, 1, 800)?, |_, _| Ok(()))?;
    assert!(!slot.access().allows(LAN));
    assert_eq!(
        slot.handle(Event::HostReady(LAN))
            .ok_or(Error::Launch)?
            .notice,
        Some(StepNotice::AccessDenied)
    );
    assert_eq!(
        dispatch(&mut slot, Event::WakeGesture)?,
        [SpokenPrompt::Reply(HOST_NOT_READY)]
    );
    assert_eq!(slot.snapshot().mic, MicState::Off);
    Ok(())
}

#[test]
fn a_dialogue_resumes_on_the_same_turn_only_when_visible_and_in_time() -> Result {
    let game = std::fs::read("tests/echo/b.mayoli")?;
    let mut slot = connected_slot(
        "echo",
        Limits {
            file: game.len(),
            storage: game.len(),
            fuel: 0,
        },
    )?;
    dispatch(&mut slot, Event::GameVisibility(GameVisibility::Hidden))?;
    assert_eq!(
        slot.install(ADULT, &game, |_, _| Ok(())),
        Err(Error::Launch)
    );
    dispatch(&mut slot, Event::GameVisibility(GameVisibility::Visible))?;
    slot.install(ADULT, &game, |_, _| Ok(()))?;
    let first = listen(&mut slot)?;
    let response = slot
        .answer(LAN, first, RequestAttempt::Initial, Answer::Word(0))
        .ok_or(Error::Launch)?;
    let prompt = SpokenPrompt::Reply(ReplyId(31));
    assert_eq!(settle(&mut slot, response)?, [prompt]);
    let turn = slot.snapshot().dialogue_turn.ok_or(Error::Launch)?;
    assert_ne!(turn, 0);
    let lost = Event::LinkLost {
        link: LAN,
        cause: LinkFailure::Disconnected,
    };
    dispatch(&mut slot, Event::TimeAdvanced { now_ms: 1000 })?;
    let id = slot.snapshot().active_listen_id.ok_or(Error::Launch)?;
    assert_eq!(
        dispatch(&mut slot, lost)?,
        [SpokenPrompt::Reply(HOST_DISCONNECTED)]
    );
    dispatch(&mut slot, Event::TimeAdvanced { now_ms: 60_999 })?;
    assert_eq!(
        dispatch(&mut slot, Event::HostReady(LAN))?,
        [SpokenPrompt::Reply(RESUME_ACK), prompt]
    );
    assert_ne!(slot.snapshot().active_listen_id, Some(id));
    assert_eq!(slot.snapshot().mic, MicState::Open);
    dispatch(&mut slot, lost)?;
    dispatch(&mut slot, Event::TimeAdvanced { now_ms: 120_999 })?;
    assert_eq!(
        dispatch(&mut slot, Event::HostReady(LAN))?,
        [SpokenPrompt::Reply(RESUME_GESTURE)]
    );
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert_eq!(dispatch(&mut slot, Event::WakeGesture)?, [prompt]);
    dispatch(&mut slot, Event::GameVisibility(GameVisibility::Locked))?;
    assert!(dispatch(&mut slot, Event::WakeGesture)?.is_empty());
    dispatch(&mut slot, Event::GameVisibility(GameVisibility::Visible))?;
    assert_eq!(slot.snapshot().mic, MicState::Off);
    assert_eq!(dispatch(&mut slot, Event::WakeGesture)?, [prompt]);
    assert_eq!(slot.snapshot().dialogue_turn, Some(turn));
    Ok(())
}
