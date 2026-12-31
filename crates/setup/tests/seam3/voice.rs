use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::Duration;

use mayoli_core::{CoreSnapshot, Event, HOST_DISCONNECTED, MicState, PhaseKind, SpokenPrompt};
use mayoli_host::models::Model;
use mayoli_host::{Cancel, Error, Judge, Transcriber, Transcript};
use mayoli_modules::Hex;
use mayoli_setup::adult::{Command, Engines, Rehearsal, RobotView, Stage};
use mayoli_setup::{Network, Status, Trouble};
use sha2::{Digest, Sha256};

use crate::Result;
use crate::changes::{echo, import, install};
use crate::host::authorize;
use crate::phone::{Home, Phone, QUIZ};
use crate::support::lock;

const FILES: [(&str, &str, &[u8]); 2] = [
    ("voix.bin", "https://exemple.test/voix.bin", b"comprendre"),
    (
        "jeu.bin",
        "https://exemple.test/jeu.bin",
        b"juger une reponse",
    ),
];

pub fn voice_models() -> &'static [Model] {
    static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| {
        let model = |(name, url, bytes): (_, _, &[u8])| Model {
            name,
            url,
            size: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        };
        FILES.into_iter().map(model).collect()
    });
    &MODELS
}

#[derive(Default)]
pub struct Mind {
    pub free: Mutex<Option<u64>>,
    slow: Mutex<bool>,
    starved: Mutex<bool>,
    working: AtomicUsize,
    loaded: AtomicUsize,
}

struct Ears(Arc<Mind>);
struct Letters;

impl Mind {
    pub fn engines(self: &Arc<Self>, cancel: &Cancel) -> Result<Engines, Error> {
        self.work(cancel)?;
        self.loaded.fetch_add(1, Ordering::AcqRel);
        Ok((Box::new(Ears(self.clone())), Box::new(Letters)))
    }

    fn work(&self, cancel: &Cancel) -> Result<(), Error> {
        self.working.fetch_add(1, Ordering::AcqRel);
        while *lock(&self.slow) && cancel.check().is_ok() {
            thread::sleep(Duration::from_millis(5));
        }
        self.working.fetch_sub(1, Ordering::AcqRel);
        cancel.check()
    }

