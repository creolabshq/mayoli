mod wire;

use std::io::{Read, Write};

use mayoli_core::{Action, Event, HostProposal, Route, VoiceLink};
use snow::{Builder, HandshakeState, TransportState};
pub use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::{Error, Input, MAX_SAMPLES};

const BLOCK: usize = 320;
const TAG: usize = 16;
const HEADER: usize = 64;
const FRAME: usize = HEADER + TAG;
type Hello = [u8; 48];

pub struct HostLink {
    transport: TransportState,
    link: VoiceLink,
}

pub struct TargetLink {
    transport: TransportState,
    link: VoiceLink,
}

pub struct AwaitTarget(HandshakeState, VoiceLink);
pub struct AwaitHost(TargetLink);

pub struct Capture {
    pub action: Action,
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

fn handshake<'a>(
    local: &'a StaticSecret,
    peer: &'a PublicKey,
    route: Route,
) -> Result<Builder<'a>, Error> {
    if !local.diffie_hellman(peer).was_contributory() || PublicKey::from(local) == *peer {
        return Err(Error::Link);
    }
    let prologue: &[u8] = match route {
        Route::Lan => b"mayoli/voice/1/lan",
        Route::Tailscale => b"mayoli/voice/1/tailscale",
    };
    Ok(Builder::new("Noise_KK_25519_ChaChaPoly_SHA256".parse()?)
        .prologue(prologue)
        .local_private_key(local.as_bytes())
        .remote_public_key(peer.as_bytes()))
}

impl AwaitTarget {
    pub fn finish(mut self, answer: &Hello) -> Result<(HostLink, [u8; TAG]), Error> {
        self.0.read_message(answer, &mut [])?;
        let mut state = self.0.into_transport_mode()?;
        let mut confirmation = [0; TAG];
        state.write_message(&[], &mut confirmation)?;
        Ok((
            HostLink {
                transport: state,
                link: self.1,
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
    ) -> Result<(AwaitTarget, Hello), Error> {
        let mut state = handshake(local, target, link.route)?.build_initiator()?;
        let mut hello = [0; 48];
        state.write_message(&[], &mut hello)?;
        Ok((AwaitTarget(state, link), hello))
    }

    pub fn receive(&mut self, mut stream: impl Read) -> Result<Capture, Error> {
        let mut frame = [0; FRAME];
        let mut header = Zeroizing::new([0; HEADER]);
        stream.read_exact(&mut frame).map_err(|_| Error::Link)?;
        self.transport.read_message(&frame, header.as_mut())?;
        let (action, count, clipped) = wire::request(&header, self.link)?;
        if !(1..=MAX_SAMPLES).contains(&count) {
            return Err(Error::Link);
        }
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
            action,
            samples,
            clipped,
        })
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
}

impl TargetLink {
    pub fn accept(
        local: &StaticSecret,
        host: &PublicKey,
        link: VoiceLink,
        hello: &Hello,
    ) -> Result<(AwaitHost, Hello), Error> {
        let mut state = handshake(local, host, link.route)?.build_responder()?;
        state.read_message(hello, &mut [])?;
        let mut answer = [0; 48];
        state.write_message(&[], &mut answer)?;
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
        pcm: &[i16],
        clipped: bool,
        mut stream: impl Write,
    ) -> Result<(), Error> {
        if !(1..=MAX_SAMPLES).contains(&pcm.len()) {
            return Err(Error::InvalidInput);
        }
        let mut header = Zeroizing::new([0; HEADER]);
        wire::write_request(&mut header, self.link, action, pcm.len() as u32, clipped)?;
        let mut encrypted = [0; BLOCK * 2 + TAG];
        let len = self
            .transport
            .write_message(header.as_ref(), &mut encrypted)?;
        stream
            .write_all(&encrypted[..len])
            .map_err(|_| Error::Link)?;
        let mut bytes = Zeroizing::new([0; BLOCK * 2]);
        for chunk in pcm.chunks(BLOCK) {
            for (dst, sample) in bytes.chunks_exact_mut(2).zip(chunk) {
                dst.copy_from_slice(&sample.to_le_bytes());
            }
            let len = self
                .transport
                .write_message(&bytes[..chunk.len() * 2], &mut encrypted)?;
            stream
                .write_all(&encrypted[..len])
                .map_err(|_| Error::Link)?;
        }
        Ok(())
    }

    pub fn result(&mut self, frame: &[u8; FRAME]) -> Result<Event, Error> {
        let mut header = Zeroizing::new([0; HEADER]);
        self.transport.read_message(frame, header.as_mut())?;
        wire::reply(&header, self.link)
    }
}
