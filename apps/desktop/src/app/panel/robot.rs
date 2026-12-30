use mayoli_host::link::control::{Code, Done, Identity, Request, Status};
use mayoli_modules::Target;
use rune::{El, LiveRegion};
use zeroize::Zeroizing;

use super::super::companion::{Reach, Sending};
use super::super::{Mayoli, button, paragraph, quiet_button};
use super::{Field, LEAVES_HOME, Panel, choices, line, section};
use crate::settings::{Address, Network, Planned, Robot};

pub(super) const FIRST_ADDRESS: &str = "192.168.4.1";

const ROLES: [(Option<Network>, &str, &str); 3] = [
    (None, "join-adult", "Régler Mayoli"),
    (
        Some(Network::Lan),
        "join-lan",
        "Prêter seulement sa voix et son IA, sur le réseau de la maison",
    ),
    (
        Some(Network::Tailscale),
        "join-tailscale",
        "Prêter seulement sa voix et son IA, avec Tailscale",
    ),
];
const ROUTES: [(Network, &str, &str); 2] = [
    (
        Network::Lan,
        "lan",
        "Réseau de la maison, même sans Internet",
    ),
    (Network::Tailscale, "tailscale", "Tailscale"),
];

impl Mayoli {
    fn meet(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        let Some(address) = Address::private(panel.read(Field::RobotAddress)) else {
            return self.tell("Cette adresse n’appartient pas à un réseau privé.");
        };
        let Some(code) = Code::parse(panel.read(Field::Code)) else {
            return self.tell("Un code compte 12 chiffres ou lettres.");
        };
        let serves = panel.joins_as_host;
        panel.write(Field::Code, "");
        self.confirm_adult(move |s| s.meet_robot(address, code, serves));
    }

    fn join_wifi(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        let name = panel.read(Field::Wifi).trim().to_owned();
        let password = Zeroizing::new(panel.read(Field::Password).to_owned());
        if name.is_empty() {
            return self.tell("Indiquez le nom du Wi-Fi.");
        }
        panel.write(Field::Password, "");
        self.order(Request::JoinWifi { name, password }, |s, done| {
            let Done::Joined(address) = done else { return };
            let Some(address) = Address::private(&address) else {
                return s.tell("Mayoli a donné une adresse inutilisable.");
            };
            s.change(
                |settings| {
                    if let Some(robot) = &mut settings.robot {
                        robot.address = address;
                    }
                },
                |s| {
                    s.tell("Mayoli rejoint la maison. Reconnectez cet ordinateur au même Wi-Fi.");
                },
            );
        });
    }

    fn order_as_adult(&mut self, request: Request) {
        self.confirm_adult(|s| s.order(request, |_, _| {}));
    }

    fn authorize(&mut self, host: Identity, network: Network, revision: u64) {
        let request = Request::Authorize {
            host,
            network,
            revision,
        };
        let here = host == self.settings.identity();
        self.confirm_adult(move |s| {
            s.order(request, move |s, _| {
                let robot = s.settings.robot.as_ref();
                if here && robot.is_some_and(|robot| robot.serves.is_none()) {
                    s.serve(network);
                }
            });
        });
    }

    fn serve(&self, network: Network) {
        self.change(
            move |settings| {
                if let Some(robot) = &mut settings.robot {
                    robot.serves = Some(network);
                }
            },
            |_| {},
        );
    }

    fn forget_robot(&mut self) {
        self.confirm_adult(|s| {
            s.change(
                |settings| {
                    settings.robot = None;
                    settings.planned.clear();
                },
                |_| {},
            );
        });
    }

    fn planned_name(&self, planned: &Planned) -> String {
        match planned {
            Planned::RemoveDevice(device) => format!("Retirer l’appareil {}", device.short()),
            Planned::Revoke { host, network } => {
                let route = match network {
                    Network::Lan => "réseau de la maison",
                    Network::Tailscale => "Tailscale",
                };
                format!("Retirer le trajet {route} de l’hôte {}", host.short())
            }
            Planned::Install { game, replaces } => {
                let verb = if replaces.is_some() {
                    "Remplacer"
                } else {
                    "Installer"
                };
                match self.outside.library.find(game) {
                    Some(package) => {
                        let manifest = package.manifest();
                        format!(
                            "{verb} « {} », version {}",
                            manifest.title, manifest.version
                        )
                    }
                    None => format!("{verb} un jeu"),
                }
            }
            Planned::Remove { id, .. } => {
                let games = self
                    .companion
                    .status
                    .iter()
                    .flat_map(|status| &status.games);
                let title = games.into_iter().find(|game| game.id == *id);
                format!("Retirer « {} »", title.map_or(id, |game| &game.title))
            }
        }
    }

