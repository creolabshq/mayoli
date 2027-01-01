use mayoli_core::{
    MicState, PhaseKind, QUESTION_CAT, QUESTION_DOG, QuestionId, SpokenPrompt, TurnStageKind,
    confirm_correct, give_hint,
};
use mayoli_k151::display::Place;
use mayoli_k151::vault::ROOM;
use mayoli_modules::{Package, quiz::Gesture};
use mayoli_setup::adult::{Command, Pairing, Reach};
use mayoli_setup::{Network, Trial, Trouble};

use crate::computer::{Computer, Relay};
use crate::house::{HEAD, House, WIFI_PASSWORD};
use crate::phone::{
    House as _, Phone, QUIZ, Result, authorize, echo, fingerprint, install, invite, lock, recall,
    set_wifi,
};

const A: &[u8] = include_bytes!("../../../../crates/modules/tests/echo/a.mayoli");
const B: &[u8] = include_bytes!("../../../../crates/modules/tests/echo/b.mayoli");

pub fn with_voice(network: Network) -> Result<(House, Phone, Computer)> {
    let (house, phone) = House::adopted()?;
    let computer = lend_voice(&house, &phone, network, &[QUIZ])?;
    Ok((house, phone, computer))
}

pub fn lend_voice(
    house: &House,
    phone: &Phone,
    network: Network,
    games: &[&[u8]],
) -> Result<Computer> {
    let mut computer = Computer::default();
    invite(phone, house, &computer.secret, "Ordinateur du salon")?;
    let link = authorize(phone, house, network)?;
    computer.attend(house.hosts, house.key().0.into(), link, games);
    house.until(|state| state.connected == Some(link));
    Ok(computer)
}

pub fn answer(house: &House, computer: &Computer, words: &'static str, letter: char) {
    house.speak();
    house.until(|state| state.stage == TurnStageKind::AwaitingHost);
    computer.understands(words, letter);
    house.until(|state| state.stage != TurnStageKind::AwaitingHost);
}

pub fn start_quiz(house: &House, computer: &Computer) -> Option<QuestionId> {
    house.wave();
    answer(house, computer, "oui", 'A');
    let asked = house.until(|state| state.stage == TurnStageKind::Listening);
    asked.current_question
}

fn import(phone: &Phone, file: &[u8]) -> Result {
    let path = phone.write("jeu.mayoli", file)?;
    assert_eq!(phone.ask(Command::Import { path })?.trouble, None);
    Ok(())
}

#[test]
fn a_family_adopts_mayoli_on_its_own_wifi_then_finds_it_at_home() -> Result {
    let mut house = House::new()?;
    let phone = Phone::new()?;
    phone.pair(&house, "000000")?;
    let early = phone.wait(|state| matches!(state.pairing, Some(Pairing::Failed(_))))?;
    assert_eq!(early.pairing, Some(Pairing::Failed(Trouble::Gesture)));

    let code = house.code()?;
    let Some(Place::Hotspot { name, password }) = house.place() else {
        return Err("no temporary Wi-Fi on the screen".into());
    };
    assert_eq!(house.room().hotspot, Some((name.clone(), password.clone())));
    assert!(name.starts_with("Mayoli-") && password.len() == 10);
    *lock(&phone.vault.hotspot) = password.clone();
    let joined = phone.ask(Command::JoinRobotWifi { password })?;
    assert_eq!(joined.trouble, None);
    phone.pair(&house, &code)?;
    phone.online(&house)?;
    assert_eq!(house.screen(), None);

    let refused = phone.ask(set_wifi(&house, "faux"))?;
    assert_eq!(refused.trouble, Some(Trouble::Wifi));
    assert!(house.room().hotspot.is_some());
    let accepted = phone.ask(set_wifi(&house, WIFI_PASSWORD))?;
    assert_eq!(accepted.trouble, None);
    house.jump_to(house.now() + 29_000);
    assert!(house.room().hotspot.is_some());
    house.jump_to(house.now() + 1_000);
    assert_eq!(house.room().hotspot, None);

    let stranger = Phone::new()?;
    stranger.pair(&house, &code)?;
    stranger.wait(|state| state.pairing == Some(Pairing::Failed(Trouble::Gesture)))?;
    house.code()?;
    assert_eq!(house.place(), Some(Place::Home(house.adults.to_string())));
    assert_eq!(house.room().hotspot, None);

    house.restart()?;
    let phone = phone.restart()?;
    phone.robot(&house, |robot| robot.reach == Reach::Online)?;
    Ok(())
}

