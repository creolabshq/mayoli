mod wire;

use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::num::NonZeroU64;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mayoli_core::{
    Action, Core, Event, HostProposal, HostTurnRequest, ListenId, PhaseKind, QuestionId, ReplyId,
    RequestAttempt, Route, StepOutput, TargetCapabilities, TurnContext, TurnStageKind, VoiceLink,
    confirm_correct,
};
use mayoli_modules::{Game, MAX_COMPUTED_BYTES, Package};
use snow::{Builder, HandshakeState, TransportState};
pub use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

use crate::line::route_of;
use crate::sound::voiced;
use crate::{Cancel, Error, Input, MAX_SAMPLES};

const BLOCK: usize = 320;
const TAG: usize = 16;
const HEADER: usize = 64;
const SEAT: usize = 18;
pub const FRAME: usize = HEADER + TAG;
pub const PORT: u16 = 47_151;
pub const PRESENCE_LIMIT: Duration = Duration::from_secs(6);
pub const TRANSFER_LIMIT: Duration = Duration::from_secs(5);
pub const DECISION_LIMIT: Duration = Duration::from_secs(60);
pub const HELLO: usize = 32 + SEAT + TAG;
type Hello = [u8; HELLO];
type Welcome = [u8; 80];
type Fingerprint = [u8; 32];

pub struct HostLink {
    transport: TransportState,
    link: VoiceLink,
    game: Fingerprint,
}

pub struct TargetLink {
    transport: TransportState,
    link: VoiceLink,
}

pub struct AwaitTarget(HandshakeState, VoiceLink);
pub struct AwaitHost(TargetLink);

pub struct Recording {
    destination: VoiceLink,
    listen_id: ListenId,
    samples: Mutex<Zeroizing<Vec<i16>>>,
    clipped: bool,
    cancel: Cancel,
}

impl Recording {
    pub fn new(
        core: &Core,
        listen_id: ListenId,
        samples: Zeroizing<Vec<i16>>,
        clipped: bool,
    ) -> Result<Self, Error> {
        let state = core.snapshot();
        let destination = state
            .connected
            .filter(|link| core.access().allows(*link))
            .ok_or(Error::InvalidInput)?;
        if state.stage != TurnStageKind::AwaitingHost
            || state.active_listen_id != Some(listen_id)
            || !(1..=MAX_SAMPLES).contains(&samples.len())
        {
            return Err(Error::InvalidInput);
        }
        Ok(Self {
            destination,
            listen_id,
            samples: Mutex::new(samples),
            clipped,
            cancel: Cancel::default(),
        })
    }

    pub fn rehearsal(
        package: &Package<'_>,
        destination: VoiceLink,
        capabilities: TargetCapabilities,
    ) -> Result<(Action, Self), Error> {
        let (phase, question, turn, reply) = match &package.manifest().game {
            Game::Quiz { animals, .. } => {
                let question = QuestionId(animals.first().ok_or(Error::Game)?.id);
                let reply = confirm_correct(question).ok_or(Error::Game)?;
                (PhaseKind::InQuestion, Some(question), None, reply)
            }
            Game::Dialogue { turns, .. } => {
                let prompt = ReplyId(turns.first().ok_or(Error::Game)?.prompt);
                (PhaseKind::Dialogue, None, Some(0), prompt)
            }
        };
        let clip = package.clip(reply).ok_or(Error::Game)?;
        let listen_id = ListenId::new(NonZeroU64::MAX);
        let action = Action::RequestHostTurn(HostTurnRequest {
            destination,
            listen_id,
            attempt: RequestAttempt::Initial,
            context: TurnContext {
                phase,
                dialogue_turn: turn,
                current_question: question,
                question_index: 0,
                total_questions: 1,
                score: 0,
                attempts_used: 0,
                attempts_remaining: 1,
                hints_used: 0,
                hints_remaining: 0,
                max_points_this_question: 1,
                awaiting_confirmation: false,
                capabilities,
            },
            previous_rejection: None,
        });
        let recording = Self {
            destination,
            listen_id,
            samples: Mutex::new(Zeroizing::new(voiced(clip).take(MAX_SAMPLES).collect())),
            clipped: false,
            cancel: Cancel::default(),
        };
        Ok((action, recording))
    }

    pub fn handle(&self, step: &StepOutput) {
        self.follow(&step.actions);
    }

    pub fn follow<'a>(&self, actions: impl IntoIterator<Item = &'a Action>) {
        if actions.into_iter().any(|action| match action {
            Action::StopSending => true,
            Action::ClearExchange { listen_id } => listen_id.is_none_or(|id| id == self.listen_id),
            _ => false,
        }) {
            self.cancel.interrupt();
            self.samples
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .zeroize();
        }
    }

    pub fn interrupted(&self) -> bool {
        self.cancel.check().is_err()
    }

    fn samples(&self) -> Result<MutexGuard<'_, Zeroizing<Vec<i16>>>, Error> {
        let samples = self.samples.lock().map_err(|_| Error::Engine)?;
        self.cancel.check()?;
        Ok(samples)
    }

    fn write(&self, stream: &mut impl Write, mut frame: &[u8]) -> Result<(), Error> {
        self.cancel.check()?;
        while !frame.is_empty() {
            let written = stream.write(frame);
            self.cancel.check()?;
            match written {
                Ok(0) => return Err(Error::Link),
                Ok(n) => frame = frame.get(n..).ok_or(Error::Link)?,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::Link),
            }
        }
        Ok(())
    }
}

