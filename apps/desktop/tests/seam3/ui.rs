use std::num::NonZeroU64;

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mayoli_core::{ActionId, DrawStrategy, GameVisibility, ListeningIndicator, Route};
use mayoli_desktop::app::{Answer, Mayoli, Outside, app, palette};
use mayoli_desktop::line::Dial;
use mayoli_desktop::settings::{Address, Identity, Loan, Network, Peer, Settings};
use mayoli_desktop::target::{Change, INTEGRATED, Input, remote};
use mayoli_host::line::{Place, Service, attend};
use mayoli_host::models::Models;
use mayoli_host::{Cancel, Error, Host, Judge, Model};
use mayoli_modules::Hex;
use mayoli_setup::{Candidate, Device, Installed, Limits, Routes, Status};
use rune::credentials::Credentials;
use rune::{
    AppHandle, Env, Key, KeyEvent, Mods, PowerEvent, PresentedOutcome, Runtime, TouchPhase,
};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::game::{Game, nowhere};
use crate::line::Ears;
use crate::shelf::{Home, QUIZ, game as signed};

pub struct Agreeable;

impl Judge for Agreeable {
    fn choose(&mut self, _: &str, _: &str, _: u8, _: &Cancel) -> Result<u8, Error> {
        Ok(0)
    }
}

pub struct Around {
    pub home: Home,
    pub robot: Place,
    pub models: Models,
    pub service: Arc<Service<Ears, Agreeable>>,
    pub load_engines: Arc<dyn Fn() -> Result<(), Error> + Send + Sync>,
}

impl Around {
    pub fn new(home: Home) -> Self {
        let service = Arc::new(Service::new(home.library.clone()));
        let loading = service.clone();
        Self {
            robot: nowhere().place,
            models: Models {
                folder: home.folder.path().join("models"),
                needed: &[],
            },
            load_engines: Arc::new(move || loading.load(|| Ok(Host::new(Ears, Agreeable)))),
            service,
            home,
        }
    }
}

pub struct Screen {
    pub rt: Runtime<Mayoli>,
    pub handle: AppHandle<Mayoli>,
    pub inbox: Receiver<Input>,
    pub home: Home,
    shown: u64,
}

pub fn adult(answer: Answer) {
    answer(true);
}

fn child(answer: Answer) {
    answer(false);
}

impl Screen {
    fn open(store: &Credentials, authenticate: fn(Answer)) -> Self {
        let around = Around::new(Home::default());
        Self::among(around, store, authenticate, 760.0)
    }

    pub fn among(
        around: Around,
        store: &Credentials,
        authenticate: fn(Answer),
        height: f32,
    ) -> Self {
        let (inputs, inbox) = channel();
        let Around {
            home,
            robot,
            models,
            service,
            load_engines,
        } = around;
        let app = app(Outside {
            inputs,
            integrated: nowhere(),
            open_door: Box::new(|_| Err(std::io::ErrorKind::AddrInUse.into())),
            attend: Box::new(move |contact, secret, heard| {
                attend(contact, secret, service.clone(), heard)
            }),
            locate: Box::new(move |_| robot.clone()),
            authenticate,
            store: store.clone(),
            library: home.library.clone(),
            models,
            load_engines,
        });
        let handle = app.handle();
        let env = Env {
            system_dark: false,
            scale: 1.0,
        };
        let mut screen = Self {
            rt: app.headless_runtime_with_on_ready((560.0, height), env),
            handle,
            inbox,
            home,
            shown: 0,
        };
        screen.rt.frame(0.0);
        screen
    }

    fn started() -> (Self, Credentials) {
        let store = Credentials::memory();
        let mut screen = Self::open(&store, adult);
        assert!(matches!(
            screen.next(),
            Input::Visibility(GameVisibility::Visible)
        ));
        assert_eq!(screen.dialled().link, INTEGRATED);
        (screen, store)
    }

    pub fn leave(self) -> Home {
        self.home
    }

    pub fn frame(&mut self) {
        self.rt.frame(1.0 / 60.0);
    }

    pub fn next(&mut self) -> Input {
        for _ in 0..500 {
            self.frame();
            if let Ok(input) = self.inbox.recv_timeout(Duration::from_millis(5)) {
                return input;
            }
        }
        panic!("the screen stayed silent");
    }