    fn begin_slow_work(&self) {
        while self.working() == 0 {
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn working(&self) -> usize {
        self.working.load(Ordering::Acquire)
    }

    fn rests(&self) -> Result {
        for _ in 0..1000 {
            if self.working() == 0 {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err("still working".into())
    }

    fn loaded(&self) -> usize {
        self.loaded.load(Ordering::Acquire)
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        self.0.loaded.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Transcriber for Ears {
    fn french(&mut self, pcm: &[i16], cancel: &Cancel) -> Result<Transcript, Error> {
        self.0.work(cancel)?;
        if *lock(&self.0.starved) {
            return Err(Error::OutOfMemory);
        }
        let units: Vec<_> = pcm.iter().take(4).map(|&s| s as u16).collect();
        Ok(Transcript {
            words: String::from_utf16_lossy(&units).into(),
            uncertain: false,
        })
    }
}

impl Judge for Letters {
    fn choose(&mut self, _: &str, words: &str, choices: u8, _: &Cancel) -> Result<u8, Error> {
        let choice = words.bytes().next().and_then(|c| c.checked_sub(b'A'));
        Ok(choice.filter(|&choice| choice < choices).unwrap_or(0))
    }
}

fn download(phone: &Phone) -> Result {
    lock(&phone.vault.internet).extend([FILES[1].2, FILES[0].2]);
    phone.ask(Command::PrepareVoice)?;
    phone.wait(|state| {
        state.voice.stage != Stage::Missing && state.voice.stage != Stage::Preparing
    })?;
    Ok(())
}

fn hosted_without_voice(phone: &Phone, home: &Home) -> Result {
    home.joined_by(phone)?;
    phone.ask(install(home, QUIZ)?)?;
    phone.installed(home, "bebes-animaux")?;
    authorize(phone, home, Network::Lan).map(drop)
}

fn hosted(phone: &Phone, home: &Home) -> Result<Status> {
    hosted_without_voice(phone, home)?;
    phone.status(home, |status| status.host_ready)
}

fn rehearse(phone: &Phone, home: &Home) -> Result<Option<Trouble>> {
    phone.ask(Command::Rehearse { robot: home.key() })?;
    let robot = phone.robot(home, |robot| robot.rehearsal != Some(Rehearsal::Running))?;
    let trouble = phone.state()?.trouble;
    assert_eq!(robot.rehearsal.is_none(), trouble.is_some());
    Ok(trouble)
}

fn snapshot(home: &Home) -> Result<CoreSnapshot> {
    let robot = lock(&home.toy.robot);
    Ok(robot.playing_slot().ok_or(Trouble::Launch)?.snapshot())
}

fn until(home: &Home, expected: impl Fn(&CoreSnapshot) -> bool) -> Result<CoreSnapshot> {
    for _ in 0..1000 {
        let snapshot = snapshot(home)?;
        if expected(&snapshot) {
            return Ok(snapshot);
        }
        thread::sleep(Duration::from_millis(10));
    }
    Err(format!("still {:?}", snapshot(home)?).into())
}

fn listening(home: &Home) -> Result<CoreSnapshot> {
    until(home, |state| state.mic == MicState::Open)
}

fn answer(home: &Home, letters: &[&str]) -> Result<CoreSnapshot> {
    for letter in letters {
        listening(home)?;
        home.say(letter)?;
    }
    listening(home)
}

const YES: &str = "A";
const RIGHT: &str = "A";
const WRONG: &str = "B";
const NOT_A_KITTEN: &str = "C";
const PAUSE: &str = "G";
const SKIP: &str = "I";
const RESUME: &str = "A";

#[test]
fn a_phone_hosts_a_whole_quiz() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    download(&phone)?;
    let status = hosted(&phone, &home)?;
    assert_eq!((status.host_trouble, status.playing), (None, false));
    home.event(Event::WakeGesture)?;

    let first = answer(&home, &[YES])?;
    assert!(phone.wait(|state| state.awake)?.voice.stage == Stage::Ready);
    let unsure = answer(&home, &[NOT_A_KITTEN])?;
    assert_eq!(unsure.current_question, first.current_question);
    assert_eq!((unsure.attempts_used, unsure.score), (0, 0));
    let missed = answer(&home, &[WRONG])?;
    assert_eq!((missed.attempts_used, missed.hints_used), (1, 1));
    let paused = answer(&home, &[PAUSE])?;
    assert_eq!(paused.phase, PhaseKind::Paused);
    let resumed = answer(&home, &[RESUME])?;
    assert_eq!(resumed.attempts_used, 1);

    let last = answer(&home, &[RIGHT, RIGHT, SKIP, WRONG, WRONG, RIGHT])?;
    assert_eq!(last.phase, PhaseKind::OfferReplay);
    assert_eq!(last.games_completed, 1);
    home.say("B")?;
    until(&home, |state| state.phase == PhaseKind::Resting)?;
    phone.wait(|state| !state.awake)?;
    phone.status(&home, |status| status.host_ready)?;
    Ok(())
}

#[test]
fn a_phone_hosts_one_game_at_a_time() -> Result {
    let (kitchen, bedroom, phone) = (Home::new()?, Home::new()?, Phone::new()?);
    download(&phone)?;
    hosted(&phone, &kitchen)?;
    hosted(&phone, &bedroom)?;
    kitchen.event(Event::WakeGesture)?;
    answer(&kitchen, &[YES])?;
    assert_eq!(rehearse(&phone, &bedroom)?, Some(Trouble::Busy));
    let status = phone.status(&bedroom, |status| status.host_trouble.is_some())?;
    assert_eq!(status.host_trouble, Some(Trouble::Busy));
    assert!(!status.host_ready);
    assert_eq!(rehearse(&phone, &bedroom)?, Some(Trouble::Busy));

    kitchen.event(Event::StopGesture)?;
    let status = phone.status(&bedroom, |status| status.host_ready)?;
    assert_eq!(status.host_trouble, None);
    Ok(())
}

#[test]
fn a_new_game_starts_right_after_a_stop_without_a_disconnection() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    download(&phone)?;
    hosted(&phone, &home)?;
    home.event(Event::WakeGesture)?;
    answer(&home, &[YES])?;
    home.event(Event::StopGesture)?;
    until(&home, |state| state.phase == PhaseKind::Resting)?;
    thread::sleep(Duration::from_millis(200));

    home.event(Event::WakeGesture)?;
    let question = answer(&home, &[YES])?;
    assert_eq!(question.phase, PhaseKind::InQuestion);
    let cut = SpokenPrompt::Reply(HOST_DISCONNECTED);
    assert!(!lock(&home.toy.robot).board().said.contains(&cut));
    Ok(())
}

#[test]
fn a_phone_without_the_game_hosts_it_once_the_adult_imports_it() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    download(&phone)?;
    hosted(&phone, &home)?;
    let file = echo(1, 8, false)?;
    let fingerprint = import(&phone, &file)?;
    phone.ask(install(&home, &file)?)?;
    phone.installed(&home, "echo")?;
    phone.ask(Command::Discard { fingerprint })?;
    let (robot, game) = (home.key(), "echo".to_owned());
    phone.ask(Command::ChooseNext { robot, game })?;
    phone.status(&home, |status| status.host_trouble == Some(Trouble::Game))?;

    import(&phone, &file)?;
    phone.status(&home, |status| status.host_ready)?;
    Ok(())
}

#[test]
fn a_host_is_ready_only_for_the_game_it_confirmed() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    home.joined_by(&phone)?;
    let file = echo(1, 8, false)?;
    import(&phone, &file)?;
    for file in [QUIZ, &file] {
        phone.ask(install(&home, file)?)?;
    }
    phone.installed(&home, "echo")?;
    let link = authorize(&phone, &home, Network::Lan)?;
    home.event(Event::HostReady(link))?;
    phone.status(&home, |status| status.host_ready)?;

    let (robot, game) = (home.key(), "echo".to_owned());
    phone.ask(Command::ChooseNext { robot, game })?;
    assert!(!phone.online(&home)?.host_ready);
    home.event(Event::HostReady(link))?;
    phone.status(&home, |status| status.host_ready)?;
    Ok(())
}

#[test]
fn a_test_leaves_the_settings_free_and_only_vouches_for_the_setup_it_tried() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    download(&phone)?;
    hosted(&phone, &home)?;
    let (robot, mind) = (home.key(), phone.vault.mind.clone());
    *lock(&mind.slow) = true;
    phone.ask(Command::Rehearse { robot })?;
    mind.begin_slow_work();
    let calm = phone.ask(Command::SetCalm { robot, calm: true })?;
    assert!(calm.awake && calm.robots[0].rehearsal == Some(Rehearsal::Running));
    *lock(&mind.slow) = false;
    let passed = |robot: &RobotView| robot.rehearsal == Some(Rehearsal::Passed);
    phone.robot(&home, passed)?;
    phone.wait(|state| !state.awake)?;
    let host = phone.online(&home)?.host.ok_or(Trouble::Host)?;
    let network = Network::Lan;
    phone.ask(Command::Revoke {
        robot,
        host,
        network,
    })?;
    phone.status(&home, |status| !status.routes.lan)?;
    authorize(&phone, &home, network)?;
    assert!(!passed(&phone.robot(&home, |_| true)?));
    phone.status(&home, |status| status.host_ready)?;

    *lock(&mind.slow) = true;
    phone.ask(Command::Rehearse { robot })?;
    mind.begin_slow_work();
    home.event(Event::WakeGesture)?;
    let stopped = phone.wait(|state| state.trouble.is_some())?;
    assert_eq!(stopped.trouble, Some(Trouble::Playing));
    *lock(&mind.slow) = false;
    assert_eq!(answer(&home, &[YES])?.phase, PhaseKind::InQuestion);
    Ok(())
}

#[test]
fn withdrawing_one_route_cuts_the_turn_that_uses_it_at_once() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    download(&phone)?;
    hosted(&phone, &home)?;
    authorize(&phone, &home, Network::Tailscale)?;
    phone.status(&home, |status| status.host_ready)?;
    home.event(Event::WakeGesture)?;
    answer(&home, &[YES])?;
    let mind = phone.vault.mind.clone();
    *lock(&mind.slow) = true;
    home.say(RIGHT)?;
    mind.begin_slow_work();

