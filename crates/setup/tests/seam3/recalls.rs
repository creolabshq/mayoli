use mayoli_modules::{Hex, sign_notices};
use mayoli_setup::Trouble;
use mayoli_setup::adult::{Command, Reach, RobotView};
use serde_json::json;

use crate::Result;
use crate::changes::{echo, fingerprint, install};
use crate::phone::{Home, Phone, QUIZ, home_wifi, mayoli};
use crate::support::lock;

fn recall(revision: u32, file: Hex) -> Result<Vec<u8>> {
    recalls(revision, &[file])
}

fn recalls(revision: u32, files: &[Hex]) -> Result<Vec<u8>> {
    let recalls: Vec<_> = files
        .iter()
        .map(|file| json!({"fingerprint": file, "reason": "Consigne dangereuse"}))
        .collect();
    let list = json!({"revision": revision, "recalls": recalls, "incompatibilities": []});
    Ok(sign_notices(&mayoli(), &list.to_string())?)
}

#[test]
fn no_other_list_lifts_the_recall_of_a_list_the_robot_could_not_store() -> Result {
    let home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.installed(&home, "bebes-animaux")?;
    let (quiz, other) = (fingerprint(QUIZ)?, Hex([1; 32]));
    let blocked = |robot: &RobotView| {
        let mut games = robot.status.iter().flat_map(|status| &status.games);
        robot.reach == Reach::Online && games.any(|game| game.blocked.is_some())
    };

    lock(&home.flash).broken = true;
    let mut phone = phone.update(recall(3, quiz)?)?;
    phone.robot(&home, blocked)?;
    for list in [recall(3, other)?, recall(4, other)?] {
        phone = phone.update(list)?;
        lock(&home.flash).broken = false;
        phone.robot(&home, |robot| robot.recall_pending && blocked(robot))?;
        assert_eq!(lock(&home.flash).notices, None);
    }
    let both = recalls(4, &[quiz, other])?;
    let phone = phone.update(both.clone())?;
    phone.robot(&home, |robot| !robot.recall_pending && blocked(robot))?;
    assert_eq!(lock(&home.flash).notices.as_ref(), Some(&both));
    Ok(())
}

#[test]
fn a_signed_recall_reaches_the_robot_unchanged_and_stays_pending_until_it_is_stored() -> Result {
    let mut home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    phone.ask(home_wifi(&home))?;
    let file = echo(1, 4, false)?;
    let path = phone.write("echo.mayoli", &file)?;
    phone.ask(Command::Import { path })?;
    phone.ask(install(&home, &file)?)?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.installed(&home, "bebes-animaux")?;
    assert_eq!(phone.online(&home)?.next.as_deref(), Some("echo"));

    let list = recall(3, fingerprint(&file)?)?;
    lock(&home.flash).broken = true;
    let phone = phone.update(list.clone())?;
    let blocked = |robot: &RobotView| {
        let games = robot.status.iter().flat_map(|status| &status.games);
        games
            .filter_map(|game| game.blocked.as_deref())
            .eq(["Consigne dangereuse"])
    };
    let robot = phone.robot(&home, blocked)?;
    assert!(robot.recall_pending);
    assert_eq!(lock(&home.flash).notices, None);

    home.switch_off();
    lock(&home.flash).broken = false;
    phone.robot(&home, |robot| robot.reach == Reach::Offline)?;
    let phone = phone.restart()?;
    phone.robot(&home, |robot| robot.recall_pending)?;
    home.restart()?;
    let robot = phone.robot(&home, |robot| {
        robot.reach == Reach::Online && !robot.recall_pending
    })?;
    assert!(blocked(&robot));
    assert_eq!(lock(&home.flash).notices.as_ref(), Some(&list));

    let state = phone.state()?;
    let sheet = state.library.iter().find(|sheet| sheet.id == "echo");
    assert_eq!(
        sheet.and_then(|sheet| sheet.blocked.as_deref()),
        Some("Consigne dangereuse")
    );
    let refused = phone.ask(install(&home, &file)?)?;
    assert_eq!(refused.trouble, Some(Trouble::Recalled));
    let status = phone.online(&home)?;
    assert_eq!(status.next.as_deref(), Some("bebes-animaux"));
    let refused = phone.ask(Command::ChooseNext {
        robot: home.key(),
        game: "echo".to_owned(),
    })?;
    assert_eq!(refused.trouble, Some(Trouble::Recalled));

    lock(&home.flash).broken = true;
    let phone = phone.update(recall(4, fingerprint(&file)?)?)?;
    phone.robot(&home, |robot| {
        robot.reach == Reach::Online && robot.recall_pending
    })?;
    lock(&home.flash).broken = false;
    phone.robot(&home, |robot| !robot.recall_pending)?;
    Ok(())
}
