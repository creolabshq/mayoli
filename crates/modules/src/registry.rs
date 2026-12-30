use alloc::{string::String, vec::Vec};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Deserializer, de};

use crate::{
    Error,
    manifest::text,
    package::{authenticate, sign, take},
};

const MAGIC: &[u8; 8] = b"MAYOLIR1";
pub const MAX_NOTICES_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    K151,
    Desktop,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Compatible {
    pub version: u32,
    #[serde(deserialize_with = "fingerprint")]
    pub fingerprint: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block<'a> {
    Recalled {
        reason: &'a str,
    },
    Incompatible {
        reason: &'a str,
        compatible: Option<&'a Compatible>,
    },
}

#[derive(Clone, Deserialize)]
struct Recall {
    #[serde(deserialize_with = "fingerprint")]
    fingerprint: [u8; 32],
    reason: String,
}

#[derive(Clone, Deserialize)]
struct Incompatibility {
    #[serde(deserialize_with = "fingerprint")]
    fingerprint: [u8; 32],
    #[serde(deserialize_with = "known_target")]
    target: Option<Target>,
    reason: String,
    compatible: Option<Compatible>,
}

#[derive(Clone, Default, Deserialize)]
struct Notices {
    revision: u32,
    recalls: Vec<Recall>,
    incompatibilities: Vec<Incompatibility>,
}

fn fingerprint<'de, D: Deserializer<'de>>(input: D) -> Result<[u8; 32], D::Error> {
    let value = String::deserialize(input)?;
    let mut bytes = [0; 32];
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(de::Error::custom("invalid SHA-256"));
    }
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).map_err(de::Error::custom)?;
    }
    Ok(bytes)
}

fn known_target<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Target>, D::Error> {
    Ok(match String::deserialize(input)?.as_str() {
        "k151" => Some(Target::K151),
        "desktop" => Some(Target::Desktop),
        _ => None,
    })
}

impl Notices {
    fn parse(json: &[u8]) -> Result<Self, Error> {
        let notices: Self = serde_json::from_slice(json).map_err(|_| Error::Notices)?;
        if notices.revision == 0
            || !notices.recalls.iter().all(|entry| text(&entry.reason))
            || !notices.incompatibilities.iter().all(|entry| {
                text(&entry.reason)
                    && (entry.target.is_none()
                        || entry.compatible.as_ref().is_none_or(|other| {
                            other.version > 0
                                && notices.block(&other.fingerprint, entry.target).is_none()
                        }))
            })
        {
            return Err(Error::Notices);
        }
        Ok(notices)
    }

    fn recall(&self, fingerprint: &[u8; 32]) -> Option<&Recall> {
        self.recalls
            .iter()
            .find(|entry| entry.fingerprint == *fingerprint)
    }

    fn block(&self, fingerprint: &[u8; 32], target: Option<Target>) -> Option<Block<'_>> {
        if let Some(Recall { reason, .. }) = self.recall(fingerprint) {
            return Some(Block::Recalled { reason });
        }
        self.incompatibilities
            .iter()
            .find(|entry| entry.fingerprint == *fingerprint && entry.target == target)
            .map(|entry| Block::Incompatible {
                reason: &entry.reason,
                compatible: entry.compatible.as_ref(),
            })
    }
}

#[derive(Clone)]
pub struct Registry {
    key: [u8; 32],
    target: Target,
    notices: Notices,
}

impl Registry {
    pub fn new(mayoli_key: [u8; 32], target: Target) -> Self {
        Self {
            key: mayoli_key,
            target,
            notices: Notices::default(),
        }
    }

    pub fn revision(&self) -> u32 {
        self.notices.revision
    }

    pub fn block(&self, fingerprint: &[u8; 32]) -> Option<Block<'_>> {
        self.notices.block(fingerprint, Some(self.target))
    }

    pub fn apply(&self, bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_NOTICES_BYTES {
            return Err(Error::Resources);
        }
        let mut input = authenticate(&self.key, bytes)?;
        if take(&mut input, MAGIC.len())? != MAGIC {
            return Err(Error::Format);
        }
        let notices = Notices::parse(input)?;
        if notices.revision <= self.revision() {
            return Err(Error::Version);
        }
        if !self
            .notices
            .recalls
            .iter()
            .all(|entry| notices.recall(&entry.fingerprint).is_some())
        {
            return Err(Error::Notices);
        }
        Ok(Self { notices, ..*self })
    }
}

pub fn sign_notices(key: &SigningKey, json: &str) -> Result<Vec<u8>, Error> {
    let notices = Notices::parse(json.as_bytes())?;
    if notices
        .incompatibilities
        .iter()
        .any(|entry| entry.target.is_none())
    {
        return Err(Error::Notices);
    }
    let mut bytes = Vec::from([0; 64]);
    bytes.extend(MAGIC);
    bytes.extend(json.as_bytes());
    if bytes.len() > MAX_NOTICES_BYTES {
        return Err(Error::Resources);
    }
    sign(key, &mut bytes);
    Ok(bytes)
}
