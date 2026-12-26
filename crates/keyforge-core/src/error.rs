//! Une seule erreur pour l'app : un code stable, qu'elle traduit en action, et une phrase.

use core::fmt;
use keyforge_audit::AuditError;
use keyforge_auth::AuthError;
use keyforge_crypto::CryptoError;
use keyforge_developer::DeveloperError;
use keyforge_domain::DomainError;
use keyforge_files::FilesError;
use keyforge_formats::FormatError;
use keyforge_generator::GeneratorError;
use keyforge_guard::GuardError;
use keyforge_identity::IdentityError;
use keyforge_privacy::PrivacyError;
use keyforge_recovery::RecoveryError;
use keyforge_share::ShareError;
use keyforge_storage::StorageError;
use keyforge_sync::SyncError;
use keyforge_vault::VaultError;
use std::io;

/// Ce que l'app peut faire d'un échec. Stable : le sens d'un code ne change pas, et l'app
/// n'interprète jamais le message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Aucune session ouverte : s'authentifier.
    Locked,
    /// La base a cessé de répondre et n'a pas pu être rouverte : fermer la session et rouvrir.
    NeedsReopen,
    /// Le fichier de la base a disparu. Rien n'a été recréé.
    Missing,
    /// La création de la base n'est pas allée à son terme : rappeler `create` avec les mêmes clés.
    NotCreated,
    /// La base est déjà ouverte, ici ou dans un autre processus.
    AlreadyOpen,
    /// La clé (pas la phrase) n'est pas la bonne.
    WrongKey,
    /// La base est altérée. Rien n'a été effacé ; restaurer une sauvegarde.
    Corrupted,
    /// La base est plus ancienne que la dernière connue : demander avant de l'accepter.
    Rollback,
    /// Des données d'une version plus récente : mettre l'app à jour.
    NewerVersion,
    /// L'élément demandé n'existe pas, ou plus.
    NotFound,
    /// L'élément existe déjà.
    AlreadyExists,
    /// Une valeur saisie est refusée : le message dit laquelle.
    Invalid,
    /// L'opération n'est pas possible dans l'état actuel : le message dit pourquoi.
    Refused,
    /// Plus de place sur l'appareil.
    StorageFull,
    /// Trop de données.
    TooLarge,
    /// Une autre erreur de lecture ou d'écriture.
    Io,
    /// Un fichier (document, sauvegarde, import) ou un message abîmé ou modifié ; le coffre, lui,
    /// n'est pas en cause.
    Damaged,
    /// Un format ou un algorithme que KeyForge ne lit pas.
    Unsupported,
    /// La phrase secrète n'est pas la bonne.
    WrongPassphrase,
    /// Il faut une phrase secrète.
    PassphraseRequired,
    /// La phrase choisie est trop faible.
    WeakPassphrase,
    /// Une identité, un contact ou un code qui ne doit plus servir : révoqué, expiré, utilisé.
    NotUsable,
    /// Un message déjà lu.
    Replay,
    /// Un message destiné à quelqu'un d'autre, ou à une clé qui n'existe plus.
    NotForMe,
    /// L'empreinte n'est pas celle attendue : peut-être une usurpation.
    FingerprintMismatch,
    /// L'opération a été arrêtée à la demande de l'utilisateur. Rien n'a changé.
    Cancelled,
    /// Un défaut de KeyForge.
    Internal,
}

/// Un échec du cœur. Ne contient ni secret, ni titre, ni nom, ni chemin.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct CoreError {
    /// Ce que l'app peut en faire.
    pub code: ErrorCode,
    /// Une phrase en français, à montrer telle quelle.
    pub message: String,
}

/// Le résultat des opérations du cœur.
pub type Result<T> = core::result::Result<T, CoreError>;

const IO: &str = "lecture ou écriture impossible sur l'appareil";