pub struct Capture {
    pub action: Action,
    pub computed: Zeroizing<String>,
    pub samples: Zeroizing<Vec<i16>>,
    pub clipped: bool,
}

impl Capture {
    pub fn input(&mut self) -> Input<'_> {
        Input::Audio {
            samples: &mut self.samples,
            clipped: self.clipped,
        }
    }
}

impl From<snow::Error> for Error {
    fn from(_: snow::Error) -> Self {
        Self::Link
    }
}

pub fn deadlines(stream: &TcpStream, read: Duration) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(read))?;
    stream.set_write_timeout(Some(TRANSFER_LIMIT))
}

pub fn announce(mut stream: impl Write, route: Route) -> Result<(), Error> {
    let route = u8::from(route == Route::Tailscale);
    stream.write_all(&[route]).map_err(|_| Error::Link)
}

pub fn announced(mut stream: impl Read) -> Result<Route, Error> {
    let mut route = [0];
    stream.read_exact(&mut route).map_err(|_| Error::Link)?;
    match route {
        [0] => Ok(Route::Lan),
        [1] => Ok(Route::Tailscale),
        _ => Err(Error::Link),
    }
}

fn seat(address: SocketAddr) -> [u8; SEAT] {
    let mut seat = [0; SEAT];
    let (ip, port) = seat.split_at_mut(16);
    ip.copy_from_slice(&match address.ip() {
        IpAddr::V4(ip) => ip.to_ipv6_mapped().octets(),
        IpAddr::V6(ip) => ip.octets(),
    });
    port.copy_from_slice(&address.port().to_be_bytes());
    seat
}

fn at_home(there: SocketAddr, claimed: &[u8; SEAT]) -> bool {
    there.ip().to_canonical().is_loopback()
        || (route_of(there.ip()) == Some(Route::Lan) && *claimed == seat(there))
}

fn handshake<'a>(
    local: &'a StaticSecret,
    peer: &'a PublicKey,
    route: Route,
) -> Result<Builder<'a>, Error> {
    if !local.diffie_hellman(peer).was_contributory() || PublicKey::from(local) == *peer {
        return Err(Error::Link);
    }
    let prologue: &[u8] = match route {
        Route::Lan => b"mayoli/voice/3/lan",
        Route::Tailscale => b"mayoli/voice/3/tailscale",
    };
    Ok(Builder::new("Noise_KK_25519_ChaChaPoly_SHA256".parse()?)
        .prologue(prologue)
        .local_private_key(local.as_bytes())
        .remote_public_key(peer.as_bytes()))
}

impl AwaitTarget {
    pub fn finish(mut self, answer: &Welcome) -> Result<(HostLink, [u8; TAG]), Error> {
        let mut game = [0; 32];
        self.0.read_message(answer, &mut game)?;
        let mut state = self.0.into_transport_mode()?;
        let mut confirmation = [0; TAG];
        state.write_message(&[], &mut confirmation)?;
        Ok((
            HostLink {
                transport: state,
                link: self.1,
                game,
            },
            confirmation,
        ))
    }
}

impl AwaitHost {
    pub fn finish(mut self, confirmation: &[u8; TAG]) -> Result<TargetLink, Error> {
        self.0.transport.read_message(confirmation, &mut [])?;
        Ok(self.0)
    }
}

impl HostLink {
    pub fn initiate(
        local: &StaticSecret,
        target: &PublicKey,
        link: VoiceLink,
        here: SocketAddr,
    ) -> Result<(AwaitTarget, Hello), Error> {
        let mut state = handshake(local, target, link.route)?.build_initiator()?;
        let mut hello = [0; HELLO];
        state.write_message(&seat(here), &mut hello)?;
        Ok((AwaitTarget(state, link), hello))
    }

    pub fn game(&self) -> Fingerprint {
        self.game
    }

