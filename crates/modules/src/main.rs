use std::env;
use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use ed25519_dalek::SigningKey;
use mayoli_modules::{
    MAX_CLIP_BYTES, MAX_FILE_BYTES, MAX_MANIFEST_BYTES, MAX_NOTICES_BYTES, Package, Part, pack,
    sign_notices,
};
use tempfile::{TempPath, tempdir_in};
use zeroize::Zeroizing;

type Result = std::result::Result<(), Box<dyn Error>>;

fn main() -> Result {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, folder, file] if cmd == "pack" => {
            let path = Path::new(folder);
            let json = String::from_utf8(read(path.join("game.json"), MAX_MANIFEST_BYTES)?)?;
            let bytes = pack(&signing_key()?, &json, |part| {
                read(path.join(file_name(part)), MAX_CLIP_BYTES).map_err(|_| match part {
                    Part::Compute => mayoli_modules::Error::Compute,
                    Part::Reply(id) => mayoli_modules::Error::Reply(id),
                })
            })?;
            Package::verify(&bytes)?;
            publish(Path::new(file), |path| write(path, &bytes))?;
        }
        [cmd, json, file] if cmd == "notices" => {
            let json = String::from_utf8(read(json, MAX_NOTICES_BYTES)?)?;
            let bytes = sign_notices(&signing_key()?, &json)?;
            publish(Path::new(file), |path| write(path, &bytes))?;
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
            publish(Path::new(folder), |path| {
                fs::create_dir(path)?;
                write(path.join("game.json"), package.manifest_json())?;
                for part in package.manifest().parts() {
                    let content = package.part(part).ok_or(mayoli_modules::Error::Format)?;
                    write(path.join(file_name(part)), content)?;
                }
                Ok(())
            })?;
        }
        _ => {
            return Err(
                "usage: mayoli-module pack DIR FILE < SEED | verify FILE | unpack FILE DIR | notices JSON FILE < SEED".into(),
            );
        }
    }
    Ok(())
}

fn signing_key() -> std::result::Result<SigningKey, Box<dyn Error>> {
    let mut seed = Zeroizing::new([0; 32]);
    let mut input = io::stdin().lock();
    input.read_exact(&mut *seed)?;
    if input.read(&mut [0])? != 0 {
        return Err("expected exactly 32 seed bytes on stdin".into());
    }
    Ok(SigningKey::from_bytes(&seed))
}

fn file_name(part: Part) -> String {
    match part {
        Part::Compute => "compute.wasm".into(),
        Part::Reply(id) => format!("{id}.pcm"),
    }
}

fn publish(destination: &Path, prepare: impl FnOnce(&Path) -> Result) -> Result {
    let staging = tempdir_in(destination.parent().ok_or("invalid output path")?)?;
    let output = TempPath::try_from_path(staging.path().join("output"))?;
    prepare(&output)?;
    output.persist_noclobber(destination)?;
    Ok(())
}

fn write(path: impl AsRef<Path>, bytes: &[u8]) -> Result {
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn read(file: impl AsRef<Path>, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(file)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_writes_leave_no_output_and_retries_never_overwrite() -> Result {
        for directory in [false, true] {
            let root = tempdir_in(env::current_exe()?.parent().ok_or("no test directory")?)?;
            let destination = root.path().join("game");
            let prepare = |path: &Path, data: &[u8]| {
                if directory {
                    fs::create_dir(path)?;
                    write(path.join("game.json"), data)
                } else {
                    write(path, data)
                }
            };
            assert!(
                publish(&destination, |path| {
                    prepare(path, b"partial")?;
                    Err(io::Error::other("interrupted write").into())
                })
                .is_err()
            );
            assert_eq!(fs::read_dir(root.path())?.count(), 0);
            publish(&destination, |path| prepare(path, b"complete"))?;
            assert!(publish(&destination, |path| prepare(path, b"replacement")).is_err());
            let file = if directory {
                destination.join("game.json")
            } else {
                destination
            };
            assert_eq!(fs::read(file)?, b"complete");
        }
        Ok(())
    }
}
