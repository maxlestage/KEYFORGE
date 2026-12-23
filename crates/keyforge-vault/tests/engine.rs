//! Création, ouverture, transactions, clés.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use keyforge_domain::*;
use keyforge_storage::{StorageError, Store};
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::{Result, *};

#[test]
fn creer_fermer_rouvrir() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
    assert_eq!(engine.generation(), 1);
    assert_eq!(engine.vaults()[0].name, "Personnel");
    assert_eq!(engine.key_dates(), KeyDates { master: NOW, data: NOW });
    populate(&mut engine);
    let (before, generation, database) = (dump(&engine), engine.generation(), engine.database());
    engine.close().unwrap();

    let mut engine = VaultEngine::open(Store::open(&path).unwrap(), &masters, Some(generation)).unwrap();
    assert_eq!(dump(&engine), before);
    assert_eq!((engine.generation(), engine.database()), (generation, database));
    let report = engine.verify().unwrap();
    assert!(report.file_intact);
    assert_eq!(report.records.values().sum::<usize>(), before.len());
    assert_eq!(report.records[&RecordKind::Revision], 2);
}

#[test]
fn rien_en_clair_sur_le_disque() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
    populate(&mut engine);
    engine.close().unwrap();
    let bytes = std::fs::read(&path).unwrap();
    // Des mots assez longs pour ne pas apparaître par hasard dans du chiffré.
    for word in ["Personnel", "Travail", "Banque", "banque.fr", "STRIPE", "contrat", "Grace"] {
        assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word}");
    }
    for key in [masters.vault.expose(), masters.identity.expose()] {
        assert!(!bytes.windows(32).any(|w| w == key));
    }
}

#[test]
fn base_vierge_ou_deja_remplie() {
    let masters = MasterKeys::random();
    let error = VaultEngine::open(Store::in_memory().unwrap(), &masters, None).unwrap_err();
    assert!(matches!(error, VaultError::NotInitialized));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    drop(VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap());
    let error = VaultEngine::create(Store::open(&path).unwrap(), &masters, NOW).unwrap_err();
    assert!(matches!(error, VaultError::AlreadyInitialized));
    assert!(VaultEngine::open(Store::open(&path).unwrap(), &masters, Some(1)).is_ok());
}

#[test]
fn mauvaises_cles_maitresses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let masters = MasterKeys::random();
    drop(VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap());
    let open = |masters: &MasterKeys| VaultEngine::open(Store::open(&path).unwrap(), masters, None);
    let other = MasterKeys::random();
    assert!(matches!(open(&other), Err(VaultError::WrongMasterKey)));
    let wrong_vault = MasterKeys { vault: other.vault.clone(), identity: masters.identity.clone() };
    assert!(matches!(open(&wrong_vault), Err(VaultError::WrongMasterKey)));
    let wrong_identity = MasterKeys { vault: masters.vault.clone(), identity: other.identity };
    assert!(matches!(open(&wrong_identity), Err(VaultError::WrongIdentityKey)));
    let swapped = MasterKeys { vault: masters.identity.clone(), identity: masters.vault.clone() };
    assert!(matches!(open(&swapped), Err(VaultError::WrongMasterKey)));
    assert!(open(&masters).is_ok(), "les essais n'ont rien abîmé");
}

#[test]
fn retour_a_une_base_plus_ancienne() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
    engine.save_item(note(home(&engine), "Un", ""), NOW).unwrap();
    engine.close().unwrap();
    let old = std::fs::read(&path).unwrap();
    let mut engine = VaultEngine::open(Store::open(&path).unwrap(), &masters, Some(2)).unwrap();
    engine.save_item(note(home(&engine), "Deux", ""), NOW).unwrap();
    engine.save_item(note(home(&engine), "Trois", ""), NOW).unwrap();
    let last = engine.generation();
    engine.close().unwrap();

    // Plus récente que prévu : normal.
    drop(VaultEngine::open(Store::open(&path).unwrap(), &masters, Some(last - 1)).unwrap());

    std::fs::write(&path, &old).unwrap();
    let refused = VaultEngine::open(Store::open(&path).unwrap(), &masters, Some(last));
    assert!(matches!(refused, Err(VaultError::Rollback { found: 2, expected: 4 })));
    // Refuser n'a rien écrit : l'avertissement peut être montré deux fois.
    let refused = VaultEngine::open(Store::open(&path).unwrap(), &masters, Some(last));
    assert!(matches!(refused, Err(VaultError::Rollback { .. })));

    let engine = VaultEngine::open_accepting_older(Store::open(&path).unwrap(), &masters, last).unwrap();
    assert_eq!(titles(engine.items(&ItemFilter::default())), ["Un"]);
    assert_eq!(engine.generation(), last + 1);
    drop(engine);
    // Accepté une fois pour toutes.
    drop(VaultEngine::open(Store::open(&path).unwrap(), &masters, Some(last + 1)).unwrap());
    // Sur une base à jour, ne change rien.
    let engine = VaultEngine::open_accepting_older(Store::open(&path).unwrap(), &masters, last + 1).unwrap();
    assert_eq!(engine.generation(), last + 1);
}

