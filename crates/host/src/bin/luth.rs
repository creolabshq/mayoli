mod common;
#[path = "../embedded/luth.rs"]
mod engine;

use std::process::ExitCode;

use mayoli_host::{Cancel, Error, MAX_TEXT};

fn main() -> ExitCode {
    common::finish(classify())
}

fn classify() -> Result<(), Error> {
    let luth = engine::Luth::load(&common::models()?, common::THREADS, &Cancel::default())?;
    let ready = luth.prepare()?;
    let input = common::input(3 + 16_384 + MAX_TEXT)?;
    let [choices @ 1..=26, lo, hi, data @ ..] = input.as_slice() else {
        return Err(Error::InvalidInput);
    };
    let data = std::str::from_utf8(data).map_err(|_| Error::InvalidInput)?;
    let (instructions, words) = data
        .split_at_checked(u16::from_le_bytes([*lo, *hi]) as usize)
        .ok_or(Error::InvalidInput)?;
    let choice = ready.choose(instructions, words, *choices, &Cancel::default())?;
    common::output(&[choice])
}
