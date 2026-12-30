use mayoli_modules::{Hex, sign_notices};
use mayoli_setup::Trouble;
use mayoli_setup::adult::{Command, Reach, RobotView};
use serde_json::json;

use crate::Result;
use crate::changes::{echo, fingerprint, install};
use crate::phone::{Home, Phone, home_wifi, mayoli};
use crate::support::lock;

fn recall(file: Hex) -> Result<Vec<u8>> {
    let list = json!({
        "revision": 3,
        "recalls": [{"fingerprint": file, "reason": "Consigne dangereuse"}],
        "incompatibilities": []
    });
    Ok(sign_notices(&mayoli(), &list.to_string())?)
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
    phone.installed(&home, "echo")?;

    let list = recall(fingerprint(&file)?)?;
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
    Ok(())
}