    pub(super) fn planned(&self, mut page: El) -> El {
        if self.settings.planned.is_empty() {
            return page;
        }
        let near = self.companion.near();
        let playing = near.is_some_and(|status| status.playing);
        let mut planned = self.settings.planned.iter();
        let held = planned.find_map(|planned| self.companion.holds_back(planned));
        page = page.child(section("Changements en attente")).child(
            paragraph(held.unwrap_or(if playing {
                "Hôte déjà occupé. Un changement de jeu attend la fin de la partie."
            } else {
                "Mayoli les vérifie et les applique dès qu’il répond."
            }))
            .key("planned-state")
            .live_region(LiveRegion::Polite),
        );
        for (index, planned) in self.settings.planned.iter().enumerate() {
            let name = self.planned_name(planned);
            let (cancelled, forced) = (planned.clone(), planned.clone());
            let mut row = line().child(paragraph(&name).key(format!("planned-{index}")));
            if self.companion.sending == Some(Sending::Change(planned.clone())) {
                let sent = paragraph("Envoi en cours…").key(format!("sending-{index}"));
                page = page.child(row.child(sent));
                continue;
            }
            row = row.child(
                quiet_button(format!("cancel-{index}"), "Annuler", move |s, _| {
                    s.cancel(cancelled.clone());
                })
                .label(format!("Annuler : {name}")),
            );
            if playing && planned.ends_a_game() && self.companion.holds_back(planned).is_none() {
                row = row.child(
                    quiet_button(
                        format!("force-{index}"),
                        "Arrêter et appliquer",
                        move |s, _| {
                            let planned = forced.clone();
                            s.confirm_adult(|s| s.carry_out(planned, true));
                        },
                    )
                    .label(format!("Arrêter la partie et appliquer : {name}")),
                );
            }
            page = page.child(row);
        }
        page
    }
}

impl Panel {
    pub(super) fn robot(&self, s: &Mayoli, page: El) -> El {
        match &s.settings.robot {
            None => self.stranger(s, page),
            Some(robot) if !robot.adult => page
                .child(section("Hôte invité"))
                .child(
                    paragraph(match s.companion.attended {
                        None => "Recherche de Mayoli…",
                        Some(true) => "Cet ordinateur est relié au robot et comprend sa voix.",
                        Some(false) => {
                            "Le robot ne répond pas à cet ordinateur. Vérifiez qu’il est allumé, qu’il a cet ordinateur comme hôte et que ce trajet est autorisé."
                        }
                    })
                    .key("robot-state")
                    .live_region(LiveRegion::Polite),
                )
                .child(paragraph(match robot.serves {
                    Some(Network::Tailscale) => "Trajet : Tailscale.",
                    _ => "Trajet : réseau de la maison.",
                }))
                .child(paragraph("Cet ordinateur ne peut pas régler le robot.").key("guest"))
                .child(forget_button()),
            Some(robot) => self.companion(s, robot, page),
        }
    }

    fn stranger(&self, s: &Mayoli, page: El) -> El {
        let mut page = page
            .child(section("Associer Mayoli"))
            .child(paragraph(
                "1. Faites le geste d’association sur le robot. Il affiche un code valable deux minutes.",
            ))
            .child(paragraph(
                "2. La première fois, connectez cet ordinateur au Wi-Fi temporaire affiché par le robot, avec son mot de passe. Ensuite, restez sur le Wi-Fi de la maison et copiez l’adresse affichée.",
            ))
            .child(paragraph("3. Copiez le code. Il sert une seule fois."))
            .child(self.field("robot-address", "Adresse du robot", Field::RobotAddress))
            .child(self.field("code", "Code affiché ou reçu", Field::Code))
            .child(choices(
                "role",
                "Rôle de cet ordinateur",
                ROLES,
                self.joins_as_host,
                |s, serves| {
                    if let Some(panel) = &mut s.panel {
                        panel.joins_as_host = serves;
                    }
                },
            ));
        if self.joins_as_host == Some(Network::Tailscale) {
            page = page.child(paragraph(LEAVES_HOME).key("leaves-home"));
        }
        page.child(if s.companion.meeting {
            paragraph("Connexion à Mayoli…").key("meeting")
        } else {
            button("meet", "Associer", |s, _| s.meet())
        })
    }

