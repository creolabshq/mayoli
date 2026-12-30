use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;

use mayoli_core::{
    ActionId, CoreSnapshot, GameVisibility, ListeningIndicator, PhaseKind, Route, TurnStageKind,
};
use mayoli_host::Error;
use mayoli_host::link::control::Shelved;
use rune::credentials::{CredentialError, Credentials};
use rune::{
    App, AppHandle, AppSpec, Cx, El, Family, Icon, Key, KeyEvent, LiveRegion, PowerEvent,
    PresentedOutcome, ScrollSpec, TextEdit, TextStyle, Tx, col, el, icon, row, text,
};

use crate::engines::{Models, Preparation};
use crate::library::Library;
use crate::line::{Attendance, Dial, Door, OpenDoor, PORT, Place, Trouble};
use crate::robot::Contact;
use crate::settings::{Planned, Settings};
use crate::target::{Input, remote};

mod companion;
mod panel;

use companion::Companion;
use panel::Panel;

pub mod palette {
    use rune::Color;

    pub const PAPER: Color = grey(0.9);
    pub const INK: Color = grey(0.01);
    pub const QUIET_INK: Color = grey(0.07);
    pub const EDGE: Color = grey(0.18);
    pub const FACE: Color = grey(0.0);
    pub const SIGN: Color = grey(1.0);

    const fn grey(luminance: f32) -> Color {
        Color {
            r: luminance,
            g: luminance,
            b: luminance,
            a: 1.0,
        }
    }
}
use palette::{EDGE, FACE, INK, PAPER, QUIET_INK};

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Fredoka.ttf"),
    include_bytes!("../assets/fonts/Nunito.ttf"),
];
const TITLE: TextStyle = TextStyle::new(32.0, 600.0).family(Family::Named("Fredoka"));
const SUBTITLE: TextStyle = TextStyle::new(24.0, 600.0).family(Family::Named("Fredoka"));
const BUTTON: TextStyle = TextStyle::new(20.0, 700.0);
const BODY: TextStyle = TextStyle::new(16.0, 500.0);
const SIZE: (f32, f32) = (560.0, 760.0);
const LEAST_SIZE: (f32, f32) = (420.0, 640.0);

static MIC_OFF: Icon = Icon::svg("mic-off", include_str!("../assets/signs/mic-off.svg"));
static ATTENTIVE: Icon = Icon::svg("attentive", include_str!("../assets/signs/attentive.svg"));
static PAUSED: Icon = Icon::svg("paused", include_str!("../assets/signs/paused.svg"));

const BLOCKED: &str = "Ce jeu est bloqué. Un adulte doit le remplacer ou le retirer.";

pub type Answer = Box<dyn FnOnce(bool) + Send>;
pub type Attended = Box<dyn Fn(bool) + Send>;
type StoreJob = Box<dyn FnOnce(&Credentials) + Send>;

pub struct Outside {
    pub inputs: Sender<Input>,
    pub integrated: Dial,
    pub open_door: Box<dyn Fn(Door) -> io::Result<OpenDoor>>,
    pub attend: Box<dyn Fn(Contact, Route, Attended) -> Attendance>,
    pub locate: Box<dyn Fn(&str) -> Place>,
    pub authenticate: fn(Answer),
    pub store: Credentials,
    pub library: Arc<Library>,
    pub models: Models,
    pub load_engines: Arc<dyn Fn() -> Result<(), Error> + Send + Sync>,
}

#[derive(Default)]
struct Window {
    shown: bool,
    screen_locked: bool,
    session_left: bool,
    asleep: bool,
}

impl Window {
    fn locked(&self) -> bool {
        self.screen_locked || self.session_left || self.asleep
    }

    fn away(&self) -> bool {
        self.locked() || !self.shown
    }
}

struct Progress {
    _work: Preparation,
    ready: u64,
    total: u64,
}

pub struct Mayoli {
    app: AppHandle<Self>,
    outside: Outside,
    store: Sender<StoreJob>,
    settings: Settings,
    companion: Companion,
    games: Vec<Shelved>,
    next: String,
    engines: Option<Result<(), Error>>,
    preparation: Option<Progress>,
    rehearsing: bool,
    tuning: bool,
    cancelled: Vec<Planned>,
    imports: u64,
    window: Window,
    reported: GameVisibility,
    state: Option<CoreSnapshot>,
    sign: ListeningIndicator,
    unconfirmed: Option<ActionId>,
    trouble: Option<Trouble>,
    notice: Option<String>,
    mic_refused: bool,
    speaker_missing: bool,
    adult_request: u64,
    panel: Option<Panel>,
    discarded: TextEdit,
    lent: Option<OpenDoor>,
}

