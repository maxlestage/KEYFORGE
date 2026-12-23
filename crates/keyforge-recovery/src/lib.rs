//! Sauvegarde et restauration vérifiées, chiffrées par une phrase.
//!
//! Le format (`.keyforge`) est décrit dans `specifications/architecture/CONTRAT.md`,
//! section 6. Trois étapes, volontairement séparées :
//!
//! 1. [`read_backup`] lit **tout** le fichier, vérifie chaque empreinte et chaque
//!    enregistrement, et rend un [`VerifiedBackup`] : il n'existe pas de sauvegarde à moitié
//!    lue. Les fichiers joints vont dans un dossier temporaire, chiffrés sous des clés neuves ;
//! 2. [`VerifiedBackup::preview`] dit ce qu'elle contient, sans aucun secret ;
//! 3. [`VerifiedBackup::plan_restore`] calcule, sans rien écrire, ce que la restauration
//!    changerait. `keyforge-core` exécute ce plan : d'abord [`RestorePlan::install_files`],
//!    puis [`RestorePlan::write_records`] en une transaction.
//!
//! Cette crate ne connaît ni la base ni le coffre.

mod backup;
mod buffer;
mod error;
mod format;
mod plan;
mod preview;
mod read;
mod records;
mod references;
mod staging;
#[cfg(test)]
mod tests;
mod write;

pub use backup::{Backup, Selection, Settings};
pub use error::{RecoveryError, Result};
pub use format::{Manifest, SCHEMA, SectionDigest, is_backup};
pub use plan::{
    BlobInstall, Changes, Conflict, ConflictReason, Existing, PlanSummary, Resolution, RestorePlan,
    RestoreTarget, SkipReason, Skipped, Strategy,
};
pub use preview::{Preview, VaultPreview};
pub use read::{VerifiedBackup, read_backup, verify_backup};
pub use references::Dangling;
pub use staging::sweep_staging;
pub use write::{BackupOptions, sweep_unfinished, write_backup, write_backup_to_path, write_backup_tracked};
