//! Le comportement transactionnel de la base.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use keyforge_storage::{MAX_VALUE, SCHEMA, SCHEMA_KEY, StorageError, Store, Table};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn put(store: &mut Store, key: &[u8; 16], value: &[u8]) {
    store.write(|tx| tx.put(Table::Records, key, value)).unwrap();
}

fn get(store: &Store, key: &[u8; 16]) -> Option<Vec<u8>> {
    store.read(|tx| tx.get(Table::Records, key)).unwrap()
}

#[test]
fn creer_ecrire_fermer_rouvrir() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let mut store = Store::create(&path).unwrap();
    put(&mut store, &[1; 16], b"un");
    store.close().unwrap();
    let store = Store::open(&path).unwrap();
    assert_eq!(get(&store, &[1; 16]).as_deref(), Some(&b"un"[..]));
    assert_eq!(get(&store, &[2; 16]), None);
    let files: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name()).collect();
    assert_eq!(files, ["keyforge.redb"], "aucun fichier provisoire ne reste");
}

#[cfg(unix)]
#[test]
fn le_fichier_est_prive() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    let _store = Store::create(&path).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn creer_n_ecrase_jamais() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    std::fs::write(&path, b"precieux").unwrap();
    assert!(matches!(Store::create(&path), Err(StorageError::AlreadyExists)));
    assert_eq!(std::fs::read(&path).unwrap(), b"precieux");
    // Un reste de création interrompue ne bloque pas la suivante.
    let other = dir.path().join("b.redb");
    std::fs::write(dir.path().join("b.redb.new"), b"reste").unwrap();
    assert!(Store::create(&other).is_ok());
}

#[test]
fn absent_vide_dossier_ou_autre_format() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    assert!(matches!(Store::open(&path), Err(StorageError::NotFound)));
    assert!(!path.exists(), "ouvrir ne crée rien");
    assert!(matches!(Store::open(dir.path()), Err(StorageError::NotADatabase)));
    for content in [&b""[..], b"x", b"SQLite format 3\0", &[0; 4096], &[0xff; 10_000]] {
        std::fs::write(&path, content).unwrap();
        assert!(matches!(Store::open(&path), Err(StorageError::NotADatabase)), "{} octets", content.len());
        assert_eq!(std::fs::read(&path).unwrap(), content, "le fichier refusé reste intact");
    }
    // Une base redb qui n'est pas de KeyForge.
    std::fs::remove_file(&path).unwrap();
    drop(redb::Database::create(&path).unwrap());
    assert!(matches!(Store::open(&path), Err(StorageError::Corrupted)));
}

#[test]
fn une_seule_ouverture_a_la_fois() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    let store = Store::create(&path).unwrap();
    assert!(matches!(Store::open(&path), Err(StorageError::AlreadyOpen)));
    drop(store);
    assert!(Store::open(&path).is_ok());
}

#[test]
fn schema_plus_recent_refuse_sans_rien_toucher() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    let mut store = Store::create(&path).unwrap();
    let write = |store: &mut Store, bytes: &[u8]| {
        store.write(|tx| tx.put(Table::Meta, SCHEMA_KEY.as_bytes(), bytes)).unwrap();
    };
    write(&mut store, &(SCHEMA + 1).to_be_bytes());
    drop(store);
    assert!(matches!(Store::open(&path), Err(StorageError::NewerSchema { found }) if found == SCHEMA + 1));

    for bad in [&[0u8, 0, 0, 0][..], b"", b"\0\0\x01"] {
        let path = dir.path().join("b.redb");
        let mut store = Store::create(&path).unwrap();
        write(&mut store, bad);
        drop(store);
        assert!(matches!(Store::open(&path), Err(StorageError::Corrupted)));
        std::fs::remove_file(&path).unwrap();
    }
}

#[test]
fn une_erreur_annule_tout() {
    let mut store = Store::in_memory().unwrap();
    put(&mut store, &[1; 16], b"avant");
    let result = store.write(|tx| {
        tx.put(Table::Records, &[1; 16], b"apres")?;
        tx.put(Table::Records, &[2; 16], b"neuf")?;
        assert_eq!(tx.get(Table::Records, &[1; 16])?.as_deref(), Some(&b"apres"[..]));
        Err::<(), _>(StorageError::TooLarge)
    });
    assert!(matches!(result, Err(StorageError::TooLarge)));
    assert_eq!(get(&store, &[1; 16]).as_deref(), Some(&b"avant"[..]));
    assert_eq!(get(&store, &[2; 16]), None);
    put(&mut store, &[2; 16], b"la base sert encore");
}

