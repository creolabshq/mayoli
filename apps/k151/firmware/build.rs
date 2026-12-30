use std::{env, error::Error, fs, path::PathBuf, process::Command};

use mayoli_core::{
    BRIEF_INSTRUCTIONS, HOST_DISCONNECTED, HOST_NOT_READY, OFFER_GAME, PAUSED_PROMPT, QUESTION_CAT,
    RESUME_ACK, RESUME_GESTURE, STOP_ACK, WAKE_INVITATION, ask_question, reply_text,
};

fn main() -> Result<(), Box<dyn Error>> {
    embuild::espidf::sysenv::output();
    let dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing build directory")?);
    let wave = dir.join("speech.wav");
    let mut clips = String::from("&[\n");
    for id in [
        WAKE_INVITATION,
        OFFER_GAME,
        BRIEF_INSTRUCTIONS,
        ask_question(QUESTION_CAT).ok_or("missing question")?,
        PAUSED_PROMPT,
        HOST_NOT_READY,
        HOST_DISCONNECTED,
        RESUME_ACK,
        RESUME_GESTURE,
        STOP_ACK,
    ] {
        let text = reply_text(id).ok_or("missing prompt")?;
        let file = format!("{}.pcm", id.raw());
        let speech = Command::new("espeak-ng")
            .args(["-v", "fr-fr", "-s", "150", "-w"])
            .arg(&wave)
            .arg(text)
            .status()?;
        if !speech.success() {
            return Err("eSpeak NG failed".into());
        }
        let pcm = dir.join(&file);
        let converted = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(&wave)
            .args(["-ar", "16000", "-ac", "1", "-f", "s16le"])
            .arg(&pcm)
            .status()?;
        if !converted.success() {
            return Err("FFmpeg failed".into());
        }
        let bytes = fs::metadata(pcm)?.len();
        if bytes == 0 || bytes % 2 != 0 {
            return Err("invalid synthetic PCM".into());
        }
        clips.push_str(&format!(
            "(mayoli_core::ReplyId({}), include_bytes!({file:?}).as_slice()),\n",
            id.raw()
        ));
    }
    clips.push(']');
    fs::write(dir.join("clips.rs"), clips)?;
    Ok(())
}
