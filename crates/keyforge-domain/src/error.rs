/// Une donnée métier invalide. Ne contient jamais la valeur fautive.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// Un champ obligatoire est vide.
    #[error("champ obligatoire manquant : {0}")]
    Missing(&'static str),
    /// Un champ dépasse sa taille maximale.
    #[error("champ trop long : {0}")]
    TooLong(&'static str),
    /// Un champ a une valeur refusée.
    #[error("champ invalide : {0}")]
    Invalid(&'static str),
}

/// Le résultat des règles métier.
pub type Result<T> = core::result::Result<T, DomainError>;
