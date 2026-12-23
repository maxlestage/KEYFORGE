use keyforge_crypto::CryptoError;
use keyforge_domain::DomainError;

/// Un échec d'une opération sur une identité, une clé ou un certificat. Ne contient
/// jamais de secret, ni l'entrée fautive.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    /// Les données ne sont pas lisibles.
    #[error("données illisibles : {0}")]
    Malformed(&'static str),
    /// Le format est reconnu, mais KeyForge ne le lit pas.
    #[error("format non pris en charge : {0}")]
    UnsupportedFormat(&'static str),
    /// L'algorithme est reconnu, mais KeyForge ne s'en sert pas.
    #[error("algorithme non pris en charge : {0}")]
    UnsupportedAlgorithm(&'static str),
    /// Une version plus récente, ou inconnue.
    #[error("version de format non prise en charge")]
    UnsupportedVersion,
    /// Trop de données.
    #[error("données trop grandes")]
    TooLarge,
    /// La clé privée est chiffrée, et aucune phrase n'a été donnée.
    #[error("cette clé est protégée par une phrase secrète")]
    PassphraseRequired,
    /// La phrase ne déchiffre pas la clé.
    #[error("phrase secrète incorrecte, ou clé altérée")]
    WrongPassphrase,
    /// Une phrase vide ne protège rien.
    #[error("phrase secrète vide")]
    EmptyPassphrase,
    /// La dérivation demandée par le fichier prendrait trop de temps.
    #[error("dérivation de la phrase trop coûteuse")]
    KdfTooExpensive,
    /// La clé privée ne correspond pas à la partie publique.
    #[error("la clé privée ne correspond pas à la clé publique")]
    KeyMismatch,
    /// Une signature fausse, ou faite pour un autre usage.
    #[error("signature invalide")]
    Signature,
    /// L'identité n'est pas du type attendu.
    #[error("cette identité n'est pas du type attendu")]
    WrongType,
    /// L'identité est expirée, remplacée ou révoquée.
    #[error("cette identité ne doit plus servir")]
    NotUsable,
    /// Ce type d'identité ne peut pas être recréé ici (un certificat vient d'une autorité).
    #[error("cette identité ne peut pas être renouvelée automatiquement")]
    NotRenewable,
    /// Un argument est refusé.
    #[error("valeur refusée : {0}")]
    InvalidInput(&'static str),
    /// La passkey appartient à un autre site.
    #[error("cette passkey appartient à un autre site")]
    WrongRelyingParty,
    /// La lecture du fichier a échoué.
    #[error("lecture impossible : {0}")]
    Io(std::io::ErrorKind),
    /// Une règle métier n'est pas respectée.
    #[error(transparent)]
    Domain(#[from] DomainError),
    /// Un échec cryptographique.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// Le résultat des opérations de cette crate.
pub type Result<T> = core::result::Result<T, IdentityError>;

impl From<brocolis_proto::Erreur> for IdentityError {
    fn from(error: brocolis_proto::Erreur) -> Self {
        IdentityError::Crypto(error.into())
    }
}
