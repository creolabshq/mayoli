use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mayoli_core::{Action, VoiceLink};
use mayoli_host::line::greet;
use mayoli_host::link::{Capture, HostLink, PublicKey, StaticSecret, TRANSFER_LIMIT, announce};
use mayoli_host::{Cancel, Error, Host, Judge, Module, Transcriber, Transcript};
use mayoli_modules::Package;

use crate::phone::{Result, lock};

const PULSE: Duration = Duration::from_millis(10);

struct Ears(&'static str);

impl Transcriber for Ears {
    fn french(&mut self, pcm: &[i16], _: &Cancel) -> Result<Transcript, Error> {
        assert!(pcm.iter().any(|sample| *sample != 0));
        Ok(Transcript {
            words: self.0.to_owned().into(),
            uncertain: false,
        })
    }
}

struct Judgement(&'static str, char);

impl Judge for Judgement {
    fn choose(&mut self, _: &str, words: &str, choices: u8, _: &Cancel) -> Result<u8, Error> {
        assert_eq!(words, self.0);
        let choice = ('A'..='Z').position(|letter| letter == self.1);
        let choice = choice.and_then(|index| u8::try_from(index).ok());
        choice
            .filter(|index| *index < choices)
            .ok_or(Error::Malformed)
    }
}

#[derive(Default)]
struct Signal {
    off: AtomicBool,
    mute: AtomicBool,
    closed: AtomicBool,
    computed: Mutex<Option<String>>,
}

pub struct Computer {
    pub secret: StaticSecret,
    signal: Arc<Signal>,
    verdicts: Option<Sender<(&'static str, char)>>,
    visitor: Option<JoinHandle<()>>,
}

impl Default for Computer {
    fn default() -> Self {
        Self {
            secret: StaticSecret::random(),
            signal: Arc::default(),
            verdicts: None,
            visitor: None,
        }
    }
}

impl Computer {
    pub fn attend(&mut self, robot: SocketAddr, key: PublicKey, link: VoiceLink, games: &[&[u8]]) {
        self.leave();
        let (verdicts, inbox) = channel();
        self.signal = Arc::default();
        self.verdicts = Some(verdicts);
        let (signal, secret) = (self.signal.clone(), self.secret.clone());
        let games: Vec<_> = games.iter().map(|game| game.to_vec()).collect();
        self.visitor = Some(thread::spawn(move || {
            while !signal.closed.load(Ordering::Acquire) {
                if !signal.off.load(Ordering::Acquire) {
                    visit(robot, &secret, &key, link, &games, &signal, &inbox);
                }
                thread::sleep(PULSE);
            }
        }));
    }

    pub fn leave(&mut self) {
        self.signal.closed.store(true, Ordering::Release);
        drop(self.visitor.take().map(JoinHandle::join));
    }

    pub fn hang_up(&self) {
        self.signal.off.store(true, Ordering::Release);
    }

    pub fn fall_silent(&self) {
        self.signal.mute.store(true, Ordering::Release);
    }

    pub fn call_back(&self) {
        self.signal.off.store(false, Ordering::Release);
        self.signal.mute.store(false, Ordering::Release);
    }

    pub fn understands(&self, words: &'static str, letter: char) {
        let verdicts = self.verdicts.as_ref().expect("the computer is attending");
        verdicts.send((words, letter)).expect("the computer is on");
    }

    pub fn computed(&self) -> Option<String> {
        lock(&self.signal.computed).take()
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        self.leave();
    }
}

fn visit(
    robot: SocketAddr,
    secret: &StaticSecret,
    key: &PublicKey,
    link: VoiceLink,
    games: &[Vec<u8>],
    signal: &Signal,
    verdicts: &Receiver<(&'static str, char)>,
) {
    if let Ok(stream) = TcpStream::connect(robot) {
        let met = announce(&stream, link.route)
            .ok()
            .and_then(|()| greet(&stream, link, secret, key));
        if let Some(link) = met {
            listen(&stream, link, games, signal, verdicts).unwrap_or_default();
        }
        stream.shutdown(Shutdown::Both).unwrap_or_default();
    }
}

fn listen(
    mut stream: &TcpStream,
    mut link: HostLink,
    games: &[Vec<u8>],
    signal: &Signal,
    verdicts: &Receiver<(&'static str, char)>,
) -> Result<()> {
    let games: Vec<_> = games
        .iter()
        .map(|file| Package::verify(file.as_slice()))
        .collect::<Result<_, _>>()?;
    let game = games.iter().find(|game| game.fingerprint() == link.game());
    let mut asked: Option<Capture> = None;
    while !signal.off.load(Ordering::Acquire) && !signal.closed.load(Ordering::Acquire) {
        if !signal.mute.load(Ordering::Acquire) {
            let presence = link.presence(game.map(drop).ok_or(Error::Game))?;
            stream.write_all(&presence)?;
        }
        stream.set_read_timeout(Some(PULSE))?;
        match stream.peek(&mut [0]) {
            Ok(0) => return Ok(()),
            Ok(_) => {
                stream.set_read_timeout(Some(TRANSFER_LIMIT))?;
                let capture = link.receive(stream)?;
                *lock(&signal.computed) = Some(capture.computed.to_string());
                asked = Some(capture);
            }
            Err(_) => {}
        }
        let Some(capture) = &mut asked else {
            continue;
        };
        if let Ok((words, letter)) = verdicts.try_recv() {
            let game = game.ok_or(Error::Game)?;
            let decision = decide(game, capture, words, letter);
            stream.write_all(&link.reply(capture.action, decision)?)?;
            asked = None;
        }
    }
    Ok(())
}

fn decide(
    game: &Package<'_>,
    capture: &mut Capture,
    words: &'static str,
    letter: char,
) -> Result<mayoli_core::HostProposal, Error> {
    let host = Host::new(Ears(words), Judgement(words, letter));
    let (action, cancel) = (capture.action, Cancel::default());
    match action {
        Action::RequestHostTurn(request) => {
            let module = Module::from_package(game, request.context, &capture.computed)?;
            let mut turns = host.start()?;
            turns.turn(request, &module, capture.input(), &cancel)
        }
        _ => host
            .start()?
            .pause_command(action, capture.input(), &cancel),
    }
}

pub struct Relay {
    pub address: SocketAddr,
    budget: Arc<Mutex<Option<usize>>>,
}

impl Relay {
    pub fn to(destination: SocketAddr) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let budget = Arc::<Mutex<Option<usize>>>::default();
        let remaining = budget.clone();
        thread::spawn(move || {
            for near in listener.incoming().flatten() {
                let Ok(far) = TcpStream::connect(destination) else {
                    continue;
                };
                let (near, far) = (Arc::new(near), Arc::new(far));
                let back = (far.clone(), near.clone());
                let limit = remaining.clone();
                thread::spawn(move || carry(&near, &far, &limit));
                thread::spawn(move || carry(&back.0, &back.1, &Mutex::new(None)));
            }
        });
        Ok(Self { address, budget })
    }

    pub fn cut_after(&self, bytes: usize) {
        *lock(&self.budget) = Some(bytes);
    }

    pub fn is_cut(&self) -> bool {
        *lock(&self.budget) == Some(0)
    }

    pub fn repair(&self) {
        *lock(&self.budget) = None;
    }
}

fn carry(mut from: &TcpStream, mut to: &TcpStream, budget: &Mutex<Option<usize>>) {
    let mut bytes = [0; 4_096];
    while let Ok(count @ 1..) = from.read(&mut bytes) {
        let mut remaining = lock(budget);
        if let Some(left) = remaining.as_mut() {
            *left = left.saturating_sub(count);
        }
        if *remaining == Some(0) || to.write_all(&bytes[..count]).is_err() {
            break;
        }
    }
    drop((from.shutdown(Shutdown::Both), to.shutdown(Shutdown::Both)));
}
