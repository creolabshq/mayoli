use std::io::Read;
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use mayoli_core::{CriticalIncident, ListeningIndicator, PhaseKind, Route, TurnStageKind};
use mayoli_host::link::announce;
use mayoli_k151::display::Page;
use mayoli_setup::adult::{Command, Reach};
use mayoli_setup::{Network, Routes, StaticSecret, Trouble};

use crate::computer::{Computer, Relay};
use crate::house::{BOTH, HEAD, House, SCREEN};
use crate::journey::{answer, start_quiz, with_voice};
use crate::phone::{House as _, Phone, QUIZ, Result, authorize, invite};

#[test]
fn a_lost_host_resumes_before_a_minute_and_never_after_on_both_routes() -> Result {
    for network in [Network::Lan, Network::Tailscale] {
        let (house, _phone, computer) = with_voice(network)?;
        for scored in [false, true] {
            for (absence_ms, resumes) in [(59_000, true), (60_000, false)] {
                let first = start_quiz(&house, &computer);
                if scored {
                    answer(&house, &computer, "un chaton", 'A');
                    assert_eq!(house.state().score, 1);
                } else {
                    house.speak();
                    house.until(|state| state.stage == TurnStageKind::AwaitingHost);
                }
                computer.hang_up();
                house.until(|state| state.connected.is_none());
                let lost_ms = house.now();
                house.beat();
                assert!(!house.room().mic);
                house.jump_to(lost_ms + absence_ms);
                computer.call_back();
                house.meanwhile(|state| state.connected.is_some());
                if !resumes {
                    house.until(|state| state.stage == TurnStageKind::WaitingForResumeGesture);
                    assert!(!house.room().mic);
                    house.wave();
                }
                let state = house.until(|state| state.stage == TurnStageKind::Listening);
                assert_eq!(state.current_question == first, !scored);
                assert_eq!(state.question_index, u8::from(scored));
                assert_eq!(state.score, u16::from(scored));
                house.hold(HEAD, 1_100);
                assert_eq!(house.state().phase, PhaseKind::Resting);
                house.until(|state| state.connected.is_some());
            }
        }
    }
    Ok(())
}

#[test]
fn a_host_that_falls_silent_is_lost_after_six_seconds() -> Result {
    let (house, _phone, computer) = with_voice(Network::Lan)?;
    start_quiz(&house, &computer);
    computer.fall_silent();
    thread::sleep(Duration::from_millis(200));
    house.jump_to(house.now() + 5_900);
    thread::sleep(Duration::from_millis(200));
    assert!(house.state().connected.is_some());
    house.jump_to(house.now() + 200);
    house.meanwhile(|state| state.connected.is_none());
    house.beat();
    assert!(!house.room().mic);
    Ok(())
}

#[test]
fn a_pause_listens_for_thirty_seconds_only() -> Result {
    let (house, _phone, computer) = with_voice(Network::Lan)?;
    let question = start_quiz(&house, &computer);
    for (silence_ms, listens) in [(28_000, true), (30_000, false)] {
        answer(&house, &computer, "pause", 'G');
        assert_eq!(house.state().phase, PhaseKind::Paused);
        let paused_ms = house.now();
        house.until(|state| state.indicator == ListeningIndicator::PausedListening);
        assert_eq!(house.room().sign, Some(ListeningIndicator::PausedListening));
        house.jump_to(paused_ms + silence_ms);
        assert_eq!(house.room().mic, listens);
        if listens {
            house.room().voice = 40;
            computer.understands("on continue", 'A');
            house.until(|state| state.phase == PhaseKind::InQuestion);
            assert!((paused_ms + 29_000..paused_ms + 30_000).contains(&house.now()));
        } else {
            assert_eq!(house.state().stage, TurnStageKind::PausedMicOff);
            house.wave();
        }
        let state = house.until(|state| state.stage == TurnStageKind::Listening);
        assert_eq!(state.current_question, question);
    }
    Ok(())
}

