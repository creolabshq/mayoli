mod luth;
mod whisper;

use std::path::Path;

use crate::Error;
pub use luth::Luth;
pub use whisper::Whisper;

const THREADS: i32 = 4;

pub fn load(models: &Path) -> Result<(Whisper, Luth), Error> {
    #[cfg(all(target_arch = "aarch64", any(target_os = "ios", target_os = "android")))]
    if !std::arch::is_aarch64_feature_detected!("dotprod")
        || !std::arch::is_aarch64_feature_detected!("fp16")
    {
        return Err(Error::Engine);
    }
    let speech = Whisper::load(models, true, THREADS)?;
    let judge = Luth::load(models, THREADS)?;
    drop((speech.prepare()?, judge.prepare()?));
    Ok((speech, judge))
}
