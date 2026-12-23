use crate::{RecoveryError, Result};
use keyforge_domain::{BackupMode, Id, Millis};
use serde::{Deserialize, Serialize};

/// Les 16 premiers octets d'une sauvegarde.
pub(crate) const MAGIC: &[u8; 16] = b"KEYFORGE-BACKUP\n";
/// La version du conteneur.
pub(crate) const VERSION: u16 = 1;
/// La taille maximale de l'en-tête en clair.
pub(crate) const MAX_HEADER: usize = 64 * 1024;
/// La taille maximale du manifeste (une centaine d'octets par fichier joint).
pub(crate) const MAX_MANIFEST: usize = 16 * 1024 * 1024;
/// La taille maximale des réglages.
pub(crate) const MAX_SETTINGS: usize = 1024 * 1024;
/// La taille maximale d'une section d'enregistrements, seule partie gardée en mémoire. Elle
/// vaut à l'écriture comme à la lecture : on n'écrit pas ce qu'on ne saurait pas relire.
pub(crate) const MAX_RECORDS: usize = 256 * 1024 * 1024;
/// La taille maximale d'un nom de section.
pub(crate) const MAX_NAME: usize = 64;

/// Le schéma des enregistrements d'une sauvegarde. À augmenter quand une version antérieure
/// ne saurait plus les lire sans perte.
pub const SCHEMA: u32 = 1;

pub(crate) const MANIFEST: &str = "manifest";
pub(crate) const VAULTS: &str = "vaults";
pub(crate) const ITEMS: &str = "items";
pub(crate) const REVISIONS: &str = "revisions";
pub(crate) const IDENTITIES: &str = "identities";
pub(crate) const KEYS: &str = "keys";
pub(crate) const CONTACTS: &str = "contacts";
pub(crate) const PROJECTS: &str = "projects";
pub(crate) const SETTINGS: &str = "settings";
pub(crate) const FILES: &str = "files";
pub(crate) const END: &str = "end";

/// Les sections décrites par le manifeste, dans l'ordre, avant les fichiers joints.
pub(crate) const SECTIONS: [&str; 9] =
    [VAULTS, ITEMS, REVISIONS, IDENTITIES, KEYS, CONTACTS, PROJECTS, SETTINGS, FILES];

/// La section d'un fichier joint.
pub(crate) fn file_section(id: Id) -> String {
    format!("file/{id}")
}

/// Vrai si `start`, le début d'un fichier, est celui d'une sauvegarde `.keyforge`.
pub fn is_backup(start: &[u8]) -> bool {
    start.starts_with(MAGIC)
}

/// L'en-tête en clair : seulement la clé de sauvegarde, protégée par la phrase.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Header {
    pub(crate) key: String,
}

/// Une section, telle que le manifeste l'annonce.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionDigest {
    /// Son nom.
    pub name: String,
    /// Le nombre d'enregistrements (1 pour un fichier joint).
    pub count: u64,
    /// L'empreinte SHA-256 de ses octets, en hexadécimal.
    pub sha256: String,
}

/// Le manifeste : ce qu'est la sauvegarde, et ce qu'elle doit contenir.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// L'identifiant de la sauvegarde.
    pub id: Id,
    /// Quand elle a été faite.
    pub created_at: Millis,
    /// Ce qu'elle contient.
    pub mode: BackupMode,
    /// Le schéma des enregistrements ([`SCHEMA`]).
    pub schema: u32,
    /// Les sections, dans l'ordre du fichier.
    pub sections: Vec<SectionDigest>,
}

impl Manifest {
    /// Refuse un manifeste d'une version inconnue ou dont les sections ne sont pas celles
    /// attendues, dans l'ordre.
    pub(crate) fn check(&self) -> Result<()> {
        if self.schema > SCHEMA {
            return Err(RecoveryError::NewerVersion);
        }
        if self.schema == 0 {
            return Err(RecoveryError::Malformed("schéma"));
        }
        let fixed = self.sections.iter().map(|section| section.name.as_str()).take(SECTIONS.len());
        if !fixed.eq(SECTIONS) {
            return Err(RecoveryError::Malformed("sections du manifeste"));
        }
        Ok(())
    }

    /// Les sections des fichiers joints.
    pub(crate) fn files(&self) -> &[SectionDigest] {
        self.sections.get(SECTIONS.len()..).unwrap_or_default()
    }
}
