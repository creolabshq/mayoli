use std::fmt;
use std::net::IpAddr;

use mayoli_host::link::StaticSecret;
use mayoli_host::link::control::Request;
pub use mayoli_host::link::control::{Identity, Network};
use rune::credentials::{CredentialError, Credentials};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::line::{Dial, Place, route_of};
use crate::target::remote;

const SERVICE: &str = "mayoli";
const ACCOUNT: &str = "desktop";
const LONGEST_ADDRESS: usize = 253;
pub const MAX_PLANNED: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address(String);

impl Address {
    pub fn parse(text: &str, network: Network) -> Option<Self> {
        let name = text.trim();
        let wrong_network = name
            .parse::<IpAddr>()
            .is_ok_and(|ip| route_of(ip) != Some(network.into()));
        let usable = (1..=LONGEST_ADDRESS).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b))
            && !wrong_network;
        usable.then(|| Self(name.to_owned()))
    }

    pub fn private(text: &str) -> Option<Self> {
        Self::parse(text, Network::Lan).or_else(|| Self::parse(text, Network::Tailscale))
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    pub identity: Identity,
    pub network: Network,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Robot {
    pub identity: Identity,
    pub address: Address,
    pub adult: bool,
    pub serves: Option<Network>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Planned {
    RemoveDevice(Identity),
    Revoke {
        host: Identity,
        network: Network,
    },
    Install {
        game: [u8; 32],
        replaces: Option<[u8; 32]>,
    },
    Remove {
        id: String,
        game: [u8; 32],
    },
}

impl Planned {
    pub fn file(&self) -> Option<[u8; 32]> {
        match self {
            Self::Install { game, .. } => Some(*game),
            _ => None,
        }
    }

    pub fn ends_a_game(&self) -> bool {
        matches!(self, Self::Install { .. } | Self::Remove { .. })
    }

    pub fn installed(&self) -> Option<[u8; 32]> {
        match self {
            Self::Install { replaces, .. } => *replaces,
            Self::Remove { game, .. } => Some(*game),
            _ => None,
        }
    }

    pub fn supersedes(&self, other: &Self) -> bool {
        self == other || self.installed().is_some() && self.installed() == other.installed()
    }

    pub fn request(&self, interrupt: bool) -> Request {
        match self.clone() {
            Self::RemoveDevice(identity) => Request::RemoveDevice(identity),
            Self::Revoke { host, network } => Request::Revoke { host, network },
            Self::Install { replaces, .. } => Request::Install {
                replaces,
                interrupt,
            },
            Self::Remove { id, game } => Request::Remove {
                id,
                game,
                interrupt,
            },
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    secret: Zeroizing<[u8; 32]>,
    pub host: Option<(Peer, Address)>,
    pub guest: Option<Peer>,
    #[serde(default)]
    pub robot: Option<Robot>,
    #[serde(default)]
    pub planned: Vec<Planned>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            secret: Zeroizing::new(StaticSecret::random().to_bytes()),
            host: None,
            guest: None,
            robot: None,
            planned: Vec::new(),
        }
    }
}

impl Settings {
    pub fn load(store: &Credentials) -> Result<Option<Self>, CredentialError> {
        let stored = match store.read_account(SERVICE, ACCOUNT) {
            Err(CredentialError::Unsupported) => None,
            stored => stored?,
        };
        stored
            .map(|credential| {
                serde_json::from_slice(credential.secret()).map_err(|_| CredentialError::Invalid)
            })
            .transpose()
    }

    pub fn save(&self, store: &Credentials) -> Result<(), CredentialError> {
        let bytes = serde_json::to_vec(self).map_err(|_| CredentialError::Invalid)?;
        store.write_account(SERVICE, ACCOUNT, &Zeroizing::new(bytes))
    }

    pub fn secret(&self) -> StaticSecret {
        (*self.secret).into()
    }

    pub fn identity(&self) -> Identity {
        Identity::of(&self.secret())
    }

    pub fn followed(&self) -> Option<Robot> {
        let mut robot = self.robot.clone()?;
        let host = self.identity();
        robot.serves.take_if(|network| {
            let network = *network;
            self.planned.contains(&Planned::Revoke { host, network })
        });
        Some(robot)
    }

    pub fn remote_host(&self) -> Option<Dial> {
        let (peer, address) = self.host.as_ref()?;
        Some(Dial {
            place: Place::Other(address.to_string()),
            link: remote(peer.network.into()),
            secret: self.secret(),
            host: peer.identity.key(),
        })
    }
}
