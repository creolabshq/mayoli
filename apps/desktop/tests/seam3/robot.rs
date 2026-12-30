use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mayoli_core::{
    AccessEvent, Action, CODE_LIFETIME_MS, CriticalIncident, DrawStrategy, Event, MicState,
    PhaseKind, TargetCapabilities,
};
use mayoli_desktop::app::Answer;
use mayoli_desktop::library::{GAME, LIMITS};
use mayoli_desktop::line::Place;
use mayoli_desktop::robot::{Contact, Contacted, Remote, Setback, meet};
use mayoli_desktop::settings::{Network, Settings};
use mayoli_host::Error;
use mayoli_host::link::StaticSecret;
use mayoli_host::link::control::{
    Code, Done, Identity, Purpose, Refusal, Request, Shelved, Status,
};
use mayoli_k151::robot::{Body, Robot, serve};
use mayoli_modules::{Package, Registry, Shelf, Target};
use rune::PowerEvent;
use rune::credentials::Credentials;

use crate::shelf::{Home, QUIZ, game as signed, recalls, titled};
use crate::ui::{Around, Screen, adult};

const HOME: &str = "192.168.1.42";
const TALL: f32 = 3_600.0;

#[derive(Default)]
struct Toy {
    code: Option<Code>,
    wifi: Option<(String, String)>,
    reduced: bool,
    notices: Vec<u8>,
    storage_broken: bool,
    speech_broken: bool,
    mic_broken: bool,
    cut_while_storing: Option<Arc<Radio>>,
}

impl Body for Toy {
    fn perform(&mut self, _: &Package<'_>, action: Action) -> Result<(), mayoli_modules::Error> {
        match action {
            Action::Speak { .. } if self.speech_broken => Err(mayoli_modules::Error::Launch),
            Action::CloseMic { .. } if self.mic_broken => Err(mayoli_modules::Error::Shutdown),
            _ => Ok(()),
        }
    }

    fn show_code(&mut self, code: Option<&Code>) {
        self.code = code.cloned();
    }

    fn join(&mut self, network: &str, password: &str) -> Option<String> {
        let known = password == "motdepasse";
        self.wifi = known.then(|| (network.to_owned(), password.to_owned()));
        known.then(|| HOME.to_owned())
    }

    fn reduce_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
    }

    fn store_notices(&mut self, list: &[u8]) -> bool {
        if let Some(radio) = self.cut_while_storing.take() {
            radio.hang_up();
            return false;
        }
        if !self.storage_broken {
            self.notices = list.to_vec();
        }
        !self.storage_broken
    }
}

#[derive(Default)]
struct Radio {
    off: AtomicBool,
    closed: AtomicBool,
    visits: AtomicUsize,
    streams: Mutex<Vec<TcpStream>>,
}

impl Radio {
    fn hang_up(&self) {
        for stream in self.streams.lock().unwrap().drain(..) {
            stream.shutdown(Shutdown::Both).unwrap_or_default();
        }
    }
}

struct House {
    robot: Arc<Mutex<Robot<Toy>>>,
    radio: Arc<Radio>,
    address: SocketAddr,
    door: Option<JoinHandle<()>>,
}

impl House {
    fn new(registry: Registry) -> Self {
        let mut shelf = Shelf::new(
            QUIZ,
            TargetCapabilities::full_robot(),
            DrawStrategy::CatalogOrder,
            LIMITS,
            registry.clone(),
        )
        .unwrap();
        shelf.restore(GAME).unwrap();
        let mut robot = Robot::new(Toy::default(), StaticSecret::random(), shelf, registry);
        robot.tick(0);
        robot.advance(Event::Ready);
        let robot = Arc::new(Mutex::new(robot));
        let radio = Arc::<Radio>::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (inside, waves) = (robot.clone(), radio.clone());
        let door = thread::spawn(move || {
            for stream in listener.incoming() {
                if waves.closed.load(Ordering::Acquire) {
                    return;
                }
                let stream = stream.unwrap();
                if waves.off.load(Ordering::Acquire) {
                    continue;
                }
                waves.visits.fetch_add(1, Ordering::AcqRel);
                waves
                    .streams
                    .lock()
                    .unwrap()
                    .push(stream.try_clone().unwrap());
                let robot = inside.clone();
                thread::spawn(move || serve(&robot, stream));
            }
        });
        Self {
            robot,
            radio,
            address,
            door: Some(door),
        }
    }

