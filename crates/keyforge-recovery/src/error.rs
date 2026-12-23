use keyforge_crypto::CryptoError;
use keyforge_domain::{DomainError, Id};
use keyforge_files::FilesError;
use std::io;

/// Un échec de sauvegarde ou de restauration. Ne contient ni secret, ni titre, ni chemin.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecoveryError {
    /// La source, la destination ou le disque a échoué.
    #[error("lecture ou écriture impossible ({0:?})")]
    Io(io::ErrorKind),
    /// L'arrêt a été demandé.
    #[error("opération annulée")]
    Cancelled,
    /// Il ne reste plus assez de place.
    #[error("espace de stockage insuffisant")]
    NoSpace,
    /// Le fichier n'est pas une sauvegarde de KeyForge.
    #[error("ce fichier n'est pas une sauvegarde de KeyForge")]
    NotABackup,
    /// La sauvegarde vient d'une version plus récente.
    #[error("sauvegarde faite par une version plus récente de KeyForge")]
    NewerVersion,
    /// Le format n'est pas respecté.
    #[error("sauvegarde invalide : {0}")]
    Malformed(&'static str),
    /// Une partie dépasse la taille acceptée.
    #[error("sauvegarde trop volumineuse : {0}")]
    TooLarge(&'static str),
    /// La phrase choisie est trop courte.
    #[error("phrase secrète trop courte")]
    WeakPassphrase,
    /// La phrase n'ouvre pas la clé (ou l'en-tête a été modifié : indiscernable).
    #[error("phrase secrète incorrecte, ou sauvegarde endommagée")]
    WrongPassphrase,
    /// La dérivation demandée par le fichier dépasse ce qu'un téléphone peut calculer.
    #[error("paramètres de dérivation refusés")]
    Parameters,
    /// La phrase est bonne, mais la suite du fichier est tronquée ou modifiée.
    #[error("sauvegarde endommagée, tronquée ou modifiée")]
    Damaged,
    /// Un enregistrement ne respecte pas les règles métier.
    #[error("enregistrement invalide dans « {section} » ({id}) : {reason}")]
    InvalidRecord {
        /// La section.
        section: &'static str,
        /// L'enregistrement.
        id: Id,
        /// La règle enfreinte.
        reason: DomainError,
    },
    /// Deux enregistrements portent le même identifiant.
    #[error("identifiant en double ({0})")]
    DuplicateId(Id),
    /// Un fichier joint pose problème : illisible à la sauvegarde, impossible à ranger à la
    /// restauration.
    #[error("fichier {id} : {reason}")]
    File {
        /// Le fichier.
        id: Id,
        /// La raison.
        reason: FilesError,
    },
}

/// Le résultat des opérations de sauvegarde.
pub type Result<T> = core::result::Result<T, RecoveryError>;

impl From<io::Error> for RecoveryError {
    fn from(error: io::Error) -> Self {
        FilesError::from(error).into()
    }
}

/// Pour les flux de la sauvegarde elle-même ; l'échec d'un fichier joint devient
/// [`RecoveryError::File`].
impl From<FilesError> for RecoveryError {
    fn from(error: FilesError) -> Self {
        match error {
            FilesError::Io(kind) => RecoveryError::Io(kind),
            FilesError::NoSpace => RecoveryError::NoSpace,
            FilesError::Cancelled => RecoveryError::Cancelled,
            FilesError::NotRegular => RecoveryError::Io(io::ErrorKind::InvalidInput),
            FilesError::TooLarge | FilesError::Crypto(CryptoError::TooLarge) => {
                RecoveryError::TooLarge("fichier")
            }
            FilesError::Missing => RecoveryError::Io(io::ErrorKind::NotFound),
            FilesError::AlreadyExists => RecoveryError::Io(io::ErrorKind::AlreadyExists),
            _ => RecoveryError::Damaged,
        }
    }
}
