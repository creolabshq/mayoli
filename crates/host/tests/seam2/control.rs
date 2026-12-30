use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread;

use mayoli_core::{Action, Event, Route, TargetCapabilities, Verdict};
use mayoli_host::link::control::{Channel, Code, Identity, Purpose, Request};
use mayoli_host::link::{Recording, StaticSecret};
use mayoli_host::{Cancel, Error, Host, Module};
use mayoli_modules::Package;

use super::link::connect;
use super::support::LAN;
use super::{Choose, Heard};

const QUIZ: &[u8] = include_bytes!("../../../../modules/bebes-animaux/quiz.mayoli");

fn wire() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    (near, listener.accept().unwrap().0)
}

type Met = (Result<Identity, Error>, Result<Identity, Error>);

fn meet(purposes: [Purpose; 2], codes: [&Code; 2]) -> (Met, [Identity; 2]) {
    let (near, far) = wire();
    let (adult, robot) = (StaticSecret::random(), StaticSecret::random());
    let identities = [Identity::of(&adult), Identity::of(&robot)];
    let met = thread::scope(|scope| {
        let robot = scope.spawn(move || {
            Channel::welcome(&far, purposes[1], &robot, codes[1]).map(|mut channel| {
                channel.send(&true, &[]).unwrap();
                channel.peer()
            })
        });
        let adult = Channel::meet(&near, purposes[0], &adult, codes[0]).and_then(|mut channel| {
            channel.receive::<bool>(0)?;
            Ok(channel.peer())
        });
        drop(near);
        (adult, robot.join().unwrap())
    });
    (met, identities)
}

#[test]
fn only_the_displayed_code_and_the_same_purpose_introduce_two_devices() {
    let code = Code::random();
    let typed = Code::parse(&format!(" {} ", code.to_string().to_lowercase())).unwrap();
    let pairing = Purpose::Pairing;
    let (met, [adult, robot]) = meet([pairing; 2], [&typed, &code]);
    assert_eq!(met, (Ok(robot), Ok(adult)));
    for (purposes, codes) in [
        ([pairing; 2], [&Code::random(), &code]),
        ([Purpose::Invitation, pairing], [&code, &code]),
    ] {
        let (met, _) = meet(purposes, codes);
        assert_eq!(met, (Err(Error::Link), Err(Error::Link)));
    }
    assert!(Code::parse("ABCD-EFGH-JKM").is_none());
    assert!(Code::parse("ABCD-EFGH-JKMU").is_none());
    assert_eq!(format!("{code:?}"), "Code");
}

#[test]
fn a_controller_speaks_only_to_the_robot_it_knows_and_files_arrive_whole() {
    let (adult, robot) = (StaticSecret::random(), StaticSecret::random());
    let file: Vec<u8> = (0..10_000_u32).map(|byte| byte as u8).collect();
    let run = |expected: Identity, limit: usize| {
        let (near, far) = wire();
        thread::scope(|scope| {
            let robot = scope.spawn(|| {
                let far = far;
                let mut channel = Channel::answer(&far, &robot)?;
                assert_eq!(channel.peer(), Identity::of(&adult));
                channel.receive::<Request>(limit)
            });
            let sent = Channel::call(&near, &adult, expected)
                .and_then(|mut channel| channel.send(&Request::Notices, &file));
            drop(near);
            (sent, robot.join().unwrap())
        })
    };
    let (sent, received) = run(Identity::of(&robot), file.len());
    sent.unwrap();
    let (request, bytes) = received.unwrap();
    assert!(matches!(request, Request::Notices));
    assert_eq!(bytes, file);
    let (_, oversized) = run(Identity::of(&robot), file.len() - 1);
    assert!(matches!(oversized, Err(Error::Link)));
    let (sent, received) = run(Identity::of(&StaticSecret::random()), file.len());
    assert!(sent.is_err() && received.is_err());
}

#[test]
fn every_visit_announces_a_known_purpose() {
    for purpose in [
        Purpose::Voice(Route::Lan),
        Purpose::Voice(Route::Tailscale),
        Purpose::Control,
        Purpose::Pairing,
        Purpose::Invitation,
    ] {
        let mut bytes = Vec::new();
        purpose.announce(&mut bytes).unwrap();
        assert_eq!(Purpose::hear(bytes.as_slice()), Ok(purpose));
    }
    assert_eq!(Purpose::hear([9].as_slice()), Err(Error::Link));
}

#[test]
fn a_rehearsal_sends_the_signed_voice_through_the_real_exchange() {
    let package = Package::verify(QUIZ).unwrap();
    let (mut host, mut target) = connect(LAN);
    let (action, recording) =
        Recording::rehearsal(&package, LAN, TargetCapabilities::full_robot()).unwrap();
    let mut bytes = Vec::new();
    target.send(action, "", &recording, &mut bytes).unwrap();
    let mut heard = host.receive(bytes.as_slice()).unwrap();
    assert!(heard.samples.len() > 16_000);
    assert!(heard.samples.iter().any(|sample| sample.abs() > 2_000));
    let Action::RequestHostTurn(turn) = heard.action else {
        panic!("expected a question")
    };
    let engine = Host::new(
        Heard {
            words: "le chaton",
            uncertain: false,
        },
        Choose(Ok(0)),
    );
    let module = Module::from_package(&package, turn.context, "").unwrap();
    let decision = engine
        .start()
        .unwrap()
        .turn(turn, &module, heard.input(), &Cancel::default());
    let frame = host.reply(heard.action, decision).unwrap();
    assert!(matches!(
        target.result(&frame),
        Ok(Event::HostProposal(proposal)) if proposal.verdict == Verdict::CorrectAnswer
    ));
}

#[test]
fn a_relay_that_changes_one_byte_breaks_the_channel() {
    struct Relay<'a>(&'a TcpStream, usize);
    impl Read for Relay<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buffer)
        }
    }
    impl Write for Relay<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let mut bytes = bytes.to_vec();
            self.1 += 1;
            if self.1 == 4 {
                bytes[0] ^= 1;
            }
            self.0.write_all(&bytes)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (near, far) = wire();
    let (adult, robot) = (StaticSecret::random(), StaticSecret::random());
    let target = Identity::of(&robot);
    thread::scope(|scope| {
        let robot = scope.spawn(move || {
            let mut channel = Channel::answer(&far, &robot)?;
            channel.receive::<Request>(0).map(|_| ())
        });
        let mut channel = Channel::call(Relay(&near, 0), &adult, target).unwrap();
        channel.send(&Request::Status, &[]).unwrap();
        assert_eq!(robot.join().unwrap(), Err(Error::Link));
    });
}
