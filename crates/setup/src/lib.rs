pub mod adult;
mod channel;
pub mod robot;
mod service;
mod wire;

pub use service::Service;
pub use wire::{
    Candidate, Device, HostTrouble, Installed, Invitation, Limits, Network, Routes, Status, Trial,
    Trouble, hostname,
};
pub use x25519_dalek::{PublicKey, StaticSecret};

pub const PORT: u16 = 47_152;
