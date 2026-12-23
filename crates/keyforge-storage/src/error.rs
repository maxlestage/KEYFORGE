use std::io;

/// Un échec de la base locale. Ne contient ni chemin, ni clé, ni valeur.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// Aucun fichier à cet endroit.
    #[error("base introuvable")]
    NotFound,
    /// Un fichier existe déjà : il n'est jamais écrasé.
    #[error("une base existe déjà à cet endroit")]
    AlreadyExists,
    /// Le fichier est vide ou n'est pas une base KeyForge.
    #[error("ce fichier n'est pas une base KeyForge")]
    NotADatabase,
    /// Le fichier est abîmé.
    #[error("base endommagée")]
    Corrupted,
    /// La base vient d'une version plus récente : elle est laissée telle quelle.
    #[error("base d'une version plus récente de KeyForge (schéma {found})")]
    NewerSchema {
        /// Le schéma lu.
        found: u32,
    },
    /// La base est déjà ouverte, ici ou dans un autre processus.
    #[error("base déjà ouverte")]
    AlreadyOpen,
    /// Plus de place sur l'appareil.
    #[error("espace insuffisant sur l'appareil")]
    Full,
    /// Une autre erreur du système de fichiers.
    #[error("erreur de lecture ou d'écriture : {0}")]
    Io(#[source] io::Error),
    /// Une clé vide, trop longue ou de la mauvaise taille.
    #[error("clé d'enregistrement invalide")]
    InvalidKey,
    /// Une valeur dépasse [`crate::MAX_VALUE`].
    #[error("enregistrement trop grand")]
    TooLarge,
    /// La transaction a été annulée parce qu'une de ses opérations avait échoué.
    #[error("transaction annulée")]
    Aborted,
    /// Un échec antérieur a laissé la base dans un état inconnu : la fermer et la rouvrir.
    #[error("base à rouvrir après une erreur")]
    NeedsReopen,
}

/// Le résultat des opérations de la base.
pub type Result<T> = core::result::Result<T, StorageError>;

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => StorageError::NotFound,
            io::ErrorKind::AlreadyExists => StorageError::AlreadyExists,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => StorageError::Full,
            // redb signale ainsi un fichier dont la signature n'est pas la sienne.
            io::ErrorKind::InvalidData => StorageError::NotADatabase,
            // Le fichier finit avant ce que son en-tête annonce.
            io::ErrorKind::UnexpectedEof => StorageError::Corrupted,
            _ => StorageError::Io(error),
        }
    }
}

// Les messages de redb sont abandonnés : ils décrivent sa structure interne, pas ce que
// l'utilisateur peut faire.
impl From<redb::StorageError> for StorageError {
    fn from(error: redb::StorageError) -> Self {
        match error {
            redb::StorageError::Io(error) => error.into(),
            redb::StorageError::ValueTooLarge(_) => StorageError::TooLarge,
            redb::StorageError::Corrupted(_) => StorageError::Corrupted,
            redb::StorageError::Backend(error) => StorageError::Io(io::Error::other(error)),
            redb::StorageError::Unsupported => StorageError::Io(io::ErrorKind::Unsupported.into()),
            // Un échec précédent, un verrou empoisonné : l'état en mémoire n'est plus sûr.
            _ => StorageError::NeedsReopen,
        }
    }
}

impl From<redb::DatabaseError> for StorageError {
    fn from(error: redb::DatabaseError) -> Self {
        match error {
            redb::DatabaseError::Storage(error) => error.into(),
            redb::DatabaseError::DatabaseAlreadyOpen
            | redb::DatabaseError::LockProtocolMismatch
            | redb::DatabaseError::TransactionInProgress => StorageError::AlreadyOpen,
            // Un ancien format de fichier redb : KeyForge n'en a jamais écrit.
            redb::DatabaseError::UpgradeRequired(_) => StorageError::NotADatabase,
            _ => StorageError::Corrupted,
        }
    }
}

impl From<redb::TransactionError> for StorageError {
    fn from(error: redb::TransactionError) -> Self {
        match error {
            redb::TransactionError::Storage(error) => error.into(),
            _ => StorageError::AlreadyOpen,
        }
    }
}

impl From<redb::TableError> for StorageError {
    fn from(error: redb::TableError) -> Self {
        match error {
            redb::TableError::Storage(error) => error.into(),
            // Table absente ou d'un autre type : ce fichier n'a pas été écrit par KeyForge.
            _ => StorageError::Corrupted,
        }
    }
}

impl From<redb::CommitError> for StorageError {
    fn from(error: redb::CommitError) -> Self {
        match error {
            redb::CommitError::Storage(error) => error.into(),
            _ => StorageError::Aborted,
        }
    }
}

impl From<redb::CompactionError> for StorageError {
    fn from(error: redb::CompactionError) -> Self {
        match error {
            redb::CompactionError::Storage(error) => error.into(),
            _ => StorageError::AlreadyOpen,
        }
    }
}