pub fn app(outside: Outside) -> App<Mayoli> {
    let spec = AppSpec {
        fonts: FONTS,
        families: ("Nunito", "ui-monospace"),
        min_size: Some(LEAST_SIZE),
        ..AppSpec::without_init("Mayoli", SIZE, view)
    };
    let app = App::new(spec);
    let (handle, ready) = (app.handle(), app.handle());
    let (store, jobs) = channel::<StoreJob>();
    let credentials = outside.store.clone();
    thread::spawn(move || jobs.iter().for_each(|job| job(&credentials)));
    app.init(move || Mayoli {
        app: handle,
        outside,
        store,
        settings: Settings::default(),
        companion: Companion::default(),
        games: Vec::new(),
        next: String::new(),
        engines: None,
        preparation: None,
        rehearsing: false,
        tuning: false,
        cancelled: Vec::new(),
        imports: 0,
        window: Window::default(),
        reported: GameVisibility::Hidden,
        state: None,
        sign: ListeningIndicator::MicOff,
        unconfirmed: None,
        trouble: None,
        notice: None,
        mic_refused: false,
        speaker_missing: false,
        adult_request: 0,
        panel: None,
        discarded: TextEdit::default(),
        lent: None,
    })
    .on_ready(move |_| ready.update(|s, _| s.open()))
    .on_visibility(|s, visible, _| s.seen(visible))
    .on_power(|s, event, _| s.power(event))
    .on_key_capture(|s, key, _| s.key(key))
    .on_close(|s, _| s.close())
}

impl Mayoli {
    fn send(&self, input: Input) {
        drop(self.outside.inputs.send(input));
    }

    fn open(&mut self) {
        self.seen(true);
        self.load_engines();
        self.with_store(Settings::load, |s, settings| {
            let readable = settings.is_ok();
            if let Ok(Some(settings)) = settings {
                s.settings = settings;
            }
            s.apply();
            s.follow_robot();
            if !readable {
                s.notice = Some(
                    "Les réglages sont illisibles. Mayoli joue avec cet ordinateur.".to_owned(),
                );
            } else if s.outside.library.lost_its_choices() {
                s.notice = Some(
                    "La liste des jeux est illisible. Mayoli reprend le jeu fourni.".to_owned(),
                );
            }
        });
    }

    fn load_engines(&mut self) {
        self.engines = None;
        let (app, load) = (self.app.clone(), self.outside.load_engines.clone());
        let models = self.outside.models.clone();
        thread::spawn(move || {
            let health = load();
            if health == Err(Error::InvalidModel) {
                models.discard_damaged();
            }
            app.update(move |s, _| s.engines = Some(health));
        });
    }

