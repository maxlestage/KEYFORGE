use crate::{Mode, StrengthLevel};
use keyforge_domain::{SecretBytes, SecretString};

/// Un secret généré et sa force. La crate n'en garde aucune copie.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedSecret {
    /// La valeur.
    pub value: SecretString,
    /// Le mode qui l'a produite.
    pub mode: Mode,
    /// L'entropie du tirage, en bits.
    pub entropy_bits: f64,
}

impl GeneratedSecret {
    /// Le niveau de ce secret.
    pub fn strength(&self) -> StrengthLevel {
        StrengthLevel::from_bits(self.entropy_bits)
    }

    /// Le temps de craquage, en français courant.
    pub fn crack_time(&self) -> String {
        crate::describe_bits(self.entropy_bits)
    }
}

/// Des octets générés et leur entropie.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedBytes {
    /// La valeur.
    pub value: SecretBytes,
    /// L'entropie du tirage, en bits.
    pub entropy_bits: f64,
}

impl GeneratedBytes {
    /// Le niveau de ce secret.
    pub fn strength(&self) -> StrengthLevel {
        StrengthLevel::from_bits(self.entropy_bits)
    }
}