    fn companion(&self, s: &Mayoli, robot: &Robot, page: El) -> El {
        let mut page = page.child(section("Mayoli")).child(
            paragraph(match s.companion.reach {
                None => "Recherche de Mayoli…",
                Some(Reach::Near) => "Mayoli répond.",
                Some(Reach::Away) => "Mayoli ne répond pas. Les changements attendent son retour.",
                Some(Reach::Stranger) => {
                    "Mayoli n’autorise pas cet ordinateur. Un appareil déjà autorisé doit l’accepter. Après un refus ou deux minutes, oubliez ce robot et refaites l’association."
                }
            })
            .key("robot-state")
            .live_region(LiveRegion::Polite),
        );
        let known = s.companion.status.as_deref();
        if let Some(status) = known.filter(|_| s.companion.reach != Some(Reach::Stranger)) {
            if !status.home {
                page = self.wifi(page);
            }
            page = devices(s, status, page);
            page = host(s, robot, status, page);
            page = listening(s, status, page);
            page = comfort(s, status, page);
        }
        s.planned(page).child(forget_button())
    }

    fn wifi(&self, page: El) -> El {
        page.child(section("Wi-Fi de la maison"))
            .child(paragraph(
                "Mayoli quitte son Wi-Fi temporaire et rejoint celui de la maison.",
            ))
            .child(self.field("wifi", "Nom du Wi-Fi", Field::Wifi))
            .child(self.field("password", "Mot de passe du Wi-Fi", Field::Password))
            .child(button("join-wifi", "Rejoindre", |s, _| s.join_wifi()))
    }
}

fn forget_button() -> El {
    quiet_button("forget-robot", "Oublier ce robot", |s, _| s.forget_robot())
}

fn devices(s: &Mayoli, status: &Status, mut page: El) -> El {
    page = page.child(section("Appareils autorisés"));
    for &device in &status.devices {
        let short = device.short();
        if device == s.settings.identity() {
            page = page.child(paragraph("Cet ordinateur").key("this-device"));
            continue;
        }
        let row = line().child(paragraph(format!("Appareil {short}")));
        let removal = Planned::RemoveDevice(device);
        page = page.child(if s.settings.planned.contains(&removal) {
            row.child(paragraph("Retrait en attente").key(format!("leaving-{short}")))
        } else {
            row.child(
                quiet_button(format!("remove-{short}"), "Retirer", move |s, _| {
                    s.plan(removal.clone());
                })
                .label(format!("Retirer l’appareil {short}")),
            )
        });
    }
    match status.asking {
        Some(device) => page
            .child(
                paragraph(format!(
                    "Un nouvel appareil demande l’accès. Comparez son identité : {device}"
                ))
                .key("asking")
                .live_region(LiveRegion::Polite),
            )
            .child(
                line()
                    .child(button("accept", "Accepter", move |s, _| {
                        s.order_as_adult(Request::Accept(device));
                    }))
                    .child(quiet_button("dismiss", "Refuser", move |s, _| {
                        s.order_as_adult(Request::Dismiss(device));
                    })),
            ),
        None => page.child(paragraph(
            "Pour ajouter un appareil, refaites le geste d’association et copiez le code dessus.",
        )),
    }
}

