/// Un code, un lien ou un export refusé. Ne contient jamais la valeur fautive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// Ni un lien reconnu, ni un secret en base32.
    #[error("ce n'est ni un lien de validation, ni une clé en base32")]
    Format,
    /// Le secret est absent, trop court ou mal écrit.
    #[error("clé de validation absente ou invalide")]
    InvalidSecret,
    /// Un algorithme autre que SHA-1, SHA-256 ou SHA-512.
    #[error("algorithme de validation non pris en charge")]
    UnsupportedAlgorithm,
    /// Un paramètre du lien est hors des bornes acceptées.
    #[error("paramètre de validation refusé : {0}")]
    InvalidParameter(&'static str),
    /// Trop de données.
    #[error("données de validation trop grandes")]
    TooLarge,
    /// L'opération demande un code fondé sur l'heure, et celui-ci a un compteur.
    #[error("ce code dépend d'un compteur, pas de l'heure")]
    NotTimeBased,
    /// L'opération demande un code à compteur, et celui-ci dépend de l'heure.
    #[error("ce code dépend de l'heure, pas d'un compteur")]
    NotCounterBased,
    /// Le compteur est arrivé au bout.
    #[error("compteur de validation épuisé")]
    CounterExhausted,
    /// Un export de Google Authenticator illisible.
    #[error("export de Google Authenticator illisible")]
    Migration,
    /// Aucun code de secours encore valable ne correspond.
    #[error("code de secours inconnu")]
    UnknownRecoveryCode,
    /// Ce code de secours a déjà servi.
    #[error("code de secours déjà utilisé")]
    UsedRecoveryCode,
}

/// Le résultat des opérations de cette crate.
pub type Result<T> = core::result::Result<T, AuthError>;
