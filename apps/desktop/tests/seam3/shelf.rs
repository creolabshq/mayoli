use std::sync::Arc;

use ed25519_dalek::SigningKey;
use mayoli_desktop::library::{GAME, Library, RECALLS, Recalls};
use mayoli_modules::{Package, pack, sign_notices};
use serde_json::{Value, json};
use tempfile::TempDir;

pub const QUIZ: &str = "bebes-animaux";

pub struct Home {
    pub library: Arc<Library>,
    pub folder: TempDir,
}

impl Home {
    pub fn new(recalls: Recalls) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let library = Library::open(folder.path().to_owned(), recalls).unwrap();
        Self {
            library: Arc::new(library),
            folder,
        }
    }

    pub fn updated(self, recalls: Recalls) -> Self {
        let library = Library::open(self.folder.path().to_owned(), recalls).unwrap();
        Self {
            library: Arc::new(library),
            folder: self.folder,
        }
    }
}

impl Default for Home {
    fn default() -> Self {
        Self::new(RECALLS)
    }
}

pub fn game(id: &str, version: u32, key: u8) -> Vec<u8> {
    let original = Package::verify(GAME).unwrap();
    let mut sheet: Value = serde_json::from_slice(original.manifest_json()).unwrap();
    sheet["id"] = json!(id);
    sheet["version"] = json!(version);
    sheet["title"] = json!(format!("Le jeu des élèves {id}"));
    sheet["report_url"] = json!("https://example.org/signaler");
    pack(
        &SigningKey::from_bytes(&[key; 32]),
        &sheet.to_string(),
        |part| Ok(original.part(part).unwrap().to_vec()),
    )
    .unwrap()
}

pub fn recalls(revision: u32, recalled: Option<&[u8]>) -> Recalls {
    let key = SigningKey::from_bytes(&[9; 32]);
    let recalled = recalled.map(|file| {
        let fingerprint = Package::verify(file).unwrap().fingerprint();
        let fingerprint: String = fingerprint.iter().map(|b| format!("{b:02x}")).collect();
        json!({ "fingerprint": fingerprint, "reason": "Une réplique est fausse" })
    });
    let list = json!({
        "revision": revision,
        "recalls": recalled.into_iter().collect::<Vec<_>>(),
        "incompatibilities": [],
    });
    Recalls {
        key: key.verifying_key().to_bytes(),
        list: sign_notices(&key, &list.to_string()).unwrap().leak(),
    }
}
