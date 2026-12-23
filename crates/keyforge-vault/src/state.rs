//! Ce que le coffre ouvert garde en mémoire : un index de tous les enregistrements, les
//! entrées et les coffres en clair.

use crate::codec::{self, compartment_bytes};
use crate::keys::{DataKey, MasterKeys};
use crate::manifest::{KeyDates, Manifest};
use crate::search::SearchText;
use crate::{IntegrityFault, Result, VaultError};
use keyforge_crypto::{Sha256Hasher, SymmetricKey, sha256};
use keyforge_domain::{Compartment, Id, Item, Millis, Payload, RecordKind, Revision, Vault};
use keyforge_storage::{Store, Table};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) const DATABASE_KEY: &str = "database";
pub(crate) const MANIFEST_KEY: &str = "manifest";

/// Un enregistrement connu.
#[derive(Debug)]
pub(crate) struct Entry {
    pub(crate) kind: RecordKind,
    pub(crate) compartment: Compartment,
    /// SHA-256 de la valeur rangée dans la base.
    pub(crate) digest: [u8; 32],
    pub(crate) view: View,
}

/// Ce qui en est gardé en clair.
#[derive(Debug)]
pub(crate) enum View {
    Vault(Vault),
    Item(Box<IndexedItem>),
    Revision(Revised),
    /// Le reste est relu à la demande : moins de secrets en mémoire.
    None,
}

#[derive(Debug)]
pub(crate) struct IndexedItem {
    pub(crate) item: Item,
    pub(crate) text: SearchText,
}

/// D'une version passée, seulement de quoi la retrouver.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Revised {
    pub(crate) item: Id,
    pub(crate) replaced_at: Millis,
    pub(crate) file: Option<Id>,
}

impl Revised {
    pub(crate) fn of(revision: &Revision) -> Self {
        Revised {
            item: revision.item.id,
            replaced_at: revision.replaced_at,
            file: file_of(&revision.item.payload),
        }
    }
}

impl View {
    pub(crate) fn item(item: Item) -> Self {
        let text = SearchText::of(&item);
        View::Item(Box::new(IndexedItem { item, text }))
    }

    /// Un enregistrement décodé pour vérification, dont rien n'est gardé.
    pub(crate) fn none<T>(_checked: T) -> Self {
        View::None
    }

    /// Le fichier que cet enregistrement cite.
    pub(crate) fn file(&self) -> Option<Id> {
        match self {
            View::Item(indexed) => file_of(&indexed.item.payload),
            View::Revision(revised) => revised.file,
            View::Vault(_) | View::None => None,
        }
    }
}

pub(crate) fn file_of(payload: &Payload) -> Option<Id> {
    match payload {
        Payload::Document(document) => Some(document.file),
        _ => None,
    }
}

#[derive(Debug)]
pub(crate) struct State {
    pub(crate) database: Id,
    pub(crate) generation: u64,
    pub(crate) dates: KeyDates,
    keys: BTreeMap<Compartment, DataKey>,
    entries: BTreeMap<Id, Entry>,
    /// Les versions de chaque entrée, de la plus ancienne à la plus récente.
    history: HashMap<Id, BTreeSet<(Millis, Id)>>,
    /// Les entrées et versions qui citent chaque fichier.
    file_users: HashMap<Id, BTreeSet<Id>>,
}

impl State {
    pub(crate) fn empty(database: Id, dates: KeyDates) -> Self {
        State {
            database,
            generation: 0,
            dates,
            keys: BTreeMap::new(),
            entries: BTreeMap::new(),
            history: HashMap::new(),
            file_users: HashMap::new(),
        }
    }

