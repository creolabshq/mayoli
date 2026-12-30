#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod game;
mod line;
#[cfg(feature = "native")]
mod native;
mod sound;

#[path = "../../../../crates/core/tests/support/mod.rs"]
pub mod support;
mod ui;
