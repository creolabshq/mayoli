#![no_std]

extern crate alloc;

mod compute;
mod hex;
pub mod instructions;
mod manifest;
mod package;
pub mod quiz;
mod registry;
mod slot;

pub use compute::{MAX_COMPUTED_BYTES, MAX_WASM_BYTES};
pub use hex::Hex;
pub use manifest::{Capabilities, Game, Manifest, Motion, Part, Reply, Required, Turn};
pub use mayoli_core::DialogueAnswer as Answer;
pub use package::{MAX_CLIP_BYTES, MAX_FILE_BYTES, MAX_MANIFEST_BYTES, Package, pack};
pub use quiz::Gesture;
pub use registry::{Block, Compatible, MAX_NOTICES_BYTES, Registry, Target, sign_notices};
pub use slot::{Limits, Slot};

use core::fmt;
use mayoli_core::Capability;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Signature,
    Format,
    Contract,
    Identity,
    Version,
    Author,
    Manifest,
    Missing(Capability),
    Reply(u16),
    Compute,
    Notices,
    Recalled,
    Incompatible,
    Resources,
    Space,
    AccessDenied,
    Shutdown,
    Launch,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "module: {self:?}")
    }
}

impl core::error::Error for Error {}
