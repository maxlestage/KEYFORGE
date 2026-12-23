use crate::codec::{self, compartment_bytes};
use crate::keys::{DataKey, MasterKeys};
use crate::manifest::{KeyDates, Manifest};
use crate::state::{DATABASE_KEY, Entry, MANIFEST_KEY, State, View};
use crate::{IntegrityFault, Result, VaultError};
use keyforge_crypto::{SymmetricKey, sha256};
use keyforge_domain::{Compartment, DomainError, Id, Item, Project, Record, RecordKind, Vault};
use keyforge_storage::{Store, Table};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

/// Plusieurs changements en une transaction ([`crate::VaultEngine::transaction`]).
///
/// Les lectures voient les changements déjà demandés. Chaque méthode est elle-même entière ou
/// nulle : après une erreur, la transaction est comme avant l'appel et peut continuer. Rien
/// n'atteint le disque avant la fin ; si la validation échoue, si la fermeture rend une
/// erreur ou panique, la mémoire revient à l'état d'avant.
pub struct VaultTx<'a> {
    store: &'a mut Store,
    pub(crate) state: &'a mut State,
    masters: &'a MasterKeys,
    /// Les valeurs à écrire (`None` : à retirer).
    records: BTreeMap<Id, Option<Vec<u8>>>,
    keys: BTreeMap<Compartment, Option<Vec<u8>>>,
    journal: Vec<Undo>,
}

/// Ce qu'une transaction a fait disparaître ([`VaultTx::removed`]), tel que c'était avant elle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removed {
    /// Les coffres.
    pub vaults: Vec<Vault>,
    /// Les entrées, dont celles des coffres supprimés.
    pub items: Vec<Item>,
    /// Les projets.
    pub projects: Vec<Project>,
}

/// De quoi défaire un changement : ce qu'il a remplacé, en mémoire et parmi les écritures
/// en attente (`None` : il n'y en avait pas).
enum Undo {
    Record { id: Id, entry: Option<Entry>, pending: Option<Option<Vec<u8>>> },
    Digest { id: Id, digest: [u8; 32], pending: Option<Option<Vec<u8>>> },
    Key { compartment: Compartment, key: Option<DataKey>, pending: Option<Option<Vec<u8>>> },
}

/// Les cas particuliers d'une validation.
#[derive(Default)]
pub(crate) struct Commit {
    /// Écrire même sans changement.
    pub(crate) force: bool,
    /// La prochaine génération sera supérieure à celle-ci.
    pub(crate) above: u64,
    /// Écrire aussi l'identifiant de la base (à la création).
    pub(crate) identify: bool,
    /// De nouvelles dates de clés.
    pub(crate) dates: Option<KeyDates>,
}

impl Removed {
    /// Vrai si rien n'a disparu.
    pub fn is_empty(&self) -> bool {
        self.vaults.is_empty() && self.items.is_empty() && self.projects.is_empty()
    }
}

impl<'a> VaultTx<'a> {
    pub(crate) fn new(store: &'a mut Store, state: &'a mut State, masters: &'a MasterKeys) -> Self {
        VaultTx {
            store,
            state,
            masters,
            records: BTreeMap::new(),
            keys: BTreeMap::new(),
            journal: Vec::new(),
        }
    }

