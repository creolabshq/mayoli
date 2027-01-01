use std::sync::Arc;
use std::sync::mpsc::channel;

use mayoli_host::link::StaticSecret;
use mayoli_setup::adult::Platform;
use mayoli_setup::{HostTrouble, Trouble};
use rune::AppHandle;

use crate::app::Mayoli;
use crate::library::Library;

pub(crate) struct Desk {
    pub app: AppHandle<Mayoli>,
    pub library: Arc<Library>,
    pub secret: StaticSecret,
}

impl Platform for Desk {
    fn identity(&self) -> Option<StaticSecret> {
        Some(self.secret.clone())
    }

    fn load(&self) -> Result<Option<Vec<u8>>, Trouble> {
        self.library.robots().map_err(|_| Trouble::Storage)
    }

    fn save(&self, robots: &[u8]) -> Result<(), Trouble> {
        self.library
            .keep_robots(robots)
            .map_err(|_| Trouble::Storage)
    }

    fn authenticate(&self, _: &str) -> bool {
        let (approve, approved) = channel();
        self.app.update(|s, _| s.approve(approve));
        approved.recv().is_ok()
    }

    fn join_wifi(&self, _: &str, _: &str) -> bool {
        false
    }

    fn leave_wifi(&self) {}

    fn changed(&self, state: &str) {
        if let Ok(state) = serde_json::from_str(state) {
            self.app.update(move |s, _| s.robot_heard(state));
        }
    }
}

pub(crate) fn sentence(trouble: Trouble) -> &'static str {
    match trouble {
        Trouble::Unreachable => {
            "Mayoli ne répond pas. Vérifiez qu’il est allumé et sur le même réseau."
        }
        Trouble::Consent => "Ces réglages sont réservés à un adulte.",
        Trouble::File => "Ce fichier n’est plus lisible sur cet ordinateur.",
        Trouble::Storage => "L’enregistrement a échoué. Réessayez.",
        Trouble::Gesture => "Faites d’abord le geste d’association pour obtenir un nouveau code.",
        Trouble::Code => "Ce code est faux ou périmé.",
        Trouble::Refused => "La demande est refusée ou le code est périmé.",
        Trouble::Full => "Quatre appareils règlent déjà Mayoli. Retirez-en un d’abord.",
        Trouble::Access => "Mayoli n’autorise pas cet ordinateur.",
        Trouble::Outdated => "Les accès ont changé entre-temps. Vérifiez-les, puis recommencez.",
        Trouble::Playing => "Une partie est en cours.",
        Trouble::Wifi => {
            "Mayoli n’a pas pu rejoindre ce Wi-Fi. Vérifiez son nom et son mot de passe."
        }
        Trouble::Changed => "Mayoli a changé depuis cette demande. Vérifiez, puis réessayez.",
        Trouble::Damaged => "Ce fichier est abîmé ou n’est pas un jeu Mayoli signé.",
        Trouble::Contract => "Ce jeu demande une version plus récente de Mayoli.",
        Trouble::Author => "L’auteur diffère de celui du jeu installé.",
        Trouble::Version => "Mayoli a déjà cette version ou une plus récente.",
        Trouble::Capability => "Il manque à Mayoli du matériel pour ce jeu.",
        Trouble::Size => "Ce fichier est trop lourd.",
        Trouble::Space => "Mayoli n’a plus assez de place. Retirez un jeu.",
        Trouble::Recalled => "Mayoli a rappelé ce jeu.",
        Trouble::Incompatible => "Ce jeu est incompatible avec le robot.",
        Trouble::Settings => "Ces réglages ne vont pas ensemble.",
        Trouble::Launch => "Le jeu n’a pas pu démarrer. Les jeux installés n’ont pas changé.",
        Trouble::Planned => "Annulez d’abord l’installation prévue.",
        Trouble::Host => "Aucun hôte relié. L’essai demande un hôte qui répond.",
        Trouble::Models => "Un modèle est absent, incomplet ou différent de l’original.",
        Trouble::Download => "Le téléchargement a échoué. Vérifiez la connexion et réessayez.",
        Trouble::Processor => "Cet ordinateur ne peut pas comprendre la voix.",
    }
}

pub(crate) fn host_sentence(trouble: HostTrouble) -> &'static str {
    match trouble {
        HostTrouble::Busy => "Hôte déjà occupé.",
        HostTrouble::Memory => {
            "Mémoire insuffisante sur l’hôte. Libérez de la mémoire et réessayez."
        }
        HostTrouble::Models => "L’hôte n’a pas pu lancer la voix et l’IA. Vérifiez ses modèles.",
        HostTrouble::Game => "L’hôte n’a pas le fichier de ce jeu. Importez-le sur cet ordinateur.",
        HostTrouble::Silent => "L’hôte n’a pas répondu à temps.",
    }
}