    fn robot(&self) -> MutexGuard<'_, Robot<Toy>> {
        self.robot.lock().unwrap()
    }

    fn isolate(&self) {
        self.radio.off.store(true, Ordering::Release);
        self.radio.hang_up();
    }

    fn return_home(&self) {
        self.radio.off.store(false, Ordering::Release);
    }

    fn code(&self) -> String {
        let mut robot = self.robot();
        robot.pairing_gesture();
        robot.body.code.as_ref().unwrap().to_string()
    }

    fn around(&self, home: Home) -> Around {
        Around {
            robot: Place::ThisComputer(self.address),
            ..Around::new(home)
        }
    }

    fn visitor(&self, store: &Credentials) -> Screen {
        Screen::among(self.around(Home::default()), store, adult, TALL)
    }

    fn pair(&self, screen: &mut Screen) {
        let code = self.code();
        screen.panel("tab-robot");
        screen.write("code", &code);
        screen.click("meet");
        assert!(screen.until("robot-state"));
    }

    fn settle(&self, screen: &mut Screen) {
        self.pair(screen);
        screen.says("robot-state", "Mayoli répond.");
        screen.write("wifi", "Maison");
        screen.write("password", "motdepasse");
        screen.click("join-wifi");
        screen.wait(|s| s.rt.find("wifi").is_none() && s.rt.find("robot-host").is_some());
        screen.says("robot-state", "Mayoli répond.");
    }

    fn adopt(&self, screen: &mut Screen) {
        self.settle(screen);
        screen.click("choose-host");
        screen.says("robot-host", "cet ordinateur");
        screen.click("allow-lan");
        screen.says("route-lan", ": autorisé");
        screen.says("robot-answering", "réseau de la maison");
    }

    fn play(&self) {
        let mut robot = self.robot();
        robot.advance(Event::WakeGesture);
        assert!(robot.shelf().is_playing());
    }

    fn meet(&self, purpose: Purpose, secret: &StaticSecret, code: &Code) -> Done {
        let place = Place::ThisComputer(self.address);
        meet(&place, purpose, secret, code).unwrap().1
    }

    fn owner(&self) -> StaticSecret {
        let secret = StaticSecret::random();
        let code = Code::parse(&self.code()).unwrap();
        assert_eq!(self.meet(Purpose::Pairing, &secret, &code), Done::Applied);
        secret
    }

    fn invite(&self, by: &StaticSecret) -> StaticSecret {
        let Ok(Done::Invited(code)) = self.ask(by, Request::InviteHost, &[]).0 else {
            panic!("no invitation");
        };
        let guest = StaticSecret::random();
        self.meet(Purpose::Invitation, &guest, &code);
        guest
    }

    fn ask(
        &self,
        secret: &StaticSecret,
        request: Request,
        file: &[u8],
    ) -> (Result<Done, Setback>, Option<Status>) {
        let contact = Contact {
            place: Place::ThisComputer(self.address),
            secret: secret.clone(),
            robot: self.robot().identity(),
        };
        let (heard, news) = channel();
        let (answered, answer) = channel();
        let remote = Remote::open(contact, move |contacted| {
            heard.send(contacted).unwrap_or_default();
        });
        remote.ask(request, file.to_vec(), move |result| {
            answered.send(result).unwrap();
        });
        let outcome = answer.recv_timeout(Duration::from_secs(5)).unwrap();
        let status = match news.try_iter().last().unwrap() {
            Contacted::Known(status) => Some(*status),
            _ => None,
        };
        (outcome, status)
    }

    fn installed(&self, id: &str) -> Option<u32> {
        let robot = self.robot();
        let package = robot.shelf().slot(id)?.active()?;
        Some(package.manifest().version)
    }
}

impl Default for House {
    fn default() -> Self {
        Self::new(Home::default().library.registry(Target::K151).clone())
    }
}

impl Drop for House {
    fn drop(&mut self) {
        self.radio.closed.store(true, Ordering::Release);
        self.isolate();
        drop(TcpStream::connect(self.address));
        drop(self.door.take().unwrap().join());
    }
}

fn saved(store: &Credentials) -> Settings {
    Settings::load(store).unwrap().unwrap()
}

fn identity(store: &Credentials) -> Identity {
    saved(store).identity()
}

