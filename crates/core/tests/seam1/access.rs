use mayoli_core::{
    AccessEvent, Action, CodeId, Configuration, DeviceId, Event, HOST_NOT_READY, MicState,
    OFFER_GAME, PhaseKind, Reauthenticated, Route, SpokenPrompt, StepNotice, VoiceLink,
};

use crate::{CONTROLLER, LAN, SimulatedTarget, configure};

#[test]
fn waking_before_the_host_is_ready_keeps_the_microphone_off() {
    let mut target = SimulatedTarget::unpaired();
    target.step(Event::Ready);
    target.settle_adapter();
    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(
        target.spoken.last(),
        Some(&SpokenPrompt::Reply(HOST_NOT_READY))
    );

    target.connect(LAN);
    assert_eq!(target.spoken.last(), Some(&SpokenPrompt::Reply(OFFER_GAME)));
    assert_eq!(target.snapshot().mic, MicState::Off);
    target.settle_adapter();
    assert_eq!(target.snapshot().mic, MicState::Open);
}

const SECOND: DeviceId = DeviceId(2);
const REMOTE: DeviceId = DeviceId(3);

fn pair(device: DeviceId, code: CodeId, approved_by: Option<Reauthenticated>) -> Event {
    Event::Access(AccessEvent::PairController {
        device,
        code,
        approved_by,
    })
}

fn refused(target: &mut SimulatedTarget, event: Event) {
    let before = target.snapshot();
    let out = target.dispatch(event);
    assert_eq!(out.notice, Some(StepNotice::AccessDenied));
    assert!(out.actions.is_empty());
    assert_eq!(target.snapshot(), before);
}

#[test]
fn pairing_requires_a_gesture_a_live_single_use_code_and_an_existing_controller_after_the_first() {
    let mut target = SimulatedTarget::unpaired();
    let first = pair(CONTROLLER, CodeId(1), None);
    refused(&mut target, first);
    target.step(Event::Access(AccessEvent::PairingGesture(CodeId(1))));
    target.step(Event::TimeAdvanced { now_ms: 120_000 });
    refused(&mut target, first);
    target.connect(LAN);
    target.boot_and_start_quiz();

    let second = pair(SECOND, CodeId(3), Some(Reauthenticated(CONTROLLER)));
    refused(
        &mut target,
        pair(SECOND, CodeId(2), Some(Reauthenticated(CONTROLLER))),
    );
    target.step(Event::Access(AccessEvent::PairingGesture(CodeId(3))));
    refused(&mut target, pair(SECOND, CodeId(3), None));
    refused(
        &mut target,
        pair(SECOND, CodeId(3), Some(Reauthenticated(REMOTE))),
    );
    target.step(second);
    refused(
        &mut target,
        Event::Access(AccessEvent::PairingGesture(CodeId(3))),
    );
    refused(
        &mut target,
        pair(REMOTE, CodeId(3), Some(Reauthenticated(SECOND))),
    );
    assert!(target.core.access().controllers().contains(&SECOND));
    refused(
        &mut target,
        configure(REMOTE, Configuration::SelectHost(REMOTE)),
    );
    target.step(configure(SECOND, Configuration::SelectHost(SECOND)));
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.core.access().host(), Some(SECOND));
    assert!(!target.core.access().allows(VoiceLink {
        host: SECOND,
        ..LAN
    }));
    refused(&mut target, Event::HostReady(LAN));
}

#[test]
fn a_distinct_host_needs_its_own_invitation_and_voice_grants_and_cannot_configure() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    let invite = CodeId(4);
    let confirm = |host| {
        Event::Access(AccessEvent::HostConfirmed {
            host,
            invitation: invite,
        })
    };
    refused(&mut target, confirm(REMOTE));
    let invitation = configure(
        CONTROLLER,
        Configuration::InviteHost {
            host: REMOTE,
            invitation: invite,
        },
    );
    target.step(invitation);
    refused(&mut target, confirm(SECOND));
    let out = target.dispatch(confirm(REMOTE));
    assert!(out.actions.contains(&Action::StopSending));
    target.settle_adapter();
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    refused(&mut target, invitation);
    refused(&mut target, confirm(REMOTE));
    let remote = VoiceLink {
        host: REMOTE,
        route: Route::Tailscale,
    };
    refused(&mut target, Event::HostReady(remote));
    let self_grant = target.grant(REMOTE, remote);
    refused(&mut target, self_grant);
    target.step(target.grant(CONTROLLER, remote));
    assert!(!target.core.access().allows(VoiceLink {
        host: REMOTE,
        ..LAN
    }));
    target.step(Event::HostReady(remote));
    target.step(Event::WakeGesture);
    target.settle_adapter();
    assert_eq!(target.snapshot().mic, MicState::Open);
}