    fn dialled(&mut self) -> Dial {
        match self.next() {
            Input::HostChosen(dial) => dial,
            _ => panic!("no host was chosen"),
        }
    }

    fn quiet(&mut self) -> bool {
        self.frame();
        self.frame();
        self.inbox.try_recv().is_err()
    }

    pub fn until(&mut self, key: &str) -> bool {
        (0..500).any(|_| {
            self.frame();
            thread::sleep(Duration::from_millis(1));
            self.rt.find(key).is_some()
        })
    }

    pub fn wait(&mut self, reached: impl Fn(&Self) -> bool) {
        for _ in 0..3_000 {
            self.frame();
            if reached(self) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("the screen never got there: {:#?}", self.everything());
    }

    pub fn says(&mut self, key: &str, words: &str) {
        let shown = |s: &Self| s.read(key).is_some_and(|text| text.contains(words));
        self.wait(shown);
    }

    pub fn everything(&self) -> Vec<String> {
        let elements = self.rt.elements();
        elements.iter().filter_map(|e| e.text.clone()).collect()
    }

    pub fn panel(&mut self, tab: &str) {
        if self.rt.find("panel").is_none() {
            self.click("adult");
            assert!(self.until("panel"));
        }
        self.click(tab);
        self.frame();
    }

    pub fn click(&mut self, key: &str) {
        self.frame();
        while self.rt.elements().iter().any(|e| e.moving) {
            self.frame();
        }
        let Some((x, y)) = self.rt.find(key) else {
            panic!("no {key} among {:#?}", self.everything());
        };
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.frame();
    }

    pub fn key(&mut self, key: Key) {
        self.rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
    }

    pub fn write(&mut self, key: &str, words: &str) {
        self.click(key);
        self.rt.key(KeyEvent {
            key: Key::Command('a'),
            mods: Mods {
                cmd: true,
                ..Mods::NONE
            },
        });
        self.key(Key::Text(words.to_owned()));
        self.frame();
    }

    fn present(&mut self, outcome: PresentedOutcome) {
        self.frame();
        for id in self.rt.core_mut().take_after_presented() {
            self.rt.core_mut().answer_after_presented(id, outcome);
        }
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Mayoli) + Send + 'static) {
        self.handle.update(|s, _| change(s));
        self.frame();
    }

    fn show(&mut self, indicator: ListeningIndicator) -> ActionId {
        self.shown += 1;
        let action_id = ActionId::new(NonZeroU64::new(self.shown).unwrap());
        self.handle
            .update(move |s, tx| s.show(action_id, indicator, tx));
        action_id
    }

    fn label(&self, key: &str) -> String {
        let elements = self.rt.elements();
        let found = elements.iter().find(|e| e.key.as_deref() == Some(key));
        found.unwrap().label.clone().unwrap_or_default()
    }

    fn read(&self, key: &str) -> Option<String> {
        let elements = self.rt.elements();
        let found = elements.iter().find(|e| e.key.as_deref() == Some(key));
        Some(found?.text.clone().unwrap_or_default())
    }

    pub fn words(&self, key: &str) -> String {
        self.read(key).unwrap()
    }
}

fn someone() -> Identity {
    Identity::parse(&"0a".repeat(32)).unwrap()
}

#[test]
fn a_click_a_touch_or_enter_on_the_character_is_the_same_gesture() {
    let (mut screen, _) = Screen::started();
    screen.click("character");
    assert!(matches!(screen.next(), Input::Tap));
    let (x, y) = screen.rt.find("character").unwrap();
    screen.rt.touch(1, TouchPhase::Started, x, y, 1.0);
    screen.rt.touch(1, TouchPhase::Ended, x, y, 1.1);
    assert!(matches!(screen.next(), Input::Tap));
    screen.key(Key::Enter);
    assert!(matches!(screen.next(), Input::Tap));
    assert!(screen.quiet());
}

#[test]
fn the_stop_button_and_escape_stop_the_game_without_any_host() {
    let (mut screen, _) = Screen::started();
    screen.click("stop");
    assert!(matches!(screen.next(), Input::Stop));
    screen.key(Key::Escape);
    assert!(matches!(screen.next(), Input::Stop));
    assert!(screen.quiet());
}

