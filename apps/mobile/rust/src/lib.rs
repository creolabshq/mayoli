use std::fmt;
use std::path::Path;
use std::sync::Arc;

use mayoli_host::{Cancel, Error, models};
use mayoli_modules::Package;
use mayoli_setup::Trouble;
use mayoli_setup::adult::{Adult, Catalog, Engines, Folders, Platform};

uniffi::setup_scaffolding!();

const QUIZ: &[u8] = include_bytes!("../../../../modules/bebes-animaux/quiz.mayoli");
const NOTICES: Option<&[u8]> = None;

#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum Failure {
    Vault,
    Command,
    Setup(Trouble),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Failure {}

impl From<Trouble> for Failure {
    fn from(trouble: Trouble) -> Self {
        Self::Setup(trouble)
    }
}

impl From<uniffi::UnexpectedUniFFICallbackError> for Failure {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Vault
    }
}

#[uniffi::export(with_foreign)]
pub trait Phone: Send + Sync {
    fn load(&self) -> Result<Option<Vec<u8>>, Failure>;
    fn save(&self, settings: Vec<u8>) -> Result<(), Failure>;
    fn authenticate(&self, reason: String) -> bool;
    fn join_wifi(&self, prefix: String, password: String) -> bool;
    fn leave_wifi(&self);
    fn changed(&self, state: String);
    fn download(&self, url: String, file: String) -> bool;
    fn stop_download(&self);
    fn free_memory(&self) -> u64;
}

struct Handset(Arc<dyn Phone>);

impl Platform for Handset {
    fn load(&self) -> Result<Option<Vec<u8>>, Trouble> {
        self.0.load().map_err(|_| Trouble::Storage)
    }

    fn save(&self, settings: &[u8]) -> Result<(), Trouble> {
        self.0.save(settings.to_vec()).map_err(|_| Trouble::Storage)
    }

    fn authenticate(&self, reason: &str) -> bool {
        self.0.authenticate(reason.to_owned())
    }

    fn join_wifi(&self, prefix: &str, password: &str) -> bool {
        self.0.join_wifi(prefix.to_owned(), password.to_owned())
    }

    fn leave_wifi(&self) {
        self.0.leave_wifi();
    }

    fn changed(&self, state: &str) {
        self.0.changed(state.to_owned());
    }

    fn download(&self, url: &str, file: &Path) -> Result<(), Trouble> {
        let file = file.to_str().ok_or(Trouble::Storage)?.to_owned();
        let downloaded = self.0.download(url.to_owned(), file);
        downloaded.then_some(()).ok_or(Trouble::Download)
    }

    fn stop_download(&self) {
        self.0.stop_download();
    }

    fn free_memory(&self) -> u64 {
        self.0.free_memory()
    }

    #[cfg(feature = "voice")]
    fn runs_engines(&self) -> bool {
        mayoli_host::embedded::supported()
    }

    #[cfg(not(feature = "voice"))]
    fn runs_engines(&self) -> bool {
        false
    }

    #[cfg(feature = "voice")]
    fn engines(&self, models: &Path, cancel: &Cancel) -> Result<Engines, Error> {
        let (speech, judge) = mayoli_host::embedded::load(models, cancel)?;
        Ok((Box::new(speech), Box::new(judge)))
    }

    #[cfg(not(feature = "voice"))]
    fn engines(&self, _: &Path, _: &Cancel) -> Result<Engines, Error> {
        Err(Error::Engine)
    }
}

#[derive(uniffi::Object)]
pub struct Mayoli(Adult);

#[uniffi::export]
impl Mayoli {
    #[uniffi::constructor]
    pub fn open(
        games: String,
        models: String,
        phone: Arc<dyn Phone>,
    ) -> Result<Arc<Self>, Failure> {
        let catalog = Catalog {
            mayoli_key: Package::verify(QUIZ).map_err(Trouble::from)?.author_key(),
            game: QUIZ,
            notices: NOTICES,
            models: &models::ALL,
        };
        let folders = Folders {
            games: games.into(),
            models: models.into(),
        };
        let adult = Adult::open(Arc::new(Handset(phone)), catalog, folders)?;
        Ok(Arc::new(Self(adult)))
    }

    pub fn send(&self, command: String) -> Result<(), Failure> {
        let command = serde_json::from_str(&command).map_err(|_| Failure::Command)?;
        Ok(self.0.send(command)?)
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), Failure> {
        Ok(self.0.set_visible(visible)?)
    }

    pub fn run_out_of_memory(&self) -> Result<(), Failure> {
        Ok(self.0.run_out_of_memory()?)
    }

    pub fn state(&self) -> String {
        self.0.state()
    }
}
