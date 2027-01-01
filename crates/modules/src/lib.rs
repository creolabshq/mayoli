#![no_std]

extern crate alloc;

mod compute;
mod hex;
pub mod instructions;
mod manifest;
mod package;
pub mod quiz;
mod registry;
mod shelf;
mod slot;

pub use compute::{FUEL, LONGEST_CALL_US, MAX_COMPUTED_BYTES, MAX_WASM_BYTES, calibrate};
pub use hex::Hex;
pub use manifest::{Capabilities, Game, Manifest, Motion, Part, Reply, Required, Turn};
pub use mayoli_core::DialogueAnswer as Answer;
pub use package::{MAX_CLIP_BYTES, MAX_FILE_BYTES, MAX_MANIFEST_BYTES, Package, pack};
pub use quiz::Gesture;
pub use registry::{Block, Compatible, MAX_NOTICES_BYTES, Registry, Target, sign_notices};
pub use shelf::Shelf;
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
        f.write_str(match self {
            Self::Signature => "La signature du fichier est invalide",
            Self::Format => "Ce fichier n’est pas un jeu Mayoli complet",
            Self::Contract => "Ce jeu demande une version plus récente de Mayoli",
            Self::Identity => "L’identifiant du jeu ne correspond pas",
            Self::Version => "Cette version n’est pas plus récente",
            Self::Author => "L’auteur diffère de celui du jeu installé",
            Self::Manifest => "La fiche du jeu est invalide",
            Self::Missing(_) => "Il manque à cet appareil un élément que le jeu exige",
            Self::Reply(id) => return write!(f, "La réplique {id} du jeu est invalide"),
            Self::Compute => "Le calcul du jeu est invalide",
            Self::Notices => "La liste de rappels est invalide",
            Self::Recalled => "Mayoli a rappelé ce jeu",
            Self::Incompatible => "Ce jeu est incompatible avec cet appareil",
            Self::Resources => "Ce jeu dépasse les limites de cet appareil",
            Self::Space => "Il manque de la place pour ce jeu",
            Self::AccessDenied => "Cet appareil n’a pas le droit de configurer Mayoli",
            Self::Shutdown => "La partie en cours ne s’est pas arrêtée correctement",
            Self::Launch => "Le jeu n’a pas pu démarrer",
        })
    }
}

impl core::error::Error for Error {}