#[test]
fn a_sign_is_confirmed_once_on_screen_and_never_moves_even_with_reduced_motion() {
    for reduced in [false, true] {
        let (mut screen, _) = Screen::started();
        screen.rt.set_system_reduced_motion(reduced);
        screen.frame();
        let place = screen.rt.presented("character");
        for (indicator, words) in [
            (ListeningIndicator::Attentive, "Mayoli écoute"),
            (
                ListeningIndicator::PausedListening,
                "En pause, Mayoli écoute",
            ),
            (ListeningIndicator::MicOff, "Micro coupé"),
        ] {
            let shown = screen.show(indicator);
            screen.present(PresentedOutcome::Discarded);
            assert!(screen.inbox.try_recv().is_err());
            screen.present(PresentedOutcome::Presented(None));
            assert_eq!(screen.words("sign"), words);
            assert_eq!(screen.rt.presented("character"), place);
            assert!(screen.rt.elements().iter().all(|e| !e.moving));
            assert!(matches!(
                screen.next(),
                Input::Done { action_id, failure: None } if action_id == shown
            ));
        }
    }
}

#[test]
fn a_sign_waiting_for_the_screen_never_blocks_the_game_or_replaces_a_newer_one() {
    let (mut screen, _) = Screen::started();
    screen.show(ListeningIndicator::Attentive);
    screen.frame();
    let overtaken = screen.rt.core_mut().take_after_presented();
    let current = screen.show(ListeningIndicator::MicOff);
    screen.frame();
    for id in overtaken {
        let core = screen.rt.core_mut();
        core.answer_after_presented(id, PresentedOutcome::Discarded);
    }
    screen.frame();
    assert_eq!(screen.words("sign"), "Micro coupé");
    screen.change(|s| s.seen(false));
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Hidden)
    ));
    assert!(matches!(screen.next(), Input::Done { action_id, .. } if action_id == current));
}

#[test]
fn the_character_announces_only_what_a_gesture_does() {
    let (mut screen, _) = Screen::started();
    let mut game = Game::open();
    let mut announced = |game: &Game| {
        let state = game.state();
        screen.change(move |s| {
            s.follow(state);
        });
        screen.label("character")
    };
    assert_eq!(announced(&game), "Réveiller Mayoli");
    game.start_quiz();
    assert_eq!(announced(&game), "Mayoli");
    for visibility in [GameVisibility::Hidden, GameVisibility::Visible] {
        game.send(Input::Visibility(visibility));
    }
    assert_eq!(announced(&game), "Reprendre le jeu");
}

#[test]
fn hiding_minimizing_locking_or_sleeping_leaves_the_game_until_the_window_returns() {
    let (mut screen, _) = Screen::started();
    screen.change(move |s| s.seen(false));
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Hidden)
    ));
    let shown = screen.show(ListeningIndicator::MicOff);
    assert!(matches!(screen.next(), Input::Done { action_id, .. } if action_id == shown));
    screen.change(move |s| s.seen(true));
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Visible)
    ));
    for (away, back) in [
        (PowerEvent::ScreenLocked, PowerEvent::ScreenUnlocked),
        (PowerEvent::SessionInactive, PowerEvent::SessionActive),
        (PowerEvent::WillSleep, PowerEvent::DidWake { user: true }),
    ] {
        screen.change(move |s| s.power(away));
        assert!(matches!(
            screen.next(),
            Input::Visibility(GameVisibility::Locked)
        ));
        screen.change(move |s| s.power(back));
        assert!(matches!(
            screen.next(),
            Input::Visibility(GameVisibility::Visible)
        ));
    }
    for (event, visibility) in [
        (PowerEvent::ScreenLocked, Some(GameVisibility::Locked)),
        (PowerEvent::SessionInactive, None),
        (PowerEvent::SessionActive, None),
        (PowerEvent::ScreenUnlocked, Some(GameVisibility::Visible)),
    ] {
        screen.change(move |s| s.power(event));
        let reported = screen.inbox.try_recv().ok().map(|input| match input {
            Input::Visibility(visibility) => visibility,
            _ => panic!("unexpected input"),
        });
        assert_eq!(reported, visibility);
    }
    screen.rt.request_close();
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Closed)
    ));
}

