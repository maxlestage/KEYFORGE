use keyforge_domain::DomainError;
use keyforge_generator::GeneratorError;

/// Une opération refusée sur les secrets de développement. Ne contient jamais de valeur.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeveloperError {
    /// Une règle métier n'est pas respectée.
    #[error(transparent)]
    Domain(#[from] DomainError),
    /// Le générateur a refusé la recette.
    #[error(transparent)]
    Generator(#[from] GeneratorError),
    /// Le fichier `.env` est trop gros ou a trop de lignes.
    #[error("fichier .env trop grand (1 Mio et 10 000 lignes au plus)")]
    TooLarge,
    /// Le fichier n'est pas du texte UTF-8.
    #[error("fichier .env illisible : ce n'est pas du texte UTF-8")]
    NotUtf8,
    /// Un nom de variable refusé.
    #[error("nom de variable invalide : lettres, chiffres et « _ », sans chiffre au début")]
    InvalidKey,
    /// Une valeur qu'aucune variable d'environnement ne peut porter.
    #[error("valeur invalide : trop longue, ou contenant un caractère nul")]
    InvalidValue,
    /// Un guillemet mal fermé, ailleurs dans le fichier, avalerait la modification.
    #[error("une ligne du fichier .env a un guillemet mal fermé : la corriger avant de le modifier")]
    BrokenQuote,
    /// L'environnement n'existe pas dans le projet.
    #[error("environnement inconnu dans ce projet")]
    UnknownEnvironment,
    /// Un environnement du même nom existe déjà.
    #[error("cet environnement existe déjà")]
    DuplicateEnvironment,
    /// L'environnement contient encore des secrets.
    #[error("environnement non vide : {0} secret(s) à déplacer ou supprimer d'abord")]
    EnvironmentNotEmpty(usize),
    /// L'ordre demandé n'a pas exactement les environnements du projet.
    #[error("l'ordre doit citer chaque environnement du projet, une seule fois")]
    IncompleteOrder,
    /// Un secret du même nom existe déjà dans cet environnement.
    #[error("un secret de ce nom existe déjà dans cet environnement")]
    DuplicateSecret,
    /// L'entrée n'est pas un secret de développement.
    #[error("cette entrée n'est pas une clé d'API ni une variable")]
    NotAnApiSecret,
    /// La nouvelle valeur est vide.
    #[error("la nouvelle valeur est vide")]
    EmptyValue,
    /// La nouvelle valeur est l'ancienne.
    #[error("la nouvelle valeur est identique à l'ancienne")]
    SameValue,
    /// L'échéance est déjà passée.
    #[error("échéance déjà passée")]
    PastExpiry,
    /// La période de renouvellement est hors bornes.
    #[error("période de renouvellement hors bornes : de 1 à 3 650 jours")]
    InvalidPeriod,
}

/// Le résultat des opérations de cette crate.
pub type Result<T> = core::result::Result<T, DeveloperError>;
