use mayoli_modules::Hex;
use mayoli_setup::adult::{Change, Command, Pairing, Plan, Reach, RobotView};
use mayoli_setup::{Network, Status, Trial};
use rune::{El, LiveRegion};

use super::super::companion::plans;
use super::super::{Mayoli, button, paragraph, quiet_button};
use super::{Field, LEAVES_HOME, Panel, choices, line, section};
use crate::robot::{host_sentence, sentence};
use crate::settings::{Address, Identity, Loan};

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
const NOT_PRIVATE: &str = "Cette adresse n’appartient pas à un réseau privé.";

impl Mayoli {
    fn meet(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        let Some(address) = Address::private(panel.read(Field::RobotAddress)) else {
            return self.tell(NOT_PRIVATE);
        };
        let digits = panel.read(Field::Code).chars();
        let code: String = digits.filter(char::is_ascii_digit).collect();
        if code.len() != 6 {
            return self.tell("Un code compte 6 chiffres.");
        }
        let name = panel.read(Field::Name).trim().to_owned();
        if name.is_empty() {
            return self.tell("Donnez un nom à cet ordinateur.");
        }
        panel.write(Field::Code, "");
        match panel.lends {
            None => self.pair(&address, code, name),
            Some(network) => self.confirm_adult(move |s| {
                s.change(|_| {}, move |s| s.lend(address, network, code, name));
            }),
        }
    }

    fn join_wifi(&mut self, robot: Hex) {
        let Some(panel) = &mut self.panel else { return };
        let ssid = panel.read(Field::Wifi).trim().to_owned();
        let password = panel.read(Field::Password).to_owned();
        if ssid.is_empty() {
            return self.tell("Indiquez le nom du Wi-Fi.");
        }
        panel.write(Field::Password, "");
        self.order(Command::SetWifi {
            robot,
            ssid,
            password,
        });
    }

    fn find_robot(&mut self, robot: Hex) {
        let Some(panel) = &self.panel else { return };
        match Address::private(panel.read(Field::RobotAddress)) {
            Some(address) => self.order(Command::SetAddress {
                robot,
                address: address.to_string(),
            }),
            None => self.tell(NOT_PRIVATE),
        }
    }

    fn end_loan(&mut self) {
        self.confirm_adult(|s| s.change(|settings| settings.loan = None, |_| {}));
    }

    pub(super) fn planned(&self, robot: &RobotView, mut page: El) -> El {
        if robot.changes.is_empty() {
            return page;
        }
        let near = self.companion.near();
        let playing = near.is_some_and(|status| status.playing);
        let held = near.is_some_and(|status| status.alert)
            && plans(robot, |plan| matches!(plan, Plan::Install { .. }));
        page = page.child(section("Changements en attente")).child(
            paragraph(if held {
                "La voix est coupée après un incident. Rétablissez-la dans « Robot », puis réessayez."
            } else if playing {
                "Hôte déjà occupé. Un changement de jeu attend la fin de la partie."
            } else {
                "Mayoli les vérifie et les applique dès qu’il répond."
            })
            .key("planned-state")
            .live_region(LiveRegion::Polite),
        );
        for (index, change) in robot.changes.iter().enumerate() {
            page = page.child(waiting(robot.key, index, change, playing));
        }
        page
    }
}

fn waiting(robot: Hex, index: usize, change: &Change, playing: bool) -> El {
    let name = match &change.plan {
        Plan::Install {
            title,
            version,
            expected,
            ..
        } => {
            let verb = expected.map_or("Installer", |_| "Remplacer");
            format!("{verb} « {title} », version {version}")
        }
        Plan::RemoveGame { title, .. } => format!("Retirer « {title} »"),
        Plan::Revoke {
            network: Network::Lan,
            ..
        } => "Retirer le trajet réseau de la maison".to_owned(),
        Plan::Revoke { .. } => "Retirer le trajet Tailscale".to_owned(),
        Plan::RemoveDevice { name, .. } => format!("Retirer l’appareil « {name} »"),
    };
    let id = change.id;
    let ends_a_game = matches!(change.plan, Plan::Install { .. } | Plan::RemoveGame { .. });
    let mut row = line()
        .key(format!("change-{id}"))
        .child(paragraph(&name).key(format!("planned-{index}")));
    if let Some(trouble) = change.trouble {
        row = row.child(paragraph(sentence(trouble)).key(format!("refused-{index}")));
    }
    let cancel = Command::Cancel { robot, change: id };
    row = row.child(
        order(format!("cancel-{index}"), "Annuler", cancel).label(format!("Annuler : {name}")),
    );
    let apply = |stop| Command::Apply {
        robot,
        change: id,
        stop,
    };
    if playing && ends_a_game {
        row.child(
            order(
                format!("force-{index}"),
                "Arrêter et appliquer",
                apply(true),
            )
            .label(format!("Arrêter la partie et appliquer : {name}")),
        )
    } else if change.trouble.is_some() {
        row.child(
            order(format!("retry-{index}"), "Réessayer", apply(false))
                .label(format!("Réessayer : {name}")),
        )
    } else {
        row
    }
}

