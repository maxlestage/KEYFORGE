//! Les coffres : créer, renommer, supprimer.

use crate::{Result, VaultEngine, VaultError, VaultTx};
use keyforge_domain::{Compartment, Id, Millis, RecordKind, Vault};

/// Le nom du coffre créé avec la base.
pub const DEFAULT_VAULT: &str = "Personnel";

impl VaultTx<'_> {
    /// Crée un coffre, avec sa propre clé de données.
    pub fn create_vault(&mut self, name: &str, now: Millis) -> Result<Vault> {
        let vault = Vault::new(name, now);
        self.put(&vault)?;
        Ok(vault)
    }

    /// Renomme un coffre. Son icône et sa couleur se changent avec [`Self::put`].
    pub fn rename_vault(&mut self, id: Id, name: &str, now: Millis) -> Result<()> {
        let vault = self.state.vault(id).ok_or(VaultError::VaultNotFound)?;
        if vault.name == name {
            return Ok(());
        }
        let vault = Vault { name: name.to_owned(), updated_at: now, ..vault.clone() };
        self.put(&vault)
    }

    /// Supprime un coffre, ses entrées, leurs versions, ses fichiers et sa clé de données. Le
    /// dernier coffre est refusé. À l'appelant de l'avoir fait confirmer.
    ///
    /// Un fichier que cite encore une entrée d'un autre coffre (un document dupliqué puis
    /// déplacé) y est transféré au lieu d'être effacé.
    pub fn delete_vault(&mut self, id: Id) -> Result<()> {
        self.state.vault(id).ok_or(VaultError::VaultNotFound)?;
        if self.state.vaults().count() <= 1 {
            return Err(VaultError::LastVault);
        }
        self.atomic(|tx| {
            let (files, others): (Vec<_>, Vec<_>) = tx
                .state
                .entries()
                .filter(|(_, entry)| entry.compartment == Compartment::Vault(id))
                .map(|(record, entry)| (record, entry.kind))
                .partition(|(_, kind)| *kind == RecordKind::File);
            others.into_iter().for_each(|(record, _)| tx.stage_removal(record));
            for (file, _) in files {
                let user = tx.state.file_users(file).next();
                match user.and_then(|user| tx.state.entry(user)).map(|entry| entry.compartment) {
                    Some(Compartment::Vault(other)) => tx.relocate_file(file, other)?,
                    _ => tx.stage_removal(file),
                }
            }
            tx.stage_removal(id);
            tx.stage_key(Compartment::Vault(id), None)
        })
    }
}

impl VaultEngine {
    /// Les coffres, du plus ancien au plus récent.
    pub fn vaults(&self) -> Vec<&Vault> {
        let mut vaults: Vec<_> = self.state.vaults().collect();
        vaults.sort_by_key(|vault| (vault.created_at, vault.id));
        vaults
    }

    /// Un coffre.
    pub fn vault(&self, id: Id) -> Option<&Vault> {
        self.state.vault(id)
    }

    /// [`VaultTx::create_vault`], seule.
    pub fn create_vault(&mut self, name: &str, now: Millis) -> Result<Vault> {
        self.transaction(|tx| tx.create_vault(name, now))
    }

    /// [`VaultTx::rename_vault`], seule.
    pub fn rename_vault(&mut self, id: Id, name: &str, now: Millis) -> Result<()> {
        self.transaction(|tx| tx.rename_vault(id, name, now))
    }

    /// [`VaultTx::delete_vault`], seule.
    pub fn delete_vault(&mut self, id: Id) -> Result<()> {
        self.transaction(|tx| tx.delete_vault(id))
    }
}
