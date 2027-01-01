use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use mayoli_core::{DrawStrategy, QuizConfig, TargetCapabilities};
use mayoli_host::line::Games;
use mayoli_host::models::Models;
use mayoli_modules::quiz::Settings;
use mayoli_modules::{
    Error, FUEL, Game, Hex, Limits, MAX_FILE_BYTES, MAX_NOTICES_BYTES, Package, Registry, Shelf,
    Target,
};
use mayoli_setup::adult::Catalog;
use serde::{Deserialize, Serialize};

pub const GAME: &[u8] = include_bytes!("../../../modules/bebes-animaux/quiz.mayoli");
pub const LIMITS: Limits = Limits {
    file: 16 << 20,
    storage: 32 << 20,
    fuel: FUEL,
};
pub const RECALLS: Recalls = Recalls {
    key: *include_bytes!("../assets/recalls/key"),
    list: include_bytes!("../assets/recalls/list"),
};

const INDEX: &str = "shelf.json";
const NOTICES: &str = "recalls";
const ROBOTS: &str = "robots.json";

#[cfg(target_os = "macos")]
pub const FOLDER: &str = "Library/Application Support/Mayoli/games";
#[cfg(windows)]
pub const FOLDER: &str = "AppData/Local/Mayoli/games";
#[cfg(not(any(target_os = "macos", windows)))]
pub const FOLDER: &str = ".local/share/mayoli/games";

#[derive(Clone, Copy)]
pub struct Recalls {
    pub key: [u8; 32],
    pub list: &'static [u8],
}

#[derive(Serialize, Deserialize)]
struct Index {
    next: String,
    games: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    id: String,
    author: [u8; 32],
    game: Option<[u8; 32]>,
    settings: Option<Settings>,
}

pub struct Library {
    folder: PathBuf,
    games: RwLock<Vec<Arc<Package<'static>>>>,
    here: Registry,
    robot: Registry,
    key: [u8; 32],
    notices: Arc<[u8]>,
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = path.with_extension("part");
    let mut file = File::create(&part)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(part, path)
}

pub fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    use std::io::Read;

    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn is_damaged(error: &io::Error) -> bool {
    use io::ErrorKind::{InvalidData, UnexpectedEof};

    matches!(error.kind(), InvalidData | UnexpectedEof)
}

impl Games for Library {
    fn find(&self, game: &[u8; 32]) -> Option<Arc<Package<'static>>> {
        let games = self.games.read().unwrap_or_else(PoisonError::into_inner);
        games
            .iter()
            .find(|package| package.fingerprint() == *game)
            .cloned()
    }
}

impl Library {
    pub fn open(folder: PathBuf, recalls: Recalls) -> Result<Self, Error> {
        fs::create_dir_all(&folder).map_err(|_| Error::Space)?;
        let mut registry = Registry::new(recalls.key, Target::Desktop);
        let mut notices = match read(&folder.join(NOTICES), MAX_NOTICES_BYTES) {
            Ok(stored) => {
                registry = registry.apply(&stored)?;
                stored
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err(Error::Notices),
        };
        match registry.apply(recalls.list) {
            Ok(next) => {
                replace(&folder.join(NOTICES), recalls.list).map_err(|_| Error::Notices)?;
                registry = next;
                notices = recalls.list.to_vec();
            }
            Err(Error::Version) => {}
            Err(error) => return Err(error),
        }
        let mut games = vec![Arc::new(Package::verify(GAME)?)];
        for entry in fs::read_dir(&folder).map_err(|_| Error::Space)?.flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "mayoli")
                && let Ok(package) = read(&path, MAX_FILE_BYTES)
                    .map_err(|_| Error::Format)
                    .and_then(Package::verify)
            {
                games.push(Arc::new(package));
            }
        }
        Ok(Self {
            folder,
            games: RwLock::new(games),
            here: registry,
            robot: Registry::new(recalls.key, Target::K151).apply(&notices)?,
            key: recalls.key,
            notices: notices.into(),
        })
    }

    pub fn registry(&self, target: Target) -> &Registry {
        match target {
            Target::Desktop => &self.here,
            Target::K151 => &self.robot,
        }
    }

    pub fn catalog(&self) -> Catalog {
        Catalog {
            mayoli_key: self.key,
            game: GAME,
            notices: Some(self.notices.clone()),
            models: Models::default(),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn path(&self, game: &[u8; 32]) -> PathBuf {
        self.folder.join(format!("{}.mayoli", Hex(*game)))
    }

    pub fn robots(&self) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.folder.join(ROBOTS)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            robots => {
                let readable = |robots: &Vec<u8>| {
                    serde_json::from_slice::<serde::de::IgnoredAny>(robots).is_ok()
                };
                Ok(Some(robots?).filter(readable))
            }
        }
    }

    pub fn keep_robots(&self, robots: &[u8]) -> io::Result<()> {
        replace(&self.folder.join(ROBOTS), robots)
    }

    pub fn add(&self, package: Arc<Package<'static>>) -> io::Result<()> {
        let game = package.fingerprint();
        if self.find(&game).is_none() {
            replace(&self.path(&game), package.bytes())?;
            let mut games = self.games.write().unwrap_or_else(PoisonError::into_inner);
            games.push(package);
        }
        Ok(())
    }

    fn index(&self) -> io::Result<Index> {
        let bytes = read(&self.folder.join(INDEX), MAX_NOTICES_BYTES)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn lost_its_choices(&self) -> bool {
        self.index().is_err_and(|error| is_damaged(&error))
    }

    pub fn shelf(&self, draw: DrawStrategy) -> Result<Shelf<'static>, Error> {
        let bundled = Package::verify(GAME)?;
        let target = TargetCapabilities::desktop();
        let registry = self.here.clone();
        let mut shelf = Shelf::new(&bundled.manifest().id, target, draw, LIMITS, registry)?;
        let index = match self.index() {
            Ok(index) => index,
            Err(error) if error.kind() == io::ErrorKind::NotFound || is_damaged(&error) => {
                shelf.restore(GAME)?;
                return Ok(shelf);
            }
            Err(_) => return Err(Error::Space),
        };
        for entry in index.games {
            shelf.bind(&entry.id, entry.author)?;
            let original = bundled.fingerprint();
            let original = || {
                self.find(&original)
                    .filter(|_| entry.id == bundled.manifest().id)
            };
            let stored = entry.game.map(|game| self.find(&game).or_else(original));
            let Some(package) = stored.flatten() else {
                continue;
            };
            if shelf.restore(package.bytes().to_vec()).is_err() {
                continue;
            }
            if let Some(Ok(settings)) = entry.settings.map(QuizConfig::try_from) {
                shelf.configure(&entry.id, settings).unwrap_or_default();
            }
        }
        shelf.choose(&index.next).unwrap_or_default();
        Ok(shelf)
    }

    pub fn keep(&self, shelf: &Shelf<'_>) -> io::Result<()> {
        let index = Index {
            next: shelf.next().to_owned(),
            games: shelf
                .slots()
                .filter_map(|slot| {
                    let signed = slot.active().map(|package| &package.manifest().game);
                    let chosen = slot.settings().filter(|chosen| {
                        !matches!(signed, Some(Game::Quiz { settings, .. }) if settings == chosen)
                    });
                    Some(Entry {
                        id: slot.id().to_owned(),
                        author: slot.author()?,
                        game: slot.active().map(Package::fingerprint),
                        settings: chosen.map(Settings::from),
                    })
                })
                .collect(),
        };
        replace(&self.folder.join(INDEX), &serde_json::to_vec(&index)?)
    }
}
