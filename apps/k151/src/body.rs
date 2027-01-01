use std::borrow::Cow;
use std::collections::VecDeque;
use std::io;
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard};

use mayoli_core::{
    Action, ActionFailure, ActionId, CriticalIncident, Event, HeadMotion, ListenId,
    ListeningIndicator, SpokenPrompt, VoiceLink,
};
use mayoli_host::line::lock;
use mayoli_host::sound::{Ear, Hearing, RATE, Speech};
use mayoli_modules::{Error, Package, Slot, quiz};
use mayoli_setup::robot::{self, File, Heard, Profile, Robot, Stored};
use mayoli_setup::{Service, Trouble};

use crate::display::{Page, Place};
use crate::gestures::{Gesture, Gestures};
use crate::robot::VoiceLine;
use crate::vault::{Vault, Wifi};
use crate::{Board, Fault, feedback};

const BLIND_MS: u64 = 500;
const LAUNCH_STEP_MS: u64 = 20_000;
const JOIN_MS: u64 = 20_000;
const HOTSPOT_MS: u64 = 10 * 60_000;
const FAREWELL_MS: u64 = 30_000;
const WITHDRAWN_MS: u64 = 5_000;

pub trait Hardware: Board + Send + 'static {
    fn rest(&mut self);
    fn say(&mut self, clip: Vec<u8>) -> Result<(), Fault>;
    fn show_page(&mut self, page: &Page) -> Result<(), Fault>;
    fn release_head(&mut self) -> Result<(), Fault>;
    fn open_hotspot(&mut self, name: &str, password: &str) -> Result<(), Fault>;
    fn close_hotspot(&mut self) -> Result<(), Fault>;
    fn join(&mut self, wifi: Option<&Wifi>) -> Result<(), Fault>;
    fn address(&self) -> Option<String>;
    fn shelter<T: Send>(&self, work: impl FnOnce() -> io::Result<T> + Send) -> io::Result<T>;
}

enum Audio {
    Quiet,
    Speaking(ActionId),
    Listening {
        action_id: ActionId,
        listen_id: ListenId,
        ear: Ear,
    },
    Stuck(Option<ListenId>),
}

struct Hotspot {
    name: String,
    password: String,
    until_ms: u64,
}

pub struct Body<H> {
    pub hardware: H,
    vault: Vault,
    gestures: Gestures,
    waiting: VecDeque<Gesture>,
    readable_ms: u64,
    audio: Audio,
    motion: Option<ActionId>,
    armed: bool,
    sign: ListeningIndicator,
    page: Option<Page>,
    page_until_ms: Option<u64>,
    speech: Option<Speech>,
    wifi: Option<Wifi>,
    leaving: bool,
    hotspot: Option<Hotspot>,
}

fn digits(count: usize) -> Option<String> {
    let mut random = vec![0; count];
    getrandom::getrandom(&mut random).ok()?;
    Some(
        random
            .iter()
            .map(|byte| (b'0' + byte % 10) as char)
            .collect(),
    )
}

pub fn clip(package: &Package<'_>, prompt: SpokenPrompt) -> Result<Vec<u8>, Fault> {
    let clips = package.playback(prompt, quiz::Gesture::Character);
    let clips: Vec<_> = clips.map_err(|_| Fault::Protocol)?.collect();
    Ok(clips.concat())
}

impl<H: Hardware> Body<H> {
    fn watch(&mut self) {
        let now = self.hardware.now_ms();
        match self.hardware.controls() {
            Ok(controls) => {
                self.readable_ms = now;
                if controls.head && self.motion.is_some() {
                    self.hardware.release_head().unwrap_or_default();
                }
                self.waiting.extend(self.gestures.update(now, controls));
            }
            Err(_) if now.saturating_sub(self.readable_ms) >= BLIND_MS => {
                self.gestures = Gestures::default();
                self.waiting.extend([Gesture::Stop, Gesture::CancelReset]);
                self.readable_ms = now;
            }
            Err(_) => {}
        }
    }

    fn abandons_launch(&self) -> bool {
        let abandons = |gesture: &Gesture| matches!(gesture, Gesture::Stop | Gesture::Withdraw);
        self.waiting.iter().any(abandons)
    }