    /// Un enregistrement, ou `None` s'il n'existe pas (ou est d'un autre type).
    pub fn get<T: Record>(&self, id: Id) -> Result<Option<T>> {
        match self.state.entry(id) {
            Some(entry) if entry.kind == T::KIND => {
                let (compartment, plaintext) = self.plaintext(id)?;
                codec::decode(&plaintext, id, compartment).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Tous les enregistrements d'un type, dans l'ordre des identifiants.
    pub fn all<T: Record>(&self) -> Result<Vec<T>> {
        self.state.ids(T::KIND).into_iter().filter_map(|id| self.get(id).transpose()).collect()
    }

    /// Une entrée.
    pub fn item(&self, id: Id) -> Option<&Item> {
        self.state.item(id)
    }

    /// Un coffre.
    pub fn vault(&self, id: Id) -> Option<&Vault> {
        self.state.vault(id)
    }

    /// Les coffres, les entrées et les projets qui existaient avant la transaction et n'existent
    /// plus, quelle que soit l'opération qui les a retirés. Ce qu'elle a créé puis effacé, ou effacé
    /// puis remis, n'y est pas.
    pub fn removed(&self) -> Result<Removed> {
        let mut removed = Removed::default();
        let mut seen = BTreeSet::new();
        for undo in &self.journal {
            // Le premier passage sur un enregistrement est celui qui a remplacé l'état d'avant.
            let Undo::Record { id, entry, .. } = undo else { continue };
            let (true, Some(old), None) = (seen.insert(*id), entry, self.state.entry(*id)) else { continue };
            match (&old.view, old.kind) {
                (View::Vault(vault), _) => removed.vaults.push(vault.clone()),
                (View::Item(indexed), _) => removed.items.push(indexed.item.clone()),
                (_, RecordKind::Project) => {
                    let (compartment, plaintext) = read_plaintext(self.store, self.state, *id, old)?;
                    removed.projects.push(codec::decode(&plaintext, *id, compartment)?);
                }
                _ => {}
            }
        }
        Ok(removed)
    }

    /// Écrit un enregistrement tel quel, à la place de l'ancien s'il existe. Pour une entrée,
    /// préférer [`Self::save_item`], qui garde l'ancienne version ; `put` sert aux
    /// restaurations et aux imports.
    ///
    /// L'ordre compte : un coffre avant ses entrées, une entrée avant ses versions. Un coffre
    /// neuf reçoit sa clé de données. Une entrée qui change de coffre emmène ses versions et
    /// ses fichiers. Un fichier que plus rien ne cite est retiré, mais seulement à la fin de
    /// la transaction : ranger d'abord l'entrée qui le remplace, puis l'ancienne parmi les
    /// versions, ne le perd pas.
    pub fn put<T: Record>(&mut self, record: &T) -> Result<()> {
        record.validate()?;
        self.atomic(|tx| {
            let id = record.id();
            if let Compartment::Vault(vault) = record.compartment() {
                tx.state.vault(vault).ok_or(VaultError::VaultNotFound)?;
            }
            match T::KIND {
                RecordKind::Vault if tx.state.entry(id).is_none() => {
                    tx.stage_key(Compartment::Vault(id), Some(SymmetricKey::random()))?;
                    tx.stage(record)
                }
                RecordKind::Item => tx.put_item(record, id),
                RecordKind::Revision => tx.put_revision(record, id),
                _ => tx.stage(record),
            }
        })
    }

    /// Retire un enregistrement. Rend faux s'il n'existait pas (ou est d'un autre type).
    ///
    /// Retirer un coffre ou une entrée retire ce qui en dépend ([`Self::delete_vault`],
    /// [`Self::purge`]). Un fichier encore cité par une entrée est gardé
    /// ([`VaultError::FileInUse`]) : sa clé perdue, il serait illisible à jamais.
    pub fn remove<T: Record>(&mut self, id: Id) -> Result<bool> {
        if self.state.entry(id).is_none_or(|entry| entry.kind != T::KIND) {
            return Ok(false);
        }
        match T::KIND {
            RecordKind::Vault => self.delete_vault(id)?,
            RecordKind::Item => self.purge(id)?,
            RecordKind::File if self.state.file_users(id).next().is_some() => {
                return Err(VaultError::FileInUse);
            }
            _ => self.stage_removal(id),
        }
        Ok(true)
    }

    /// Exécute `body` ; s'il échoue, défait ce qu'il a fait et rien d'autre.
    pub(crate) fn atomic<T>(&mut self, body: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mark = self.journal.len();
        let result = body(self);
        if result.is_err() {
            self.rollback_to(mark);
        }
        result
    }

    /// Relit, scelle et met en attente un enregistrement. Ne vérifie pas les règles métier :
    /// une entrée écrite sous des règles plus souples doit pouvoir changer de coffre ou aller
    /// à la corbeille.
    pub(crate) fn stage<T: Record>(&mut self, record: &T) -> Result<()> {
        let (id, compartment) = (record.id(), record.compartment());
        if self.state.entry(id).is_some_and(|entry| entry.kind != T::KIND) {
            return Err(VaultError::KindConflict);
        }
        let plaintext = codec::encode(record)?;
        let (kind, view) = codec::view(&plaintext, id, compartment, true)?;
        let key = self.state.key(compartment)?;
        let value = codec::seal(key, self.state.database, compartment, id, &plaintext)?;
        let entry = Entry { kind, compartment, digest: sha256(&value), view };
        self.replace(id, Some((entry, value)));
        Ok(())
    }

    pub(crate) fn stage_removal(&mut self, id: Id) {
        self.replace(id, None);
    }

    fn replace(&mut self, id: Id, new: Option<(Entry, Vec<u8>)>) {
        let (entry, value) = new.unzip();
        let entry = self.state.replace(id, entry);
        let pending = self.records.insert(id, value);
        self.journal.push(Undo::Record { id, entry, pending });
    }

    /// Pose (ou retire) la clé de données d'un compartiment. Les enregistrements qu'elle
    /// protège sont l'affaire de l'appelant.
    pub(crate) fn stage_key(&mut self, compartment: Compartment, key: Option<SymmetricKey>) -> Result<()> {
        let (key, value) = match key {
            Some(key) => {
                let wrapped = self.masters.wrap(self.state.database, compartment, &key)?;
                // Relue avant d'être écrite : tout le compartiment en dépend.
                let data = self.masters.unwrap(self.state.database, compartment, &wrapped)?;
                if data.key != key {
                    return Err(VaultError::Encoding);
                }
                (Some(data), Some(wrapped))
            }
            None => (None, None),
        };
        let key = self.state.replace_key(compartment, key);
        let pending = self.keys.insert(compartment, value);
        self.journal.push(Undo::Key { compartment, key, pending });
        Ok(())
    }

    /// Enveloppe de nouveau chaque clé de données, sans en changer.
    pub(crate) fn rewrap_keys(&mut self) -> Result<()> {
        let keys: Vec<_> = self.state.keys().map(|(at, data)| (at, data.key.clone())).collect();
        keys.into_iter().try_for_each(|(compartment, key)| self.stage_key(compartment, Some(key)))
    }

    /// Renouvelle chaque clé de données et rescelle chaque enregistrement.
    pub(crate) fn renew_keys(&mut self) -> Result<()> {
        let fresh: BTreeMap<Compartment, SymmetricKey> =
            self.state.keys().map(|(compartment, _)| (compartment, SymmetricKey::random())).collect();
        let ids: Vec<Id> = self.state.entries().map(|(id, _)| id).collect();
        for id in ids {
            let (compartment, plaintext) = self.plaintext(id)?;
            let key = fresh.get(&compartment).ok_or(IntegrityFault::Keys)?;
            let value = codec::seal(key, self.state.database, compartment, id, &plaintext)?;
            if let Some(digest) = self.state.replace_digest(id, sha256(&value)) {
                let pending = self.records.insert(id, Some(value));
                self.journal.push(Undo::Digest { id, digest, pending });
            }
        }
        // En dernier : la boucle lit avec les anciennes clés.
        fresh.into_iter().try_for_each(|(compartment, key)| self.stage_key(compartment, Some(key)))
    }

    /// Le clair d'un enregistrement connu, écritures en attente comprises.
    fn plaintext(&self, id: Id) -> Result<(Compartment, Zeroizing<Vec<u8>>)> {
        let entry = self.state.entry(id).ok_or(VaultError::NotFound)?;
        match self.records.get(&id) {
            Some(Some(value)) => self.state.open(id, value),
            Some(None) => Err(VaultError::NotFound),
            None => read_plaintext(self.store, self.state, id, entry),
        }
    }

    /// Écrit tout, avec un nouveau manifeste, en une transaction de la base.
    pub(crate) fn commit(mut self, options: Commit) -> Result<()> {
        if self.journal.is_empty() && !options.force {
            return Ok(());
        }
        self.release_files();
        let last = self.state.generation.max(options.above);
        let generation = last.checked_add(1).ok_or(VaultError::GenerationExhausted)?;
        let dates = options.dates.unwrap_or(self.state.dates);
        let database = self.state.database;
        let manifest = Manifest::of(self.state, generation, dates);
        let manifest = manifest.seal(self.state.key(Compartment::System)?, database)?;
        let (keys, records) = (&self.keys, &self.records);
        self.store.write::<_, VaultError>(|tx| {
            if options.identify {
                tx.put(Table::Meta, DATABASE_KEY.as_bytes(), database.as_bytes())?;
            }
            for (compartment, value) in keys {
                let key = compartment_bytes(*compartment);
                match value {
                    Some(value) => tx.put(Table::Keys, &key, value)?,
                    None => drop(tx.delete(Table::Keys, &key)?),
                }
            }
            for (id, value) in records {
                match value {
                    Some(value) => tx.put(Table::Records, id.as_bytes(), value)?,
                    None => drop(tx.delete(Table::Records, id.as_bytes())?),
                }
            }
            tx.put(Table::Meta, MANIFEST_KEY.as_bytes(), &manifest)?;
            Ok(())
        })?;
        // Seulement maintenant : une erreur plus haut laisse `drop` tout défaire.
        self.journal.clear();
        self.state.generation = generation;
        self.state.dates = dates;
        Ok(())
    }

    /// Retire les fichiers que cette transaction a laissés sans entrée ni version pour les
    /// citer. Leur clé disparaît avec eux ; leur contenu chiffré est effacé du disque par
    /// `keyforge-files`.
    ///
    /// Seulement à la fin : une restauration remplace une entrée **puis** range l'ancienne
    /// parmi les versions. Entre les deux, plus rien ne cite son fichier, qu'il faut garder.
    fn release_files(&mut self) {
        let dropped: BTreeSet<Id> = self
            .journal
            .iter()
            .filter_map(|undo| match undo {
                Undo::Record { entry: Some(old), .. } => old.view.file(),
                _ => None,
            })
            .collect();
        for file in dropped {
            let known = self.state.entry(file).is_some_and(|entry| entry.kind == RecordKind::File);
            if known && self.state.file_users(file).next().is_none() {
                self.stage_removal(file);
            }
        }
    }

    fn rollback_to(&mut self, mark: usize) {
        fn restore<K: Ord>(map: &mut BTreeMap<K, Option<Vec<u8>>>, key: K, old: Option<Option<Vec<u8>>>) {
            match old {
                Some(value) => drop(map.insert(key, value)),
                None => drop(map.remove(&key)),
            }
        }
        while self.journal.len() > mark {
            match self.journal.pop() {
                Some(Undo::Record { id, entry, pending }) => {
                    self.state.replace(id, entry);
                    restore(&mut self.records, id, pending);
                }
                Some(Undo::Digest { id, digest, pending }) => {
                    self.state.replace_digest(id, digest);
                    restore(&mut self.records, id, pending);
                }
                Some(Undo::Key { compartment, key, pending }) => {
                    self.state.replace_key(compartment, key);
                    restore(&mut self.keys, compartment, pending);
                }
                None => break,
            }
        }
    }

    fn put_item<T: Record>(&mut self, record: &T, id: Id) -> Result<()> {
        if let (Some(item), Compartment::Vault(vault)) = (self.state.item(id), record.compartment())
            && item.vault != vault
        {
            self.relocate(id, vault)?;
        }
        self.stage(record)
    }

    fn put_revision<T: Record>(&mut self, record: &T, id: Id) -> Result<()> {
        self.stage(record)?;
        let parent = match self.state.entry(id).map(|entry| &entry.view) {
            Some(View::Revision(revised)) => revised.item,
            _ => return Err(DomainError::Invalid("version").into()),
        };
        let item = self.state.item(parent).ok_or(VaultError::NotFound)?;
        if Compartment::Vault(item.vault) != record.compartment() {
            return Err(VaultError::RevisionMismatch);
        }
        self.prune_history(parent);
        Ok(())
    }
}

impl Drop for VaultTx<'_> {
    fn drop(&mut self) {
        // Validation échouée, erreur ou panique de l'appelant : la mémoire revient à l'état
        // d'avant. Après une validation réussie, le journal est vide.
        self.rollback_to(0);
    }
}

impl core::fmt::Debug for VaultTx<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VaultTx").field("changes", &self.journal.len()).finish_non_exhaustive()
    }
}

/// Lit un enregistrement sur le disque et vérifie que sa valeur est bien celle attestée.
pub(crate) fn read_plaintext(
    store: &Store,
    state: &State,
    id: Id,
    entry: &Entry,
) -> Result<(Compartment, Zeroizing<Vec<u8>>)> {
    let value = store.read(|tx| tx.get(Table::Records, id.as_bytes()))?;
    match value {
        Some(value) if sha256(&value) == entry.digest => state.open(id, &value),
        _ => Err(IntegrityFault::Changed.into()),
    }
}
