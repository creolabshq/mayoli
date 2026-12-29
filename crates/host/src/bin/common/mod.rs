use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use mayoli_host::{Error, Model};
use zeroize::Zeroizing;

pub struct Verified {
    _file: File,
    pub path: PathBuf,
}

pub fn model(name: &str, expected: Model) -> Result<Verified, Error> {
    let dir = std::env::args_os().nth(1).ok_or(Error::InvalidModel)?;
    let path = PathBuf::from(dir).join(name);
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
    let mut file = options.open(&path).map_err(|_| Error::InvalidModel)?;
    expected.verify(&mut file)?;
    file.rewind().map_err(|_| Error::InvalidModel)?;
    #[cfg(unix)]
    let path = PathBuf::from(format!(
        "/dev/fd/{}",
        std::os::fd::AsRawFd::as_raw_fd(&file)
    ));
    Ok(Verified { _file: file, path })
}

pub fn input(max: usize) -> Result<Zeroizing<Vec<u8>>, Error> {
    let mut data = Zeroizing::new(Vec::new());
    data.try_reserve_exact(max + 1)
        .map_err(|_| Error::OutOfMemory)?;
    std::io::stdout()
        .write_all(&[0])
        .and_then(|_| std::io::stdout().flush())
        .map_err(|_| Error::Engine)?;
    std::io::stdin()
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
    drop(std::io::stdout().write_all(&[code]));
    ExitCode::from(code)
}
