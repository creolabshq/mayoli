#[path = "../support/mod.rs"]
mod support;

mod changes;
mod host;
mod pairing;
mod phone;
mod recalls;
mod voice;

type Result<T = (), E = Box<dyn std::error::Error>> = std::result::Result<T, E>;
