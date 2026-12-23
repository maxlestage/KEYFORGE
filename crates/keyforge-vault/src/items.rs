//! Les opérations sur les entrées : enregistrer, historique, corbeille, déplacement.

use crate::state::file_of;
use crate::{Result, VaultEngine, VaultError, VaultTx};
use keyforge_domain::{FileRecord, Id, Item, Limits, Millis, Payload, Revision};

/// Le nombre de versions passées gardées par entrée.
pub const HISTORY_MAX: usize = 20;

/// Le nombre de jours passés dans la corbeille avant l'effacement.
pub const TRASH_DAYS: u64 = 30;

/// Ce qu'un enregistrement a changé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// L'entrée est neuve.
    Created,
    /// L'entrée a changé.
    Updated,
    /// Rien n'avait changé : rien n'a été écrit.
    Unchanged,
}

const COPY_SUFFIX: &str = " (copie)";

impl VaultTx<'_> {
    /// Enregistre une entrée, neuve ou modifiée.
    ///
    /// - L'ancienne version est gardée si le **contenu** a changé. Un favori, un archivage ou
    ///   une mise à la corbeille s'enregistrent sans version : ils useraient l'historique au
    ///   détriment des anciens mots de passe.
    /// - Rien n'est écrit si rien n'a changé (`updated_at` mis à part).
    /// - `created_at` reste celui de la première version, `updated_at` devient `now`.
    /// - Si le mot de passe d'un identifiant change sans que l'appelant ait daté ce
    ///   changement, `password_changed_at` devient `now`.
    /// - Changer `vault` déplace l'entrée, comme [`Self::move_to`].
    pub fn save_item(&mut self, mut item: Item, now: Millis) -> Result<Saved> {
        item.updated_at = now;
        let Some(old) = self.state.item(item.id).cloned() else {
            self.put(&item)?;
            return Ok(Saved::Created);
        };
        item.created_at = old.created_at;
        if (Item { updated_at: old.updated_at, ..item.clone() }) == old {
            return Ok(Saved::Unchanged);
        }
        date_password(&old, &mut item, now);
        item.validate()?;
        self.atomic(|tx| {
            if item.vault != old.vault {
                tx.state.vault(item.vault).ok_or(VaultError::VaultNotFound)?;
                tx.relocate(item.id, item.vault)?;
            }
            if content_differs(&old, &item) {
                tx.push_revision(Item { vault: item.vault, ..old }, now)?;
            }
            tx.stage(&item)?;
            tx.prune_history(item.id);
            Ok(Saved::Updated)
        })
    }

    /// Met une entrée à la corbeille. Sans effet si elle y est déjà : le délai court depuis
    /// la première fois.
    pub fn trash(&mut self, id: Id, now: Millis) -> Result<()> {
        self.set_state(id, now, |item| {
            item.trashed_at.get_or_insert(now);
        })
    }

    /// Sort une entrée de la corbeille.
    pub fn restore(&mut self, id: Id, now: Millis) -> Result<()> {
        self.set_state(id, now, |item| item.trashed_at = None)
    }

    /// Archive une entrée : gardée, mais hors des listes et du remplissage automatique.
    pub fn archive(&mut self, id: Id, now: Millis) -> Result<()> {
        self.set_state(id, now, |item| item.archived = true)
    }

    /// Sort une entrée des archives.
    pub fn unarchive(&mut self, id: Id, now: Millis) -> Result<()> {
        self.set_state(id, now, |item| item.archived = false)
    }

    /// Marque ou démarque une entrée comme favorite.
    pub fn set_favorite(&mut self, id: Id, favorite: bool, now: Millis) -> Result<()> {
        self.set_state(id, now, |item| item.favorite = favorite)
    }

    /// Efface pour de bon une entrée, ses versions, et les fichiers qu'elles seules citaient.
    /// À l'appelant de l'avoir fait confirmer.
    pub fn purge(&mut self, id: Id) -> Result<()> {
        self.state.item(id).ok_or(VaultError::NotFound)?;
        let revisions: Vec<Id> = self.state.history(id).map(|(_, revision)| revision).collect();
        revisions.into_iter().for_each(|revision| self.stage_removal(revision));
        self.stage_removal(id);
        Ok(())
    }

    /// Efface les entrées restées [`TRASH_DAYS`] jours dans la corbeille ; rend leurs
    /// identifiants.
    pub fn purge_expired_trash(&mut self, now: Millis) -> Result<Vec<Id>> {
        let expired: Vec<Id> = self
            .state
            .indexed_items()
            .filter(|indexed| indexed.item.trashed_at.is_some_and(|at| at.plus_days(TRASH_DAYS) <= now))
            .map(|indexed| indexed.item.id)
            .collect();
        self.atomic(|tx| expired.iter().try_for_each(|id| tx.purge(*id)))?;
        Ok(expired)
    }

    /// Copie une entrée, sans son historique ; rend l'identifiant de la copie. Un document
    /// copié cite le même fichier chiffré.
    pub fn duplicate(&mut self, id: Id, now: Millis) -> Result<Id> {
        let mut copy = self.state.item(id).ok_or(VaultError::NotFound)?.clone();
        copy.id = Id::random();
        let room = Limits::NAME.saturating_sub(COPY_SUFFIX.len());
        let end = (0..=room).rev().find(|at| copy.title.is_char_boundary(*at)).unwrap_or_default();
        copy.title.truncate(end);
        copy.title.push_str(COPY_SUFFIX);
        (copy.created_at, copy.updated_at) = (now, now);
        (copy.favorite, copy.archived, copy.trashed_at) = (false, false, None);
        self.stage(&copy)?;
        Ok(copy.id)
    }

    /// Déplace une entrée dans un autre coffre, avec ses versions et ses fichiers : tout est
    /// rescellé sous la clé de ce coffre.
    pub fn move_to(&mut self, id: Id, vault: Id, now: Millis) -> Result<()> {
        self.state.vault(vault).ok_or(VaultError::VaultNotFound)?;
        let mut item = self.state.item(id).ok_or(VaultError::NotFound)?.clone();
        if item.vault == vault {
            return Ok(());
        }
        (item.vault, item.updated_at) = (vault, now);
        self.atomic(|tx| {
            tx.relocate(id, vault)?;
            tx.stage(&item)
        })
    }

    /// Les versions passées d'une entrée, de la plus récente à la plus ancienne.
    pub fn revisions(&self, id: Id) -> Result<Vec<Revision>> {
        self.state.history(id).rev().filter_map(|(_, id)| self.get(id).transpose()).collect()
    }

    /// Ramène une entrée au contenu d'une version passée. Le contenu actuel devient lui-même
    /// une version : restaurer ne perd rien. L'entrée garde son coffre, son favori et son
    /// archivage, et sort de la corbeille.
    pub fn restore_revision(&mut self, revision: Id, now: Millis) -> Result<Saved> {
        let revision: Revision = self.get(revision)?.ok_or(VaultError::NotFound)?;
        let old = self.state.item(revision.item.id).ok_or(VaultError::NotFound)?.clone();
        let item = Item {
            vault: old.vault,
            favorite: old.favorite,
            archived: old.archived,
            trashed_at: None,
            created_at: old.created_at,
            updated_at: now,
            ..revision.item
        };
        if !content_differs(&old, &item) {
            // Le contenu est déjà le bon, mais l'entrée est peut-être à la corbeille : la
            // laisser là, c'est la perdre dans trente jours.
            if old.trashed_at.is_none() {
                return Ok(Saved::Unchanged);
            }
            return self.restore(item.id, now).map(|()| Saved::Updated);
        }
        self.atomic(|tx| {
            tx.push_revision(old, now)?;
            tx.stage(&item)?;
            tx.prune_history(item.id);
            Ok(Saved::Updated)
        })
    }

    fn set_state(&mut self, id: Id, now: Millis, change: impl FnOnce(&mut Item)) -> Result<()> {
        let old = self.state.item(id).ok_or(VaultError::NotFound)?;
        let mut item = old.clone();
        change(&mut item);
        if item == *old {
            return Ok(());
        }
        item.updated_at = now;
        self.stage(&item)
    }

    /// Verse à l'historique d'une entrée le contenu qui vient d'y être remplacé, sous
    /// l'identifiant choisi par l'appelant : le verser deux fois n'en fait qu'une version.
    /// `replaced_at` est au besoin avancé après la dernière version.
    pub fn add_revision(&mut self, revision: Revision) -> Result<()> {
        let replaced_at = self.after_last(&revision, revision.replaced_at);
        self.put(&Revision { replaced_at, ..revision })
    }

    /// Ajoute l'ancienne version d'une entrée à son historique.
    fn push_revision(&mut self, item: Item, now: Millis) -> Result<()> {
        let revision = Revision { id: Id::random(), item, replaced_at: now };
        let replaced_at = self.after_last(&revision, now);
        self.stage(&Revision { replaced_at, ..revision })
    }

    /// Toujours après la dernière : si l'horloge recule, l'ordre reste juste et la borne de
    /// l'historique retire bien la plus ancienne version, pas la plus récente.
    fn after_last(&self, revision: &Revision, now: Millis) -> Millis {
        let mut others = self.state.history(revision.item.id).filter(|(_, id)| *id != revision.id);
        others.next_back().map_or(now, |(Millis(last), _)| Millis(now.0.max(last.saturating_add(1))))
    }

    /// Retire les plus anciennes versions au-delà de [`HISTORY_MAX`].
    pub(crate) fn prune_history(&mut self, item: Id) {
        let excess = self.state.history(item).count().saturating_sub(HISTORY_MAX);
        let oldest: Vec<Id> = self.state.history(item).take(excess).map(|(_, id)| id).collect();
        oldest.into_iter().for_each(|revision| self.stage_removal(revision));
    }

    /// Rescelle les versions d'une entrée, et les fichiers que l'entrée ou ses versions
    /// citent, sous la clé d'un autre coffre. L'entrée elle-même est l'affaire de l'appelant.
    pub(crate) fn relocate(&mut self, item: Id, vault: Id) -> Result<()> {
        let mut files: Vec<Id> =
            self.state.item(item).and_then(|item| file_of(&item.payload)).into_iter().collect();
        let revisions: Vec<Id> = self.state.history(item).map(|(_, id)| id).collect();
        for id in revisions {
            if let Some(mut revision) = self.get::<Revision>(id)? {
                files.extend(file_of(&revision.item.payload));
                revision.item.vault = vault;
                self.stage(&revision)?;
            }
        }
        files.into_iter().try_for_each(|file| self.relocate_file(file, vault))
    }

    pub(crate) fn relocate_file(&mut self, file: Id, vault: Id) -> Result<()> {
        match self.get::<FileRecord>(file)? {
            Some(record) if record.vault != vault => self.stage(&FileRecord { vault, ..record }),
            _ => Ok(()),
        }
    }
}

