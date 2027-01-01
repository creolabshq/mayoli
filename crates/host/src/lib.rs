#[cfg(feature = "embedded")]
extern crate self as mayoli_host;

#[cfg(feature = "embedded")]
pub mod embedded;
pub mod line;
pub mod link;
pub mod models;
mod module;
#[cfg(feature = "native")]
pub mod native;
pub mod sound;

pub use models::Model;
pub use module::Module;

use mayoli_core::{
    Action, BatchRejection, Command, EffectBatch, HostProposal, HostTurnRequest, PhaseKind, Verdict,
};
use std::fmt::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use zeroize::{Zeroize, Zeroizing};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    Busy,
    InvalidModel,
    OutOfMemory,
    Engine,
    Interrupted,
    InvalidInput,
    Malformed,
    Link,
    Game,
    Storage,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy => "Hôte déjà occupé",
            Self::InvalidModel => "Modèle absent ou invalide",
            Self::OutOfMemory => "Mémoire insuffisante. Libérez de la mémoire et réessayez",
            Self::Engine => "Moteur local indisponible",
            Self::Interrupted => "Échange interrompu",
            Self::InvalidInput => "Entrée du tour invalide",
            Self::Malformed => "Décision illisible",
            Self::Link => "Échec de la liaison chiffrée",
            Self::Game => "L’hôte n’a pas le même jeu",
            Self::Storage => "Enregistrement impossible",
        })
    }
}

impl std::error::Error for Error {}

#[derive(Default)]
struct Text(String);

impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.try_reserve(text.len()).map_err(|_| fmt::Error)?;
        self.0.push_str(text);
        Ok(())
    }
}

impl Text {
    fn copy(value: &str) -> Result<String, Error> {
        let mut text = Self::default();
        text.write_str(value).map_err(|_| Error::OutOfMemory)?;
        Ok(text.0)
    }
}

pub struct Host<S, J>(Mutex<(S, J)>);

pub struct Game<'a, S, J>(MutexGuard<'a, (S, J)>);

impl<S, J> Host<S, J> {
    pub fn new(speech: S, judge: J) -> Self {
        Self(Mutex::new((speech, judge)))
    }

    pub fn start(&self) -> Result<Game<'_, S, J>, Error> {
        self.0.try_lock().map(Game).map_err(|err| match err {
            TryLockError::WouldBlock => Error::Busy,
            TryLockError::Poisoned(_) => Error::Engine,
        })
    }
}

pub const MAX_SAMPLES: usize = 16_000 * 30;
pub const MAX_TEXT: usize = 2048;

#[derive(Default)]
pub struct Cancel {
    interrupted: Arc<AtomicBool>,
    #[cfg(feature = "native")]
    process: Mutex<Option<native::Process>>,
}

impl Cancel {
    pub fn interrupt(&self) {
        self.interrupted.store(true, Ordering::Release);
        #[cfg(feature = "native")]
        if let Ok(mut process) = self.process.lock() {
            drop(process.take());
        }
    }

    pub fn flag(&self) -> Arc<AtomicBool> {
        self.interrupted.clone()
    }

    pub fn check(&self) -> Result<(), Error> {
        if self.interrupted.load(Ordering::Acquire) {
            return Err(Error::Interrupted);
        }
        Ok(())
    }
}

pub enum Input<'a> {
    Text {
        words: &'a mut str,
        uncertain: bool,
    },
    Audio {
        samples: &'a mut [i16],
        clipped: bool,
    },
}

impl<'a> Input<'a> {
    pub fn text(words: &'a mut str) -> Self {
        Self::Text {
            words,
            uncertain: false,
        }
    }

    pub fn audio(samples: &'a mut [i16]) -> Self {
        Self::Audio {
            samples,
            clipped: false,
        }
    }
}

impl Drop for Input<'_> {
    fn drop(&mut self) {
        match self {
            Self::Text { words, .. } => words.zeroize(),
            Self::Audio { samples, .. } => samples.zeroize(),
        }
    }
}

pub struct Transcript {
    pub words: Zeroizing<String>,
    pub uncertain: bool,
}

pub trait Transcriber {
    fn french(&mut self, pcm: &[i16], cancel: &Cancel) -> Result<Transcript, Error>;
}

pub trait Judge {
    fn choose(
        &mut self,
        instructions: &str,
        words: &str,
        choices: u8,
        cancel: &Cancel,
    ) -> Result<u8, Error>;
}

impl<T: Transcriber + ?Sized> Transcriber for Box<T> {
    fn french(&mut self, pcm: &[i16], cancel: &Cancel) -> Result<Transcript, Error> {
        (**self).french(pcm, cancel)
    }
}

impl<T: Judge + ?Sized> Judge for Box<T> {
    fn choose(
        &mut self,
        instructions: &str,
        words: &str,
        choices: u8,
        cancel: &Cancel,
    ) -> Result<u8, Error> {
        (**self).choose(instructions, words, choices, cancel)
    }
}

impl<S: Transcriber, J: Judge> Game<'_, S, J> {
    pub fn turn(
        &mut self,
        request: HostTurnRequest,
        module: &Module,
        input: Input<'_>,
        cancel: &Cancel,
    ) -> Result<HostProposal, Error> {
        if request.context.phase == PhaseKind::Paused {
            return Err(Error::InvalidInput);
        }
        let (verdict, effects) = self.decide(module, request.previous_rejection, input, cancel)?;
        Ok(HostProposal {
            source: request.destination,
            listen_id: request.listen_id,
            attempt: request.attempt,
            verdict,
            effects,
        })
    }

    pub fn pause_command(
        &mut self,
        action: Action,
        input: Input<'_>,
        cancel: &Cancel,
    ) -> Result<HostProposal, Error> {
        let Action::RequestPauseCommand {
            destination,
            listen_id,
            attempt,
        } = action
        else {
            return Err(Error::InvalidInput);
        };
        let (verdict, effects) = self.decide(&Module::pause()?, None, input, cancel)?;
        if !matches!(verdict, Verdict::Command(Command::Resume | Command::Stop)) {
            return Err(Error::Malformed);
        }
        Ok(HostProposal {
            source: destination,
            listen_id,
            attempt,
            verdict,
            effects,
        })
    }

    fn decide(
        &mut self,
        module: &Module,
        previous_rejection: Option<BatchRejection>,
        mut input: Input<'_>,
        cancel: &Cancel,
    ) -> Result<(Verdict, EffectBatch), Error> {
        cancel.check()?;
        let transcript;
        let (speech, judge) = &mut *self.0;
        let (words, uncertain) = match &mut input {
            Input::Text { words, uncertain } => (&**words, *uncertain),
            Input::Audio { samples, clipped } => {
                if samples.is_empty() || samples.len() > MAX_SAMPLES {
                    return Err(Error::InvalidInput);
                }
                transcript = speech.french(samples, cancel)?;
                (*samples).zeroize();
                (transcript.words.as_str(), *clipped || transcript.uncertain)
            }
        };
        cancel.check()?;
        if words.len() > MAX_TEXT {
            return Err(Error::InvalidInput);
        }
        module.decide(previous_rejection, judge, words, uncertain, cancel)
    }
}
