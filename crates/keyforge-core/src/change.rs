//! Un changement en cours : la transaction de la base, et les lignes de journal qui vont avec.

use crate::Result;
use keyforge_domain::{Event, EventKind, Id, Millis, Settings};
use keyforge_vault::VaultTx;

/// Ce que reçoit le corps d'un [`crate::Session::change`].
///
/// Écrire par [`Self::tx`], et inscrire **au moins une** ligne dès que quelque chose change (en
/// débogage, un oubli arrête le programme). Une erreur annule tout.
pub(crate) struct Change<'c, 'tx> {
    /// La transaction. `put` écrit un enregistrement tel quel (restauration, import) ;
    /// [`Change::save_item`] enregistre une entrée comme le ferait l'utilisateur.
    pub(crate) tx: &'c mut VaultTx<'tx>,
    /// L'heure du changement.
    pub(crate) now: Millis,
    journal: &'c mut Vec<Event>,
    logged: bool,
}

impl<'c, 'tx> Change<'c, 'tx> {
    pub(crate) fn new(tx: &'c mut VaultTx<'tx>, journal: &'c mut Vec<Event>, now: Millis) -> Self {
        Change { tx, now, journal, logged: false }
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

    /// Vrai si une ligne a été inscrite.
    pub(crate) fn logged(&self) -> bool {
        self.logged
    }
}
