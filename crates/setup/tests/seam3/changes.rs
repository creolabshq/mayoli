use ed25519_dalek::SigningKey;
use mayoli_core::{Difficulty, Event};
use mayoli_modules::quiz::{DIALOGUE_REPLIES, Settings};
use mayoli_modules::{Hex, Package, Part, pack};
use mayoli_setup::adult::{Change, Command, Offer, Plan, Reach};
use mayoli_setup::{Network, Trouble};
use serde_json::json;

use crate::Result;
use crate::host::authorize;
use crate::phone::{Home, Phone, QUIZ, home_wifi};
use crate::support::lock;

pub fn echo(version: u32, author: u8, computes: bool) -> Result<Vec<u8>> {
    let mut replies = vec![json!({"id": 30, "text": "Bonjour !"})];
    for id in DIALOGUE_REPLIES {
        replies.push(json!({"id": id.raw(), "text": "Annonce"}));
    }
    let manifest = json!({
        "contract": if computes { 2 } else { 1 },
        "id": "echo", "version": version, "title": "Écho", "author": "Camille",
        "changes": "Nouveaux mots", "minimum_age": 5, "language": "fr", "reading_required": false,
        "hardware": "Micro, haut-parleur, repère d’écoute et hôte local",
        "rules": "Répète le mot.",
        "capabilities": {"voice_input": "required", "voice_output": "required",
            "listening_indicator": "required", "head_motion": "voice"},
        "game": {"dialogue": {"words": ["bonjour"], "turns": [{"prompt": 30, "next": [null]}]}},
        "replies": replies
    });
    let program = wat::parse_str(include_str!("../../../modules/examples/tour.wat"))?;
    let key = SigningKey::from_bytes(&[author; 32]);
    Ok(pack(&key, &manifest.to_string(), |part| {
        Ok(match part {
            Part::Compute => program.clone(),
            Part::Reply(_) => vec![20; 40_000],
        })
    })?)
}

pub fn fingerprint(file: &[u8]) -> Result<Hex> {
    Ok(Hex(Package::verify(file)?.fingerprint()))
}

pub fn install(home: &Home, file: &[u8]) -> Result<Command> {
    Ok(Command::Install {
        robot: home.key(),
        fingerprint: fingerprint(file)?,
    })
}

fn remove(home: &Home, game: &str) -> Command {
    Command::RemoveGame {
        robot: home.key(),
        game: game.to_owned(),
    }
}

fn import(phone: &Phone, file: &[u8]) -> Result<Hex> {
    let path = phone.write("fichier-reçu.mayoli", file)?;
    let state = phone.ask(Command::Import { path })?;
    assert_eq!(state.trouble, None);
    fingerprint(file)
}

fn only_change(phone: &Phone, home: &Home) -> Result<Change> {
    let mut changes = phone.robot(home, |robot| robot.changes.len() == 1)?.changes;
    Ok(changes.pop().ok_or(Trouble::Changed)?)
}

fn failed_change(phone: &Phone, home: &Home, trouble: Trouble) -> Result<Change> {
    phone.robot(home, |robot| {
        robot.changes.iter().any(|c| c.trouble == Some(trouble))
    })?;
    only_change(phone, home)
}

fn offer(phone: &Phone, home: &Home, fingerprint: Hex) -> Result<Offer> {
    let state = phone.robot(home, |robot| {
        robot
            .offers
            .iter()
            .any(|offer| offer.fingerprint == fingerprint)
    })?;
    let mut offers = state.offers.into_iter();
    Ok(offers
        .find(|offer| offer.fingerprint == fingerprint)
        .ok_or(Trouble::File)?)
}

fn apply(home: &Home, change: u32, stop: bool) -> Command {
    Command::Apply {
        robot: home.key(),
        change,
        stop,
    }
}

fn paired() -> Result<(Home, Phone)> {
    let (home, phone) = (Home::new()?, Phone::new()?);
    home.joined_by(&phone)?;
    Ok((home, phone))
}

