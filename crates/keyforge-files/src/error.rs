use crate::track::Stopped;
use keyforge_crypto::CryptoError;
use keyforge_domain::DomainError;
use std::io;

/// Un échec sur un fichier confidentiel. Ne contient ni nom de fichier, ni chemin, ni clé.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FilesError {
    /// Le disque, ou la source ou la destination fournie par l'appelant, a échoué.
    #[error("lecture ou écriture impossible ({0:?})")]
    Io(io::ErrorKind),
    /// Il ne reste plus assez de place.
    #[error("espace de stockage insuffisant")]
    NoSpace,
    /// Le fichier chiffré n'est pas là.
    #[error("fichier chiffré introuvable")]
    Missing,
    /// Un fichier chiffré porte déjà cet identifiant.
    #[error("un fichier chiffré porte déjà cet identifiant")]
    AlreadyExists,
    /// Un lien symbolique, un dossier ou autre chose qu'un fichier ordinaire.
    #[error("ce n'est pas un fichier ordinaire")]
    NotRegular,
    /// Le fichier dépasse la taille maximale.
    #[error("fichier trop volumineux")]
    TooLarge,
    /// Le contenu ne correspond pas à son enregistrement : tronqué, altéré ou échangé.
    #[error("fichier endommagé ou modifié")]
    Damaged,
    /// L'arrêt a été demandé ([`crate::Tracker::cancel`]).
    #[error("opération annulée")]
    Cancelled,
    /// L'enregistrement du fichier est invalide.
    #[error(transparent)]
    Invalid(#[from] DomainError),
    /// Le chiffrement ou le déchiffrement a échoué.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// Le résultat des opérations sur les fichiers.
pub type Result<T> = core::result::Result<T, FilesError>;

impl From<io::Error> for FilesError {
    // Seule la nature de l'erreur est gardée : son message pourrait contenir un chemin.
    fn from(error: io::Error) -> Self {
        if error.get_ref().is_some_and(|inner| inner.is::<Stopped>()) {
            return FilesError::Cancelled;
        }
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => FilesError::NoSpace,
            kind => FilesError::Io(kind),
        }
    }
}
