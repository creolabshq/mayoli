use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mayoli_host::{Error, Host, Model};

use crate::line::lock;

#[cfg(feature = "native")]
pub type Engines = Host<mayoli_host::native::Whisper, mayoli_host::native::Luth>;
#[cfg(not(feature = "native"))]
pub type Engines = Host<Absent, Absent>;

const POLL: Duration = Duration::from_millis(250);
const CHUNK: u64 = 1 << 20;
static STAGING: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone)]
pub enum Source {
    Internet,
    Folder(PathBuf),
}

#[derive(Clone)]
pub struct Models {
    pub folder: PathBuf,
    pub needed: &'static [Model],
}

#[derive(Default)]
struct Work {
    stopped: bool,
    download: Option<Child>,
}

#[derive(Default)]
pub struct Preparation(Arc<Mutex<Work>>);

impl Drop for Preparation {
    fn drop(&mut self) {
        let mut work = lock(&self.0);
        work.stopped = true;
        if let Some(mut download) = work.download.take() {
            drop(download.kill());
            drop(download.wait());
        }
    }
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |file| file.len())
}

impl Models {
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

    pub fn prepare(
        self,
        source: Source,
        progress: impl Fn(u64) + Send + 'static,
        done: impl FnOnce(Result<(), Error>) + Send + 'static,
    ) -> Preparation {
        let preparation = Preparation::default();
        let work = preparation.0.clone();
        thread::spawn(move || {
            let _alone = lock(&STAGING);
            let result = self.missing().into_iter().try_fold(0, |ready, model| {
                self.fetch(model, &source, &work, &|size| progress(ready + size))?;
                Ok(ready + model.size)
            });
            if !lock(&work).stopped {
                done(result.map(drop));
            }
        });
        preparation
    }

    fn fetch(
        &self,
        model: &Model,
        source: &Source,
        work: &Mutex<Work>,
        progress: &impl Fn(u64),
    ) -> Result<(), Error> {
        let failed = |_| Error::InvalidModel;
        if lock(work).stopped {
            return Err(Error::Interrupted);
        }
        fs::create_dir_all(&self.folder).map_err(failed)?;
        let part = self.folder.join(format!("{}.part", model.name));
        match source {
            Source::Folder(folder) => {
                let source = File::open(folder.join(model.name)).map_err(failed)?;
                let mut copy = File::create(&part).map_err(failed)?;
                while io::copy(&mut (&source).take(CHUNK), &mut copy).map_err(failed)? > 0 {
                    if lock(work).stopped {
                        return Err(Error::Interrupted);
                    }
                }
            }
            Source::Internet if size(&part) == model.size => {}
            Source::Internet => download(model.url, &part, work, progress)?,
        }
        if lock(work).stopped {
            return Err(Error::Interrupted);
        }
        let verified = File::options()
            .read(true)
            .write(true)
            .open(&part)
            .map_err(failed)
            .and_then(|file| model.verify(&file).and(file.sync_all().map_err(failed)));
        if verified.is_err() {
            fs::remove_file(&part).map_err(failed)?;
        }
        verified?;
        fs::rename(&part, self.folder.join(model.name)).map_err(failed)?;
        progress(model.size);
        Ok(())
    }
}

fn download(
    url: &str,
    part: &Path,
    work: &Mutex<Work>,
    progress: &impl Fn(u64),
) -> Result<(), Error> {
    let mut command = Command::new("curl");
    command
        .args(["--fail", "--location", "--silent"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--retry", "3", "--continue-at", "-", "--output"])
        .arg(part)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    {
        let mut work = lock(work);
        if work.stopped {
            return Err(Error::Interrupted);
        }
        work.download = Some(command.spawn().map_err(|_| Error::Engine)?);
    }
    loop {
        thread::sleep(POLL);
        progress(size(part));
        let mut work = lock(work);
        let download = work.download.as_mut().ok_or(Error::Interrupted)?;
        if let Some(status) = download.try_wait().map_err(|_| Error::Engine)? {
            work.download = None;
            return status.success().then_some(()).ok_or(Error::Link);
        }
    }
}

#[cfg(target_os = "macos")]
pub const MODELS: &str = "Library/Application Support/Mayoli/models";
#[cfg(windows)]
pub const MODELS: &str = "AppData/Local/Mayoli/models";
#[cfg(not(any(target_os = "macos", windows)))]
pub const MODELS: &str = ".local/share/mayoli/models";

#[cfg(feature = "native")]
pub fn load(programs: &Path, models: &Path) -> Result<Engines, Error> {
    use mayoli_host::native::{Luth, Whisper};
    use std::env::consts::EXE_SUFFIX;

    let program = |name: &str| programs.join(format!("{name}{EXE_SUFFIX}"));
    Ok(Host::new(
        Whisper::load(program("mayoli-whisper"), models, true)?,
        Luth::load(program("mayoli-luth"), models)?,
    ))
}

#[cfg(not(feature = "native"))]
pub fn load(_: &Path, _: &Path) -> Result<Engines, Error> {
    Err(Error::Engine)
}

#[cfg(not(feature = "native"))]
pub enum Absent {}

#[cfg(not(feature = "native"))]
impl mayoli_host::Transcriber for Absent {
    fn french(
        &mut self,
        _: &[i16],
        _: &mayoli_host::Cancel,
    ) -> Result<mayoli_host::Transcript, Error> {
        match *self {}
    }
}

#[cfg(not(feature = "native"))]
impl mayoli_host::Judge for Absent {
    fn choose(&mut self, _: &str, _: &str, _: u8, _: &mayoli_host::Cancel) -> Result<u8, Error> {
        match *self {}
    }
}
