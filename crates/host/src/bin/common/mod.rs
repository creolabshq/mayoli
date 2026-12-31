use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use mayoli_host::Error;
use zeroize::Zeroizing;

pub const THREADS: i32 = 6;

pub fn models() -> Result<PathBuf, Error> {
    std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or(Error::InvalidModel)
}

#[cfg(unix)]
fn pipe(stream: impl std::os::fd::AsFd) -> std::io::Result<File> {
    stream.as_fd().try_clone_to_owned().map(File::from)
}

#[cfg(windows)]
fn pipe(stream: impl std::os::windows::io::AsHandle) -> std::io::Result<File> {
    stream.as_handle().try_clone_to_owned().map(File::from)
}

pub fn output(bytes: &[u8]) -> Result<(), Error> {
    pipe(std::io::stdout())
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|_| Error::Engine)
}

pub fn input(max: usize) -> Result<Zeroizing<Vec<u8>>, Error> {
    let mut data = Zeroizing::new(Vec::new());
    data.try_reserve_exact(max + 1)
        .map_err(|_| Error::OutOfMemory)?;
    let input = pipe(std::io::stdin()).map_err(|_| Error::Engine)?;
    output(&[0])?;
    input
        .take((max + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|_| Error::Engine)?;
    if data.is_empty() || data.len() > max {
        return Err(Error::InvalidInput);
    }
    Ok(data)
}

pub fn finish(result: Result<(), Error>) -> ExitCode {
    let code = match result {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Error::InvalidModel) => 1,
        Err(Error::OutOfMemory) => 2,
        Err(Error::InvalidInput) => 3,
        Err(_) => 4,
    };
    if output(&[code]).is_err() {
        return ExitCode::from(4);
    }
    ExitCode::from(code)
}