#[test]
fn the_child_stops_and_the_adult_withdraws_the_voice_without_any_network() -> Result {
    let (mut house, phone, computer) = with_voice(Network::Lan)?;
    start_quiz(&house, &computer);
    house.isolate();
    house.until(|state| state.connected.is_none());
    house.hold(HEAD, 900);
    assert_ne!(house.state().phase, PhaseKind::Resting);
    house.hold(HEAD, 1_100);
    assert_eq!(house.state().phase, PhaseKind::Resting);

    house.return_home()?;
    house.until(|state| state.connected.is_some());
    start_quiz(&house, &computer);
    house.isolate();
    house.hold(SCREEN, 2_100);
    assert_eq!(house.state().phase, PhaseKind::Resting);
    assert!(!house.room().mic);
    assert_eq!(house.room().page, Some(Page::Withdrawn));
    house.jump_to(house.now() + 5_000);
    assert_eq!(house.room().page, None);

    house.restart()?;
    let status = phone.status(&house, |status| status.routes == Routes::default())?;
    assert!(status.host.is_some());
    Ok(())
}

#[test]
fn a_withdrawal_during_the_microphone_setup_keeps_it_closed() -> Result {
    let (house, _phone, _computer) = with_voice(Network::Lan)?;
    house.room().long_speech = true;
    house.wave();
    house.room().touched = SCREEN;
    house.beat();
    house.room().long_speech = false;
    house.room().mic_setup_ms = 2_000;
    house.beat();
    assert!(!house.room().mic);
    assert_eq!(house.room().page, Some(Page::Withdrawn));
    assert_eq!(house.state().phase, PhaseKind::Resting);
    assert!(house.room().incidents.is_empty());
    Ok(())
}

#[test]
fn a_local_reset_needs_a_confirmation_then_forgets_every_device_and_the_wifi() -> Result {
    let (mut house, phone, computer) = with_voice(Network::Lan)?;
    house.hold(BOTH, 10_100);
    assert_eq!(house.room().page, Some(Page::Reset));
    house.jump_to(house.now() + 10_000);
    house.beat();
    assert_eq!(house.room().page, None);
    assert_eq!(phone.online(&house)?.devices.len(), 2);

    house.hold(BOTH, 10_100);
    house.hold(BOTH, 3_100);
    assert_eq!(house.room().page, None);
    assert_eq!(house.room().wifi, None);
    house.until(|state| state.connected.is_none());
    phone.robot(&house, |robot| robot.reach == Reach::Removed)?;
    house.restart()?;
    assert_eq!(house.room().wifi, None);
    let newcomer = Phone::new()?;
    newcomer.pair(&house, &house.code()?)?;
    assert_eq!(newcomer.online(&house)?.devices.len(), 1);
    drop(computer);
    Ok(())
}

#[test]
fn a_reset_that_nobody_could_read_or_watch_to_the_end_erases_nothing() -> Result {
    let (house, phone) = House::adopted()?;
    house.beat();
    house.room().dark = true;
    house.hold(BOTH, 10_100);
    house.room().dark = false;
    house.hold(BOTH, 3_100);
    assert!(house.room().wifi.is_some());

    house.beat();
    house.hold(BOTH, 10_100);
    assert_eq!(house.room().page, Some(Page::Reset));
    house.room().touched = BOTH;
    house.beat();
    house.room().blind = true;
    house.jump_to(house.now() + 3_000);
    house.room().blind = false;
    house.beat();
    assert_eq!(house.room().page, None);
    assert!(house.room().wifi.is_some());
    assert_eq!(phone.online(&house)?.devices.len(), 1);
    Ok(())
}

