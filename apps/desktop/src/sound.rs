use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, FromSample, I24, SampleFormat, SizedSample, Stream, StreamConfig};
use mayoli_core::{ActionFailure, ActionId, ListenId};
use mayoli_host::MAX_SAMPLES;
use mayoli_host::sound::{Ear, RATE, Speech};
use rubato::audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Fft, FixedSync, Resampler};
use zeroize::Zeroizing;

use crate::target::Input;

const CLIP_RATE: usize = 8_000;
const LOUDEST: f32 = 1.0 - f32::EPSILON;

fn resample(samples: Vec<f32>, from: usize, to: usize) -> Option<Vec<f32>> {
    if from == to || samples.is_empty() {
        return Some(samples);
    }
    let length = samples.len();
    let input = InterleavedOwned::new_from(samples, 1, length).ok()?;
    let output = Fft::<f32>::new(from, to, 1024, 1, FixedSync::Both)
        .ok()
        .and_then(|mut resampler| resampler.process_all(&input, length, None).ok());
    drop(Zeroizing::new(input.take_data()));
    Some(output?.take_data())
}

fn whole(level: f32) -> i16 {
    (level.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
}

pub fn for_host(speech: Speech) -> Option<Speech> {
    if speech.rate == RATE {
        return Some(speech);
    }
    let levels = speech.samples.iter();
    let levels = levels.map(|&sample| f32::from(sample) / f32::from(i16::MAX));
    let resampled = Zeroizing::new(resample(levels.collect(), speech.rate, RATE)?);
    let samples = resampled.iter().take(MAX_SAMPLES).copied().map(whole);
    Some(Speech {
        samples: Zeroizing::new(samples.collect()),
        rate: RATE,
        clipped: speech.clipped,
    })
}

pub struct Voice {
    samples: Vec<f32>,
    rate: usize,
    written: usize,
}

impl Voice {
    pub fn new(clips: &[&[u8]], rate: usize) -> Option<Self> {
        let samples = clips
            .iter()
            .copied()
            .flatten()
            .map(|&level| (f32::from(level) - 128.0) / 128.0)
            .collect();
        Some(Self {
            samples: resample(samples, CLIP_RATE, rate)?,
            rate,
            written: 0,
        })
    }

    pub fn fill<T: Copy + FromSample<f32>>(
        &mut self,
        output: &mut [T],
        channels: usize,
        delay: Duration,
    ) -> bool {
        let unheard = (delay.as_secs_f64() * self.rate as f64) as usize;
        let heard = self.written.saturating_sub(unheard);
        for frame in output.chunks_mut(channels) {
            let level = self.samples.get(self.written).copied().unwrap_or(0.0);
            frame.fill(T::from_sample_(level.clamp(-LOUDEST, LOUDEST)));
            self.written += 1;
        }
        heard >= self.samples.len()
    }
}

struct Listening {
    stream: Stream,
    ear: Arc<Mutex<Option<Ear>>>,
}

pub struct Sound {
    inputs: Sender<Input>,
    speech: Option<(ActionId, Stream)>,
    mic: Option<Listening>,
}

fn fatal(error: &cpal::Error) -> bool {
    !matches!(
        error.kind(),
        ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun
    )
}

impl Sound {
    pub fn new(inputs: Sender<Input>) -> Self {
        Self {
            inputs,
            speech: None,
            mic: None,
        }
    }

    pub fn play(&mut self, action_id: ActionId, clips: &[&[u8]]) -> bool {
        self.speech = self
            .speak(action_id, clips)
            .map(|stream| (action_id, stream));
        let open = self.speech.is_some();
        if !open {
            drop(self.inputs.send(Input::Done {
                action_id,
                failure: Some(ActionFailure::SpeechPlayback),
            }));
        }
        open
    }

    fn speak(&self, action_id: ActionId, clips: &[&[u8]]) -> Option<Stream> {
        let device = cpal::default_host().default_output_device()?;
        let supported = device.default_output_config().ok()?;
        let speak = match supported.sample_format() {
            SampleFormat::F32 => Self::speak_in::<f32>,
            SampleFormat::I32 => Self::speak_in::<i32>,
            SampleFormat::I24 => Self::speak_in::<I24>,
            SampleFormat::I16 => Self::speak_in::<i16>,
            _ => return None,
        };
        speak(self, &device, supported.config(), action_id, clips)
    }

    fn speak_in<T: SizedSample + FromSample<f32>>(
        &self,
        device: &Device,
        config: StreamConfig,
        action_id: ActionId,
        clips: &[&[u8]],
    ) -> Option<Stream> {
        let mut voice = Voice::new(clips, config.sample_rate as usize)?;
        let channels = usize::from(config.channels);
        let mut done = Some(self.inputs.clone());
        let failed = self.inputs.clone();
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [T], info| {
                    let time = info.timestamp();
                    let delay = time.playback.saturating_duration_since(time.callback);
                    if voice.fill(output, channels, delay)
                        && let Some(inputs) = done.take()
                    {
                        drop(inputs.send(Input::Done {
                            action_id,
                            failure: None,
                        }));
                    }
                },
                move |error| {
                    if fatal(&error) {
                        drop(failed.send(Input::Done {
                            action_id,
                            failure: Some(ActionFailure::SpeechPlayback),
                        }));
                    }
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(stream)
    }

    pub fn silence(&mut self) {
        self.speech = None;
    }

    pub fn spoken(&mut self, action_id: ActionId) {
        drop(self.speech.take_if(|(speech, _)| *speech == action_id));
    }

    pub fn open_mic(&mut self, action_id: ActionId, listen_id: ListenId) -> bool {
        self.mic = self.listen(action_id, listen_id);
        self.mic.is_some()
    }

    fn listen(&self, action_id: ActionId, listen_id: ListenId) -> Option<Listening> {
        let device = cpal::default_host().default_input_device()?;
        let supported = device.default_input_config().ok()?;
        let listen = match supported.sample_format() {
            SampleFormat::F32 => Self::listen_in::<f32>,
            SampleFormat::I32 => Self::listen_in::<i32>,
            SampleFormat::I24 => Self::listen_in::<I24>,
            SampleFormat::I16 => Self::listen_in::<i16>,
            _ => return None,
        };
        listen(self, &device, supported.config(), action_id, listen_id)
    }

    fn listen_in<T: SizedSample>(
        &self,
        device: &Device,
        config: StreamConfig,
        action_id: ActionId,
        listen_id: ListenId,
    ) -> Option<Listening>
    where
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels);
        let ear = Ear::new(config.sample_rate as usize).ok()?;
        let ear = Arc::new(Mutex::new(Some(ear)));
        let (hearing, heard, failed) = (ear.clone(), self.inputs.clone(), self.inputs.clone());
        let stream = device
            .build_input_stream(
                config,
                move |input: &[T], _| {
                    let mono = input.chunks_exact(channels).map(|frame| {
                        let levels = frame.iter().map(|&level| f32::from_sample_(level));
                        whole(levels.sum::<f32>() / channels as f32)
                    });
                    let mut ear = hearing.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(result) = ear.as_mut().and_then(|ear| ear.hear(mono)) {
                        drop(heard.send(Input::Heard(listen_id, result)));
                    }
                },
                move |error| {
                    if fatal(&error) {
                        drop(failed.send(Input::MicLost(action_id)));
                    }
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Listening { stream, ear })
    }

    pub fn close_mic(&mut self) -> Option<Speech> {
        let Listening { stream, ear } = self.mic.take()?;
        drop(stream);
        let ear = ear.lock().unwrap_or_else(PoisonError::into_inner).take();
        ear.map(Ear::into_speech)
    }
}