impl CoreError {
    /// Une erreur du cœur lui-même. `message` ne doit contenir aucune donnée de l'utilisateur.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        CoreError { code, message: message.into() }
    }

    /// La session est fermée : l'erreur que le pont rend après un verrouillage.
    pub fn locked() -> Self {
        Self::new(ErrorCode::Locked, "KeyForge est verrouillé")
    }

    pub(crate) fn not_found() -> Self {
        Self::new(ErrorCode::NotFound, "élément introuvable")
    }

    pub(crate) fn invalid(message: &str) -> Self {
        Self::new(ErrorCode::Invalid, message)
    }

    pub(crate) fn needs_reopen() -> Self {
        Self::new(ErrorCode::NeedsReopen, "la base a cessé de répondre : verrouiller puis rouvrir KeyForge")
    }

    fn of(code: ErrorCode, error: impl fmt::Display) -> Self {
        Self::new(code, error.to_string())
    }
}

/// La nature d'une erreur du système, et une phrase sans détail technique.
fn io_error(kind: io::ErrorKind) -> CoreError {
    match kind {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => StorageError::Full.into(),
        io::ErrorKind::NotFound => CoreError::new(ErrorCode::NotFound, "fichier introuvable"),
        _ => CoreError::new(ErrorCode::Io, IO),
    }
}

impl From<io::Error> for CoreError {
    fn from(error: io::Error) -> Self {
        io_error(error.kind())
    }
}

impl From<StorageError> for CoreError {
    fn from(error: StorageError) -> Self {
        let code = match &error {
            StorageError::NotFound => ErrorCode::Missing,
            StorageError::AlreadyExists => ErrorCode::AlreadyExists,
            StorageError::NotADatabase | StorageError::Corrupted => ErrorCode::Corrupted,
            StorageError::NewerSchema { .. } => ErrorCode::NewerVersion,
            StorageError::AlreadyOpen => ErrorCode::AlreadyOpen,
            StorageError::Full => ErrorCode::StorageFull,
            StorageError::Io(_) => return CoreError::new(ErrorCode::Io, IO),
            StorageError::InvalidKey => ErrorCode::Internal,
            StorageError::TooLarge => ErrorCode::TooLarge,
            StorageError::Aborted | StorageError::NeedsReopen => return CoreError::needs_reopen(),
        };
        CoreError::of(code, error)
    }
}

impl From<VaultError> for CoreError {
    fn from(error: VaultError) -> Self {
        let code = match error {
            VaultError::Storage(error) => return error.into(),
            VaultError::Domain(error) => return error.into(),
            VaultError::Crypto(CryptoError::TooLarge) | VaultError::TooLarge => ErrorCode::TooLarge,
            VaultError::AlreadyInitialized => ErrorCode::AlreadyExists,
            VaultError::NotInitialized => ErrorCode::NotCreated,
            VaultError::WrongMasterKey | VaultError::WrongIdentityKey => ErrorCode::WrongKey,
            VaultError::Integrity(_) => ErrorCode::Corrupted,
            VaultError::Rollback { .. } => ErrorCode::Rollback,
            VaultError::UnsupportedRecord => ErrorCode::NewerVersion,
            VaultError::NotFound | VaultError::VaultNotFound => ErrorCode::NotFound,
            VaultError::LastVault | VaultError::FileInUse => ErrorCode::Refused,
            VaultError::KindConflict => ErrorCode::AlreadyExists,
            VaultError::Encoding => ErrorCode::Invalid,
            VaultError::Crypto(_) | VaultError::RevisionMismatch | VaultError::GenerationExhausted => {
                ErrorCode::Internal
            }
        };
        CoreError::of(code, error)
    }
}

impl From<DomainError> for CoreError {
    fn from(error: DomainError) -> Self {
        CoreError::of(ErrorCode::Invalid, error)
    }
}