/// Vrai si autre chose que l'état (favori, archive, corbeille), le coffre et les dates a changé.
fn content_differs(old: &Item, new: &Item) -> bool {
    old.title != new.title
        || old.payload != new.payload
        || old.notes != new.notes
        || old.tags != new.tags
        || old.folder != new.folder
        || old.fields != new.fields
        || old.expires_at != new.expires_at
}

fn date_password(old: &Item, new: &mut Item, now: Millis) {
    if let (Payload::Login(old), Payload::Login(new)) = (&old.payload, &mut new.payload)
        && old.password != new.password
        && old.password_changed_at == new.password_changed_at
    {
        new.password_changed_at = Some(now);
    }
}

/// Les mêmes opérations, chacune dans sa transaction.
impl VaultEngine {
    /// Une entrée.
    pub fn item(&self, id: Id) -> Option<&Item> {
        self.state.item(id)
    }

    /// [`VaultTx::save_item`], seule.
    pub fn save_item(&mut self, item: Item, now: Millis) -> Result<Saved> {
        self.transaction(|tx| tx.save_item(item, now))
    }

    /// [`VaultTx::trash`], seule.
    pub fn trash(&mut self, id: Id, now: Millis) -> Result<()> {
        self.transaction(|tx| tx.trash(id, now))
    }

