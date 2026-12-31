use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use mayoli_core::{Action, HostProposal, Route, VoiceLink};
use mayoli_modules::Package;

use crate::link::{Capture, FRAME, HostLink, PublicKey, StaticSecret, TargetLink};
use crate::{Cancel, Error, Game, Host, Judge, Module, Transcriber};

pub const HEARTBEAT: Duration = Duration::from_secs(2);
pub const PRESENCE_LIMIT: Duration = Duration::from_secs(6);
pub const DECISION_LIMIT: Duration = Duration::from_secs(60);
pub const TRANSFER_LIMIT: Duration = Duration::from_secs(5);
pub const RETRY: Duration = Duration::from_secs(1);
pub const POLL: Duration = Duration::from_millis(50);

pub type Engines<S, J> = OnceLock<Result<Host<S, J>, Error>>;

pub struct Service<S, J> {
    pub engines: Arc<Engines<S, J>>,
    pub game: Package<'static>,
}

pub fn route_of(ip: IpAddr) -> Option<Route> {
    let IpAddr::V4(ip) = ip.to_canonical() else {
        return None;
    };
    match ip.octets() {
        [100, 64..=127, ..] => Some(Route::Tailscale),
        _ if ip.is_private() || ip.is_link_local() => Some(Route::Lan),
        _ => None,
    }
}

pub fn deadlines(stream: &TcpStream, read: Duration) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(read))?;
    stream.set_write_timeout(Some(TRANSFER_LIMIT))
}

pub fn hang_up(stream: &TcpStream) {
    drop(stream.shutdown(Shutdown::Both));
}

pub fn timed_out(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn accept(
    mut stream: &TcpStream,
    secret: &StaticSecret,
    host: &PublicKey,
    links: &[VoiceLink],
) -> io::Result<Result<TargetLink, Error>> {
    deadlines(stream, PRESENCE_LIMIT)?;
    let mut hello = [0; 48];
    stream.read_exact(&mut hello)?;
    let accepted = links
        .iter()
        .find_map(|&link| TargetLink::accept(secret, host, link, &hello).ok());
    let Some((waiting, answer)) = accepted else {
        return Ok(Err(Error::Link));
    };
    stream.write_all(&answer)?;
    let mut confirmation = [0; 16];
    stream.read_exact(&mut confirmation)?;
    Ok(waiting.finish(&confirmation))
}

pub fn greet(
    mut stream: &TcpStream,
    link: VoiceLink,
    secret: &StaticSecret,
    target: &PublicKey,
) -> Option<HostLink> {
    stream.set_nonblocking(false).ok()?;
    deadlines(stream, TRANSFER_LIMIT).ok()?;
    let (waiting, hello) = HostLink::initiate(secret, target, link).ok()?;
    stream.write_all(&hello).ok()?;
    let mut answer = [0; 48];
    stream.read_exact(&mut answer).ok()?;
    let (link, confirmation) = waiting.finish(&answer).ok()?;
    stream.write_all(&confirmation).ok()?;
    Some(link)
}

fn send(
    stream: &TcpStream,
    link: &Mutex<HostLink>,
    encrypt: impl FnOnce(&mut HostLink) -> Result<[u8; FRAME], Error>,
) -> Result<(), Error> {
    let mut link = lock(link);
    let frame = encrypt(&mut link)?;
    (&*stream).write_all(&frame).map_err(|_| Error::Link)
}

struct Turn {
    capture: Capture,
    cancel: Arc<Cancel>,
}

pub fn host<S: Transcriber + Send, J: Judge + Send>(
    stream: &TcpStream,
    link: HostLink,
    service: &Service<S, J>,
    open: &AtomicBool,
) -> Result<(), Error> {
    let link = Mutex::new(link);
    let playing = AtomicBool::new(false);
    let deciding = AtomicBool::new(false);
    thread::scope(|scope| {
        let (turns, inbox) = channel();
        let decisions = scope.spawn(|| {
            let ended = decide_turns(stream, &link, service, &playing, &deciding, inbox);
            if ended.is_err() {
                hang_up(stream);
            }
            ended
        });
        let mut cancel = Arc::new(Cancel::default());
        while open.load(Ordering::Acquire) {
            let presence = match service.engines.get() {
                Some(Ok(engines)) if !playing.load(Ordering::Acquire) => {
                    Some(take_over(engines).map(drop))
                }
                Some(Ok(_)) => Some(Ok(())),
                Some(Err(error)) => Some(Err(*error)),
                None => None,
            };
            if let Some(presence) = presence {
                let fingerprint = presence.map(|()| service.game.fingerprint());
                if send(stream, &link, |link| link.presence(fingerprint)).is_err() {
                    break;
                }
            }
            if stream.set_read_timeout(Some(HEARTBEAT)).is_err() {
                break;
            }
            match stream.peek(&mut [0]) {
                Ok(1..) if !deciding.swap(true, Ordering::AcqRel) => {}
                Err(error) if timed_out(&error) => continue,
                _ => break,
            }
            if stream.set_read_timeout(Some(TRANSFER_LIMIT)).is_err() {
                break;
            }
            let Ok(capture) = lock(&link).receive(stream) else {
                break;
            };
            cancel = Arc::new(Cancel::default());
            let turn = Turn {
                capture,
                cancel: cancel.clone(),
            };
            if turns.send(turn).is_err() {
                break;
            }
        }
        cancel.interrupt();
        hang_up(stream);
        drop(turns);
        decisions.join().unwrap_or(Err(Error::Engine))
    })
}

fn decide_turns<S: Transcriber, J: Judge>(
    stream: &TcpStream,
    link: &Mutex<HostLink>,
    service: &Service<S, J>,
    playing: &AtomicBool,
    deciding: &AtomicBool,
    turns: Receiver<Turn>,
) -> Result<(), Error> {
    let mut game = None;
    for mut turn in turns {
        if game.is_none() {
            let engines = service.engines.get().map(Result::as_ref);
            let engines = engines.unwrap_or(Err(&Error::Engine)).map_err(|e| *e);
            match engines.and_then(take_over) {
                Ok(started) => {
                    playing.store(true, Ordering::Release);
                    game = Some(started);
                }
                Err(error) => {
                    deciding.store(false, Ordering::Release);
                    send(stream, link, |link| link.presence(Err(error)))?;
                    continue;
                }
            }
        }
        let game = game.as_mut().ok_or(Error::Engine)?;
        let decision = decide(game, &service.game, &mut turn).map_err(|error| match error {
            Error::Engine => Error::Malformed,
            error => error,
        });
        deciding.store(false, Ordering::Release);
        let sent = send(stream, link, |link| {
            link.reply(turn.capture.action, decision)
        });
        if decision == Err(Error::OutOfMemory) {
            return Err(Error::OutOfMemory);
        }
        sent?;
    }
    Ok(())
}

fn take_over<S, J>(engines: &Host<S, J>) -> Result<Game<'_, S, J>, Error> {
    for _ in 0..10 {
        match engines.start() {
            Err(Error::Busy) => thread::sleep(POLL),
            started => return started,
        }
    }
    engines.start()
}

fn decide<S: Transcriber, J: Judge>(
    game: &mut Game<'_, S, J>,
    package: &Package<'_>,
    turn: &mut Turn,
) -> Result<HostProposal, Error> {
    let action = turn.capture.action;
    match action {
        Action::RequestHostTurn(request) => {
            let module = Module::from_package(package, request.context, &turn.capture.computed)?;
            game.turn(request, &module, turn.capture.input(), &turn.cancel)
        }
        _ => game.pause_command(action, turn.capture.input(), &turn.cancel),
    }
}
