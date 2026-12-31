use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mayoli_core::{CriticalIncident, DrawStrategy, Event};
use mayoli_desktop::app::Answer;
use mayoli_desktop::library::{GAME, RECALLS};
use mayoli_desktop::line::Place;
use mayoli_host::Error;
use mayoli_host::link::PRESENCE_LIMIT;
use mayoli_k151::robot::VoiceLine;
use mayoli_modules::Package;
use mayoli_setup::robot::Robot;
use mayoli_setup::{Installed, Service};
use rune::PowerEvent;
use rune::credentials::Credentials;

use crate::shelf::{Home, QUIZ, game as signed, recalls};
use crate::toy::{Bench, Flash, Toy, WIFI_PASSWORD, lock};
use crate::ui::{Around, Screen, adult};

const TALL: f32 = 3_600.0;

#[derive(Default)]
struct Radio {
    off: AtomicBool,
    closed: AtomicBool,
    visits: AtomicUsize,
    streams: Mutex<Vec<TcpStream>>,
}

impl Radio {
    fn hang_up(&self) {
        for stream in lock(&self.streams).drain(..) {
            stream.shutdown(Shutdown::Both).unwrap_or_default();
        }
    }
}

struct House {
    toy: Toy,
    clock: Arc<AtomicU64>,
    flash: Arc<Mutex<Flash>>,
    radio: Arc<Radio>,
    address: SocketAddr,
    voice: SocketAddr,
    service: Option<Service>,
    door: Option<JoinHandle<()>>,
}

impl House {
    fn new(mayoli_key: [u8; 32], games: &[&[u8]]) -> Self {
        let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let flash = Arc::new(Mutex::new(Flash {
            games: games
                .iter()
                .map(|file| {
                    let package = Package::verify(*file).unwrap();
                    (package.manifest().id.clone(), file.to_vec())
                })
                .collect(),
            ..Flash::default()
        }));
        let address = TcpListener::bind(here).unwrap().local_addr().unwrap();
        let clock = Arc::<AtomicU64>::default();
        let toy = Toy::wake(clock.clone(), flash.clone(), address, mayoli_key).unwrap();
        let listener = TcpListener::bind(here).unwrap();
        let voice = listener.local_addr().unwrap();
        let radio = Arc::<Radio>::default();
        let (line, waves) = (Arc::new(VoiceLine::new(toy.robot.clone())), radio.clone());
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
                lock(&waves.streams).push(stream.try_clone().unwrap());
                let line = line.clone();
                thread::spawn(move || line.serve(&stream));
            }
        });
        let mut house = Self {
            toy,
            clock,
            flash,
            radio,
            address,
            voice,
            service: None,
            door: Some(door),
        };
        house.return_home();
        house
    }

    fn robot(&self) -> MutexGuard<'_, Robot<Bench>> {
        lock(&self.toy.robot)
    }

    fn isolate(&mut self) {
        self.service = None;
        self.radio.off.store(true, Ordering::Release);
        self.radio.hang_up();
    }

    fn return_home(&mut self) {
        self.radio.off.store(false, Ordering::Release);
        self.service = Some(self.toy.listen(self.address).unwrap().0);
    }

    fn code(&self) -> String {
        let mut robot = self.robot();
        robot.pairing_gesture().unwrap();
        robot.board().screen.clone().unwrap()
    }

    fn around(&self, home: Home) -> Around {
        Around {
            robot: Place::ThisComputer(self.voice),
            ..Around::new(home)
        }
    }

    fn enter(&self, home: Home, store: &Credentials) -> Screen {
        Screen::among(self.around(home), store, adult, TALL)
    }

    fn visitor(&self, store: &Credentials) -> Screen {
        self.enter(Home::default(), store)
    }

    fn introduce(&self, screen: &mut Screen, code: &str) {
        screen.panel("tab-robot");
        screen.write("robot-address", &self.address.to_string());
        screen.write("code", code);
        screen.click("meet");
    }

    fn settle(&self, screen: &mut Screen) {
        self.introduce(screen, &self.code());
        screen.says("robot-state", "Mayoli répond.");
        screen.write("wifi", "Maison");
        screen.write("password", WIFI_PASSWORD);
        screen.click("join-wifi");
        screen.wait(|s| s.rt.find("wifi").is_none() && s.rt.find("robot-host").is_some());
    }

    fn adopt(&self, screen: &mut Screen) {
        self.settle(screen);
        screen.click("choose-host");
        screen.says("robot-host", "cet ordinateur");
        screen.click("allow-lan");
        screen.says("route-lan", ": autorisé");
        screen.says("robot-answering", "réseau de la maison");
    }

    fn event(&self, event: Event) {
        self.robot().event(event).unwrap();
    }

    fn play(&self) {
        self.event(Event::WakeGesture);
        assert!(self.robot().is_playing());
    }

    fn hears_a_host(&self) -> bool {
        let robot = self.robot();
        let slot = robot.next_slot().unwrap();
        slot.snapshot().connected.is_some()
    }

    fn installed(&self, id: &str) -> Option<u32> {
        let flash = lock(&self.flash);
        let package = Package::verify(flash.games.get(id)?.as_slice()).unwrap();
        Some(package.manifest().version)
    }
}

