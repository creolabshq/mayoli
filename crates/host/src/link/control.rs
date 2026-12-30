use std::fmt;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use mayoli_core::{QuizConfig, Route};
use mayoli_modules::quiz::Settings;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use snow::{Builder, HandshakeState, TransportState};
use zeroize::Zeroizing;

use super::{Error, Fingerprint, PublicKey, StaticSecret, TAG};

pub const PORT: u16 = 47_151;
pub const PRESENCE_LIMIT: Duration = Duration::from_secs(6);
pub const TRANSFER_LIMIT: Duration = Duration::from_secs(5);
pub const DECISION_LIMIT: Duration = Duration::from_secs(60);

const CHUNK: usize = 4096;
const MAX_MESSAGE: usize = 64 * 1024;
const MAX_HANDSHAKE: usize = 128;
const LONGEST_NAME: usize = 100;
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LENGTH: usize = 12;

pub fn deadlines(stream: &TcpStream, read: Duration) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(read))?;
    stream.set_write_timeout(Some(TRANSFER_LIMIT))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Network {
    Lan,
    Tailscale,
}

impl From<Network> for Route {
    fn from(network: Network) -> Self {
        match network {
            Network::Lan => Self::Lan,
            Network::Tailscale => Self::Tailscale,
        }
    }
}

impl From<Route> for Network {
    fn from(route: Route) -> Self {
        match route {
            Route::Lan => Self::Lan,
            Route::Tailscale => Self::Tailscale,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity([u8; 32]);

impl Identity {
    pub fn of(secret: &StaticSecret) -> Self {
        Self(PublicKey::from(secret).to_bytes())
    }

    pub fn key(self) -> PublicKey {
        self.0.into()
    }

    pub fn short(self) -> String {
        self.to_string().chars().take(9).collect()
    }

    pub fn parse(text: &str) -> Option<Self> {
        let digits: Vec<_> = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_digit(16))
            .collect::<Option<_>>()?;
        let bytes: Vec<_> = digits
            .chunks(2)
            .map(|pair| pair.iter().fold(0, |byte, digit| byte << 4 | *digit as u8))
            .collect();
        (digits.len() == 64).then_some(())?;
        bytes.try_into().ok().map(Self)
    }
}

impl fmt::Display for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, pair) in self.0.chunks(2).enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            for byte in pair {
                write!(f, "{byte:02x}")?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code(Zeroizing<String>);

impl Code {
    pub fn random() -> Self {
        let bytes = StaticSecret::random().to_bytes();
        let letters = bytes.iter().take(CODE_LENGTH);
        let letters = letters.map(|byte| char::from(CODE_ALPHABET[usize::from(byte % 32)]));
        Self(Zeroizing::new(letters.collect()))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let letters: Zeroizing<String> = Zeroizing::new(
            text.chars()
                .filter(|c| !c.is_whitespace() && *c != '-')
                .map(|c| match c.to_ascii_uppercase() {
                    'O' => '0',
                    'I' | 'L' => '1',
                    c => c,
                })
                .collect(),
        );
        let known = letters.bytes().all(|b| CODE_ALPHABET.contains(&b));
        (letters.len() == CODE_LENGTH && known).then_some(Self(letters))
    }

