use super::*;
use mayoli_core::{
    DeviceId, GameVisibility, HostProposal, RequestAttempt, TargetCapabilities, VoiceLink,
};
use mayoli_host::link::{HostLink, PublicKey, StaticSecret, TargetLink};
use support::{LAN, TAILSCALE};

const LOCAL_HOST: DeviceId = DeviceId(7);

pub(super) fn connect(link: VoiceLink) -> (HostLink, TargetLink) {
    let host = StaticSecret::random();
    let target = StaticSecret::random();
    let local = VoiceLink {
        host: LOCAL_HOST,
        ..link
    };
    let (pending, hello) = HostLink::initiate(&host, &PublicKey::from(&target), local).unwrap();
    let (waiting, answer) =
        TargetLink::accept(&target, &PublicKey::from(&host), link, &hello).unwrap();
    let (remote, confirm) = pending.finish(&answer).unwrap();
    (remote, waiting.finish(&confirm).unwrap())
}

#[test]
fn the_two_pinned_identities_and_the_route_must_match() {
    let host = StaticSecret::random();
    let target = StaticSecret::random();
    let stranger = StaticSecret::random();
    let (_, hello) = HostLink::initiate(&host, &PublicKey::from(&target), LAN).unwrap();
    for (local, remote, link) in [
        (&stranger, &host, LAN),
        (&target, &stranger, LAN),
        (&target, &host, TAILSCALE),
    ] {
        assert!(matches!(
            TargetLink::accept(local, &PublicKey::from(remote), link, &hello),
            Err(Error::Link)
        ));
    }
    let (waiting, _) = TargetLink::accept(&target, &PublicKey::from(&host), LAN, &hello).unwrap();
    assert!(matches!(waiting.finish(&[0; 16]), Err(Error::Link)));
}

#[test]
fn a_different_device_or_route_never_receives_audio() {
    let (_, request) = question();
    for other in [
        TAILSCALE,
        VoiceLink {
            host: DeviceId(2),
            ..LAN
        },
    ] {
        let (_, mut target) = connect(other);
        let mut bytes = Vec::new();
        assert_eq!(
            target.send(Action::RequestHostTurn(request), &[1], false, &mut bytes),
            Err(Error::InvalidInput)
        );
        assert!(bytes.is_empty());
    }
}

#[test]
fn a_relay_sees_only_ciphertext_and_cannot_replay_or_modify_a_turn() {
    let (mut host, mut target) = connect(TAILSCALE);
    let mut core = SimulatedTarget::unpaired(TargetCapabilities::desktop());
    core.connect(TAILSCALE);
    core.step(Event::GameVisibility(GameVisibility::Visible));
    core.boot_and_start_quiz();
    let request = capture(&mut core);
    let mut relay = Vec::new();
    let samples = [0x2323i16; 2105];
    target
        .send(Action::RequestHostTurn(request), &samples, true, &mut relay)
        .unwrap();
    assert!(!relay.windows(16).any(|s| s == [0x23; 16]));
    let audio = host.receive(relay.as_slice()).unwrap();
    let local = VoiceLink {
        host: LOCAL_HOST,
        ..TAILSCALE
    };
    assert_eq!(
        audio.action,
        Action::RequestHostTurn(HostTurnRequest {
            destination: local,
            ..request
        })
    );
    assert_eq!(audio.samples.as_slice(), samples);
    assert!(audio.clipped);
    assert!(matches!(host.receive(relay.as_slice()), Err(Error::Link)));
    let proposal = support::proposal(
        request.listen_id,
        RequestAttempt::Initial,
        Verdict::CorrectAnswer,
        &[
            Effect::ConsumeAttempt { count: 1 },
            Effect::AwardPoints { points: 2 },
            Effect::Speak {
                reply: support::confirm(mayoli_core::QUESTION_CAT),
            },
            Effect::AdvanceQuestion,
        ],
    );
    assert_eq!(
        host.reply(audio.action, Ok(proposal)),
        Err(Error::InvalidInput)
    );
    let frame = host
        .reply(
            audio.action,
            Ok(HostProposal {
                source: local,
                ..proposal
            }),
        )
        .unwrap();
    let event = target.result(&frame).unwrap();
    assert_eq!(
        event,
        Event::HostProposal(HostProposal {
            source: TAILSCALE,
            ..proposal
        })
    );
    assert_eq!(target.result(&frame), Err(Error::Link));
    assert!(core.dispatch(event).notice.is_some());
    let retry = Action::RequestHostTurn(core.host_requests.pop().unwrap());
    let mut next = Vec::new();
    target.send(retry, &samples, true, &mut next).unwrap();
    let retried = host.receive(next.as_slice()).unwrap();
    let Action::RequestHostTurn(turn) = retried.action else {
        panic!("expected retry")
    };
    assert_eq!(
        retry,
        Action::RequestHostTurn(HostTurnRequest {
            destination: TAILSCALE,
            ..turn
        })
    );
    let mut reply = host.reply(retried.action, Err(Error::Malformed)).unwrap();
    reply[3] ^= 0x80;
    assert_eq!(target.result(&reply), Err(Error::Link));
    let mut next = Vec::new();
    target.send(retry, &samples, true, &mut next).unwrap();
    *next.last_mut().unwrap() ^= 1;
    assert!(matches!(host.receive(next.as_slice()), Err(Error::Link)));
}

#[test]
fn pause_commands_retry_on_the_authenticated_link_without_a_quiz_turn() {
    let (mut core, mut action) = paused();
    let (mut host, mut target) = connect(LAN);
    let before = core.snapshot();
    for choice in [255, 0] {
        let mut bytes = Vec::new();
        target.send(action, &[42; 16], false, &mut bytes).unwrap();
        let mut audio = host.receive(bytes.as_slice()).unwrap();
        let judge = Host::new(
            Heard {
                words: "Reprends",
                uncertain: false,
            },
            Choose(Ok(choice)),
        );
        let result =
            judge
                .start()
                .unwrap()
                .pause_command(audio.action, audio.input(), &Cancel::default());
        assert!(audio.samples.iter().all(|sample| *sample == 0));
        let frame = host.reply(audio.action, result).unwrap();
        let event = target.result(&frame).unwrap();
        if choice == 255 {
            assert!(matches!(
                event,
                Event::HostMalformed {
                    source: LAN,
                    attempt: RequestAttempt::Initial,
                    ..
                }
            ));
            let retry = core.dispatch(event);
            action = *retry.actions.get(0).unwrap();
            assert!(matches!(
                action,
                Action::RequestPauseCommand {
                    destination: LAN,
                    attempt: RequestAttempt::Retry,
                    ..
                }
            ));
        } else {
            core.step(event);
            core.settle_adapter();
        }
    }
    let after = core.snapshot();
    assert_eq!(after.phase, PhaseKind::InQuestion);
    assert_eq!(after.current_question, before.current_question);
    assert_eq!(after.score, before.score);
    assert_eq!(after.attempts_used, before.attempts_used);
}
