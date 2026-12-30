use rune::credentials::{CredentialError, Credentials};
use rune::privacy::{Permission, PermissionStatus, open_privacy_settings, request, status};
use rune::{El, LiveRegion, ScrollSpec, TextEdit, col, el, row, text, text_input};

use super::palette::{EDGE, INK, PAPER, QUIET_INK};
use super::{BODY, Mayoli, SUBTITLE, button, el_button, heading, paragraph, quiet_button};
use crate::settings::{Address, Identity, Network, Peer, Settings};

const NETWORKS: [(Option<Network>, &str, &str); 3] = [
    (None, "host-here", "Cet ordinateur, sans connexion"),
    (
        Some(Network::Lan),
        "host-lan",
        "Un autre ordinateur, sur le réseau de la maison",
    ),
    (
        Some(Network::Tailscale),
        "host-tailscale",
        "Un autre ordinateur, avec Tailscale",
    ),
];
const GUESTS: [(Option<Network>, &str, &str); 3] = [
    (None, "guest-none", "Non"),
    (
        Some(Network::Lan),
        "guest-lan",
        "Oui, sur le réseau de la maison",
    ),
    (
        Some(Network::Tailscale),
        "guest-tailscale",
        "Oui, avec Tailscale",
    ),
];

const UNREADABLE: &str =
    "Les réglages enregistrés sont illisibles. Enregistrez pour les remplacer.";
const NOT_SAVED: &str = "Le trousseau du système a refusé l’enregistrement.";
const LEAVES_HOME: &str =
    "La voix peut quitter la maison. Elle reste chiffrée entre les deux ordinateurs.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Address,
    HostIdentity,
    GuestIdentity,
}

pub(super) struct Panel {
    settings: Settings,
    host: Option<Network>,
    guest: Option<Network>,
    address: TextEdit,
    host_identity: TextEdit,
    guest_identity: TextEdit,
    mic: PermissionStatus,
    message: Option<&'static str>,
}

impl Mayoli {
    pub(super) fn ask_adult(&mut self) {
        self.adult_request += 1;
        let (app, request) = (self.app.clone(), self.adult_request);
        (self.outside.authenticate)(Box::new(move |approved| {
            app.update(move |s, _| match approved {
                _ if s.adult_request != request => {}
                true => s.open_panel(request),
                false => s.notice = Some("Ces réglages sont réservés à un adulte.".to_owned()),
            });
        }));
    }

    fn open_panel(&self, request: u64) {
        let load = |store: &Credentials| match Settings::load(store) {
            Ok(Some(settings)) => Ok((settings, None)),
            Ok(None) => {
                let settings = Settings::default();
                settings.save(store).map(|()| (settings, None))
            }
            Err(CredentialError::Invalid) => Ok((Settings::default(), Some(UNREADABLE))),
            Err(error) => Err(error),
        };
        self.with_store(load, move |s, settings| match settings {
            _ if s.adult_request != request => {}
            Ok((settings, message)) => {
                s.notice = None;
                s.panel = Some(Panel::new(settings, message));
                s.report_visibility();
            }
            Err(_) => {
                s.notice = Some("Le trousseau du système est inaccessible.".to_owned());
            }
        });
    }

    pub(super) fn close_panel(&mut self) {
        self.panel = None;
        self.report_visibility();
    }

    fn save_panel(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        let settings = match panel.read() {
            Ok(settings) => settings,
            Err(message) => {
                panel.message = Some(message);
                return;
            }
        };
        self.with_store(
            move |store| settings.save(store).map(|()| settings),
            |s, saved| match (saved, &mut s.panel) {
                (Ok(settings), _) => {
                    s.close_panel();
                    s.apply(Some(&settings));
                }
                (Err(_), Some(panel)) => panel.message = Some(NOT_SAVED),
                (Err(_), None) => s.notice = Some(NOT_SAVED.to_owned()),
            },
        );
    }

    fn allow_mic(&mut self) {
        if status(Permission::Microphone) == PermissionStatus::NotDetermined {
            let app = self.app.clone();
            request(Permission::Microphone, move |status| {
                app.update(move |s, _| {
                    s.mic_refused = false;
                    if let Some(panel) = &mut s.panel {
                        panel.mic = status;
                    }
                });
            });
        } else if open_privacy_settings(Permission::Microphone).is_err()
            && let Some(panel) = &mut self.panel
        {
            panel.message = Some("Ouvrez les réglages de confidentialité du système.");
        }
    }

    fn edit(&mut self, field: Field) -> &mut TextEdit {
        match &mut self.panel {
            Some(panel) => panel.field(field),
            None => &mut self.discarded,
        }
    }
}

impl Panel {
    fn new(settings: Settings, message: Option<&'static str>) -> Self {
        let (host, address) = settings.host.clone().unzip();
        Self {
            host: host.map(|peer| peer.network),
            guest: settings.guest.map(|peer| peer.network),
            address: TextEdit::new(address.map(|a| a.to_string()).unwrap_or_default()),
            host_identity: identity_text(host),
            guest_identity: identity_text(settings.guest),
            mic: status(Permission::Microphone),
            message,
            settings,
        }
    }

    fn field(&mut self, field: Field) -> &mut TextEdit {
        match field {
            Field::Address => &mut self.address,
            Field::HostIdentity => &mut self.host_identity,
            Field::GuestIdentity => &mut self.guest_identity,
        }
    }