    fn with_store<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Credentials) -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let app = self.app.clone();
        let job = move |store: &Credentials| {
            let done = work(store);
            app.update(move |s, _| then(s, done));
        };
        drop(self.store.send(Box::new(job)));
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
        then: impl FnOnce(&mut Self) + Send + 'static,
    ) {
        self.record(change, |s, saved| {
            if saved {
                then(s);
            }
        });
    }

    fn record(
        &self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
        then: impl FnOnce(&mut Self, bool) + Send + 'static,
    ) {
        let known = self.settings.clone();
        let work = move |store: &Credentials| {
            let mut settings = match Settings::load(store) {
                Ok(Some(settings)) => settings,
                Ok(None) | Err(CredentialError::Invalid) => known,
                Err(error) => return Err(error),
            };
            change(&mut settings);
            settings.save(store).map(|()| settings)
        };
        self.with_store(work, |s, saved| match saved {
            Ok(settings) => {
                let before = std::mem::replace(&mut s.settings, settings);
                if before.followed() != s.settings.followed() {
                    s.follow_robot();
                }
                then(s, true);
            }
            Err(_) => {
                s.tell("Le trousseau du système a refusé l’enregistrement.");
                then(s, false);
            }
        });
    }

    fn tell(&mut self, message: impl Into<String>) {
        match &mut self.panel {
            Some(panel) => panel.message = message.into(),
            None => self.notice = Some(message.into()),
        }
    }

    fn close(&mut self) {
        self.window.shown = false;
        self.send(Input::Visibility(GameVisibility::Closed));
    }

    fn apply(&mut self) {
        let dial = self.settings.remote_host();
        self.trouble = None;
        self.notice = None;
        self.send(Input::HostChosen(
            dial.unwrap_or_else(|| self.outside.integrated.clone()),
        ));
        self.lent = None;
        if let Some(guest) = self.settings.guest {
            let lent = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)).and_then(|listener| {
                (self.outside.open_door)(Door {
                    listener,
                    link: remote(guest.network.into()),
                    secret: self.settings.secret(),
                    target: guest.identity.key(),
                })
            });
            match lent {
                Ok(door) => self.lent = Some(door),
                Err(_) => {
                    self.notice =
                        Some("Impossible de prêter cet ordinateur : port occupé.".to_owned());
                }
            }
        }
    }

    pub fn seen(&mut self, visible: bool) {
        self.window.shown = visible;
        self.report_visibility();
    }

    pub fn power(&mut self, event: PowerEvent) {
        match event {
            PowerEvent::ScreenLocked => self.window.screen_locked = true,
            PowerEvent::ScreenUnlocked => self.window.screen_locked = false,
            PowerEvent::SessionInactive => self.window.session_left = true,
            PowerEvent::SessionActive => self.window.session_left = false,
            PowerEvent::WillSleep => self.window.asleep = true,
            PowerEvent::DidWake { .. } => self.window.asleep = false,
            _ => return,
        }
        self.report_visibility();
    }

    fn report_visibility(&mut self) {
        let away = self.window.away();
        if away {
            self.adult_request += 1;
            self.panel = None;
        }
        let visibility = if self.window.locked() {
            GameVisibility::Locked
        } else if away || self.panel.is_some() {
            GameVisibility::Hidden
        } else {
            GameVisibility::Visible
        };
        if visibility != self.reported {
            self.reported = visibility;
            self.send(Input::Visibility(visibility));
        }
        if away && let Some(action_id) = self.unconfirmed {
            self.confirm(action_id);
        }
    }

    fn confirm(&mut self, action_id: ActionId) {
        if self
            .unconfirmed
            .take_if(|unconfirmed| *unconfirmed == action_id)
            .is_some()
        {
            self.send(Input::Done {
                action_id,
                failure: None,
            });
        }
    }

    fn key(&mut self, event: &KeyEvent) -> bool {
        if event.key != Key::Escape {
            return false;
        }
        if self.panel.is_some() {
            self.close_panel();
        } else {
            self.send(Input::Stop);
        }
        true
    }

    pub fn show(&mut self, action_id: ActionId, indicator: ListeningIndicator, tx: &mut Tx) {
        self.sign = indicator;
        self.unconfirmed = Some(action_id);
        if self.window.away() {
            return self.confirm(action_id);
        }
        tx.after_presented(move |s: &mut Self, outcome, tx| match outcome {
            PresentedOutcome::Presented(_) => s.confirm(action_id),
            PresentedOutcome::Discarded if s.unconfirmed == Some(action_id) => {
                s.show(action_id, indicator, tx);
            }
            PresentedOutcome::Discarded => {}
        });
    }

    pub fn follow(&mut self, state: CoreSnapshot) -> bool {
        self.state.replace(state) != Some(state)
    }

    pub fn host_heard(&mut self, health: Result<(), Trouble>) -> bool {
        let trouble = health.err();
        std::mem::replace(&mut self.trouble, trouble) != trouble
    }

    pub fn shelved(
        &mut self,
        games: Vec<Shelved>,
        next: String,
        change: Result<(), mayoli_modules::Error>,
        kept: bool,
    ) {
        (self.games, self.next, self.tuning) = (games, next, false);
        if let Err(error) = change {
            self.tell(format!("{error}. Les jeux installés n’ont pas changé."));
        } else if !kept {
            self.tell("Cet ordinateur n’a pas pu enregistrer le choix des jeux. L’ancien choix reviendra au prochain démarrage.");
        }
    }

    pub fn rehearsed(&mut self, result: Result<(), Trouble>) {
        self.rehearsing = false;
        self.tell(match result {
            Ok(()) => "L’hôte a répondu à la phrase d’essai.".to_owned(),
            Err(trouble) => format!("{trouble}."),
        });
    }

    pub fn mic_opened(&mut self, open: bool) -> bool {
        std::mem::replace(&mut self.mic_refused, !open) == open
    }

    pub fn speaker_opened(&mut self, open: bool) -> bool {
        std::mem::replace(&mut self.speaker_missing, !open) == open
    }

    fn next_is_blocked(&self) -> bool {
        let mut games = self.games.iter();
        games.any(|game| game.id == self.next && game.blocked.is_some())
    }

    fn warning(&self) -> Option<String> {
        if self.state.is_some_and(|state| state.incident.is_some()) {
            return Some("La voix est coupée. Un adulte doit vérifier l’hôte.".to_owned());
        }
        if self.next_is_blocked() {
            return Some(BLOCKED.to_owned());
        }
        if self.mic_refused {
            return Some(
                "Le micro est indisponible. Un adulte doit vérifier les réglages.".to_owned(),
            );
        }
        if self.speaker_missing {
            return Some("Le haut-parleur est indisponible.".to_owned());
        }
        self.notice
            .clone()
            .or_else(|| self.trouble.map(|trouble| format!("{trouble}.")))
    }

    fn game(&self, (width, height): (f32, f32)) -> El {
        let (sign, label) = match self.sign {
            ListeningIndicator::MicOff => (&MIC_OFF, "Micro coupé"),
            ListeningIndicator::Attentive => (&ATTENTIVE, "Mayoli écoute"),
            ListeningIndicator::PausedListening => (&PAUSED, "En pause, Mayoli écoute"),
        };
        let gesture = match self.state.map(|state| (state.phase, state.stage)) {
            None | Some((PhaseKind::Resting, _)) => "Réveiller Mayoli",
            Some(
                (PhaseKind::Paused, _)
                | (_, TurnStageKind::WaitingForResumeGesture | TurnStageKind::WaitingForRetryGesture),
            ) => "Reprendre le jeu",
            Some(_) => "Mayoli",
        };
        let title = match self.games.first() {
            Some(game) => game.title.as_str(),
            None => "Aucun jeu installé",
        };
        let face = (height - 400.0)
            .min((width - 48.0) * 0.75)
            .clamp(90.0, 300.0);
        let character = el_button("character", gesture, INK)
            .described_by("sign")
            .default_button()
            .size(face / 0.75, face)
            .radius(40.0)
            .fill(FACE)
            .on_press(|s: &mut Self| s.send(Input::Tap))
            .child(icon(sign, face * 1.2));
        let stop = button("stop", "Arrêter", |s, _| s.send(Input::Stop))
            .gap(12.0)
            .child(el().size(20.0, 20.0).radius(4.0).fill(PAPER))
            .min_h(64.0)
            .min_w(220.0);
        let game = col()
            .key("game")
            .w_full()
            .grow(1.0)
            .center()
            .gap(24.0)
            .child(heading(title))
            .child(character)
            .child(text(label).key("sign").font(SUBTITLE).color(INK))
            .child(stop)
            .child(
                paragraph(self.warning().unwrap_or_default())
                    .key("warning")
                    .live_region(LiveRegion::Polite)
                    .min_h(24.0),
            )
            .child(quiet_button("adult", "Réglages de l’adulte", |s, _| {
                s.ask_adult();
            }));
        col()
            .key("play")
            .w_full()
            .h_full()
            .scroll(ScrollSpec::default())
            .child(game)
    }
}