#[test]
fn the_supplied_quiz_and_an_imported_game_reach_the_robot_byte_for_byte() -> Result {
    let (home, phone) = paired()?;
    let state = phone.state()?;
    let quiz = state.library.first().ok_or(Trouble::File)?;
    assert!(quiz.bundled && quiz.id == "bebes-animaux" && quiz.report_url.is_some());

    let file = echo(1, 4, true)?;
    let imported = import(&phone, &file)?;
    let phone = phone.restart()?;
    let state = phone.state()?;
    let sheet = state
        .library
        .iter()
        .find(|sheet| sheet.fingerprint == imported);
    let sheet = sheet.ok_or(Trouble::File)?;
    assert!(sheet.computes && !sheet.bundled);
    assert_eq!((sheet.author.as_str(), sheet.minimum_age), ("Camille", 5));

    phone.online(&home)?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.ask(install(&home, &file)?)?;
    assert_eq!(phone.installed(&home, "echo")?.author_key, sheet.author_key);
    let flash = lock(&home.flash);
    assert_eq!(
        flash.games.get("bebes-animaux").map(Vec::as_slice),
        Some(QUIZ)
    );
    assert_eq!(flash.games.get("echo"), Some(&file));
    Ok(())
}

#[test]
fn a_damaged_or_foreign_file_never_enters_the_library() -> Result {
    let phone = Phone::new()?;
    let mut damaged = echo(1, 4, false)?;
    damaged[90] ^= 1;
    for (file, trouble) in [
        (damaged.as_slice(), Trouble::Damaged),
        (b"bonjour".as_slice(), Trouble::Damaged),
        (vec![0; 9_000_000].as_slice(), Trouble::Size),
    ] {
        let path = phone.write("reçu", file)?;
        let state = phone.ask(Command::Import { path })?;
        assert_eq!(state.trouble, Some(trouble));
        assert_eq!(state.library.len(), 1);
    }
    Ok(())
}

#[test]
fn an_update_keeps_its_author_and_replaces_only_an_older_version() -> Result {
    let (home, phone) = paired()?;
    let (first, second) = (echo(1, 4, false)?, echo(2, 4, false)?);
    let stranger = echo(3, 5, false)?;
    for file in [&first, &second, &stranger] {
        import(&phone, file)?;
    }
    phone.ask(install(&home, &first)?)?;
    phone.installed(&home, "echo")?;
    assert_eq!(
        offer(&phone, &home, fingerprint(&stranger)?)?.trouble,
        Some(Trouble::Author)
    );
    let refused = phone.ask(install(&home, &stranger)?)?;
    assert_eq!(refused.trouble, Some(Trouble::Author));

    phone.ask(install(&home, &second)?)?;
    phone.status(&home, |status| {
        status.games.iter().any(|game| game.version == 2)
    })?;
    let robot = phone.robot(&home, |robot| {
        robot
            .offers
            .iter()
            .any(|offer| offer.trouble == Some(Trouble::Version))
    })?;
    assert!(robot.changes.is_empty());
    assert_eq!(lock(&home.flash).games.get("echo"), Some(&second));
    Ok(())
}

#[test]
fn a_change_waits_for_the_end_of_the_game_or_for_the_adult() -> Result {
    let (home, phone) = paired()?;
    let link = authorize(&phone, &home, Network::Lan)?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.installed(&home, "bebes-animaux")?;
    home.play(link)?;
    phone.status(&home, |status| status.listening)?;

    phone.ask(remove(&home, "bebes-animaux"))?;
    let change = only_change(&phone, &home)?;
    assert_eq!(change.trouble, None);
    phone.ask(Command::Cancel {
        robot: home.key(),
        change: change.id,
    })?;
    phone.robot(&home, |robot| robot.changes.is_empty())?;

    let file = echo(1, 4, false)?;
    import(&phone, &file)?;
    phone.ask(install(&home, &file)?)?;
    only_change(&phone, &home)?;
    home.event(Event::StopGesture)?;
    phone.installed(&home, "echo")?;

    home.play(link)?;
    phone.status(&home, |status| status.listening)?;
    phone.ask(remove(&home, "echo"))?;
    let change = only_change(&phone, &home)?;
    phone.prompts();
    phone.ask(apply(&home, change.id, true))?;
    let status = phone.status(&home, |status| status.games.len() == 1)?;
    assert!(!status.playing);
    assert_eq!(phone.prompts().len(), 1);
    Ok(())
}

#[test]
fn offline_changes_stay_visible_survive_a_restart_and_apply_at_the_next_meeting() -> Result {
    let (mut home, phone) = paired()?;
    phone.ask(home_wifi(&home))?;
    let link = authorize(&phone, &home, Network::Lan)?;
    home.switch_off();
    phone.robot(&home, |robot| robot.reach == Reach::Offline)?;
    phone.ask(Command::Revoke {
        robot: home.key(),
        host: link.host.0,
        network: Network::Lan,
    })?;
    phone.ask(install(&home, QUIZ)?)?;
    let phone = phone.restart()?;
    let robot = phone.robot(&home, |robot| robot.changes.len() == 2)?;
    assert!(robot.status.is_some_and(|status| status.routes.lan));

    home.switch_on()?;
    let status = phone.status(&home, |status| {
        status.games.len() == 1 && !status.routes.lan
    })?;
    assert_eq!(status.host, Some(link.host.0));
    phone.robot(&home, |robot| robot.changes.is_empty())?;
    Ok(())
}

