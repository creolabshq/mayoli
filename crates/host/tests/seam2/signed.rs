use super::{
    Choose, Heard, NoSpeech,
    games::{ADULT, capture, computing, dispatch, echo_slot, settle},
    link,
};
use mayoli_core::{Action, Effect, Event, MicState, ReplyId, SpokenPrompt, StepNotice, Verdict};
use mayoli_host::{Cancel, Error, Host, Input, Module, link::Recording};
use mayoli_modules::{Answer, Package};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn quiz() -> Result<Package<'static>> {
    Ok(Package::verify(std::fs::read(
        "../../modules/bebes-animaux/quiz.mayoli",
    )?)?)
}

#[cfg(any(feature = "native", feature = "embedded"))]
#[test]
fn the_local_judge_plays_the_signed_quiz() -> Result {
    let quiz = quiz()?;
    super::local::check_quiz(|context| Module::from_package(&quiz, context, ""))?;
    Ok(())
}

#[cfg(any(feature = "native", feature = "embedded"))]
#[test]
fn the_local_judge_plays_both_signed_variants() -> Result {
    let host = Host::new(NoSpeech, super::local::judge());
    let mut slot = echo_slot()?;
    for (file, words) in [
        ("a", &["chat", "chien"][..]),
        ("b", &["chat", "chat", "chien", "chien", "chat"][..]),
    ] {
        let mut game = host.start()?;
        let bytes = std::fs::read(format!("../modules/tests/echo/{file}.mayoli"))?;
        slot.install(ADULT, bytes, |_, _| Ok(()))?;
        dispatch(&mut slot, Event::WakeGesture)?;
        for &word in words {
            let request = capture(&mut slot)?;
            let module = Module::from_package(
                slot.active().ok_or(Error::InvalidInput)?,
                request.context,
                "",
            )?;
            let proposal = game.turn(
                request,
                &module,
                Input::text(&mut word.to_owned()),
                &Cancel::default(),
            )?;
            let index = u8::from(word == "chien");
            assert_eq!(proposal.verdict, Verdict::Dialogue(Answer::Word(index)));
            dispatch(&mut slot, Event::HostProposal(proposal))?;
        }
        assert_eq!(slot.snapshot().games_completed, 1);
        assert_eq!(slot.snapshot().mic, MicState::Off);
    }
    Ok(())
}

#[test]
fn signed_dialogue_survives_the_authenticated_round_trip_without_quiz_effects() -> Result {
    let mut slot = echo_slot()?;
    slot.install(
        ADULT,
        std::fs::read("../modules/tests/echo/b.mayoli")?,
        |_, _| Ok(()),
    )?;
    dispatch(&mut slot, Event::WakeGesture)?;
    let (mut host, mut target) = link::connect(super::voice::LAN);
    for (clipped, index, expected) in [
        (false, 0, Answer::Word(0)),
        (true, 0, Answer::Unclear),
        (false, 3, Answer::Stop),
    ] {
        let request = capture(&mut slot)?;
        let recording = Recording::new(
            slot.active_core().ok_or(Error::InvalidInput)?,
            request.listen_id,
            vec![7; 320].into(),
            clipped,
        )?;
        let action = Action::RequestHostTurn(request);
        let mut relay = Vec::new();
        target.send(action, "", &recording, &mut relay)?;
        let mut audio = host.receive(relay.as_slice())?;
        let Action::RequestHostTurn(turn) = audio.action else {
            return Err(Error::InvalidInput.into());
        };
        assert_eq!(turn.context, request.context);
        let module = Module::from_package(
            slot.active().ok_or(Error::InvalidInput)?,
            turn.context,
            &audio.computed,
        )?;
        let engines = Host::new(
            Heard {
                words: "chat",
                uncertain: false,
            },
            Choose(Ok(index)),
        );
        let proposal = engines
            .start()?
            .turn(turn, &module, audio.input(), &Cancel::default())?;
        assert_eq!(proposal.verdict, Verdict::Dialogue(expected));
        assert!(proposal.effects.is_empty());
        assert!(audio.samples.iter().all(|&sample| sample == 0));
        let mut forged = proposal;
        forged.effects.push(Effect::FinishToRest)?;
        assert_eq!(
            host.reply(audio.action, Ok(forged)),
            Err(Error::InvalidInput)
        );
        let frame = host.reply(audio.action, Ok(proposal))?;
        let event = target.result(&frame)?;
        let step = slot.handle(event).ok_or(Error::InvalidInput)?;
        recording.handle(&step);
        assert_eq!(
            target.send(action, "", &recording, &mut Vec::new()),
            Err(Error::Interrupted)
        );
        let spoken = settle(&mut slot, step)?;
        if expected == Answer::Stop {
            assert!(spoken.is_empty());
            assert_eq!(slot.snapshot().mic, MicState::Off);
        } else {
            assert_eq!(spoken, [SpokenPrompt::Reply(ReplyId(31))]);
            assert_eq!(slot.snapshot().dialogue_turn, Some(1));
        }
    }
    assert_eq!(slot.snapshot().games_completed, 0);
    Ok(())
}

#[test]
fn dialogue_rejects_extra_effects_and_retries_the_same_turn() -> Result {
    let mut slot = echo_slot()?;
    slot.install(
        ADULT,
        std::fs::read("../modules/tests/echo/a.mayoli")?,
        |_, _| Ok(()),
    )?;
    dispatch(&mut slot, Event::WakeGesture)?;
    let request = capture(&mut slot)?;
    let proposal = super::support::proposal(
        request.listen_id,
        request.attempt,
        Verdict::Dialogue(Answer::Word(1)),
        &[Effect::FinishToRest],
    );
    let retry = slot
        .handle(Event::HostProposal(proposal))
        .ok_or(Error::InvalidInput)?;
    assert!(matches!(
        retry.notice,
        Some(StepNotice::BatchRejected { .. })
    ));
    assert!(
        matches!(retry.actions.get(0), Some(Action::RequestHostTurn(r)) if r.context == request.context && r.attempt == mayoli_core::RequestAttempt::Retry)
    );
    Ok(())
}