impl From<CryptoError> for CoreError {
    fn from(error: CryptoError) -> Self {
        let code = match error {
            CryptoError::Decryption => ErrorCode::WrongKey,
            CryptoError::Format | CryptoError::Signature => ErrorCode::Damaged,
            CryptoError::UnsupportedVersion => ErrorCode::NewerVersion,
            CryptoError::TooLarge => ErrorCode::TooLarge,
            CryptoError::WeakPassphrase => ErrorCode::WeakPassphrase,
            CryptoError::Parameters => ErrorCode::Unsupported,
            CryptoError::InvalidKey => ErrorCode::Invalid,
            CryptoError::Replay => ErrorCode::Replay,
            CryptoError::UnknownRecipient => ErrorCode::NotForMe,
        };
        CoreError::of(code, error)
    }
}

impl From<AuthError> for CoreError {
    fn from(error: AuthError) -> Self {
        let code = match error {
            AuthError::Format | AuthError::InvalidSecret | AuthError::InvalidParameter(_) => {
                ErrorCode::Invalid
            }
            AuthError::UnsupportedAlgorithm => ErrorCode::Unsupported,
            AuthError::TooLarge => ErrorCode::TooLarge,
            AuthError::NotTimeBased | AuthError::NotCounterBased => ErrorCode::Refused,
            AuthError::CounterExhausted | AuthError::UsedRecoveryCode => ErrorCode::NotUsable,
            AuthError::Migration => ErrorCode::Damaged,
            AuthError::UnknownRecoveryCode => ErrorCode::NotFound,
        };
        CoreError::of(code, error)
    }
}

impl From<FilesError> for CoreError {
    fn from(error: FilesError) -> Self {
        let code = match error {
            FilesError::Io(kind) => return io_error(kind),
            FilesError::Invalid(error) => return error.into(),
            FilesError::Crypto(CryptoError::TooLarge) | FilesError::TooLarge => ErrorCode::TooLarge,
            FilesError::NoSpace => ErrorCode::StorageFull,
            FilesError::Missing | FilesError::Damaged | FilesError::Crypto(_) => ErrorCode::Damaged,
            FilesError::AlreadyExists => ErrorCode::AlreadyExists,
            FilesError::NotRegular => ErrorCode::Refused,
            FilesError::Cancelled => ErrorCode::Cancelled,
        };
        CoreError::of(code, error)
    }
}

impl From<FormatError> for CoreError {
    fn from(error: FormatError) -> Self {
        let code = match error {
            FormatError::Crypto(CryptoError::Decryption) => ErrorCode::WrongPassphrase,
            FormatError::Crypto(error) => return error.into(),
            FormatError::TooLarge | FormatError::TooManyRecords | FormatError::TooManyColumns => {
                ErrorCode::TooLarge
            }
            FormatError::Encoding | FormatError::Unrecognized | FormatError::Encrypted => {
                ErrorCode::Unsupported
            }
            FormatError::Malformed(_) => ErrorCode::Damaged,
            FormatError::UnsupportedVersion => ErrorCode::NewerVersion,
            FormatError::KeyRequired => ErrorCode::WrongKey,
            FormatError::PhraseRequired => ErrorCode::PassphraseRequired,
            FormatError::MissingColumn => ErrorCode::Invalid,
        };
        CoreError::of(code, error)
    }
}

impl From<IdentityError> for CoreError {
    fn from(error: IdentityError) -> Self {
        let code = match error {
            IdentityError::Domain(error) => return error.into(),
            IdentityError::Crypto(error) => return error.into(),
            IdentityError::Io(kind) => return io_error(kind),
            IdentityError::Malformed(_) | IdentityError::Signature => ErrorCode::Damaged,
            IdentityError::UnsupportedFormat(_)
            | IdentityError::UnsupportedAlgorithm(_)
            | IdentityError::KdfTooExpensive => ErrorCode::Unsupported,
            IdentityError::UnsupportedVersion => ErrorCode::NewerVersion,
            IdentityError::TooLarge => ErrorCode::TooLarge,
            IdentityError::PassphraseRequired => ErrorCode::PassphraseRequired,
            IdentityError::WrongPassphrase => ErrorCode::WrongPassphrase,
            IdentityError::EmptyPassphrase => ErrorCode::WeakPassphrase,
            IdentityError::KeyMismatch | IdentityError::InvalidInput(_) => ErrorCode::Invalid,
            IdentityError::WrongType | IdentityError::NotRenewable | IdentityError::WrongRelyingParty => {
                ErrorCode::Refused
            }
            IdentityError::NotUsable => ErrorCode::NotUsable,
        };
        CoreError::of(code, error)
    }
}