fn view(s: &Mayoli, cx: &mut Cx<Mayoli>) -> El {
    cx.zoom(cx.system_text_scale());
    let page = col()
        .key("window")
        .w_full()
        .h_full()
        .px(24.0)
        .py(24.0)
        .fill(PAPER);
    page.child(match &s.panel {
        Some(panel) => panel.view(s),
        None => s.game(cx.window_size()),
    })
}

fn el_button(key: impl Into<String>, label: impl Into<String>, ring: rune::Color) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(label)
        .focusable(true)
        .focus_ring(4.0, 4.0, ring)
        .center()
}

fn button(
    key: &'static str,
    label: impl Into<String>,
    press: impl Fn(&mut Mayoli, &mut Tx) + 'static,
) -> El {
    let label = label.into();
    el_button(key, label.clone(), INK)
        .min_h(48.0)
        .px(24.0)
        .radius(16.0)
        .fill(INK)
        .on_press(press)
        .child(text(label).font(BUTTON).color(PAPER).wrap().shrink())
}

fn quiet_button(
    key: impl Into<String>,
    label: impl Into<String>,
    press: impl Fn(&mut Mayoli, &mut Tx) + 'static,
) -> El {
    let label = label.into();
    el_button(key, label.clone(), INK)
        .min_h(44.0)
        .px(16.0)
        .radius(12.0)
        .border(2.0, EDGE)
        .on_press(press)
        .child(text(label).font(BODY).color(INK).wrap().shrink())
}

fn heading(title: &str) -> El {
    text(title)
        .key("title")
        .role("heading")
        .font(TITLE)
        .color(INK)
        .wrap()
}

fn paragraph(words: impl Into<String>) -> El {
    text(words.into())
        .font(BODY)
        .color(QUIET_INK)
        .wrap()
        .shrink()
}