fn import(screen: &mut Screen, bytes: &[u8]) {
    let file = screen.home.folder.path().join("jeu");
    std::fs::write(&file, bytes).unwrap();
    screen.click("import-game");
    screen.rt.resolve_file_dialog(Some(file)).unwrap();
}

#[test]
fn a_first_pairing_needs_a_fresh_code_then_moves_the_robot_to_the_home_wifi() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    let expired = house.code();
    house.robot().tick(CODE_LIFETIME_MS);
    screen.panel("tab-robot");
    for (typed, refusal) in [
        ("ABCD", "12 chiffres"),
        ("EFGHJKMN", "faux ou périmé"),
        (&expired, "faux ou périmé"),
    ] {
        screen.write("code", typed);
        screen.click("meet");
        screen.says("message", refusal);
    }

    let code = house.code();
    screen.write("code", &code.to_lowercase());
    screen.click("meet");
    screen.says("robot-state", "Mayoli répond.");
    assert_eq!(house.robot().body.code, None);
    assert_eq!(screen.words("this-device"), "Cet ordinateur");

    screen.write("wifi", "Maison");
    screen.write("password", "faux");
    screen.click("join-wifi");
    screen.says("message", "n’a pas pu rejoindre");
    screen.write("password", "motdepasse");
    screen.click("join-wifi");
    screen.says("message", "même Wi-Fi");
    let wifi = Some(("Maison".to_owned(), "motdepasse".to_owned()));
    assert_eq!(house.robot().body.wifi, wifi);
    let robot = saved(&store).robot.unwrap();
    assert_eq!(robot.address.to_string(), HOME);
    assert_eq!(robot.identity, house.robot().identity());
    screen.wait(|s| s.rt.find("wifi").is_none() && s.rt.find("robot-host").is_some());
    assert_eq!(screen.words("robot-host"), "Hôte actif : aucun");

    let mut restarted = house.visitor(&store);
    restarted.panel("tab-robot");
    restarted.says("robot-state", "Mayoli répond.");
}

#[test]
fn another_device_waits_for_an_approval_and_loses_its_access_once_removed() {
    let house = House::default();
    let (stores, mut screens): (Vec<_>, Vec<_>) = (0..2)
        .map(|_| {
            let store = Credentials::memory();
            let screen = house.visitor(&store);
            (store, screen)
        })
        .unzip();
    house.settle(&mut screens[0]);
    house.pair(&mut screens[1]);
    screens[1].says("message", "Acceptez cet ordinateur");
    screens[1].says("robot-state", "doit l’accepter");
    screens[0].click("choose-host");
    screens[0].says("robot-host", "cet ordinateur");
    assert_eq!(screens[1].rt.find("choose-host"), None);
    let second = identity(&stores[1]);
    screens[0].says("asking", &second.to_string());
    screens[0].click("accept");
    let remove = format!("remove-{}", second.short());
    screens[0].wait(|s| s.rt.find(&remove).is_some());
    screens[1].says("robot-state", "Mayoli répond.");

    screens[0].click(&remove);
    screens[0].wait(|s| s.rt.find(&remove).is_none() && s.rt.find("planned-0").is_none());
    screens[1].says("robot-state", "n’autorise pas");
    let denied = (Err(Setback::Refused(Refusal::Denied)), None);
    let secret = saved(&stores[1]).secret();
    assert_eq!(house.ask(&secret, Request::ReduceMotion(true), &[]), denied);
    assert!(!house.robot().body.reduced);
}

#[test]
fn a_removed_device_loses_its_voice_even_when_it_was_first_an_invited_host() {
    let house = House::default();
    let owner = house.owner();
    let guest = house.invite(&owner);
    let host = Identity::of(&guest);
    let code = Code::parse(&house.code()).unwrap();
    assert_eq!(house.meet(Purpose::Pairing, &guest, &code), Done::Waiting);
    let (accepted, status) = house.ask(&owner, Request::Accept(host), &[]);
    assert_eq!(accepted, Ok(Done::Applied));
    let status = status.unwrap();
    assert_eq!((status.devices.len(), status.host), (2, Some(host)));
    let (removed, status) = house.ask(&owner, Request::RemoveDevice(host), &[]);
    assert_eq!(removed, Ok(Done::Applied));
    let status = status.unwrap();
    assert_eq!((status.devices.len(), status.host), (1, None));
    assert!(house.robot().shelf().access().host().is_none());
}