#[test]
fn only_a_verified_adult_opens_the_settings_and_the_game_waits_meanwhile() {
    let mut screen = Screen::open(&Credentials::memory(), child);
    screen.next();
    screen.dialled();
    screen.click("adult");
    assert!(screen.quiet());
    assert_eq!(screen.rt.find("panel"), None);

    let (mut screen, _) = Screen::started();
    screen.click("adult");
    assert!(screen.until("panel"));
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Hidden)
    ));
    screen.change(move |s| s.power(PowerEvent::ScreenLocked));
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Locked)
    ));
    screen.change(move |s| s.power(PowerEvent::ScreenUnlocked));
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Visible)
    ));
    assert_eq!(screen.rt.find("panel"), None);
}

#[test]
fn an_approval_from_before_the_window_left_never_opens_the_settings() {
    static ANSWER: Mutex<Option<Answer>> = Mutex::new(None);
    let mut screen = Screen::open(&Credentials::memory(), |answer| {
        *ANSWER.lock().unwrap() = Some(answer);
    });
    screen.next();
    screen.dialled();
    let ask = |screen: &mut Screen| {
        screen.click("adult");
        screen.frame();
        ANSWER.lock().unwrap().take().unwrap()
    };
    let leave = |screen: &mut Screen| {
        screen.change(|s| {
            s.power(PowerEvent::ScreenLocked);
            s.power(PowerEvent::ScreenUnlocked);
        });
    };
    let answer = ask(&mut screen);
    leave(&mut screen);
    answer(true);
    assert!(!screen.until("panel"));
    ask(&mut screen)(true);
    leave(&mut screen);
    assert!(!screen.until("panel"));
    ask(&mut screen)(true);
    assert!(screen.until("panel"));
}

#[test]
fn the_adult_chooses_another_host_and_the_choice_survives_a_restart() {
    let (mut screen, store) = Screen::started();
    screen.click("adult");
    assert!(screen.until("panel"));
    screen.click("host-lan");
    assert!(screen.until("host-identity"));
    screen.write("address", "100.64.0.9");
    screen.write("host-identity", &someone().to_string());
    screen.click("save");
    screen.frame();
    screen.frame();
    assert!(screen.words("message").contains("adresse"));
    screen.click("host-tailscale");
    assert!(screen.until("leaves-home"));
    screen.click("save");
    while !matches!(screen.next(), Input::Visibility(GameVisibility::Visible)) {}
    let mut restarted = Screen::open(&store, adult);
    restarted.next();
    for dial in [screen.dialled(), restarted.dialled()] {
        assert_eq!(dial.link, remote(Route::Tailscale));
        assert_eq!(dial.host, someone().key());
        assert_eq!(dial.place, Place::Other("100.64.0.9".to_owned()));
    }
}

#[test]
fn unreadable_settings_keep_the_game_on_this_computer_until_an_adult_saves() {
    let store = Credentials::memory();
    store.write_account("mayoli", "desktop", b"?").unwrap();
    let mut screen = Screen::open(&store, adult);
    screen.next();
    assert_eq!(screen.dialled().link, INTEGRATED);
    screen.frame();
    assert!(screen.words("warning").contains("illisibles"));
    screen.click("adult");
    assert!(screen.until("panel"));
    assert!(screen.words("message").contains("illisibles"));
    assert!(Settings::load(&store).is_err());
    screen.click("save");
    screen.next();
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Visible)
    ));
    assert_eq!(screen.dialled().link, INTEGRATED);
    assert!(Settings::load(&store).unwrap().is_some());
}

#[test]
fn a_damaged_list_of_games_falls_back_to_the_bundled_one_with_a_warning() {
    let home = Home::default();
    let list = home.folder.path().join("shelf.json");
    std::fs::write(&list, "?").unwrap();
    assert_eq!(shelved(&home).len(), 1);
    let mut screen = Screen::among(Around::new(home), &Credentials::memory(), adult, 760.0);
    screen.says("warning", "La liste des jeux est illisible");
    assert_eq!(std::fs::read(&list).unwrap(), b"?");

    std::fs::remove_file(&list).unwrap();
    std::fs::create_dir(&list).unwrap();
    let unread = screen.home.library.shelf(DrawStrategy::CatalogOrder);
    assert!(matches!(unread, Err(mayoli_modules::Error::Space)));
}

