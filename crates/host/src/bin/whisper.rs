mod common;
#[path = "../embedded/whisper.rs"]
mod engine;

use std::process::ExitCode;

use mayoli_host::{Cancel, Error, MAX_SAMPLES};
use zeroize::Zeroizing;

fn main() -> ExitCode {
    common::finish(transcribe())
}

fn transcribe() -> Result<(), Error> {
    let vad = std::env::args_os().nth(2).is_some();
    let whisper = engine::Whisper::load(&common::models()?, vad, common::THREADS)?;
    let ready = whisper.prepare()?;
    let data = common::input(MAX_SAMPLES * 2)?;
    if data.len() % 2 != 0 {
        return Err(Error::InvalidInput);
    }
    let mut pcm = Zeroizing::new(Vec::new());
    pcm.try_reserve_exact(data.len() / 2)
        .map_err(|_| Error::OutOfMemory)?;
    pcm.extend(
        data.chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]])),
    );
    drop(data);
    let transcript = ready.french(&pcm, &Cancel::default())?;
    let mut output = Zeroizing::new(Vec::new());
    output
        .try_reserve_exact(transcript.words.len() + 1)
        .map_err(|_| Error::OutOfMemory)?;
    output.extend_from_slice(transcript.words.as_bytes());
    output.push(u8::from(transcript.uncertain));
    common::output(&output)
}