impl Default for House {
    fn default() -> Self {
        Self::new(RECALLS.key, &[GAME])
    }
}

impl Drop for House {
    fn drop(&mut self) {
        self.radio.closed.store(true, Ordering::Release);
        self.isolate();
        drop(TcpStream::connect(self.voice));
        drop(self.door.take().unwrap().join());
    }
}

fn import(screen: &mut Screen, bytes: &[u8]) {
    let file = screen.home.folder.path().join("jeu");
    std::fs::write(&file, bytes).unwrap();
    screen.click("import-game");
    screen.rt.resolve_file_dialog(Some(file)).unwrap();
}

fn gone(screen: &mut Screen, key: &str) {
    screen.wait(|s| s.rt.find(key).is_none());
}

#[test]
fn a_first_pairing_needs_a_fresh_code_then_moves_the_robot_to_the_home_wifi() {
    let house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.introduce(&mut screen, "1234");
    screen.says("message", "6 chiffres");
    let code = house.code();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    house.introduce(&mut screen, wrong);
    screen.says("meeting", "faux ou périmé");

    house.introduce(&mut screen, &format!("{} {}", &code[..3], &code[3..]));
    screen.says("robot-state", "Mayoli répond.");
    assert_eq!(house.robot().board().screen, None);
    assert_eq!(screen.words("this-device"), "Ordinateur (cet ordinateur)");
    screen.write("wifi", "Maison");
    screen.write("password", "faux");
    screen.click("join-wifi");
    screen.says("message", "n’a pas pu rejoindre");
    screen.write("password", WIFI_PASSWORD);
    screen.click("join-wifi");
    screen.says("message", "même Wi-Fi");
    gone(&mut screen, "wifi");
    assert_eq!(screen.words("robot-host"), "Hôte actif : aucun");

    let mut restarted = house.enter(screen.leave(), &store);
    restarted.panel("tab-robot");
    restarted.says("robot-state", "Mayoli répond.");
}

#[test]
fn another_device_waits_for_an_approval_and_loses_its_access_once_removed() {
    let house = House::default();
    let mut first = house.visitor(&Credentials::memory());
    let mut second = house.visitor(&Credentials::memory());
    house.settle(&mut first);
    second.panel("tab-robot");
    second.write("name", "Portable");
    house.introduce(&mut second, &house.code());
    second.says("meeting", "Acceptez cet ordinateur");
    first.says("asking", "« Portable » demande à régler Mayoli");
    first.click("accept");
    gone(&mut first, "accept");
    second.says("robot-state", "Mayoli répond.");
    first.says("device-2", "Portable");

    first.click("remove-2");
    gone(&mut first, "device-2");
    second.says("robot-state", "n’autorise plus");
    assert_eq!(second.rt.find("choose-host"), None);
    second.click("forget-robot");
    assert!(second.until("meet"));
}

