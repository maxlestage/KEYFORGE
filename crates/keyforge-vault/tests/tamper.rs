//! Un adversaire qui écrit dans la base sans avoir les clés : tout écart est refusé.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use keyforge_domain::*;
use keyforge_storage::{SCHEMA_KEY, StorageError, Store, Table};
use keyforge_testkit::NOW;
use keyforge_vault::{Result, *};
use std::collections::BTreeMap;
use std::path::PathBuf;

type Raw = BTreeMap<Vec<u8>, Vec<u8>>;

struct Bench {
    _dir: tempfile::TempDir,
    path: PathBuf,
    masters: MasterKeys,
    generation: u64,
    /// Les tables avant et après une modification de chaque enregistrement.
    old: [Raw; 3],
    new: [Raw; 3],
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keyforge.redb");
        let masters = MasterKeys::random();
        let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
        populate(&mut engine);
        drop(engine);
        let snapshot = || {
            let store = Store::open(&path).unwrap();
            Table::ALL.map(|table| raw(&store, table))
        };
        let old = snapshot();
        let mut engine = VaultEngine::open(Store::open(&path).unwrap(), &masters, None).unwrap();
        // Rescelle tout : chaque valeur change, à contenu égal, sous les mêmes clés.
        rewrite_everything(&mut engine);
        let generation = engine.generation();
        drop(engine);
        let new = snapshot();
        Bench { _dir: dir, path, masters, generation, old, new }
    }

    /// Écrit ces tables et tente l'ouverture.
    fn open(&self, tables: &[Raw; 3]) -> Result<VaultEngine> {
        let mut store = Store::open(&self.path).unwrap();
        for (table, content) in Table::ALL.into_iter().zip(tables) {
            set_raw(&mut store, table, content);
        }
        VaultEngine::open(store, &self.masters, Some(self.generation))
    }

    fn refused(&self, tables: &[Raw; 3], what: &str) -> VaultError {
        match self.open(tables) {
            Ok(_) => panic!("accepté : {what}"),
            Err(error) => error,
        }
    }
}

fn rewrite_everything(engine: &mut VaultEngine) {
    fn all<T: Record>(tx: &mut VaultTx<'_>) -> Result<()> {
        tx.all::<T>()?.iter().try_for_each(|record| tx.put(record))
    }
    engine
        .transaction(|tx| {
            all::<Vault>(tx)?;
            all::<Item>(tx)?;
            all::<Revision>(tx)?;
            all::<Identity>(tx)?;
            all::<KeyMaterial>(tx)?;
            all::<Contact>(tx)?;
            all::<ShareSession>(tx)?;
            all::<Event>(tx)?;
            all::<BackupRecord>(tx)?;
            all::<FileRecord>(tx)?;
            all::<Project>(tx)
        })
        .unwrap();
}

const META: usize = 0;
const KEYS: usize = 1;
const RECORDS: usize = 2;

#[test]
fn chaque_enregistrement_retire_echange_ou_vieilli() {
    let bench = Bench::new();
    assert!(bench.open(&bench.new).is_ok());
    let ids: Vec<Vec<u8>> = bench.new[RECORDS].keys().cloned().collect();
    assert!(ids.len() >= 14);
    let expect = |tables: &[Raw; 3], what: &str| {
        let error = bench.refused(tables, what);
        assert!(matches!(error, VaultError::Integrity(IntegrityFault::Records)), "{what} : {error:?}");
    };
    for (i, id) in ids.iter().enumerate() {
        let mut tables = bench.new.clone();
        tables[RECORDS].remove(id);
        expect(&tables, "retiré");

        let mut tables = bench.new.clone();
        assert_ne!(bench.old[RECORDS][id], bench.new[RECORDS][id]);
        tables[RECORDS].insert(id.clone(), bench.old[RECORDS][id].clone());
        expect(&tables, "remplacé par une ancienne valeur");

        let other = &ids[(i + 1) % ids.len()];
        let mut tables = bench.new.clone();
        tables[RECORDS].insert(id.clone(), bench.new[RECORDS][other].clone());
        tables[RECORDS].insert(other.clone(), bench.new[RECORDS][id].clone());
        expect(&tables, "échangé");

        let mut tables = bench.new.clone();
        tables[RECORDS].insert(vec![i as u8; 16], bench.new[RECORDS][id].clone());
        expect(&tables, "ajouté");

        for at in [0, 5, bench.new[RECORDS][id].len() - 1] {
            let mut tables = bench.new.clone();
            tables[RECORDS].get_mut(id).unwrap()[at] ^= 1;
            expect(&tables, "un bit changé");
        }
        let mut tables = bench.new.clone();
        tables[RECORDS].insert(id.clone(), Vec::new());
        expect(&tables, "vidé");
    }
    assert!(bench.open(&bench.new).is_ok(), "rien d'irréversible");
}

