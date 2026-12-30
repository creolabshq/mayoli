mod common;

use mayoli_host::{Error, MAX_SAMPLES, MAX_TEXT, Model};
use std::process::ExitCode;
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperVadContext,
    WhisperVadParams,
};
use zeroize::Zeroizing;

const SMALL: Model = Model {
    size: 487601967,
    sha256: [
        0x1b, 0xe3, 0xa9, 0xb2, 0x06, 0x38, 0x67, 0xb9, 0x37, 0xe6, 0x4e, 0x2e, 0xc7, 0x48, 0x33,
        0x64, 0xa7, 0x99, 0x17, 0xe1, 0x57, 0xfa, 0x98, 0xc5, 0xd9, 0x4b, 0x5c, 0x1f, 0xff, 0xea,
        0x98, 0x7b,
    ],
};
const SILERO: Model = Model {
    size: 885098,
    sha256: [
        0x2a, 0xa2, 0x69, 0xb7, 0x85, 0xee, 0xb5, 0x3a, 0x82, 0x98, 0x3a, 0x20, 0x50, 0x1d, 0xdf,
        0x7c, 0x1d, 0x9c, 0x48, 0xe3, 0x3a, 0xb6, 0x3a, 0x41, 0x39, 0x1a, 0xc6, 0xc9, 0xf7, 0xfb,
        0x69, 0x87,
    ],
};

fn main() -> ExitCode {
    common::finish(transcribe())
}

fn transcribe() -> Result<(), Error> {
    whisper_rs::install_logging_hooks();
    let weights = common::model("ggml-small.bin", SMALL)?;
    let mut config = WhisperContextParameters::default();
    config.use_gpu(false);
    let path = weights.path.to_str().ok_or(Error::InvalidModel)?;
    let context = WhisperContext::new_with_params(path, config).map_err(|_| Error::OutOfMemory)?;
    let mut state = context.create_state().map_err(|_| Error::OutOfMemory)?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("fr"));
    params.set_n_threads(6);
    params.set_translate(false);
    params.set_no_context(true);
    params.set_no_timestamps(true);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_temperature_inc(0.0);
    let vad = if std::env::args_os().nth(2).is_some() {
        let weights = common::model("ggml-silero-v6.2.0.bin", SILERO)?;
        let path = weights.path.to_str().ok_or(Error::InvalidModel)?;
        Some(WhisperVadContext::new(path, Default::default()).map_err(|_| Error::OutOfMemory)?)
    } else {
        None
    };
    let data = common::input(MAX_SAMPLES * 2)?;
    if data.len() % 2 != 0 {
        return Err(Error::InvalidInput);
    }
    let mut pcm = Zeroizing::new(Vec::new());
    pcm.try_reserve_exact(data.len() / 2)
        .map_err(|_| Error::OutOfMemory)?;
    pcm.extend(
        data.chunks_exact(2)
            .map(|p| f32::from(i16::from_le_bytes([p[0], p[1]])) / 32768.0),
    );
    drop(data);
    let samples = if let Some(mut vad) = vad {
        let mut settings = WhisperVadParams::default();
        settings.set_min_speech_duration(100);
        settings.set_speech_pad(300);
        let mut segments = vad
            .segments_from_samples(settings, &pcm)
            .map_err(|_| Error::Engine)?;
        let Some(first) = segments.next() else {
            return common::output(&[1]);
        };
        let last = segments.last().unwrap_or(first);
        let start = (first.start * 160.0) as usize;
        let end = ((last.end * 160.0).ceil() as usize).min(pcm.len());
        pcm.get(start..end).ok_or(Error::Engine)?
    } else {
        pcm.as_slice()
    };
    state.full(params, samples).map_err(|_| Error::Engine)?;
    drop(pcm);
    let mut output = Zeroizing::new(Vec::new());
    output
        .try_reserve_exact(MAX_TEXT + 1)
        .map_err(|_| Error::OutOfMemory)?;
    let mut uncertain = false;
    for segment in state.as_iter() {
        let bytes = segment.to_bytes().map_err(|_| Error::Engine)?;
        if output.len() + bytes.len() > MAX_TEXT {
            return Err(Error::InvalidInput);
        }
        output.extend_from_slice(bytes);
        uncertain |= segment.no_speech_probability() > 0.6;
        let mut word_probability = 1.0;
        for i in 0..segment.n_tokens() {
            let token = segment.get_token(i).ok_or(Error::Engine)?;
            if token.token_id() >= context.token_eot() {
                continue;
            }
            let piece = token.to_bytes().map_err(|_| Error::Engine)?;
            if let Ok(text) = std::str::from_utf8(piece) {
                if text.starts_with(char::is_whitespace) {
                    word_probability = 1.0;
                }
                if !text.chars().any(char::is_alphanumeric) {
                    continue;
                }
            }
            word_probability *= token.token_probability();
            uncertain |= word_probability < 0.25;
        }
    }
    let text = std::str::from_utf8(&output).map_err(|_| Error::Engine)?;
    uncertain |= !text.chars().any(char::is_alphanumeric);
    output.push(u8::from(uncertain));
    common::output(&output)
}
