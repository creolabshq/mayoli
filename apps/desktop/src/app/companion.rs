use std::thread;

use mayoli_host::link::control::{Code, Done, Network, Purpose, Refusal, Request, Status};
use mayoli_modules::Target;

use super::Mayoli;
use crate::line::Attendance;
use crate::robot::{Contact, Contacted, Remote, Setback, meet};
use crate::settings::{Address, MAX_PLANNED, Planned, Robot, Settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    Away,
    Stranger,
    Near,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sending {
    Recalls,
    Change(Planned),
}

#[derive(Default)]
pub(super) struct Companion {
    visit: u64,
    remote: Option<Remote>,
    attendance: Option<Attendance>,
    pub attended: Option<bool>,
    pub reach: Option<Reach>,
    pub status: Option<Box<Status>>,
    pub meeting: bool,
    pub testing: bool,
    pub invitation: Option<Code>,
    pub sending: Option<Sending>,
    list_refused: bool,
}

impl Companion {
    pub fn near(&self) -> Option<&Status> {
        self.status
            .as_deref()
            .filter(|_| self.reach == Some(Reach::Near))
    }

    pub fn holds_back(&self, planned: &Planned) -> Option<&'static str> {
        planned.file()?;
        if self.near()?.incident {
            return Some(
                "La voix est coupée après un incident. Rétablissez-la dans « Robot » pour installer le jeu.",
            );
        }
        self.list_refused.then_some(
            "Mayoli n’a pas gardé la liste de rappels. Le jeu attend sa prochaine connexion.",
        )
    }
}

impl Mayoli {
    pub(super) fn follow_robot(&mut self) {
        let visit = self.companion.visit + 1;
        self.companion = Companion {
            visit,
            ..Companion::default()
        };
        self.tuning = false;
        let Some(robot) = self.settings.followed() else {
            return;
        };
        let contact = Contact {
            place: (self.outside.locate)(&robot.address.to_string()),
            secret: self.settings.secret(),
            robot: robot.identity,
        };
        self.companion.attendance = robot.serves.map(|network| {
            let app = self.app.clone();
            let heard = move |attended| {
                app.update_if(move |s, _| {
                    s.companion.visit == visit
                        && s.companion.attended.replace(attended) != Some(attended)
                });
            };
            (self.outside.attend)(contact.clone(), network.into(), Box::new(heard))
        });
        if !robot.adult {
            return;
        }
        let (app, library) = (self.app.clone(), self.outside.library.clone());
        let identity = robot.identity;
        self.companion.status = library.last_seen(identity).map(Box::new);
        self.companion.remote = Some(Remote::open(contact, move |heard| {
            if let Contacted::Known(status) = &heard {
                drop(library.see(identity, status));
            }
            app.update_if(move |s, _| s.companion.visit == visit && s.robot_heard(heard));
        }));
    }

    fn robot_heard(&mut self, heard: Contacted) -> bool {
        let (reach, status) = match heard {
            Contacted::Away => (Reach::Away, None),
            Contacted::Stranger => (Reach::Stranger, None),
            Contacted::Known(status) => (Reach::Near, Some(status)),
        };
        let companion = &mut self.companion;
        let news = status.is_some() && companion.status != status;
        let moved = companion.reach.replace(reach) != Some(reach);
        if reach != Reach::Near {
            (companion.sending, companion.list_refused) = (None, false);
        }
        if let Some(status) = status {
            let list = self.outside.library.registry(Target::K151).revision();
            companion.list_refused &= status.notices < list;
            let before = companion.status.replace(status);
            let host = companion.status.as_ref().and_then(|status| status.host);
            if before.is_some_and(|before| before.host != host) {
                companion.invitation = None;
            }
        }
        self.send_planned();
        news || moved
    }

    pub(super) fn ask_robot(
        &self,
        request: Request,
        file: Vec<u8>,
        then: impl FnOnce(&mut Self, Result<Done, Setback>) + Send + 'static,
    ) {
        let Some(remote) = &self.companion.remote else {
            return;
        };
        let (app, visit) = (self.app.clone(), self.companion.visit);
        remote.ask(request, file, move |answer| {
            app.update(move |s, _| {
                if s.companion.visit == visit {
                    then(s, answer);
                }
            });
        });
    }

    pub(super) fn order(
        &mut self,
        request: Request,
        then: impl FnOnce(&mut Self, Done) + Send + 'static,
    ) {
        self.hush();
        self.ask_robot(request, Vec::new(), |s, answer| match answer {
            Ok(done) => then(s, done),
            Err(setback) => s.tell(format!("{setback}.")),
        });
    }

    pub(super) fn test_robot(&mut self) {
        self.hush();
        self.companion.testing = true;
        self.ask_robot(Request::Rehearse, Vec::new(), |s, answer| {
            s.companion.testing = false;
            s.tell(match answer {
                Ok(_) => "L’hôte du robot a répondu à la phrase d’essai.".to_owned(),
                Err(setback) => format!("{setback}."),
            });
        });
    }