    fn show(&mut self, sign: ListeningIndicator) -> Result<(), Fault> {
        let listens = matches!(self.audio, Audio::Listening { .. } | Audio::Stuck(_));
        if sign == ListeningIndicator::MicOff && listens {
            self.stop_audio()?;
        }
        self.sign = sign;
        self.draw()
    }

    fn draw(&mut self) -> Result<(), Fault> {
        match &self.page {
            Some(page) if self.sign == ListeningIndicator::MicOff => self.hardware.show_page(page),
            _ => self.hardware.show(self.sign),
        }
    }

    fn turn_page(&mut self, page: Option<Page>) -> bool {
        self.page = page;
        self.page_until_ms = None;
        let closed = !matches!(self.audio, Audio::Stuck(_));
        closed && self.sign == ListeningIndicator::MicOff && self.draw().is_ok()
    }

    pub fn recover(&mut self) -> Result<(), Fault> {
        self.stop_audio()?;
        self.draw()
    }

    fn announce_withdrawal(&mut self) {
        self.turn_page(Some(Page::Withdrawn));
        self.page_until_ms = Some(self.hardware.now_ms() + WITHDRAWN_MS);
    }

    fn close_old_page(&mut self) {
        let now = self.hardware.now_ms();
        if self.page_until_ms.is_some_and(|until| now >= until) {
            self.turn_page(None);
        }
    }

    fn stop_audio(&mut self) -> Result<(), Fault> {
        let listen_id = match std::mem::replace(&mut self.audio, Audio::Quiet) {
            Audio::Listening { listen_id, ear, .. } => {
                self.speech = Some(ear.into_speech());
                Some(listen_id)
            }
            Audio::Stuck(listen_id) => listen_id,
            Audio::Quiet | Audio::Speaking(_) => None,
        };
        let stopped = self.hardware.stop_audio();
        if stopped.is_err() {
            self.audio = Audio::Stuck(listen_id);
        }
        stopped
    }

    fn open_mic(&mut self, action_id: ActionId, listen_id: ListenId) -> Result<(), Fault> {
        let ear = Ear::new(RATE).map_err(|_| Fault::Hardware)?;
        self.hardware.open_mic()?;
        self.audio = Audio::Listening {
            action_id,
            listen_id,
            ear,
        };
        Ok(())
    }

    fn sound(&mut self) -> Option<Event> {
        match &mut self.audio {
            Audio::Quiet | Audio::Stuck(_) => None,
            &mut Audio::Speaking(action_id) => {
                let event = match self.hardware.playback_finished() {
                    Ok(false) => return None,
                    Ok(true) => Event::ActionCompleted { action_id },
                    Err(_) => Event::ActionFailed {
                        action_id,
                        reason: ActionFailure::SpeechPlayback,
                    },
                };
                self.stop_audio().unwrap_or_default();
                Some(event)
            }
            Audio::Listening {
                action_id,
                listen_id,
                ear,
            } => {
                let (action_id, listen_id) = (*action_id, *listen_id);
                match self.hardware.sample() {
                    Ok(frame) => ear.hear(frame.iter().copied()).map(|heard| match heard {
                        Hearing::Speech => Event::SpeechCaptured { listen_id },
                        Hearing::Silence => Event::SilenceTimeout { listen_id },
                    }),
                    Err(_) => {
                        self.stop_audio().unwrap_or_default();
                        self.speech = None;
                        Some(Event::ActionFailed {
                            action_id,
                            reason: ActionFailure::MicrophoneCapture,
                        })
                    }
                }
            }
        }
    }

    fn start_motion(&mut self, action_id: ActionId, motion: HeadMotion) -> bool {
        self.armed = true;
        let started = self.hardware.start_motion(motion).is_ok();
        self.motion = started.then_some(action_id);
        started
    }

    fn turn_head(&mut self) -> Option<Event> {
        let action_id = self.motion?;
        let event = match self.hardware.motion_finished() {
            Ok(false) => return None,
            Ok(true) => Event::ActionCompleted { action_id },
            Err(_) => {
                self.hardware.release_head().unwrap_or_default();
                Event::ActionFailed {
                    action_id,
                    reason: ActionFailure::HeadActuator,
                }
            }
        };
        self.motion = None;
        Some(event)
    }

