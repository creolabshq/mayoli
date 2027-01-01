use super::*;
use mayoli_core::{
    DeviceId, GameVisibility, HostProposal, RequestAttempt, TargetCapabilities, VoiceLink,
};
use mayoli_host::link::{HostLink, PublicKey, Recording, StaticSecret, TargetLink};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use support::{LAN, TAILSCALE};

const LOCAL_HOST: DeviceId = DeviceId(7);
const GAME: [u8; 32] = [7; 32];
const HERE: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)), 50_000);

pub(super) fn connect(link: VoiceLink) -> (HostLink, TargetLink) {
    let host = StaticSecret::random();
    let target = StaticSecret::random();
    let local = VoiceLink {
        host: LOCAL_HOST,
        ..link
    };
    let (pending, hello) =
        HostLink::initiate(&host, &PublicKey::from(&target), local, HERE).unwrap();
    let (waiting, answer) =
        TargetLink::accept(&target, &PublicKey::from(&host), link, HERE, GAME, &hello).unwrap();
    let (remote, confirm) = pending.finish(&answer).unwrap();
    (remote, waiting.finish(&confirm).unwrap())
}

#[test]
fn the_two_pinned_identities_and_the_route_must_match() {
    let host = StaticSecret::random();
    let target = StaticSecret::random();
    let stranger = StaticSecret::random();
    let (_, hello) = HostLink::initiate(&host, &PublicKey::from(&target), LAN, HERE).unwrap();
    for (local, remote, link) in [
        (&stranger, &host, LAN),
        (&target, &stranger, LAN),
        (&target, &host, TAILSCALE),
    ] {
        assert!(matches!(
            TargetLink::accept(local, &PublicKey::from(remote), link, HERE, GAME, &hello),
            Err(Error::Link)
        ));
    }
    let (waiting, _) =
        TargetLink::accept(&target, &PublicKey::from(&host), LAN, HERE, GAME, &hello).unwrap();
    assert!(matches!(waiting.finish(&[0; 16]), Err(Error::Link)));
}

#[test]
fn a_translated_address_is_never_taken_for_the_home_network() {
    let (host, target) = (StaticSecret::random(), StaticSecret::random());
    let (host_key, target_key) = (PublicKey::from(&host), PublicKey::from(&target));
    let at = |ip: [u8; 4], port| SocketAddr::from((ip, port));
    let mapped = Ipv4Addr::new(192, 168, 1, 20).to_ipv6_mapped();
    let abroad = at([203, 0, 113, 9], 50_000);
    for (link, here, there, passes) in [
        (LAN, HERE, (mapped, 50_000).into(), true),
        (LAN, HERE, at([192, 168, 1, 20], 50_001), false),
        (LAN, HERE, at([192, 168, 1, 2], 50_000), false),
        (LAN, abroad, abroad, false),
        (LAN, HERE, at([127, 0, 0, 1], 1), true),
        (TAILSCALE, HERE, at([192, 168, 1, 2], 1), true),
    ] {
        let (_, hello) = HostLink::initiate(&host, &target_key, link, here).unwrap();
        let accepted = TargetLink::accept(&target, &host_key, link, there, GAME, &hello);
        assert_eq!(accepted.is_ok(), passes, "{here} {there}");
    }
}

#[test]
fn a_different_device_or_route_never_receives_audio() {
    let (core, request) = question();
    let recording = Recording::new(&core.core, request.listen_id, vec![1].into(), false).unwrap();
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
            target.send(Action::RequestHostTurn(request), "", &recording, &mut bytes),
            Err(Error::InvalidInput)
        );
        assert!(bytes.is_empty());
    }
}

#[test]
fn calculated_data_is_bounded_and_never_joins_a_pause_command() {
    let (_, mut target) = connect(LAN);
    let (core, request) = question();
    let recording = Recording::new(&core.core, request.listen_id, vec![1].into(), false).unwrap();
    let (paused, pause) = paused();
    let command = Recording::new(
        &paused.core,
        paused.active_listen_id(),
        vec![1].into(),
        false,
    )
    .unwrap();
    for (action, computed, recording) in [
        (
            Action::RequestHostTurn(request),
            "a".repeat(mayoli_modules::MAX_COMPUTED_BYTES + 1),
            &recording,
        ),
        (pause, "tour 1".to_owned(), &command),
    ] {
        let mut bytes = Vec::new();
        assert_eq!(
            target.send(action, &computed, recording, &mut bytes),
            Err(Error::InvalidInput)
        );
        assert!(bytes.is_empty());
    }
}

