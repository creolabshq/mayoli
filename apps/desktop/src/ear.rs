use mayoli_host::MAX_SAMPLES;
use rubato::audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Fft, FixedSync, Resampler};
use zeroize::Zeroizing;

const HOST_RATE: usize = 16_000;
const LONGEST_SECONDS: usize = MAX_SAMPLES / HOST_RATE;
const FRAMES_PER_SECOND: usize = 50;
const LEAD_IN: usize = FRAMES_PER_SECOND * 3 / 10;
const ONSET: usize = 4;
const TRAILING_SILENCE: usize = FRAMES_PER_SECOND * 9 / 10;
const NO_ANSWER: usize = FRAMES_PER_SECOND * 8;
const QUIETEST_NOISE: f32 = 0.0033;
const LOUDEST_FIRST_NOISE: f32 = 0.02;
const NOISE_RISE: f32 = 1.01;
const SPEECH_OVER_NOISE: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hearing {
    Speech,
    Silence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Waiting,
    Speaking,
    Finished,
}

pub struct Ear {
    capture: Capture,
    frame: usize,
    measured: usize,
    noise: f32,
    loud: usize,
    quiet: usize,
    stage: Stage,
}

pub struct Capture {
    samples: Zeroizing<Vec<f32>>,
    rate: usize,
    clipped: bool,
}

impl Ear {
    pub fn new(rate: usize) -> Self {
        Self {
            capture: Capture {
                samples: Zeroizing::new(Vec::with_capacity(rate * LONGEST_SECONDS)),
                rate,
                clipped: false,
            },
            frame: (rate / FRAMES_PER_SECOND).max(1),
            measured: 0,
            noise: LOUDEST_FIRST_NOISE,
            loud: 0,
            quiet: 0,
            stage: Stage::Waiting,
        }
    }

    pub fn hear(&mut self, samples: impl IntoIterator<Item = f32>) -> Option<Hearing> {
        for sample in samples {
            if self.stage == Stage::Finished {
                return None;
            }
            self.capture.clipped |= sample.abs() >= 1.0;
            self.capture.samples.push(sample);
            if self.capture.samples.len() - self.measured == self.frame {
                let heard = self.measure();
                if heard.is_some() {
                    return heard;
                }
            }
        }
        None
    }

    fn measure(&mut self) -> Option<Hearing> {
        let frame = &self.capture.samples[self.measured..];
        let level = (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt();
        self.measured = self.capture.samples.len();
        self.noise = level.clamp(QUIETEST_NOISE, self.noise * NOISE_RISE);
        if level > self.noise * SPEECH_OVER_NOISE {
            self.loud += 1;
            self.quiet = 0;
        } else {
            self.loud = 0;
            self.quiet += 1;
        }
        match self.stage {
            Stage::Waiting if self.loud >= ONSET => self.stage = Stage::Speaking,
            Stage::Waiting => {
                self.capture.keep_last(self.frame * (LEAD_IN + ONSET));
                self.measured = self.capture.samples.len();
                if self.quiet >= NO_ANSWER {
                    self.quiet = 0;
                    return Some(Hearing::Silence);
                }
            }
            Stage::Speaking => {
                let full = self.measured + self.frame > self.capture.rate * LONGEST_SECONDS;
                self.capture.clipped |= full;
                if full || self.quiet >= TRAILING_SILENCE {
                    self.stage = Stage::Finished;
                    return Some(Hearing::Speech);
                }
            }
            Stage::Finished => {}
        }
        None
    }

    pub fn into_capture(self) -> Capture {
        self.capture
    }
}

impl Capture {
    fn keep_last(&mut self, count: usize) {
        let excess = self.samples.len().saturating_sub(count);
        self.samples.copy_within(excess.., 0);
        let kept = self.samples.len() - excess;
        self.samples[kept..].fill(0.0);
        self.samples.truncate(kept);
        self.clipped = self.samples.iter().any(|s| s.abs() >= 1.0);
    }

    pub fn for_host(mut self) -> Option<(Zeroizing<Vec<i16>>, bool)> {
        let samples = std::mem::take(&mut *self.samples);
        let speech = Zeroizing::new(resample(samples, self.rate, HOST_RATE)?);
        let speech = speech
            .iter()
            .take(MAX_SAMPLES)
            .map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)
            .collect();
        Some((Zeroizing::new(speech), self.clipped))
    }
}

pub fn resample(samples: Vec<f32>, from: usize, to: usize) -> Option<Vec<f32>> {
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