#[test]
fn a_test_phrase_crosses_each_authorized_route() -> Result {
    for network in [Network::Lan, Network::Tailscale] {
        let (house, phone, computer) = with_voice(network)?;
        computer.understands("chaton", 'A');
        phone.ask(Command::Rehearse { robot: house.key() })?;
        let status = phone.status(&house, |status| status.trial != Some(Trial::Running))?;
        assert_eq!(status.trial, Some(Trial::Passed));
        assert_eq!(status.answering, Some(network));
        assert!(!house.room().mic);
    }
    Ok(())
}

#[test]
fn a_child_plays_the_five_questions_with_the_written_cases() -> Result {
    let (house, phone, computer) = with_voice(Network::Lan)?;
    assert_eq!(start_quiz(&house, &computer), Some(QUESTION_CAT));
    let attempts = house.state().attempts_remaining;

    answer(&house, &computer, "un chiot", 'B');
    let state = house.until(|state| state.stage == TurnStageKind::Listening);
    assert_eq!((state.attempts_remaining, state.score), (attempts - 1, 0));
    assert_eq!(state.current_question, Some(QUESTION_CAT));
    let quiz = Package::verify(QUIZ)?;
    let clip = |reply| -> Result<Vec<u8>> {
        let prompt = SpokenPrompt::Reply(reply);
        Ok(quiz
            .playback(prompt, Gesture::Character)?
            .collect::<Vec<_>>()
            .concat())
    };
    let hint = give_hint(QUESTION_CAT).ok_or("no hint")?;
    assert!(house.room().said.contains(&clip(hint)?));

    for (words, letter) in [("chabidou", 'E'), ("raconte-moi une histoire", 'F')] {
        answer(&house, &computer, words, letter);
        let state = house.until(|state| state.stage == TurnStageKind::Listening);
        assert_eq!((state.attempts_remaining, state.score), (attempts - 1, 0));
        assert_eq!(state.current_question, Some(QUESTION_CAT));
    }

    answer(&house, &computer, "un chaton", 'A');
    let state = house.until(|state| state.stage == TurnStageKind::Listening);
    assert_eq!((state.score, state.question_index), (1, 1));
    assert_eq!(state.current_question, Some(QUESTION_DOG));
    let bravo = confirm_correct(QUESTION_CAT).ok_or("no reply")?;
    assert!(house.room().said.contains(&clip(bravo)?));
    assert!(phone.status(&house, |status| status.listening)?.playing);

    for _ in 1..5 {
        answer(&house, &computer, "le bon bébé", 'A');
    }
    let state = house.until(|state| state.stage == TurnStageKind::Listening);
    assert_eq!((state.phase, state.score), (PhaseKind::OfferReplay, 5));
    answer(&house, &computer, "non", 'B');
    let state = house.until(|state| state.phase == PhaseKind::Resting);
    assert_eq!(state.mic, MicState::Off);
    assert!(!house.room().mic);
    house.until(|state| state.connected.is_some());
    Ok(())
}

