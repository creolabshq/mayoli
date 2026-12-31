use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::Duration;

use serde::{Serialize, de::DeserializeOwned};
use snow::{Builder, HandshakeState, TransportState};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::Trouble;

const FRAME: usize = 16 * 1024;
const MESSAGE: usize = 256 * 1024;
const TAG: usize = 16;
const PATIENCE: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    Session,
    Controller,
    Host,
    Voice,
}

impl Purpose {
    const ALL: [Self; 4] = [Self::Session, Self::Controller, Self::Host, Self::Voice];

    fn prologue(self) -> &'static [u8] {
        match self {
            Self::Session => b"mayoli/setup/1/session",
            Self::Controller => b"mayoli/setup/1/controller",
            Self::Host => b"mayoli/setup/1/host",
            Self::Voice => b"mayoli/setup/1/voice",
        }
    }
}

pub(crate) struct Line(TcpStream);

impl Drop for Line {
    fn drop(&mut self) {
        drop(self.0.shutdown(Shutdown::Both));
    }
}

impl Line {
    pub fn new(stream: TcpStream) -> Result<Self, Trouble> {
        let line = Self(stream);
        line.0.set_nodelay(true).map_err(offline)?;
        line.0.set_write_timeout(Some(PATIENCE)).map_err(offline)?;
        line.wait(PATIENCE)?;
        Ok(line)
    }

    pub fn stream(&self) -> &TcpStream {
        &self.0
    }

    fn wait(&self, patience: Duration) -> Result<(), Trouble> {
        self.0.set_read_timeout(Some(patience)).map_err(offline)
    }

    fn stays_quiet(&self, patience: Duration) -> bool {
        let quiet = [ErrorKind::WouldBlock, ErrorKind::TimedOut];
        self.wait(patience).is_ok()
            && self
                .0
                .peek(&mut [0])
                .is_err_and(|error| quiet.contains(&error.kind()))
    }

    fn write(&mut self, frame: &[u8]) -> Result<(), Trouble> {
        let size = u16::try_from(frame.len()).map_err(offline)?.to_be_bytes();
        self.0.write_all(&size).map_err(offline)?;
        self.0.write_all(frame).map_err(offline)
    }

    fn read(&mut self) -> Result<Vec<u8>, Trouble> {
        let mut size = [0; 2];
        self.0.read_exact(&mut size).map_err(offline)?;
        let size = usize::from(u16::from_be_bytes(size));
        if size > FRAME + TAG {
            return Err(Trouble::Unreachable);
        }
        let mut frame = vec![0; size];
        self.0.read_exact(&mut frame).map_err(offline)?;
        Ok(frame)
    }

    pub fn announce(&mut self, purpose: Purpose) -> Result<(), Trouble> {
        self.write(&[purpose as u8])
    }

    pub fn purpose(&mut self) -> Result<Purpose, Trouble> {
        let frame = self.read()?;
        Purpose::ALL
            .into_iter()
            .find(|purpose| frame == [*purpose as u8])
            .ok_or(Trouble::Unreachable)
    }
}

fn offline<E>(_: E) -> Trouble {
    Trouble::Unreachable
}

fn shared_key(
    line: &mut Line,
    exchange: (Spake2<Ed25519Group>, Vec<u8>),
) -> Result<Zeroizing<Vec<u8>>, Trouble> {
    let (state, message) = exchange;
    line.write(&message)?;
    let answer = line.read()?;
    let key = state.finish(&answer).map_err(|_| Trouble::Code)?;
    Ok(Zeroizing::new(key))
}

fn names() -> (Identity, Identity) {
    (
        Identity::new(b"mayoli/device"),
        Identity::new(b"mayoli/robot"),
    )
}

fn builder<'a>(
    pattern: &str,
    purpose: Purpose,
    local: &'a StaticSecret,
) -> Result<Builder<'a>, Trouble> {
    Ok(Builder::new(pattern.parse().map_err(offline)?)
        .prologue(purpose.prologue())
        .local_private_key(local.as_bytes()))
}

const JOIN: &str = "Noise_XXpsk0_25519_ChaChaPoly_SHA256";
const SESSION: &str = "Noise_IK_25519_ChaChaPoly_SHA256";

pub(crate) struct Channel {
    line: Line,
    noise: TransportState,
}

struct Greeting {
    line: Line,
    noise: HandshakeState,
}

impl Greeting {
    fn say(&mut self, payload: &[u8]) -> Result<(), Trouble> {
        let mut frame = vec![0; payload.len() + 128];
        let size = self
            .noise
            .write_message(payload, &mut frame)
            .map_err(offline)?;
        self.line.write(&frame[..size])
    }

    fn hear(&mut self) -> Result<Vec<u8>, Trouble> {
        let frame = self.line.read()?;
        let mut payload = vec![0; frame.len()];
        let size = self
            .noise
            .read_message(&frame, &mut payload)
            .map_err(offline)?;
        payload.truncate(size);
        Ok(payload)
    }