#[test]
fn a_peer_must_be_another_computer_on_the_chosen_network() {
    for (address, lan, tailscale) in [
        ("192.168.1.20", true, false),
        ("100.101.102.103", false, true),
        ("salon.local", true, true),
        (" salon ", true, true),
        ("203.0.113.9", false, false),
        ("127.0.0.1", false, false),
        ("salon/../x", false, false),
        ("", false, false),
    ] {
        assert_eq!(Address::parse(address, Network::Lan).is_some(), lan);
        let parsed = Address::parse(address, Network::Tailscale);
        assert_eq!(parsed.is_some(), tailscale, "{address}");
    }
    let identity = Settings::default().identity();
    assert_eq!(Identity::parse(&identity.to_string()), Some(identity));
    assert_eq!(Identity::parse("0a0b"), None);
    assert_eq!(Identity::parse(&"0g".repeat(32)), None);
}

#[test]
fn a_shared_computer_keeps_the_same_identity() {
    let store = Credentials::memory();
    let mut settings = Settings::default();
    settings.guest = Some(Peer {
        identity: someone(),
        network: Network::Lan,
    });
    settings.save(&store).unwrap();
    let stored = Settings::load(&store).unwrap().unwrap();
    assert_eq!(stored.identity(), settings.identity());
    assert_eq!(stored.guest, settings.guest);
}

#[test]
fn every_text_and_sign_keeps_its_contrast() {
    let mut screen = furnished(&Credentials::memory(), 760.0);
    let mut measured = 0;
    for page in ["game"].into_iter().chain(TABS) {
        if page != "game" {
            screen.panel(page);
        }
        let elements = screen.rt.elements();
        for element in &elements {
            let (Some(ink), Some(style)) = (element.text_color, &element.text_style) else {
                continue;
            };
            let large = style.size >= 24.0 || (style.size >= 18.7 && style.weight >= 700.0);
            let around = std::iter::successors(Some(element), |e| Some(&elements[e.parent?]));
            let paper = around.filter_map(|e| e.effective_fill).next().unwrap();
            let ratio = ink.contrast(paper);
            assert!(
                ratio >= if large { 3.0 } else { 4.5 },
                "{:?} {ratio}",
                element.text
            );
            let family = if style.size >= 24.0 {
                "Fredoka"
            } else {
                "Nunito"
            };
            assert_eq!(style.family.as_deref(), Some(family), "{:?}", element.text);
            measured += 1;
        }
    }
    assert!(measured > 80);
    assert!(palette::SIGN.contrast(palette::FACE) >= 3.0);
    assert!(palette::EDGE.contrast(palette::PAPER) >= 3.0);
}

fn furnished(store: &Credentials, height: f32) -> Screen {
    let home = Home::default();
    let model = Model {
        name: "voix.bin",
        url: "https://example.org/voix.bin",
        size: 2_345_678_901,
        sha256: [0; 32],
    };
    let mut around = Around::new(home);
    around.models.needed = vec![model].leak();
    let status = Status {
        devices: vec![Device {
            id: 1,
            name: "Téléphone de Camille".to_owned(),
            key: Hex([1; 32]),
            controller: true,
        }],
        host: Some(1),
        routes: Routes {
            lan: true,
            tailscale: false,
        },
        revision: 1,
        answering: None,
        host_trouble: None,
        trial: None,
        listening: false,
        playing: false,
        alert: true,
        address: None,
        candidate: Some(Candidate {
            name: "Ordinateur".to_owned(),
            key: Hex([2; 32]),
            controller: true,
        }),
        invitation: None,
        games: shelved(&around.home),
        next: Some(QUIZ.to_owned()),
        calm: false,
        notices: 0,
        limits: Limits {
            file: 0,
            free: 0,
            computes: false,
            motion: false,
        },
    };
    let robots = json!({
        "robots": [{
            "key": Hex([3; 32]),
            "address": "127.0.0.1:0",
            "status": status,
            "changes": [{
                "id": 1,
                "plan": { "type": "removeDevice", "device": 1, "name": "Téléphone de Camille" },
                "trouble": "storage",
            }],
        }],
        "last_change": 1,
    });
    let robots = robots.to_string();
    around.home.library.keep_robots(robots.as_bytes()).unwrap();
    let games = shelved(&around.home);
    let mut screen = Screen::among(around, store, adult, height);
    screen.change(move |s| s.shelved(games, QUIZ.to_owned(), Ok(()), true));
    screen
}