#[test]
fn removals_wait_for_an_isolated_robot_and_can_be_cancelled() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.adopt(&mut screen);
    screen.click("allow-tailscale");
    screen.says("route-tailscale", ": autorisé");
    assert_eq!(saved(&store).robot.unwrap().serves, Some(Network::Lan));
    assert!(screen.words("leaves-home").contains("quitter la maison"));
    house.isolate();
    screen.says("robot-state", "ne répond pas");
    screen.says("robot-listening", "inconnue");
    screen.click("revoke-lan");
    screen.says("route-lan", "en attente");
    screen.click("cancel-0");
    screen.says("route-lan", ": autorisé");
    assert_eq!(saved(&store).robot.unwrap().serves, Some(Network::Lan));
    for route in ["lan", "tailscale"] {
        screen.click(&format!("revoke-{route}"));
        screen.says(&format!("route-{route}"), "en attente");
    }
    assert_eq!(saved(&store).planned.len(), 2);

    let mut restarted = house.visitor(&store);
    drop(screen);
    restarted.panel("tab-robot");
    assert!(restarted.until("cancel-1"));
    restarted.click("cancel-1");
    restarted.wait(|s| s.rt.find("cancel-1").is_none());
    house.return_home();
    restarted.says("robot-state", "Mayoli répond.");
    restarted.says("route-lan", "non autorisé");
    restarted.says("route-tailscale", ": autorisé");
    restarted.wait(|s| s.rt.find("planned-0").is_none());
    assert_eq!(saved(&store).robot.unwrap().serves, None);
    restarted.click("use-tailscale");
    restarted.says("robot-answering", "Tailscale");
}

#[test]
fn a_robot_left_behind_receives_no_waiting_request() {
    let house = House::default();
    let contact = Contact {
        place: Place::ThisComputer(house.address),
        secret: house.owner(),
        robot: house.robot().identity(),
    };
    let remote = Remote::open(contact, |_| {});
    let (left, leaving) = channel::<()>();
    let (answered, answer) = channel();
    remote.ask(Request::Status, Vec::new(), move |_| {
        leaving.recv().unwrap_or_default();
    });
    remote.ask(Request::ReduceMotion(true), Vec::new(), move |result| {
        answered.send(result).unwrap();
    });
    drop(remote);
    drop(left);
    let waited = answer.recv_timeout(Duration::from_secs(5));
    assert_eq!(waited, Err(RecvTimeoutError::Disconnected));
    assert!(!house.robot().body.reduced);
}

#[test]
fn a_robot_reset_by_hand_forgets_every_device_and_welcomes_a_new_first_one() {
    let house = House::default();
    let old = house.owner();
    house.invite(&old);
    let reset = Event::Access(AccessEvent::ConfirmedLocalReset);
    house.robot().advance(reset);
    let denied = (Err(Setback::Refused(Refusal::Denied)), None);
    assert_eq!(house.ask(&old, Request::Status, &[]), denied);
    let new = house.owner();
    let (_, status) = house.ask(&new, Request::Status, &[]);
    let status = status.unwrap();
    assert_eq!(status.devices, [Identity::of(&new)]);
    assert_eq!(status.host, None);
}

#[test]
fn an_invited_host_lends_its_voice_without_any_right_to_configure() {
    let house = House::default();
    let (owner, guest) = (Credentials::memory(), Credentials::memory());
    let mut screen = house.visitor(&owner);
    house.settle(&mut screen);
    screen.click("invite-host");
    screen.says("invitation", HOME);
    let code = screen.words("invitation-code");

    let mut visitor = house.visitor(&guest);
    visitor.panel("tab-robot");
    visitor.click("join-tailscale");
    assert!(visitor.until("leaves-home"));
    visitor.click("join-lan");
    visitor.write("code", &code);
    visitor.click("meet");
    visitor.says("guest", "ne peut pas régler");
    visitor.says("robot-state", "ne répond pas à cet ordinateur");
    let host = identity(&guest);
    screen.says("robot-host", &host.short());
    screen.says("robot-mic", "non autorisé");
    screen.click("allow-lan");
    screen.says("robot-mic", "Micro autorisé");
    screen.says("robot-answering", "réseau de la maison");
    screen.says("robot-listening", "Micro coupé");
    visitor.says("robot-state", "est relié au robot");

    let denied = (Err(Setback::Refused(Refusal::Denied)), None);
    let secret = saved(&guest).secret();
    assert_eq!(house.ask(&secret, Request::InviteHost, &[]), denied);
    visitor.change(|s| s.power(PowerEvent::ScreenLocked));
    screen.click("robot-test");
    screen.says("message", "a répondu à la phrase d’essai");
    screen.says("robot-answering", "réseau de la maison");

    house.play();
    screen.says("robot-listening", "Mayoli écoute");
    screen.click("robot-test");
    screen.says("message", "Une partie est en cours");
    assert_ne!(
        house.robot().shelf().current().snapshot().phase,
        PhaseKind::Resting
    );
    let busy = house.robot();
    screen.click("revoke-lan");
    screen.says("sending-0", "Envoi en cours");
    assert_eq!(screen.rt.find("cancel-0"), None);
    drop(busy);
    screen.says("robot-answering", "Aucun hôte relié");
    screen.says("robot-listening", "Micro coupé");
}

