/// Un échec de la vérification d'une liste d'empreintes. L'audit, lui, n'échoue pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GuardError {
    /// Le fichier n'a pas pu être lu.
    #[error("liste d'empreintes illisible ({0})")]
    Read(std::io::ErrorKind),
    /// Une ligne n'est pas `SHA-1:nombre`.
    #[error("ligne {0} : ce n'est pas une empreinte SHA-1 au format « Have I Been Pwned »")]
    InvalidLine(u64),
    /// Le fichier dépasse la taille acceptée.
    #[error("liste d'empreintes trop grande")]
    TooLarge,
    /// Le fichier ne contient aucune empreinte.
    #[error("liste d'empreintes vide")]
    Empty,
}

/// Le résultat des opérations de cette crate qui peuvent échouer.
pub type Result<T> = core::result::Result<T, GuardError>;
