use std::thread;

use mayoli_core::{DeviceId, Event, VoiceLink};
use mayoli_setup::adult::{Command, join_as_host};
use mayoli_setup::{HostTrouble, Network, Routes, StaticSecret, Status, Trial, Trouble};

use crate::Result;
use crate::changes::{echo, install};
use crate::phone::{Home, Phone, QUIZ, home_wifi};
use crate::support::lock;

pub fn authorize(phone: &Phone, home: &Home, network: Network) -> Result<VoiceLink> {
    let status = phone.online(home)?;
    let host = match status.host {
        Some(host) => host,
        None => {
            let me = phone.robot(home, |robot| robot.me.is_some())?.me;
            let device = me.ok_or(Trouble::Access)?;
            let robot = home.key();
            phone.ask(Command::SelectHost { robot, device })?;
            device
        }
    };
    let revision = phone.status(home, |status| status.host.is_some())?.revision;
    let answer = phone.ask(Command::Authorize {
        robot: home.key(),
        host,
        network,
        revision,
    })?;
    assert_eq!(answer.trouble, None);
    Ok(VoiceLink {
        host: DeviceId(host),
        route: network.into(),
    })
}

fn invite(phone: &Phone, home: &Home, secret: &StaticSecret, name: &'static str) -> Result<Status> {
    phone.ask(Command::InviteHost { robot: home.key() })?;
    let status = phone.status(home, |status| status.invitation.is_some())?;
    let code = status.invitation.ok_or(Trouble::Code)?.code;
    assert_eq!(home.screen(), None);
    let (address, secret) = (home.setup_address.to_string(), secret.clone());
    let host = thread::spawn(move || join_as_host(&address, &secret, &code, name));
    let status = phone.status(home, |status| status.candidate.is_some())?;
    let candidate = status.candidate.ok_or(Trouble::Outdated)?;
    assert_eq!(
        (candidate.name.as_str(), candidate.controller),
        (name, false)
    );
    let known = status.devices.len();
    phone.ask(Command::Approve {
        robot: home.key(),
        key: candidate.key,
    })?;
    let robot = host.join().map_err(|_| Trouble::Refused)??;
    assert_eq!(robot, home.key());
    phone.status(home, |status| {
        status.devices.len() > known || status.host.is_some()
    })
}

#[test]
fn another_host_gets_the_voice_only_and_each_route_needs_its_own_consent() -> Result {
    let home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    let computer = StaticSecret::random();
    let status = invite(&phone, &home, &computer, "Ordinateur du salon")?;
    let host = status.host.ok_or(Trouble::Refused)?;
    assert_eq!(status.routes, Routes::default());
    assert!(status.devices.iter().any(|d| d.id == host && !d.controller));

    let authorize = |network, revision| Command::Authorize {
        robot: home.key(),
        host,
        network,
        revision,
    };
    phone.prompts();
    phone.ask(authorize(Network::Lan, status.revision))?;
    let lan = phone.status(&home, |status| status.routes.lan)?;
    assert!(!lan.routes.tailscale);
    phone.ask(authorize(Network::Tailscale, lan.revision))?;
    phone.status(&home, |status| status.routes.lan && status.routes.tailscale)?;
    assert_eq!(phone.prompts().len(), 2);

    phone.ask(Command::Revoke {
        robot: home.key(),
        host,
        network: Network::Tailscale,
    })?;
    let status = phone.status(&home, |status| !status.routes.tailscale)?;
    assert!(status.routes.lan);
    let stale = phone.ask(authorize(Network::Tailscale, lan.revision))?;
    assert_eq!(stale.trouble, Some(Trouble::Outdated));

    let laptop = StaticSecret::random();
    invite(&phone, &home, &laptop, "Portable")?;
    let status = phone.status(&home, |status| status.host.is_some_and(|id| id != host))?;
    assert_eq!(status.routes, Routes::default());
    Ok(())
}

#[test]
fn a_voice_host_cannot_configure_the_robot() -> Result {
    let home = Home::new()?;
    let (phone, other) = (Phone::new()?, Phone::new()?);
    home.joined_by(&phone)?;
    other.pair(&home, &home.gesture()?)?;
    let status = phone.status(&home, |status| status.candidate.is_some())?;
    phone.ask(Command::Approve {
        robot: home.key(),
        key: status.candidate.ok_or(Trouble::Outdated)?.key,
    })?;
    let device = other.robot(&home, |robot| robot.me.is_some())?.me;
    phone.ask(Command::RemoveDevice {
        robot: home.key(),
        device: device.ok_or(Trouble::Access)?,
    })?;
    let saved = lock(&other.vault.saved).clone().ok_or(Trouble::Storage)?;
    let saved: serde_json::Value = serde_json::from_slice(&saved)?;
    let secret: [u8; 32] = serde_json::from_value(saved["secret"].clone())?;
    invite(&phone, &home, &secret.into(), "Ancien téléphone")?;

    let answer = other.ask(Command::SetCalm {
        robot: home.key(),
        calm: true,
    })?;
    assert_eq!(answer.trouble, Some(Trouble::Access));
    assert!(!phone.online(&home)?.calm);
    Ok(())
}