#[test]
fn une_transaction_est_entiere_ou_nulle() {
    let (mut engine, _) = memory();
    populate(&mut engine);
    let (before, generation, home) = (dump(&engine), engine.generation(), home(&engine));
    let bank = engine.search("banque", &ItemFilter::default())[0].id;
    let result: Result<()> = engine.transaction(|tx| {
        let vault = tx.create_vault("Temporaire", NOW)?;
        tx.save_item(login(vault.id, "A", "", "", ""), NOW)?;
        tx.save_item(login(home, "B", "", "", ""), NOW)?;
        tx.move_to(bank, vault.id, NOW)?;
        assert_eq!(tx.revisions(bank)?.len(), 2, "les lectures voient les changements");
        assert_eq!(tx.get::<Item>(bank)?.unwrap().vault, vault.id);
        assert_eq!(tx.all::<Vault>()?.len(), 3);
        tx.purge(bank)?;
        assert!(tx.get::<Item>(bank)?.is_none());
        tx.delete_vault(home)?;
        Err(VaultError::NotFound)
    });
    assert!(result.is_err());
    assert_eq!((dump(&engine), engine.generation()), (before.clone(), generation));

    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.transaction(|tx| -> Result<()> {
            tx.purge(bank)?;
            panic!("en cours de route");
        })
    }));
    assert!(panicked.is_err());
    assert_eq!((dump(&engine), engine.generation()), (before, generation));
    engine.verify().unwrap();
}

#[test]
fn une_operation_refusee_ne_laisse_rien_dans_la_transaction() {
    let (mut engine, _) = memory();
    populate(&mut engine);
    let bank = engine.search("banque", &ItemFilter::default())[0].clone();
    let before = dump(&engine);
    engine
        .transaction(|tx| {
            // Versions déplacées puis titre refusé : le déplacement doit être défait.
            let elsewhere = tx.all::<Vault>()?.into_iter().find(|v| v.id != bank.vault).unwrap().id;
            let bad = Item { vault: elsewhere, title: String::new(), ..bank.clone() };
            assert!(tx.save_item(bad.clone(), later(9)).is_err());
            assert!(tx.put(&bad).is_err());
            let nowhere = Item { vault: Id::random(), title: "x".into(), ..bank.clone() };
            assert!(matches!(tx.save_item(nowhere, later(9)), Err(VaultError::VaultNotFound)));
            Ok::<_, VaultError>(())
        })
        .unwrap();
    assert_eq!(dump(&engine), before);
}

#[test]
fn sans_changement_rien_n_est_ecrit() {
    let (mut engine, _) = memory();
    let generation = engine.generation();
    engine.transaction(|_| Ok::<_, VaultError>(())).unwrap();
    assert!(!engine.remove::<Contact>(Id::random()).unwrap());
    engine.rename_vault(home(&engine), "Personnel", later(5)).unwrap();
    assert_eq!(engine.generation(), generation);
}

#[test]
fn acces_type() {
    let (mut engine, _) = memory();
    populate(&mut engine);
    let contact = engine.all::<Contact>().unwrap().remove(0);
    assert_eq!(engine.get::<Contact>(contact.id).unwrap(), Some(contact.clone()));
    assert_eq!(engine.get::<Event>(contact.id).unwrap(), None, "autre type");
    let verified = Contact { status: ContactStatus::Verified, ..contact.clone() };
    engine.put(&verified).unwrap();
    assert_eq!(engine.all::<Contact>().unwrap(), [verified]);
    // Un identifiant ne change pas de type.
    let event = Event { id: contact.id, at: NOW, kind: EventKind::Locked, subject: None, count: None };
    assert!(matches!(engine.put(&event), Err(VaultError::KindConflict)));
    // Un enregistrement invalide n'est pas écrit.
    assert!(matches!(
        engine.put(&Contact { name: String::new(), ..contact.clone() }),
        Err(VaultError::Domain(DomainError::Missing(_)))
    ));
    assert!(!engine.remove::<Event>(contact.id).unwrap(), "autre type");
    assert!(engine.remove::<Contact>(contact.id).unwrap());
    assert!(engine.ids::<Contact>().is_empty());
    assert!(!engine.remove::<Contact>(contact.id).unwrap());
}

#[test]
fn trop_grand_est_refuse_sans_dommage() {
    let (mut engine, _) = memory();
    let mut item = login(home(&engine), "Gros", "", "", "");
    // 256 champs de 64 Kio de caractères de contrôle : six fois plus une fois en JSON.
    let value = "\u{1}".repeat(64 * 1024);
    item.fields = (0..256)
        .map(|i| CustomField { label: format!("c{i}"), value: value.as_str().into(), hidden: true })
        .collect();
    assert!(item.validate().is_ok());
    assert!(matches!(engine.save_item(item, NOW), Err(VaultError::TooLarge)));
    assert_eq!(engine.count(&ItemFilter::everything()), 0);
    engine.save_item(note(home(&engine), "Suite", ""), NOW).unwrap();
}

