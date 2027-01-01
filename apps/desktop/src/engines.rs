use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mayoli_host::line::lock;
use mayoli_host::models::{Models, size};
use mayoli_host::{Error, Host};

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

struct Work {
    wanted: AtomicBool,
    download: Mutex<Option<Child>>,
}

pub struct Preparation(Arc<Work>);

impl Drop for Preparation {
    fn drop(&mut self) {
        self.0.wanted.store(false, Ordering::Release);
        if let Some(mut download) = lock(&self.0.download).take() {
            drop(download.kill());
            drop(download.wait());
        }
    }
}

pub fn prepare(
    models: Models,
    source: Source,
    progress: impl Fn(u64) + Send + 'static,
    done: impl FnOnce(Result<(), Error>) + Send + 'static,
) -> Preparation {
    let work = Arc::new(Work {
        wanted: AtomicBool::new(true),
        download: Mutex::default(),
    });
    let preparation = Preparation(work.clone());
    thread::spawn(move || {
        let _alone = lock(&STAGING);
        let result = models.missing().into_iter().try_fold(0, |ready, model| {
            models.store(model, &work.wanted, |part| match &source {
                Source::Folder(folder) => copy(&folder.join(model.name), part, &work.wanted),
                Source::Internet if size(part) >= model.size => Ok(()),
                Source::Internet => download(model.url, part, &work, || {
                    progress(ready + models.received(model));
                }),
            })?;
            progress(ready + model.size);
            Ok(ready + model.size)
        });
        if work.wanted.load(Ordering::Acquire) {
            done(result.map(drop));
        }
    });
    preparation
}

fn copy(source: &Path, part: &Path, wanted: &AtomicBool) -> Result<(), Error> {
    let source = File::open(source).map_err(|_| Error::InvalidModel)?;
    let failed = |_| Error::Storage;
    let mut copy = File::create(part).map_err(failed)?;
    while io::copy(&mut (&source).take(CHUNK), &mut copy).map_err(failed)? > 0 {
        if !wanted.load(Ordering::Acquire) {
            return Err(Error::Interrupted);
        }
    }
    Ok(())
}

fn download(url: &str, part: &Path, work: &Work, progress: impl Fn()) -> Result<(), Error> {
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
        let mut download = lock(&work.download);
        if !work.wanted.load(Ordering::Acquire) {
            return Err(Error::Interrupted);
        }
        *download = Some(command.spawn().map_err(|_| Error::Engine)?);
    }
    loop {
        thread::sleep(POLL);
        progress();
        let mut running = lock(&work.download);
        let download = running.as_mut().ok_or(Error::Interrupted)?;
        if let Some(status) = download.try_wait().map_err(|_| Error::Engine)? {
            *running = None;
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