    fn rest_head(&mut self) {
        self.motion = None;
        self.armed = self.armed && self.hardware.release_head().is_err();
    }

    fn cease(&mut self, action: Action) -> Result<(), Fault> {
        match action {
            Action::CloseMic { .. } | Action::StopSpeech => return self.stop_audio(),
            Action::StopSending | Action::ClearExchange { .. } => self.speech = None,
            Action::AlertAdult(incident) => self.hardware.alert_adult(incident),
            _ => {}
        }
        Ok(())
    }

    fn place(&mut self) -> Option<Place> {
        if let Some(address) = self.hardware.address() {
            return Some(Place::Home(address));
        }
        let until_ms = self.hardware.now_ms() + HOTSPOT_MS;
        let hotspot = match self.hotspot.take() {
            Some(open) => Hotspot { until_ms, ..open },
            None => {
                let hotspot = Hotspot {
                    name: format!("Mayoli-{}", digits(4)?),
                    password: digits(10)?,
                    until_ms,
                };
                self.hardware
                    .open_hotspot(&hotspot.name, &hotspot.password)
                    .ok()?;
                hotspot
            }
        };
        let place = Place::Hotspot {
            name: hotspot.name.clone(),
            password: hotspot.password.clone(),
        };
        self.hotspot = Some(hotspot);
        Some(place)
    }

    fn close_old_hotspot(&mut self) {
        let now = self.hardware.now_ms();
        let old = |hotspot: &Hotspot| now >= hotspot.until_ms;
        if self.hotspot.as_ref().is_some_and(old) && self.hardware.close_hotspot().is_ok() {
            self.hotspot = None;
        }
    }

    fn reach_home(&mut self, wifi: &Wifi) -> Option<String> {
        self.hardware.join(Some(wifi)).ok()?;
        let deadline = self.hardware.now_ms() + JOIN_MS;
        while self.hardware.now_ms() < deadline {
            if let Some(address) = self.hardware.address() {
                let (vault, hardware) = (&self.vault, &self.hardware);
                return hardware
                    .shelter(|| vault.store_wifi(wifi))
                    .ok()
                    .map(|()| address);
            }
            self.watch();
            self.hardware.rest();
        }
        None
    }

    fn leave_home(&mut self) {
        self.wifi = None;
        let left = self.hardware.join(None);
        let vault = &self.vault;
        let forgotten = self.hardware.shelter(|| vault.forget_wifi());
        self.leaving = left.is_err() || forgotten.is_err();
    }

    fn speak_launch(&mut self, clip: Vec<u8>) -> Result<(), Fault> {
        self.hardware.say(clip)?;
        let deadline = self.hardware.now_ms() + LAUNCH_STEP_MS;
        while !self.hardware.playback_finished()? {
            self.watch();
            if self.abandons_launch() || self.hardware.now_ms() >= deadline {
                return Err(Fault::Withdrawn);
            }
            self.hardware.rest();
        }
        Ok(())
    }
}

impl<H: Hardware> robot::Board for Body<H> {
    fn now_ms(&self) -> u64 {
        self.hardware.now_ms()
    }

    fn show_code(&mut self, code: Option<&str>) {
        let page = code.map(|code| Page::Code {
            code: code.to_owned(),
            place: self.place(),
        });
        if page.is_some() || matches!(self.page, Some(Page::Code { .. })) {
            self.turn_page(page);
        }
    }

    fn join_wifi(&mut self, ssid: &str, password: &str) -> Option<String> {
        let wifi = Wifi {
            ssid: ssid.to_owned(),
            password: password.to_owned(),
        };
        let address = self.reach_home(&wifi);
        if address.is_none() {
            let previous = self.wifi.as_ref();
            self.hardware.join(previous).unwrap_or_default();
            return None;
        }
        self.wifi = Some(wifi);
        self.leaving = false;
        let until_ms = self.hardware.now_ms() + FAREWELL_MS;
        if let Some(hotspot) = &mut self.hotspot {
            hotspot.until_ms = until_ms;
        }
        address
    }

    fn store(&mut self, file: File<'_>, bytes: &[u8]) -> io::Result<()> {
        let vault = &self.vault;
        self.hardware.shelter(|| vault.store(file, bytes))
    }

    fn promote(&mut self, game: &str) -> io::Result<()> {
        let vault = &self.vault;
        self.hardware.shelter(|| vault.promote(game))
    }

