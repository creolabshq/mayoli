use zeroize::{Zeroize, Zeroizing};

use crate::{Error, MAX_SAMPLES};

pub const RATE: usize = 16_000;
const LONGEST_SECONDS: usize = MAX_SAMPLES / RATE;
const FRAMES_PER_SECOND: usize = 50;
const LEAD_IN: usize = FRAMES_PER_SECOND * 3 / 10;
const ONSET: usize = 4;
const TRAILING_SILENCE: usize = FRAMES_PER_SECOND * 9 / 10;
const NO_ANSWER: usize = FRAMES_PER_SECOND * 8;
const QUIETEST_NOISE: f32 = 0.0033;
const LOUDEST_FIRST_NOISE: f32 = 0.02;
const NOISE_RISE: f32 = 1.01;
const SPEECH_OVER_NOISE: f32 = 3.0;

pub fn voiced(clip: &[u8]) -> impl Iterator<Item = i16> + '_ {
    let pcm = |byte: u8| (i16::from(byte) - 128) * 256;
    let pairs = clip.iter().zip(clip.iter().skip(1).chain(clip.last()));
    pairs.flat_map(move |(&now, &next)| {
        let (now, next) = (pcm(now), pcm(next));
        [now, now / 2 + next / 2]
    })
}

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

pub struct Speech {
    pub samples: Zeroizing<Vec<i16>>,
    pub rate: usize,
    pub clipped: bool,
}

pub struct Ear {
    speech: Speech,
    frame: usize,
    measured: usize,
    noise: f32,
    loud: usize,
    quiet: usize,
    waited: usize,
    stage: Stage,
}

fn saturated(sample: &i16) -> bool {
    sample.unsigned_abs() >= i16::MAX.unsigned_abs()
}

impl Ear {
    pub fn new(rate: usize) -> Result<Self, Error> {
        let mut samples = Zeroizing::new(Vec::new());
        samples
            .try_reserve_exact(rate * LONGEST_SECONDS)
            .map_err(|_| Error::OutOfMemory)?;
        Ok(Self {
            speech: Speech {
                samples,
                rate,
                clipped: false,
            },
            frame: (rate / FRAMES_PER_SECOND).max(1),
            measured: 0,
            noise: LOUDEST_FIRST_NOISE,
            loud: 0,
            quiet: 0,
            waited: 0,
            stage: Stage::Waiting,
        })
    }

    pub fn hear(&mut self, samples: impl IntoIterator<Item = i16>) -> Option<Hearing> {
        for sample in samples {
            if self.stage == Stage::Finished {
                return None;
            }
            self.speech.clipped |= saturated(&sample);
            self.speech.samples.push(sample);
            if self.speech.samples.len() - self.measured == self.frame {
                let heard = self.measure();
                if heard.is_some() {
                    return heard;
                }
            }
        }
        None
    }

    fn measure(&mut self) -> Option<Hearing> {
        let frame = &self.speech.samples[self.measured..];
        let level = |sample: &i16| f32::from(*sample) / f32::from(i16::MAX);
        let power = frame.iter().map(level).map(|s| s * s).sum::<f32>();
        let level = (power / frame.len() as f32).sqrt();
        self.measured = self.speech.samples.len();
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
                self.speech.keep_last(self.frame * (LEAD_IN + ONSET));
                self.measured = self.speech.samples.len();
                self.waited += 1;
                if self.waited >= NO_ANSWER && self.loud == 0 {
                    self.waited = 0;
                    return Some(Hearing::Silence);
                }
            }
            Stage::Speaking => {
                let full = self.measured + self.frame > self.speech.rate * LONGEST_SECONDS;
                self.speech.clipped |= full;
                if full || self.quiet >= TRAILING_SILENCE {
                    self.stage = Stage::Finished;
                    return Some(Hearing::Speech);
                }
            }
            Stage::Finished => {}
        }
        None
    }

    pub fn into_speech(self) -> Speech {
        self.speech
    }
}

impl Speech {
    fn keep_last(&mut self, count: usize) {
        let excess = self.samples.len().saturating_sub(count);
        self.samples.copy_within(excess.., 0);
        let kept = self.samples.len() - excess;
        self.samples[kept..].zeroize();
        self.samples.truncate(kept);
        self.clipped = self.samples.iter().any(saturated);
    }
}