fn order(key: impl Into<String>, label: impl Into<String>, command: Command) -> El {
    quiet_button(key, label, move |s, _| s.order(command.clone()))
}

impl Panel {
    pub(super) fn robot(&self, s: &Mayoli, page: El) -> El {
        match (&s.settings.loan, s.companion.robot()) {
            (Some(loan), _) => lent(s, loan, page),
            (None, Some(robot)) => self.companion(s, robot, page),
            (None, None) => self.stranger(s, page),
        }
    }

    fn stranger(&self, s: &Mayoli, page: El) -> El {
        let mut page = page
            .child(section("Associer Mayoli"))
            .child(paragraph(
                "1. Faites le geste d’association sur le robot. Il affiche un code valable deux minutes.",
            ))
            .child(paragraph(
                "2. La première fois, connectez cet ordinateur au Wi-Fi temporaire affiché par le robot, avec son mot de passe, et gardez l’adresse proposée. Ensuite, restez sur le Wi-Fi de la maison et copiez l’adresse donnée par un appareil déjà autorisé.",
            ))
            .child(paragraph("3. Copiez le code. Il sert une seule fois."))
            .child(self.field("robot-address", "Adresse du robot", Field::RobotAddress))
            .child(self.field("code", "Code à 6 chiffres", Field::Code))
            .child(self.field("name", "Nom de cet ordinateur", Field::Name))
            .child(choices(
                "role",
                "Rôle de cet ordinateur",
                ROLES,
                self.lends,
                |s, network| {
                    if let Some(panel) = &mut s.panel {
                        panel.lends = network;
                    }
                },
            ));
        if self.lends == Some(Network::Tailscale) {
            page = page.child(paragraph(LEAVES_HOME).key("leaves-home"));
        }
        let pairing = s.companion.pairing();
        let state = match pairing {
            _ if s.companion.joining => {
                "Connexion à Mayoli. Acceptez cet ordinateur depuis un appareil déjà autorisé."
            }
            Some(Pairing::Connecting) => "Connexion à Mayoli…",
            Some(Pairing::Waiting) => "Acceptez cet ordinateur depuis un appareil déjà autorisé.",
            Some(Pairing::Failed(trouble)) => sentence(trouble),
            Some(Pairing::Joined(_)) | None => "",
        };
        page = page.child(
            paragraph(state)
                .key("meeting")
                .live_region(LiveRegion::Polite),
        );
        match pairing {
            _ if s.companion.joining => page,
            Some(Pairing::Connecting | Pairing::Waiting) => {
                page.child(order("leave-meeting", "Annuler", Command::ClosePairing))
            }
            _ => page.child(button("meet", "Associer", |s, _| s.meet())),
        }
    }

    fn companion(&self, s: &Mayoli, robot: &RobotView, page: El) -> El {
        let key = robot.key;
        let mut page = page.child(section("Mayoli")).child(
            paragraph(match robot.reach {
                Reach::Searching => "Recherche de Mayoli…",
                Reach::Online => "Mayoli répond.",
                Reach::Offline => "Mayoli ne répond pas. Les changements attendent son retour.",
                Reach::Removed => {
                    "Mayoli n’autorise plus cet ordinateur. Oubliez ce robot, puis refaites l’association."
                }
            })
            .key("robot-state")
            .live_region(LiveRegion::Polite),
        );
        if robot.reach == Reach::Offline {
            page = page
                .child(self.field("robot-address", "Adresse du robot", Field::RobotAddress))
                .child(quiet_button(
                    "find-robot",
                    "Utiliser cette adresse",
                    move |s, _| s.find_robot(key),
                ));
        }
        let known = robot.status.as_ref();
        if let Some(status) = known.filter(|_| robot.reach != Reach::Removed) {
            if status.address.is_none() {
                page = self.wifi(key, page);
            }
            page = devices(robot, status, page);
            page = host(robot, status, page);
            page = listening(s, robot, status, page);
            page = comfort(robot, status, page);
        }
        s.planned(robot, page).child(order(
            "forget-robot",
            "Oublier ce robot",
            Command::Forget { robot: key },
        ))
    }