    fn erase_game(&mut self, game: &str) -> io::Result<()> {
        let vault = &self.vault;
        self.hardware.shelter(|| vault.erase_game(game))
    }

    fn perform(&mut self, game: &Package<'_>, action: Action) -> Result<(), Error> {
        match action {
            Action::SetIndicator { indicator, .. } => {
                self.show(indicator).map_err(|_| Error::Launch)
            }
            Action::Speak { prompt, .. } => {
                let spoken = clip(game, prompt).and_then(|clip| self.speak_launch(clip));
                let stopped = self.stop_audio();
                spoken.and(stopped).map_err(|_| Error::Launch)
            }
            _ => self.cease(action).map_err(|_| Error::Shutdown),
        }
    }
}

type Shared<H> = Arc<Mutex<Robot<Body<H>>>>;

pub struct Mayoli<H> {
    robot: Shared<H>,
}

impl<H: Hardware> Mayoli<H> {
    pub fn wake(
        mut hardware: H,
        vault: Vault,
        profile: Profile,
        supplied: &'static [u8],
    ) -> Result<Self, Trouble> {
        let kept = hardware
            .shelter(|| vault.load())
            .map_err(|_| Trouble::Storage)?;
        hardware.join(kept.wifi.as_ref()).unwrap_or_default();
        let body = Body {
            readable_ms: hardware.now_ms(),
            hardware,
            vault,
            gestures: Gestures::default(),
            waiting: VecDeque::new(),
            audio: Audio::Quiet,
            motion: None,
            armed: false,
            sign: ListeningIndicator::MicOff,
            page: None,
            page_until_ms: None,
            speech: None,
            wifi: kept.wifi,
            leaving: false,
            hotspot: None,
        };
        let installed = kept.games.into_values().map(Cow::Owned);
        let stored = Stored {
            record: kept.record,
            notices: kept.notices,
            games: [Cow::Borrowed(supplied)]
                .into_iter()
                .chain(installed)
                .collect(),
        };
        let robot = Robot::open(body, profile, stored)?;
        Ok(Self {
            robot: Arc::new(Mutex::new(robot)),
        })
    }

    pub fn robot(&self) -> MutexGuard<'_, Robot<Body<H>>> {
        lock(&self.robot)
    }

    pub fn receive(&self, adults: TcpListener, hosts: TcpListener) -> io::Result<[Service; 2]> {
        let line = VoiceLine::new(self.robot.clone());
        Ok([
            Service::start(adults, self.robot.clone())?,
            Service::admit(hosts, move |stream, known| {
                line.serve(&stream, known).unwrap_or_default();
            })?,
        ])
    }

    pub fn beat(&self) {
        let mut robot = self.robot();
        let now_ms = robot.board().hardware.now_ms();
        heed(&mut robot);
        let board = robot.board();
        let news = [board.turn_head(), board.sound()];
        let clock = Event::TimeAdvanced { now_ms };
        for event in news.into_iter().flatten().chain([clock]) {
            robot.event(event).unwrap_or_default();
            settle(&mut robot);
        }
        if let Audio::Stuck(listen_id) = robot.board().audio {
            if close_mic(&mut robot, listen_id) {
                settle(&mut robot);
                robot.board().draw().unwrap_or_default();
            }
        }
        let playing = robot.is_playing();
        let board = robot.board();
        if !playing || board.motion.is_none() {
            board.rest_head();
        }
        if board.leaving {
            board.leave_home();
        }
        board.close_old_page();
        board.close_old_hotspot();
    }
}

fn heed<H: Hardware>(robot: &mut Robot<Body<H>>) {
    robot.board().watch();
    while let Some(gesture) = robot.board().waiting.pop_front() {
        obey(robot, gesture).unwrap_or_default();
        settle(robot);
    }
}

