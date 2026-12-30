use std::thread;

use mayoli_host::link::control::{Code, Done, Network, Purpose, Refusal, Request, Status};
use mayoli_modules::Target;

use super::Mayoli;
use crate::line::Attendance;
use crate::robot::{Contact, Contacted, Remote, Setback, meet};
use crate::settings::{Address, MAX_PLANNED, Planned, Robot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    Away,
    Stranger,
    Near,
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
    sending: bool,
    list_refused: bool,
}

impl Companion {
    pub fn near(&self) -> Option<&Status> {
        self.status
            .as_deref()
            .filter(|_| self.reach == Some(Reach::Near))
    }
}

impl Mayoli {
    pub(super) fn follow_robot(&mut self) {
        let visit = self.companion.visit + 1;
        self.companion = Companion {
            visit,
            ..Companion::default()
        };
        let Some(robot) = &self.settings.robot else {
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
            (companion.sending, companion.list_refused) = (false, false);
        }
        if let Some(status) = status {
            let before = companion.status.replace(status);
            let host = companion.status.as_ref().and_then(|status| status.host);
            if before.is_some_and(|before| before.host != host) {
                companion.invitation = None;
            }
        }
        self.send_planned();
        news || moved
    }

    fn ask_robot(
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
                Ok(_) => "L’hôte du robot a compris la phrase d’essai.".to_owned(),
                Err(setback) => format!("{setback}."),
            });
        });
    }

    fn send_planned(&mut self) {
        let Some(status) = self.companion.near().filter(|_| !self.companion.sending) else {
            return;
        };
        let library = &self.outside.library;
        if status.notices < library.registry(Target::K151).revision()
            && !self.companion.list_refused
        {
            let list = library.notices().to_vec();
            self.companion.sending = true;
            self.ask_robot(Request::Notices, list, |s, answer| {
                s.companion.sending = false;
                s.companion.list_refused = matches!(answer, Err(Setback::Refused(_)));
                s.send_planned();
            });
            return;
        }
        let ready = |planned: &&Planned| {
            !(planned.ends_a_game() && status.playing
                || planned.file().is_some() && status.incident)
        };
        if let Some(planned) = self.settings.planned.iter().find(ready).cloned() {
            self.carry_out(planned, false);
        }
    }

    pub(super) fn carry_out(&mut self, planned: Planned, interrupt: bool) {
        if self.companion.sending {
            return;
        }
        let library = &self.outside.library;
        let file = match planned.file() {
            Some(game) => library.find(&game).map(|package| package.bytes().to_vec()),
            None => Some(Vec::new()),
        };
        self.companion.sending = true;
        let Some(file) = file else {
            self.tell("Le fichier du jeu prévu a disparu de cet ordinateur.");
            return self.forget(planned);
        };
        self.ask_robot(planned.request(interrupt), file, |s, answer| match answer {
            Ok(_) => s.forget(planned),
            Err(Setback::Refused(refusal)) if refusal != Refusal::Playing => {
                s.tell(format!("Un changement prévu est refusé. {refusal}."));
                s.forget(planned);
            }
            Err(_) => s.companion.sending = false,
        });
    }

    fn forget(&mut self, planned: Planned) {
        self.settings.planned.retain(|other| *other != planned);
        self.record(
            move |settings| settings.planned.retain(|other| *other != planned),
            |s, _| {
                s.companion.sending = false;
                s.send_planned();
            },
        );
    }

    pub(super) fn cancel(&self, planned: Planned) {
        self.change(
            move |settings| {
                settings.planned.retain(|other| *other != planned);
                let this = settings.identity();
                if let Planned::Revoke { host, network } = planned
                    && host == this
                    && let Some(robot) = &mut settings.robot
                {
                    robot.serves.get_or_insert(network);
                }
            },
            |_| {},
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
                let this = settings.identity();
                if let Planned::Revoke { host, network } = planned
                    && host == this
                    && let Some(robot) = &mut settings.robot
                {
                    robot.serves.take_if(|serves| *serves == network);
                }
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
