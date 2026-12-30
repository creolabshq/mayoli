use std::fmt;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use mayoli_host::Error;
use mayoli_host::link::StaticSecret;
use mayoli_host::link::control::{
    Channel, Code, DECISION_LIMIT, Done, Identity, PRESENCE_LIMIT, Purpose, Refusal, Reply,
    Request, Status, TRANSFER_LIMIT,
};

use crate::line::{Place, RETRY};

const POLL: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Contact {
    pub place: Place,
    pub secret: StaticSecret,
    pub robot: Identity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setback {
    Unreachable,
    WrongCode,
    Refused(Refusal),
}

impl fmt::Display for Setback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable => f.write_str("Mayoli ne répond pas"),
            Self::WrongCode => f.write_str("Le code est faux ou périmé"),
            Self::Refused(refusal) => refusal.fmt(f),
        }
    }
}

pub fn meet(
    place: &Place,
    purpose: Purpose,
    secret: &StaticSecret,
    code: &Code,
) -> Result<(Identity, Done), Setback> {
    let stream = place.reach(purpose).ok_or(Setback::Unreachable)?;
    let mut channel =
        Channel::meet(&stream, purpose, secret, code).map_err(|_| Setback::WrongCode)?;
    let (reply, _) = channel
        .receive::<Reply>(0)
        .map_err(|_| Setback::WrongCode)?;
    let done = reply.outcome.map_err(Setback::Refused)?;
    Ok((channel.peer(), done))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Contacted {
    Away,
    Stranger,
    Known(Box<Status>),
}

type Answer = Result<Done, Setback>;

struct Errand {
    request: Request,
    file: Vec<u8>,
    then: Box<dyn FnOnce(Answer) + Send>,
}

pub struct Remote {
    errands: Sender<Errand>,
    open: Arc<AtomicBool>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
    }
}

impl Remote {
    pub fn open(contact: Contact, heard: impl Fn(Contacted) + Send + 'static) -> Self {
        let (errands, inbox) = channel();
        let open = Arc::new(AtomicBool::new(true));
        let still_open = open.clone();
        thread::spawn(move || keep_in_touch(&contact, &inbox, &still_open, &heard));
        Self { errands, open }
    }

    pub fn ask(&self, request: Request, file: Vec<u8>, then: impl FnOnce(Answer) + Send + 'static) {
        let errand = Errand {
            request,
            file,
            then: Box::new(then),
        };
        if let Err(refused) = self.errands.send(errand) {
            (refused.0.then)(Err(Setback::Unreachable));
        }
    }
}

impl Contact {
    fn call(&self) -> Option<Channel<TcpStream>> {
        let stream = self.place.reach(Purpose::Control)?;
        Channel::call(stream, &self.secret, self.robot).ok()
    }
}

fn exchange(
    channel: &mut Channel<TcpStream>,
    request: &Request,
    file: &[u8],
) -> Result<Reply, Error> {
    let patience = match request {
        Request::Status => PRESENCE_LIMIT,
        _ => DECISION_LIMIT + TRANSFER_LIMIT,
    };
    channel
        .stream()
        .set_read_timeout(Some(patience))
        .map_err(|_| Error::Link)?;
    channel.send(request, file)?;
    channel.receive(0).map(|(reply, _)| reply)
}

fn keep_in_touch(
    contact: &Contact,
    errands: &Receiver<Errand>,
    still_open: &AtomicBool,
    heard: &impl Fn(Contacted),
) {
    loop {
        let mut channel = contact.call();
        let mut wait = Duration::ZERO;
        if channel.is_none() {
            heard(Contacted::Away);
            wait = RETRY;
        }
        loop {
            let errand = match errands.recv_timeout(wait) {
                Ok(errand) => Some(errand),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if !still_open.load(Ordering::Acquire) {
                return;
            }
            let Some(open) = &mut channel else {
                let Some(errand) = errand else { break };
                (errand.then)(Err(Setback::Unreachable));
                continue;
            };
            wait = POLL;
            let (request, file, then) = match errand {
                Some(errand) => (errand.request, errand.file, Some(errand.then)),
                None => (Request::Status, Vec::new(), None),
            };
            let reply = exchange(open, &request, &file);
            let lost = reply.is_err();
            let answer = match reply {
                Ok(reply) => {
                    heard(match reply.status {
                        Some(status) => Contacted::Known(Box::new(status)),
                        None => Contacted::Stranger,
                    });
                    reply.outcome.map_err(Setback::Refused)
                }
                Err(_) => {
                    heard(Contacted::Away);
                    Err(Setback::Unreachable)
                }
            };
            if let Some(then) = then {
                then(answer);
            }
            if lost {
                break;
            }
        }
    }
}