fn obey<H: Hardware>(robot: &mut Robot<Body<H>>, gesture: Gesture) -> Result<(), Trouble> {
    let asks = robot.board().page == Some(Page::Reset);
    match gesture {
        Gesture::Wake => robot.event(Event::WakeGesture),
        Gesture::Stop => robot.event(Event::StopGesture),
        Gesture::Withdraw => {
            let board = robot.board();
            board.show(ListeningIndicator::MicOff).unwrap_or_default();
            let withdrawn = robot.withdraw_voice();
            settle(robot);
            robot.board().announce_withdrawal();
            withdrawn
        }
        Gesture::Pair if !robot.is_playing() => robot.pairing_gesture(),
        Gesture::AskReset if !robot.is_playing() => {
            let board = robot.board();
            if board.turn_page(Some(Page::Reset)) {
                board.gestures.ask(board.hardware.now_ms());
            } else {
                board.turn_page(None);
            }
            Ok(())
        }
        Gesture::ConfirmReset if asks => {
            let board = robot.board();
            if let Some(hotspot) = &mut board.hotspot {
                hotspot.until_ms = 0;
            }
            board.leave_home();
            board.turn_page(None);
            robot.reset()
        }
        Gesture::CancelReset if asks => {
            robot.board().turn_page(None);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn close_mic<H: Hardware>(robot: &mut Robot<Body<H>>, listen_id: Option<ListenId>) -> bool {
    let closed = robot.board().stop_audio().is_ok();
    if let Some(listen_id) = listen_id.filter(|_| closed) {
        robot.mic_closed(listen_id);
    }
    closed
}

fn settle<H: Hardware>(robot: &mut Robot<Body<H>>) {
    while let Some(action) = robot.next_action() {
        let feedback = match action {
            Action::SetIndicator {
                action_id,
                indicator,
            } => {
                let shown = robot.board().show(indicator);
                feedback(action_id, shown, ActionFailure::IndicatorDisplay)
            }
            Action::Speak { action_id, prompt } => {
                let package = robot.playing_slot().and_then(Slot::active);
                let clip = package.map_or(Err(Fault::Protocol), |package| clip(package, prompt));
                let board = robot.board();
                let spoken = clip.and_then(|clip| board.hardware.say(clip));
                if spoken.is_ok() {
                    board.audio = Audio::Speaking(action_id);
                    continue;
                }
                board.stop_audio().unwrap_or_default();
                feedback(action_id, spoken, ActionFailure::SpeechPlayback)
            }
            Action::OpenMic {
                action_id,
                listen_id,
                destination,
                ..
            } => {
                let opened = open_mic(robot, action_id, listen_id, destination);
                if opened.is_err() {
                    robot.board().stop_audio().unwrap_or_default();
                }
                feedback(action_id, opened, ActionFailure::MicrophoneCapture)
            }
            Action::CloseMic { listen_id } => {
                if close_mic(robot, listen_id) {
                    continue;
                }
                Event::CriticalIncident(CriticalIncident::ListeningIndicator)
            }
            Action::HeadMotion { action_id, motion } => {
                if robot.board().start_motion(action_id, motion) {
                    continue;
                }
                robot.board().rest_head();
                feedback(action_id, Err(Fault::Hardware), ActionFailure::HeadActuator)
            }
            Action::RequestHostTurn(_) | Action::RequestPauseCommand { .. } => {
                let speech = robot.board().speech.take();
                let heard = speech.map(|speech| Heard {
                    samples: speech.samples,
                    clipped: speech.clipped,
                });
                robot.ask(action, heard).unwrap_or_default();
                continue;
            }
            Action::StopSpeech
            | Action::StopSending
            | Action::ClearExchange { .. }
            | Action::AlertAdult(_)
            | Action::Express(_) => {
                robot.board().cease(action).unwrap_or_default();
                continue;
            }
        };
        robot.event(feedback).unwrap_or_default();
    }
}

fn open_mic<H: Hardware>(
    robot: &mut Robot<Body<H>>,
    action_id: ActionId,
    listen_id: ListenId,
    destination: VoiceLink,
) -> Result<(), Fault> {
    robot.board().hardware.prepare_mic()?;
    heed(robot);
    let now_ms = robot.board().hardware.now_ms();
    robot
        .event(Event::TimeAdvanced { now_ms })
        .unwrap_or_default();
    let awaited = |slot: &Slot<'_>| {
        slot.snapshot().active_listen_id == Some(listen_id) && slot.access().allows(destination)
    };
    if !robot.playing_slot().is_some_and(awaited) {
        return Err(Fault::Protocol);
    }
    robot.board().open_mic(action_id, listen_id)
}
