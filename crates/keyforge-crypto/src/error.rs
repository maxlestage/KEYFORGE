use brocolis_proto::Erreur;

/// Un échec cryptographique. Ne dit jamais plus que nécessaire, et ne contient jamais de
/// secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    /// Mauvaise clé, mauvaise phrase, ou données altérées : indiscernables, exprès.
    #[error("déchiffrement impossible : clé incorrecte ou données altérées")]
    Decryption,
    /// L'encodage n'est pas celui attendu.
    #[error("format de données chiffrées invalide")]
    Format,
    /// Une version plus récente, ou inconnue.
    #[error("version de format non prise en charge")]
    UnsupportedVersion,
    /// Trop de données.
    #[error("données trop grandes")]
    TooLarge,
    /// La phrase secrète est trop courte.
    #[error("phrase secrète trop courte")]
    WeakPassphrase,
    /// Des paramètres de dérivation hors des bornes acceptées.
    #[error("paramètres de dérivation refusés")]
    Parameters,
    /// Une clé publique ou privée invalide.
    #[error("clé invalide")]
    InvalidKey,
    /// Une signature fausse.
    #[error("signature invalide")]
    Signature,
    /// Un message déjà lu.
    #[error("message déjà lu : rejeu refusé")]
    Replay,
    /// Un message destiné à quelqu'un d'autre, ou à une clé qui n'existe plus.
    #[error("message d'un autre destinataire, ou clé expirée")]
    UnknownRecipient,
}

/// Le résultat des opérations cryptographiques.
pub type Result<T> = core::result::Result<T, CryptoError>;

impl From<Erreur> for CryptoError {
    fn from(error: Erreur) -> Self {
        match error {
            Erreur::PhraseTropCourte => CryptoError::WeakPassphrase,
            Erreur::Parametres => CryptoError::Parameters,
            Erreur::TropGrand => CryptoError::TooLarge,
            Erreur::Signature => CryptoError::Signature,
            Erreur::CleInvalide | Erreur::PqIndisponible => CryptoError::InvalidKey,
            Erreur::Rejoue => CryptoError::Replay,
            Erreur::CleInconnue | Erreur::SessionInconnue | Erreur::NouvelleSession => {
                CryptoError::UnknownRecipient
            }
            Erreur::Dechiffrement | Erreur::Remplissage => CryptoError::Decryption,
            _ => CryptoError::Format,
        }
    }
}