    fn wifi(&self, robot: Hex, page: El) -> El {
        page.child(section("Wi-Fi de la maison"))
            .child(
                paragraph("Mayoli quitte son Wi-Fi temporaire et rejoint celui de la maison.")
                    .key("wifi-purpose"),
            )
            .child(self.field("wifi", "Nom du Wi-Fi", Field::Wifi))
            .child(self.field("password", "Mot de passe du Wi-Fi", Field::Password))
            .child(button("join-wifi", "Rejoindre", move |s, _| {
                s.join_wifi(robot);
            }))
    }
}

fn lent(s: &Mayoli, loan: &Loan, page: El) -> El {
    page.child(section("Hôte invité"))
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
        .child(paragraph(match loan.network {
            Network::Lan => "Trajet : réseau de la maison.",
            Network::Tailscale => "Trajet : Tailscale.",
        }))
        .child(paragraph("Cet ordinateur ne peut pas régler le robot.").key("guest"))
        .child(quiet_button("forget-robot", "Oublier ce robot", |s, _| {
            s.end_loan();
        }))
}

fn removal(robot: &RobotView, device: u16, name: &str) -> El {
    if plans(
        robot,
        |plan| matches!(plan, Plan::RemoveDevice { device: other, .. } if *other == device),
    ) {
        return paragraph("Retrait en attente").key(format!("leaving-{device}"));
    }
    let remove = Command::RemoveDevice {
        robot: robot.key,
        device,
    };
    order(format!("remove-{device}"), "Retirer", remove).label(format!("Retirer « {name} »"))
}

fn devices(robot: &RobotView, status: &Status, mut page: El) -> El {
    page = page.child(section("Appareils autorisés"));
    for device in status.devices.iter().filter(|device| device.controller) {
        page = page.child(if robot.me == Some(device.id) {
            paragraph(format!("{} (cet ordinateur)", device.name)).key("this-device")
        } else {
            line()
                .key(format!("controller-{}", device.id))
                .child(paragraph(&device.name).key(format!("device-{}", device.id)))
                .child(removal(robot, device.id, &device.name))
        });
    }
    let Some(candidate) = &status.candidate else {
        return page.child(
            paragraph(
                "Pour ajouter un appareil, refaites le geste d’association et copiez le code dessus.",
            )
            .key("add-device"),
        );
    };
    let request = if candidate.controller {
        "demande à régler Mayoli"
    } else {
        "demande à comprendre la voix, sans régler Mayoli"
    };
    let (robot, key) = (robot.key, candidate.key);
    page.child(
        paragraph(format!(
            "« {} » {request}. Acceptez-le seulement si vous venez d’y copier le code. Identité : {}",
            candidate.name,
            Identity::from(key)
        ))
        .key("asking")
        .live_region(LiveRegion::Polite),
    )
    .child(
        line()
            .key("answers")
            .child(button("accept", "Accepter", move |s, _| {
                s.order(Command::Approve { robot, key });
            }))
            .child(order("dismiss", "Refuser", Command::Refuse { robot, key })),
    )
}