#[test]
fn a_reset_closes_the_temporary_wifi_and_leaves_the_home_as_soon_as_possible() -> Result {
    let (house, _phone) = House::adopted()?;
    house.beat();
    assert!(house.room().hotspot.is_some());
    house.room().stubborn_wifi = true;
    house.hold(BOTH, 10_100);
    house.hold(BOTH, 3_100);
    assert_eq!(house.room().hotspot, None);
    assert!(house.room().wifi.is_some());
    house.room().stubborn_wifi = false;
    house.beat();
    assert_eq!(house.room().wifi, None);
    Ok(())
}

#[test]
fn only_the_approved_host_answers_and_each_route_needs_its_own_consent() -> Result {
    let (house, phone) = House::adopted()?;
    let mut computer = Computer::default();
    invite(&phone, &house, &computer.secret, "Ordinateur du salon")?;
    let relay = Relay::to(house.hosts)?;
    let lan = authorize(&phone, &house, Network::Lan)?;
    let mut refused = TcpStream::connect(house.hosts)?;
    refused.set_read_timeout(Some(Duration::from_secs(2)))?;
    announce(&refused, Route::Tailscale)?;
    assert_eq!(refused.read(&mut [0])?, 0);

    let key = || house.key().0.into();
    let mut stranger = Computer::default();
    stranger.secret = StaticSecret::random();
    stranger.attend(house.hosts, key(), lan, &[QUIZ]);
    for _ in 0..30 {
        thread::sleep(Duration::from_millis(10));
        house.beat();
        assert_eq!(house.state().connected, None);
    }
    drop(stranger);

    let tailscale = authorize(&phone, &house, Network::Tailscale)?;
    assert_eq!(tailscale.route, Route::Tailscale);
    computer.attend(relay.address, key(), tailscale, &[QUIZ]);
    house.until(|state| state.connected == Some(tailscale));
    phone.ask(Command::Revoke {
        robot: house.key(),
        host: tailscale.host.0,
        network: Network::Tailscale,
    })?;
    house.until(|state| state.connected.is_none());
    Ok(())
}

#[test]
fn a_microphone_that_stays_open_raises_an_alert_and_is_closed_as_soon_as_possible() -> Result {
    let (house, phone, computer) = with_voice(Network::Lan)?;
    start_quiz(&house, &computer);
    house.room().jammed_mic = true;
    house.hold(HEAD, 1_100);
    house.until_house(|house| !house.room().incidents.is_empty());
    assert_ne!(house.room().sign, Some(ListeningIndicator::MicOff));
    let incident = house.room().incidents[0];
    assert_eq!(incident, CriticalIncident::ListeningIndicator);
    house.wave();
    house.room().jammed_mic = false;
    house.until_house(|house| !house.room().mic);
    let status = phone.status(&house, |status| status.alert)?;
    let refused = phone.ask(Command::Authorize {
        robot: house.key(),
        host: status.host.ok_or("no host")?,
        network: Network::Lan,
        revision: status.revision,
    })?;
    assert_eq!(refused.trouble, Some(Trouble::Outdated));
    assert_eq!(phone.online(&house)?.routes, Routes::default());
    Ok(())
}

#[test]
fn a_page_waits_until_a_jammed_microphone_is_closed() -> Result {
    let house = House::new()?;
    house.beat();
    (house.room().mic, house.room().jammed_mic) = (true, true);
    assert!(house.mayoli().robot().board().recover().is_err());
    house.hold(SCREEN, 2_100);
    assert_eq!(house.room().page, None);
    house.room().jammed_mic = false;
    house.beat();
    assert!(!house.room().mic);
    assert_eq!(house.room().page, Some(Page::Withdrawn));
    Ok(())
}

#[test]
fn unreadable_controls_stop_the_game() -> Result {
    let (house, _phone, computer) = with_voice(Network::Lan)?;
    start_quiz(&house, &computer);
    house.room().blind = true;
    house.jump_to(house.now() + 400);
    assert!(house.playing().is_some());
    house.jump_to(house.now() + 200);
    assert_eq!(house.playing(), None);
    assert!(!house.room().mic);
    Ok(())
}