#[test]
fn a_mic_that_fails_to_close_stays_visible_until_it_closes() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.adopt(&mut screen);
    house.play();
    screen.says("robot-listening", "Mayoli écoute");
    house.robot().body.mic_broken = true;
    house.robot().advance(Event::StopGesture);
    house.robot().tick(1);
    screen.wait(|_| house.robot().shelf().current().snapshot().mic == MicState::Open);
    screen.says("robot-listening", "Mayoli écoute");
    house.robot().body.mic_broken = false;
    house.robot().tick(2);
    screen.says("robot-listening", "Micro coupé");
    assert!(!house.robot().shelf().is_playing());
}

#[test]
fn an_unfinished_recall_list_holds_back_older_lists_and_new_games() {
    let old = Home::new(recalls(1, None));
    let house = House::new(old.library.registry(Target::K151).clone());
    let owner = house.owner();
    let send = |revision| {
        let list = recalls(revision, None).list;
        house.ask(&owner, Request::Notices, list).0.is_ok()
    };
    let install = || {
        let request = Request::Install {
            replaces: None,
            interrupt: false,
        };
        house.ask(&owner, request, &signed("autre", 1, 1)).0.is_ok()
    };
    house.robot().body.storage_broken = true;
    assert!(!send(3));
    house.robot().body.storage_broken = false;
    assert!(!send(2));
    assert!(!install());
    assert!(house.robot().body.notices.is_empty());
    assert!(send(3));
    assert!(send(2));
    assert_eq!(house.robot().body.notices, recalls(3, None).list);
    assert!(install());
}

#[test]
fn a_recall_that_cannot_stop_its_game_is_never_lifted_and_retries_alone() {
    let old = Home::new(recalls(1, None));
    let house = House::new(old.library.registry(Target::K151).clone());
    let store = Credentials::memory();
    let mut screen = Screen::among(house.around(old), &store, adult, TALL);
    house.adopt(&mut screen);
    let owner = saved(&store).secret();
    let send = |revision, recalled| {
        let list = recalls(revision, recalled).list;
        house.ask(&owner, Request::Notices, list).0.is_ok()
    };
    house.play();
    screen.says("robot-listening", "Mayoli écoute");
    house.robot().body.mic_broken = true;
    assert!(!send(3, Some(GAME)));
    assert!(!send(4, None));
    assert_eq!(house.robot().body.notices, recalls(3, Some(GAME)).list);
    house.robot().body.mic_broken = false;
    house.robot().tick(1);
    assert_eq!(
        house.robot().shelf().current().snapshot().mic,
        MicState::Off
    );
    assert!(!send(3, None));
    assert!(send(3, Some(GAME)));
    assert!(!send(4, None));
    assert!(send(4, Some(GAME)));
}

#[test]
fn a_game_with_an_endless_title_leaves_the_robot_manageable() {
    let house = House::default();
    let owner = house.owner();
    let install = Request::Install {
        replaces: None,
        interrupt: false,
    };
    let game = titled(&"é".repeat(2_000), "autre", 1, 1);
    let (installed, status) = house.ask(&owner, install, &game);
    assert_eq!(installed, Ok(Done::Applied));
    let games = status.unwrap().games;
    assert!(games.iter().all(|game| game.title.chars().count() <= 100));
}

