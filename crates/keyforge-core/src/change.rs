//! Un changement en cours : la transaction de la base, les lignes de journal qui vont avec, et ce que
//! la synchronisation doit en retenir.

use crate::Result;
use crate::sync::Memory;
use keyforge_domain::{Event, EventKind, Id, Millis, Settings};
use keyforge_sync::SyncState;
use keyforge_vault::VaultTx;
use std::collections::BTreeSet;

/// Ce que reçoit le corps d'un [`crate::Session::change`].
///
/// Écrire par [`Self::tx`], et inscrire **au moins une** ligne dès que quelque chose change (en
/// débogage, un oubli arrête le programme). Une erreur annule tout.
///
/// Rien à dire des suppressions : [`Self::settle`] compare la base d'avant et celle d'après, et
/// inscrit lui-même la trace de tout ce qui a disparu.
pub(crate) struct Change<'c, 'tx> {
    /// La transaction. `put` écrit un enregistrement tel quel (restauration, import) ;
    /// [`Change::save_item`] enregistre une entrée comme le ferait l'utilisateur.
    pub(crate) tx: &'c mut VaultTx<'tx>,
    /// L'heure du changement.
    pub(crate) now: Millis,
    journal: &'c mut Vec<Event>,
    logged: bool,
    /// L'état de la synchronisation, s'il a déjà servi.
    memory: Option<Memory>,
    /// Vrai si l'état vient d'une fusion : il connaît déjà ce qu'elle a effacé.
    merged: bool,
    /// Ce que la corbeille échue a emporté.
    expired: BTreeSet<Id>,
}

impl<'c, 'tx> Change<'c, 'tx> {
    pub(crate) fn new(tx: &'c mut VaultTx<'tx>, journal: &'c mut Vec<Event>, now: Millis) -> Self {
        Change { tx, now, journal, logged: false, memory: None, merged: false, expired: BTreeSet::new() }
    }

    /// Inscrit une ligne au journal, et en retire les plus anciennes au-delà de sa borne.
    /// `subject` : l'enregistrement concerné ; `count` : une quantité, si elle a un sens.
    pub(crate) fn log(&mut self, kind: EventKind, subject: Option<Id>, count: Option<u64>) -> Result<()> {
        let change = keyforge_audit::record(self.journal, kind, subject, count, self.now);
        for id in change.removed {
            self.tx.remove::<Event>(id)?;
        }
        self.tx.put(&change.written)?;
        self.logged = true;
        Ok(())
    }

    /// Inscrit une seule ligne pour des enregistrements qui ont subi la même chose : une action
    /// en lot ne doit pas chasser le reste du journal. Rien si la liste est vide.
    pub(crate) fn log_items(&mut self, kind: EventKind, ids: &[Id]) -> Result<()> {
        match ids {
            [] => Ok(()),
            [id] => self.log(kind, Some(*id), None),
            _ => self.log(kind, None, Some(ids.len() as u64)),
        }
    }

    /// La dernière ouverture d'il y a au moins `days` jours, d'après le journal.
    pub(crate) fn last_opening_before(&self, days: u64) -> Option<Millis> {
        let opened = self.journal.iter().filter(|event| event.kind == EventKind::Unlocked);
        opened.map(|event| event.at).filter(|at| at.plus_days(days) <= self.now).max()
    }

    /// Vrai si une ligne a été inscrite.
    pub(crate) fn logged(&self) -> bool {
        self.logged
    }

    /// Ce changement ne mérite pas de ligne : une préférence, ou la mémoire de la synchronisation.
    pub(crate) fn unremarkable(&mut self) {
        self.logged = true;
    }

    /// Remplace les réglages. À l'appelant d'inscrire [`EventKind::SettingsChanged`].
    pub(crate) fn put_settings(&mut self, values: serde_json::Map<String, serde_json::Value>) -> Result<()> {
        Ok(self.tx.put(&Settings { id: Settings::ID, values })?)
    }

    /// Efface toutes les lignes du journal ; rend leur nombre.
    pub(crate) fn clear_journal(&mut self) -> Result<u64> {
        let cleared = core::mem::take(self.journal);
        for event in &cleared {
            self.tx.remove::<Event>(event.id)?;
        }
        Ok(cleared.len() as u64)
    }

    /// Vide la corbeille échue. La trace ne vaut que pour la version effacée : si un autre appareil
    /// l'a ressortie de la corbeille entre-temps, l'entrée revient.
    pub(crate) fn purge_expired_trash(&mut self) -> Result<Vec<Id>> {
        let purged = self.tx.purge_expired_trash(self.now)?;
        self.expired.extend(&purged);
        Ok(purged)
    }

    /// L'état de la synchronisation, à lire ou à changer.
    pub(crate) fn sync_state(&mut self) -> Result<&mut SyncState> {
        let memory = match self.memory.take() {
            Some(memory) => memory,
            None => Memory::load(0..=SyncState::LAST_PART, |id| Ok(self.tx.get(id)?))?,
        };
        Ok(&mut self.memory.insert(memory).state)
    }

    /// Prend l'état rendu par une fusion que ce changement applique.
    pub(crate) fn merged(&mut self, memory: Memory) {
        (self.memory, self.merged) = (Some(memory), true);
    }

    /// Termine le changement : dit à l'état de la synchronisation **tout** ce qui a disparu,
    /// quelle que soit l'opération, que la synchronisation soit active ou non. Rend vrai si une
    /// ligne a été inscrite.
    ///
    /// Le seul endroit qui le fait, et [`crate::Session::change`] le seul qui l'appelle : aucune
    /// écriture n'y échappe.
    pub(crate) fn settle(mut self) -> Result<bool> {
        if !self.merged {
            self.bury()?;
        }
        if let Some(memory) = self.memory {
            memory.store(self.tx)?;
        }
        Ok(self.logged)
    }

    fn bury(&mut self) -> Result<()> {
        let gone = self.tx.removed()?;
        if gone.is_empty() {
            return Ok(());
        }
        let mut memory = match self.memory.take() {
            Some(memory) => memory,
            // Une suppression ne relit et ne récrit que le morceau de son entrée.
            None => {
                let vaults = gone.vaults.iter().map(|vault| vault.id);
                let ids = vaults.chain(gone.projects.iter().map(|project| project.id));
                let ids = ids.chain(gone.items.iter().map(|item| item.id));
                let parts: BTreeSet<u8> = ids.map(SyncState::part_of).chain([0]).collect();
                Memory::load(parts, |id| Ok(self.tx.get(id)?))?
            }
        };
        for item in &gone.items {
            if self.expired.contains(&item.id) {
                memory.state.expire_item(item)?;
            } else {
                memory.state.delete_item(item, self.now);
            }
        }
        gone.vaults.iter().for_each(|vault| memory.state.delete_vault(vault, self.now));
        gone.projects.iter().for_each(|project| memory.state.delete_project(project, self.now));
        self.memory = Some(memory);
        Ok(())
    }
}
