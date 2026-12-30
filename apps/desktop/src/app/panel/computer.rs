use rune::privacy::{Permission, PermissionStatus, open_privacy_settings, request, status};
use rune::{El, col, row, text, text_input};

use super::super::palette::{EDGE, INK, PAPER, QUIET_INK};
use super::super::{BODY, Mayoli, paragraph, quiet_button};
use super::{Field, LEAVES_HOME, Panel, choices, section};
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

type Host = Option<(Peer, Address)>;

impl Mayoli {
    pub(super) fn save_computer(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        let (host, guest) = match panel.peers(&self.settings) {
            Ok(peers) => peers,
            Err(message) => return self.tell(message),
        };
        self.confirm_adult(move |s| {
            s.change(
                move |settings| (settings.host, settings.guest) = (host, guest),
                |s| {
                    s.close_panel();
                    s.apply();
                },
            );
        });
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
        } else if open_privacy_settings(Permission::Microphone).is_err() {
            self.tell("Ouvrez les réglages de confidentialité du système.");
        }
    }
}

impl Panel {
    pub(super) fn recall(&mut self, settings: &Settings) {
        let (host, address) = settings.host.clone().unzip();
        let identity = |peer: Option<Peer>| peer.map(|p| p.identity.to_string());
        self.host = host.map(|peer| peer.network);
        self.guest = settings.guest.map(|peer| peer.network);
        for (field, words) in [
            (Field::Address, address.map(|a| a.to_string())),
            (Field::HostIdentity, identity(host)),
            (Field::GuestIdentity, identity(settings.guest)),
        ] {
            self.write(field, words.unwrap_or_default());
        }
    }

    fn peers(&self, settings: &Settings) -> Result<(Host, Option<Peer>), &'static str> {
        let peer = |field, network| {
            let identity = Identity::parse(self.read(field))
                .ok_or("Une identité compte 64 chiffres ou lettres de a à f.")?;
            if identity == settings.identity() {
                return Err("Copiez l’identité de l’autre ordinateur, pas celle de celui-ci.");
            }
            Ok(Peer { identity, network })
        };
        let host = match self.host {
            Some(network) => {
                let address = Address::parse(self.read(Field::Address), network)
                    .ok_or("Cette adresse ne convient pas au réseau choisi.")?;
                Some((peer(Field::HostIdentity, network)?, address))
            }
            None => None,
        };
        let guest = self
            .guest
            .map(|network| peer(Field::GuestIdentity, network))
            .transpose()?;
        Ok((host, guest))
    }

    pub(super) fn field(&self, key: &'static str, label: &'static str, field: Field) -> El {
        let input = text_input(&self.fields[field as usize], BODY)
            .key(key)
            .label(label)
            .single_line()
            .color(INK)
            .w_full()
            .on_edit(move |s: &mut Mayoli| s.edit(field));
        let input = match field {
            Field::Password => input.secure(),
            _ => input,
        };
        col()
            .key(format!("{key}-field"))
            .w_full()
            .gap(4.0)
            .child(text(label).font(BODY).color(QUIET_INK).wrap())
            .child(
                row()
                    .w_full()
                    .min_h(48.0)
                    .px(12.0)
                    .center_y()
                    .radius(12.0)
                    .fill(PAPER)
                    .border(2.0, EDGE)
                    .child(input),
            )
    }

    pub(super) fn computer(&self, s: &Mayoli, page: El) -> El {
        let identity = s.settings.identity().to_string();
        let copied = identity.clone();
        let mut page = page
            .child(section("Ordinateur qui comprend la voix"))
            .child(choices(
                "host",
                "Ordinateur qui comprend la voix",
                NETWORKS,
                self.host,
                |s, network| {
                    if let Some(panel) = &mut s.panel {
                        panel.host = network;
                    }
                },
            ));
        if self.host == Some(Network::Tailscale) {
            page = page.child(paragraph(LEAVES_HOME).key("leaves-home"));
        }
        if self.host.is_some() {
            page = page
                .child(self.field("address", "Adresse de l’autre ordinateur", Field::Address))
                .child(self.field(
                    "host-identity",
                    "Identité de l’autre ordinateur",
                    Field::HostIdentity,
                ));
        }
        page = page
            .child(section("Prêter cet ordinateur à un autre"))
            .child(choices(
                "guest",
                "Prêter cet ordinateur à un autre",
                GUESTS,
                self.guest,
                |s, network| {
                    if let Some(panel) = &mut s.panel {
                        panel.guest = network;
                    }
                },
            ));
        if self.guest.is_some() {
            page = page.child(self.field(
                "guest-identity",
                "Identité de l’ordinateur invité",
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
                s.allow_mic();
            }));
        }
        page
    }
}