    pub fn receive(&mut self, mut stream: impl Read) -> Result<Capture, Error> {
        let mut frame = [0; FRAME];
        let mut header = Zeroizing::new([0; HEADER]);
        stream.read_exact(&mut frame).map_err(|_| Error::Link)?;
        self.transport.read_message(&frame, header.as_mut())?;
        let request = wire::request(&header, self.link)?;
        let count = request.samples;
        let computed = self.computed(&mut stream, request.computed)?;
        let mut samples = Zeroizing::new(Vec::new());
        samples
            .try_reserve_exact(count)
            .map_err(|_| Error::OutOfMemory)?;
        let mut encrypted = [0; BLOCK * 2 + TAG];
        let mut pcm = Zeroizing::new([0; BLOCK * 2]);
        while samples.len() < count {
            let bytes = (count - samples.len()).min(BLOCK) * 2;
            let block = &mut encrypted[..bytes + TAG];
            stream.read_exact(block).map_err(|_| Error::Link)?;
            self.transport.read_message(block, pcm.as_mut())?;
            samples.extend(
                pcm[..bytes]
                    .chunks_exact(2)
                    .map(|p| i16::from_le_bytes([p[0], p[1]])),
            );
        }
        Ok(Capture {
            action: request.action,
            computed,
            samples,
            clipped: request.clipped,
        })
    }

    fn computed(&mut self, stream: &mut impl Read, len: usize) -> Result<Zeroizing<String>, Error> {
        let mut text = Zeroizing::new(String::new());
        if len == 0 {
            return Ok(text);
        }
        let mut encrypted = [0; MAX_COMPUTED_BYTES + TAG];
        let mut bytes = Zeroizing::new([0; MAX_COMPUTED_BYTES]);
        let block = &mut encrypted[..len + TAG];
        stream.read_exact(block).map_err(|_| Error::Link)?;
        self.transport.read_message(block, bytes.as_mut())?;
        text.try_reserve_exact(len)
            .map_err(|_| Error::OutOfMemory)?;
        text.push_str(std::str::from_utf8(&bytes[..len]).map_err(|_| Error::Link)?);
        Ok(text)
    }

    pub fn reply(
        &mut self,
        action: Action,
        decision: Result<HostProposal, Error>,
    ) -> Result<[u8; FRAME], Error> {
        let mut frame = [0; FRAME];
        let mut header = Zeroizing::new([0; HEADER]);
        wire::write_reply(&mut header, self.link, action, decision)?;
        self.transport.write_message(header.as_ref(), &mut frame)?;
        Ok(frame)
    }

    pub fn presence(&mut self, ready: Result<(), Error>) -> Result<[u8; FRAME], Error> {
        let mut frame = [0; FRAME];
        self.transport
            .write_message(&wire::write_presence(ready)?, &mut frame)?;
        Ok(frame)
    }
}

impl TargetLink {
    pub fn voice_link(&self) -> VoiceLink {
        self.link
    }

    pub fn accept(
        local: &StaticSecret,
        host: &PublicKey,
        link: VoiceLink,
        there: SocketAddr,
        game: Fingerprint,
        hello: &Hello,
    ) -> Result<(AwaitHost, Welcome), Error> {
        let mut state = handshake(local, host, link.route)?.build_responder()?;
        let mut claimed = [0; SEAT];
        state.read_message(hello, &mut claimed)?;
        if link.route == Route::Lan && !at_home(there, &claimed) {
            return Err(Error::Link);
        }
        let mut answer = [0; 80];
        state.write_message(&game, &mut answer)?;
        Ok((
            AwaitHost(TargetLink {
                transport: state.into_transport_mode()?,
                link,
            }),
            answer,
        ))
    }

    pub fn send(
        &mut self,
        action: Action,
        computed: &str,
        recording: &Recording,
        mut stream: impl Write,
    ) -> Result<(), Error> {
        let count = recording.samples()?.len();
        let mut header = Zeroizing::new([0; HEADER]);
        wire::write_request(
            &mut header,
            self.link,
            action,
            computed,
            recording,
            count as u32,
        )?;
        let mut encrypted = [0; MAX_COMPUTED_BYTES + TAG];
        let len = self
            .transport
            .write_message(header.as_ref(), &mut encrypted)?;
        recording.write(&mut stream, &encrypted[..len])?;
        if !computed.is_empty() {
            let len = self
                .transport
                .write_message(computed.as_bytes(), &mut encrypted)?;
            recording.write(&mut stream, &encrypted[..len])?;
        }
        for offset in (0..count).step_by(BLOCK) {
            let len = {
                let pcm = recording.samples()?;
                let chunk = &pcm[offset..(offset + BLOCK).min(count)];
                let mut bytes = Zeroizing::new([0; BLOCK * 2]);
                for (dst, sample) in bytes.chunks_exact_mut(2).zip(chunk) {
                    dst.copy_from_slice(&sample.to_le_bytes());
                }
                self.transport
                    .write_message(&bytes[..chunk.len() * 2], &mut encrypted)?
            };
            recording.write(&mut stream, &encrypted[..len])?;
        }
        Ok(())
    }

    pub fn result(&mut self, frame: &[u8; FRAME]) -> Result<Event, Error> {
        let mut header = Zeroizing::new([0; HEADER]);
        self.transport.read_message(frame, header.as_mut())?;
        if let Some(ready) = wire::presence(&header)? {
            return ready.map(|()| Event::HostReady(self.link));
        }
        wire::reply(&header, self.link)
    }
}