    fn finish(self) -> Result<(Channel, PublicKey), Trouble> {
        let peer: [u8; 32] = self
            .noise
            .get_remote_static()
            .and_then(|key| key.try_into().ok())
            .ok_or(Trouble::Unreachable)?;
        Ok((
            Channel {
                line: self.line,
                noise: self.noise.into_transport_mode().map_err(offline)?,
            },
            peer.into(),
        ))
    }
}

impl Channel {
    pub fn join(
        mut line: Line,
        purpose: Purpose,
        code: &str,
        local: &StaticSecret,
        name: &str,
    ) -> Result<(Self, PublicKey), Trouble> {
        line.announce(purpose)?;
        if line.read()? != [1] {
            return Err(Trouble::Gesture);
        }
        let (device, robot) = names();
        let exchange = Spake2::start_a(&Password::new(code), &device, &robot);
        let key = shared_key(&mut line, exchange)?;
        let noise = builder(JOIN, purpose, local)?
            .psk(0, &key)
            .build_initiator()
            .map_err(offline)?;
        let mut greeting = Greeting { line, noise };
        greeting.say(&[])?;
        greeting.hear().map_err(|_| Trouble::Code)?;
        greeting.say(name.as_bytes())?;
        greeting.finish()
    }

    pub fn welcome(
        mut line: Line,
        purpose: Purpose,
        code: Option<&str>,
        local: &StaticSecret,
    ) -> Result<(Self, PublicKey, String), Trouble> {
        line.write(&[u8::from(code.is_some())])?;
        let code = code.ok_or(Trouble::Gesture)?;
        let (device, robot) = names();
        let exchange = Spake2::start_b(&Password::new(code), &device, &robot);
        let key = shared_key(&mut line, exchange)?;
        let noise = builder(JOIN, purpose, local)?
            .psk(0, &key)
            .build_responder()
            .map_err(offline)?;
        let mut greeting = Greeting { line, noise };
        greeting.hear().map_err(|_| Trouble::Code)?;
        greeting.say(&[])?;
        let name = String::from_utf8(greeting.hear()?).map_err(offline)?;
        let (channel, peer) = greeting.finish()?;
        Ok((channel, peer, name))
    }

    pub fn call(mut line: Line, local: &StaticSecret, robot: &PublicKey) -> Result<Self, Trouble> {
        line.announce(Purpose::Session)?;
        let noise = builder(SESSION, Purpose::Session, local)?
            .remote_public_key(robot.as_bytes())
            .build_initiator()
            .map_err(offline)?;
        let mut greeting = Greeting { line, noise };
        greeting.say(&[])?;
        greeting.hear()?;
        Ok(greeting.finish()?.0)
    }

    pub fn answer(line: Line, local: &StaticSecret) -> Result<(Self, PublicKey), Trouble> {
        let noise = builder(SESSION, Purpose::Session, local)?
            .build_responder()
            .map_err(offline)?;
        let mut greeting = Greeting { line, noise };
        greeting.hear()?;
        greeting.say(&[])?;
        greeting.finish()
    }

    pub fn wait(&self, patience: Option<Duration>) -> Result<(), Trouble> {
        self.line.wait(patience.unwrap_or(PATIENCE))
    }

    pub fn stays_quiet(&self, patience: Duration) -> bool {
        self.line.stays_quiet(patience)
    }

    pub fn handle(&self) -> Option<Line> {
        self.line.0.try_clone().ok().map(Line)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        let mut frame = vec![0; bytes.len() + TAG];
        self.noise
            .write_message(bytes, &mut frame)
            .map_err(offline)?;
        self.line.write(&frame)
    }

    fn read(&mut self) -> Result<Zeroizing<Vec<u8>>, Trouble> {
        let frame = self.line.read()?;
        let mut bytes = Zeroizing::new(vec![0; frame.len()]);
        let size = self
            .noise
            .read_message(&frame, &mut bytes)
            .map_err(offline)?;
        bytes.truncate(size);
        Ok(bytes)
    }

    pub fn send(&mut self, message: &impl Serialize) -> Result<(), Trouble> {
        let bytes = Zeroizing::new(serde_json::to_vec(message).map_err(offline)?);
        let size = u32::try_from(bytes.len()).map_err(offline)?;
        self.write(&size.to_be_bytes())?;
        self.send_file(&bytes)
    }

    pub fn receive<T: DeserializeOwned>(&mut self) -> Result<T, Trouble> {
        let size: [u8; 4] = self.read()?.as_slice().try_into().map_err(offline)?;
        let size = u32::from_be_bytes(size) as usize;
        if size > MESSAGE {
            return Err(Trouble::Unreachable);
        }
        let bytes = Zeroizing::new(self.receive_file(size)?);
        serde_json::from_slice(&bytes).map_err(offline)
    }

    pub fn send_file(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        bytes.chunks(FRAME).try_for_each(|chunk| self.write(chunk))
    }

    pub fn receive_file(&mut self, size: usize) -> Result<Vec<u8>, Trouble> {
        let mut file = Vec::new();
        file.try_reserve_exact(size).map_err(|_| Trouble::Size)?;
        while file.len() < size {
            let chunk = self.read()?;
            if chunk.is_empty() || chunk.len() > size - file.len() {
                return Err(Trouble::Unreachable);
            }
            file.extend_from_slice(&chunk);
        }
        Ok(file)
    }
}
