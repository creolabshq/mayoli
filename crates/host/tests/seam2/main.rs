#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use mayoli_host::models::Model;
use mayoli_host::{Error, Host};

#[test]
fn only_one_game_can_hold_the_engines() {
    let host = Host::new((), ());
    let game = host.start().unwrap();
    assert_eq!(host.start().err(), Some(Error::Busy));
    assert_eq!(Error::Busy.to_string(), "Hôte déjà occupé");
    drop(game);
    assert!(host.start().is_ok());
}

#[test]
fn a_truncated_or_modified_model_never_reaches_an_engine() {
    let model = Model {
        name: "",
        url: "",
        size: 3,
        sha256: [0; 32],
    };
    for bytes in [b"ab".as_slice(), b"abc", b"abcd"] {
        assert_eq!(model.verify(bytes), Err(Error::InvalidModel));
    }
}

#[path = "../../../core/tests/support/mod.rs"]
pub mod support;
use support::voice;
#[path = "../../../modules/tests/support/mod.rs"]
pub mod games;
mod signed;

use mayoli_core::{
    ASK_REPEAT_UNCLEAR, Action, Command, Effect, Event, HostTurnRequest, PhaseKind, Verdict,
};
use mayoli_host::{Cancel, Input, Judge, Module, Transcriber, Transcript};
use support::SimulatedTarget;

struct NoSpeech;

impl Transcriber for NoSpeech {
    fn french(&mut self, _: &[i16], _: &Cancel) -> Result<Transcript, Error> {
        Err(Error::OutOfMemory)
    }
}

struct Choose(Result<u8, Error>);

impl Judge for Choose {
    fn choose(&mut self, _: &str, _: &str, _: u8, _: &Cancel) -> Result<u8, Error> {
        self.0
    }
}

fn capture(target: &mut SimulatedTarget) -> HostTurnRequest {
    let listen_id = target.active_listen_id();
    target.step(Event::SpeechCaptured { listen_id });
    target.settle_adapter();
    target.host_requests.pop().unwrap()
}

fn question() -> (SimulatedTarget, HostTurnRequest) {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    let request = capture(&mut target);
    (target, request)
}

fn paused() -> (SimulatedTarget, Action) {
    let mut target = SimulatedTarget::v1_robot();
    target.boot_and_start_quiz();
    target.submit_turn(
        Verdict::Command(Command::Pause),
        &[
            Effect::EnterPause,
            Effect::Speak {
                reply: mayoli_core::PAUSED_PROMPT,
            },
        ],
    );
    let listen_id = target.active_listen_id();
    let step = target.dispatch(Event::SpeechCaptured { listen_id });
    target.settle_adapter();
    let action = step
        .actions
        .iter()
        .copied()
        .find(|action| matches!(action, Action::RequestPauseCommand { .. }))
        .unwrap();
    (target, action)
}

#[test]
fn the_model_alone_decides_and_the_core_alone_scores() {
    let (mut target, request) = question();
    let module = Module::quiz(request.context).unwrap();
    let host = Host::new(NoSpeech, Choose(Ok(0)));
    let mut game = host.start().unwrap();
    let mut words = String::from("Pas un chaton");
    let proposal = game
        .turn(
            request,
            &module,
            Input::text(&mut words),
            &Cancel::default(),
        )
        .unwrap();
    assert!(words.as_bytes().iter().all(|&b| b == 0));
    assert_eq!(proposal.verdict, Verdict::CorrectAnswer);
    assert_eq!(target.snapshot().score, 0);
    let mut report = Report::default();
    report.check(&mut target, proposal, Some(Verdict::AskClarification), None);
    assert_eq!(report.verdict, 1);
    assert_eq!(report.effects, 0);
    assert_eq!((report.transcription, report.missing), (0, 0));
    assert_eq!(target.snapshot().score, 1);
}

struct Heard {
    words: &'static str,
    uncertain: bool,
}

impl Transcriber for Heard {
    fn french(&mut self, _: &[i16], _: &Cancel) -> Result<Transcript, Error> {
        Ok(Transcript {
            words: String::from(self.words).into(),
            uncertain: self.uncertain,
        })
    }
}

