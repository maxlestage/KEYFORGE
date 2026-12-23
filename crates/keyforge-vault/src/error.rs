use keyforge_crypto::CryptoError;
use keyforge_domain::{DomainError, Id};
use keyforge_storage::StorageError;

/// Ce qui ne correspond pas dans une base dont les clés sont pourtant bonnes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IntegrityFault {
    /// Le manifeste est absent ou ne s'ouvre pas.
    #[error("manifeste absent ou altéré")]
    Manifest,
    /// Une clé de données a été retirée, ajoutée ou remplacée.
    #[error("clés de données altérées")]
    Keys,
    /// Des enregistrements ont été retirés, ajoutés ou remplacés.
    #[error("enregistrements manquants, ajoutés ou remplacés")]
    Records,
    /// Cet enregistrement ne s'ouvre pas ou ne se relit pas.
    #[error("enregistrement {0} illisible")]
    Record(Id),
    /// Cet enregistrement dépend d'un autre, qui manque.
    #[error("enregistrement {0} orphelin")]
    Orphan(Id),
    /// Le fichier a changé pendant que le coffre était ouvert.
    #[error("la base a été modifiée en dehors de KeyForge")]
    Changed,
}

/// Un échec du coffre. Ne contient jamais de titre, de nom ni de secret.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// La base.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// Le chiffrement.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    /// Un enregistrement qui ne respecte pas les règles métier.
    #[error(transparent)]
    Domain(#[from] DomainError),
    /// La base contient déjà un coffre.
    #[error("cette base contient déjà un coffre")]
    AlreadyInitialized,
    /// La base est valide mais aucun coffre n'y a été créé.
    #[error("cette base ne contient aucun coffre")]
    NotInitialized,
    /// La clé maîtresse du coffre n'est pas celle de cette base (ou sa clé enveloppée est
    /// altérée : indiscernable).
    #[error("clé maîtresse du coffre incorrecte")]
    WrongMasterKey,
    /// La clé maîtresse des identités n'est pas celle de cette base.
    #[error("clé maîtresse des identités incorrecte")]
    WrongIdentityKey,
    /// La base a été altérée.
    #[error("intégrité du coffre compromise : {0}")]
    Integrity(IntegrityFault),
    /// La base, par ailleurs intacte, est plus ancienne que la dernière connue.
    #[error("le coffre est plus ancien que prévu (état {found}, dernier connu {expected})")]
    Rollback {
        /// La génération lue.
        found: u64,
        /// Celle que l'appelant avait retenue.
        expected: u64,
    },
    /// Un enregistrement écrit par une version plus récente. Il est laissé tel quel.
    #[error("enregistrement d'une version plus récente de KeyForge")]
    UnsupportedRecord,
    /// L'enregistrement demandé n'existe pas.
    #[error("enregistrement introuvable")]
    NotFound,
    /// Le coffre désigné n'existe pas.
    #[error("coffre introuvable")]
    VaultNotFound,
    /// Le dernier coffre ne peut pas être supprimé.
    #[error("impossible de supprimer le dernier coffre")]
    LastVault,
    /// L'identifiant désigne déjà un enregistrement d'un autre type.
    #[error("identifiant déjà utilisé par un autre type d'enregistrement")]
    KindConflict,
    /// Une version passée qui n'est pas dans le même coffre que son entrée.
    #[error("version incohérente avec son entrée")]
    RevisionMismatch,
    /// Une entrée ou une de ses versions cite encore ce fichier.
    #[error("fichier encore utilisé par une entrée")]
    FileInUse,
    /// L'enregistrement est trop grand pour la base.
    #[error("enregistrement trop grand")]
    TooLarge,
    /// L'enregistrement ne se relit pas tel qu'il a été donné : il n'a pas été écrit.
    #[error("enregistrement impossible à encoder fidèlement")]
    Encoding,
    /// Le compteur de générations est épuisé.
    #[error("compteur de générations épuisé")]
    GenerationExhausted,
}

/// Le résultat des opérations du coffre.
pub type Result<T> = core::result::Result<T, VaultError>;

impl From<IntegrityFault> for VaultError {
    fn from(fault: IntegrityFault) -> Self {
        VaultError::Integrity(fault)
    }
}
