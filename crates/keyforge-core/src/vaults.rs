//! Les coffres.

use crate::{CoreError, Result, Session};
use keyforge_domain::{EventKind, Id, Item, Millis, Vault};
use keyforge_vault::ItemFilter;
use std::collections::HashMap;

/// Ce que l'utilisateur choisit d'un coffre.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VaultDetails {
    /// Le nom.
    pub name: String,
    /// Un symbole SF.
    pub icon: String,
    /// Une couleur de la palette de l'interface.
    pub color: String,
}

/// Un coffre et ce qu'il contient.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le nom, l'icône, la couleur.
    pub details: VaultDetails,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
    /// Les entrées en usage.
    pub active: usize,
    /// Les entrées archivées.
    pub archived: usize,
    /// Les entrées à la corbeille.
    pub trashed: usize,
}

impl Session {
    /// Les coffres, du plus ancien au plus récent.
    pub fn vaults(&self) -> Result<Vec<VaultSummary>> {
        let engine = self.engine()?;
        let mut contents: HashMap<Id, Vec<&Item>> = HashMap::new();
        for item in engine.items(&ItemFilter::everything()) {
            contents.entry(item.vault).or_default().push(item);
        }
        let summary = |vault: &Vault| {
            let items = contents.get(&vault.id).map(Vec::as_slice).unwrap_or_default();
            let trashed = items.iter().filter(|item| item.trashed_at.is_some()).count();
            let active = items.iter().filter(|item| item.is_active()).count();
            VaultSummary {
                id: vault.id,
                details: VaultDetails {
                    name: vault.name.clone(),
                    icon: vault.icon.clone(),
                    color: vault.color.clone(),
                },
                created_at: vault.created_at,
                updated_at: vault.updated_at,
                active,
                archived: items.len().saturating_sub(active).saturating_sub(trashed),
                trashed,
            }
        };
        Ok(engine.vaults().into_iter().map(summary).collect())
    }

    /// Crée un coffre, avec sa propre clé ; rend son identifiant.
    pub fn create_vault(&mut self, details: &VaultDetails, now: Millis) -> Result<Id> {
        let vault = with_details(Vault::new("", now), details);
        self.change(now, |change| {
            change.tx.put(&vault)?;
            change.log(EventKind::VaultCreated, Some(vault.id), None)?;
            Ok(vault.id)
        })
    }

    /// Change le nom, l'icône et la couleur d'un coffre.
    pub fn update_vault(&mut self, id: Id, details: &VaultDetails, now: Millis) -> Result<()> {
        self.change(now, |change| {
            let old = change.tx.vault(id).ok_or_else(CoreError::not_found)?;
            let new = with_details(old.clone(), details);
            if new == *old {
                return Ok(());
            }
            change.tx.put(&Vault { updated_at: now, ..new })?;
            change.log(EventKind::VaultUpdated, Some(id), None)
        })
    }

    /// Renomme un coffre.
    pub fn rename_vault(&mut self, id: Id, name: &str, now: Millis) -> Result<()> {
        let vault = self.engine()?.vault(id).ok_or_else(CoreError::not_found)?;
        let details =
            VaultDetails { name: name.to_owned(), icon: vault.icon.clone(), color: vault.color.clone() };
        self.update_vault(id, &details, now)
    }

    /// Supprime un coffre et **tout** son contenu, corbeille et historique compris ; rend le
    /// nombre d'entrées effacées. Le dernier coffre est refusé. À l'appelant de l'avoir fait
    /// confirmer.
    pub fn delete_vault(&mut self, id: Id, now: Millis) -> Result<u64> {
        let inside = ItemFilter { vault: Some(id), ..ItemFilter::everything() };
        let count = self.engine()?.count(&inside) as u64;
        self.change(now, |change| {
            change.tx.delete_vault(id)?;
            change.log(EventKind::VaultDeleted, Some(id), Some(count))
        })?;
        // Sans leur clé, effacée avec le coffre, les fichiers restants sont illisibles.
        let _ = self.sweep();
        Ok(count)
    }
}

fn with_details(vault: Vault, details: &VaultDetails) -> Vault {
    Vault {
        name: details.name.trim().to_owned(),
        icon: details.icon.clone(),
        color: details.color.clone(),
        ..vault
    }
}