#[test]
fn a_host_that_returns_during_a_game_hears_the_game_being_played() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.adopt(&mut screen);
    let secret = saved(&store).secret();
    let install = Request::Install {
        replaces: None,
        interrupt: false,
    };
    let (installed, _) = house.ask(&secret, install, &signed("autre", 1, 1));
    assert_eq!(installed, Ok(Done::Applied));
    screen.says("robot-answering", "réseau de la maison");
    house.play();
    let (chosen, _) = house.ask(&secret, Request::PlayNext("autre".to_owned()), &[]);
    assert_eq!(chosen, Ok(Done::Applied));
    house.isolate();
    screen.says("robot-state", "ne répond pas");
    house.return_home();
    screen.says("robot-answering", "réseau de la maison");
    assert!(house.robot().shelf().is_playing());

    let connected = |house: &House| {
        let robot = house.robot();
        robot.shelf().current().snapshot().connected.is_some()
    };
    let next = Package::verify(signed("autre", 1, 1)).unwrap();
    screen.home.library.add(Arc::new(next)).unwrap();
    house.robot().advance(Event::StopGesture);
    assert!(!connected(&house));
    screen.wait(|_| connected(&house));
    house.play();
    assert_eq!(house.robot().shelf().current().id(), "autre");
    screen.wait(|_| connected(&house));
}

#[test]
fn a_planned_game_waits_for_the_end_of_the_round_or_an_explicit_stop() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.adopt(&mut screen);
    house.play();
    screen.says("robot-listening", "Mayoli écoute");
    screen.click("tab-games");
    screen.click("games-robot");
    import(&mut screen, &signed("autre", 1, 1));
    assert!(screen.until("candidate"));
    screen.click("install");
    screen.says(
        "planned-0",
        "Installer « Le jeu des élèves autre », version 1",
    );
    screen.says("planned-state", "Hôte déjà occupé");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(house.installed("autre"), None);
    assert!(house.robot().shelf().is_playing());
    screen.click("force-0");
    screen.wait(|s| s.rt.find("play-autre").is_some() && s.rt.find("planned-0").is_none());
    assert_eq!(house.installed("autre"), Some(1));

    screen.click("play-autre");
    screen.wait(|s| s.rt.find("next-autre").is_some());
    house.isolate();
    screen.click("tab-robot");
    screen.says("robot-state", "ne répond pas");
    screen.click("tab-games");
    for version in [2, 3] {
        import(&mut screen, &signed("autre", version, 1));
        screen.says("candidate-target", "compatible");
        screen.click("install");
        screen.says("planned-0", &format!("version {version}"));
    }
    screen.says("planned-0", "Remplacer");
    assert_eq!(saved(&store).planned.len(), 1);
    assert_eq!(screen.words("waiting-autre"), "Changement en attente");
    house.robot().body.speech_broken = true;
    house.return_home();
    screen.says("message", "Un changement prévu est refusé");
    assert_eq!(house.installed("autre"), Some(1));
    screen.wait(|s| s.rt.find("planned-0").is_none());
}

#[test]
fn a_planned_game_waits_for_the_end_of_an_incident_and_only_the_latest_file_counts() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.settle(&mut screen);
    house.isolate();
    screen.says("robot-state", "ne répond pas");
    screen.click("tab-games");
    screen.click("games-robot");
    for version in [1, 2] {
        import(&mut screen, &signed("autre", version, 1));
        screen.says("candidate-author", &format!("Version {version}"));
        screen.click("install");
        screen.says("planned-0", &format!("version {version}"));
    }
    let incident = CriticalIncident::ListeningIndicator;
    house.robot().advance(Event::CriticalIncident(incident));
    house.return_home();
    screen.says("planned-state", "après un incident");
    screen.click("tab-robot");
    screen.click("restore");
    screen.wait(|s| s.rt.find("planned-0").is_none());
    assert_eq!(house.installed("autre"), Some(2));

    screen.click("forget-robot");
    assert!(screen.until("meet"));
    screen.click("tab-games");
    import(&mut screen, &signed("encore", 1, 1));
    screen.says("candidate-target", "Cet ordinateur : compatible");
}