#[test]
fn incomplete_speech_cannot_score_or_request_confirmation() {
    for (words, uncertain, input) in [
        (
            "chaton",
            false,
            Input::Audio {
                samples: &mut [1; 16],
                clipped: true,
            },
        ),
        ("chaton", true, Input::audio(&mut [1; 16])),
        (" …", false, Input::audio(&mut [1; 16])),
        ("", false, Input::text(&mut "  ".to_owned())),
    ] {
        let host = Host::new(Heard { words, uncertain }, Choose(Ok(0)));
        let (mut target, request) = question();
        let proposal = host
            .start()
            .unwrap()
            .turn(
                request,
                &Module::quiz(request.context).unwrap(),
                input,
                &Cancel::default(),
            )
            .unwrap();
        target.step(Event::HostProposal(proposal));
        let state = target.snapshot();
        assert_eq!(
            (state.score, state.attempts_used, state.hints_used),
            (0, 0, 0)
        );
        assert_eq!(state.current_question, request.context.current_question);
        assert!(!state.awaiting_confirmation);
        assert_eq!(proposal.verdict, Verdict::AskRepeatUnclear);
    }
}

#[test]
fn an_unsafe_repeat_is_not_a_fallback_for_empty_speech() {
    let (_, request) = question();
    let mut module = Module::new("A = répéter".into(), "test".into());
    module
        .add(
            'A',
            Verdict::AskRepeatUnclear,
            &[
                Effect::Speak {
                    reply: ASK_REPEAT_UNCLEAR,
                },
                Effect::AdvanceQuestion,
            ],
        )
        .unwrap();
    let host = Host::new(NoSpeech, Choose(Ok(0)));
    assert_eq!(
        host.start().unwrap().turn(
            request,
            &module,
            Input::text(&mut String::new()),
            &Cancel::default()
        ),
        Err(Error::InvalidInput)
    );
}

#[test]
fn cancellation_memory_failure_and_malformed_choices_wipe_the_exchange() {
    let (_, request) = question();
    let module = Module::quiz(request.context).unwrap();
    let host = Host::new(NoSpeech, Choose(Ok(255)));
    let mut game = host.start().unwrap();
    let cancel = Cancel::default();
    let mut audio = [123; 2048];
    assert_eq!(
        game.turn(request, &module, Input::audio(&mut audio), &cancel),
        Err(Error::OutOfMemory)
    );
    assert_eq!(audio, [0; 2048]);
    for expected in [Error::Malformed, Error::Interrupted] {
        let mut words = String::from("secret");
        assert_eq!(
            game.turn(request, &module, Input::text(&mut words), &cancel),
            Err(expected)
        );
        assert!(words.as_bytes().iter().all(|&b| b == 0));
        cancel.interrupt();
    }
}

#[test]
fn an_interruption_during_inference_discards_even_a_valid_choice() {
    struct Interrupted;
    impl Judge for Interrupted {
        fn choose(&mut self, _: &str, _: &str, _: u8, cancel: &Cancel) -> Result<u8, Error> {
            cancel.interrupt();
            Ok(0)
        }
    }

    let (_, request) = question();
    let host = Host::new(NoSpeech, Interrupted);
    let mut game = host.start().unwrap();
    let mut text = String::from("chaton");
    assert_eq!(
        game.turn(
            request,
            &Module::quiz(request.context).unwrap(),
            Input::text(&mut text),
            &Cancel::default(),
        ),
        Err(Error::Interrupted)
    );
    assert!(text.as_bytes().iter().all(|&b| b == 0));
}

#[cfg(any(feature = "native", feature = "embedded"))]
mod local;

mod link;

#[derive(Debug, Default)]
struct Report {
    transcription: usize,
    missing: usize,
    unclassified: usize,
    verdict: usize,
    effects: usize,
}

impl Report {
    fn check(
        &mut self,
        target: &mut SimulatedTarget,
        proposal: mayoli_core::HostProposal,
        expected: Option<Verdict>,
        reply: Option<mayoli_core::ReplyId>,
    ) {
        match expected {
            Some(verdict) => self.verdict += usize::from(verdict != proposal.verdict),
            None => self.unclassified += 1,
        }
        let before = target.snapshot();
        let step = target.dispatch(Event::HostProposal(proposal));
        let after = target.snapshot();
        let missed_reply = reply.is_some_and(|id| {
            !proposal
                .effects
                .contains(&mayoli_core::Effect::Speak { reply: id })
        });
        let expected_score = before.score + u16::from(proposal.verdict == Verdict::CorrectAnswer);
        let unexpected_point = after.score != expected_score;
        self.effects += usize::from(step.notice.is_some() || missed_reply || unexpected_point);
    }
}
