use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::Duration;

use mayoli_host::models::Model;
use mayoli_host::{Cancel, Error, Judge, Transcriber, Transcript};
use mayoli_setup::adult::Engines;
use sha2::{Digest, Sha256};

use crate::phone::{Result, lock};

pub const FILES: [(&str, &str, &[u8]); 2] = [
    ("voix.bin", "https://exemple.test/voix.bin", b"comprendre"),
    (
        "jeu.bin",
        "https://exemple.test/jeu.bin",
        b"juger une reponse",
    ),
];

pub fn voice_models() -> &'static [Model] {
    static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| {
        let model = |(name, url, bytes): (_, _, &[u8])| Model {
            name,
            url,
            size: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        };
        FILES.into_iter().map(model).collect()
    });
    &MODELS
}

#[derive(Default)]
pub struct Mind {
    pub free: Mutex<Option<u64>>,
    pub slow: Mutex<bool>,
    pub starved: Mutex<bool>,
    working: AtomicUsize,
    loaded: AtomicUsize,
}

struct Ears(Arc<Mind>);
struct Letters;

impl Mind {
    pub fn engines(self: &Arc<Self>, cancel: &Cancel) -> Result<Engines, Error> {
        self.work(cancel)?;
        self.loaded.fetch_add(1, Ordering::AcqRel);
        Ok((Box::new(Ears(self.clone())), Box::new(Letters)))
    }

    fn work(&self, cancel: &Cancel) -> Result<(), Error> {
        self.working.fetch_add(1, Ordering::AcqRel);
        while *lock(&self.slow) && cancel.check().is_ok() {
            thread::sleep(Duration::from_millis(5));
        }
        self.working.fetch_sub(1, Ordering::AcqRel);
        cancel.check()
    }

    pub fn begin_slow_work(&self) {
        while self.working() == 0 {
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn working(&self) -> usize {
        self.working.load(Ordering::Acquire)
    }

    pub fn rests(&self) -> Result {
        for _ in 0..1000 {
            if self.working() == 0 {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err("still working".into())
    }

    pub fn loaded(&self) -> usize {
        self.loaded.load(Ordering::Acquire)
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        self.0.loaded.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Transcriber for Ears {
    fn french(&mut self, pcm: &[i16], cancel: &Cancel) -> Result<Transcript, Error> {
        self.0.work(cancel)?;
        if *lock(&self.0.starved) {
            return Err(Error::OutOfMemory);
        }
        let units: Vec<_> = pcm.iter().take(4).map(|&s| s as u16).collect();
        Ok(Transcript {
            words: String::from_utf16_lossy(&units).into(),
            uncertain: false,
        })
    }
}

impl Judge for Letters {
    fn choose(&mut self, _: &str, words: &str, choices: u8, _: &Cancel) -> Result<u8, Error> {
        let choice = words.bytes().next().and_then(|c| c.checked_sub(b'A'));
        Ok(choice.filter(|&choice| choice < choices).unwrap_or(0))
    }
}
