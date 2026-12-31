mod luth;
mod whisper;

use std::path::Path;

use crate::{Cancel, Error};
pub use luth::Luth;
pub use whisper::Whisper;

const THREADS: i32 = 4;

pub fn supported() -> bool {
    #[cfg(all(target_arch = "aarch64", any(target_os = "ios", target_os = "android")))]
    return std::arch::is_aarch64_feature_detected!("dotprod")
        && std::arch::is_aarch64_feature_detected!("fp16");
    #[cfg(not(all(target_arch = "aarch64", any(target_os = "ios", target_os = "android"))))]
    true
}

pub fn load(models: &Path, cancel: &Cancel) -> Result<(Whisper, Luth), Error> {
    if !supported() {
        return Err(Error::Engine);
    }
    cancel.check()?;
    let speech = Whisper::load(models, true, THREADS)?;
    cancel.check()?;
    let judge = Luth::load(models, THREADS, cancel)?;
    cancel.check()?;
    drop((speech.prepare()?, judge.prepare()?));
    Ok((speech, judge))
}
