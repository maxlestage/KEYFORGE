use keyforge_crypto::CryptoError;

/// Un fichier refusé en entier. Ne contient jamais rien du fichier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    /// Plus de données que la limite.
    #[error("fichier trop gros")]
    TooLarge,
    /// Plus d'entrées que la limite.
    #[error("trop d'entrées dans ce fichier")]
    TooManyRecords,
    /// Plus de colonnes que la limite.
    #[error("trop de colonnes dans ce fichier")]
    TooManyColumns,
    /// Le texte n'est pas en UTF-8.
    #[error("le fichier n'est pas un texte UTF-8 : l'enregistrer à nouveau en « CSV UTF-8 »")]
    Encoding,
    /// Aucun format connu. Un CSV peut encore se lire en désignant ses colonnes.
    #[error("format non reconnu")]
    Unrecognized,
    /// Le format est connu, mais le fichier est abîmé.
    #[error("fichier abîmé ou incomplet : {0}")]
    Malformed(&'static str),
    /// Un format d'une version plus récente.
    #[error("version de format non prise en charge")]
    UnsupportedVersion,
    /// Un export chiffré par une autre app.
    #[error("cet export est chiffré : refaire l'export en choisissant un format non chiffré")]
    Encrypted,
    /// Un coffre scellé, sans sa clé.
    #[error("ce coffre est scellé : il faut sa clé")]
    KeyRequired,
    /// Une sauvegarde de KeyForge 1, qui s'ouvre avec sa phrase.
    #[error("cette sauvegarde est protégée par une phrase secrète")]
    PhraseRequired,
    /// Aucune colonne utile n'est désignée, ou elle n'existe pas.
    #[error("désigner au moins une colonne existante")]
    MissingColumn,
    /// Un échec cryptographique : mauvaise phrase, mauvaise clé, données altérées.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// Le résultat des lectures et des écritures.
pub type Result<T> = core::result::Result<T, FormatError>;