    /// [`VaultTx::restore`], seule.
    pub fn restore(&mut self, id: Id, now: Millis) -> Result<()> {
        self.transaction(|tx| tx.restore(id, now))
    }

    /// [`VaultTx::archive`], seule.
    pub fn archive(&mut self, id: Id, now: Millis) -> Result<()> {
        self.transaction(|tx| tx.archive(id, now))
    }

    /// [`VaultTx::unarchive`], seule.
    pub fn unarchive(&mut self, id: Id, now: Millis) -> Result<()> {
        self.transaction(|tx| tx.unarchive(id, now))
    }

    /// [`VaultTx::set_favorite`], seule.
    pub fn set_favorite(&mut self, id: Id, favorite: bool, now: Millis) -> Result<()> {
        self.transaction(|tx| tx.set_favorite(id, favorite, now))
    }

    /// [`VaultTx::purge`], seule.
    pub fn purge(&mut self, id: Id) -> Result<()> {
        self.transaction(|tx| tx.purge(id))
    }

    /// [`VaultTx::purge_expired_trash`], seule.
    pub fn purge_expired_trash(&mut self, now: Millis) -> Result<Vec<Id>> {
        self.transaction(|tx| tx.purge_expired_trash(now))
    }

    /// [`VaultTx::duplicate`], seule.
    pub fn duplicate(&mut self, id: Id, now: Millis) -> Result<Id> {
        self.transaction(|tx| tx.duplicate(id, now))
    }

    /// [`VaultTx::move_to`], seule.
    pub fn move_to(&mut self, id: Id, vault: Id, now: Millis) -> Result<()> {
        self.transaction(|tx| tx.move_to(id, vault, now))
    }

    /// [`VaultTx::restore_revision`], seule.
    pub fn restore_revision(&mut self, revision: Id, now: Millis) -> Result<Saved> {
        self.transaction(|tx| tx.restore_revision(revision, now))
    }

    /// Les versions passées d'une entrée, de la plus récente à la plus ancienne.
    pub fn revisions(&self, id: Id) -> Result<Vec<Revision>> {
        self.state.history(id).rev().filter_map(|(_, id)| self.get(id).transpose()).collect()
    }
}