#[test]
fn a_change_prepared_for_another_version_asks_the_adult_again() -> Result {
    let (mut home, phone) = paired()?;
    phone.ask(home_wifi(&home))?;
    let other = Phone::new()?;
    other.pair(&home, &home.gesture()?)?;
    let status = phone.status(&home, |status| status.candidate.is_some())?;
    phone.ask(Command::Approve {
        robot: home.key(),
        key: status.candidate.ok_or(Trouble::Outdated)?.key,
    })?;
    other.online(&home)?;
    other.ask(home_wifi(&home))?;
    let (first, third) = (echo(1, 4, false)?, echo(3, 4, false)?);
    import(&other, &first)?;
    import(&phone, &third)?;

    home.switch_off();
    phone.robot(&home, |robot| robot.reach == Reach::Offline)?;
    phone.ask(install(&home, &third)?)?;
    phone.set_visible(false)?;
    home.switch_on()?;
    other.online(&home)?;
    other.ask(install(&home, &first)?)?;
    other.installed(&home, "echo")?;

    phone.set_visible(true)?;
    let change = failed_change(&phone, &home, Trouble::Changed)?;
    assert!(matches!(change.plan, Plan::Install { expected: None, .. }));
    phone.ask(apply(&home, change.id, false))?;
    phone.status(&home, |status| {
        status.games.iter().any(|game| game.version == 3)
    })?;
    Ok(())
}

#[test]
fn a_failed_first_launch_or_a_full_robot_keeps_the_installed_version() -> Result {
    let (home, phone) = paired()?;
    let (first, second) = (echo(1, 4, false)?, echo(2, 4, false)?);
    import(&phone, &first)?;
    import(&phone, &second)?;
    phone.ask(install(&home, &first)?)?;
    phone.installed(&home, "echo")?;

    lock(&home.toy.robot).board().silent = true;
    phone.ask(install(&home, &second)?)?;
    let change = failed_change(&phone, &home, Trouble::Launch)?;
    lock(&home.toy.robot).board().silent = false;
    lock(&home.flash).broken = true;
    phone.ask(apply(&home, change.id, false))?;
    let change = failed_change(&phone, &home, Trouble::Storage)?;
    assert_eq!(phone.installed(&home, "echo")?.version, 1);
    assert_eq!(lock(&home.flash).games.get("echo"), Some(&first));

    lock(&home.flash).broken = false;
    phone.ask(apply(&home, change.id, false))?;
    phone.status(&home, |status| {
        status.games.iter().any(|game| game.version == 2)
    })?;
    Ok(())
}

#[test]
fn an_adult_chooses_the_next_game_tunes_the_quiz_and_keeps_it_calm() -> Result {
    let (mut home, phone) = paired()?;
    phone.ask(home_wifi(&home))?;
    let file = echo(1, 4, false)?;
    import(&phone, &file)?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.ask(install(&home, &file)?)?;
    phone.installed(&home, "echo")?;
    phone.prompts();

    let robot = home.key();
    let settings = Settings {
        questions: 3,
        difficulty: Difficulty::Easy,
        attempts: 1,
        hints: 0,
        points_after_hint: 0,
    };
    let game = "bebes-animaux".to_owned();
    let too_many = Settings {
        questions: 200,
        ..settings
    };
    let tune = |settings| Command::Tune {
        robot,
        game: game.clone(),
        settings,
    };
    assert_eq!(phone.ask(tune(too_many))?.trouble, Some(Trouble::Settings));
    assert_eq!(phone.ask(tune(settings))?.trouble, None);
    phone.ask(Command::ChooseNext {
        robot,
        game: "echo".to_owned(),
    })?;
    phone.ask(Command::SetCalm { robot, calm: true })?;
    assert!(phone.prompts().is_empty());

    home.restart()?;
    let status = phone.status(&home, |status| status.next.as_deref() == Some("echo"))?;
    assert!(status.calm);
    assert_eq!(phone.installed(&home, &game)?.settings, Some(settings));
    Ok(())
}
