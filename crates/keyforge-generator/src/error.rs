/// Une demande que le générateur refuse. Ne contient jamais de secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GeneratorError {
    /// Le préfixe d'une clé est trop long, ou contient autre chose que de l'ASCII visible.
    #[error("préfixe invalide : 32 caractères ASCII visibles au plus")]
    InvalidPrefix,
    /// Des codes de secours trop courts pour être sûrs.
    #[error("codes de secours trop courts : 8 caractères au moins")]
    CodeTooShort,
    /// Un modèle personnalisé invalide.
    #[error("modèle invalide (caractère {position}) : {problem}")]
    Template {
        /// Le rang du caractère fautif, à partir de 1.
        position: usize,
        /// Ce qui ne va pas.
        problem: TemplateProblem,
    },
    /// Une liste de mots vide, trop longue, ou dont un mot est trop long.
    #[error("liste de mots invalide : entre 2 et 65 536 mots de 64 octets au plus")]
    InvalidWordList,
    /// Une date hors de ce qu'un UUID v7 peut écrire (48 bits de millisecondes).
    #[error("date hors des bornes d'un UUID v7")]
    InvalidTimestamp,
    /// Un tirage dans un jeu de caractères vide (aucune option publique n'y mène).
    #[error("jeu de caractères vide")]
    EmptyPool,
}

/// Ce qui ne va pas dans un modèle personnalisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TemplateProblem {
    /// Le modèle ou son résultat dépasse la taille permise.
    #[error("modèle trop long (256 caractères au plus, répétitions comprises)")]
    TooLong,
    /// Rien n'y est tiré au hasard.
    #[error("aucun caractère aléatoire")]
    NothingRandom,
    /// Un caractère sans signification, qui n'est pas échappé.
    #[error("caractère inconnu : le faire précéder de « \\ » pour l'écrire tel quel")]
    UnknownCharacter,
    /// Un « \ » sans caractère ASCII visible derrière lui.
    #[error("« \\ » doit être suivi d'un caractère ASCII visible")]
    BadEscape,
    /// Une répétition mal écrite ou mal placée.
    #[error("répétition invalide : {{n}} après un caractère aléatoire, n de 1 à 256")]
    BadRepeat,
}

/// Le résultat du générateur.
pub type Result<T> = core::result::Result<T, GeneratorError>;
