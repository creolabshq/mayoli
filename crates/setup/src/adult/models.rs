use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use mayoli_host::Error;
use mayoli_host::line::POLL;
use mayoli_host::models::{Model, Models};

use super::{Message, Platform};
use crate::Trouble;

const STOP_ATTEMPTS: u8 = 40;

pub(super) struct Preparation {
    platform: Arc<dyn Platform>,
    models: Models,
    outbox: Sender<Message>,
    job: Option<Arc<AtomicBool>>,
    wanted: bool,
}

pub(super) struct Copies(pub Vec<PathBuf>);

impl Drop for Copies {
    fn drop(&mut self) {
        for path in &self.0 {
            fs::remove_file(path).unwrap_or_default();
        }
    }
}

fn fetch(platform: &dyn Platform, models: &Models, wanted: &AtomicBool) -> Result<(), Error> {
    models.discard_damaged();
    models.missing().into_iter().try_for_each(|model| {
        models.store(model, wanted, |part| {
            let mut received = models.received(model);
            while received < model.size && wanted.load(Ordering::Acquire) {
                platform.download(model.url, part)?;
                let more = models.received(model);
                if more <= received {
                    return Err(Error::Link);
                }
                received = more;
            }
            Ok(())
        })
    })
}

fn take_in(copies: &Copies, models: &Models, wanted: &AtomicBool) -> Result<(), Error> {
    copies.0.iter().try_for_each(|copy| {
        let size = fs::metadata(copy).map_or(0, |file| file.len());
        let same = |model: &&Model| {
            model.size == size && File::open(copy).is_ok_and(|file| model.verify(file).is_ok())
        };
        let model = models.needed.iter().find(same).ok_or(Error::InvalidModel)?;
        models.store(model, wanted, |part| {
            if fs::rename(copy, part).is_err() {
                fs::copy(copy, part).map_err(|_| Error::Storage)?;
            }
            Ok(())
        })
    })
}

impl Preparation {
    pub fn new(platform: Arc<dyn Platform>, models: Models, outbox: Sender<Message>) -> Self {
        Self {
            platform,
            models,
            outbox,
            job: None,
            wanted: false,
        }
    }

    pub fn size(&self) -> u64 {
        self.models.needed.iter().map(|model| model.size).sum()
    }

    pub fn received(&self) -> u64 {
        let needed = self.models.needed.iter();
        needed.map(|model| self.models.received(model)).sum()
    }

    pub fn stored(&self) -> bool {
        !self.preparing() && self.platform.runs_engines() && self.models.missing().is_empty()
    }

    pub fn preparing(&self) -> bool {
        self.wanted || self.job.is_some()
    }

    fn start(
        &mut self,
        work: impl FnOnce(&Models, &AtomicBool) -> Result<(), Error> + Send + 'static,
    ) {
        let wanted = Arc::new(AtomicBool::new(true));
        self.job = Some(wanted.clone());
        let (models, outbox) = (self.models.clone(), self.outbox.clone());
        thread::spawn(move || {
            let prepared = work(&models, &wanted);
            outbox.send(Message::Prepared(prepared)).is_ok()
        });
    }

    fn check_processor(&self) -> Result<(), Trouble> {
        let suited = self.platform.runs_engines();
        suited.then_some(()).ok_or(Trouble::Processor)
    }

    pub fn prepare(&mut self) -> Result<(), Trouble> {
        self.check_processor()?;
        self.wanted = true;
        if self.job.is_none() {
            let platform = self.platform.clone();
            self.start(move |models, wanted| fetch(&*platform, models, wanted));
        }
        Ok(())
    }

    pub fn import(&mut self, copies: Copies) -> Result<(), Trouble> {
        self.check_processor()?;
        if !self.preparing() {
            self.start(move |models, wanted| take_in(&copies, models, wanted));
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        self.interrupt();
        self.wanted = false;
    }

    pub fn pause(&self) {
        if self.wanted {
            self.interrupt();
        }
    }

    fn interrupt(&self) {
        if let Some(job) = &self.job {
            job.store(false, Ordering::Release);
            for _ in (0..STOP_ATTEMPTS).take_while(|_| Arc::strong_count(job) > 1) {
                self.platform.stop_download();
                thread::sleep(POLL);
            }
        }
    }

    pub fn resume(&mut self) {
        if self.wanted {
            self.prepare().unwrap_or_default();
        }
    }

    pub fn finish(&mut self, result: Result<(), Error>) -> Result<(), Trouble> {
        let job = self.job.take();
        if job.is_some_and(|job| !job.load(Ordering::Acquire)) {
            return Ok(());
        }
        self.wanted = false;
        Ok(result?)
    }
}