#[test]
fn a_pause_deadline_interrupts_the_current_write_and_cancels_the_queue() {
    struct PartialWrite<F>(F, usize);

    impl<F: FnMut()> Write for PartialWrite<F> {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.1 += 1;
            if self.1 == 1 {
                return Ok(data.len());
            }
            if self.1 == 2 {
                (self.0)();
            }
            Ok(data.len().min(8))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let (mut core, action) = paused();
    let (_, mut target) = connect(LAN);
    let listen_id = core.active_listen_id();
    let recording = Recording::new(&core.core, listen_id, vec![42; 640].into(), false).unwrap();
    core.step(Event::TimeAdvanced { now_ms: 29_999 });
    let mut stream = PartialWrite(
        || {
            let expired = core.dispatch(Event::TimeAdvanced { now_ms: 30_000 });
            assert!(expired.actions.contains(&Action::StopSending));
            recording.handle(&expired);
        },
        0,
    );
    for _ in 0..2 {
        assert_eq!(
            target.send(action, "", &recording, &mut stream),
            Err(Error::Interrupted)
        );
        assert_eq!(stream.1, 2);
    }
    assert!(matches!(
        Recording::new(&core.core, listen_id, vec![42].into(), false),
        Err(Error::InvalidInput)
    ));
}

#[test]
fn host_memory_failure_interrupts_only_the_matching_turn() {
    let (mut core, request) = question();
    let (mut host, mut target) = connect(LAN);
    let action = Action::RequestHostTurn(request);
    let recording =
        Recording::new(&core.core, request.listen_id, vec![42; 16].into(), false).unwrap();
    let mut bytes = Vec::new();
    target.send(action, "", &recording, &mut bytes).unwrap();
    let mut audio = host.receive(bytes.as_slice()).unwrap();
    let Action::RequestHostTurn(turn) = audio.action else {
        panic!("expected quiz turn")
    };
    let engine = Host::new(NoSpeech, Choose(Ok(0)));
    let decision = engine.start().unwrap().turn(
        turn,
        &Module::quiz(turn.context).unwrap(),
        audio.input(),
        &Cancel::default(),
    );
    assert_eq!(decision, Err(Error::OutOfMemory));
    let frame = host.reply(audio.action, decision).unwrap();
    let failure = target.result(&frame).unwrap();
    let cut = core.dispatch(failure);
    recording.handle(&cut);
    assert!(cut.notice.is_none());
    assert!(cut.actions.contains(&Action::StopSending));
    assert_eq!(core.snapshot().connected, None);
    assert_eq!(core.snapshot().active_listen_id, None);
    core.settle_adapter();
    core.step(Event::TimeAdvanced { now_ms: 59_000 });
    core.step(Event::HostReady(target.voice_link()));
    core.settle_adapter();
    assert_ne!(core.active_listen_id(), request.listen_id);
    assert_eq!(
        core.dispatch(failure).notice,
        Some(mayoli_core::StepNotice::IgnoredStaleListenId(
            request.listen_id
        ))
    );
    assert_eq!(core.snapshot().connected, Some(LAN));
    assert_eq!(
        core.snapshot().current_question,
        request.context.current_question
    );
    assert_eq!(core.snapshot().score, request.context.score);
}

#[test]
fn a_relay_sees_only_ciphertext_and_cannot_replay_or_modify_a_turn() {
    let (mut host, mut target) = connect(TAILSCALE);
    let mut core = SimulatedTarget::unpaired(TargetCapabilities::desktop());
    core.configure_voice(TAILSCALE);
    core.step(Event::TimeAdvanced { now_ms: 800 });
    core.step(Event::HostReady(target.voice_link()));
    core.step(Event::GameVisibility(GameVisibility::Visible));
    core.boot_and_start_quiz();
    let request = capture(&mut core);
    let mut relay = Vec::new();
    let recording = Recording::new(
        &core.core,
        request.listen_id,
        vec![0x2323; 2105].into(),
        true,
    )
    .unwrap();
    target
        .send(Action::RequestHostTurn(request), "", &recording, &mut relay)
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
    assert_eq!(audio.samples.as_slice(), [0x2323; 2105]);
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
    let rejected = core.dispatch(event);
    recording.handle(&rejected);
    assert!(rejected.notice.is_some());
    let retry = Action::RequestHostTurn(core.host_requests.pop().unwrap());
    let mut next = Vec::new();
    target.send(retry, "", &recording, &mut next).unwrap();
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
    target.send(retry, "", &recording, &mut next).unwrap();
    *next.last_mut().unwrap() ^= 1;
    assert!(matches!(host.receive(next.as_slice()), Err(Error::Link)));
}

#[test]
fn pause_commands_retry_on_the_authenticated_link_without_a_quiz_turn() {
    let (mut core, mut action) = paused();
    let (mut host, mut target) = connect(LAN);
    let before = core.snapshot();
    let recording = Recording::new(
        &core.core,
        core.active_listen_id(),
        vec![42; 16].into(),
        false,
    )
    .unwrap();
    for choice in [255, 0] {
        let mut bytes = Vec::new();
        target.send(action, "", &recording, &mut bytes).unwrap();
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
        let step = core.dispatch(event);
        recording.handle(&step);
        if choice == 255 {
            assert!(matches!(
                event,
                Event::HostMalformed {
                    source: LAN,
                    attempt: RequestAttempt::Initial,
                    ..
                }
            ));
            action = *step.actions.get(0).unwrap();
            assert!(matches!(
                action,
                Action::RequestPauseCommand {
                    destination: LAN,
                    attempt: RequestAttempt::Retry,
                    ..
                }
            ));
        } else {
            assert!(step.notice.is_none());
            assert_eq!(
                target.send(action, "", &recording, &mut Vec::new()),
                Err(Error::Interrupted)
            );
            core.settle_adapter();
        }
    }
    let after = core.snapshot();
    assert_eq!(after.phase, PhaseKind::InQuestion);
    assert_eq!(after.current_question, before.current_question);
    assert_eq!(after.score, before.score);
    assert_eq!(after.attempts_used, before.attempts_used);
}

#[test]
fn the_target_names_its_game_and_each_presence_counts_once() {
    let (mut host, mut target) = connect(LAN);
    assert_eq!(host.game(), GAME);
    for _ in 0..2 {
        let frame = host.presence(Ok(())).unwrap();
        assert_eq!(target.result(&frame), Ok(Event::HostReady(LAN)));
        assert_eq!(target.result(&frame), Err(Error::Link));
    }
}

#[test]
fn a_host_that_cannot_play_reports_why() {
    let (mut host, mut target) = connect(LAN);
    for error in [
        Error::Busy,
        Error::InvalidModel,
        Error::OutOfMemory,
        Error::Engine,
        Error::Game,
    ] {
        let frame = host.presence(Err(error)).unwrap();
        assert_eq!(target.result(&frame), Err(error));
    }
    assert_eq!(host.presence(Err(Error::Link)), Err(Error::InvalidInput));
}