fn shelved(home: &Home) -> Vec<Installed> {
    let shelf = home.library.shelf(DrawStrategy::CatalogOrder).unwrap();
    shelf.slots().filter_map(Installed::of).collect()
}

const TABS: [&str; 4] = ["tab-computer", "tab-robot", "tab-voice", "tab-games"];

#[test]
fn every_setting_answers_to_the_keyboard_alone_and_announces_itself() {
    let mut screen = furnished(&Credentials::memory(), 760.0);
    screen.panel("tab-robot");
    screen.says("robot-state", "ne répond pas");
    for tab in TABS {
        screen.click(tab);
        assert!(screen.until(tab));
        let mut reached = Vec::new();
        for _ in 0..80 {
            screen.key(Key::Tab);
            for _ in 0..3 {
                screen.frame();
            }
            let elements = screen.rt.elements();
            let focused = elements.iter().find(|e| e.focused).unwrap();
            let [_, _, width, height] = focused.visible;
            assert!(width > 0.0 && height > 0.0, "{:?} is hidden", focused.key);
            reached.push(focused.key.clone().unwrap());
        }
        let elements = screen.rt.elements();
        for control in elements.iter().filter(|e| e.focusable) {
            let name = control.accessible_name.as_ref().or(control.label.as_ref());
            let redacted = control.key.as_deref() == Some("password");
            assert!(
                redacted || name.is_some_and(|name| !name.is_empty()),
                "{:?}",
                control.key
            );
            assert!(!control.role.is_empty(), "{:?}", control.key);
            assert!(control.target[3] >= 44.0, "{:?} is too small", control.key);
            let key = control.key.as_ref().unwrap();
            assert!(
                reached.contains(key) || TABS.contains(&key.as_str()),
                "{key} is out of reach on {tab}"
            );
        }
    }
    screen.key(Key::Escape);
    screen.frame();
    assert_eq!(screen.rt.find("panel"), None);
}

#[test]
fn large_system_text_keeps_every_french_word_inside_the_window() {
    let store = Credentials::memory();
    for scale in [1.0, 2.0] {
        let mut screen = furnished(&store, 760.0);
        screen.rt.set_system_text_scale(scale);
        let check = |screen: &mut Screen| {
            for _ in 0..3 {
                screen.frame();
                assert_eq!(screen.rt.zoom(), scale);
            }
            let (window, _) = screen.rt.viewport();
            assert_eq!(window * scale, 560.0);
            for element in screen.rt.elements().iter().filter(|e| e.text.is_some()) {
                let [x, _, width, height] = element.rect;
                assert!(!element.text_cut, "{:?} is cut", element.text);
                assert!(
                    x >= 0.0 && x + width <= window + 0.5,
                    "{:?} leaves the window at {scale}: {:?}",
                    element.text,
                    element.rect
                );
                let style = element.text_style.as_ref().unwrap();
                assert!(height >= style.size, "{:?} is flattened", element.text);
            }
        };
        check(&mut screen);
        for key in ["character", "stop"] {
            let elements = screen.rt.elements();
            let found = elements.iter().find(|e| e.key.as_deref() == Some(key));
            let [_, _, _, shown] = found.unwrap().visible;
            assert!(shown >= 44.0, "{key} is out of sight at {scale}");
        }
        screen.rt.set_system_text_scale(1.0);
        screen.panel("tab-robot");
        screen.says("robot-state", "ne répond pas");
        screen.rt.set_system_text_scale(scale);
        for tab in TABS {
            screen.click(tab);
            check(&mut screen);
        }
    }
}

