use alloc::{borrow::Cow, string::String, vec::Vec};
use core::ops::Range;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use mayoli_core::{Capability, ReplyId, TargetCapabilities, TurnContext};
use sha2::{Digest, Sha256};

use crate::{Error, MAX_WASM_BYTES, Manifest, Motion, Part, compute::Compute};

const MAGIC: &[u8; 8] = b"MAYOLI01";
pub const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 32 * 1024;
pub const MAX_CLIP_BYTES: usize = 15 * 8000;

pub struct Package<'a> {
    manifest: Manifest,
    json: Range<usize>,
    key: [u8; 32],
    bytes: Cow<'a, [u8]>,
    parts: Vec<(Part, Range<usize>)>,
    compute: Option<Compute>,
    fingerprint: [u8; 32],
}

impl Part {
    fn limit(self) -> usize {
        match self {
            Self::Compute => MAX_WASM_BYTES,
            Self::Reply(_) => MAX_CLIP_BYTES,
        }
    }
}

pub(crate) fn sign(key: &SigningKey, bytes: &mut [u8]) {
    let (signature, signed) = bytes.split_at_mut(64);
    signature.copy_from_slice(&key.sign(signed).to_bytes());
}

pub(crate) fn authenticate<'a>(key: &[u8; 32], mut bytes: &'a [u8]) -> Result<&'a [u8], Error> {
    let signature = Signature::from_slice(take(&mut bytes, 64)?).map_err(|_| Error::Signature)?;
    VerifyingKey::from_bytes(key)
        .and_then(|key| key.verify_strict(bytes, &signature))
        .map_err(|_| Error::Signature)?;
    Ok(bytes)
}

pub(crate) fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8], Error> {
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
        Self::open(bytes.into(), true)
    }

    pub(crate) fn open(bytes: Cow<'a, [u8]>, can_compute: bool) -> Result<Self, Error> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Resources);
        }
        let mut input = bytes.as_ref();
        take(&mut input, 64)?;
        if take(&mut input, MAGIC.len())? != MAGIC {
            return Err(Error::Format);
        }
        let key = take(&mut input, 32)?
            .try_into()
            .map_err(|_| Error::Format)?;
        authenticate(&key, &bytes)?;
        let json = block(&mut input, bytes.len(), MAX_MANIFEST_BYTES)?;
        let manifest = Manifest::parse(&bytes[json.clone()])?;
        if manifest.computes() && !can_compute {
            return Err(Error::Resources);
        }
        let mut parts = Vec::with_capacity(manifest.replies.len() + 1);
        let mut compute = None;
        for part in manifest.parts() {
            let range = block(&mut input, bytes.len(), part.limit())?;
            if part == Part::Compute {
                compute = Some(Compute::parse(&bytes[range.clone()])?);
            }
            parts.push((part, range));
        }
        if !input.is_empty() {
            return Err(Error::Format);
        }
        Ok(Self {
            fingerprint: Sha256::digest(&bytes).into(),
            manifest,
            json,
            key,
            bytes,
            parts,
            compute,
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
        self.fingerprint
    }

    pub fn compute(&self, context: &TurnContext, fuel: u64) -> Result<String, Error> {
        self.compute
            .as_ref()
            .map_or_else(|| Ok(String::new()), |compute| compute.run(context, fuel))
    }

    pub fn clip(&self, id: ReplyId) -> Option<&[u8]> {
        self.part(Part::Reply(id.raw()))
    }

    pub fn part(&self, part: Part) -> Option<&[u8]> {
        let (_, range) = self.parts.iter().find(|(other, _)| *other == part)?;
        self.bytes.get(range.clone())
    }
}

pub fn pack(
    key: &SigningKey,
    json: &str,
    mut content: impl FnMut(Part) -> Result<Vec<u8>, Error>,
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
    for part in manifest.parts() {
        let content = content(part)?;
        if !(1..=part.limit()).contains(&content.len())
            || bytes.len() + 4 + content.len() > MAX_FILE_BYTES
        {
            return Err(Error::Resources);
        }
        bytes.extend((content.len() as u32).to_le_bytes());
        bytes.extend(content);
    }
    sign(key, &mut bytes);
    Ok(bytes)
}