#[test]
fn removals_wait_for_an_isolated_robot_and_can_be_cancelled() {
    let mut house = House::default();
    let store = Credentials::memory();
    let mut screen = house.visitor(&store);
    house.adopt(&mut screen);
    screen.click("allow-tailscale");
    screen.says("route-tailscale", ": autorisé");
    assert!(screen.words("leaves-home").contains("quitter la maison"));
    house.isolate();
    screen.says("robot-state", "ne répond pas");
    screen.says("robot-listening", "inconnue");
    screen.click("revoke-lan");
    screen.says("route-lan", "en attente");
    screen.click("cancel-0");
    screen.says("route-lan", ": autorisé");
    for route in ["lan", "tailscale"] {
        screen.click(&format!("revoke-{route}"));
        screen.says(&format!("route-{route}"), "en attente");
    }

    let mut restarted = house.enter(screen.leave(), &store);
    restarted.panel("tab-robot");
    assert!(restarted.until("cancel-1"));
    restarted.click("cancel-1");
    gone(&mut restarted, "cancel-1");
    house.return_home();
    restarted.says("robot-state", "Mayoli répond.");
    restarted.says("route-lan", "non autorisé");
    restarted.says("route-tailscale", ": autorisé");
    gone(&mut restarted, "planned-0");
    restarted.says("robot-answering", "Tailscale");
}

#[test]
fn an_invited_host_lends_its_voice_without_any_right_to_configure() {
    let house = House::default();
    let mut screen = house.visitor(&Credentials::memory());
    let mut visitor = house.visitor(&Credentials::memory());
    house.settle(&mut screen);
    screen.click("invite-host");
    screen.says("invitation", &house.address.to_string());
    let code = screen.words("invitation-code");

    visitor.panel("tab-robot");
    visitor.click("join-tailscale");
    assert!(visitor.until("leaves-home"));
    visitor.click("join-lan");
    visitor.write("name", "Salon");
    house.introduce(&mut visitor, &code);
    visitor.says("meeting", "Acceptez cet ordinateur");
    screen.says("asking", "« Salon » demande à comprendre la voix");
    screen.click("accept");
    gone(&mut screen, "accept");
    visitor.says("guest", "ne peut pas régler");
    visitor.says("robot-state", "ne répond pas à cet ordinateur");
    screen.says("robot-host", "Salon");
    assert!(screen.words("robot-mic").contains("non autorisé"));
    screen.click("allow-lan");
    screen.says("robot-mic", "Micro autorisé");
    screen.says("robot-answering", "réseau de la maison");
    screen.says("robot-listening", "Micro coupé");
    visitor.says("robot-state", "est relié au robot");

    visitor.change(|s| s.power(PowerEvent::ScreenLocked));
    screen.click("robot-test");
    screen.says("robot-trial", "a répondu à la phrase d’essai");
    screen.says("robot-answering", "réseau de la maison");

    house.play();
    screen.says("robot-listening", "Mayoli écoute");
    screen.click("robot-test");
    screen.says("message", "Une partie est en cours");
    assert!(house.robot().is_playing());
    screen.click("revoke-lan");
    screen.says("robot-answering", "Aucun hôte relié");
    screen.says("robot-listening", "Micro coupé");
    screen.click("remove-2");
    screen.says("robot-host", "aucun");
}

#[test]
fn a_host_that_returns_during_a_game_hears_the_game_being_played() {
    let other = signed("autre", 1, 1);
    let mut house = House::new(RECALLS.key, &[GAME, &other]);
    let mut screen = house.visitor(&Credentials::memory());
    let other = Arc::new(Package::verify(other).unwrap());
    screen.home.library.add(other).unwrap();
    house.adopt(&mut screen);
    let visits = || house.radio.visits.load(Ordering::Acquire);
    let before = visits();
    let silence = PRESENCE_LIMIT.as_millis() as u64;
    house.clock.fetch_add(silence, Ordering::AcqRel);
    screen.wait(|_| visits() > before && house.hears_a_host());

    house.play();
    let playing = house.robot().playing_slot().unwrap().id().to_owned();
    let next = if playing == QUIZ { "autre" } else { QUIZ };
    screen.click("tab-games");
    screen.click("games-robot");
    screen.click(&format!("play-{next}"));
    assert!(screen.until(&format!("next-{next}")));
    screen.click("tab-robot");
    house.isolate();
    screen.says("robot-state", "ne répond pas");
    assert!(!house.hears_a_host());
    house.return_home();
    screen.says("robot-answering", "réseau de la maison");
    assert!(house.robot().is_playing());

    house.event(Event::StopGesture);
    screen.wait(|_| !house.robot().is_playing());
    let after = house.radio.visits.load(Ordering::Acquire);
    screen.wait(|_| house.radio.visits.load(Ordering::Acquire) > after && house.hears_a_host());
    house.play();
    assert_eq!(house.robot().playing_slot().unwrap().id(), next);
}

