use std::path::Path;
use std::sync::atomic::Ordering;

use mayoli_host::models::{SILERO, Verified, WHISPER};
use mayoli_host::{Cancel, Error, MAX_TEXT, Transcriber, Transcript};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
    WhisperTokenId, WhisperVadContext, WhisperVadParams,
};
use zeroize::Zeroizing;

pub struct Whisper {
    context: WhisperContext,
    silero: Option<Verified>,
    threads: i32,
}

pub struct Listener {
    state: WhisperState,
    vad: Option<WhisperVadContext>,
    end: WhisperTokenId,
    threads: i32,
}

impl Whisper {
    pub fn load(models: &Path, vad: bool, threads: i32) -> Result<Self, Error> {
        whisper_rs::install_logging_hooks();
        let weights = WHISPER.open(models)?;
        let mut config = WhisperContextParameters::default();
        config.use_gpu(false);
        let context = WhisperContext::new_with_params(weights.path()?, config)
            .map_err(|_| Error::OutOfMemory)?;
        Ok(Self {
            context,
            silero: vad.then(|| SILERO.open(models)).transpose()?,
            threads,
        })
    }

    pub fn prepare(&self) -> Result<Listener, Error> {
        let vad = match &self.silero {
            Some(weights) => Some(
                WhisperVadContext::new(weights.path()?, Default::default())
                    .map_err(|_| Error::OutOfMemory)?,
            ),
            None => None,
        };
        Ok(Listener {
            state: self
                .context
                .create_state()
                .map_err(|_| Error::OutOfMemory)?,
            vad,
            end: self.context.token_eot(),
            threads: self.threads,
        })
    }
}

impl Transcriber for Whisper {
    fn french(&mut self, pcm: &[i16], cancel: &Cancel) -> Result<Transcript, Error> {
        self.prepare()?.french(pcm, cancel)
    }
}

fn span(vad: &mut WhisperVadContext, pcm: &[f32]) -> Result<Option<(usize, usize)>, Error> {
    let mut settings = WhisperVadParams::default();
    settings.set_min_speech_duration(100);
    settings.set_speech_pad(300);
    let mut segments = vad
        .segments_from_samples(settings, pcm)
        .map_err(|_| Error::Engine)?;
    let Some(first) = segments.next() else {
        return Ok(None);
    };
    let last = segments.last().unwrap_or(first);
    let start = (first.start * 160.0) as usize;
    let end = ((last.end * 160.0).ceil() as usize).min(pcm.len());
    Ok(Some((start, end)))
}

impl Listener {
    pub fn french(mut self, pcm: &[i16], cancel: &Cancel) -> Result<Transcript, Error> {
        let mut samples = Zeroizing::new(Vec::new());
        samples
            .try_reserve_exact(pcm.len())
            .map_err(|_| Error::OutOfMemory)?;
        samples.extend(pcm.iter().map(|&sample| f32::from(sample) / 32768.0));
        let (start, end) = match &mut self.vad {
            Some(vad) => match span(vad, &samples)? {
                Some(span) => span,
                None => {
                    return Ok(Transcript {
                        words: Zeroizing::default(),
                        uncertain: true,
                    });
                }
            },
            None => (0, samples.len()),
        };
        cancel.check()?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("fr"));
        params.set_n_threads(self.threads);
        params.set_translate(false);
        params.set_no_context(true);
        params.set_no_timestamps(true);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_temperature_inc(0.0);
        let interrupted = cancel.flag();
        let abort: Box<dyn FnMut() -> bool> = Box::new(move || interrupted.load(Ordering::Acquire));
        params.set_abort_callback_safe(abort);
        let heard = samples.get(start..end).ok_or(Error::Engine)?;
        let result = self.state.full(params, heard);
        drop(samples);
        cancel.check()?;
        result.map_err(|_| Error::Engine)?;
        self.read()
    }

    fn read(&self) -> Result<Transcript, Error> {
        let mut words = Zeroizing::new(String::new());
        words
            .try_reserve_exact(MAX_TEXT)
            .map_err(|_| Error::OutOfMemory)?;
        let mut bytes = Zeroizing::new(Vec::new());
        bytes
            .try_reserve_exact(MAX_TEXT)
            .map_err(|_| Error::OutOfMemory)?;
        let mut uncertain = false;
        for segment in self.state.as_iter() {
            let heard = segment.to_bytes().map_err(|_| Error::Engine)?;
            if bytes.len() + heard.len() > MAX_TEXT {
                return Err(Error::InvalidInput);
            }
            bytes.extend_from_slice(heard);
            uncertain |= segment.no_speech_probability() > 0.6;
            let mut word_probability = 1.0;
            for i in 0..segment.n_tokens() {
                let token = segment.get_token(i).ok_or(Error::Engine)?;
                if token.token_id() >= self.end {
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
        words.push_str(
            std::str::from_utf8(&bytes)
                .map_err(|_| Error::Engine)?
                .trim(),
        );
        uncertain |= !words.chars().any(char::is_alphanumeric);
        Ok(Transcript { words, uncertain })
    }
}
