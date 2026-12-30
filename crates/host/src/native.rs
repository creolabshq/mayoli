use crate::{Cancel, Error, Judge, MAX_TEXT, Text, Transcriber, Transcript};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use zeroize::Zeroizing;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Whisper(Worker);
pub struct Luth(Worker);

struct Worker {
    command: Command,
    ready: Option<Process>,
}

pub(super) struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

impl Worker {
    fn load(binary: &Path, models: &Path, vad: bool) -> Result<Self, Error> {
        let mut command = Command::new(binary);
        command
            .arg(models)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
        if vad {
            command.arg("silero");
        }
        let mut process = Process(command.spawn().map_err(|_| Error::Engine)?);
        Self::ready(process.0.stdout.as_mut().ok_or(Error::Engine)?)?;
        Ok(Self {
            command,
            ready: Some(process),
        })
    }

    fn ready(stdout: &mut impl Read) -> Result<(), Error> {
        let mut status = [0];
        stdout.read_exact(&mut status).map_err(|_| Error::Engine)?;
        match status[0] {
            0 => Ok(()),
            1 => Err(Error::InvalidModel),
            2 => Err(Error::OutOfMemory),
            _ => Err(Error::Engine),
        }
    }

    fn run(&mut self, input: &[&[u8]], cancel: &Cancel) -> Result<Zeroizing<Vec<u8>>, Error> {
        cancel.check()?;
        let preloaded = self.ready.is_some();
        let mut process = match self.ready.take() {
            Some(process) => process,
            None => Process(self.command.spawn().map_err(|_| Error::Engine)?),
        };
        let mut stdin = process.0.stdin.take().ok_or(Error::Engine)?;
        let mut stdout = process.0.stdout.take().ok_or(Error::Engine)?;
        {
            let mut active = cancel.process.lock().map_err(|_| Error::Engine)?;
            cancel.check()?;
            if active.is_some() {
                return Err(Error::Busy);
            }
            *active = Some(process);
        }
        let transfer = || -> Result<_, Error> {
            if !preloaded {
                Self::ready(&mut stdout)?;
            }
            for chunk in input {
                stdin.write_all(chunk).map_err(|_| Error::Engine)?;
            }
            drop(stdin);
            let mut output = Zeroizing::new(Vec::new());
            output
                .try_reserve_exact(MAX_TEXT + 2)
                .map_err(|_| Error::OutOfMemory)?;
            stdout
                .take((MAX_TEXT + 2) as u64)
                .read_to_end(&mut output)
                .map_err(|_| Error::Engine)?;
            if output.len() > MAX_TEXT + 1 {
                return Err(Error::Malformed);
            }
            Ok(output)
        };
        let result = transfer();
        let mut process = cancel
            .process
            .lock()
            .map_err(|_| Error::Engine)?
            .take()
            .ok_or(Error::Interrupted)?;
        cancel.check()?;
        let output = result?;
        match process.0.wait().map_err(|_| Error::Engine)?.code() {
            Some(0) => Ok(output),
            Some(2) => Err(Error::OutOfMemory),
            Some(3) => Err(Error::InvalidInput),
            _ => Err(Error::Engine),
        }
    }
}

impl Whisper {
    pub fn load(binary: impl AsRef<Path>, models: &Path, vad: bool) -> Result<Self, Error> {
        Worker::load(binary.as_ref(), models, vad).map(Self)
    }
}

impl Transcriber for Whisper {
    fn french(&mut self, pcm: &[i16], cancel: &Cancel) -> Result<Transcript, Error> {
        let mut bytes = Zeroizing::new(Vec::new());
        bytes
            .try_reserve_exact(std::mem::size_of_val(pcm))
            .map_err(|_| Error::OutOfMemory)?;
        bytes.extend(pcm.iter().flat_map(|sample| sample.to_le_bytes()));
        let mut output = self.0.run(&[&bytes], cancel)?;
        let uncertain = match output.pop() {
            Some(0) => false,
            Some(1) => true,
            _ => return Err(Error::Engine),
        };
        let text = std::str::from_utf8(&output).map_err(|_| Error::Engine)?;
        Ok(Transcript {
            words: Zeroizing::new(Text::copy(text.trim())?),
            uncertain,
        })
    }
}

impl Luth {
    pub fn load(binary: impl AsRef<Path>, models: &Path) -> Result<Self, Error> {
        Worker::load(binary.as_ref(), models, false).map(Self)
    }
}

impl Judge for Luth {
    fn choose(
        &mut self,
        instructions: &str,
        words: &str,
        choices: u8,
        cancel: &Cancel,
    ) -> Result<u8, Error> {
        let size = u16::try_from(instructions.len()).map_err(|_| Error::InvalidInput)?;
        let output = self.0.run(
            &[
                &[choices],
                &size.to_le_bytes(),
                instructions.as_bytes(),
                words.as_bytes(),
            ],
            cancel,
        )?;
        match output.as_slice() {
            [index] if *index < choices => Ok(*index),
            _ => Err(Error::Malformed),
        }
    }
}