    fn key(&self) -> Zeroizing<[u8; 32]> {
        let digest = Sha256::new()
            .chain_update(b"mayoli/code/1")
            .chain_update(self.0.as_bytes());
        Zeroizing::new(digest.finalize().into())
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, letter) in self.0.chars().enumerate() {
            if index > 0 && index % 4 == 0 {
                f.write_str("-")?;
            }
            write!(f, "{letter}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Voice(Route),
    Control,
    Pairing,
    Invitation,
}

const PURPOSES: [Purpose; 5] = [
    Purpose::Voice(Route::Lan),
    Purpose::Voice(Route::Tailscale),
    Purpose::Control,
    Purpose::Pairing,
    Purpose::Invitation,
];

impl Purpose {
    pub fn announce(self, mut stream: impl Write) -> Result<(), Error> {
        let index = PURPOSES.iter().position(|purpose| *purpose == self);
        let code = index.ok_or(Error::InvalidInput)? as u8;
        stream.write_all(&[code]).map_err(|_| Error::Link)
    }

    pub fn hear(mut stream: impl Read) -> Result<Self, Error> {
        let mut code = [0];
        stream.read_exact(&mut code).map_err(|_| Error::Link)?;
        let purpose = PURPOSES.get(usize::from(code[0])).copied();
        purpose.ok_or(Error::Link)
    }

    fn with_code(self) -> Result<&'static [u8], Error> {
        match self {
            Self::Pairing => Ok(b"mayoli/pairing/1"),
            Self::Invitation => Ok(b"mayoli/invitation/1"),
            _ => Err(Error::InvalidInput),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Status,
    JoinWifi {
        name: String,
        password: Zeroizing<String>,
    },
    Accept(Identity),
    Dismiss(Identity),
    RemoveDevice(Identity),
    SelectHost(Identity),
    InviteHost,
    Authorize {
        host: Identity,
        network: Network,
        revision: u64,
    },
    Revoke {
        host: Identity,
        network: Network,
    },
    RestoreProtection,
    Install {
        replaces: Option<Fingerprint>,
        interrupt: bool,
    },
    Remove {
        id: String,
        game: Fingerprint,
        interrupt: bool,
    },
    PlayNext(String),
    Configure {
        id: String,
        settings: Settings,
    },
    ReduceMotion(bool),
    Notices,
    Rehearse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Done {
    Applied,
    Waiting,
    Joined(String),
    Invited(Code),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    Denied,
    Playing,
    Changed,
    TooMany,
    Wifi,
    NoHost,
    Failed(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Denied => "Mayoli a refusé cette demande",
            Self::Playing => "Une partie est en cours",
            Self::Changed => "Le robot a changé depuis cette demande",
            Self::TooMany => "Quatre appareils sont déjà autorisés",
            Self::Wifi => "Mayoli n’a pas pu rejoindre ce Wi-Fi",
            Self::NoHost => "Aucun hôte n’est relié au robot",
            Self::Failed(reason) => reason,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelved {
    pub id: String,
    pub title: String,
    pub author: String,
    pub author_key: [u8; 32],
    pub version: u32,
    pub game: Fingerprint,
    pub settings: Option<Settings>,
    pub blocked: Option<String>,
}

impl Shelved {
    pub fn of(slot: &mayoli_modules::Slot<'_>) -> Option<Self> {
        let package = slot.active()?;
        let manifest = package.manifest();
        let short = |text: &str| text.chars().take(LONGEST_NAME).collect();
        Some(Self {
            id: manifest.id.clone(),
            title: short(&manifest.title),
            author: short(&manifest.author),
            author_key: package.author_key(),
            version: manifest.version,
            game: package.fingerprint(),
            settings: slot.settings().map(QuizConfig::into),
            blocked: slot.block().map(|block| match block {
                mayoli_modules::Block::Recalled { reason }
                | mayoli_modules::Block::Incompatible { reason, .. } => reason.to_owned(),
            }),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub home: bool,
    pub devices: Vec<Identity>,
    pub asking: Option<Identity>,
    pub host: Option<Identity>,
    pub networks: Vec<Network>,
    pub revision: u64,
    pub answering: Option<Network>,
    pub trouble: Option<String>,
    pub listening: bool,
    pub playing: bool,
    pub incident: bool,
    pub games: Vec<Shelved>,
    pub next: String,
    pub reduced_motion: bool,
    pub notices: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    pub outcome: Result<Done, Refusal>,
    pub status: Option<Status>,
}

pub struct Channel<S> {
    stream: S,
    transport: TransportState,
    peer: Identity,
}

fn shake<S: Read + Write>(mut state: HandshakeState, mut stream: S) -> Result<Channel<S>, Error> {
    while !state.is_handshake_finished() {
        let mut message = [0; MAX_HANDSHAKE];
        if state.is_my_turn() {
            let len = state.write_message(&[], &mut message)?;
            stream
                .write_all(&[len as u8])
                .and_then(|()| stream.write_all(&message[..len]))
                .map_err(|_| Error::Link)?;
        } else {
            let mut len = [0];
            stream.read_exact(&mut len).map_err(|_| Error::Link)?;
            let message = message.get_mut(..usize::from(len[0])).ok_or(Error::Link)?;
            stream.read_exact(message).map_err(|_| Error::Link)?;
            state.read_message(message, &mut [])?;
        }
    }
    let peer = state.get_remote_static().ok_or(Error::Link)?;
    let peer = Identity(peer.try_into().map_err(|_| Error::Link)?);
    Ok(Channel {
        stream,
        transport: state.into_transport_mode()?,
        peer,
    })
}

fn builder<'a>(
    pattern: &str,
    prologue: &'a [u8],
    secret: &'a StaticSecret,
) -> Result<Builder<'a>, Error> {
    Ok(Builder::new(pattern.parse()?)
        .prologue(prologue)
        .local_private_key(secret.as_bytes()))
}

fn control(secret: &StaticSecret) -> Result<Builder<'_>, Error> {
    let pattern = "Noise_IK_25519_ChaChaPoly_SHA256";
    builder(pattern, b"mayoli/control/1", secret)
}

fn meeting(purpose: Purpose, secret: &StaticSecret) -> Result<Builder<'_>, Error> {
    let pattern = "Noise_XXpsk3_25519_ChaChaPoly_SHA256";
    builder(pattern, purpose.with_code()?, secret)
}

impl<S: Read + Write> Channel<S> {
    pub fn call(stream: S, secret: &StaticSecret, target: Identity) -> Result<Self, Error> {
        let state = control(secret)?
            .remote_public_key(target.key().as_bytes())
            .build_initiator()?;
        shake(state, stream)
    }

    pub fn answer(stream: S, secret: &StaticSecret) -> Result<Self, Error> {
        shake(control(secret)?.build_responder()?, stream)
    }

    pub fn meet(
        stream: S,
        purpose: Purpose,
        secret: &StaticSecret,
        code: &Code,
    ) -> Result<Self, Error> {
        let key = code.key();
        let state = meeting(purpose, secret)?.psk(3, &*key).build_initiator()?;
        shake(state, stream)
    }

    pub fn welcome(
        stream: S,
        purpose: Purpose,
        secret: &StaticSecret,
        code: &Code,
    ) -> Result<Self, Error> {
        let key = code.key();
        let state = meeting(purpose, secret)?.psk(3, &*key).build_responder()?;
        shake(state, stream)
    }

    pub fn peer(&self) -> Identity {
        self.peer
    }

    pub fn stream(&self) -> &S {
        &self.stream
    }

    pub fn send(&mut self, message: &impl Serialize, file: &[u8]) -> Result<(), Error> {
        let message = serde_json::to_vec(message).map_err(|_| Error::InvalidInput)?;
        let message = Zeroizing::new(message);
        if message.len() > MAX_MESSAGE {
            return Err(Error::InvalidInput);
        }
        let mut header = [0; 8];
        header[..4].copy_from_slice(&(message.len() as u32).to_le_bytes());
        let size = u32::try_from(file.len()).map_err(|_| Error::InvalidInput)?;
        header[4..].copy_from_slice(&size.to_le_bytes());
        let mut encrypted = [0; CHUNK + TAG];
        for part in std::iter::once(&header[..])
            .chain(message.chunks(CHUNK))
            .chain(file.chunks(CHUNK))
        {
            let len = self.transport.write_message(part, &mut encrypted)?;
            self.stream
                .write_all(&encrypted[..len])
                .map_err(|_| Error::Link)?;
        }
        self.stream.flush().map_err(|_| Error::Link)
    }

    pub fn receive<T: DeserializeOwned>(&mut self, limit: usize) -> Result<(T, Vec<u8>), Error> {
        let header = self.part(8)?;
        let size = |bytes: &[u8]| -> Result<usize, Error> {
            Ok(u32::from_le_bytes(bytes.try_into().map_err(|_| Error::Link)?) as usize)
        };
        let (message, file) = (size(&header[..4])?, size(&header[4..])?);
        if message > MAX_MESSAGE || file > limit {
            return Err(Error::Link);
        }
        let message = self.part(message)?;
        let file = std::mem::take(&mut *self.part(file)?);
        let message = serde_json::from_slice(&message).map_err(|_| Error::Link)?;
        Ok((message, file))
    }

    fn part(&mut self, size: usize) -> Result<Zeroizing<Vec<u8>>, Error> {
        let mut plain = Zeroizing::new(Vec::new());
        plain
            .try_reserve_exact(size)
            .map_err(|_| Error::OutOfMemory)?;
        plain.resize(size, 0);
        let mut encrypted = [0; CHUNK + TAG];
        for part in plain.chunks_mut(CHUNK) {
            let block = &mut encrypted[..part.len() + TAG];
            self.stream.read_exact(block).map_err(|_| Error::Link)?;
            self.transport.read_message(block, part)?;
        }
        Ok(plain)
    }
}
