use std::fs::{self, File};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::Error;

#[derive(Debug, Clone, Copy)]
pub struct Model {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: [u8; 32],
}

pub struct Verified {
    file: File,
    path: PathBuf,
}

impl Verified {
    pub fn path(&self) -> Result<&str, Error> {
        (&self.file).rewind().map_err(|_| Error::InvalidModel)?;
        self.path.to_str().ok_or(Error::InvalidModel)
    }
}

impl Model {
    pub fn verify(&self, mut source: impl Read) -> Result<(), Error> {
        let mut hash = Sha256::new();
        let size = std::io::copy(
            &mut source.by_ref().take(self.size.saturating_add(1)),
            &mut hash,
        )
        .map_err(|_| Error::InvalidModel)?;
        if size != self.size || hash.finalize()[..] != self.sha256 {
            return Err(Error::InvalidModel);
        }
        Ok(())
    }

    pub fn open(&self, folder: &Path) -> Result<Verified, Error> {
        let path = folder.join(self.name);
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
        let mut file = options.open(&path).map_err(|_| Error::InvalidModel)?;
        self.verify(&mut file)?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let path = PathBuf::from(format!(
            "/dev/fd/{}",
            std::os::fd::AsRawFd::as_raw_fd(&file)
        ));
        Ok(Verified { file, path })
    }
}

#[derive(Clone, Default)]
pub struct Models {
    pub folder: PathBuf,
    pub needed: &'static [Model],
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |file| file.len())
}

impl Models {
    fn part(&self, model: &Model) -> PathBuf {
        self.folder.join(format!("{}.part", model.name))
    }

    pub fn received(&self, model: &Model) -> u64 {
        let stored = size(&self.folder.join(model.name));
        stored.max(size(&self.part(model))).min(model.size)
    }

    pub fn missing(&self) -> Vec<&'static Model> {
        self.needed
            .iter()
            .filter(|model| size(&self.folder.join(model.name)) != model.size)
            .collect()
    }

    pub fn discard_damaged(&self) {
        for model in self.needed {
            let path = self.folder.join(model.name);
            let damaged = size(&path) == model.size
                && File::open(&path).is_ok_and(|file| model.verify(file).is_err());
            if damaged {
                drop(fs::remove_file(path));
            }
        }
    }

    pub fn store(
        &self,
        model: &Model,
        wanted: &AtomicBool,
        bring: impl FnOnce(&Path) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let still_wanted = || match wanted.load(Ordering::Acquire) {
            true => Ok(()),
            false => Err(Error::Interrupted),
        };
        still_wanted()?;
        fs::create_dir_all(&self.folder).map_err(|_| Error::Storage)?;
        let part = self.part(model);
        if size(&part) != model.size {
            bring(&part)?;
            still_wanted()?;
        }
        let file = File::options().read(true).write(true).open(&part);
        let file = file.map_err(|_| Error::Storage)?;
        if let Err(error) = model.verify(&file) {
            fs::remove_file(&part).map_err(|_| Error::Storage)?;
            return Err(error);
        }
        file.sync_all().map_err(|_| Error::Storage)?;
        still_wanted()?;
        fs::rename(&part, self.folder.join(model.name)).map_err(|_| Error::Storage)
    }
}

pub const WHISPER: Model = Model {
    name: "ggml-small.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.bin",
    size: 487601967,
    sha256: [
        0x1b, 0xe3, 0xa9, 0xb2, 0x06, 0x38, 0x67, 0xb9, 0x37, 0xe6, 0x4e, 0x2e, 0xc7, 0x48, 0x33,
        0x64, 0xa7, 0x99, 0x17, 0xe1, 0x57, 0xfa, 0x98, 0xc5, 0xd9, 0x4b, 0x5c, 0x1f, 0xff, 0xea,
        0x98, 0x7b,
    ],
};

pub const SILERO: Model = Model {
    name: "ggml-silero-v6.2.0.bin",
    url: "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin",
    size: 885098,
    sha256: [
        0x2a, 0xa2, 0x69, 0xb7, 0x85, 0xee, 0xb5, 0x3a, 0x82, 0x98, 0x3a, 0x20, 0x50, 0x1d, 0xdf,
        0x7c, 0x1d, 0x9c, 0x48, 0xe3, 0x3a, 0xb6, 0x3a, 0x41, 0x39, 0x1a, 0xc6, 0xc9, 0xf7, 0xfb,
        0x69, 0x87,
    ],
};

pub const LUTH: Model = Model {
    name: "Luth-2-2B-Q4_K_M.gguf",
    url: "https://huggingface.co/kurakurai/Luth-2-2B-GGUF/resolve/40262cdf6c48fc1703c0f4f134ce78053f01777c/Luth-2-2B-Q4_K_M.gguf",
    size: 1274397920,
    sha256: [
        0xc2, 0x20, 0x9d, 0xf7, 0x2b, 0x47, 0xfe, 0x4c, 0x5d, 0xe4, 0xe5, 0x6e, 0xed, 0xa8, 0x92,
        0x81, 0x4b, 0x1f, 0xe3, 0x1a, 0xa4, 0xde, 0x6b, 0x5f, 0x8a, 0x17, 0xb3, 0x59, 0x0b, 0x0b,
        0x62, 0x7d,
    ],
};

pub const ALL: &[Model] = &[WHISPER, SILERO, LUTH];