    fn send_planned(&mut self) {
        let Some(status) = self.companion.near() else {
            return;
        };
        if self.companion.sending.is_some() {
            return;
        }
        let library = &self.outside.library;
        if status.notices < library.registry(Target::K151).revision()
            && !self.companion.list_refused
        {
            let list = library.notices().to_vec();
            self.companion.sending = Some(Sending::Recalls);
            self.ask_robot(Request::Notices, list, |s, answer| {
                s.companion.sending = None;
                s.companion.list_refused = matches!(answer, Err(Setback::Refused(_)));
                s.send_planned();
            });
            return;
        }
        let playing = status.playing;
        let ready =
            |planned: &&Planned| self.awaits(planned) && !(planned.ends_a_game() && playing);
        if let Some(planned) = self
            .settings
            .planned
            .iter()
            .filter(ready)
            .find(|planned| self.companion.holds_back(planned).is_none())
            .cloned()
        {
            self.carry_out(planned, false);
        }
    }

    fn awaits(&self, planned: &Planned) -> bool {
        self.settings.planned.contains(planned) && !self.cancelled.contains(planned)
    }

    pub(super) fn carry_out(&mut self, planned: Planned, interrupt: bool) {
        if self.companion.sending.is_some()
            || self.companion.holds_back(&planned).is_some()
            || !self.awaits(&planned)
        {
            return;
        }
        let library = &self.outside.library;
        let file = match planned.file() {
            Some(game) => library.find(&game).map(|package| package.bytes().to_vec()),
            None => Some(Vec::new()),
        };
        self.companion.sending = Some(Sending::Change(planned.clone()));
        let Some(file) = file else {
            self.tell("Le fichier du jeu prévu a disparu de cet ordinateur.");
            return self.forget(planned, false);
        };
        self.ask_robot(planned.request(interrupt), file, |s, answer| match answer {
            Ok(_) => s.forget(planned, true),
            Err(Setback::Refused(refusal)) if refusal != Refusal::Playing => {
                s.tell(format!("Un changement prévu est refusé. {refusal}."));
                s.forget(planned, false);
            }
            Err(_) => s.companion.sending = None,
        });
    }

    fn forget(&mut self, planned: Planned, applied: bool) {
        let forget = move |settings: &mut Settings| {
            settings.planned.retain(|other| *other != planned);
            let this = settings.identity();
            if let (Planned::Revoke { host, network }, Some(robot)) =
                (&planned, &mut settings.robot)
            {
                robot
                    .serves
                    .take_if(|serves| applied && *host == this && serves == network);
            }
        };
        forget(&mut self.settings);
        self.record(forget, |s, _| {
            s.companion.sending = None;
            s.send_planned();
        });
    }

    pub(super) fn cancel(&mut self, planned: Planned) {
        if !self.awaits(&planned) {
            return;
        }
        self.cancelled.push(planned.clone());
        let saved = planned.clone();
        self.record(
            move |settings| settings.planned.retain(|other| *other != planned),
            move |s, _| s.cancelled.retain(|other| *other != saved),
        );
    }

    pub(super) fn plan(&mut self, planned: Planned) {
        self.confirm_adult(|s| s.schedule(planned));
    }

    pub(super) fn schedule(&mut self, planned: Planned) {
        let library = self.outside.library.clone();
        let game = move |planned: &Planned| {
            let package = library.find(&planned.file()?)?;
            Some(package.manifest().id.clone())
        };
        let installed = game(&planned);
        let supersedes = move |planned: &Planned, other: &Planned| {
            planned.supersedes(other) || installed.is_some() && installed == game(other)
        };
        let known = self.settings.planned.iter();
        let kept = known.filter(|other| !supersedes(&planned, other));
        if kept.count() >= MAX_PLANNED {
            return self.tell("Quatre changements attendent déjà. Annulez-en un.");
        }
        self.change(
            move |settings| {
                settings
                    .planned
                    .retain(|other| !supersedes(&planned, other));
                settings.planned.push(planned);
            },
            Self::send_planned,
        );
    }

    pub(super) fn meet_robot(&mut self, address: Address, code: Code, serves: Option<Network>) {
        self.companion.meeting = true;
        let place = (self.outside.locate)(&address.to_string());
        let (app, secret) = (self.app.clone(), self.settings.secret());
        let purpose = match serves {
            Some(_) => Purpose::Invitation,
            None => Purpose::Pairing,
        };
        thread::spawn(move || {
            let met = meet(&place, purpose, &secret, &code);
            app.update(move |s, _| {
                s.companion.meeting = false;
                let (identity, done) = match met {
                    Ok(met) => met,
                    Err(setback) => return s.tell(format!("{setback}.")),
                };
                let message = match done {
                    Done::Waiting => "Acceptez cet ordinateur depuis un appareil déjà autorisé.",
                    _ => "Mayoli connaît maintenant cet ordinateur.",
                };
                let robot = Robot {
                    identity,
                    address,
                    adult: serves.is_none(),
                    serves,
                };
                s.change(
                    move |settings| {
                        settings.robot = Some(robot);
                        settings.planned.clear();
                    },
                    move |s| s.tell(message),
                );
            });
        });
    }
}
