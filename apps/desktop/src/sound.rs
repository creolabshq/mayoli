use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, Stream, StreamConfig};
use mayoli_core::{ActionFailure, ActionId, ListenId};

use crate::ear::{Capture, Ear, Hearing, resample};
use crate::target::Input;

const CLIP_RATE: usize = 8_000;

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

    pub fn fill(&mut self, output: &mut [f32], channels: usize, delay: Duration) -> bool {
        let unheard = (delay.as_secs_f64() * self.rate as f64) as usize;
        let heard = self.written.saturating_sub(unheard);
        for frame in output.chunks_mut(channels) {
            frame.fill(self.samples.get(self.written).copied().unwrap_or(0.0));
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
    speech: Option<Stream>,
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
        self.speech = self.speak(action_id, clips);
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
        let config: StreamConfig = device.default_output_config().ok()?.into();
        let mut voice = Voice::new(clips, config.sample_rate as usize)?;
        let channels = usize::from(config.channels);
        let mut done = Some(self.inputs.clone());
        let failed = self.inputs.clone();
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [f32], info| {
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

    pub fn open_mic(&mut self, listen_id: ListenId) -> bool {
        self.mic = self.listen(listen_id);
        self.mic.is_some()
    }

    fn listen(&self, listen_id: ListenId) -> Option<Listening> {
        let device = cpal::default_host().default_input_device()?;
        let config: StreamConfig = device.default_input_config().ok()?.into();
        let channels = usize::from(config.channels);
        let ear = Arc::new(Mutex::new(Some(Ear::new(config.sample_rate as usize))));
        let (hearing, heard, failed) = (ear.clone(), self.inputs.clone(), self.inputs.clone());
        let stream = device
            .build_input_stream(
                config,
                move |input: &[f32], _| {
                    let mono = input
                        .chunks_exact(channels)
                        .map(|frame| frame.iter().sum::<f32>() / channels as f32);
                    let mut ear = hearing.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(result) = ear.as_mut().and_then(|ear| ear.hear(mono)) {
                        drop(heard.send(Input::Heard(listen_id, result)));
                    }
                },
                move |error| {
                    if fatal(&error) {
                        drop(failed.send(Input::Heard(listen_id, Hearing::Silence)));
                    }
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(Listening { stream, ear })
    }

    pub fn close_mic(&mut self) -> Option<Capture> {
        let Listening { stream, ear } = self.mic.take()?;
        drop(stream);
        let ear = ear.lock().unwrap_or_else(PoisonError::into_inner).take();
        ear.map(Ear::into_capture)
    }
}
