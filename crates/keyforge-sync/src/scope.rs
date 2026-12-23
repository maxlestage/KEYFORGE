//! Ce qui voyage et ce qui reste sur l'appareil (contrat, section 11).
//!
//! Aucune des deux décisions n'a de cas par défaut : un type ajouté au domaine ne compile pas ici
//! tant que personne n'a choisi.

use keyforge_domain::{Item, Payload, RecordKind};
use serde::{Deserialize, Serialize};

/// Un type d'enregistrement qui voyage. L'ordre est celui des écritures : un coffre arrive avant
/// ses entrées.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Un coffre.
    Vault,
    /// Un projet.
    Project,
    /// Une entrée.
    Item,
    /// Les réglages partagés.
    Settings,
}

impl Kind {
    /// Le type de voyage d'un enregistrement, `None` s'il reste sur l'appareil.
    pub fn of(kind: RecordKind) -> Option<Self> {
        match kind {
            RecordKind::Vault => Some(Kind::Vault),
            RecordKind::Item => Some(Kind::Item),
            RecordKind::Project => Some(Kind::Project),
            RecordKind::Settings => Some(Kind::Settings),
            RecordKind::Revision
            | RecordKind::Identity
            | RecordKind::KeyMaterial
            | RecordKind::Contact
            | RecordKind::ShareSession
            | RecordKind::Event
            | RecordKind::Backup
            | RecordKind::File
            | RecordKind::Sync
            | RecordKind::Message => None,
        }
    }
}

/// Vrai si une entrée voyage. Un document n'est rien sans son fichier, ni un renvoi sans son
/// identité : tous deux restent sur l'appareil.
pub fn item_travels(item: &Item) -> bool {
    match item.payload {
        Payload::Login(_)
        | Payload::SecureNote(_)
        | Payload::ApiSecret(_)
        | Payload::SshKey(_)
        | Payload::Certificate(_)
        | Payload::Otp(_)
        | Payload::Recovery(_)
        | Payload::Payment(_)
        | Payload::Passkey(_) => true,
        Payload::Document(_) | Payload::Identity(_) => false,
    }
}
