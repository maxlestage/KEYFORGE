use crate::keys::MasterKeys;
use crate::manifest::KeyDates;
use crate::state::{State, View};
use crate::tx::{Commit, VaultTx, read_plaintext};
use crate::vaults::DEFAULT_VAULT;
use crate::{IntegrityFault, Result, VaultError, codec};
use keyforge_crypto::SymmetricKey;
use keyforge_domain::{Compartment, Id, Millis, Record, RecordKind, Vault};
use keyforge_storage::{SCHEMA_KEY, Store, Table};
use std::collections::BTreeMap;

/// Les coffres ouverts. Le détruire les referme et efface les clés de la mémoire.
pub struct VaultEngine {
    pub(crate) store: Store,
    pub(crate) state: State,
    masters: MasterKeys,
}

/// Ce que [`VaultEngine::verify`] a relu et authentifié.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyReport {
    /// La génération vérifiée.
    pub generation: u64,
    /// Le nombre d'enregistrements de chaque type.
    pub records: BTreeMap<RecordKind, usize>,
    /// Faux si le fichier portait un défaut mineur, que la relecture a réparé.
    pub file_intact: bool,
}

impl VaultEngine {
    /// Crée les coffres dans une base neuve : ses clés de données et un premier coffre,
    /// [`DEFAULT_VAULT`]. Refuse une base qui contient déjà quelque chose.
    ///
    /// `masters` doit être **déjà** rangé durablement hors de la base : une app tuée entre ceci
    /// et le rangement laisserait un coffre que plus rien n'ouvre.
    pub fn create(store: Store, masters: &MasterKeys, now: Millis) -> Result<Self> {
        store.read(|tx| {
            let mut empty = tx.len(Table::Keys)? == 0 && tx.len(Table::Records)? == 0;
            tx.iter::<VaultError>(Table::Meta, |key, _| {
                empty &= key == SCHEMA_KEY.as_bytes();
                Ok(())
            })?;
            if empty { Ok(()) } else { Err(VaultError::AlreadyInitialized) }
        })?;
        let state = State::empty(Id::random(), KeyDates { master: now, data: now });
        let mut engine = VaultEngine { store, state, masters: masters.clone() };
        let mut tx = engine.tx();
        tx.stage_key(Compartment::System, Some(SymmetricKey::random()))?;
        tx.stage_key(Compartment::Identity, Some(SymmetricKey::random()))?;
        tx.put(&Vault::new(DEFAULT_VAULT, now))?;
        tx.commit(Commit { identify: true, ..Commit::default() })?;
        Ok(engine)
    }

    /// Ouvre les coffres : authentifie les clés, le manifeste et **chaque** enregistrement.
    ///
    /// `expected_generation` est la dernière valeur de [`Self::generation`] que l'appelant a
    /// gardée hors de la base (dans le trousseau). Une base plus ancienne est refusée
    /// ([`VaultError::Rollback`]) ; une base plus récente est normale : l'app a pu être tuée
    /// entre l'écriture et la mise à jour du trousseau.
    pub fn open(store: Store, masters: &MasterKeys, expected_generation: Option<u64>) -> Result<Self> {
        let state = State::load(&store, masters)?;
        if let Some(expected) = expected_generation
            && state.generation < expected
        {
            return Err(VaultError::Rollback { found: state.generation, expected });
        }
        Ok(VaultEngine { store, state, masters: masters.clone() })
    }

    /// Ouvre une base plus ancienne que la dernière connue. **Seulement** après
    /// [`VaultError::Rollback`] et l'accord de l'utilisateur : des changements plus récents
    /// peuvent manquer. Tout le reste est vérifié comme par [`Self::open`].
    ///
    /// La base repart d'une génération supérieure à `expected_generation`, écrite aussitôt :
    /// l'avertissement ne revient pas, et c'est l'autre exemplaire, abandonné, qui serait
    /// désormais signalé comme ancien.
    pub fn open_accepting_older(
        store: Store,
        masters: &MasterKeys,
        expected_generation: u64,
    ) -> Result<Self> {
        let mut engine = Self::open(store, masters, None)?;
        if engine.generation() < expected_generation {
            let options = Commit { force: true, above: expected_generation, ..Commit::default() };
            engine.tx().commit(options)?;
        }
        Ok(engine)
    }

