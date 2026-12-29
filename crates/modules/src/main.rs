use std::env;
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use ed25519_dalek::SigningKey;
use mayoli_core::ReplyId;
use mayoli_modules::{MAX_CLIP_BYTES, MAX_FILE_BYTES, MAX_MANIFEST_BYTES, Package, pack};
use zeroize::Zeroizing;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, folder, file] if cmd == "pack" => {
            let path = Path::new(folder);
            let json = String::from_utf8(read(path.join("game.json"), MAX_MANIFEST_BYTES)?)?;
            let mut seed = Zeroizing::new([0; 32]);
            let mut input = io::stdin().lock();
            input.read_exact(&mut *seed)?;
            if input.read(&mut [0])? != 0 {
                return Err("expected exactly 32 seed bytes on stdin".into());
            }
            let bytes = pack(&SigningKey::from_bytes(&seed), &json, |id| {
                read(path.join(format!("{id}.pcm")), MAX_CLIP_BYTES)
                    .map_err(|_| mayoli_modules::Error::Reply(id))
            })?;
            Package::verify(&bytes)?;
            File::create_new(file)?.write_all(&bytes)?;
        }
        [cmd, file] if cmd == "verify" => {
            let bytes = read(file, MAX_FILE_BYTES)?;
            let package = Package::verify(&bytes)?;
            let manifest = package.manifest();
            println!(
                "{} v{} · {} · {} clips · {} bytes",
                manifest.id,
                manifest.version,
                manifest.author,
                manifest.replies.len(),
                bytes.len()
            );
            for (name, hash) in [
                ("Ed25519", package.author_key()),
                ("SHA-256", package.fingerprint()),
            ] {
                print!("{name} ");
                for byte in hash {
                    print!("{byte:02x}");
                }
                println!();
            }
        }
        [cmd, file, folder] if cmd == "unpack" => {
            let bytes = read(file, MAX_FILE_BYTES)?;
            let package = Package::verify(&bytes)?;
            let path = Path::new(folder);
            fs::create_dir(path)?;
            File::create_new(path.join("game.json"))?.write_all(package.manifest_json())?;
            for reply in &package.manifest().replies {
                let samples = package
                    .clip(ReplyId(reply.id))
                    .ok_or(mayoli_modules::Error::Reply(reply.id))?;
                File::create_new(path.join(format!("{}.pcm", reply.id)))?.write_all(samples)?;
            }
        }
        _ => {
            return Err(
                "usage: mayoli-module pack DIR FILE < SEED | verify FILE | unpack FILE DIR".into(),
            );
        }
    }
    Ok(())
}

fn read(file: impl AsRef<Path>, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(file)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}
