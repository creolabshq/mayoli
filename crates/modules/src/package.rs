use alloc::{borrow::Cow, vec::Vec};
use core::ops::Range;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use mayoli_core::{Capability, ReplyId, TargetCapabilities};
use sha2::{Digest, Sha256};

use crate::{Error, Manifest, Motion};

const MAGIC: &[u8; 8] = b"MAYOLI01";
pub const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 32 * 1024;
pub const MAX_CLIP_BYTES: usize = 15 * 8000;

pub struct Package<'a> {
    manifest: Manifest,
    json: Range<usize>,
    key: [u8; 32],
    bytes: Cow<'a, [u8]>,
    clips: Vec<Range<usize>>,
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], Error> {
    let (head, rest) = input.split_at_checked(len).ok_or(Error::Format)?;
    *input = rest;
    Ok(head)
}

fn block(input: &mut &[u8], size: usize, limit: usize) -> Result<Range<usize>, Error> {
    let len = u32::from_le_bytes(take(input, 4)?.try_into().map_err(|_| Error::Format)?) as usize;
    if !(1..=limit).contains(&len) {
        return Err(Error::Resources);
    }
    let start = size - input.len();
    take(input, len)?;
    Ok(start..start + len)
}

impl<'a> Package<'a> {
    pub fn verify(bytes: impl Into<Cow<'a, [u8]>>) -> Result<Self, Error> {
        let bytes = bytes.into();
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Resources);
        }
        let mut input = bytes.as_ref();
        let signature =
            Signature::from_slice(take(&mut input, 64)?).map_err(|_| Error::Signature)?;
        let signed = input;
        if take(&mut input, MAGIC.len())? != MAGIC {
            return Err(Error::Format);
        }
        let key = take(&mut input, 32)?
            .try_into()
            .map_err(|_| Error::Format)?;
        VerifyingKey::from_bytes(&key)
            .and_then(|author| author.verify_strict(signed, &signature))
            .map_err(|_| Error::Signature)?;
        let json = block(&mut input, bytes.len(), MAX_MANIFEST_BYTES)?;
        let manifest = Manifest::parse(&bytes[json.clone()])?;
        let mut clips = Vec::with_capacity(manifest.replies.len());
        for _ in &manifest.replies {
            clips.push(block(&mut input, bytes.len(), MAX_CLIP_BYTES)?);
        }
        if !input.is_empty() {
            return Err(Error::Format);
        }
        Ok(Self {
            manifest,
            json,
            key,
            bytes,
            clips,
        })
    }

    pub fn check_target(&self, target: TargetCapabilities) -> Result<(), Error> {
        if let Some(capability) = target.missing_essential() {
            return Err(Error::Missing(capability));
        }
        if self.manifest.capabilities.head_motion == Motion::Required && !target.head_motion {
            return Err(Error::Missing(Capability::HeadMotion));
        }
        Ok(())
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn manifest_json(&self) -> &[u8] {
        &self.bytes[self.json.clone()]
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn author_key(&self) -> [u8; 32] {
        self.key
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(&self.bytes).into()
    }

    pub fn clip(&self, id: ReplyId) -> Option<&[u8]> {
        let index = self
            .manifest
            .replies
            .iter()
            .position(|reply| reply.id == id.raw())?;
        self.bytes.get(self.clips.get(index)?.clone())
    }
}

pub fn pack(
    key: &SigningKey,
    json: &str,
    mut clip: impl FnMut(u16) -> Result<Vec<u8>, Error>,
) -> Result<Vec<u8>, Error> {
    if json.len() > MAX_MANIFEST_BYTES {
        return Err(Error::Resources);
    }
    let manifest = Manifest::parse(json.as_bytes())?;
    let mut bytes = Vec::from([0; 64]);
    bytes.extend(MAGIC);
    bytes.extend(key.verifying_key().as_bytes());
    bytes.extend((json.len() as u32).to_le_bytes());
    bytes.extend(json.as_bytes());
    for reply in manifest.replies {
        let samples = clip(reply.id)?;
        if !(1..=MAX_CLIP_BYTES).contains(&samples.len())
            || bytes.len() + 4 + samples.len() > MAX_FILE_BYTES
        {
            return Err(Error::Resources);
        }
        bytes.extend((samples.len() as u32).to_le_bytes());
        bytes.extend(samples);
    }
    let (signature, signed) = bytes.split_at_mut(64);
    signature.copy_from_slice(&key.sign(signed).to_bytes());
    Ok(bytes)
}