#[test]
fn a_planned_game_waits_for_the_end_of_the_round_or_an_explicit_stop() {
    let mut house = House::default();
    let mut screen = house.visitor(&Credentials::memory());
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
    assert!(house.robot().is_playing());
    screen.click("force-0");
    screen.wait(|s| s.rt.find("play-autre").is_some() && s.rt.find("planned-0").is_none());
    assert_eq!(house.installed("autre"), Some(1));

    let withdraw = format!("withdraw-{QUIZ}");
    screen.click(&withdraw);
    gone(&mut screen, &withdraw);
    assert!(screen.until("next-autre"));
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
    assert!(screen.words("planned-0").contains("Remplacer"));
    assert_eq!(screen.rt.find("planned-1"), None);
    assert_eq!(screen.words("waiting-autre"), "Changement en attente");
    house.robot().board().silent = true;
    house.return_home();
    screen.says("refused-0", "n’a pas pu démarrer");
    assert_eq!(house.installed("autre"), Some(1));
    house.robot().board().silent = false;
    screen.click("retry-0");
    gone(&mut screen, "planned-0");
    assert_eq!(house.installed("autre"), Some(3));
}

#[test]
fn a_planned_game_waits_for_the_end_of_an_incident() {
    let mut house = House::default();
    let mut screen = house.visitor(&Credentials::memory());
    house.settle(&mut screen);
    house.isolate();
    screen.says("robot-state", "ne répond pas");
    screen.click("tab-games");
    screen.click("games-robot");
    import(&mut screen, &signed("autre", 1, 1));
    assert!(screen.until("install"));
    screen.click("install");
    assert!(screen.until("planned-0"));
    house.event(Event::CriticalIncident(
        CriticalIncident::ListeningIndicator,
    ));
    house.return_home();
    screen.says("planned-state", "après un incident");
    screen.says("refused-0", "n’a pas pu démarrer");
    assert_eq!(house.installed("autre"), None);
    screen.click("tab-robot");
    screen.click("restore");
    gone(&mut screen, "robot-incident");
    screen.click("retry-0");
    gone(&mut screen, "planned-0");
    assert_eq!(house.installed("autre"), Some(1));

    screen.click("forget-robot");
    assert!(screen.until("meet"));
    screen.click("tab-games");
    import(&mut screen, &signed("encore", 1, 1));
    screen.says("candidate-target", "Cet ordinateur : compatible");
}

#[test]
fn a_recall_waits_for_the_robot_then_gives_way_to_an_older_safe_version() {
    let recalled = signed("autre", 2, 1);
    let old = recalls(1, None);
    let house = House::new(old.key, &[&recalled]);
    let store = Credentials::memory();
    let mut screen = house.enter(Home::new(old), &store);
    house.settle(&mut screen);
    assert!(screen.words("robot-recalls").contains("à jour"));

    let list = recalls(2, Some(&recalled));
    lock(&house.flash).broken = true;
    let mut screen = house.enter(screen.leave().updated(list), &store);
    screen.panel("tab-robot");
    screen.says("robot-state", "Mayoli répond.");
    screen.says("robot-recalls", "en attente");
    lock(&house.flash).broken = false;
    screen.says("robot-recalls", "à jour");
    assert_eq!(lock(&house.flash).notices.as_deref(), Some(list.list));

    screen.click("tab-games");
    for target in ["games-here", "games-robot"] {
        screen.click(target);
        import(&mut screen, &recalled);
        screen.says("candidate-target", "Une réplique est fausse");
        assert_eq!(screen.rt.find("install"), None);
        screen.click("discard");
    }
    assert!(screen.words("blocked").contains("Une réplique est fausse"));
    import(&mut screen, &signed("autre", 1, 1));
    screen.says("candidate-target", "compatible");
    screen.click("install");
    screen.wait(|_| house.installed("autre") == Some(1));
}

