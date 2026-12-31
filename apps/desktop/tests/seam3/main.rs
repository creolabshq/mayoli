#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod game;
mod line;
#[cfg(feature = "native")]
mod native;
mod robot;
mod shelf;
mod sound;
#[path = "../../../../crates/core/tests/support/mod.rs"]
pub mod support;
#[path = "../../../../crates/setup/tests/support/mod.rs"]
pub mod toy;
mod ui;