    let host = phone.online(&home)?.host.ok_or(Trouble::Host)?;
    let silent_robot = lock(&home.toy.robot);
    phone.send(Command::Revoke {
        robot: Hex(silent_robot.key().to_bytes()),
        host,
        network: Network::Lan,
    })?;
    mind.rests()?;
    drop(silent_robot);
    Ok(())
}

#[test]
fn a_robot_that_no_longer_uses_this_phone_stops_its_download() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    hosted_without_voice(&phone, &home)?;
    let mut internet = lock(&phone.vault.internet);
    internet.extend([FILES[1].2, &FILES[0].2[4..], &FILES[0].2[..4]]);
    phone.send(Command::PrepareVoice)?;
    phone.wait(|state| state.voice.stage == Stage::Preparing)?;
    phone.send(Command::Forget { robot: home.key() })?;
    phone.wait(|state| state.robots.is_empty())?;
    drop(internet);
    let stopped = phone.wait(|state| state.voice.stage == Stage::Missing)?;
    assert_eq!((stopped.voice.received, stopped.awake), (4, false));
    Ok(())
}

fn same_question(before: &CoreSnapshot, after: &CoreSnapshot) -> bool {
    let progress = |s: &CoreSnapshot| (s.current_question, s.attempts_used, s.score);
    progress(before) == progress(after)
}