    /// Lit, authentifie et décode toute la base.
    pub(crate) fn load(store: &Store, masters: &MasterKeys) -> Result<Self> {
        store.read(|tx| {
            let Some(database) = tx.get(Table::Meta, DATABASE_KEY.as_bytes())? else {
                let blank = tx.len(Table::Keys)? == 0
                    && tx.len(Table::Records)? == 0
                    && tx.get(Table::Meta, MANIFEST_KEY.as_bytes())?.is_none();
                // Sans identifiant mais avec des données : quelqu'un l'a retiré.
                return Err(if blank { VaultError::NotInitialized } else { IntegrityFault::Manifest.into() });
            };
            let database: [u8; 16] = database.try_into().map_err(|_| IntegrityFault::Manifest)?;
            let mut state = State::empty(Id::from_bytes(database), KeyDates::default());

            // 1. Les clés de données. « system » d'abord : elle dit si la clé maîtresse est la
            // bonne, avant tout autre diagnostic.
            let mut wrapped = BTreeMap::new();
            tx.iter::<VaultError>(Table::Keys, |key, value| {
                let compartment = codec::parse_compartment(key).ok_or(IntegrityFault::Keys)?;
                wrapped.insert(compartment, value.to_vec());
                Ok(())
            })?;
            for (compartment, wrong) in [
                (Compartment::System, VaultError::WrongMasterKey),
                (Compartment::Identity, VaultError::WrongIdentityKey),
            ] {
                let value = wrapped.remove(&compartment).ok_or(IntegrityFault::Keys)?;
                let key = masters.unwrap(state.database, compartment, &value).map_err(|_| wrong)?;
                state.keys.insert(compartment, key);
            }
            for (compartment, value) in wrapped {
                let key =
                    masters.unwrap(state.database, compartment, &value).map_err(|_| IntegrityFault::Keys)?;
                state.keys.insert(compartment, key);
            }

            // 2. Le manifeste, contre l'empreinte de chaque valeur, avant d'en décoder aucune.
            let sealed = tx.get(Table::Meta, MANIFEST_KEY.as_bytes())?.ok_or(IntegrityFault::Manifest)?;
            let manifest = Manifest::open(state.key(Compartment::System)?, state.database, &sealed)?;
            let mut digests = BTreeMap::new();
            tx.iter::<VaultError>(Table::Records, |key, value| {
                digests.insert(record_id(key)?, sha256(value));
                Ok(())
            })?;
            manifest.check(&state, &digests)?;

            // 3. Le contenu.
            tx.iter::<VaultError>(Table::Records, |key, value| {
                let id = record_id(key)?;
                let (compartment, plaintext) = state.open(id, value)?;
                let (kind, view) = codec::view(&plaintext, id, compartment, false)?;
                let digest = digests.get(&id).copied().ok_or(IntegrityFault::Changed)?;
                state.replace(id, Some(Entry { kind, compartment, digest, view }));
                Ok(())
            })?;
            state.generation = manifest.generation;
            state.dates = manifest.dates;
            Ok(state)
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (Id, &Entry)> {
        self.entries.iter().map(|(id, entry)| (*id, entry))
    }

    pub(crate) fn entry(&self, id: Id) -> Option<&Entry> {
        self.entries.get(&id)
    }

    /// Les identifiants des enregistrements d'un type.
    pub(crate) fn ids(&self, kind: RecordKind) -> Vec<Id> {
        self.entries().filter(|(_, entry)| entry.kind == kind).map(|(id, _)| id).collect()
    }

    pub(crate) fn vaults(&self) -> impl Iterator<Item = &Vault> {
        self.entries.values().filter_map(|entry| match &entry.view {
            View::Vault(vault) => Some(vault),
            _ => None,
        })
    }

    pub(crate) fn vault(&self, id: Id) -> Option<&Vault> {
        match &self.entries.get(&id)?.view {
            View::Vault(vault) => Some(vault),
            _ => None,
        }
    }

    pub(crate) fn indexed_items(&self) -> impl Iterator<Item = &IndexedItem> {
        self.entries.values().filter_map(|entry| match &entry.view {
            View::Item(indexed) => Some(indexed.as_ref()),
            _ => None,
        })
    }

    pub(crate) fn item(&self, id: Id) -> Option<&Item> {
        match &self.entries.get(&id)?.view {
            View::Item(indexed) => Some(&indexed.item),
            _ => None,
        }
    }

    /// Les versions d'une entrée, de la plus ancienne à la plus récente.
    pub(crate) fn history(&self, item: Id) -> impl DoubleEndedIterator<Item = (Millis, Id)> {
        self.history.get(&item).into_iter().flatten().copied()
    }

    /// Les entrées et versions qui citent un fichier.
    pub(crate) fn file_users(&self, file: Id) -> impl Iterator<Item = Id> {
        self.file_users.get(&file).into_iter().flatten().copied()
    }

    /// Remplace (ou retire) un enregistrement et rend l'ancien, index secondaires compris :
    /// remettre l'ancien ramène exactement l'état d'avant.
    pub(crate) fn replace(&mut self, id: Id, entry: Option<Entry>) -> Option<Entry> {
        let new = entry.as_ref().map(|entry| (history_key(id, &entry.view), entry.view.file()));
        let old = match entry {
            Some(entry) => self.entries.insert(id, entry),
            None => self.entries.remove(&id),
        };
        if let Some(old) = &old {
            if let Some((item, at)) = history_key(id, &old.view) {
                unlink(&mut self.history, item, &at);
            }
            if let Some(file) = old.view.file() {
                unlink(&mut self.file_users, file, &id);
            }
        }
        if let Some((revision, file)) = new {
            if let Some((item, at)) = revision {
                self.history.entry(item).or_default().insert(at);
            }
            if let Some(file) = file {
                self.file_users.entry(file).or_default().insert(id);
            }
        }
        old
    }

    /// Change la seule empreinte d'un enregistrement (rescellé à contenu égal) ; rend l'ancienne.
    pub(crate) fn replace_digest(&mut self, id: Id, digest: [u8; 32]) -> Option<[u8; 32]> {
        self.entries.get_mut(&id).map(|entry| core::mem::replace(&mut entry.digest, digest))
    }

    pub(crate) fn key(&self, compartment: Compartment) -> Result<&SymmetricKey> {
        self.keys.get(&compartment).map(|data| &data.key).ok_or(match compartment {
            Compartment::Vault(_) => VaultError::VaultNotFound,
            Compartment::System | Compartment::Identity => IntegrityFault::Keys.into(),
        })
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = (Compartment, &DataKey)> {
        self.keys.iter().map(|(compartment, key)| (*compartment, key))
    }

    pub(crate) fn replace_key(&mut self, compartment: Compartment, key: Option<DataKey>) -> Option<DataKey> {
        match key {
            Some(key) => self.keys.insert(compartment, key),
            None => self.keys.remove(&compartment),
        }
    }

    /// Ouvre une valeur avec la clé de son compartiment.
    pub(crate) fn open(&self, id: Id, value: &[u8]) -> Result<(Compartment, zeroize::Zeroizing<Vec<u8>>)> {
        codec::open(|compartment| self.keys.get(&compartment).map(|data| &data.key), self.database, id, value)
    }

    /// SHA-256 de la suite triée des `uuid ‖ SHA-256(valeur)`. Les empreintes viennent de la
    /// mémoire : écrire une entrée ne relit pas la base.
    pub(crate) fn records_digest(&self) -> [u8; 32] {
        digest_records(self.entries.iter().map(|(id, entry)| (id, &entry.digest)))
    }

    /// SHA-256 de la suite triée des `compartiment ‖ SHA-256(clé enveloppée)`.
    pub(crate) fn keys_digest(&self) -> [u8; 32] {
        let sorted: BTreeMap<Vec<u8>, &[u8; 32]> = self
            .keys
            .iter()
            .map(|(compartment, data)| (compartment_bytes(*compartment), &data.digest))
            .collect();
        let mut hasher = Sha256Hasher::new();
        for (compartment, digest) in sorted {
            hasher.update(&compartment);
            hasher.update(digest);
        }
        hasher.finalize()
    }
}

/// `records` : les identifiants dans l'ordre croissant, avec l'empreinte de chaque valeur.
pub(crate) fn digest_records<'a>(records: impl Iterator<Item = (&'a Id, &'a [u8; 32])>) -> [u8; 32] {
    let mut hasher = Sha256Hasher::new();
    for (id, digest) in records {
        hasher.update(id.as_bytes());
        hasher.update(digest);
    }
    hasher.finalize()
}

fn record_id(key: &[u8]) -> Result<Id> {
    Ok(key.try_into().map(Id::from_bytes).map_err(|_| IntegrityFault::Records)?)
}

fn history_key(id: Id, view: &View) -> Option<(Id, (Millis, Id))> {
    match view {
        View::Revision(revised) => Some((revised.item, (revised.replaced_at, id))),
        _ => None,
    }
}

fn unlink<T: Ord>(index: &mut HashMap<Id, BTreeSet<T>>, key: Id, value: &T) {
    if let Some(set) = index.get_mut(&key) {
        set.remove(value);
        if set.is_empty() {
            index.remove(&key);
        }
    }
}