#[test]
fn une_panique_annule_tout() {
    let mut store = Store::in_memory().unwrap();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.write(|tx| -> Result<(), StorageError> {
            tx.put(Table::Records, &[1; 16], b"x")?;
            panic!("dans la fermeture");
        })
    }));
    assert!(caught.is_err(), "la panique de l'appelant lui revient");
    assert_eq!(get(&store, &[1; 16]), None);
    put(&mut store, &[2; 16], b"la base sert encore");
}

#[test]
fn une_erreur_ignoree_annule_quand_meme() {
    let mut store = Store::in_memory().unwrap();
    let result = store.write(|tx| {
        tx.put(Table::Records, &[1; 16], b"x")?;
        let _ = tx.put(Table::Records, b"courte", b"x");
        Ok::<_, StorageError>(())
    });
    assert!(matches!(result, Err(StorageError::Aborted)));
    assert_eq!(get(&store, &[1; 16]), None);
}

#[test]
fn bornes_des_cles_et_des_valeurs() {
    let mut store = Store::in_memory().unwrap();
    let mut refused = |table, key: &[u8]| {
        matches!(store.write(|tx| tx.put(table, key, b"")), Err(StorageError::InvalidKey))
    };
    assert!(refused(Table::Records, &[0; 15]));
    assert!(refused(Table::Records, &[0; 17]));
    assert!(refused(Table::Meta, b""));
    assert!(refused(Table::Keys, &[0; 65]));
    let big = vec![0u8; MAX_VALUE + 1];
    assert!(matches!(store.write(|tx| tx.put(Table::Records, &[0; 16], &big)), Err(StorageError::TooLarge)));
    put(&mut store, &[0; 16], &big[..1024 * 1024]);
    assert_eq!(get(&store, &[0; 16]).unwrap().len(), 1024 * 1024);
}

#[test]
fn parcours_compte_suppression_et_compactage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.redb");
    let mut store = Store::create(&path).unwrap();
    store
        .write(|tx| {
            (0..200u8).try_for_each(|i| tx.put(Table::Records, &[i; 16], &vec![i; 20_000]))?;
            assert!(tx.delete(Table::Records, &[0; 16])?);
            assert!(!tx.delete(Table::Records, &[0; 16])?);
            Ok::<_, StorageError>(())
        })
        .unwrap();
    let mut seen = Vec::new();
    store
        .read(|tx| {
            assert_eq!(tx.len(Table::Records)?, 199);
            tx.iter::<StorageError>(Table::Records, |key, value| {
                assert_eq!(value, vec![key[0]; 20_000]);
                seen.push(key[0]);
                Ok(())
            })
        })
        .unwrap();
    assert_eq!(seen, (1..200).collect::<Vec<u8>>());
    // Une erreur du visiteur arrête le parcours.
    let mut visits = 0;
    let stopped = store.read(|tx| {
        tx.iter(Table::Records, |_, _| {
            visits += 1;
            Err(StorageError::Aborted)
        })
    });
    assert!(matches!(stopped, Err(StorageError::Aborted)));
    assert_eq!(visits, 1);

    let before = std::fs::metadata(&path).unwrap().len();
    store.write(|tx| (1..200u8).try_for_each(|i| tx.delete(Table::Records, &[i; 16]).map(|_| ()))).unwrap();
    assert!(store.compact().unwrap());
    assert!(std::fs::metadata(&path).unwrap().len() < before);
    assert!(store.check_integrity().unwrap());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// La base se comporte comme un dictionnaire ordonné, transactions annulées comprises.
    #[test]
    fn comme_un_dictionnaire(
        batches in proptest::collection::vec(
            (any::<bool>(), proptest::collection::vec(
                (0u8..12, proptest::option::of(proptest::collection::vec(any::<u8>(), 0..300))), 0..12)),
            0..8)
    ) {
        let mut store = Store::in_memory().unwrap();
        let mut model = BTreeMap::new();
        for (commit, operations) in batches {
            let mut next = model.clone();
            let result = store.write(|tx| {
                for (key, value) in &operations {
                    match value {
                        Some(value) => {
                            tx.put(Table::Records, &[*key; 16], value)?;
                            next.insert([*key; 16], value.clone());
                        }
                        None => {
                            let existed = tx.delete(Table::Records, &[*key; 16])?;
                            assert_eq!(existed, next.remove(&[*key; 16]).is_some());
                        }
                    }
                }
                if commit { Ok(()) } else { Err(StorageError::TooLarge) }
            });
            prop_assert_eq!(result.is_ok(), commit);
            if commit {
                model = next;
            }
            let mut read = BTreeMap::new();
            store.read(|tx| tx.iter::<StorageError>(Table::Records, |key, value| {
                read.insert(<[u8; 16]>::try_from(key).unwrap(), value.to_vec());
                Ok(())
            })).unwrap();
            prop_assert_eq!(&read, &model);
        }
    }
}