#[test]
fn leaving_the_app_cuts_the_turn_and_the_same_phone_resumes_without_a_double_point() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    download(&phone)?;
    hosted(&phone, &home)?;
    home.event(Event::WakeGesture)?;
    let question = answer(&home, &[YES])?;
    let mind = phone.vault.mind.clone();
    *lock(&mind.slow) = true;
    home.say(RIGHT)?;
    mind.begin_slow_work();

    phone.set_visible(false)?;
    assert_eq!((mind.working(), mind.loaded()), (0, 0));
    until(&home, |state| state.connected.is_none())?;
    *lock(&mind.slow) = false;
    phone.set_visible(true)?;
    assert!(same_question(&question, &listening(&home)?));
    let next = answer(&home, &[RIGHT])?;
    assert!(next.score > question.score);
    assert_ne!(next.current_question, question.current_question);

    phone.set_visible(false)?;
    until(&home, |state| state.connected.is_none())?;
    home.later(60_000);
    phone.set_visible(true)?;
    until(&home, |state| state.connected.is_some())?;
    thread::sleep(Duration::from_millis(200));
    assert_ne!(snapshot(&home)?.mic, MicState::Open);
    home.event(Event::WakeGesture)?;
    assert!(same_question(&next, &listening(&home)?));
    Ok(())
}

#[test]
fn a_phone_without_enough_memory_frees_the_voice_and_still_manages_the_robot() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    let mind = phone.vault.mind.clone();
    *lock(&mind.free) = Some(1_400_000_000);
    download(&phone)?;
    hosted_without_voice(&phone, &home)?;
    let full = Stage::Failed(Trouble::Memory);
    phone.wait(|state| state.voice.stage == full)?;
    phone.status(&home, |status| status.host_trouble == Some(Trouble::Memory))?;
    let robot = home.key();
    assert_eq!(rehearse(&phone, &home)?, Some(Trouble::Memory));
    phone.ask(Command::SetCalm { robot, calm: true })?;
    assert!(phone.online(&home)?.calm);

    *lock(&mind.free) = None;
    phone.ask(Command::RetryVoice)?;
    phone.status(&home, |status| status.host_ready)?;
    assert_eq!(rehearse(&phone, &home)?, None);
    assert!(!phone.status(&home, |status| status.host_ready)?.playing);

    home.event(Event::WakeGesture)?;
    answer(&home, &[YES])?;
    assert_eq!(rehearse(&phone, &home)?, Some(Trouble::Playing));
    phone.run_out_of_memory()?;
    until(&home, |state| state.connected.is_none())?;
    phone.wait(|state| state.voice.stage == full)?;
    while mind.loaded() > 0 {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(phone.online(&home)?.playing);
    phone.set_visible(false)?;
    phone.set_visible(true)?;
    let calm = phone.ask(Command::SetCalm { robot, calm: false })?;
    assert_eq!(calm.voice.stage, full);

    phone.ask(Command::RetryVoice)?;
    listening(&home)?;
    *lock(&mind.starved) = true;
    home.say(RIGHT)?;
    phone.wait(|state| state.voice.stage == full)?;
    until(&home, |state| state.connected.is_none())?;
    phone.status(&home, |status| status.host_trouble == Some(Trouble::Memory))?;
    Ok(())
}

