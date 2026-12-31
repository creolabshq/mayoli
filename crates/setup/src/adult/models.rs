use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use mayoli_host::line::POLL;
use mayoli_host::models::Model;

use super::{Message, Platform};
use crate::Trouble;

const STOP_ATTEMPTS: u8 = 40;

pub(super) struct Models {
    platform: Arc<dyn Platform>,
    pub folder: PathBuf,
    list: &'static [Model],
    outbox: Sender<Message>,
    job: Option<Arc<AtomicBool>>,
    wanted: bool,
}

fn length(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |file| file.len())
}

fn verified(model: &Model, path: &Path) -> bool {
    File::open(path).is_ok_and(|file| model.verify(file).is_ok())
}

fn draft(path: &Path) -> PathBuf {
    path.with_extension("part")
}

fn keep(model: &Model, file: &Path, wanted: &AtomicBool) -> Result<(), Trouble> {
    if !verified(model, &draft(file)) {
        fs::remove_file(draft(file)).map_err(|_| Trouble::Storage)?;
        return Err(Trouble::Models);
    }
    if !wanted.load(Ordering::Acquire) {
        return Err(Trouble::Download);
    }
    fs::rename(draft(file), file).map_err(|_| Trouble::Storage)
}

fn fetch(
    platform: &dyn Platform,
    folder: &Path,
    model: &Model,
    wanted: &AtomicBool,
) -> Result<(), Trouble> {
    let file = folder.join(model.name);
    if verified(model, &file) {
        return Ok(());
    }
    let mut received = length(&draft(&file));
    while received < model.size {
        if !wanted.load(Ordering::Acquire) {
            return Err(Trouble::Download);
        }
        platform.download(model.url, &draft(&file))?;
        let more = length(&draft(&file));
        if more <= received {
            return Err(Trouble::Download);
        }
        received = more;
    }
    keep(model, &file, wanted)
}

pub(super) struct Copies(pub Vec<PathBuf>);

impl Drop for Copies {
    fn drop(&mut self) {
        for path in &self.0 {
            fs::remove_file(path).unwrap_or_default();
        }
    }
}

fn copy(list: &[Model], folder: &Path, source: &Path, wanted: &AtomicBool) -> Result<(), Trouble> {
    let size = length(source);
    let model = list
        .iter()
        .find(|model| model.size == size && verified(model, source))
        .ok_or(Trouble::Models)?;
    let file = folder.join(model.name);
    if fs::rename(source, draft(&file)).is_err() {
        fs::copy(source, draft(&file)).map_err(|_| Trouble::Storage)?;
    }
    keep(model, &file, wanted)
}

impl Models {
    pub fn open(
        platform: Arc<dyn Platform>,
        folder: PathBuf,
        list: &'static [Model],
        outbox: Sender<Message>,
    ) -> Result<Self, Trouble> {
        fs::create_dir_all(&folder).map_err(|_| Trouble::Storage)?;
        Ok(Self {
            platform,
            folder,
            list,
            outbox,
            job: None,
            wanted: false,
        })
    }

    pub fn size(&self) -> u64 {
        self.list.iter().map(|model| model.size).sum()
    }

    pub fn received(&self) -> u64 {
        let received = |model: &Model| {
            let file = self.folder.join(model.name);
            length(&file).max(length(&draft(&file))).min(model.size)
        };
        self.list.iter().map(received).sum()
    }

    pub fn stored(&self) -> bool {
        let stored = |model: &Model| length(&self.folder.join(model.name)) == model.size;
        !self.preparing() && self.list.iter().all(stored)
    }

    pub fn preparing(&self) -> bool {
        self.wanted || self.job.is_some()
    }

    fn start(&mut self, work: impl FnOnce(&AtomicBool) -> Result<(), Trouble> + Send + 'static) {
        let wanted = Arc::new(AtomicBool::new(true));
        self.job = Some(wanted.clone());
        let outbox = self.outbox.clone();
        thread::spawn(move || outbox.send(Message::Prepared(work(&wanted))).is_ok());
    }

    fn check_processor(&self) -> Result<(), Trouble> {
        let suited = self.platform.runs_engines();
        suited.then_some(()).ok_or(Trouble::Processor)
    }

    pub fn prepare(&mut self) -> Result<(), Trouble> {
        self.check_processor()?;
        self.wanted = true;
        if self.job.is_none() {
            let (platform, folder, list) = (self.platform.clone(), self.folder.clone(), self.list);
            self.start(move |wanted| {
                list.iter()
                    .try_for_each(|model| fetch(&*platform, &folder, model, wanted))
            });
        }
        Ok(())
    }

    pub fn import(&mut self, copies: Copies) -> Result<(), Trouble> {
        self.check_processor()?;
        if self.preparing() {
            return Err(Trouble::Busy);
        }
        let (folder, list) = (self.folder.clone(), self.list);
        self.start(move |wanted| {
            let mut paths = copies.0.iter();
            paths.try_for_each(|path| copy(list, &folder, path, wanted))
        });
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

    pub fn finish(&mut self, result: Result<(), Trouble>) -> Result<(), Trouble> {
        let job = self.job.take();
        if job.is_some_and(|job| !job.load(Ordering::Acquire)) {
            return Ok(());
        }
        self.wanted = false;
        result
    }
}
