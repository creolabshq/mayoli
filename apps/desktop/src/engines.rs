use std::path::Path;

use mayoli_host::{Error, Host};

#[cfg(feature = "native")]
type Engines = Host<mayoli_host::native::Whisper, mayoli_host::native::Luth>;
#[cfg(not(feature = "native"))]
type Engines = Host<Absent, Absent>;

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
