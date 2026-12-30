use mayoli_host::{Error, Model, models};
use rune::{El, FileDialogOptions, LiveRegion, el, row};

use super::super::palette::{EDGE, INK};
use super::super::{BLOCKED, Mayoli, Progress, button, paragraph, quiet_button};
use super::{line, section};
use crate::engines::Source;

pub(super) fn amount(bytes: u64) -> String {
    let (unit, name) = match bytes {
        1_000_000_000.. => (1_000_000_000, "Go"),
        _ => (1_000_000, "Mo"),
    };
    let tenths = (bytes * 10).div_ceil(unit);
    format!("{},{} {name}", tenths / 10, tenths % 10)
}

fn purpose(model: &Model) -> &'static str {
    match model.name {
        name if name == models::WHISPER.name => "Compréhension de la voix",
        name if name == models::SILERO.name => "Détection de la parole",
        _ => "IA du jeu",
    }
}

impl Mayoli {
    fn prepare(&mut self, source: Source) {
        let (progress, done) = (self.app.clone(), self.app.clone());
        let models = self.outside.models.clone();
        let total = models.missing().iter().map(|model| model.size).sum();
        let work = models.prepare(
            source,
            move |ready| {
                progress.update_if(move |s, _| match &mut s.preparation {
                    Some(shown) => std::mem::replace(&mut shown.ready, ready) != ready,
                    None => false,
                });
            },
            move |result| done.update(move |s, _| s.prepared(result)),
        );
        self.preparation = Some(Progress {
            _work: work,
            ready: 0,
            total,
        });
    }

    fn prepared(&mut self, result: Result<(), Error>) {
        self.preparation = None;
        match result {
            Ok(()) => {
                self.load_engines();
                self.tell("Les modèles sont vérifiés.");
            }
            Err(Error::InvalidModel) => {
                self.tell("Un modèle est absent, incomplet ou différent de l’original.");
            }
            Err(_) => self.tell("Le téléchargement a échoué. Vérifiez la connexion et réessayez."),
        }
    }

    fn rehearse(&mut self) {
        self.hush();
        if self.games.is_empty() {
            return self.tell("Installez d’abord un jeu.");
        }
        if self.next_is_blocked() {
            return self.tell(BLOCKED);
        }
        self.rehearsing = true;
        self.send(crate::target::Input::Rehearse);
    }
}

pub(super) fn view(s: &Mayoli, page: El) -> El {
    let models = &s.outside.models;
    let missing = models.missing();
    let absent = |model: &Model| missing.iter().any(|other| other.name == model.name);
    let mut page = page.child(section("Préparer la voix et l’IA")).child(paragraph(
        "La voix et l’IA restent sur cet ordinateur. Il faut Internet une seule fois, ou un dossier qui contient déjà ces fichiers.",
    ));
    for model in models.needed {
        let state = if absent(model) {
            "à installer"
        } else {
            "prêt"
        };
        let (name, size) = (model.name, amount(model.size));
        page = page
            .child(paragraph(format!("{} : {size}, {state} ({name})", purpose(model))).key(name));
    }
    let total: u64 = missing.iter().map(|model| model.size).sum();
    if let Some(Progress { ready, total, .. }) = s.preparation {
        let part = ready as f32 / total.max(1) as f32;
        page = page
            .child(
                row()
                    .key("progress")
                    .role("progressbar")
                    .label("Préparation de la voix et de l’IA")
                    .range_value(ready as f64, 0.0, total as f64)
                    .w_full()
                    .h(16.0)
                    .radius(8.0)
                    .border(2.0, EDGE)
                    .child(
                        el().h_full()
                            .w_frac(part.clamp(0.0, 1.0))
                            .radius(8.0)
                            .fill(INK),
                    ),
            )
            .child(paragraph(format!(
                "{} sur {}",
                amount(ready),
                amount(total)
            )))
            .child(quiet_button(
                "stop-models",
                "Arrêter la préparation",
                |s, _| {
                    s.preparation = None;
                },
            ));
    } else if !missing.is_empty() {
        page = page.child(
            line()
                .child(button(
                    "download",
                    format!("Télécharger ({})", amount(total)),
                    |s, _| s.prepare(Source::Internet),
                ))
                .child(quiet_button(
                    "import-models",
                    "Importer depuis un dossier",
                    |_, tx| {
                        let options = FileDialogOptions {
                            title: "Dossier des modèles".to_owned(),
                            ..FileDialogOptions::default()
                        };
                        tx.open_folder(options, |s: &mut Mayoli, folder, _| match folder {
                            Ok(Some(folder)) => s.prepare(Source::Folder(folder)),
                            Ok(None) => {}
                            Err(_) => s.tell("Le système n’a pas pu ouvrir ce dossier."),
                        });
                    },
                )),
        );
    }
    let health = match s.engines {
        None => "Chargement de la voix et de l’IA…".to_owned(),
        Some(Ok(())) => {
            "La voix et l’IA sont prêtes. Mayoli reste joignable quand cette fenêtre est réduite ou l’écran verrouillé."
                .to_owned()
        }
        Some(Err(Error::OutOfMemory)) => {
            "Mémoire insuffisante. Fermez d’autres applications et réessayez, ou choisissez un ordinateur plus puissant dans « Cet ordinateur » ou « Robot ». Les autres réglages restent disponibles."
                .to_owned()
        }
        Some(Err(error)) => format!("{error}."),
    };
    page = page.child(section("État")).child(
        paragraph(health)
            .key("engines")
            .live_region(LiveRegion::Polite),
    );
    if matches!(s.engines, Some(Err(_))) && missing.is_empty() {
        page = page.child(quiet_button("retry", "Réessayer", |s, _| s.load_engines()));
    }
    page.child(section("Tester"))
        .child(paragraph(
            "Une phrase d’essai part vers l’hôte choisi et la réponse revient. Le micro reste coupé.",
        ))
        .child(if s.rehearsing {
            paragraph("Essai en cours…").key("rehearsing")
        } else {
            quiet_button("rehearse", "Tester", |s, _| s.rehearse())
        })
}
