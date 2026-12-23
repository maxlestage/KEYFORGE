//! Pannes en cours d'écriture : après réouverture, l'état d'avant ou celui d'après, jamais un
//! mélange, jamais rien d'illisible.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::disk::{Fault, FaultyDisk};
use common::*;
use keyforge_domain::*;
use keyforge_storage::{StorageError, Store};
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::{Result, *};

/// Joue `operation` en faisant tomber le disque à chaque étape possible, avec `masters` puis
/// `new` comme clés à la réouverture.
fn at_every_step(new: &MasterKeys, old: &MasterKeys, operation: impl Fn(&mut VaultEngine) -> Result<()>) {
    let disk = FaultyDisk::new(Vec::new());
    let mut engine = VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), old, NOW).unwrap();
    populate(&mut engine);
    engine.close().unwrap();
    let base = disk.current();
    let open = |bytes: Vec<u8>, keys: &MasterKeys| {
        VaultEngine::open(Store::with_backend(FaultyDisk::new(bytes)).unwrap(), keys, None)
    };
    let before = open(base.clone(), old).unwrap();
    let (before, generation) = (dump(&before), before.generation());
    let after = {
        let mut engine = open(base.clone(), old).unwrap();
        operation(&mut engine).unwrap();
        dump(&engine)
    };

    let (mut kept, mut applied) = (0, 0);
    for step in 0.. {
        let disk = FaultyDisk::new(base.clone());
        let mut engine = VaultEngine::open(Store::with_backend(disk.clone()).unwrap(), old, None).unwrap();
        let shown: Vec<Item> = engine.items(&ItemFilter::everything()).into_iter().cloned().collect();
        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        let done = operation(&mut engine);
        if let Err(error) = &done {
            assert!(
                matches!(error, VaultError::Storage(StorageError::Full | StorageError::NeedsReopen)),
                "{error:?}"
            );
            // En mémoire : exactement l'état d'avant, toujours consultable.
            assert_eq!(engine.generation(), generation);
            let now: Vec<Item> = engine.items(&ItemFilter::everything()).into_iter().cloned().collect();
            assert_eq!(now, shown);
        }
        drop(engine);
        for survivor in [disk.current(), disk.synced()] {
            let mut engine = match open(survivor.clone(), old) {
                Err(VaultError::WrongMasterKey) => open(survivor, new).unwrap(),
                other => other.unwrap(),
            };
            engine.verify().unwrap();
            let content = dump(&engine);
            if engine.generation() == generation {
                assert!(done.is_err(), "confirmé puis perdu");
                assert_eq!(content, before);
                kept += 1;
            } else {
                assert_eq!(engine.generation(), generation + 1);
                assert_eq!(content.len(), after.len());
                applied += 1;
            }
        }
        if done.is_ok() {
            break;
        }
        assert!(step < 5_000);
    }
    assert!(kept > 4 && applied > 0, "{kept} {applied}");
}

#[test]
fn panne_pendant_le_renouvellement_des_cles_maitresses() {
    let (old, new) = (MasterKeys::random(), MasterKeys::random());
    at_every_step(&new, &old, |engine| engine.rotate_master(&new, later(1)));
}

#[test]
fn panne_pendant_le_renouvellement_des_cles_de_donnees() {
    let masters = MasterKeys::random();
    at_every_step(&masters, &masters, |engine| engine.rotate_data_keys(later(1)));
}

#[test]
fn panne_pendant_une_modification() {
    let masters = MasterKeys::random();
    at_every_step(&masters, &masters, |engine| {
        let bank = engine.search("banque", &ItemFilter::default())[0].clone();
        let work = engine.vaults()[1].id;
        engine.save_item(Item { vault: work, ..with_password(&bank, "quatre") }, later(5)).map(|_| ())
    });
}

#[test]
fn panne_pendant_la_suppression_d_un_coffre() {
    let masters = MasterKeys::random();
    at_every_step(&masters, &masters, |engine| engine.delete_vault(engine.vaults()[1].id));
}

#[test]
fn processus_tue_entre_deux_ecritures() {
    let dir = tempfile::tempdir().unwrap();
    let (path, copy) = (dir.path().join("a.redb"), dir.path().join("b.redb"));
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
    for i in 0..15 {
        engine.save_item(note(home(&engine), &format!("Note {i}"), "x"), later(i)).unwrap();
        // Le fichier tel que le laisserait un arrêt brutal : base jamais fermée.
        std::fs::copy(&path, &copy).unwrap();
        let mut survivor =
            VaultEngine::open(Store::open(&copy).unwrap(), &masters, Some(engine.generation())).unwrap();
        assert_eq!(dump(&survivor), dump(&engine));
        survivor.save_item(note(home(&survivor), "Suite", ""), later(99)).unwrap();
    }
}

#[test]
fn apres_une_panne_le_coffre_se_rouvre_et_sert() {
    let disk = FaultyDisk::new(Vec::new());
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW).unwrap();
    let item = login(home(&engine), "Banque", "ada", "un", "");
    engine.save_item(item.clone(), NOW).unwrap();
    disk.fail_after(3, Fault::DiskFull);
    let error = engine.save_item(with_password(&item, "deux"), later(1)).unwrap_err();
    assert!(matches!(error, VaultError::Storage(StorageError::Full)), "{error:?}");
    disk.heal();
    // La base refuse d'écrire tant qu'elle n'a pas été rouverte et revérifiée.
    let error = engine.save_item(with_password(&item, "deux"), later(1)).unwrap_err();
    assert!(matches!(error, VaultError::Storage(StorageError::NeedsReopen)));
    assert_eq!(password(engine.item(item.id).unwrap()), "un");
    let expected = engine.generation();
    drop(engine);
    let mut engine =
        VaultEngine::open(Store::with_backend(disk.clone()).unwrap(), &masters, Some(expected)).unwrap();
    engine.save_item(with_password(&item, "deux"), later(1)).unwrap();
    assert_eq!(password(engine.item(item.id).unwrap()), "deux");
}