#[test]
fn a_planned_change_is_refused_when_another_device_changed_the_game_first() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.settle(&mut screen);
    screen.click("tab-games");
    screen.click("games-robot");
    house.isolate();
    screen.click("tab-robot");
    screen.says("robot-state", "ne répond pas");
    screen.click("tab-games");
    screen.click(&format!("withdraw-{QUIZ}"));
    screen.says("planned-0", "Retirer « Les bébés animaux »");
    let by = mayoli_core::Reauthenticated(mayoli_core::DeviceId(1));
    let mut planned = saved(&store);
    let mayoli_desktop::settings::Planned::Remove { game, .. } = &mut planned.planned[0] else {
        panic!("another change");
    };
    game[0] ^= 1;
    planned.save(&store).unwrap();
    drop(screen);
    assert!(house.robot().shelf().access().can_configure(by));
    house.return_home();
    let mut restarted = house.visitor(&store);
    restarted.says("warning", "a changé depuis cette demande");
    assert!(house.installed(QUIZ).is_some());
    assert!(saved(&store).planned.is_empty());

    let install = Request::Install {
        replaces: Some([0; 32]),
        interrupt: true,
    };
    let (outcome, _) = house.ask(&saved(&store).secret(), install, &signed("autre", 1, 1));
    assert_eq!(outcome, Err(Setback::Refused(Refusal::Changed)));
    assert_eq!(house.installed("autre"), None);
}

#[test]
fn a_recall_waits_for_the_robot_then_blocks_its_game() {
    let recall = signed("autre", 1, 1);
    let old = Home::new(recalls(1, None));
    let house = House::new(old.library.registry(Target::K151).clone());
    house.robot().body.storage_broken = true;
    let store = Credentials::memory();
    let newer = Home::new(recalls(2, Some(&recall)));
    let list = newer.library.notices().to_vec();
    let mut screen = Screen::among(house.around(newer), &store, adult, TALL);
    house.settle(&mut screen);
    screen.says("robot-recalls", "en attente");
    screen.click("tab-games");
    screen.click("games-robot");
    import(&mut screen, &signed("encore", 1, 1));
    assert!(screen.until("install"));
    screen.click("install");
    screen.says("planned-state", "n’a pas gardé la liste de rappels");
    let guest = StaticSecret::random();
    let code = Code::parse(&house.code()).unwrap();
    house.meet(Purpose::Pairing, &guest, &code);
    let accept = Request::Accept(Identity::of(&guest));
    assert!(house.ask(&saved(&store).secret(), accept, &[]).0.is_ok());
    screen.click("tab-robot");
    let remove = format!("remove-{}", Identity::of(&guest).short());
    screen.wait(|s| s.rt.find(&remove).is_some());
    screen.click(&remove);
    screen.wait(|_| house.robot().shelf().access().controllers().len() == 1);
    assert_eq!(house.installed("encore"), None);
    {
        let body = &mut house.robot().body;
        body.storage_broken = false;
        body.cut_while_storing = Some(house.radio.clone());
    }
    house.isolate();
    house.return_home();
    screen.says("robot-recalls", "à jour");
    assert_eq!(house.robot().body.notices, list);
    assert!(house.robot().body.cut_while_storing.is_none());
    screen.wait(|_| house.installed("encore") == Some(1));

    screen.click("tab-games");
    for target in ["games-here", "games-robot"] {
        screen.click(target);
        import(&mut screen, &recall);
        screen.says("candidate-target", "Une réplique est fausse");
        assert_eq!(screen.rt.find("install"), None);
        screen.click("discard");
    }
}

#[test]
fn a_recalled_version_gives_way_to_an_older_safe_one() {
    let recalled = signed("autre", 2, 1);
    let old = Home::new(recalls(1, None));
    let house = House::new(old.library.registry(Target::K151).clone());
    let owner = house.owner();
    let install = Request::Install {
        replaces: None,
        interrupt: false,
    };
    assert!(house.ask(&owner, install, &recalled).0.is_ok());
    let store = Credentials::memory();
    let newer = Home::new(recalls(2, Some(&recalled)));
    let mut screen = Screen::among(house.around(newer), &store, adult, TALL);
    house.pair(&mut screen);
    let asking = Request::Accept(identity(&store));
    assert!(house.ask(&owner, asking, &[]).0.is_ok());
    screen.says("robot-recalls", "à jour");
    screen.click("tab-games");
    screen.click("games-robot");
    screen.says("blocked", "Une réplique est fausse");
    import(&mut screen, &signed("autre", 1, 1));
    screen.says("candidate-target", "compatible");
    screen.click("install");
    screen.wait(|_| house.installed("autre") == Some(1));
}

