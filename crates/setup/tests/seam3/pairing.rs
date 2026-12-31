use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use mayoli_core::Event;
use mayoli_setup::adult::{Command, Pairing, Reach};
use mayoli_setup::{Network, Trouble};

use crate::Result;
use crate::phone::{Home, Phone, QUIZ, home_wifi, set_wifi};
use crate::support::lock;
use crate::{changes, host};

fn failure(phone: &Phone) -> Result<Trouble> {
    let state = phone.wait(|state| matches!(state.pairing, Some(Pairing::Failed(_))))?;
    match state.pairing {
        Some(Pairing::Failed(trouble)) => Ok(trouble),
        other => Err(format!("{other:?}").into()),
    }
}

#[test]
fn an_adult_configures_a_robot_without_a_computer_and_finds_it_again_at_home() -> Result {
    let mut home = Home::new()?;
    let phone = Phone::new()?;
    let wrong = phone.ask(Command::JoinRobotWifi {
        password: "faux".to_owned(),
    })?;
    assert_eq!(wrong.trouble, Some(Trouble::Wifi));
    let join_wifi = || {
        phone.ask(Command::JoinRobotWifi {
            password: "provisoire".to_owned(),
        })
    };
    assert_eq!(join_wifi()?.trouble, None);
    phone.ask(Command::ClosePairing)?;
    assert!(!*lock(&phone.vault.robot_wifi));
    assert_eq!(join_wifi()?.trouble, None);
    home.joined_by(&phone)?;
    assert_eq!(home.screen(), None);

    let refused = phone.ask(set_wifi(&home, "faux"))?;
    assert_eq!(refused.trouble, Some(Trouble::Wifi));
    assert!(*lock(&phone.vault.robot_wifi));
    let accepted = phone.ask(home_wifi(&home))?;
    assert_eq!(accepted.trouble, None);
    assert!(!*lock(&phone.vault.robot_wifi));
    home.setup_wifi = None;
    let status = phone.online(&home)?;
    assert_eq!(status.devices[0].name, "Téléphone de Camille");
    assert!(status.address.is_some());
    phone.ask(Command::ClosePairing)?;

    assert_eq!(join_wifi()?.trouble, None);
    let phone = phone.restart()?;
    assert!(!*lock(&phone.vault.robot_wifi));
    home.restart()?;
    let robot = phone.robot(&home, |robot| robot.reach == Reach::Online)?;
    assert_eq!(robot.me, Some(status.devices[0].id));
    Ok(())
}

#[test]
fn a_code_needs_a_gesture_lasts_two_minutes_and_serves_once() -> Result {
    let home = Home::new()?;
    let phone = Phone::new()?;
    phone.pair(&home, "000000")?;
    assert_eq!(failure(&phone)?, Trouble::Gesture);

    let code = home.gesture()?;
    home.later(120_000);
    phone.pair(&home, &code)?;
    assert_eq!(failure(&phone)?, Trouble::Gesture);
    assert_eq!(home.screen(), None);

    let code = home.gesture()?;
    let wrong = if code == "123456" { "654321" } else { "123456" };
    for expected in [
        Trouble::Code,
        Trouble::Code,
        Trouble::Code,
        Trouble::Gesture,
    ] {
        phone.pair(&home, wrong)?;
        assert_eq!(failure(&phone)?, expected);
    }

    let code = home.gesture()?;
    phone.pair(&home, &format!("{} {}", &code[..3], &code[3..]))?;
    phone.online(&home)?;
    let other = Phone::new()?;
    other.pair(&home, &code)?;
    assert_eq!(failure(&other)?, Trouble::Gesture);
    assert!(other.state()?.robots.is_empty());
    Ok(())
}

