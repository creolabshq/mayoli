use std::num::NonZeroU64;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use mayoli_core::{ActionId, GameVisibility, ListeningIndicator, Route};
use mayoli_desktop::app::{Answer, Mayoli, Outside, app, palette};
use mayoli_desktop::line::{Dial, Place};
use mayoli_desktop::settings::{Address, Identity, Network, Peer, Settings};
use mayoli_desktop::target::{INTEGRATED, Input, remote};
use rune::credentials::Credentials;
use rune::{
    AppHandle, Env, Key, KeyEvent, Mods, PowerEvent, PresentedOutcome, Runtime, TouchPhase,
};

use crate::game::{Game, nowhere};

struct Screen {
    rt: Runtime<Mayoli>,
    handle: AppHandle<Mayoli>,
    inbox: Receiver<Input>,
    shown: u64,
}

fn adult(answer: Answer) {
    answer(true);
}

fn child(answer: Answer) {
    answer(false);
}

impl Screen {
    fn open(store: &Credentials, authenticate: fn(Answer)) -> Self {
        let (inputs, inbox) = channel();
        let app = app(Outside {
            inputs,
            integrated: nowhere(),
            open_door: Box::new(|_| Err(std::io::ErrorKind::AddrInUse.into())),
            authenticate,
            store: store.clone(),
        });
        let handle = app.handle();
        let env = Env {
            system_dark: false,
            scale: 1.0,
        };
        let mut screen = Self {
            rt: app.headless_runtime_with_on_ready((560.0, 760.0), env),
            handle,
            inbox,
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

    fn frame(&mut self) {
        self.rt.frame(1.0 / 60.0);
    }

    fn next(&mut self) -> Input {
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

    fn until(&mut self, key: &str) -> bool {
        (0..500).any(|_| {
            self.frame();
            thread::sleep(Duration::from_millis(1));
            self.rt.find(key).is_some()
        })
    }

    fn click(&mut self, key: &str) {
        self.frame();
        while self.rt.elements().iter().any(|e| e.moving) {
            self.frame();
        }
        let (x, y) = self.rt.find(key).unwrap();
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
    }

    fn key(&mut self, key: Key) {
        self.rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
    }

    fn write(&mut self, key: &str, words: &str) {
        self.click(key);
        self.frame();
        self.key(Key::Text(words.to_owned()));
        self.frame();
    }

    fn present(&mut self, outcome: PresentedOutcome) {
        self.frame();
        for id in self.rt.core_mut().take_after_presented() {
            self.rt.core_mut().answer_after_presented(id, outcome);
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Mayoli) + Send + 'static) {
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

    fn words(&self, key: &str) -> String {
        let elements = self.rt.elements();
        let found = elements.iter().find(|e| e.key.as_deref() == Some(key));
        found.unwrap().text.clone().unwrap_or_default()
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
    let (mut screen, _) = Screen::started();
    let mut measured = 0;
    for page in ["game", "panel"] {
        if page == "panel" {
            screen.click("adult");
            assert!(screen.until(page));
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
    assert!(measured > 15);
    assert!(palette::SIGN.contrast(palette::FACE) >= 3.0);
    assert!(palette::EDGE.contrast(palette::PAPER) >= 3.0);
}