#[test]
fn a_computer_without_enough_memory_still_manages_the_robot() {
    let house = House::default();
    let store = Credentials::memory();
    let mut around = house.around(Home::default());
    let service = around.service.clone();
    around.load_engines = Arc::new(move || service.load(|| Err(Error::OutOfMemory)));
    let mut screen = Screen::among(around, &store, adult, TALL);
    house.settle(&mut screen);
    screen.click("choose-host");
    screen.says("robot-host", "cet ordinateur");
    screen.click("allow-lan");
    screen.says("robot-answering", "Mémoire insuffisante");
    screen.click("robot-test");
    screen.says("message", "Mémoire insuffisante");
    screen.click("tab-voice");
    screen.says("engines", "choisissez un ordinateur plus puissant");
    assert!(screen.rt.find("retry").is_some());
    screen.click("tab-robot");
    screen.click("reduce-motion");
    screen.wait(|_| house.robot().body.reduced);

    let guest = house.invite(&saved(&store).secret());
    screen.says("robot-host", &Identity::of(&guest).short());
    screen.says("robot-answering", "Aucun hôte relié");
}

#[test]
fn a_refused_adult_changes_nothing_on_the_robot() {
    static REFUSED: AtomicBool = AtomicBool::new(false);
    fn sometimes(answer: Answer) {
        answer(!REFUSED.load(Ordering::Acquire));
    }
    let house = House::default();
    let store = Credentials::memory();
    let around = house.around(Home::default());
    let mut screen = Screen::among(around, &store, sometimes, TALL);
    let refuse = |screen: &mut Screen, tab: &str, actions: &[&str]| {
        REFUSED.store(true, Ordering::Release);
        for action in actions {
            screen.click(tab);
            assert_eq!(screen.words("message"), "");
            screen.click(action);
            screen.says("message", "réservés à un adulte");
        }
        REFUSED.store(false, Ordering::Release);
    };
    house.settle(&mut screen);
    refuse(&mut screen, "tab-robot", &["choose-host"]);
    assert_eq!(house.robot().shelf().access().host(), None);
    screen.click("choose-host");
    screen.says("robot-host", "cet ordinateur");
    screen.click("allow-lan");
    screen.says("robot-answering", "réseau de la maison");
    refuse(&mut screen, "tab-robot", &["allow-tailscale"]);
    screen.click("allow-tailscale");
    screen.says("route-tailscale", ": autorisé");

    let other = StaticSecret::random();
    let code = Code::parse(&house.code()).unwrap();
    house.meet(Purpose::Pairing, &other, &code);
    screen.wait(|s| s.rt.find("accept").is_some());
    let before = house.robot().shelf().access().revision();
    let robot = saved(&store).robot;
    let actions = [
        "accept",
        "dismiss",
        "use-tailscale",
        "revoke-lan",
        "invite-host",
        "forget-robot",
    ];
    refuse(&mut screen, "tab-robot", &actions);
    {
        let robot = house.robot();
        assert_eq!(robot.shelf().access().revision(), before);
        assert_eq!(robot.shelf().access().controllers().len(), 1);
    }
    assert_eq!(saved(&store).robot, robot);

    while screen.inbox.try_recv().is_ok() {}
    let shelf = screen.home.library.shelf(DrawStrategy::CatalogOrder);
    let games = shelf.unwrap().slots().filter_map(Shelved::of).collect();
    screen.change(move |s| s.shelved(games, QUIZ.to_owned(), Ok(()), true));
    screen.click("tab-games");
    import(&mut screen, &signed("autre", 1, 1));
    assert!(screen.until("install"));
    let withdraw = format!("withdraw-{QUIZ}");
    refuse(&mut screen, "tab-games", &["install", &withdraw]);
    screen.click("games-robot");
    refuse(&mut screen, "tab-games", &["install", &withdraw]);
    assert!(saved(&store).planned.is_empty());
    assert!(screen.inbox.try_recv().is_err());

    house.play();
    screen.click("install");
    screen.wait(|s| s.rt.find("force-0").is_some());
    refuse(&mut screen, "tab-games", &["force-0"]);
    assert_eq!(house.installed("autre"), None);
    assert!(house.robot().shelf().is_playing());

    let incident = CriticalIncident::ListeningIndicator;
    house.robot().advance(Event::CriticalIncident(incident));
    screen.click("tab-robot");
    screen.wait(|s| s.rt.find("restore").is_some());
    refuse(&mut screen, "tab-robot", &["restore"]);
    let state = house.robot().shelf().current().snapshot();
    assert_eq!(state.incident, Some(incident));
}