#[test]
fn renouveler_les_cles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let old = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &old, NOW).unwrap();
    populate(&mut engine);
    let before = dump(&engine);

    let new = MasterKeys::random();
    engine.rotate_master(&new, later(10)).unwrap();
    assert_eq!(dump(&engine), before);
    engine.rotate_data_keys(later(20)).unwrap();
    assert_eq!(dump(&engine), before);
    assert_eq!(engine.key_dates(), KeyDates { master: later(10), data: later(20) });
    // Un coffre créé après utilise bien la nouvelle clé maîtresse.
    let vault = engine.create_vault("Après", later(30)).unwrap().id;
    engine.save_item(note(vault, "Neuve", "x"), later(30)).unwrap();
    engine.verify().unwrap();
    let (after, generation) = (dump(&engine), engine.generation());
    engine.compact().unwrap();
    engine.close().unwrap();

    let refused = VaultEngine::open(Store::open(&path).unwrap(), &old, None);
    assert!(matches!(refused, Err(VaultError::WrongMasterKey)));
    let engine = VaultEngine::open(Store::open(&path).unwrap(), &new, Some(generation)).unwrap();
    assert_eq!(dump(&engine), after);
    assert_eq!(engine.key_dates(), KeyDates { master: later(10), data: later(20) });
}

#[test]
fn renouveler_les_cles_change_chaque_scelle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
    populate(&mut engine);
    drop(engine);
    let snapshot = || {
        let store = Store::open(&path).unwrap();
        (raw(&store, keyforge_storage::Table::Keys), raw(&store, keyforge_storage::Table::Records))
    };
    let (keys, records) = snapshot();
    let mut engine = VaultEngine::open(Store::open(&path).unwrap(), &masters, None).unwrap();
    engine.rotate_master(&masters, NOW).unwrap();
    drop(engine);
    let (keys2, records2) = snapshot();
    assert_eq!(records2, records, "changer de clé maîtresse ne touche pas aux enregistrements");
    assert!(keys2.iter().all(|(at, value)| keys[at] != *value));
    let mut engine = VaultEngine::open(Store::open(&path).unwrap(), &masters, None).unwrap();
    engine.rotate_data_keys(NOW).unwrap();
    drop(engine);
    let (_, records3) = snapshot();
    assert_eq!(records3.len(), records.len());
    assert!(records3.iter().all(|(id, value)| records[id] != *value));
}

#[test]
fn erreurs_et_debug_sans_secret() {
    let (mut engine, masters) = memory();
    let item = login(home(&engine), "Titre-discret", "ada", "hunter2-secret", "");
    engine.save_item(item.clone(), NOW).unwrap();
    let mut long = item.clone();
    long.title = "Titre-discret".repeat(100);
    let error = engine.save_item(long, NOW).unwrap_err();
    let text = format!("{engine:?} {masters:?} {error} {error:?}");
    assert!(!text.contains("hunter2") && !text.contains("Titre-discret"), "{text}");
    let storage: VaultError = StorageError::Full.into();
    assert_eq!(storage.to_string(), "espace insuffisant sur l'appareil");
}

/// Une ligne de journal, un réglage : écrits dans la même transaction que le renouvellement.
#[test]
fn renouveler_les_cles_avec_autre_chose() {
    let (mut engine, _) = memory();
    populate(&mut engine);
    let settings = Settings { id: Settings::ID, values: serde_json::Map::new() };
    let generation = engine.generation();
    let new = MasterKeys::random();
    engine.rotate_master_with(&new, later(10), |tx| tx.put(&settings)).unwrap();
    assert_eq!(engine.generation(), generation + 1);
    assert_eq!(engine.get::<Settings>(Settings::ID).unwrap(), Some(settings));
    engine.rotate_data_keys_with(later(20), |tx| tx.remove::<Settings>(Settings::ID).map(|_| ())).unwrap();
    assert_eq!(engine.generation(), generation + 2);
    assert_eq!(engine.get::<Settings>(Settings::ID).unwrap(), None);
    engine.verify().unwrap();

    // Refusé : ni les clés, ni le reste ne changent.
    let before = dump(&engine);
    let refused = engine.rotate_master_with(&MasterKeys::random(), later(30), |_| Err(VaultError::NotFound));
    assert!(matches!(refused, Err(VaultError::NotFound)));
    let refused = engine.rotate_data_keys_with(later(30), |_| Err(VaultError::NotFound));
    assert!(matches!(refused, Err(VaultError::NotFound)));
    assert_eq!(
        (dump(&engine), engine.key_dates()),
        (before, KeyDates { master: later(10), data: later(20) })
    );
    engine.verify().unwrap();
}
