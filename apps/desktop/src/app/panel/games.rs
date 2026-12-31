use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use mayoli_core::{Difficulty, TargetCapabilities, questions_for_difficulty_count};
use mayoli_modules::quiz::Settings;
use mayoli_modules::{Block, Error, Hex, MAX_FILE_BYTES, Package, Target};
use mayoli_setup::Installed;
use mayoli_setup::adult::{Command, Plan, RobotView, Sheet};
use rune::{El, FileDialogOptions, Tx, col, text};

use super::super::companion::plans;
use super::super::palette::INK;
use super::super::{BUTTON, Mayoli, button, paragraph, quiet_button};
use super::{Panel, choices, line, section};
use crate::library::{self, LIMITS};
use crate::robot::sentence;
use crate::target::{Change, Input};

const OFFICIAL_GAMES: &str = "https://github.com/creolabshq/mayoli/tree/main/modules";
const LEVELS: [(Difficulty, &str, &str); 3] = [
    (Difficulty::Easy, "easy", "Facile"),
    (Difficulty::Medium, "medium", "Moyen"),
    (Difficulty::Hard, "hard", "Difficile"),
];

type Knob = (
    &'static str,
    &'static str,
    fn(&mut Settings) -> &mut u8,
    u8,
    u8,
);

#[derive(Default)]
pub(super) struct Games {
    on_robot: bool,
    candidate: Option<Arc<Package<'static>>>,
}

fn knobs(settings: &Settings) -> [Knob; 3] {
    let questions = questions_for_difficulty_count(settings.difficulty);
    let questions = u8::try_from(questions).unwrap_or(u8::MAX);
    [
        ("questions", "Questions", |s| &mut s.questions, 1, questions),
        ("attempts", "Essais par question", |s| &mut s.attempts, 1, 3),
        ("hints", "Indices par question", |s| &mut s.hints, 0, 1),
    ]
}

impl Mayoli {
    fn robot_to_play(&self) -> Option<&RobotView> {
        let panel = self.panel.as_ref()?;
        self.companion.robot().filter(|_| panel.games.on_robot)
    }

    fn installed(&self, robot: Option<&RobotView>) -> &[Installed] {
        match robot.map(|_| self.companion.status()) {
            None => &self.games,
            Some(Some(status)) => &status.games,
            Some(None) => &[],
        }
    }

    fn play_next(&mut self, robot: Option<Hex>, game: String) {
        match robot {
            Some(robot) => self.order(Command::ChooseNext { robot, game }),
            None => self.send(Input::Manage(Change::PlayNext(game))),
        }
    }

    fn adjust(
        &mut self,
        robot: Option<Hex>,
        game: String,
        before: Settings,
        mut settings: Settings,
    ) {
        if self.tuning {
            return;
        }
        self.tuning = true;
        let available = questions_for_difficulty_count(settings.difficulty);
        settings.questions = settings
            .questions
            .min(u8::try_from(available).unwrap_or(u8::MAX));
        if settings.hints == 0 || before.hints == 0 {
            settings.points_after_hint = settings.hints;
        }
        match robot {
            Some(robot) => self.order(Command::Tune {
                robot,
                game,
                settings,
            }),
            None => self.send(Input::Manage(Change::Configure(game, settings))),
        }
    }

    fn withdraw(&mut self, robot: Option<Hex>, game: String) {
        match robot {
            Some(robot) => self.order(Command::RemoveGame { robot, game }),
            None => self.confirm_adult(|s| s.send(Input::Manage(Change::Remove(game)))),
        }
    }

    fn examine(&mut self, path: PathBuf) {
        self.imports += 1;
        if let Some(panel) = &mut self.panel {
            panel.games.candidate = None;
        }
        let (app, import) = (self.app.clone(), self.imports);
        thread::spawn(move || {
            let package = library::read(&path, MAX_FILE_BYTES)
                .map_err(|_| Error::Format)
                .and_then(Package::verify);
            app.update(move |s, _| {
                let Some(panel) = s.panel.as_mut().filter(|_| s.imports == import) else {
                    return;
                };
                match package {
                    Ok(package) => {
                        panel.message.clear();
                        panel.games.candidate = Some(Arc::new(package));
                    }
                    Err(error) => panel.message = format!("{error}."),
                }
            });
        });
    }

    fn add_game(&mut self) {
        let Some(panel) = &self.panel else { return };
        let Some(package) = panel.games.candidate.clone() else {
            return;
        };
        match self.robot_to_play().map(|robot| robot.key) {
            Some(robot) => self.keep_game(package, move |s, fingerprint| {
                if !s.companion.knows(&fingerprint) {
                    let path = s.outside.library.path(&fingerprint);
                    s.order(Command::Import {
                        path: path.to_string_lossy().into_owned(),
                    });
                }
                s.order(Command::Install {
                    robot,
                    fingerprint: Hex(fingerprint),
                });
            }),
            None => self.confirm_adult(move |s| {
                let file = package.bytes().to_vec();
                s.keep_game(package, |s, _| {
                    s.send(Input::Manage(Change::Install(file)));
                    s.close_panel();
                });
            }),
        }
    }