#[test]
fn a_computer_without_enough_memory_still_manages_the_robot() {
    let house = House::default();
    let mut around = house.around(Home::default());
    let service = around.service.clone();
    around.load_engines = Arc::new(move || service.load(|| Err(Error::OutOfMemory)));
    let mut screen = Screen::among(around, &Credentials::memory(), adult, TALL);
    house.settle(&mut screen);
    screen.click("choose-host");
    screen.says("robot-host", "cet ordinateur");
    screen.click("allow-lan");
    screen.says("robot-answering", "Mémoire insuffisante");
    screen.click("robot-test");
    screen.says("message", "Aucun hôte relié");
    screen.click("tab-voice");
    screen.says("engines", "choisissez un ordinateur plus puissant");
    assert!(screen.rt.find("retry").is_some());
    screen.click("tab-robot");
    screen.click("reduce-motion");
    screen.wait(|s| s.everything().iter().any(|words| words.ends_with(": oui")));
}

#[test]
fn a_refused_adult_changes_nothing_on_the_robot() {
    static REFUSED: AtomicBool = AtomicBool::new(false);
    fn sometimes(answer: Answer) {
        answer(!REFUSED.load(Ordering::Acquire));
    }
    let house = House::default();
    let around = house.around(Home::default());
    let mut screen = Screen::among(around, &Credentials::memory(), sometimes, TALL);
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
    screen.panel("tab-robot");
    screen.write("robot-address", &house.address.to_string());
    screen.write("code", &house.code());
    refuse(&mut screen, "tab-robot", &["meet"]);
    house.settle(&mut screen);
    refuse(&mut screen, "tab-robot", &["choose-host"]);
    assert_eq!(house.robot().voice_host(), None);
    screen.click("choose-host");
    screen.says("robot-host", "cet ordinateur");
    screen.click("allow-lan");
    screen.says("robot-answering", "réseau de la maison");

    let mut other = house.visitor(&Credentials::memory());
    house.introduce(&mut other, &house.code());
    other.says("meeting", "Acceptez cet ordinateur");
    screen.wait(|s| s.rt.find("accept").is_some());
    let before = lock(&house.flash).record.clone();
    let actions = [
        "accept",
        "allow-tailscale",
        "revoke-lan",
        "invite-host",
        "forget-robot",
    ];
    refuse(&mut screen, "tab-robot", &actions);
    assert_eq!(lock(&house.flash).record, before);
    assert_eq!(screen.rt.find("planned-0"), None);

    while screen.inbox.try_recv().is_ok() {}
    let shelf = screen.home.library.shelf(DrawStrategy::CatalogOrder);
    let games = shelf.unwrap().slots().filter_map(Installed::of).collect();
    screen.change(move |s| s.shelved(games, QUIZ.to_owned(), Ok(()), true));
    screen.click("tab-games");
    let withdraw = format!("withdraw-{QUIZ}");
    for target in ["games-here", "games-robot"] {
        screen.click(target);
        import(&mut screen, &signed("autre", 1, 1));
        assert!(screen.until("install"));
        refuse(&mut screen, "tab-games", &[&withdraw, "install"]);
        assert_eq!(screen.rt.find("planned-0"), None);
    }
    assert!(screen.inbox.try_recv().is_err());

    house.play();
    import(&mut screen, &signed("autre", 1, 1));
    assert!(screen.until("install"));
    screen.click("install");
    assert!(screen.until("force-0"));
    refuse(&mut screen, "tab-games", &["force-0"]);
    assert_eq!(house.installed("autre"), None);
    assert!(house.robot().is_playing());

    let incident = CriticalIncident::ListeningIndicator;
    house.event(Event::CriticalIncident(incident));
    screen.click("tab-robot");
    assert!(screen.until("restore"));
    refuse(&mut screen, "tab-robot", &["restore"]);
    let state = house.robot().next_slot().unwrap().snapshot();
    assert_eq!(state.incident, Some(incident));
}
