use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mayoli_core::{Event, LinkFailure, TargetCapabilities};
use mayoli_host::Error;
use mayoli_host::link::{
    FRAME, PRESENCE_LIMIT, Recording, TRANSFER_LIMIT, TargetLink, announced, deadlines,
};
use mayoli_setup::HostTrouble;
use mayoli_setup::robot::{Board, Robot, VoiceCall};

const POLL: Duration = Duration::from_millis(50);

pub struct VoiceLine<B> {
    robot: Arc<Mutex<Robot<B>>>,
    taken: AtomicBool,
}

fn broken<E>(_: E) -> Error {
    Error::Link
}

fn trouble(error: Error) -> HostTrouble {
    match error {
        Error::Busy => HostTrouble::Busy,
        Error::OutOfMemory => HostTrouble::Memory,
        Error::Game => HostTrouble::Game,
        _ => HostTrouble::Models,
    }
}

fn waits(mut stream: &TcpStream, frame: &mut [u8; FRAME]) -> Result<bool, Error> {
    stream.set_read_timeout(Some(POLL)).map_err(broken)?;
    match stream.peek(&mut [0]) {
        Ok(1..) => {}
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            return Ok(true);
        }
        _ => return Err(Error::Link),
    }
    stream
        .set_read_timeout(Some(TRANSFER_LIMIT))
        .map_err(broken)?;
    stream.read_exact(frame).map_err(broken)?;
    Ok(false)
}

impl<B: Board> VoiceLine<B> {
    pub fn new(robot: Arc<Mutex<Robot<B>>>) -> Self {
        Self {
            robot,
            taken: AtomicBool::new(false),
        }
    }

    fn robot(&self) -> MutexGuard<'_, Robot<B>> {
        self.robot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn serve(&self, mut stream: &TcpStream) -> Result<(), Error> {
        deadlines(stream, TRANSFER_LIMIT).map_err(broken)?;
        let route = announced(stream)?;
        let (secret, call) = {
            let robot = self.robot();
            (robot.secret(), robot.voice_call(route))
        };
        let call = call.ok_or(Error::Link)?;
        let mut hello = [0; 48];
        stream.read_exact(&mut hello).map_err(broken)?;
        let (waiting, answer) =
            TargetLink::accept(&secret, &call.host, call.link, call.game, &hello)?;
        stream.write_all(&answer).map_err(broken)?;
        let mut confirmation = [0; 16];
        stream.read_exact(&mut confirmation).map_err(broken)?;
        let link = waiting.finish(&confirmation)?;
        if self.taken.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        let ended = self.listen(stream, link, &call);
        let lost = Event::LinkLost {
            link: call.link,
            cause: LinkFailure::Disconnected,
        };
        self.robot().event(lost).unwrap_or_default();
        self.taken.store(false, Ordering::Release);
        drop(stream.shutdown(Shutdown::Both));
        ended
    }

    fn listen(
        &self,
        stream: &TcpStream,
        mut link: TargetLink,
        call: &VoiceCall,
    ) -> Result<(), Error> {
        let mut heard_ms = self.robot().board().now_ms();
        let (mut playing, mut testing) = (false, false);
        let mut frame = [0; FRAME];
        loop {
            let rehearsal = {
                let mut robot = self.robot();
                let silence = robot.board().now_ms().saturating_sub(heard_ms);
                let played = std::mem::replace(&mut playing, robot.is_playing());
                let tested = testing && !robot.rehearsing();
                if (!playing && (played || tested))
                    || silence >= PRESENCE_LIMIT.as_millis() as u64
                    || robot.voice_call(call.link.route).as_ref() != Some(call)
                {
                    return Ok(());
                }
                let game = robot.next_slot().and_then(|slot| slot.active());
                let game = game.filter(|_| robot.rehearsing() && !testing);
                let capabilities = TargetCapabilities::full_robot();
                game.map(|game| Recording::rehearsal(game, call.link, capabilities))
            };
            if let Some(rehearsal) = rehearsal {
                let (action, recording) = rehearsal?;
                link.send(action, "", &recording, stream)?;
                testing = true;
            }
            if waits(stream, &mut frame)? {
                continue;
            }
            let heard = link.result(&frame);
            let mut robot = self.robot();
            heard_ms = robot.board().now_ms();
            let handled = match heard {
                Err(Error::Link) => return Err(Error::Link),
                Err(error) => robot.host_failed(call.link, trouble(error)),
                Ok(event) if matches!(event, Event::HostReady(_)) || !robot.rehearsing() => {
                    robot.event(event)
                }
                Ok(answer) => {
                    robot.rehearsed(match answer {
                        Event::HostProposal(_) => Ok(()),
                        Event::HostOutOfMemory { .. } => Err(HostTrouble::Memory),
                        _ => Err(HostTrouble::Models),
                    });
                    Ok(())
                }
            };
            handled.unwrap_or_default();
        }
    }
}
