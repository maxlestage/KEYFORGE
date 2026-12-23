use crate::backup::{Backup, count};
use crate::{Dangling, Manifest};
use keyforge_domain::{BackupMode, Id, ItemKind, Millis};
use std::collections::BTreeMap;

/// Un coffre, dans un aperçu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultPreview {
    /// Son identifiant.
    pub id: Id,
    /// Son nom.
    pub name: String,
    /// Le nombre d'entrées qu'il contient, corbeille comprise.
    pub items: u64,
}

/// Ce que contient une sauvegarde, à montrer avant de restaurer. Aucun secret : seuls les noms
/// des coffres sont des textes de l'utilisateur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// L'identifiant de la sauvegarde.
    pub id: Id,
    /// Quand elle a été faite.
    pub created_at: Millis,
    /// Ce qu'elle annonce contenir.
    pub mode: BackupMode,
    /// La taille du fichier, 0 si inconnue (ancien format).
    pub size: u64,
    /// L'empreinte SHA-256 du fichier, vide si inconnue. À comparer à celle du
    /// [`keyforge_domain::BackupRecord`].
    pub sha256: String,
    /// Les coffres.
    pub vaults: Vec<VaultPreview>,
    /// Le nombre d'entrées.
    pub items: u64,
    /// Le nombre d'entrées de chaque type présent.
    pub items_by_kind: BTreeMap<ItemKind, u64>,
    /// Celles qui sont dans la corbeille.
    pub trashed: u64,
    /// Les versions passées.
    pub revisions: u64,
    /// Les identités.
    pub identities: u64,
    /// Les clés privées d'identité.
    pub keys: u64,
    /// Les contacts.
    pub contacts: u64,
    /// Les projets.
    pub projects: u64,
    /// Les fichiers.
    pub files: u64,
    /// La taille des fichiers, en clair.
    pub files_size: u64,
    /// Vrai si elle contient des réglages.
    pub has_settings: bool,
    /// Les références vers des éléments absents de la sauvegarde.
    pub dangling: Vec<Dangling>,
}

impl Preview {
    pub(crate) fn new(manifest: &Manifest, backup: &Backup, size: u64, sha256: String) -> Self {
        let mut items_by_kind = BTreeMap::new();
        let mut by_vault: BTreeMap<Id, u64> = BTreeMap::new();
        for item in &backup.items {
            for total in
                [items_by_kind.entry(item.kind()).or_insert(0u64), by_vault.entry(item.vault).or_insert(0)]
            {
                *total = total.saturating_add(1);
            }
        }
        Preview {
            id: manifest.id,
            created_at: manifest.created_at,
            mode: manifest.mode,
            size,
            sha256,
            vaults: backup
                .vaults
                .iter()
                .map(|vault| VaultPreview {
                    id: vault.id,
                    name: vault.name.clone(),
                    items: by_vault.get(&vault.id).copied().unwrap_or(0),
                })
                .collect(),
            items: count(backup.items.len()),
            items_by_kind,
            trashed: count(backup.items.iter().filter(|item| item.trashed_at.is_some()).count()),
            revisions: count(backup.revisions.len()),
            identities: count(backup.identities.len()),
            keys: count(backup.keys.len()),
            contacts: count(backup.contacts.len()),
            projects: count(backup.projects.len()),
            files: count(backup.files.len()),
            files_size: backup.files.iter().fold(0, |sum, file| file.size.saturating_add(sum)),
            has_settings: !backup.settings.is_empty(),
            dangling: backup.dangling(),
        }
    }
}