#[test]
fn a_route_can_be_revoked_independently_and_local_withdrawal_works_offline() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    let tailscale = VoiceLink {
        route: Route::Tailscale,
        ..LAN
    };
    let grant = target.grant(CONTROLLER, tailscale);
    target.step(grant);
    target.step(configure(CONTROLLER, Configuration::Revoke(tailscale)));
    assert!(target.core.access().allows(LAN));
    assert!(!target.core.access().allows(tailscale));
    assert_eq!(target.snapshot().mic, MicState::Open);
    refused(&mut target, grant);
    let renewed = target.grant(CONTROLLER, tailscale);
    target.step(renewed);
    target.step(Event::LinkLost {
        link: LAN,
        cause: mayoli_core::LinkFailure::Disconnected,
    });
    let withdrawal = target.dispatch(Event::Access(AccessEvent::RevokeVoiceLocally));
    assert!(withdrawal.actions.contains(&Action::StopSending));
    assert_eq!(target.snapshot().phase, PhaseKind::Resting);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert!(target.core.access().controllers().contains(&CONTROLLER));
    refused(&mut target, renewed);
    for link in [LAN, tailscale] {
        assert!(!target.core.access().allows(link));
        refused(&mut target, Event::HostReady(link));
    }
}

#[test]
fn confirmed_reset_ends_the_game_and_invalidates_access_and_pending_pairing() {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    let id = target.active_listen_id();
    target.step(Event::Access(AccessEvent::PairingGesture(CodeId(5))));
    let out = target.dispatch(Event::Access(AccessEvent::ConfirmedLocalReset));
    assert!(out.actions.contains(&Action::CloseMic {
        listen_id: Some(id)
    }));
    assert!(out.actions.contains(&Action::StopSending));
    assert_eq!(target.snapshot().current_question, None);
    assert_eq!(target.snapshot().mic, MicState::Off);
    assert_eq!(target.core.access().host(), None);
    assert!(target.core.access().controllers().is_empty());
    refused(&mut target, Event::HostReady(LAN));
    refused(&mut target, pair(SECOND, CodeId(5), None));
    refused(
        &mut target,
        configure(CONTROLLER, Configuration::SelectHost(CONTROLLER)),
    );
}

#[test]
fn critical_incidents_stop_voice_until_correction_and_new_consent() {
    use mayoli_core::CriticalIncident;

    for incident in [
        CriticalIncident::ListeningIndicator,
        CriticalIncident::HostIdentity(LAN),
        CriticalIncident::UnexpectedCopy,
    ] {
        let mut target = SimulatedTarget::v1_robot();
        target.boot_and_start_quiz();
        let old = target.active_listen_id();
        let old_grant = target.grant(CONTROLLER, LAN);
        let out = target.dispatch(Event::CriticalIncident(incident));
        assert!(out.actions.contains(&Action::CloseMic {
            listen_id: Some(old)
        }));
        assert!(out.actions.contains(&Action::ClearExchange {
            listen_id: Some(old)
        }));
        assert!(out.actions.contains(&Action::StopSending));
        assert!(out.actions.contains(&Action::AlertAdult(incident)));
        target.settle_adapter();
        assert_eq!(target.snapshot().incident, Some(incident));
        assert_eq!(target.snapshot().mic, MicState::Off);
        assert_eq!(target.snapshot().phase, PhaseKind::Resting);
        assert_eq!(target.snapshot().connected, None);
        let premature = target.grant(CONTROLLER, LAN);
        refused(&mut target, premature);
        target.step(Event::WakeGesture);
        target.step(Event::ProtectionRestored);
        refused(&mut target, old_grant);
        refused(&mut target, premature);
        refused(&mut target, Event::HostReady(LAN));
        target.step(target.grant(CONTROLLER, LAN));
        target.step(Event::HostReady(LAN));
        target.settle_adapter();
        assert_eq!(target.snapshot().mic, MicState::Off);
        target.step(Event::WakeGesture);
        target.settle_adapter();
        assert_eq!(target.snapshot().mic, MicState::Open);
        assert_ne!(target.active_listen_id(), old);
    }
}

#[test]
fn a_doubtful_identity_during_the_first_connection_blocks_only_the_chosen_host() {
    use mayoli_core::CriticalIncident;

    let mut target = SimulatedTarget::unpaired();
    target.configure_voice(LAN);
    target.step(Event::WakeGesture);
    let doubt = |link| Event::CriticalIncident(CriticalIncident::HostIdentity(link));
    refused(
        &mut target,
        doubt(VoiceLink {
            host: REMOTE,
            ..LAN
        }),
    );
    let alert = target.dispatch(doubt(LAN));
    assert!(
        alert
            .actions
            .contains(&Action::AlertAdult(CriticalIncident::HostIdentity(LAN)))
    );
    refused(&mut target, Event::HostReady(LAN));
    assert_eq!(target.snapshot().mic, MicState::Off);
}