#[test]
fn another_device_waits_for_an_approval_without_disturbing_the_game() -> Result {
    let home = Home::new()?;
    let (first, second) = (Phone::new()?, Phone::new()?);
    home.joined_by(&first)?;
    let link = host::authorize(&first, &home, Network::Lan)?;
    first.ask(changes::install(&home, QUIZ)?)?;
    first.installed(&home, "bebes-animaux")?;
    home.play(link)?;
    first.status(&home, |status| status.listening)?;

    second.pair(&home, &home.gesture()?)?;
    second.wait(|state| state.pairing == Some(Pairing::Waiting))?;
    let status = first.status(&home, |status| status.candidate.is_some())?;
    assert!(status.listening);
    assert_eq!(status.devices.len(), 1);
    let candidate = status.candidate.ok_or(Trouble::Outdated)?;
    first.prompts();
    first.ask(Command::Refuse {
        robot: home.key(),
        key: candidate.key,
    })?;
    assert!(first.prompts().is_empty());
    assert_eq!(failure(&second)?, Trouble::Refused);

    second.pair(&home, &home.gesture()?)?;
    first.status(&home, |status| status.candidate.is_some())?;
    second.ask(Command::ClosePairing)?;
    first.status(&home, |status| status.candidate.is_none())?;
    assert_eq!(home.screen(), None);
    assert_eq!(second.state()?.pairing, None);

    second.pair(&home, &home.gesture()?)?;
    let status = first.status(&home, |status| status.candidate.is_some())?;
    let approve = Command::Approve {
        robot: home.key(),
        key: status.candidate.ok_or(Trouble::Outdated)?.key,
    };
    *lock(&first.vault.refuses) = true;
    assert_eq!(first.ask(approve.clone())?.trouble, Some(Trouble::Consent));
    assert_eq!(first.online(&home)?.devices.len(), 1);
    *lock(&first.vault.refuses) = false;
    first.ask(approve)?;
    let status = second.online(&home)?;
    assert_eq!(status.devices.len(), 2);
    assert!(status.devices.iter().all(|device| device.controller));

    let removed = second.robot(&home, |robot| robot.me.is_some())?.me;
    first.ask(Command::RemoveDevice {
        robot: home.key(),
        device: removed.ok_or(Trouble::Access)?,
    })?;
    let status = first.status(&home, |status| status.devices.len() == 1)?;
    assert!(status.listening);
    second.robot(&home, |robot| robot.reach == Reach::Removed)?;
    Ok(())
}

#[test]
fn a_hidden_app_leaves_the_robot_alone_and_forgetting_it_gives_the_access_back() -> Result {
    let mut home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    phone.ask(home_wifi(&home))?;
    phone.set_visible(false)?;
    home.switch_off();
    thread::sleep(Duration::from_secs(3));
    assert_eq!(phone.state()?.robots[0].reach, Reach::Online);
    phone.set_visible(true)?;
    phone.robot(&home, |robot| robot.reach == Reach::Offline)?;

    home.switch_on()?;
    (home.setup_wifi, home.setup_address) = home.open_setup_wifi()?;
    phone.online(&home)?;
    lock(&home.flash).broken = true;
    let state = phone.ask(Command::Forget { robot: home.key() })?;
    assert_eq!(
        (state.trouble, state.robots.len()),
        (Some(Trouble::Storage), 1)
    );
    lock(&home.flash).broken = false;
    home.event(Event::StopGesture)?;
    home.restart()?;
    phone.robot(&home, |robot| robot.reach == Reach::Removed)?;
    (home.setup_wifi, home.setup_address) = home.open_setup_wifi()?;
    let state = phone.ask(Command::Forget { robot: home.key() })?;
    assert_eq!((state.trouble, state.robots.len()), (None, 0));
    let other = Phone::new()?;
    other.pair(&home, &home.gesture()?)?;
    assert_eq!(other.online(&home)?.devices.len(), 1);

    home.switch_off();
    let state = other.ask(Command::Forget { robot: home.key() })?;
    assert_eq!((state.trouble, state.robots.len()), (None, 0));
    Ok(())
}

#[test]
fn pairing_again_keeps_the_withdrawal_that_was_waiting() -> Result {
    let mut home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    let link = host::authorize(&phone, &home, Network::Lan)?;
    home.switch_off();
    phone.robot(&home, |robot| robot.reach == Reach::Offline)?;
    phone.ask(Command::Revoke {
        robot: home.key(),
        host: link.host.0,
        network: Network::Lan,
    })?;

    (home.setup_wifi, home.setup_address) = home.open_setup_wifi()?;
    phone.pair(&home, &home.gesture()?)?;
    phone.status(&home, |status| !status.routes.lan)?;
    let robot = phone.robot(&home, |robot| robot.changes.is_empty())?;
    assert_eq!(phone.state()?.robots.len(), 1);
    assert_eq!(robot.address, home.setup_address.to_string());
    Ok(())
}

#[test]
fn silent_strangers_do_not_lock_the_adult_out() -> Result {
    let home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    let strangers = (0..12)
        .map(|_| TcpStream::connect(home.setup_address))
        .collect::<Result<Vec<_>, _>>()?;
    let phone = phone.restart()?;
    let robot = phone.robot(&home, |robot| robot.reach != Reach::Searching)?;
    assert_eq!(robot.reach, Reach::Online);
    drop(strangers);
    Ok(())
}