#[test]
fn an_offline_import_checks_every_model_before_the_engines_start() {
    let model = |name, bytes: &'static [u8], known: &'static [u8]| Model {
        name,
        url: "https://example.org/modele",
        size: bytes.len() as u64,
        sha256: Sha256::digest(known).into(),
    };
    let needed = vec![
        model("voix.bin", b"la voix", b"la voix"),
        model("jeu.bin", b"le jeu", b"le jeu"),
    ];
    let mut around = Around::new(Home::default());
    around.models.needed = needed.leak();
    let folder = around.models.folder.clone();
    let service = around.service.clone();
    let ready = folder.clone();
    around.load_engines = Arc::new(move || {
        service.load(|| match ready.join("jeu.bin").exists() {
            true => Ok(Host::new(Ears, Agreeable)),
            false => Err(Error::InvalidModel),
        })
    });
    let source = around.home.folder.path().join("clé USB");
    std::fs::create_dir(&source).unwrap();
    let voice = source.join("voix.bin");
    std::fs::write(&voice, "la voix").unwrap();
    let writable = std::fs::metadata(&voice).unwrap().permissions();
    let mut protected = writable.clone();
    protected.set_readonly(true);
    std::fs::set_permissions(&voice, protected).unwrap();
    std::fs::write(source.join("jeu.bin"), "le jep").unwrap();
    let mut screen = Screen::among(around, &Credentials::memory(), adult, 1_600.0);
    screen.panel("tab-voice");
    screen.says("engines", "Modèle absent");
    screen.says("voix.bin", "à installer");
    screen.click("import-models");
    screen.rt.resolve_file_dialog(Some(source.clone())).unwrap();
    screen.says("message", "différent de l’original");
    assert!(!folder.join("jeu.bin").exists());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

    std::fs::write(source.join("jeu.bin"), "le jeu").unwrap();
    screen.click("import-models");
    screen.rt.resolve_file_dialog(Some(source)).unwrap();
    screen.says("engines", "sont prêtes");
    screen.says("voix.bin", "prêt");
    assert_eq!(screen.rt.find("download"), None);
    std::fs::set_permissions(&voice, writable).unwrap();
}

#[test]
fn an_adult_reads_a_signed_file_offline_before_it_replaces_a_game() {
    let around = Around::new(Home::default());
    let mut screen = Screen::among(around, &Credentials::memory(), adult, 2_400.0);
    let file = screen.home.folder.path().join("jeu.mayoli");
    std::fs::write(&file, "faux").unwrap();
    let games = shelved(&screen.home);
    screen.change(move |s| s.shelved(games, QUIZ.to_owned(), Ok(()), true));
    screen.panel("tab-games");
    screen.click("find-game");
    screen.frame();
    let official = "https://github.com/creolabshq/mayoli/tree/main/modules";
    assert_eq!(screen.rt.take_url_requests(), [official]);
    let import = |screen: &mut Screen| {
        screen.click("import-game");
        screen.rt.resolve_file_dialog(Some(file.clone())).unwrap();
    };
    import(&mut screen);
    screen.says("message", "pas un jeu Mayoli");
    std::fs::write(&file, signed("autre", 3, 1)).unwrap();
    import(&mut screen);
    screen.says("candidate", "Le jeu des élèves autre");
    assert!(screen.words("candidate-author").contains("Version 3, par "));
    assert!(screen.words("candidate-target").contains("compatible"));
    screen.click("report");
    screen.frame();
    let report = "https://example.org/signaler";
    assert_eq!(screen.rt.take_url_requests(), [report]);
    while screen.inbox.try_recv().is_ok() {}
    std::fs::write(&file, signed(QUIZ, 99, 1)).unwrap();
    import(&mut screen);
    screen.says("candidate-target", "L’auteur diffère");
    assert_eq!(screen.rt.find("install"), None);
    std::fs::write(&file, "faux").unwrap();
    import(&mut screen);
    screen.says("message", "pas un jeu Mayoli");
    assert_eq!(screen.rt.find("candidate"), None);
    std::fs::write(&file, signed("autre", 3, 1)).unwrap();
    import(&mut screen);
    screen.says("candidate", "Le jeu des élèves autre");
    let more = format!("questions+-{QUIZ}");
    screen.click(&more);
    screen.click(&more);
    let adjusted = match screen.next() {
        Input::Manage(Change::Configure(id, settings)) if id == QUIZ => settings,
        _ => panic!("the game was not adjusted"),
    };
    assert_eq!(adjusted.questions, 6);
    assert!(screen.quiet());
    let games = shelved(&screen.home);
    screen.change(move |s| s.shelved(games, QUIZ.to_owned(), Ok(()), true));
    screen.click(&more);
    assert!(matches!(
        screen.next(),
        Input::Manage(Change::Configure(..))
    ));
    screen.click("install");
    let installed = match screen.next() {
        Input::Manage(Change::Install(file)) => file,
        _ => panic!("the game was not installed"),
    };
    assert_eq!(installed, signed("autre", 3, 1));
    assert!(matches!(
        screen.next(),
        Input::Visibility(GameVisibility::Visible)
    ));
    let refused = Err(mayoli_modules::Error::Launch);
    let mut games = shelved(&screen.home);
    screen.change(move |s| s.shelved(games, QUIZ.to_owned(), refused, true));
    screen.says("warning", "n’ont pas changé");
    games = shelved(&screen.home);
    games[0].blocked = Some("Une réplique est fausse".to_owned());
    screen.change(move |s| s.shelved(games, QUIZ.to_owned(), Ok(()), true));
    screen.says("warning", "Ce jeu est bloqué");
}