    fn keep_game(
        &self,
        package: Arc<Package<'static>>,
        then: impl FnOnce(&mut Self, [u8; 32]) + Send + 'static,
    ) {
        let library = self.outside.library.clone();
        let fingerprint = package.fingerprint();
        self.with_store(
            move |_| library.add(package),
            move |s, added| {
                if added.is_err() {
                    return s.tell("Cet ordinateur n’a pas pu garder ce fichier.");
                }
                if let Some(panel) = &mut s.panel {
                    let kept =
                        |package: &mut Arc<Package<'_>>| package.fingerprint() == fingerprint;
                    panel.games.candidate.take_if(kept);
                }
                then(s, fingerprint);
            },
        );
    }

    fn objection(&self, robot: Option<&RobotView>, package: &Package<'_>) -> Option<String> {
        let target = robot.map_or(Target::Desktop, |_| Target::K151);
        let registry = self.outside.library.registry(target);
        match registry.block(&package.fingerprint()) {
            Some(Block::Recalled { reason }) => return Some(format!("Jeu rappelé : {reason}.")),
            Some(Block::Incompatible { reason, .. }) => {
                return Some(format!("Incompatible : {reason}."));
            }
            None => {}
        }
        if robot.is_some() {
            let Some(status) = self.companion.status() else {
                return Some("Il n’a pas encore répondu.".to_owned());
            };
            let trouble = Sheet::of(package).obstacle(registry, status)?;
            return Some(sentence(trouble).to_owned());
        }
        if let Err(error) = package.check_target(TargetCapabilities::desktop()) {
            return Some(format!("{error}."));
        }
        let manifest = package.manifest();
        if manifest.contract == 2 && LIMITS.fuel == 0 {
            return Some(format!("{}.", Error::Contract));
        }
        if self.state.is_some_and(|state| state.incident.is_some()) {
            return Some(
                "La voix est coupée. Enregistrez d’abord l’hôte dans « Cet ordinateur »."
                    .to_owned(),
            );
        }
        let installed = self.games.iter().find(|game| game.id == manifest.id)?;
        if installed.author_key.0 != package.author_key() {
            return Some(format!("{}.", Error::Author));
        }
        (installed.blocked.is_none() && installed.version >= manifest.version)
            .then(|| format!("La version {} est déjà installée.", installed.version))
    }
}

fn import(tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Jeu Mayoli signé".to_owned(),
        filters: vec![("Jeu Mayoli".to_owned(), vec!["mayoli".to_owned()])],
        ..FileDialogOptions::default()
    };
    tx.open_file(options, |s: &mut Mayoli, file, _| match file {
        Ok(Some(path)) => s.examine(path),
        Ok(None) => {}
        Err(_) => s.tell("Le système n’a pas pu ouvrir ce fichier."),
    });
}

impl Panel {
    pub(super) fn games(&self, s: &Mayoli, mut page: El) -> El {
        let robot = s.robot_to_play();
        let on_robot = robot.is_some();
        if s.companion.robot().is_some() {
            page = page.child(section("Appareil à régler")).child(choices(
                "games-for",
                "Appareil à régler",
                [
                    (false, "games-here", "Cet ordinateur"),
                    (true, "games-robot", "Robot Mayoli"),
                ],
                on_robot,
                |s, on_robot| {
                    if let Some(panel) = &mut s.panel {
                        panel.games.on_robot = on_robot;
                    }
                },
            ));
        }
        let next = match robot {
            Some(robot) => robot.status.as_ref().and_then(|s| s.next.as_ref()),
            None => Some(&s.next),
        };
        let games = s.installed(robot);
        page = page.child(section("Jeux installés"));
        if games.is_empty() {
            page = page.child(
                paragraph(if on_robot {
                    "Mayoli n’a pas encore donné la liste de ses jeux."
                } else {
                    "Aucun jeu installé."
                })
                .key("no-game"),
            );
        }
        for game in games {
            page = page.child(installed(robot, game, next == Some(&game.id)));
        }
        if let Some(robot) = robot {
            page = s.planned(robot, page);
        }
        page = page.child(section("Ajouter un jeu")).child(
            line()
                .child(quiet_button("find-game", "Trouver un jeu", |s, tx| {
                    if tx.open_url(OFFICIAL_GAMES).is_err() {
                        s.tell(format!("Ouvrez {OFFICIAL_GAMES} dans un navigateur."));
                    }
                }))
                .child(quiet_button(
                    "import-game",
                    "Importer un fichier",
                    |_, tx| {
                        import(tx);
                    },
                )),
        );
        match &self.games.candidate {
            Some(package) => candidate(s, robot, package, page),
            None => page,
        }
    }
}

