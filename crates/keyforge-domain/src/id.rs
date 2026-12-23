use core::fmt;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// L'identifiant d'un enregistrement : un UUID v4, aléatoire, qui ne dit rien de son contenu.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(Uuid);

impl Id {
    /// Un identifiant neuf, tiré du hasard du système.
    pub fn random() -> Self {
        Id(Uuid::new_v4())
    }

    /// Les 16 octets de l'identifiant.
    pub fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    /// Relit 16 octets.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Id(Uuid::from_bytes(bytes))
    }

    /// Relit la forme texte (`550e8400-e29b-…`), casse indifférente.
    pub fn parse(text: &str) -> Option<Self> {
        Uuid::try_parse(text).ok().map(Id)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Id({self})")
    }
}

/// Un instant : millisecondes depuis l'époque Unix (UTC), fourni par l'appelant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Millis(pub u64);

impl Millis {
    /// Un jour.
    pub const DAY: u64 = 24 * 60 * 60 * 1000;

    /// Les secondes entières (ce qu'attendent Brocolis et TOTP).
    pub fn seconds(self) -> u64 {
        self.0 / 1000
    }

    /// Cet instant plus `days` jours (borné, jamais de débordement).
    pub fn plus_days(self, days: u64) -> Self {
        Millis(self.0.saturating_add(days.saturating_mul(Self::DAY)))
    }

    /// Les millisecondes écoulées depuis `earlier` (0 si `earlier` est plus tard).
    pub fn since(self, earlier: Millis) -> u64 {
        self.0.saturating_sub(earlier.0)
    }
}
