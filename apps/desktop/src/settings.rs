use std::fmt;
use std::net::IpAddr;

use mayoli_host::line::{Place, route_of};
use mayoli_host::link::{PublicKey, StaticSecret};
use mayoli_modules::Hex;
pub use mayoli_setup::Network;
use rune::credentials::{CredentialError, Credentials};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::line::Dial;
use crate::target::remote;

const SERVICE: &str = "mayoli";
const ACCOUNT: &str = "desktop";
const LONGEST_ADDRESS: usize = 253;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity([u8; 32]);

impl Identity {
    pub fn key(self) -> PublicKey {
        self.0.into()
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

impl From<Hex> for Identity {
    fn from(key: Hex) -> Self {
        Self(key.0)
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
pub struct Loan {
    pub robot: Hex,
    pub address: Address,
    pub network: Network,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    secret: Zeroizing<[u8; 32]>,
    pub host: Option<(Peer, Address)>,
    pub guest: Option<Peer>,
    #[serde(default)]
    pub loan: Option<Loan>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            secret: Zeroizing::new(StaticSecret::random().to_bytes()),
            host: None,
            guest: None,
            loan: None,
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
        Identity(PublicKey::from(&self.secret()).to_bytes())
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
