use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;

use mayoli_core::Route;
use mayoli_setup::adult::{Adult, Command, Pairing, Plan, Reach, RobotView, State, join_as_host};
use mayoli_setup::{Network, Status, Trouble, hostname};

use super::Mayoli;
use crate::line::{Attendance, Contact};
use crate::robot::{Desk, sentence};
use crate::settings::{Address, Identity, Loan};

const JOINED: &str = "Mayoli connaît maintenant cet ordinateur.";

#[derive(Default)]
pub(super) struct Companion {
    owner: Option<Identity>,
    adult: Option<Adult>,
    state: Option<State>,
    visit: u64,
    contact: Option<Contact>,
    attendance: Option<Attendance>,
    pub attended: Option<bool>,
    pub joining: bool,
}

fn home(state: &State) -> Option<&str> {
    state.robots.first()?.status.as_ref()?.address.as_deref()
}

impl Companion {
    pub fn robot(&self) -> Option<&RobotView> {
        self.state.as_ref()?.robots.first()
    }

    pub fn pairing(&self) -> Option<Pairing> {
        self.state.as_ref()?.pairing
    }

    pub fn status(&self) -> Option<&Status> {
        self.robot()?.status.as_ref()
    }

    pub fn near(&self) -> Option<&Status> {
        let robot = self.robot()?;
        robot
            .status
            .as_ref()
            .filter(|_| robot.reach == Reach::Online)
    }

    pub fn knows(&self, game: &[u8; 32]) -> bool {
        let state = self.state.as_ref();
        state.is_some_and(|state| state.library.iter().any(|g| g.fingerprint.0 == *game))
    }
}

pub(super) fn plans(robot: &RobotView, wanted: impl Fn(&Plan) -> bool) -> bool {
    robot.changes.iter().any(|change| wanted(&change.plan))
}

impl Mayoli {
    pub(super) fn follow_robots(&mut self) {
        let identity = self.settings.identity();
        if self.companion.owner != Some(identity) {
            let renewed = Companion {
                owner: Some(identity),
                visit: self.companion.visit + 1,
                ..Companion::default()
            };
            let former = std::mem::replace(&mut self.companion, renewed).adult;
            let desk = Desk {
                app: self.app.clone(),
                library: self.outside.library.clone(),
                secret: self.settings.secret(),
            };
            let open = move |_: &_| {
                if let Some(former) = former {
                    former.close();
                }
                let library = &desk.library;
                let (catalog, folder) = (library.catalog(), library.folder().to_owned());
                Adult::open(Arc::new(desk), catalog, folder)
            };
            self.with_store(open, |s, adult| match adult {
                Ok(adult) => s.companion.adult = Some(adult),
                Err(_) => {
                    s.companion.owner = None;
                    s.tell("Cet ordinateur n’a pas pu lire les réglages du robot.");
                }
            });
        }
        self.attend();
    }

    pub(crate) fn robot_heard(&mut self, state: State) {
        let before = self.companion.state.replace(state);
        let (Some(before), Some(state)) = (before, &self.companion.state) else {
            return self.attend();
        };
        let arrived = before.robots.first().is_some_and(|r| r.status.is_some())
            && home(&before).is_none()
            && home(state).is_some();
        let trouble = state
            .trouble
            .filter(|trouble| before.trouble != Some(*trouble) && *trouble != Trouble::Consent);
        if before.busy && !state.busy {
            self.tuning = false;
        }
        if let Some(trouble) = trouble {
            self.tell(sentence(trouble));
        } else if arrived {
            self.tell("Mayoli rejoint la maison. Reconnectez cet ordinateur au même Wi-Fi.");
        }
        self.attend();
    }

    pub(crate) fn approve(&mut self, approve: Sender<()>) {
        if self.panel.is_some() {
            self.confirm_adult(move |_| approve.send(()).unwrap_or_default());
        }
    }

    fn contact(&self) -> Option<Contact> {
        let place = |address: &str| (self.outside.locate)(address);
        if let Some(loan) = &self.settings.loan {
            return Some(Contact {
                robot: loan.robot,
                places: vec![
                    place(&loan.address.to_string()),
                    place(&hostname(&loan.robot)),
                ],
                routes: vec![loan.network.into()],
            });
        }
        let robot = self.companion.robot()?;
        let status = robot.status.as_ref()?;
        let host = robot.me.filter(|me| status.host == Some(*me))?;
        let open = |network: &Network| {
            let withdrawal = Plan::Revoke {
                host,
                network: *network,
            };
            status.routes.allows(*network) && !plans(robot, |plan| *plan == withdrawal)
        };
        let routes: Vec<Route> = [Network::Lan, Network::Tailscale]
            .into_iter()
            .filter(open)
            .map(Route::from)
            .collect();
        let mut places: Vec<_> = status
            .address
            .iter()
            .map(|address| place(address))
            .collect();
        places.extend([place(&robot.address), place(&hostname(&robot.key))]);
        places.dedup();
        (robot.reach != Reach::Removed && !routes.is_empty()).then_some(Contact {
            robot: robot.key,
            places,
            routes,
        })
    }

    fn attend(&mut self) {
        let contact = self.contact();
        if self.companion.contact == contact {
            return;
        }
        let visit = self.companion.visit + 1;
        (self.companion.visit, self.companion.attended) = (visit, None);
        self.companion.attendance = None;
        self.companion.attendance = contact.clone().map(|contact| {
            let app = self.app.clone();
            let heard = move |attended| {
                app.update_if(move |s, _| {
                    s.companion.visit == visit
                        && s.companion.attended.replace(attended) != Some(attended)
                });
            };
            (self.outside.attend)(contact, self.settings.secret(), Box::new(heard))
        });
        self.companion.contact = contact;
    }

    pub(super) fn order(&mut self, command: Command) {
        self.hush();
        let sent = self
            .companion
            .adult
            .as_ref()
            .map(|adult| adult.send(command));
        if let Some(Err(trouble)) = sent {
            self.tell(sentence(trouble));
        }
    }

    pub(super) fn pair(&mut self, address: &Address, code: String, name: String) {
        self.hush();
        let command = Command::Pair {
            address: Some(address.to_string()),
            code,
            name,
        };
        self.change(|_| {}, |s| s.with_store(|_| {}, |s, ()| s.order(command)));
    }

    pub(super) fn lend(&mut self, address: Address, network: Network, code: String, name: String) {
        self.companion.joining = true;
        let (app, secret) = (self.app.clone(), self.settings.secret());
        thread::spawn(move || {
            let joined = join_as_host(&address.to_string(), &secret, &code, &name);
            app.update(move |s, _| {
                s.companion.joining = false;
                let robot = match joined {
                    Ok(robot) => robot,
                    Err(trouble) => return s.tell(sentence(trouble)),
                };
                let loan = Loan {
                    robot,
                    address,
                    network,
                };
                s.change(|settings| settings.loan = Some(loan), |s| s.tell(JOINED));
            });
        });
    }
}