    /// Le numéro du dernier changement. À garder hors de la base après chaque écriture, pour
    /// [`Self::open`].
    pub fn generation(&self) -> u64 {
        self.state.generation
    }

    /// L'identifiant de la base, tiré à sa création.
    pub fn database(&self) -> Id {
        self.state.database
    }

    /// Quand les clés ont été renouvelées pour la dernière fois.
    pub fn key_dates(&self) -> KeyDates {
        self.state.dates
    }

    /// Fait plusieurs changements en une transaction : tous, ou aucun. Voir [`VaultTx`].
    ///
    /// Une erreur [`VaultError::Storage`] peut venir de la validation elle-même : la mémoire
    /// garde alors l'état d'avant, la base refuse d'autres écritures, et il faut la rouvrir
    /// pour savoir si le changement, entier dans tous les cas, a atteint le disque.
    pub fn transaction<T, E: From<VaultError>>(
        &mut self,
        body: impl FnOnce(&mut VaultTx<'_>) -> core::result::Result<T, E>,
    ) -> core::result::Result<T, E> {
        let mut tx = self.tx();
        let value = body(&mut tx)?;
        tx.commit(Commit::default())?;
        Ok(value)
    }

    /// Un enregistrement, ou `None` s'il n'existe pas (ou est d'un autre type). Relu sur le
    /// disque et authentifié.
    pub fn get<T: Record>(&self, id: Id) -> Result<Option<T>> {
        match self.state.entry(id) {
            Some(entry) if entry.kind == T::KIND => {
                let (compartment, plaintext) = read_plaintext(&self.store, &self.state, id, entry)?;
                codec::decode(&plaintext, id, compartment).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Tous les enregistrements d'un type, dans l'ordre des identifiants.
    pub fn all<T: Record>(&self) -> Result<Vec<T>> {
        self.state.ids(T::KIND).into_iter().filter_map(|id| self.get(id).transpose()).collect()
    }

    /// Les identifiants des enregistrements d'un type, sans les lire.
    pub fn ids<T: Record>(&self) -> Vec<Id> {
        self.state.ids(T::KIND)
    }

    /// [`VaultTx::put`], seul.
    pub fn put<T: Record>(&mut self, record: &T) -> Result<()> {
        self.transaction(|tx| tx.put(record))
    }

    /// [`VaultTx::remove`], seul.
    pub fn remove<T: Record>(&mut self, id: Id) -> Result<bool> {
        self.transaction(|tx| tx.remove::<T>(id))
    }

    /// Remplace les clés maîtresses : seules les clés de données sont rescellées.
    ///
    /// L'appelant doit avoir rangé durablement les **nouvelles** clés avant d'appeler ceci, et
    /// garder les **anciennes** jusqu'à ce que ceci rende `Ok`. Si l'app est tuée pendant ou
    /// juste après, ou si la base rend une erreur, l'une ou l'autre paire l'ouvre, jamais un
    /// mélange : essayer l'ancienne puis la nouvelle.
    pub fn rotate_master(&mut self, new: &MasterKeys, now: Millis) -> Result<()> {
        self.rotate_master_with(new, now, |_| Ok(()))
    }

    /// [`Self::rotate_master`], avec d'autres changements dans la même transaction (une ligne
    /// de journal).
    pub fn rotate_master_with<E: From<VaultError>>(
        &mut self,
        new: &MasterKeys,
        now: Millis,
        body: impl FnOnce(&mut VaultTx<'_>) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        let mut tx = VaultTx::new(&mut self.store, &mut self.state, new);
        body(&mut tx)?;
        tx.rewrap_keys()?;
        let dates = KeyDates { master: now, ..tx.state.dates };
        tx.commit(Commit { dates: Some(dates), ..Commit::default() })?;
        self.masters = new.clone();
        Ok(())
    }

    /// Renouvelle toutes les clés de données et rescelle chaque enregistrement, en une
    /// transaction. [`Self::compact`] rend ensuite au système la place des anciens scellés.
    pub fn rotate_data_keys(&mut self, now: Millis) -> Result<()> {
        self.rotate_data_keys_with(now, |_| Ok(()))
    }

    /// [`Self::rotate_data_keys`], avec d'autres changements dans la même transaction.
    pub fn rotate_data_keys_with<E: From<VaultError>>(
        &mut self,
        now: Millis,
        body: impl FnOnce(&mut VaultTx<'_>) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        let mut tx = self.tx();
        body(&mut tx)?;
        tx.renew_keys()?;
        let dates = KeyDates { data: now, ..tx.state.dates };
        tx.commit(Commit { dates: Some(dates), ..Commit::default() })?;
        Ok(())
    }

    /// Relit toute la base depuis le disque, authentifie et décode chaque enregistrement,
    /// et compare le résultat à la mémoire.
    pub fn verify(&mut self) -> Result<VerifyReport> {
        let file_intact = self.store.check_integrity()?;
        let read = State::load(&self.store, &self.masters)?;
        let same = read.database == self.state.database
            && read.generation == self.state.generation
            && read.keys_digest() == self.state.keys_digest()
            && read.records_digest() == self.state.records_digest();
        if !same {
            return Err(IntegrityFault::Changed.into());
        }
        let mut records = BTreeMap::new();
        for (id, entry) in read.entries() {
            *records.entry(entry.kind).or_default() += 1;
            let vault = match entry.compartment {
                Compartment::Vault(vault) => read.vault(vault).is_some(),
                Compartment::System | Compartment::Identity => true,
            };
            let parent = match &entry.view {
                View::Revision(revised) => read.item(revised.item).is_some(),
                View::Vault(_) => read.key(Compartment::Vault(id)).is_ok(),
                View::Item(_) | View::None => true,
            };
            if !(vault && parent) {
                return Err(IntegrityFault::Orphan(id).into());
            }
        }
        Ok(VerifyReport { generation: read.generation, records, file_intact })
    }

    /// Rend au système la place des enregistrements effacés ou rescellés.
    pub fn compact(&mut self) -> Result<bool> {
        Ok(self.store.compact()?)
    }

    /// Ferme en rendant l'erreur éventuelle de la base, que `drop` tairait. Les écritures
    /// confirmées sont déjà durables.
    pub fn close(self) -> Result<()> {
        Ok(self.store.close()?)
    }

    fn tx(&mut self) -> VaultTx<'_> {
        VaultTx::new(&mut self.store, &mut self.state, &self.masters)
    }
}

impl core::fmt::Debug for VaultEngine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VaultEngine").field("generation", &self.state.generation).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::Item;
    use keyforge_testkit::{NOW, note};

    /// Une ancienne valeur authentique, du même enregistrement, glissée sous un coffre
    /// ouvert : son sceau est bon, seule l'empreinte gardée en mémoire la trahit.
    #[test]
    fn valeur_vieillie_sous_un_coffre_ouvert() {
        let masters = MasterKeys::random();
        let mut engine = VaultEngine::create(Store::in_memory().unwrap(), &masters, NOW).unwrap();
        let mut item = note(engine.vaults()[0].id, "Note", "ancienne");
        engine.put(&item).unwrap();
        let read = |store: &Store| store.read(|tx| tx.get(Table::Records, item.id.as_bytes())).unwrap();
        let old = read(&engine.store).unwrap();
        item.title = "Nouvelle".into();
        engine.put(&item).unwrap();
        engine.store.write(|tx| tx.put(Table::Records, item.id.as_bytes(), &old)).unwrap();
        let changed = |error| matches!(error, VaultError::Integrity(IntegrityFault::Changed));
        assert!(changed(engine.get::<Item>(item.id).unwrap_err()));
        assert!(changed(engine.transaction(|tx| tx.get::<Item>(item.id)).unwrap_err()));
        assert!(changed(engine.rotate_data_keys(NOW).unwrap_err()), "jamais rescellée");
        assert!(engine.verify().is_err());
        // Un enregistrement disparu se voit de même.
        engine.store.write(|tx| tx.delete(Table::Records, item.id.as_bytes())).unwrap();
        assert!(changed(engine.get::<Item>(item.id).unwrap_err()));
    }
}
