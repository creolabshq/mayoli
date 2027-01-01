use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use mayoli_host::line::{POLL, hang_up, lock};
use mayoli_modules::Hex;

use crate::Trouble;
use crate::channel::{Channel, Line, Purpose};
use crate::robot::{Board, Entry, Robot};
use crate::wire::{Answer, Envelope, Welcome};

const VISITORS: usize = 8;

struct Visitor {
    stream: Arc<TcpStream>,
    known: AtomicBool,
}

type Visitors = Arc<Mutex<Vec<Arc<Visitor>>>>;

pub struct Service {
    open: Arc<AtomicBool>,
    visitors: Visitors,
    porter: Option<JoinHandle<()>>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
        for visitor in lock(&self.visitors).iter() {
            hang_up(&visitor.stream);
        }
        if let Some(porter) = self.porter.take() {
            drop(porter.join());
        }
    }
}

impl Service {
    pub fn start<B: Board>(listener: TcpListener, robot: Arc<Mutex<Robot<B>>>) -> io::Result<Self> {
        Self::admit(listener, move |stream, known| {
            Line::new(stream)
                .and_then(|line| visit(line, known, &robot))
                .unwrap_or_default();
        })
    }

    pub fn admit(
        listener: TcpListener,
        receive: impl Fn(Arc<TcpStream>, &AtomicBool) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        listener.set_nonblocking(true)?;
        let open = Arc::new(AtomicBool::new(true));
        let visitors = Visitors::default();
        let (still_open, admitted) = (open.clone(), visitors.clone());
        let receive = Arc::new(receive);
        let porter = thread::Builder::new().spawn(move || {
            while still_open.load(Ordering::Acquire) {
                let Ok((stream, _)) = listener.accept() else {
                    thread::sleep(POLL);
                    continue;
                };
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let mut present = lock(&admitted);
                present.retain(|visitor| Arc::strong_count(visitor) > 1);
                if present.len() >= VISITORS {
                    let stranger = |visitor: &Arc<Visitor>| !visitor.known.load(Ordering::Acquire);
                    let Some(oldest) = present.iter().position(stranger) else {
                        continue;
                    };
                    hang_up(&present.remove(oldest).stream);
                }
                let visitor = Arc::new(Visitor {
                    stream: Arc::new(stream),
                    known: AtomicBool::new(false),
                });
                present.push(visitor.clone());
                drop(present);
                let (receive, stream) = (receive.clone(), visitor.stream.clone());
                let guide = move || {
                    receive(visitor.stream.clone(), &visitor.known);
                    hang_up(&visitor.stream);
                };
                if thread::Builder::new().spawn(guide).is_err() {
                    hang_up(&stream);
                }
            }
        })?;
        Ok(Self {
            open,
            visitors,
            porter: Some(porter),
        })
    }
}

fn visit<B: Board>(
    mut line: Line,
    known: &AtomicBool,
    robot: &Mutex<Robot<B>>,
) -> Result<(), Trouble> {
    let secret = lock(robot).secret();
    match line.purpose()? {
        Purpose::Session => {
            let (channel, peer) = Channel::answer(line, &secret)?;
            let key = Hex(peer.to_bytes());
            known.store(lock(robot).admitted(&key).is_ok(), Ordering::Release);
            session(channel, &key, robot)
        }
        purpose => {
            let (id, code) = lock(robot).take_attempt(purpose).unzip();
            let (mut channel, peer, name) =
                Channel::welcome(line, purpose, code.as_deref(), &secret)?;
            let id = id.ok_or(Trouble::Gesture)?;
            let key = Hex(peer.to_bytes());
            let entry = lock(robot).introduce(id, key, &name);
            known.store(entry.is_ok(), Ordering::Release);
            let admitted = match entry {
                Ok(Entry::Accepted) => Ok(Welcome::Accepted),
                Ok(Entry::AwaitApproval) => {
                    channel.send(&Ok::<_, Trouble>(Welcome::AwaitApproval))?;
                    await_approval(&channel, &key, robot).map(|()| Welcome::Accepted)
                }
                Err(trouble) => Err(trouble),
            };
            channel.send(&admitted)
        }
    }
}

fn await_approval<B: Board>(
    channel: &Channel,
    key: &Hex,
    robot: &Mutex<Robot<B>>,
) -> Result<(), Trouble> {
    while !lock(robot).admitted(key)? {
        if !channel.stays_quiet(POLL) {
            lock(robot).turn_away(key);
            return Err(Trouble::Unreachable);
        }
    }
    channel.wait(None)
}

fn session<B: Board>(
    mut channel: Channel,
    key: &Hex,
    robot: &Mutex<Robot<B>>,
) -> Result<(), Trouble> {
    loop {
        let envelope: Envelope = channel.receive()?;
        let answer = answer(&mut channel, key, envelope, robot);
        let removed = matches!(answer, Err(Trouble::Access));
        channel.send(&answer)?;
        if removed {
            return Ok(());
        }
    }
}

fn answer<B: Board>(
    channel: &mut Channel,
    key: &Hex,
    envelope: Envelope,
    robot: &Mutex<Robot<B>>,
) -> Result<Answer, Trouble> {
    let size = lock(robot).file_size(key, &envelope)?;
    let file = match size {
        Some(size) => {
            channel.send(&Ok::<_, Trouble>(Answer::SendFile))?;
            channel.receive_file(size)?
        }
        None => Vec::new(),
    };
    lock(robot)
        .execute(key, envelope.request, file)
        .map(|status| Answer::Status(Box::new(status)))
}
