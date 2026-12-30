use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mayoli_core::{Action, CODE_LIFETIME_MS, DrawStrategy, Event, PhaseKind, TargetCapabilities};
use mayoli_desktop::app::Answer;
use mayoli_desktop::library::{GAME, LIMITS};
use mayoli_desktop::line::Place;
use mayoli_desktop::robot::{Contact, Contacted, Remote};
use mayoli_desktop::settings::Settings;
use mayoli_host::Error;
use mayoli_host::link::StaticSecret;
use mayoli_host::link::control::{Code, Identity, Request, Status};
use mayoli_k151::robot::{Body, Robot, serve};
use mayoli_modules::{Package, Registry, Shelf, Target};
use rune::PowerEvent;
use rune::credentials::Credentials;

use crate::shelf::{Home, QUIZ, game as signed, recalls};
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
}

impl Body for Toy {
    fn perform(&mut self, _: &Package<'_>, action: Action) -> Result<(), mayoli_modules::Error> {
        match action {
            Action::Speak { .. } if self.speech_broken => Err(mayoli_modules::Error::Launch),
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
        for stream in self.radio.streams.lock().unwrap().drain(..) {
            stream.shutdown(Shutdown::Both).unwrap_or_default();
        }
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

    fn ask(&self, secret: &StaticSecret, request: Request) -> (bool, Option<Status>) {
        let contact = Contact {
            place: Place::ThisComputer(self.address),
            secret: secret.clone(),
            robot: self.robot().identity(),
        };
        let (heard, news) = std::sync::mpsc::channel();
        let (answered, answer) = std::sync::mpsc::channel();
        let remote = Remote::open(contact, move |contacted| {
            heard.send(contacted).unwrap_or_default();
        });
        remote.ask(request, Vec::new(), move |result| {
            answered.send(result.is_ok()).unwrap();
        });
        let accepted = answer.recv_timeout(Duration::from_secs(5)).unwrap();
        let status = match news.recv_timeout(Duration::from_secs(5)).unwrap() {
            Contacted::Known(status) => Some(*status),
            _ => None,
        };
        (accepted, status)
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

fn identity(store: &Credentials) -> Identity {
    Settings::load(store).unwrap().unwrap().identity()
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
    let robot = Settings::load(&store).unwrap().unwrap().robot.unwrap();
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
    screens[1].says("robot-state", "doit l’accepter");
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
    let secret = Settings::load(&stores[1]).unwrap().unwrap().secret();
    assert_eq!(
        house.ask(&secret, Request::ReduceMotion(true)),
        (false, None)
    );
    assert!(!house.robot().body.reduced);
}

#[test]
fn removals_wait_for_an_isolated_robot_and_can_be_cancelled() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.adopt(&mut screen);
    screen.click("allow-tailscale");
    screen.says("route-tailscale", ": autorisé");
    assert!(screen.words("leaves-home").contains("quitter la maison"));
    house.isolate();
    screen.says("robot-state", "ne répond pas");
    screen.says("robot-listening", "inconnue");
    for route in ["lan", "tailscale"] {
        screen.click(&format!("revoke-{route}"));
        screen.says(&format!("route-{route}"), "en attente");
    }
    assert_eq!(Settings::load(&store).unwrap().unwrap().planned.len(), 2);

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
    visitor.says("robot-state", "ne peut pas le régler");
    let host = identity(&guest);
    screen.says("robot-host", &host.short());
    screen.says("robot-mic", "non autorisé");
    screen.click("allow-lan");
    screen.says("robot-mic", "Micro autorisé");
    screen.says("robot-answering", "réseau de la maison");
    screen.says("robot-listening", "Micro coupé");

    let secret = Settings::load(&guest).unwrap().unwrap().secret();
    assert_eq!(house.ask(&secret, Request::InviteHost), (false, None));
    visitor.change(|s| s.power(PowerEvent::ScreenLocked));
    screen.click("robot-test");
    screen.says("message", "a compris la phrase d’essai");
    screen.says("robot-answering", "réseau de la maison");

    house.play();
    screen.says("robot-listening", "Mayoli écoute");
    screen.click("robot-test");
    screen.says("message", "Une partie est en cours");
    assert_ne!(
        house.robot().shelf().current().snapshot().phase,
        PhaseKind::Resting
    );
}

#[test]
fn a_planned_game_waits_for_the_end_of_the_round_or_an_explicit_stop() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.adopt(&mut screen);
    house.play();
    screen.says("robot-listening", "Mayoli écoute");
    let file = screen.home.folder.path().join("jeu.mayoli");
    std::fs::write(&file, signed("autre", 1, 1)).unwrap();
    screen.click("tab-games");
    screen.click("games-robot");
    screen.click("import-game");
    screen.rt.resolve_file_dialog(Some(file.clone())).unwrap();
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
    std::fs::write(&file, signed("autre", 2, 1)).unwrap();
    screen.click("import-game");
    screen.rt.resolve_file_dialog(Some(file)).unwrap();
    screen.says("candidate-target", "compatible");
    screen.click("install");
    screen.says("planned-0", "Remplacer");
    assert_eq!(screen.words("waiting-autre"), "Changement en attente");
    house.robot().body.speech_broken = true;
    house.return_home();
    screen.says("message", "Un changement prévu est refusé");
    assert_eq!(house.installed("autre"), Some(1));
    screen.wait(|s| s.rt.find("planned-0").is_none());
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
    let mut planned = Settings::load(&store).unwrap().unwrap();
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
    assert!(Settings::load(&store).unwrap().unwrap().planned.is_empty());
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
    house.robot().body.storage_broken = false;
    house.isolate();
    house.return_home();
    screen.says("robot-recalls", "à jour");
    assert_eq!(house.robot().body.notices, list);

    let file = screen.home.folder.path().join("jeu");
    std::fs::write(&file, recall).unwrap();
    screen.click("tab-games");
    for target in ["games-here", "games-robot"] {
        screen.click(target);
        screen.click("import-game");
        screen.rt.resolve_file_dialog(Some(file.clone())).unwrap();
        screen.says("candidate-target", "Une réplique est fausse");
        assert_eq!(screen.rt.find("install"), None);
        screen.click("discard");
    }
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
    house.adopt(&mut screen);
    let before = house.robot().shelf().access().revision();
    REFUSED.store(true, Ordering::Release);
    for action in [
        "revoke-lan",
        "allow-tailscale",
        "invite-host",
        "forget-robot",
    ] {
        screen.click(action);
        screen.says("message", "réservés à un adulte");
        screen.click("tab-robot");
    }
    screen.click("tab-games");
    screen.click("games-robot");
    screen.click(&format!("withdraw-{QUIZ}"));
    screen.says("message", "réservés à un adulte");
    assert_eq!(house.robot().shelf().access().revision(), before);
    let settings = Settings::load(&store).unwrap().unwrap();
    assert!(settings.planned.is_empty() && settings.robot.is_some());
}
