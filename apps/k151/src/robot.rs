use std::io::Read;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use mayoli_core::{Event, LinkFailure, TargetCapabilities, VoiceLink};
use mayoli_host::Error;
use mayoli_host::line::{POLL, accept, hang_up, lock, timed_out};
use mayoli_host::link::{
    DECISION_LIMIT, FRAME, PRESENCE_LIMIT, Recording, TRANSFER_LIMIT, TargetLink, announced,
    deadlines,
};
use mayoli_setup::HostTrouble;
use mayoli_setup::robot::{Board, Robot, Turn, VoiceCall};

pub struct VoiceLine<B> {
    robot: Arc<Mutex<Robot<B>>>,
    taken: AtomicBool,
    visits: AtomicU32,
}

fn broken<E>(_: E) -> Error {
    Error::Link
}

fn waits(mut stream: &TcpStream, frame: &mut [u8; FRAME]) -> Result<bool, Error> {
    stream.set_read_timeout(Some(POLL)).map_err(broken)?;
    match stream.peek(&mut [0]) {
        Ok(1..) => {}
        Err(error) if timed_out(&error) => return Ok(true),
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
            visits: AtomicU32::new(0),
        }
    }

    fn robot(&self) -> MutexGuard<'_, Robot<B>> {
        lock(&self.robot)
    }

    pub fn serve(&self, stream: &TcpStream, known: &AtomicBool) -> Result<(), Error> {
        deadlines(stream, TRANSFER_LIMIT).map_err(broken)?;
        let route = announced(stream)?;
        let (secret, call) = {
            let robot = self.robot();
            (robot.secret(), robot.voice_call(route))
        };
        let call = call.ok_or(Error::Link)?;
        let link = accept(stream, &secret, &call.host, call.link, call.game).map_err(broken)??;
        known.store(true, Ordering::Release);
        if self.taken.swap(true, Ordering::AcqRel) {
            return Err(Error::Busy);
        }
        let visit = self.visits.fetch_add(1, Ordering::AcqRel) + 1;
        let ended = self.listen(stream, link, &call);
        hang_up(stream);
        if ended == Err(Error::Interrupted) {
            self.taken.store(false, Ordering::Release);
            return self.await_return(call.link, visit);
        }
        self.lose(call.link, visit, ended.unwrap_or(LinkFailure::Disconnected));
        self.taken.store(false, Ordering::Release);
        ended.map(drop)
    }

    fn lose(&self, link: VoiceLink, visit: u32, cause: LinkFailure) {
        let mut robot = self.robot();
        if self.visits.load(Ordering::Acquire) == visit {
            let lost = Event::LinkLost { link, cause };
            robot.event(lost).unwrap_or_default();
        }
    }

    fn await_return(&self, link: VoiceLink, visit: u32) -> Result<(), Error> {
        for _ in 0..PRESENCE_LIMIT.as_millis() / POLL.as_millis() {
            if self.visits.load(Ordering::Acquire) != visit {
                return Ok(());
            }
            thread::sleep(POLL);
        }
        self.lose(link, visit, LinkFailure::PresenceExpired);
        Err(Error::Link)
    }

    fn listen(
        &self,
        stream: &TcpStream,
        mut link: TargetLink,
        call: &VoiceCall,
    ) -> Result<LinkFailure, Error> {
        let mut heard_ms = self.robot().board().now_ms();
        let (mut playing, mut testing) = (false, false);
        let mut asked: Option<(u64, Turn)> = None;
        let mut frame = [0; FRAME];
        loop {
            let (rehearsal, fresh) = {
                let mut robot = self.robot();
                let now_ms = robot.board().now_ms();
                let past = |since_ms: u64, limit: Duration| {
                    Duration::from_millis(now_ms.saturating_sub(since_ms)) >= limit
                };
                let played = std::mem::replace(&mut playing, robot.is_playing());
                let tested = testing && !robot.rehearsing();
                if past(heard_ms, PRESENCE_LIMIT) {
                    return Ok(LinkFailure::PresenceExpired);
                }
                if (!playing && (played || tested))
                    || robot.voice_call(call.link.route).as_ref() != Some(call)
                {
                    return Ok(LinkFailure::Disconnected);
                }
                if let Some((at_ms, turn)) = &asked {
                    if past(*at_ms, DECISION_LIMIT) {
                        let (listen_id, attempt) = (turn.listen_id, turn.attempt);
                        let timeout = Event::HostTimeout { listen_id, attempt };
                        robot.event(timeout).unwrap_or_default();
                    }
                }
                let stopped = |(_, turn): &(_, Turn)| turn.recording.interrupted();
                if tested || asked.as_ref().is_some_and(stopped) {
                    return Err(Error::Interrupted);
                }
                let fresh = asked.is_none();
                asked = asked.or_else(|| Some((now_ms, robot.take_turn()?)));
                let game = robot.next_slot().and_then(|slot| slot.active());
                let game = game.filter(|_| robot.rehearsing() && !testing);
                let capabilities = TargetCapabilities::full_robot();
                let rehearsal =
                    game.map(|game| Recording::rehearsal(game, call.link, capabilities));
                (rehearsal, fresh)
            };
            if let Some(rehearsal) = rehearsal {
                let (action, recording) = rehearsal?;
                link.send(action, "", &recording, stream)?;
                testing = true;
            }
            if let Some((_, turn)) = asked.as_ref().filter(|_| fresh) {
                link.send(turn.action, &turn.computed, &turn.recording, stream)?;
            }
            if waits(stream, &mut frame)? {
                continue;
            }
            let heard = link.result(&frame);
            let mut robot = self.robot();
            heard_ms = robot.board().now_ms();
            let handled = match heard {
                Err(Error::Link) => return Err(Error::Link),
                Err(error) => robot.host_failed(call.link, error.into()),
                Ok(ready @ Event::HostReady(_)) => robot.event(ready),
                Ok(answer) if robot.rehearsing() => {
                    robot.rehearsed(match answer {
                        Event::HostProposal(_) => Ok(()),
                        Event::HostOutOfMemory { .. } => Err(HostTrouble::Memory),
                        _ => Err(HostTrouble::Models),
                    });
                    Ok(())
                }
                Ok(answer) => {
                    asked = None;
                    robot.event(answer)
                }
            };
            handled.unwrap_or_default();
        }
    }
}
