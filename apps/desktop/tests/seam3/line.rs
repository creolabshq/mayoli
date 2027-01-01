use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use mayoli_core::{
    CoreSnapshot, CriticalIncident, DrawStrategy, GameVisibility, ListeningIndicator, MicState,
    PhaseKind, QUESTION_CAT, QUESTION_DOG, Route, TurnStageKind, VoiceLink,
};
use mayoli_desktop::library::GAME;
use mayoli_desktop::line::{Dial, Door, Line, OpenDoor, Trouble};
use mayoli_desktop::target::{Change, INTEGRATED, Input, remote};
use mayoli_host::line::{Place, Service, route_of};
use mayoli_host::link::{HostLink, PublicKey, StaticSecret};
use mayoli_host::{Cancel, Error, Host, Judge, Transcriber, Transcript};
use mayoli_modules::Package;

use crate::game::Game;
use crate::shelf::{Home, game as signed};
use crate::ui::Agreeable;

pub struct Ears;

impl Transcriber for Ears {
    fn french(&mut self, pcm: &[i16], _: &Cancel) -> Result<Transcript, Error> {
        assert!(!pcm.is_empty());
        Ok(Transcript {
            words: "chaton".to_owned().into(),
            uncertain: false,
        })
    }
}

pub struct Judgement {
    pub asked: Sender<()>,
    pub choices: Receiver<u8>,
}

impl Judge for Judgement {
    fn choose(&mut self, _: &str, _: &str, _: u8, cancel: &Cancel) -> Result<u8, Error> {
        self.asked.send(()).unwrap_or_default();
        loop {
            cancel.check()?;
            if let Ok(choice) = self.choices.recv_timeout(Duration::from_millis(5)) {
                return Ok(choice);
            }
        }
    }
}

pub struct Computer<S, J> {
    service: Arc<Service<S, J>>,
    address: SocketAddr,
    link: VoiceLink,
    host: StaticSecret,
    target: StaticSecret,
    door: Option<OpenDoor>,
    home: Home,
}

fn package() -> Package<'static> {
    Package::verify(GAME).unwrap()
}

fn listen(address: SocketAddr) -> TcpListener {
    TcpListener::bind(address).unwrap()
}

impl<S: Transcriber + Send + 'static, J: Judge + Send + 'static> Computer<S, J> {
    pub fn new(link: VoiceLink, engines: Host<S, J>) -> Self {
        let listener = listen((Ipv4Addr::LOCALHOST, 0).into());
        let home = Home::default();
        let service = Service::new(home.library.clone());
        service.load(|| Ok(engines)).unwrap();
        let mut computer = Self {
            service: Arc::new(service),
            address: listener.local_addr().unwrap(),
            link,
            host: StaticSecret::random(),
            target: StaticSecret::random(),
            door: None,
            home,
        };
        computer.open(listener);
        computer
    }

    fn open(&mut self, listener: TcpListener) {
        let door = Door {
            listener,
            link: self.link,
            secret: self.host.clone(),
            target: PublicKey::from(&self.target),
        };
        self.door = Some(door.open(self.service.clone()).unwrap());
    }

    fn reopen(&mut self) {
        self.open(listen(self.address));
    }

    pub fn dial(&self) -> Dial {
        Dial {
            place: Place::ThisComputer(self.address),
            link: self.link,
            secret: self.target.clone(),
            host: PublicKey::from(&self.host),
        }
    }

    fn engines(&self) -> Arc<Host<S, J>> {
        self.service.engines().unwrap().unwrap()
    }

    fn wait_until_free(&self) {
        let freed = (0..200).any(|_| {
            thread::sleep(Duration::from_millis(10));
            self.engines().start().is_ok()
        });
        assert!(freed);
    }
}

struct Scripted {
    computer: Computer<Ears, Judgement>,
    choices: Sender<u8>,
    asked: Receiver<()>,
}

impl Deref for Scripted {
    type Target = Computer<Ears, Judgement>;

    fn deref(&self) -> &Self::Target {
        &self.computer
    }
}

impl DerefMut for Scripted {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.computer
    }
}

impl Scripted {
    fn new(link: VoiceLink) -> Self {
        let (choices, made) = channel();
        let (asking, asked) = channel();
        let judge = Judgement {
            asked: asking,
            choices: made,
        };
        Self {
            computer: Computer::new(link, Host::new(Ears, judge)),
            choices,
            asked,
        }
    }