#[test]
fn a_signed_calculation_reaches_only_the_judge() -> Result {
    struct Inspect(&'static str);
    impl mayoli_host::Judge for Inspect {
        fn choose(
            &mut self,
            instructions: &str,
            _: &str,
            _: u8,
            _: &Cancel,
        ) -> std::result::Result<u8, Error> {
            assert!(instructions.contains(self.0), "{instructions}");
            Ok(0)
        }
    }
    let source = Package::verify(std::fs::read("../modules/tests/echo/b.mayoli")?)?;
    let manifest = serde_json::from_slice(source.manifest_json())?;
    let tour = include_str!("../../../modules/examples/tour.wat");
    let endless = tour.replace("(i32.store8", "(loop (br 0)) (i32.store8");
    let longest = tour.replace(
        "(i64.const 7)",
        "(memory.fill (i32.const 0) (i32.const 97) (i32.const 1024)) (i64.const 1024)",
    );
    for (program, bytes, seen) in [
        (tour, 7, "Données calculées par le jeu : « tour 01 »."),
        (&longest, 1024, "aaaa »."),
        (&endless, 0, "Données calculées par le jeu : indisponibles."),
    ] {
        let mut slot = echo_slot()?;
        slot.install(ADULT, computing(&manifest, program)?, |_, _| Ok(()))?;
        dispatch(&mut slot, Event::WakeGesture)?;
        let request = capture(&mut slot)?;
        let computed = slot.compute(&request.context).unwrap_or_default();
        assert_eq!(computed.len(), bytes);
        let (mut host, mut target) = link::connect(super::voice::LAN);
        let recording = Recording::new(
            slot.active_core().ok_or(Error::InvalidInput)?,
            request.listen_id,
            vec![7; 320].into(),
            false,
        )?;
        let mut relay = Vec::new();
        target.send(
            Action::RequestHostTurn(request),
            &computed,
            &recording,
            &mut relay,
        )?;
        assert!(
            !relay
                .windows(4)
                .any(|part| part == b"tour" || part == b"aaaa")
        );
        let mut audio = host.receive(relay.as_slice())?;
        assert_eq!(*audio.computed, computed);
        let Action::RequestHostTurn(turn) = audio.action else {
            return Err(Error::InvalidInput.into());
        };
        let module = Module::from_package(
            slot.active().ok_or(Error::InvalidInput)?,
            turn.context,
            &audio.computed,
        )?;
        let heard = Heard {
            words: "chat",
            uncertain: false,
        };
        let proposal = Host::new(heard, Inspect(seen)).start()?.turn(
            turn,
            &module,
            audio.input(),
            &Cancel::default(),
        )?;
        let frame = host.reply(audio.action, Ok(proposal))?;
        dispatch(&mut slot, target.result(&frame)?)?;
        assert_eq!(slot.snapshot().dialogue_turn, Some(1));
    }
    Ok(())
}

#[test]
fn a_calculation_too_long_for_the_judge_is_dropped_before_the_turn_fails() -> Result {
    struct Narrow;
    impl mayoli_host::Judge for Narrow {
        fn choose(
            &mut self,
            instructions: &str,
            _: &str,
            _: u8,
            _: &Cancel,
        ) -> std::result::Result<u8, Error> {
            if instructions.contains("aaaa") {
                return Err(Error::InvalidInput);
            }
            assert!(instructions.contains("Données calculées par le jeu : indisponibles."));
            Ok(1)
        }
    }
    let source = Package::verify(std::fs::read("../modules/tests/echo/b.mayoli")?)?;
    let manifest = serde_json::from_slice(source.manifest_json())?;
    let tour = include_str!("../../../modules/examples/tour.wat");
    let mut slot = echo_slot()?;
    slot.install(ADULT, computing(&manifest, tour)?, |_, _| Ok(()))?;
    dispatch(&mut slot, Event::WakeGesture)?;
    let request = capture(&mut slot)?;
    let module = Module::from_package(
        slot.active().ok_or(Error::InvalidInput)?,
        request.context,
        &"a".repeat(1024),
    )?;
    let proposal = Host::new(NoSpeech, Narrow).start()?.turn(
        request,
        &module,
        Input::text(&mut "chien".to_owned()),
        &Cancel::default(),
    )?;
    assert_eq!(proposal.verdict, Verdict::Dialogue(Answer::Word(1)));
    Ok(())
}

#[test]
fn the_signed_quiz_supplies_the_rules_and_current_animal_to_the_judge() -> Result {
    struct Inspect;
    impl mayoli_host::Judge for Inspect {
        fn choose(
            &mut self,
            instructions: &str,
            _: &str,
            _: u8,
            _: &Cancel,
        ) -> std::result::Result<u8, Error> {
            assert!(instructions.contains("Juge seulement le choix final"));
            assert!(instructions.contains("chaton"));
            Ok(0)
        }
    }
    let quiz = quiz()?;
    let (mut target, request) = super::question();
    let module = Module::from_package(&quiz, request.context, "")?;
    let host = Host::new(NoSpeech, Inspect);
    let proposal = host.start()?.turn(
        request,
        &module,
        Input::text(&mut "chaton".to_owned()),
        &Cancel::default(),
    )?;
    target.step(Event::HostProposal(proposal));
    assert_eq!(target.snapshot().score, 1);
    Ok(())
}
