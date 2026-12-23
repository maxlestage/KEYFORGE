use keyforge_crypto::CryptoError;

/// Une synchronisation impossible. Un seul élément illisible n'en est pas une : il est ignoré et
/// signalé ([`crate::Ignored`]). Ne contient jamais de secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    /// La clé de synchronisation n'a pas la bonne taille.
    #[error("clé de synchronisation invalide")]
    InvalidKey,
    /// Le trousseau contient plus d'éléments qu'aucun coffre n'en produit.
    #[error("trop d'éléments à synchroniser")]
    TooManyElements,
    /// L'état local de la synchronisation est abîmé.
    #[error("état de la synchronisation illisible")]
    State,
    /// L'état local vient d'une version plus récente de KeyForge.
    #[error("état de la synchronisation d'une version plus récente")]
    NewerState,
    /// Un enregistrement n'a pas pu être encodé ou scellé.
    #[error("enregistrement impossible à préparer pour la synchronisation")]
    Encoding,
}

/// Le résultat des opérations de synchronisation.
pub type Result<T> = core::result::Result<T, SyncError>;

impl From<CryptoError> for SyncError {
    fn from(error: CryptoError) -> Self {
        match error {
            CryptoError::InvalidKey => SyncError::InvalidKey,
            _ => SyncError::Encoding,
        }
    }
}
