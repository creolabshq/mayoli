use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;

use mayoli_setup::robot;

pub const ROOM: usize = 1_700_000;
const RECORD: &str = "record";
const NOTICES: &str = "notices";
const WIFI: &str = "wifi";
const STAGED: &str = "staged";
const DRAFT: &str = "draft";
const GAMES: &str = "games";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wifi {
    pub ssid: String,
    pub password: String,
}

#[derive(Default)]
pub struct Kept {
    pub record: Option<Vec<u8>>,
    pub notices: Option<Vec<u8>>,
    pub wifi: Option<Wifi>,
    pub games: BTreeMap<String, Vec<u8>>,
}

pub struct Vault {
    root: PathBuf,
}

fn absent(removed: io::Result<()>) -> io::Result<()> {
    removed.or_else(|error| match error.kind() {
        ErrorKind::NotFound => Ok(()),
        _ => Err(error),
    })
}

impl Vault {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let vault = Self { root: root.into() };
        fs::create_dir_all(vault.root.join(GAMES))?;
        vault.remove(STAGED)?;
        vault.remove(DRAFT)?;
        Ok(vault)
    }

    pub fn load(&self) -> io::Result<Kept> {
        let mut games = BTreeMap::new();
        for entry in fs::read_dir(self.root.join(GAMES))? {
            let entry = entry?;
            let id = entry.file_name().to_string_lossy().into_owned();
            games.extend(fs::read(entry.path()).ok().map(|bytes| (id, bytes)));
        }
        let wifi = self.read(WIFI).ok().flatten();
        let wifi = wifi.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Ok(Kept {
            record: self.read(RECORD)?,
            notices: self.read(NOTICES)?,
            wifi: wifi.map(|(ssid, password)| Wifi { ssid, password }),
            games,
        })
    }

    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.root.join(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        absent(fs::remove_file(self.root.join(name)))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.remove(name)?;
        let written = File::create(self.root.join(name)).and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        });
        written.or_else(|error| self.remove(name).and(Err(error)))
    }

    fn replace(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.write(DRAFT, bytes)?;
        fs::rename(self.root.join(DRAFT), self.root.join(name))
    }

    pub fn store(&self, place: robot::File<'_>, bytes: &[u8]) -> io::Result<()> {
        match place {
            robot::File::Record => self.replace(RECORD, bytes),
            robot::File::Notices => self.replace(NOTICES, bytes),
            robot::File::Staged(_) => self.write(STAGED, bytes),
        }
    }

    pub fn store_wifi(&self, wifi: &Wifi) -> io::Result<()> {
        let bytes = serde_json::to_vec(&(&wifi.ssid, &wifi.password)).map_err(io::Error::other)?;
        self.replace(WIFI, &bytes)
    }

    pub fn forget_wifi(&self) -> io::Result<()> {
        self.remove(WIFI)
    }

    fn game(&self, id: &str) -> PathBuf {
        self.root.join(GAMES).join(id)
    }

    pub fn promote(&self, id: &str) -> io::Result<()> {
        fs::rename(self.root.join(STAGED), self.game(id))
    }

    pub fn erase_game(&self, id: &str) -> io::Result<()> {
        absent(fs::remove_file(self.game(id)))
    }
}