#[test]
fn a_cut_transfer_leaves_the_first_game_playable_until_its_update_arrives_whole() -> Result {
    let (house, phone) = (House::new()?, Phone::new()?);
    let relay = Relay::to(house.adults)?;
    house.room().home = Some(relay.address);
    house.adopt(&phone)?;
    let computer = lend_voice(&house, &phone, Network::Lan, &[QUIZ, A, B])?;
    import(&phone, A)?;
    import(&phone, B)?;
    phone.ask(install(&house, A)?)?;
    phone.installed(&house, "echo")?;
    phone.ask(Command::ChooseNext {
        robot: house.key(),
        game: "echo".to_owned(),
    })?;

    relay.cut_after(100_000);
    phone.ask(install(&house, B)?)?;
    phone.robot(&house, |robot| robot.reach == Reach::Offline)?;
    assert!(relay.is_cut());
    house.wave();
    house.speak();
    assert_eq!(house.playing(), Some(("echo".to_owned(), 1)));
    house.hold(HEAD, 1_100);
    assert_eq!(house.playing(), None);

    relay.repair();
    phone.status(&house, |status| {
        status.games.iter().any(|game| game.version == 2)
    })?;
    house.until(|state| state.connected.is_some());
    house.wave();
    house.speak();
    assert_eq!(house.playing(), Some(("echo".to_owned(), 2)));
    drop(computer);
    Ok(())
}

#[test]
fn an_installation_interrupts_the_invitation_to_play() -> Result {
    let (house, phone) = (House::new()?, Phone::new()?);
    house.room().long_speech = true;
    house.beat();
    house.adopt(&phone)?;
    assert!(house.room().speaking);
    house.room().long_speech = false;
    import(&phone, A)?;
    assert_eq!(phone.ask(install(&house, A)?)?.trouble, None);
    phone.installed(&house, "echo")?;
    assert!(!house.room().speaking);
    Ok(())
}

#[test]
fn imported_games_never_get_the_room_of_the_supplied_quiz() -> Result {
    let (house, phone) = House::adopted()?;
    let quiz = phone.installed(&house, "bebes-animaux")?;
    phone.ask(Command::RemoveGame {
        robot: house.key(),
        game: quiz.id,
    })?;
    let status = phone.status(&house, |status| status.games.is_empty())?;
    assert_eq!(usize::try_from(status.limits.free)?, ROOM);
    Ok(())
}

#[test]
fn a_game_computes_within_its_fuel_and_goes_on_without_the_text_beyond() -> Result {
    let game = echo(1, 4, true)?;
    for (fuel, computes) in [(10_000, true), (1, false)] {
        let (house, phone) = (House::with_fuel(fuel)?, Phone::new()?);
        house.adopt(&phone)?;
        import(&phone, &game)?;
        phone.ask(install(&house, &game)?)?;
        phone.installed(&house, "echo")?;
        phone.ask(Command::ChooseNext {
            robot: house.key(),
            game: "echo".to_owned(),
        })?;
        let computer = lend_voice(&house, &phone, Network::Lan, &[&game])?;
        house.wave();
        answer(&house, &computer, "bonjour", 'A');
        let computed = computer.computed().ok_or("no question")?;
        assert_eq!(computed.is_empty(), !computes);
        house.until(|state| state.phase == PhaseKind::Resting);
    }
    Ok(())
}

#[test]
fn a_recall_stops_the_game_at_once_and_holds_after_an_offline_restart() -> Result {
    let (mut house, phone, computer) = with_voice(Network::Lan)?;
    start_quiz(&house, &computer);
    assert!(house.room().mic);
    house.isolate();
    phone.robot(&house, |robot| robot.reach == Reach::Offline)?;
    let phone = phone.update(recall(3, fingerprint(QUIZ)?)?)?;
    phone.robot(&house, |robot| robot.recall_pending)?;
    assert!(house.playing().is_some());

    house.return_home()?;
    phone.robot(&house, |robot| {
        robot.reach == Reach::Online && !robot.recall_pending
    })?;
    assert_eq!(house.playing(), None);
    assert!(!house.room().mic);

    let old = phone.update(recall(2, fingerprint(A)?)?)?;
    old.robot(&house, |robot| robot.reach == Reach::Online)?;
    house.restart()?;
    house.isolate();
    house.wave();
    assert_eq!(house.playing(), None);
    let robot = house.mayoli().robot();
    let quiz = robot.next_slot();
    assert!(quiz.is_none());
    Ok(())
}