    fn read(&self) -> Result<Settings, &'static str> {
        let host = match self.host {
            Some(network) => {
                let address = Address::parse(&self.address.text, network)
                    .ok_or("Cette adresse ne convient pas au réseau choisi.")?;
                Some((self.peer(&self.host_identity, network)?, address))
            }
            None => None,
        };
        let guest = match self.guest {
            Some(network) => Some(self.peer(&self.guest_identity, network)?),
            None => None,
        };
        let mut settings = self.settings.clone();
        (settings.host, settings.guest) = (host, guest);
        Ok(settings)
    }

    fn peer(&self, identity: &TextEdit, network: Network) -> Result<Peer, &'static str> {
        let identity = Identity::parse(&identity.text)
            .ok_or("Une identité compte 64 chiffres ou lettres de a à f.")?;
        if identity == self.settings.identity() {
            return Err("Copiez l’identité de l’autre ordinateur, pas celle de celui-ci.");
        }
        Ok(Peer { identity, network })
    }

    pub(super) fn view(&self) -> El {
        let identity = self.settings.identity().to_string();
        let copied = identity.clone();
        let mut page = col()
            .key("choices")
            .w_full()
            .grow(1.0)
            .gap(16.0)
            .scroll(ScrollSpec::default())
            .child(section("Ordinateur qui comprend la voix"))
            .child(choices(
                "host",
                "Ordinateur qui comprend la voix",
                &NETWORKS,
                self.host,
                |p, n| {
                    p.host = n;
                },
            ));
        if self.host == Some(Network::Tailscale) {
            page = page.child(paragraph(LEAVES_HOME).key("leaves-home"));
        }
        if self.host.is_some() {
            page = page
                .child(field(
                    "address",
                    "Adresse de l’autre ordinateur",
                    &self.address,
                    Field::Address,
                ))
                .child(field(
                    "host-identity",
                    "Identité de l’autre ordinateur",
                    &self.host_identity,
                    Field::HostIdentity,
                ));
        }
        page = page
            .child(section("Prêter cet ordinateur à un autre"))
            .child(choices(
                "guest",
                "Prêter cet ordinateur à un autre",
                &GUESTS,
                self.guest,
                |p, n| {
                    p.guest = n;
                },
            ));
        if self.guest.is_some() {
            page = page.child(field(
                "guest-identity",
                "Identité de l’ordinateur invité",
                &self.guest_identity,
                Field::GuestIdentity,
            ));
        }
        page = page
            .child(section("Identité de cet ordinateur"))
            .child(paragraph(identity).key("identity").selectable(true))
            .child(quiet_button(
                "copy",
                "Copier l’identité",
                move |_, tx| tx.copy(copied.clone()),
            ))
            .child(section("Micro"))
            .child(
                paragraph(match self.mic {
                    PermissionStatus::Granted => {
                        "Micro autorisé. Il s’ouvre seulement quand Mayoli écoute."
                    }
                    PermissionStatus::NotDetermined => "Micro pas encore autorisé.",
                    PermissionStatus::Unsupported => {
                        "L’autorisation du micro se règle dans le système."
                    }
                    _ => "Micro refusé par le système.",
                })
                .key("mic"),
            );
        if self.mic != PermissionStatus::Granted {
            page = page.child(quiet_button("allow-mic", "Autoriser le micro", |s, _| {
                s.allow_mic()
            }));
        }
        col()
            .key("panel")
            .w_full()
            .h_full()
            .gap(16.0)
            .child(heading("Réglages de l’adulte"))
            .child(page)
            .child(
                paragraph(self.message.unwrap_or_default())
                    .key("message")
                    .live_region(LiveRegion::Polite)
                    .min_h(24.0),
            )
            .child(
                row()
                    .key("actions")
                    .gap(16.0)
                    .child(button("save", "Enregistrer", |s, _| s.save_panel()))
                    .child(quiet_button("close", "Fermer", |s, _| s.close_panel())),
            )
    }
}

fn identity_text(peer: Option<Peer>) -> TextEdit {
    TextEdit::new(peer.map(|p| p.identity.to_string()).unwrap_or_default())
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

fn choices(
    key: &'static str,
    label: &'static str,
    options: &[(Option<Network>, &'static str, &'static str)],
    chosen: Option<Network>,
    choose: fn(&mut Panel, Option<Network>),
) -> El {
    options.iter().fold(
        col().key(key).role("radiogroup").label(label).gap(8.0),
        |group, &(network, key, label)| {
            let dot = el().size(12.0, 12.0).radius(6.0);
            let dot = if network == chosen {
                dot.fill(INK)
            } else {
                dot
            };
            group.child(
                el_button(key, label, INK)
                    .role("radio")
                    .checked(network == chosen)
                    .min_h(44.0)
                    .gap(12.0)
                    .justify_start()
                    .on_press(move |s: &mut Mayoli| {
                        if let Some(panel) = &mut s.panel {
                            choose(panel, network);
                            panel.message = None;
                        }
                    })
                    .child(
                        row()
                            .size(24.0, 24.0)
                            .radius(12.0)
                            .border(2.0, EDGE)
                            .center()
                            .child(dot),
                    )
                    .child(text(label).font(BODY).color(INK).wrap()),
            )
        },
    )
}

fn field(key: &'static str, label: &'static str, edit: &TextEdit, field: Field) -> El {
    col()
        .key(format!("{key}-field"))
        .w_full()
        .gap(4.0)
        .child(text(label).font(BODY).color(QUIET_INK))
        .child(
            row()
                .w_full()
                .h(48.0)
                .px(12.0)
                .center_y()
                .radius(12.0)
                .fill(PAPER)
                .border(2.0, EDGE)
                .child(
                    text_input(edit, BODY)
                        .key(key)
                        .label(label)
                        .single_line()
                        .color(INK)
                        .w_full()
                        .on_edit(move |s: &mut Mayoli| s.edit(field)),
                ),
        )
}
