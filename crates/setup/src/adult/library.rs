use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mayoli_host::line::Games;
use mayoli_modules::{Block, Hex, MAX_FILE_BYTES, Motion, Package, Registry};

use super::state::Sheet;
use crate::robot::unblocked;
use crate::wire::{Status, Trouble};

pub(super) struct Files {
    folder: PathBuf,
    bundled: &'static [u8],
}

pub(super) struct Library {
    pub files: Arc<Files>,
    sheets: Vec<Sheet>,
}

fn sheet(bytes: &[u8], bundled: bool) -> Result<Sheet, Trouble> {
    Ok(Sheet {
        bundled,
        ..Sheet::of(&Package::verify(bytes)?)
    })
}

fn read(path: &Path) -> Result<Vec<u8>, Trouble> {
    let size = fs::metadata(path).map_err(|_| Trouble::File)?.len();
    if size > MAX_FILE_BYTES as u64 {
        return Err(Trouble::Size);
    }
    fs::read(path).map_err(|_| Trouble::File)
}

impl Files {
    fn path(&self, fingerprint: &Hex) -> PathBuf {
        self.folder.join(format!("{fingerprint}.mayoli"))
    }

    pub fn read(&self, fingerprint: &Hex) -> Result<Package<'static>, Trouble> {
        let mut package = Package::verify(self.bundled)?;
        if package.fingerprint() != fingerprint.0 {
            package = Package::verify(read(&self.path(fingerprint))?)?;
        }
        let same = package.fingerprint() == fingerprint.0;
        same.then_some(package).ok_or(Trouble::Damaged)
    }
}

impl Games for Files {
    fn find(&self, game: &[u8; 32]) -> Option<Arc<Package<'static>>> {
        self.read(&Hex(*game)).ok().map(Arc::new)
    }
}

impl Library {
    pub fn open(folder: PathBuf, bundled: &'static [u8]) -> Result<Self, Trouble> {
        fs::create_dir_all(&folder).map_err(|_| Trouble::Storage)?;
        let mut sheets = vec![sheet(bundled, true)?];
        for entry in fs::read_dir(&folder).map_err(|_| Trouble::Storage)? {
            let path = entry.map_err(|_| Trouble::Storage)?.path();
            if path.extension() != Some("mayoli".as_ref()) {
                continue;
            }
            if let Ok(imported) = read(&path).and_then(|bytes| sheet(&bytes, false)) {
                sheets.push(imported);
            }
        }
        Ok(Self {
            files: Arc::new(Files { folder, bundled }),
            sheets,
        })
    }

    pub fn sheet(&self, fingerprint: &Hex) -> Option<&Sheet> {
        self.sheets
            .iter()
            .find(|sheet| sheet.fingerprint == *fingerprint)
    }

    pub fn sheets(&self, registry: &Registry) -> Vec<Sheet> {
        self.sheets
            .iter()
            .map(|sheet| Sheet {
                blocked: registry
                    .block(&sheet.fingerprint.0)
                    .map(|block| match block {
                        Block::Recalled { reason } | Block::Incompatible { reason, .. } => {
                            reason.to_owned()
                        }
                    }),
                ..sheet.clone()
            })
            .collect()
    }

    pub fn import(&mut self, file: &Path) -> Result<(), Trouble> {
        let bytes = read(file)?;
        let sheet = sheet(&bytes, false)?;
        if self.sheet(&sheet.fingerprint).is_none() {
            let path = self.files.path(&sheet.fingerprint);
            let draft = path.with_extension("draft");
            fs::write(&draft, &bytes)
                .and_then(|()| fs::rename(&draft, &path))
                .map_err(|_| Trouble::Storage)?;
            self.sheets.push(sheet);
        }
        Ok(())
    }

    pub fn discard(&mut self, fingerprint: &Hex) -> Result<(), Trouble> {
        let sheet = self.sheet(fingerprint).ok_or(Trouble::File)?;
        if sheet.bundled {
            return Err(Trouble::File);
        }
        fs::remove_file(self.files.path(fingerprint)).map_err(|_| Trouble::Storage)?;
        self.sheets
            .retain(|sheet| sheet.fingerprint != *fingerprint);
        Ok(())
    }
}

impl Sheet {
    pub fn of(package: &Package<'_>) -> Self {
        let manifest = package.manifest();
        Self {
            id: manifest.id.clone(),
            title: manifest.title.clone(),
            author: manifest.author.clone(),
            author_key: Hex(package.author_key()),
            version: manifest.version,
            changes: manifest.changes.clone(),
            minimum_age: manifest.minimum_age,
            language: manifest.language.clone(),
            reading_required: manifest.reading_required,
            hardware: manifest.hardware.clone(),
            report_url: manifest.report_url.clone(),
            fingerprint: Hex(package.fingerprint()),
            size: package.bytes().len() as u32,
            computes: manifest.computes(),
            motion: manifest.capabilities.head_motion == Motion::Required,
            bundled: false,
            blocked: None,
        }
    }

    pub fn obstacle(&self, registry: &Registry, status: &Status) -> Option<Trouble> {
        if let Err(trouble) = unblocked(registry.block(&self.fingerprint.0)) {
            return Some(trouble);
        }
        let installed = status.game(&self.id);
        let limits = status.limits;
        let checks = [
            (self.computes && !limits.computes, Trouble::Contract),
            (self.motion && !limits.motion, Trouble::Capability),
            (self.size > limits.file, Trouble::Size),
            (self.size > limits.free, Trouble::Space),
            (
                installed.is_some_and(|game| game.author_key != self.author_key),
                Trouble::Author,
            ),
            (
                installed
                    .is_some_and(|game| game.blocked.is_none() && self.version <= game.version),
                Trouble::Version,
            ),
        ];
        checks
            .into_iter()
            .find_map(|(fails, trouble)| fails.then_some(trouble))
    }
}
