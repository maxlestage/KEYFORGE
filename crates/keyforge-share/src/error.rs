use brocolis_proto::Erreur;
use keyforge_crypto::CryptoError;
use keyforge_domain::{DomainError, Id};

/// Un partage impossible. Ne contient jamais de secret, de nom ni de texte reçu.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShareError {
    /// Le texte collé ne contient pas de message v4.
    #[error("aucun message Brocolis v4 dans ce texte")]
    NoMessage,
    /// Le texte collé contient un message d'un format que KeyForge ne lit plus (v1 à v3).
    #[error(
        "message d'un ancien format Brocolis : demander à l'expéditeur de le renvoyer depuis une app à jour"
    )]
    OlderFormat,
    /// Le texte collé contient un message d'un format que KeyForge ne connaît pas encore (v5 et suivants).
    #[error("message d'un format Brocolis plus récent : mettre l'application à jour")]
    NewerFormat,
    /// L'encodage du message est abîmé.
    #[error("message abîmé ou incomplet")]
    Malformed,
    /// Le contenu ne tient pas dans un message.
    #[error("contenu trop grand pour un message : l'envoyer comme fichier")]
    TooLarge,
    /// Il n'y a rien à envoyer.
    #[error("message vide")]
    Empty,
    /// Le texte à envoyer se lirait comme une enveloppe KeyForge.
    #[error("ce texte imite un contenu KeyForge : le partager comme entrée")]
    ReservedText,
    /// Aucune clé, aucune session n'ouvre ce message.
    #[error("message destiné à quelqu'un d'autre, à une clé expirée ou à une conversation effacée")]
    NotForMe,
    /// Le message a été modifié en route.
    #[error("message altéré")]
    Altered,
    /// Le message a déjà été lu, ou vient de cet appareil.
    #[error("message déjà lu, ou envoyé par vous : rejeu refusé")]
    Replay,
    /// Trop de messages précédents manquent.
    #[error("trop de messages précédents manquent dans cette conversation")]
    TooManySkipped,
    /// La session ne peut plus chiffrer.
    #[error("conversation épuisée : en recommencer une")]
    Exhausted,
    /// Le message porte autre chose qu'un contenu lisible ici (chaîne de groupe).
    #[error("contenu non pris en charge")]
    UnsupportedContent,
    /// Le contenu vient d'une version plus récente de KeyForge.
    #[error("contenu d'une version plus récente de KeyForge : mettre l'application à jour")]
    NewerVersion,
    /// L'enveloppe KeyForge est invalide.
    #[error("contenu KeyForge invalide")]
    InvalidContent,
    /// Une entrée qui n'a de sens que sur cet appareil.
    #[error("cette entrée renvoie à une donnée locale : partager le fichier ou la clé publique")]
    NotShareable,
    /// Le paquet de clés est illisible ou mal signé.
    #[error("paquet de clés invalide")]
    InvalidBundle,
    /// Le paquet ne propose pas ML-KEM.
    #[error("ce paquet de clés n'est pas post-quantique")]
    NotPostQuantum,
    /// Ce paquet appartient déjà à un contact.
    #[error("ce paquet de clés est déjà celui d'un contact")]
    KnownContact(Id),
    /// Le nouveau paquet porte une autre identité que l'ancien.
    #[error("l'identité de ce contact a changé : la vérifier avant de l'accepter")]
    IdentityChanged,
    /// L'empreinte comparée n'est pas celle du contact.
    #[error("les empreintes ne correspondent pas")]
    FingerprintMismatch,
    /// Le contact est révoqué.
    #[error("contact révoqué")]
    ContactRevoked(Id),
    /// La clé de l'appareil ou une session enregistrée est illisible.
    #[error("état de partage illisible")]
    State,
    /// Le fichier chiffré ne correspond pas au message.
    #[error("le fichier ne correspond pas au message, ou il est altéré")]
    FileMismatch,
    /// Une lecture ou une écriture a échoué.
    #[error("lecture ou écriture impossible")]
    Io(std::io::ErrorKind),
    /// Une règle métier n'est pas respectée.
    #[error(transparent)]
    Domain(#[from] DomainError),
}

/// Le résultat des opérations de partage.
pub type Result<T> = core::result::Result<T, ShareError>;

impl From<Erreur> for ShareError {
    fn from(error: Erreur) -> Self {
        match error {
            Erreur::JetonAbsent => ShareError::NoMessage,
            Erreur::TropGrand => ShareError::TooLarge,
            Erreur::Dechiffrement => ShareError::Altered,
            Erreur::PqIndisponible => ShareError::NotPostQuantum,
            Erreur::CleInconnue | Erreur::SessionInconnue | Erreur::NouvelleSession => ShareError::NotForMe,
            Erreur::Rejoue => ShareError::Replay,
            Erreur::TropDeClesSautees => ShareError::TooManySkipped,
            Erreur::Epuise => ShareError::Exhausted,
            Erreur::Etat => ShareError::State,
            _ => ShareError::Malformed,
        }
    }
}

/// Seuls les fichiers passent par `keyforge-crypto` : un échec y veut toujours dire que le
/// fichier n'est pas celui du message.
impl From<CryptoError> for ShareError {
    fn from(error: CryptoError) -> Self {
        match error {
            CryptoError::TooLarge => ShareError::TooLarge,
            _ => ShareError::FileMismatch,
        }
    }
}

impl From<std::io::Error> for ShareError {
    fn from(error: std::io::Error) -> Self {
        ShareError::Io(error.kind())
    }
}