fn installed(robot: Option<&RobotView>, game: &Installed, next: bool) -> El {
    let id = &game.id;
    let key = robot.map(|robot| robot.key);
    let concerns = |plan: &Plan| match plan {
        Plan::Install { game, .. } | Plan::RemoveGame { game, .. } => game == id,
        Plan::Revoke { .. } | Plan::RemoveDevice { .. } => false,
    };
    let mut entry = col()
        .key(format!("game-{id}"))
        .role("group")
        .label(game.title.clone())
        .w_full()
        .gap(8.0)
        .child(text(&game.title).font(BUTTON).color(INK).wrap())
        .child(paragraph(format!(
            "Version {}, par {}",
            game.version, game.author
        )));
    if let Some(reason) = &game.blocked {
        entry = entry.child(paragraph(format!("Jeu bloqué : {reason}")).key("blocked"));
    }
    let mut actions = line();
    if next {
        actions = actions.child(paragraph("Jeu du prochain réveil").key(format!("next-{id}")));
    } else {
        let chosen = id.clone();
        actions = actions.child(
            quiet_button(
                format!("play-{id}"),
                "Jouer au prochain réveil",
                move |s, _| s.play_next(key, chosen.clone()),
            )
            .label(format!("Jouer à « {} » au prochain réveil", game.title)),
        );
    }
    if robot.is_some_and(|robot| plans(robot, concerns)) {
        actions = actions.child(paragraph("Changement en attente").key(format!("waiting-{id}")));
    } else {
        let removed = id.clone();
        actions = actions.child(
            quiet_button(format!("withdraw-{id}"), "Retirer", move |s, _| {
                s.withdraw(key, removed.clone());
            })
            .label(format!("Retirer « {} »", game.title)),
        );
    }
    entry = entry.child(actions);
    match game.settings {
        Some(settings) => knob_rows(key, id, settings, entry),
        None => entry,
    }
}

fn knob_rows(robot: Option<Hex>, id: &str, settings: Settings, mut entry: El) -> El {
    let level = id.to_owned();
    entry = entry.child(paragraph("Difficulté")).child(choices(
        format!("level-{id}"),
        "Difficulté",
        LEVELS.map(|(level, key, label)| (level, format!("{key}-{id}"), label)),
        settings.difficulty,
        move |s, difficulty| {
            let chosen = Settings {
                difficulty,
                ..settings
            };
            s.adjust(robot, level.clone(), settings, chosen);
        },
    ));
    for (key, name, knob, least, most) in knobs(&settings) {
        let value = *knob(&mut settings.clone());
        let mut row =
            line().child(paragraph(format!("{name} : {value}")).key(format!("{key}-{id}")));
        for (step, sign, verb, usable) in [
            (-1, "−", "Moins", value > least),
            (1, "+", "Plus", value < most),
        ] {
            let (game, id) = (id, id.to_owned());
            let press = move |s: &mut Mayoli, _: &mut Tx| {
                let mut chosen = settings;
                if usable {
                    *knob(&mut chosen) = value.saturating_add_signed(step);
                    s.adjust(robot, id.clone(), settings, chosen);
                }
            };
            row = row.child(
                quiet_button(format!("{key}{sign}-{game}"), sign, press)
                    .label(format!("{verb} : {name}"))
                    .aria_disabled(!usable),
            );
        }
        entry = entry.child(row);
    }
    entry
}

fn candidate(s: &Mayoli, robot: Option<&RobotView>, package: &Package<'_>, page: El) -> El {
    let manifest = package.manifest();
    let objection = s.objection(robot, package);
    let target = robot.map_or("Cet ordinateur", |_| "Robot Mayoli");
    let verdict = match &objection {
        Some(reason) => format!("{target} : {reason}"),
        None => format!("{target} : compatible. La signature est valide."),
    };
    let mut page = page
        .child(section("Fichier importé"))
        .child(
            text(&manifest.title)
                .key("candidate")
                .font(BUTTON)
                .color(INK)
                .wrap(),
        )
        .child(
            paragraph(format!(
                "Version {}, par {}. Dès {} ans.",
                manifest.version, manifest.author, manifest.minimum_age
            ))
            .key("candidate-author"),
        )
        .child(paragraph(&manifest.changes).key("candidate-changes"))
        .child(paragraph(verdict).key("candidate-target"));
    let mut actions = line();
    if objection.is_none() {
        let known = s.installed(robot).iter().any(|g| g.id == manifest.id);
        let label = if known { "Remplacer" } else { "Installer" };
        actions = actions.child(button("install", label, |s, _| s.add_game()));
    }
    actions = actions.child(quiet_button("discard", "Abandonner", |s, _| {
        if let Some(panel) = &mut s.panel {
            panel.games.candidate = None;
        }
    }));
    if let Some(url) = &manifest.report_url {
        let url = url.clone();
        page = page.child(paragraph(format!(
            "Signalement : {url}. Mayoli ouvre cette page sans rien envoyer."
        )));
        actions = actions.child(quiet_button("report", "Signaler ce jeu", move |s, tx| {
            if tx.open_url(&url).is_err() {
                s.tell(format!("Ouvrez {url} dans un navigateur."));
            }
        }));
    }
    page.child(actions)
}
