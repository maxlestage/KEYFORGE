//! Fichiers abîmés et pannes du support : toujours une erreur typée ou des données exactes,
//! jamais une panique ni une valeur fausse.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Fault, FaultyDisk};
use keyforge_storage::{StorageError, Store, Table};
use std::fs;
use std::path::Path;

const COUNT: u8 = 60;

fn value(i: u8, version: u8) -> Vec<u8> {
    vec![i ^ version; 300 + usize::from(i) * 40]
}

fn fill(store: &mut Store, version: u8) -> Result<(), StorageError> {
    store.write(|tx| (0..COUNT).try_for_each(|i| tx.put(Table::Records, &[i; 16], &value(i, version))))
}

/// La version entière que contient la base ; panique si elle mêle deux versions.
fn version(store: &Store) -> Result<u8, StorageError> {
    store.read(|tx| {
        let first = tx.get(Table::Records, &[0; 16])?.expect("première valeur");
        let version = first[0];
        let mut count = 0;
        tx.iter::<StorageError>(Table::Records, |key, bytes| {
            assert_eq!(bytes, value(key[0], version), "valeur altérée sans erreur");
            count += 1;
            Ok(())
        })?;
        assert_eq!(count, COUNT);
        Ok(version)
    })
}

fn pristine(path: &Path) -> Vec<u8> {
    let mut store = Store::create(path).unwrap();
    fill(&mut store, 0).unwrap();
    fill(&mut store, 0xff).unwrap();
    store.close().unwrap();
    fs::read(path).unwrap()
}

/// Ouvre `data` et, si l'ouverture réussit, exige des données exactes.
fn outcome(path: &Path, data: &[u8]) -> &'static str {
    fs::write(path, data).unwrap();
    let opened = Store::open(path);
    if opened.is_err() {
        assert_eq!(fs::read(path).unwrap(), data, "un fichier refusé doit rester intact");
    }
    let result = opened.and_then(|mut store| {
        let read = version(&store)?;
        store.check_integrity()?;
        fill(&mut store, read)?;
        version(&store)
    });
    match result {
        Ok(0xff) => "intacte",
        Ok(_) => "ancienne",
        Err(StorageError::Corrupted) => "endommagée",
        Err(StorageError::NotADatabase) => "pas une base",
        Err(StorageError::NeedsReopen | StorageError::Io(_) | StorageError::NotFound) => "autre",
        Err(error) => panic!("erreur inattendue : {error}"),
    }
}

#[test]
fn chaque_octet_de_l_en_tete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    let pristine = pristine(&path);
    let mut refused = 0;
    for offset in 0..320 {
        for value in [pristine[offset] ^ 1, pristine[offset] ^ 0x80, 0x00, 0xff] {
            let mut data = pristine.clone();
            data[offset] = value;
            refused += usize::from(matches!(outcome(&path, &data), "endommagée" | "pas une base"));
        }
    }
    assert!(refused > 100, "{refused}");
}

#[test]
fn chaque_page_abimee_effacee_ou_deplacee() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    let pristine = pristine(&path);
    let used = pristine.len() - pristine.iter().rev().take_while(|b| **b == 0).count();
    let pages = used.div_ceil(4096);
    assert!(pages > 16);
    let mut refused = 0;
    for page in 0..pages {
        let range = page * 4096..(page + 1) * 4096;
        for offset in [0, 1, 4, 8, 100, 2000, 4095] {
            let mut data = pristine.clone();
            data[range.start + offset] ^= 0x10;
            refused += usize::from(outcome(&path, &data) == "endommagée");
        }
        let mut data = pristine.clone();
        data[range.clone()].fill(0);
        outcome(&path, &data);
        let mut data = pristine.clone();
        data.copy_within(4096..8192, range.start);
        outcome(&path, &data);
    }
    assert!(refused > 10, "{refused}");
}

#[test]
fn fichier_tronque_ou_rallonge() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    let pristine = pristine(&path);
    let mut lengths: Vec<usize> = (0..400).step_by(7).collect();
    lengths.extend((0..pristine.len()).step_by(pristine.len() / 60));
    lengths.extend([4095, 4096, 4097, pristine.len() - 4096, pristine.len() - 1]);
    for length in lengths {
        let result = outcome(&path, &pristine[..length]);
        assert_ne!(result, "ancienne", "tronqué à {length}");
    }
    let mut longer = pristine.clone();
    longer.extend_from_slice(&[0xaa; 10_000]);
    outcome(&path, &longer);
}

/// Coupure ou disque plein à chaque opération d'une transaction : après réouverture, la base
/// contient l'ancienne version entière ou la nouvelle entière.
#[test]
fn panne_a_chaque_ecriture() {
    for fault in [Fault::DiskFull, Fault::Torn] {
        let disk = FaultyDisk::new(Vec::new());
        let mut store = Store::with_backend(disk.clone()).unwrap();
        fill(&mut store, 1).unwrap();
        store.close().unwrap();
        let base = disk.current();
        let (mut old, mut new) = (0, 0);
        for budget in 0.. {
            let disk = FaultyDisk::new(base.clone());
            let mut store = Store::with_backend(disk.clone()).unwrap();
            disk.fail_after(budget, fault);
            let written = fill(&mut store, 2);
            if let Err(error) = &written {
                assert!(matches!(error, StorageError::Full | StorageError::NeedsReopen), "{error:?}");
                // Après l'échec d'une validation, la base refuse tout jusqu'à sa réouverture.
                assert!(fill(&mut store, 3).is_err());
            }
            drop(store);
            disk.heal();
            // Deux coupures possibles : tout ce qui a été écrit a survécu, ou seulement ce
            // qui a été synchronisé.
            for survivor in [disk.current(), disk.synced()] {
                let store = Store::with_backend(FaultyDisk::new(survivor)).unwrap();
                match version(&store).unwrap() {
                    1 => {
                        assert!(written.is_err(), "écriture confirmée puis perdue");
                        old += 1;
                    }
                    2 => new += 1,
                    other => panic!("version {other}"),
                }
            }
            if written.is_ok() {
                break;
            }
            assert!(budget < 5_000, "la transaction ne finit pas");
        }
        assert!(old > 4 && new > 0, "{old} {new}");
    }
}

#[test]
fn copie_prise_entre_deux_transactions() {
    // Le processus est tué juste après une validation : aucune fermeture propre.
    let disk = FaultyDisk::new(Vec::new());
    let mut store = Store::with_backend(disk.clone()).unwrap();
    for i in 1..20 {
        fill(&mut store, i).unwrap();
        let copy = Store::with_backend(FaultyDisk::new(disk.synced())).unwrap();
        assert_eq!(version(&copy).unwrap(), i);
    }
}