#[test]
fn a_damaged_model_can_be_downloaded_again() {
    let mut around = Around::new(Home::default());
    let damaged = Model {
        name: "voix.bin",
        url: "https://example.org/voix",
        size: 7,
        sha256: [0; 32],
    };
    around.models.needed = vec![damaged].leak();
    std::fs::create_dir_all(&around.models.folder).unwrap();
    std::fs::write(around.models.folder.join("voix.bin"), "la voix").unwrap();
    around.load_engines = Arc::new(|| Err(Error::InvalidModel));
    let mut screen = Screen::among(around, &Credentials::memory(), adult, 1_600.0);
    screen.panel("tab-voice");
    screen.says("voix.bin", "à installer");
    assert!(screen.rt.find("download").is_some());
}

#[test]
fn settings_saved_with_the_former_network_names_keep_the_identity_and_the_computers() {
    let peer = |digits: &str, network| Peer {
        identity: Identity::parse(&digits.repeat(32)).unwrap(),
        network,
    };
    let address = Address::parse("mayoli", Network::Lan).unwrap();
    let mut settings = Settings::default();
    settings.host = Some((peer("ab", Network::Lan), address));
    settings.guest = Some(peer("cd", Network::Tailscale));
    let store = Credentials::memory();
    settings.save(&store).unwrap();
    let stored = store.read_account("mayoli", "desktop").unwrap().unwrap();
    let former = String::from_utf8(stored.secret().to_vec())
        .unwrap()
        .replace("\"lan\"", "\"Lan\"")
        .replace("\"tailscale\"", "\"Tailscale\"");
    assert!(former.contains("\"Lan\"") && former.contains("\"Tailscale\""));
    store
        .write_account("mayoli", "desktop", former.as_bytes())
        .unwrap();
    let loaded = Settings::load(&store).unwrap().unwrap();
    assert_eq!(loaded.identity(), settings.identity());
    assert_eq!((loaded.host, loaded.guest), (settings.host, settings.guest));
}

#[test]
fn the_longest_settings_fit_in_every_system_keychain() {
    let peer = Peer {
        identity: Identity::parse(&"ff".repeat(32)).unwrap(),
        network: Network::Tailscale,
    };
    let address = Address::parse(&"a".repeat(253), Network::Tailscale).unwrap();
    let mut settings = Settings::default();
    settings.host = Some((peer, address.clone()));
    settings.guest = Some(peer);
    settings.loan = Some(Loan {
        robot: Hex([255; 32]),
        address,
        network: Network::Tailscale,
    });
    let store = Credentials::memory();
    settings.save(&store).unwrap();
    let stored = store.read_account("mayoli", "desktop").unwrap().unwrap();
    assert!(stored.secret().len() <= 2_560, "{}", stored.secret().len());
}