    fn hear(&self, game: &mut Game) {
        game.speak();
        game.until(|state| state.stage == TurnStageKind::AwaitingHost);
        self.asked.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    fn answer(&self, game: &mut Game, choice: u8, reached: impl Fn(&CoreSnapshot) -> bool) {
        self.hear(game);
        self.choices.send(choice).unwrap();
        game.until(|state| reached(state) && state.stage == TurnStageKind::Listening);
    }

    fn start_quiz(&self, game: &mut Game) {
        game.until(|state| state.connected == Some(self.link));
        game.inputs.send(Input::Tap).unwrap();
        game.until(|state| state.stage == TurnStageKind::Listening);
        self.answer(game, 0, |state| state.phase == PhaseKind::InQuestion);
        assert_eq!(game.state().current_question, Some(QUESTION_CAT));
    }
}

pub fn choose(game: &mut Game, dial: Dial) -> Receiver<Result<(), Trouble>> {
    let (health, news) = channel();
    game.target.devices().health = Some(health);
    game.send(Input::HostChosen(dial));
    news
}

pub fn visible() -> Game {
    let mut game = Game::closed(DrawStrategy::CatalogOrder);
    game.send(Input::Visibility(GameVisibility::Visible));
    game
}

fn first_trouble(news: &Receiver<Result<(), Trouble>>) -> Trouble {
    news.recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap_err()
}

#[test]
fn the_integrated_host_judges_turns_offline_through_the_encrypted_line() {
    let computer = Scripted::new(INTEGRATED);
    let mut game = visible();
    choose(&mut game, computer.dial());
    computer.start_quiz(&mut game);
    computer.answer(&mut game, 0, |state| state.question_index == 1);
    assert_eq!(game.state().current_question, Some(QUESTION_DOG));
    assert!(game.state().score > 0);
}

#[test]
fn a_lost_host_is_never_replaced_and_the_same_question_resumes_on_its_return() {
    let mut chosen = Scripted::new(remote(Route::Tailscale));
    let integrated = Scripted::new(INTEGRATED);
    let mut game = visible();
    choose(&mut game, chosen.dial());
    chosen.start_quiz(&mut game);
    chosen.door = None;
    game.until(|state| state.connected.is_none());
    assert_eq!(game.target.devices().mic, None);
    assert_eq!(game.state().mic, MicState::Off);
    for _ in 0..30 {
        game.target.step(Duration::from_millis(50));
        assert_eq!(game.state().connected, None);
    }
    assert!(integrated.engines().start().is_ok());
    chosen.reopen();
    game.until(|state| state.stage == TurnStageKind::Listening);
    assert_eq!(game.state().connected, Some(chosen.link));
    assert_eq!(game.state().current_question, Some(QUESTION_CAT));
}

#[test]
fn a_host_busy_with_another_game_says_so_and_serves_once_free() {
    let computer = Scripted::new(INTEGRATED);
    let engines = computer.engines();
    let other_game = engines.start().unwrap();
    let mut game = visible();
    let news = choose(&mut game, computer.dial());
    assert_eq!(first_trouble(&news), Trouble::Host(Error::Busy));
    assert_eq!(game.state().connected, None);
    drop(other_game);
    computer.start_quiz(&mut game);
    assert_eq!(engines.start().err(), Some(Error::Busy));
    game.inputs.send(Input::Stop).unwrap();
    game.until(|state| state.phase == PhaseKind::Resting);
    computer.wait_until_free();
}

#[test]
fn silent_strangers_neither_delay_nor_disconnect_the_approved_computer() {
    let computer = Scripted::new(INTEGRATED);
    let strangers = || (0..12).map(|_| TcpStream::connect(computer.address).unwrap());
    let _before = strangers().collect::<Vec<_>>();
    let mut game = visible();
    let news = choose(&mut game, computer.dial());
    assert_eq!(news.recv_timeout(Duration::from_secs(4)), Ok(Ok(())));
    computer.start_quiz(&mut game);
    let during = strangers().collect::<Vec<_>>();
    let mut oldest = &during[0];
    oldest
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    oldest.read_to_end(&mut Vec::new()).unwrap();
    computer.answer(&mut game, 0, |state| state.question_index == 1);
    assert!(news.try_iter().all(|health| health.is_ok()));
}

#[test]
fn leaving_the_game_interrupts_the_engines_and_the_next_turn_still_works() {
    let computer = Scripted::new(INTEGRATED);
    let mut game = visible();
    choose(&mut game, computer.dial());
    computer.start_quiz(&mut game);
    computer.hear(&mut game);
    for visibility in [GameVisibility::Hidden, GameVisibility::Visible] {
        game.inputs.send(Input::Visibility(visibility)).unwrap();
    }
    game.inputs.send(Input::Tap).unwrap();
    game.until(|state| state.stage == TurnStageKind::Listening);
    computer.wait_until_free();
    computer.answer(&mut game, 0, |state| state.question_index == 1);
}

#[test]
fn an_unknown_identity_route_or_game_is_refused() {
    let computer = Scripted::new(INTEGRATED);
    let stranger = Dial {
        host: PublicKey::from(&StaticSecret::random()),
        ..computer.dial()
    };
    let detour = Dial {
        link: VoiceLink {
            route: Route::Tailscale,
            ..INTEGRATED
        },
        ..computer.dial()
    };
    for (dial, expected) in [
        (stranger, Trouble::Stranger),
        (detour, Trouble::Stranger),
        (computer.dial(), Trouble::Host(Error::Game)),
    ] {
        let mut game = visible();
        if expected == Trouble::Host(Error::Game) {
            game.send(Input::Manage(Change::Install(signed("autre", 1, 1))));
            game.send(Input::Manage(Change::PlayNext("autre".to_owned())));
        }
        let news = choose(&mut game, dial);
        assert_eq!(first_trouble(&news), expected);
        game.target.step(Duration::from_millis(50));
        assert_eq!(game.state().connected, None);
    }
}

#[test]
fn a_test_phrase_checks_the_route_the_identity_and_both_engines() {
    let computer = Scripted::new(INTEGRATED);
    computer.choices.send(0).unwrap();
    assert_eq!(computer.dial().rehearse(&package()), Ok(()));
    let stranger = Dial {
        host: PublicKey::from(&StaticSecret::random()),
        ..computer.dial()
    };
    assert_eq!(stranger.rehearse(&package()), Err(Trouble::Stranger));
    let unknown = Package::verify(signed("autre", 1, 1)).unwrap();
    let refused = Err(Trouble::Host(Error::Game));
    assert_eq!(computer.dial().rehearse(&unknown), refused);
    let full = computer.service.load(|| Err(Error::OutOfMemory));
    assert_eq!(full, Err(Error::OutOfMemory));
    let refused = Err(Trouble::Host(Error::OutOfMemory));
    assert_eq!(computer.dial().rehearse(&package()), refused);
}

#[test]
fn a_host_serves_a_missing_game_as_soon_as_its_file_is_imported() {
    let computer = Computer::new(INTEGRATED, Host::new(Ears, Agreeable));
    let game = Package::verify(signed("autre", 1, 1)).unwrap();
    let (inputs, _inbox) = channel();
    let (health, news) = channel();
    let _line = Line::open(computer.dial(), game.fingerprint(), inputs, move |state| {
        health.send(state).unwrap_or_default();
    });
    let next = || news.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(next(), Err(Trouble::Host(Error::Game)));
    computer.home.library.add(Arc::new(game)).unwrap();
    assert!((0..5).any(|_| next().is_ok()));
}

#[test]
fn a_changed_host_identity_ends_the_game_until_the_adult_chooses_again() {
    let mut computer = Scripted::new(remote(Route::Lan));
    let mut game = visible();
    choose(&mut game, computer.dial());
    computer.start_quiz(&mut game);
    computer.door = None;
    let trusted = std::mem::replace(&mut computer.host, StaticSecret::random());
    computer.reopen();
    game.until(|state| state.incident.is_some());
    let incident = CriticalIncident::HostIdentity(computer.link);
    assert_eq!(game.state().incident, Some(incident));
    assert_eq!(game.state().current_question, None);
    assert_eq!(game.target.devices().mic, None);
    computer.door = None;
    computer.host = trusted;
    computer.reopen();
    for _ in 0..30 {
        game.target.step(Duration::from_millis(50));
        assert_eq!(game.state().connected, None);
    }
    choose(&mut game, computer.dial());
    computer.start_quiz(&mut game);
}

#[test]
fn choosing_another_host_ends_the_game_in_progress() {
    let (first, second) = (Scripted::new(INTEGRATED), Scripted::new(remote(Route::Lan)));
    let mut game = visible();
    choose(&mut game, first.dial());
    first.start_quiz(&mut game);
    choose(&mut game, second.dial());
    game.until(|state| state.connected == Some(second.link));
    assert_eq!(game.state().phase, PhaseKind::Resting);
    assert_eq!(game.state().indicator, ListeningIndicator::MicOff);
    second.start_quiz(&mut game);
}

fn call(
    listener: &TcpListener,
    host: &StaticSecret,
    target: &StaticSecret,
) -> (TcpStream, HostLink) {
    listener.set_nonblocking(true).unwrap();
    let accepted = (0..500).find_map(|_| {
        thread::sleep(Duration::from_millis(10));
        listener.accept().ok()
    });
    let (mut stream, _) = accepted.unwrap();
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let (robot, here) = (PublicKey::from(target), stream.local_addr().unwrap());
    let (waiting, hello) = HostLink::initiate(host, &robot, INTEGRATED, here).unwrap();
    stream.write_all(&hello).unwrap();
    let mut answer = [0; 80];
    stream.read_exact(&mut answer).unwrap();
    let (link, confirmation) = waiting.finish(&answer).unwrap();
    stream.write_all(&confirmation).unwrap();
    (stream, link)
}

#[test]
fn a_voice_waits_until_the_host_confirms_its_game_again_after_a_release() {
    let (host, target) = (StaticSecret::random(), StaticSecret::random());
    let listener = listen((Ipv4Addr::LOCALHOST, 0).into());
    let dial = Dial {
        place: Place::ThisComputer(listener.local_addr().unwrap()),
        link: INTEGRATED,
        secret: target.clone(),
        host: PublicKey::from(&host),
    };
    let mut game = Game::open();
    game.start_quiz();
    game.say();
    let (action, recording) = game.target.devices().asked.pop().unwrap();
    let (inputs, inbox) = channel();
    let line = Line::open(dial, package().fingerprint(), inputs, |_| {});
    let (mut first, _) = call(&listener, &host, &target);
    assert!(matches!(
        inbox.recv_timeout(Duration::from_secs(5)),
        Ok(Input::Authenticated(INTEGRATED))
    ));
    line.release();
    assert_eq!(first.read(&mut [0]).unwrap(), 0);
    drop(first);
    let (mut second, mut link) = call(&listener, &host, &target);
    line.ask(action, String::new(), recording);
    second
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    assert!(second.read(&mut [0]).is_err());
    let presence = link.presence(Ok(())).unwrap();
    second.write_all(&presence).unwrap();
    assert_eq!(second.read(&mut [0]).unwrap(), 1);
}

#[test]
fn a_silent_host_loses_the_link_even_without_a_closed_connection() {
    let host = StaticSecret::random();
    let target = StaticSecret::random();
    let listener = listen((Ipv4Addr::LOCALHOST, 0).into());
    let dial = Dial {
        place: Place::ThisComputer(listener.local_addr().unwrap()),
        link: INTEGRATED,
        secret: target.clone(),
        host: PublicKey::from(&host),
    };
    let mut game = visible();
    choose(&mut game, dial);
    let (mut stream, mut link) = call(&listener, &host, &target);
    let presence = link.presence(Ok(())).unwrap();
    stream.write_all(&presence).unwrap();
    game.until(|state| state.connected == Some(INTEGRATED));
    game.until(|state| state.connected.is_none());
}

#[test]
fn an_address_belongs_to_one_route_at_most() {
    for (address, route) in [
        ("192.168.1.20", Some(Route::Lan)),
        ("10.0.0.7", Some(Route::Lan)),
        ("169.254.3.4", Some(Route::Lan)),
        ("100.64.0.1", Some(Route::Tailscale)),
        ("100.127.255.254", Some(Route::Tailscale)),
        ("::ffff:100.100.1.1", Some(Route::Tailscale)),
        ("100.128.0.1", None),
        ("127.0.0.1", None),
        ("203.0.113.9", None),
        ("2001:db8::1", None),
    ] {
        assert_eq!(route_of(address.parse().unwrap()), route, "{address}");
    }
}