impl From<RecoveryError> for CoreError {
    fn from(error: RecoveryError) -> Self {
        let code = match &error {
            RecoveryError::Io(kind) => return io_error(*kind),
            RecoveryError::NoSpace | RecoveryError::File { reason: FilesError::NoSpace, .. } => {
                ErrorCode::StorageFull
            }
            RecoveryError::Cancelled => ErrorCode::Cancelled,
            RecoveryError::NotABackup | RecoveryError::Parameters => ErrorCode::Unsupported,
            RecoveryError::NewerVersion => ErrorCode::NewerVersion,
            RecoveryError::TooLarge(_) => ErrorCode::TooLarge,
            RecoveryError::WeakPassphrase => ErrorCode::WeakPassphrase,
            RecoveryError::WrongPassphrase => ErrorCode::WrongPassphrase,
            RecoveryError::Malformed(_)
            | RecoveryError::Damaged
            | RecoveryError::InvalidRecord { .. }
            | RecoveryError::DuplicateId(_)
            | RecoveryError::File { .. } => ErrorCode::Damaged,
        };
        CoreError::of(code, error)
    }
}

impl From<SyncError> for CoreError {
    fn from(error: SyncError) -> Self {
        let code = match error {
            SyncError::InvalidKey => ErrorCode::Invalid,
            SyncError::TooManyElements => ErrorCode::TooLarge,
            SyncError::State => ErrorCode::Corrupted,
            SyncError::NewerState => ErrorCode::NewerVersion,
            SyncError::Encoding => ErrorCode::Internal,
        };
        CoreError::of(code, error)
    }
}

impl From<ShareError> for CoreError {
    fn from(error: ShareError) -> Self {
        let code = match error {
            ShareError::Domain(error) => return error.into(),
            ShareError::Io(kind) => return io_error(kind),
            ShareError::NoMessage | ShareError::Empty | ShareError::ReservedText => ErrorCode::Invalid,
            ShareError::Malformed
            | ShareError::Altered
            | ShareError::InvalidContent
            | ShareError::InvalidBundle
            | ShareError::FileMismatch => ErrorCode::Damaged,
            ShareError::TooLarge => ErrorCode::TooLarge,
            ShareError::NotForMe => ErrorCode::NotForMe,
            ShareError::Replay => ErrorCode::Replay,
            ShareError::TooManySkipped | ShareError::Exhausted | ShareError::NotShareable => {
                ErrorCode::Refused
            }
            ShareError::UnsupportedContent | ShareError::NotPostQuantum | ShareError::OlderFormat => {
                ErrorCode::Unsupported
            }
            ShareError::NewerVersion | ShareError::NewerFormat => ErrorCode::NewerVersion,
            ShareError::KnownContact(_) => ErrorCode::AlreadyExists,
            ShareError::IdentityChanged | ShareError::FingerprintMismatch => ErrorCode::FingerprintMismatch,
            ShareError::ContactRevoked(_) => ErrorCode::NotUsable,
            ShareError::State => ErrorCode::Internal,
        };
        CoreError::of(code, error)
    }
}