#[test]
fn withdrawing_the_voice_stops_the_microphone_at_once() -> Result {
    let home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    let link = authorize(&phone, &home, Network::Lan)?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.installed(&home, "bebes-animaux")?;
    home.play(link)?;
    phone.status(&home, |status| status.listening)?;
    phone.ask(Command::Revoke {
        robot: home.key(),
        host: link.host.0,
        network: Network::Lan,
    })?;
    let status = phone.status(&home, |status| !status.listening)?;
    assert_eq!(status.routes, Routes::default());
    assert_eq!(status.answering, None);
    Ok(())
}

#[test]
fn a_failed_listening_sign_cuts_the_voice_of_every_game_until_a_new_consent() -> Result {
    let mut home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    phone.ask(home_wifi(&home))?;
    let link = authorize(&phone, &home, Network::Lan)?;
    let file = echo(1, 4, false)?;
    let path = phone.write("echo.mayoli", &file)?;
    phone.ask(Command::Import { path })?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.ask(install(&home, &file)?)?;
    phone.installed(&home, "echo")?;

    lock(&home.toy.robot).board().dark = true;
    home.play(link)?;
    let status = phone.status(&home, |status| status.alert)?;
    assert_eq!(status.routes, Routes::default());
    lock(&home.toy.robot).board().dark = false;
    phone.ask(Command::ChooseNext {
        robot: home.key(),
        game: "echo".to_owned(),
    })?;
    home.play(link)?;
    assert!(!phone.online(&home)?.playing);

    home.event(Event::ProtectionRestored)?;
    let repaired = phone.status(&home, |status| !status.alert)?;
    assert_eq!(repaired.routes, Routes::default());
    home.restart()?;
    let status = phone.status(&home, |status| status.revision != repaired.revision)?;
    assert_eq!(status.routes, Routes::default());
    let link = authorize(&phone, &home, Network::Lan)?;
    home.play(link)?;
    phone.status(&home, |status| status.listening)?;
    Ok(())
}

#[test]
fn a_listening_sign_that_fails_during_an_installation_cuts_the_voice_too() -> Result {
    let home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    authorize(&phone, &home, Network::Lan)?;
    lock(&home.toy.robot).board().dark = true;
    phone.ask(install(&home, QUIZ)?)?;
    let status = phone.status(&home, |status| status.alert)?;
    assert_eq!((status.games.len(), status.routes), (0, Routes::default()));

    lock(&home.toy.robot).board().dark = false;
    let change = phone
        .robot(&home, |robot| robot.changes.len() == 1)?
        .changes[0]
        .id;
    let retry = Command::Apply {
        robot: home.key(),
        change,
        stop: false,
    };
    phone.ask(retry.clone())?;
    assert!(phone.online(&home)?.games.is_empty());
    let restore = Command::RestoreProtection { robot: home.key() };
    *lock(&phone.vault.refuses) = true;
    assert_eq!(phone.ask(restore.clone())?.trouble, Some(Trouble::Consent));
    assert!(phone.online(&home)?.alert);
    *lock(&phone.vault.refuses) = false;
    phone.ask(restore)?;
    phone.ask(retry)?;
    phone.installed(&home, "bebes-animaux")?;
    Ok(())
}

#[test]
fn a_voice_test_needs_a_linked_host_and_reports_its_answer() -> Result {
    let home = Home::new()?;
    let phone = Phone::new()?;
    home.joined_by(&phone)?;
    let link = authorize(&phone, &home, Network::Lan)?;
    phone.ask(install(&home, QUIZ)?)?;
    phone.installed(&home, "bebes-animaux")?;
    let test = || phone.ask(Command::Rehearse { robot: home.key() });
    let ends = |trial| phone.status(&home, |status| status.trial == Some(trial));
    assert_eq!(test()?.trouble, Some(Trouble::Host));

    home.event(Event::HostReady(link))?;
    assert_eq!(test()?.trouble, None);
    ends(Trial::Running)?;
    lock(&home.toy.robot).rehearsed(Ok(()));
    ends(Trial::Passed)?;
    test()?;
    lock(&home.toy.robot).host_failed(link, HostTrouble::Memory)?;
    let status = ends(Trial::Failed(HostTrouble::Memory))?;
    assert_eq!(
        (status.answering, status.host_trouble),
        (None, Some(HostTrouble::Memory))
    );

    home.event(Event::HostReady(link))?;
    test()?;
    home.later(60_000);
    let status = ends(Trial::Failed(HostTrouble::Silent))?;
    assert_eq!(
        (status.answering, status.host_trouble),
        (Some(Network::Lan), None)
    );
    home.play(link)?;
    assert_eq!(test()?.trouble, Some(Trouble::Playing));
    Ok(())
}