#[test]
fn a_lack_of_memory_or_a_departure_interrupts_the_loading() -> Result {
    let (home, phone) = (Home::new()?, Phone::new()?);
    let mind = phone.vault.mind.clone();
    *lock(&mind.slow) = true;
    download(&phone)?;
    hosted_without_voice(&phone, &home)?;
    mind.begin_slow_work();
    *lock(&mind.free) = Some(0);
    phone.wait(|state| state.voice.stage == Stage::Failed(Trouble::Memory))?;
    mind.rests()?;

    *lock(&mind.free) = None;
    phone.ask(Command::RetryVoice)?;
    mind.begin_slow_work();
    phone.set_visible(false)?;
    assert_eq!((mind.working(), mind.loaded()), (0, 0));
    *lock(&mind.slow) = false;
    phone.set_visible(true)?;
    phone.status(&home, |status| status.host_ready)?;
    Ok(())
}

#[test]
fn a_phone_prepares_its_models_from_the_network_or_from_files() -> Result {
    let phone = Phone::new()?;
    let size = FILES.iter().map(|(.., bytes)| bytes.len() as u64).sum();
    let voice = phone.state()?.voice;
    assert_eq!(
        (voice.stage, voice.received, voice.size),
        (Stage::Missing, 0, size)
    );

    lock(&phone.vault.internet).push(&FILES[0].2[..4]);
    *lock(&phone.vault.old) = true;
    let refused = phone.ask(Command::PrepareVoice)?;
    assert_eq!(refused.trouble, Some(Trouble::Processor));
    assert_eq!(refused.voice.stage, Stage::Missing);
    *lock(&phone.vault.old) = false;
    phone.ask(Command::PrepareVoice)?;
    let stopped = phone.wait(|state| state.trouble.is_some())?;
    assert_eq!(stopped.trouble, Some(Trouble::Download));
    assert_eq!(
        (stopped.voice.stage, stopped.voice.received),
        (Stage::Missing, 4)
    );

    lock(&phone.vault.internet).extend([&b"juger une reponsf"[..], &FILES[0].2[4..]]);
    phone.ask(Command::PrepareVoice)?;
    let damaged = phone.wait(|state| state.trouble == Some(Trouble::Models))?;
    assert_eq!(damaged.voice.received, FILES[0].2.len() as u64);

    let wrong = phone.write("autre.bin", b"juger une reponsf")?;
    let unread = phone.write("suite.bin", FILES[1].2)?;
    let paths = vec![wrong, unread];
    phone.ask(Command::ImportVoice {
        paths: paths.clone(),
    })?;
    phone.wait(|state| state.trouble == Some(Trouble::Models))?;
    assert!(!paths.iter().any(|path| Path::new(path).exists()));
    let file = phone.write("jeu.bin", FILES[1].2)?;
    phone.ask(Command::ImportVoice { paths: vec![file] })?;
    let stored = phone.wait(|state| state.voice.stage == Stage::Stored)?;
    assert_eq!((stored.voice.received, stored.trouble), (size, None));
    assert_eq!(phone.restart()?.state()?.voice.stage, Stage::Stored);
    Ok(())
}