#[test]
fn chaque_cle_de_donnees() {
    let bench = Bench::new();
    let mut engine = bench.open(&bench.new).unwrap();
    engine.rotate_data_keys(later(1)).unwrap();
    drop(engine);
    let rotated = {
        let store = Store::open(&bench.path).unwrap();
        Table::ALL.map(|table| raw(&store, table))
    };
    assert_eq!(rotated[KEYS].len(), 4);
    let ids: Vec<Vec<u8>> = rotated[KEYS].keys().cloned().collect();
    for (i, id) in ids.iter().enumerate() {
        let mut tables = rotated.clone();
        tables[KEYS].remove(id);
        assert!(matches!(bench.refused(&tables, "clé retirée"), VaultError::Integrity(IntegrityFault::Keys)));
        let mut tables = rotated.clone();
        tables[KEYS].insert(id.clone(), bench.new[KEYS][id].clone());
        let error = bench.refused(&tables, "ancienne clé");
        assert!(matches!(error, VaultError::Integrity(_)), "{error:?}");
        let mut tables = rotated.clone();
        tables[KEYS].insert(id.clone(), rotated[KEYS][&ids[(i + 1) % ids.len()]].clone());
        bench.refused(&tables, "clé d'un autre compartiment");
    }
    let mut tables = rotated.clone();
    tables[KEYS].insert([&[2][..], &[7; 16]].concat(), rotated[KEYS][&ids[0]].clone());
    assert!(matches!(bench.refused(&tables, "clé ajoutée"), VaultError::Integrity(IntegrityFault::Keys)));
    let mut tables = rotated.clone();
    tables[KEYS].insert(vec![9], vec![1]);
    assert!(matches!(bench.refused(&tables, "clé étrangère"), VaultError::Integrity(IntegrityFault::Keys)));
    assert!(bench.open(&rotated).is_ok());
}

#[test]
fn cle_d_un_coffre_vide_vieillie() {
    // Sans enregistrement qui la trahisse, seul le manifeste peut le voir.
    let bench = Bench::new();
    let mut engine = bench.open(&bench.new).unwrap();
    let empty = engine.create_vault("Vide", NOW).unwrap().id;
    drop(engine);
    let key = [&[2][..], empty.as_bytes()].concat();
    let before = raw(&Store::open(&bench.path).unwrap(), Table::Keys)[&key].clone();
    let mut engine = VaultEngine::open(Store::open(&bench.path).unwrap(), &bench.masters, None).unwrap();
    engine.rotate_data_keys(NOW).unwrap();
    drop(engine);
    let mut store = Store::open(&bench.path).unwrap();
    store.write(|tx| tx.put(Table::Keys, &key, &before)).unwrap();
    let error = VaultEngine::open(store, &bench.masters, None).unwrap_err();
    assert!(matches!(error, VaultError::Integrity(IntegrityFault::Keys)));
}

#[test]
fn manifeste_schema_et_identifiant() {
    let bench = Bench::new();
    let (manifest, database) = (b"manifest".to_vec(), b"database".to_vec());
    let is_manifest = |e| matches!(e, VaultError::Integrity(IntegrityFault::Manifest));

    let mut tables = bench.new.clone();
    tables[META].remove(&manifest);
    assert!(is_manifest(bench.refused(&tables, "manifeste retiré")));
    let mut tables = bench.new.clone();
    tables[META].insert(manifest.clone(), bench.old[META][&manifest].clone());
    let error = bench.refused(&tables, "ancien manifeste");
    assert!(matches!(error, VaultError::Integrity(IntegrityFault::Records)));
    for at in 0..bench.new[META][&manifest].len() {
        let mut tables = bench.new.clone();
        tables[META].get_mut(&manifest).unwrap()[at] ^= 0x40;
        assert!(is_manifest(bench.refused(&tables, "manifeste altéré")), "octet {at}");
    }

    let mut tables = bench.new.clone();
    tables[META].remove(&database);
    assert!(is_manifest(bench.refused(&tables, "identifiant retiré")), "jamais pris pour une base vierge");
    let mut tables = bench.new.clone();
    tables[META].insert(database.clone(), vec![0; 16]);
    bench.refused(&tables, "autre identifiant");
    let mut tables = bench.new.clone();
    tables[META].insert(database, vec![0; 3]);
    assert!(is_manifest(bench.refused(&tables, "identifiant court")));

    // La base entière remise à l'état ancien : cohérente, mais trahie par sa génération.
    let error = bench.refused(&bench.old, "ancienne base");
    assert!(matches!(error, VaultError::Rollback { .. }));

    let mut store = Store::open(&bench.path).unwrap();
    store.write(|tx| tx.put(Table::Meta, SCHEMA_KEY.as_bytes(), &9u32.to_be_bytes())).unwrap();
    drop(store);
    assert!(matches!(Store::open(&bench.path), Err(StorageError::NewerSchema { found: 9 })));
}

#[test]
fn modification_pendant_que_le_coffre_est_ouvert() {
    let disk = disk::FaultyDisk::new(Vec::new());
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW).unwrap();
    populate(&mut engine);
    engine.verify().unwrap();
    // On abîme chaque page du support dans son dos ; `verify` relit le disque.
    let mut bytes = disk.current();
    for page in bytes.chunks_mut(4096).skip(1) {
        page[100] ^= 1;
    }
    use keyforge_storage::StorageBackend;
    disk.write(0, &bytes).unwrap();
    assert!(engine.verify().is_err());
}
