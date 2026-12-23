//! La seule erreur que Swift reçoit.

use keyforge_core::CoreError;
pub(crate) use keyforge_core::ErrorCode;

/// Ce que l'app peut faire d'un échec. Le sens d'un code ne change pas.
#[uniffi::remote(Enum)]
pub enum ErrorCode {
    /// Aucune session ouverte : s'authentifier.
    Locked,
    /// La base a cessé de répondre : verrouiller et rouvrir.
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
    /// Un fichier ou un message abîmé ou modifié ; le coffre, lui, n'est pas en cause.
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
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum KeyForgeError {
    /// Le seul cas ; en Swift, lire `error.code` et `error.message`.
    #[error("{message}")]
    Core {
        /// Ce que l'app peut en faire.
        code: ErrorCode,
        /// Une phrase en français, à montrer telle quelle.
        message: String,
    },
}

/// Un échec rendu comme une valeur, quand le reste de l'opération a réussi.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Failure {
    /// Ce que l'app peut en faire.
    pub code: ErrorCode,
    /// Une phrase en français, à montrer telle quelle.
    pub message: String,
}

/// Le résultat des appels du pont.
pub type Result<T> = core::result::Result<T, KeyForgeError>;

impl From<CoreError> for KeyForgeError {
    fn from(CoreError { code, message }: CoreError) -> Self {
        KeyForgeError::Core { code, message }
    }
}

impl From<CoreError> for Failure {
    fn from(CoreError { code, message }: CoreError) -> Self {
        Failure { code, message }
    }
}