fn host(robot: &RobotView, status: &Status, mut page: El) -> El {
    let key = robot.key;
    let active = status
        .host
        .and_then(|id| status.devices.iter().find(|device| device.id == id));
    let name = match active {
        Some(host) if robot.me == Some(host.id) => "cet ordinateur",
        Some(host) => &host.name,
        None => "aucun",
    };
    page = page
        .child(section("Hôte actif"))
        .child(paragraph(format!("Hôte actif : {name}")).key("robot-host"));
    let mut choice = line().key("host-choice");
    if let Some(host) = active.filter(|host| !host.controller) {
        choice = choice.child(removal(robot, host.id, &host.name));
    }
    if let Some(device) = robot.me.filter(|me| status.host != Some(*me)) {
        choice = choice.child(order(
            "choose-host",
            "Choisir cet ordinateur",
            Command::SelectHost { robot: key, device },
        ));
    }
    page = page.child(choice.child(order(
        "invite-host",
        "Inviter un autre ordinateur",
        Command::InviteHost { robot: key },
    )));
    if let Some(invitation) = &status.invitation {
        let address = status.address.as_ref().unwrap_or(&robot.address);
        page = page
            .child(
                paragraph(format!(
                    "Sur l’autre ordinateur, ouvrez « Robot ». Copiez l’adresse {address} et ce code, puis choisissez de prêter seulement sa voix et son IA. Le code sert une fois, pendant deux minutes. Acceptez ensuite cet ordinateur ici."
                ))
                .key("invitation")
                .selectable(true)
                .live_region(LiveRegion::Polite),
            )
            .child(
                paragraph(&invitation.code)
                    .key("invitation-code")
                    .selectable(true),
            );
    }
    let Some(host) = status.host else { return page };
    page = page.child(section("Trajets de la voix"));
    for (network, route, name) in ROUTES {
        let allowed = status.routes.allows(network);
        let leaving = plans(robot, |plan| *plan == Plan::Revoke { host, network });
        let state = match (leaving, allowed) {
            (true, _) => "retrait en attente",
            (_, true) => "autorisé",
            _ => "non autorisé",
        };
        let row =
            line().child(paragraph(format!("{name} : {state}")).key(format!("route-{route}")));
        page = page.child(if leaving {
            row
        } else if allowed {
            let revoke = Command::Revoke {
                robot: key,
                host,
                network,
            };
            row.child(
                order(format!("revoke-{route}"), "Retirer", revoke)
                    .label(format!("Retirer : {name}")),
            )
        } else {
            let authorize = Command::Authorize {
                robot: key,
                host,
                network,
                revision: status.revision,
            };
            row.child(
                order(format!("allow-{route}"), "Autoriser", authorize)
                    .label(format!("Autoriser : {name}")),
            )
        });
    }
    page.child(paragraph(format!("Avec Tailscale : {LEAVES_HOME}")).key("leaves-home"))
}

fn listening(s: &Mayoli, robot: &RobotView, status: &Status, mut page: El) -> El {
    let near = s.companion.near().is_some();
    let here = status.host.is_some() && status.host == robot.me;
    let granted = status.routes.lan || status.routes.tailscale;
    page = page
        .child(section("Écoute"))
        .child(
            paragraph(if granted {
                "Micro autorisé pour l’hôte actif. Il s’ouvre seulement pendant un jeu."
            } else {
                "Micro non autorisé. Autorisez d’abord un trajet."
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
            paragraph(match (status.answering, status.host_trouble) {
                _ if !near => "",
                (Some(Network::Lan), _) => "Hôte relié par le réseau de la maison.",
                (Some(Network::Tailscale), _) => "Hôte relié par Tailscale.",
                (_, Some(trouble)) => host_sentence(trouble),
                _ if here && s.companion.attended == Some(false) => {
                    "Aucun hôte relié. Cet ordinateur ne joint pas Mayoli par les trajets autorisés."
                }
                _ => "Aucun hôte relié.",
            })
            .key("robot-answering"),
        );
    if status.alert {
        page = page
            .child(
                paragraph("La voix est coupée après un incident. Vérifiez l’hôte et les trajets.")
                    .key("robot-incident")
                    .live_region(LiveRegion::Polite),
            )
            .child(order(
                "restore",
                "Rétablir la voix",
                Command::RestoreProtection { robot: robot.key },
            ));
    }
    let trial = match status.trial {
        Some(Trial::Running) => "Essai en cours…",
        Some(Trial::Passed) => "L’hôte du robot a répondu à la phrase d’essai.",
        Some(Trial::Failed(trouble)) => host_sentence(trouble),
        None => "",
    };
    page = page.child(
        paragraph(trial)
            .key("robot-trial")
            .live_region(LiveRegion::Polite),
    );
    if status.trial == Some(Trial::Running) {
        return page;
    }
    page.child(
        order(
            "robot-test",
            "Tester",
            Command::Rehearse { robot: robot.key },
        )
        .description("Une phrase d’essai suit le trajet réel. Le micro reste coupé."),
    )
}

fn comfort(robot: &RobotView, status: &Status, page: El) -> El {
    let state = if status.calm { "oui" } else { "non" };
    let calm = Command::SetCalm {
        robot: robot.key,
        calm: !status.calm,
    };
    page.child(section("Mouvements et rappels"))
        .child(
            order(
                "reduce-motion",
                format!("Réduire les animations : {state}"),
                calm,
            )
            .label("Réduire les animations")
            .role("switch")
            .checked(status.calm),
        )
        .child(
            paragraph(if robot.recall_pending {
                "Rappels de sécurité : en attente. Mayoli les reçoit dès qu’il répond."
            } else {
                "Rappels de sécurité : à jour."
            })
            .key("robot-recalls")
            .live_region(LiveRegion::Polite),
        )
}