fn host(s: &Mayoli, robot: &Robot, status: &Status, mut page: El) -> El {
    let this = s.settings.identity();
    let name = match status.host {
        Some(host) if host == this => "cet ordinateur".to_owned(),
        Some(host) => format!("ordinateur {}", host.short()),
        None => "aucun".to_owned(),
    };
    page = page
        .child(section("Hôte actif"))
        .child(paragraph(format!("Hôte actif : {name}")).key("robot-host"));
    let mut choice = line();
    if status.host != Some(this) {
        choice = choice.child(quiet_button(
            "choose-host",
            "Choisir cet ordinateur",
            move |s, _| s.order_as_adult(Request::SelectHost(this)),
        ));
    }
    page = page.child(choice.child(quiet_button(
        "invite-host",
        "Inviter un autre ordinateur",
        |s, _| {
            s.confirm_adult(|s| {
                s.order(Request::InviteHost, |s, done| {
                    if let Done::Invited(code) = done {
                        s.companion.invitation = Some(code);
                    }
                });
            });
        },
    )));
    if let Some(code) = &s.companion.invitation {
        page = page.child(
            paragraph(format!(
                "Sur l’autre ordinateur, ouvrez « Robot ». Copiez l’adresse {} et ce code, puis choisissez de prêter seulement sa voix et son IA. Le code sert une fois, pendant deux minutes.",
                robot.address
            ))
            .key("invitation")
            .selectable(true)
            .live_region(LiveRegion::Polite),
        )
        .child(paragraph(code.to_string()).key("invitation-code").selectable(true));
    }
    let Some(host) = status.host else { return page };
    page = page.child(section("Trajets de la voix"));
    let revision = status.revision;
    for (network, key, name) in ROUTES {
        let allowed = status.networks.contains(&network);
        let withdrawal = Planned::Revoke { host, network };
        let leaving = s.settings.planned.contains(&withdrawal);
        let state = match (leaving, allowed) {
            (true, _) => "retrait en attente",
            (_, true) => "autorisé",
            _ => "non autorisé",
        };
        let mut row =
            line().child(paragraph(format!("{name} : {state}")).key(format!("route-{key}")));
        if allowed && !leaving {
            if host == this && robot.serves != Some(network) {
                row = row.child(
                    quiet_button(format!("use-{key}"), "Utiliser", move |s, _| {
                        s.confirm_adult(move |s| s.serve(network));
                    })
                    .label(format!("Utiliser : {name}")),
                );
            }
            row = row.child(
                quiet_button(format!("revoke-{key}"), "Retirer", move |s, _| {
                    s.plan(withdrawal.clone());
                })
                .label(format!("Retirer : {name}")),
            );
        } else if !leaving {
            row = row.child(
                quiet_button(format!("allow-{key}"), "Autoriser", move |s, _| {
                    s.authorize(host, network, revision);
                })
                .label(format!("Autoriser : {name}")),
            );
        }
        page = page.child(row);
    }
    page.child(paragraph(format!("Avec Tailscale : {LEAVES_HOME}")).key("leaves-home"))
}

fn listening(s: &Mayoli, status: &Status, mut page: El) -> El {
    let near = s.companion.near().is_some();
    let this = Some(s.settings.identity());
    let astray = status.host == this && s.companion.attended == Some(false);
    page = page
        .child(section("Écoute"))
        .child(
            paragraph(if status.networks.is_empty() {
                "Micro non autorisé. Autorisez d’abord un trajet."
            } else {
                "Micro autorisé pour l’hôte actif. Il s’ouvre seulement pendant un jeu."
            })
            .key("robot-mic"),
        )
        .child(
            paragraph(match (near, status.listening) {
                (false, _) => "Écoute inconnue : Mayoli ne répond pas.",
                (_, true) => "Mayoli écoute.",
                _ => "Micro coupé en ce moment.",
            })
            .key("robot-listening")
            .live_region(LiveRegion::Polite),
        )
        .child(
            paragraph(match (&status.answering, &status.trouble) {
                _ if !near => String::new(),
                (Some(Network::Lan), _) => "Hôte relié par le réseau de la maison.".to_owned(),
                (Some(Network::Tailscale), _) => "Hôte relié par Tailscale.".to_owned(),
                (_, Some(trouble)) => format!("{trouble}."),
                _ if astray => {
                    "Aucun hôte relié. Cet ordinateur ne joint pas Mayoli par le trajet utilisé."
                        .to_owned()
                }
                _ => "Aucun hôte relié.".to_owned(),
            })
            .key("robot-answering"),
        );
    if status.incident {
        page = page
            .child(
                paragraph("La voix est coupée après un incident. Vérifiez l’hôte et les trajets.")
                    .key("robot-incident")
                    .live_region(LiveRegion::Polite),
            )
            .child(quiet_button("restore", "Rétablir la voix", |s, _| {
                s.order_as_adult(Request::RestoreProtection);
            }));
    }
    page.child(if s.companion.testing {
        paragraph("Essai en cours…").key("robot-testing")
    } else {
        quiet_button("robot-test", "Tester", |s, _| s.test_robot())
            .description("Une phrase d’essai suit le trajet réel. Le micro reste coupé.")
    })
}

fn comfort(s: &Mayoli, status: &Status, page: El) -> El {
    let reduced = status.reduced_motion;
    let state = if reduced { "oui" } else { "non" };
    let library = &s.outside.library;
    let current = status.notices >= library.registry(Target::K151).revision();
    page.child(section("Mouvements et rappels"))
        .child(
            quiet_button(
                "reduce-motion",
                format!("Réduire les animations : {state}"),
                move |s, _| s.order(Request::ReduceMotion(!reduced), |_, _| {}),
            )
            .label("Réduire les animations")
            .role("switch")
            .checked(reduced),
        )
        .child(
            paragraph(if current {
                "Rappels de sécurité : à jour."
            } else {
                "Rappels de sécurité : en attente. Mayoli les reçoit dès qu’il répond."
            })
            .key("robot-recalls")
            .live_region(LiveRegion::Polite),
        )
}
