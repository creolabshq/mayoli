use mayoli_setup::adult::ROBOT_ADDRESS;
use rune::credentials::{CredentialError, Credentials};
use rune::privacy::{Permission, PermissionStatus, status};
use rune::{El, LiveRegion, ScrollSpec, TextEdit, col, el, row, text};

use super::palette::{EDGE, INK};
use super::{BODY, Mayoli, SUBTITLE, button, el_button, heading, paragraph, quiet_button};
use crate::settings::{Network, Settings};

mod computer;
mod games;
mod robot;
mod voice;

const UNREADABLE: &str =
    "Les réglages enregistrés sont illisibles. Enregistrez pour les remplacer.";
const LEAVES_HOME: &str = "La voix peut quitter la maison. Elle reste chiffrée jusqu’à l’hôte.";
const FIELDS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Address,
    HostIdentity,
    GuestIdentity,
    RobotAddress,
    Code,
    Name,
    Wifi,
    Password,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Computer,
    Robot,
    Voice,
    Games,
}

const TABS: [(Tab, &str, &str); 4] = [
    (Tab::Computer, "tab-computer", "Cet ordinateur"),
    (Tab::Robot, "tab-robot", "Robot"),
    (Tab::Voice, "tab-voice", "Voix et IA"),
    (Tab::Games, "tab-games", "Jeux"),
];

pub(super) struct Panel {
    tab: Tab,
    fields: [TextEdit; FIELDS],
    host: Option<Network>,
    guest: Option<Network>,
    mic: PermissionStatus,
    lends: Option<Network>,
    games: games::Games,
    pub(super) message: String,
}

impl Mayoli {
    pub(super) fn hush(&mut self) {
        if let Some(panel) = &mut self.panel {
            panel.message.clear();
        }
    }

    pub(super) fn confirm_adult(&mut self, then: impl FnOnce(&mut Self) + Send + 'static) {
        self.hush();
        self.adult_request += 1;
        let (app, request) = (self.app.clone(), self.adult_request);
        (self.outside.authenticate)(Box::new(move |approved| {
            app.update(move |s, _| match approved {
                _ if s.adult_request != request => {}
                true => then(s),
                false => s.tell("Ces réglages sont réservés à un adulte."),
            });
        }));
    }

    pub(super) fn ask_adult(&mut self) {
        self.confirm_adult(|s| s.open_panel());
    }

    fn open_panel(&self) {
        let request = self.adult_request;
        let known = self.settings.clone();
        let load = move |store: &Credentials| match Settings::load(store) {
            Ok(Some(settings)) => Ok((settings, "")),
            Ok(None) => known.save(store).map(|()| (known, "")),
            Err(CredentialError::Invalid) => Ok((known, UNREADABLE)),
            Err(error) => Err(error),
        };
        self.with_store(load, move |s, settings| match settings {
            _ if s.adult_request != request => {}
            Ok((settings, message)) => {
                s.notice = None;
                s.panel = Some(Panel::new(&settings, message));
                s.settings = settings;
                s.follow_robots();
                s.report_visibility();
            }
            Err(_) => {
                s.notice = Some("Le trousseau du système est inaccessible.".to_owned());
            }
        });
    }

    pub(super) fn close_panel(&mut self) {
        self.adult_request += 1;
        self.panel = None;
        self.report_visibility();
    }

    fn edit(&mut self, field: Field) -> &mut TextEdit {
        match &mut self.panel {
            Some(panel) => &mut panel.fields[field as usize],
            None => &mut self.discarded,
        }
    }
}

impl Panel {
    fn new(settings: &Settings, message: &str) -> Self {
        let mut panel = Self {
            tab: Tab::Computer,
            fields: Default::default(),
            host: None,
            guest: None,
            mic: status(Permission::Microphone),
            lends: None,
            games: games::Games::default(),
            message: message.to_owned(),
        };
        panel.recall(settings);
        panel.write(Field::RobotAddress, ROBOT_ADDRESS);
        panel.write(Field::Name, "Ordinateur");
        panel
    }

    fn write(&mut self, field: Field, words: impl Into<String>) {
        self.fields[field as usize] = TextEdit::new(words);
    }

    fn read(&self, field: Field) -> &str {
        &self.fields[field as usize].text
    }

    pub(super) fn view(&self, s: &Mayoli) -> El {
        let tabs = TABS.iter().fold(
            row()
                .key("tabs")
                .role("tablist")
                .label("Réglages")
                .focus_group()
                .flex_wrap()
                .gap(8.0),
            |tabs, &(tab, key, label)| {
                let open = tab == self.tab;
                let tab = quiet_button(key, label, move |s, _| {
                    s.hush();
                    if let Some(panel) = &mut s.panel {
                        panel.tab = tab;
                    }
                });
                let tab = tab.role("tab").checked(open).controls("choices");
                tabs.child(if open { tab.border(4.0, INK) } else { tab })
            },
        );
        let page = col()
            .key("choices")
            .role("tabpanel")
            .label("Réglages")
            .w_full()
            .items_start()
            .gap(16.0);
        let page = match self.tab {
            Tab::Computer => self.computer(s, page),
            Tab::Robot => self.robot(s, page),
            Tab::Voice => voice::view(s, page),
            Tab::Games => self.games(s, page),
        };
        let mut actions = row().key("actions").flex_wrap().gap(16.0);
        if self.tab == Tab::Computer {
            actions = actions.child(button("save", "Enregistrer", |s, _| s.save_computer()));
        }
        col()
            .key("panel")
            .w_full()
            .h_full()
            .gap(16.0)
            .child(
                col()
                    .key("settings")
                    .w_full()
                    .grow(1.0)
                    .gap(16.0)
                    .scroll(ScrollSpec::default())
                    .child(heading("Réglages de l’adulte"))
                    .child(tabs)
                    .child(page),
            )
            .child(
                paragraph(&self.message)
                    .key("message")
                    .live_region(LiveRegion::Polite)
                    .min_h(24.0),
            )
            .child(actions.child(quiet_button("close", "Fermer", |s, _| s.close_panel())))
    }
}

fn section(title: &'static str) -> El {
    text(title)
        .key(title)
        .role("heading")
        .level(2)
        .font(SUBTITLE)
        .color(INK)
        .wrap()
}

fn line() -> El {
    row().w_full().flex_wrap().center_y().gap(12.0)
}

fn choices<T: Copy + PartialEq + 'static, K: Into<String>>(
    key: impl Into<String>,
    label: &'static str,
    options: impl IntoIterator<Item = (T, K, &'static str)>,
    chosen: T,
    choose: impl Fn(&mut Mayoli, T) + Clone + 'static,
) -> El {
    options.into_iter().fold(
        col()
            .key(key.into())
            .role("radiogroup")
            .label(label)
            .w_full()
            .gap(8.0),
        |group, (value, key, label)| {
            let dot = el().size(12.0, 12.0).radius(6.0);
            let dot = if value == chosen { dot.fill(INK) } else { dot };
            let choose = choose.clone();
            group.child(
                el_button(key, label, INK)
                    .role("radio")
                    .checked(value == chosen)
                    .min_h(44.0)
                    .gap(12.0)
                    .justify_start()
                    .on_press(move |s: &mut Mayoli| {
                        s.hush();
                        choose(s, value);
                    })
                    .child(
                        row()
                            .size(24.0, 24.0)
                            .radius(12.0)
                            .border(2.0, EDGE)
                            .center()
                            .child(dot),
                    )
                    .child(text(label).font(BODY).color(INK).wrap().shrink()),
            )
        },
    )
}