impl From<DeveloperError> for CoreError {
    fn from(error: DeveloperError) -> Self {
        let code = match error {
            DeveloperError::Domain(error) => return error.into(),
            DeveloperError::Generator(error) => return error.into(),
            DeveloperError::TooLarge => ErrorCode::TooLarge,
            DeveloperError::NotUtf8 => ErrorCode::Unsupported,
            DeveloperError::UnknownEnvironment => ErrorCode::NotFound,
            DeveloperError::DuplicateEnvironment | DeveloperError::DuplicateSecret => {
                ErrorCode::AlreadyExists
            }
            DeveloperError::EnvironmentNotEmpty(_)
            | DeveloperError::NotAnApiSecret
            | DeveloperError::BrokenQuote => ErrorCode::Refused,
            DeveloperError::InvalidKey
            | DeveloperError::IncompleteOrder
            | DeveloperError::InvalidValue
            | DeveloperError::EmptyValue
            | DeveloperError::SameValue
            | DeveloperError::PastExpiry
            | DeveloperError::InvalidPeriod => ErrorCode::Invalid,
        };
        CoreError::of(code, error)
    }
}

impl From<GeneratorError> for CoreError {
    fn from(error: GeneratorError) -> Self {
        CoreError::of(ErrorCode::Invalid, error)
    }
}

impl From<PrivacyError> for CoreError {
    fn from(error: PrivacyError) -> Self {
        CoreError::of(ErrorCode::Invalid, error)
    }
}

impl From<AuditError> for CoreError {
    fn from(error: AuditError) -> Self {
        CoreError::of(ErrorCode::Invalid, error)
    }
}

impl From<GuardError> for CoreError {
    fn from(error: GuardError) -> Self {
        let code = match error {
            GuardError::Read(kind) => return io_error(kind),
            GuardError::InvalidLine(_) | GuardError::Empty => ErrorCode::Unsupported,
            GuardError::TooLarge => ErrorCode::TooLarge,
        };
        CoreError::of(code, error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_vault::IntegrityFault;

    #[test]
    fn chaque_echec_d_ouverture_a_son_code() {
        let code = |error: VaultError| CoreError::from(error).code;
        assert_eq!(code(StorageError::NotFound.into()), ErrorCode::Missing);
        assert_eq!(code(StorageError::NewerSchema { found: 9 }.into()), ErrorCode::NewerVersion);
        assert_eq!(code(VaultError::UnsupportedRecord), ErrorCode::NewerVersion);
        assert_eq!(code(VaultError::WrongMasterKey), ErrorCode::WrongKey);
        assert_eq!(code(VaultError::WrongIdentityKey), ErrorCode::WrongKey);
        assert_eq!(code(IntegrityFault::Records.into()), ErrorCode::Corrupted);
        assert_eq!(code(VaultError::Rollback { found: 1, expected: 2 }), ErrorCode::Rollback);
        assert_eq!(code(VaultError::NotInitialized), ErrorCode::NotCreated);
    }

    #[test]
    fn une_mauvaise_phrase_n_est_pas_une_mauvaise_cle() {
        let decryption = CryptoError::Decryption;
        assert_eq!(CoreError::from(decryption).code, ErrorCode::WrongKey);
        assert_eq!(CoreError::from(FormatError::Crypto(decryption)).code, ErrorCode::WrongPassphrase);
        assert_eq!(CoreError::from(RecoveryError::WrongPassphrase).code, ErrorCode::WrongPassphrase);
    }

    /// Le message d'une erreur du système peut contenir un chemin : seule sa nature est gardée.
    #[test]
    fn aucun_detail_du_systeme() {
        let error = CoreError::from(io::Error::other("/var/mobile/secret.txt"));
        assert_eq!(error, CoreError::new(ErrorCode::Io, IO));
        let error = CoreError::from(StorageError::Io(io::Error::other("/var/mobile/secret.txt")));
        assert_eq!(error, CoreError::new(ErrorCode::Io, IO));
        assert_eq!(CoreError::from(io::Error::from(io::ErrorKind::StorageFull)).code, ErrorCode::StorageFull);
    }
}
