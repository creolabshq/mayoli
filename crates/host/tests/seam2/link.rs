use super::*;
use mayoli_core::{Effect, RequestAttempt};
use mayoli_host::link::{HostLink, PublicKey, Route, StaticSecret, TargetLink};

pub(super) fn connect() -> (HostLink, TargetLink) {
    let host = StaticSecret::random();
    let target = StaticSecret::random();
    let (pending, hello) =
        HostLink::initiate(&host, &PublicKey::from(&target), Route::Tailscale).unwrap();
    let (waiting, answer) =
        TargetLink::accept(&target, &PublicKey::from(&host), Route::Tailscale, &hello).unwrap();
    let (remote, confirm) = pending.finish(&answer).unwrap();
    (remote, waiting.finish(&confirm).unwrap())
}

#[test]
fn the_two_pinned_identities_and_the_route_must_match() {
    let host = StaticSecret::random();
    let target = StaticSecret::random();
    let stranger = StaticSecret::random();
    let (_, hello) = HostLink::initiate(&host, &PublicKey::from(&target), Route::Lan).unwrap();
    for (local, remote, route) in [
        (&stranger, &host, Route::Lan),
        (&target, &stranger, Route::Lan),
        (&target, &host, Route::Tailscale),
    ] {
        assert!(matches!(
            TargetLink::accept(local, &PublicKey::from(remote), route, &hello),
            Err(Error::Link)
        ));
    }
    let (waiting, _) =
        TargetLink::accept(&target, &PublicKey::from(&host), Route::Lan, &hello).unwrap();
    assert!(matches!(waiting.finish(&[0; 16]), Err(Error::Link)));
}

#[test]
fn a_relay_sees_only_ciphertext_and_cannot_replay_or_modify_a_turn() {
    let (mut host, mut target) = connect();
    let (mut core, request) = question();
    let mut relay = Vec::new();
    let samples = [0x2323i16; 2105];
    target.send(request, &samples, true, &mut relay).unwrap();
    assert!(!relay.windows(16).any(|s| s == [0x23; 16]));
    let audio = host.receive(relay.as_slice()).unwrap();
    assert_eq!(audio.request, request);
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
    let frame = host.reply(request, Ok(proposal)).unwrap();
    let event = target.result(&frame).unwrap();
    assert_eq!(event, Event::HostProposal(proposal));
    assert_eq!(target.result(&frame), Err(Error::Link));
    assert!(core.dispatch(event).notice.is_some());
    let retry = core.host_requests.pop().unwrap();
    let mut next = Vec::new();
    target.send(retry, &samples, true, &mut next).unwrap();
    assert_eq!(host.receive(next.as_slice()).unwrap().request, retry);
    let mut reply = host.reply(retry, Err(Error::Malformed)).unwrap();
    reply[3] ^= 0x80;
    assert_eq!(target.result(&reply), Err(Error::Link));
    let mut next = Vec::new();
    target.send(retry, &samples, true, &mut next).unwrap();
    *next.last_mut().unwrap() ^= 1;
    assert!(matches!(host.receive(next.as_slice()), Err(Error::Link)));
}
