//! Les enregistrements du coffre : une base modifiée par quelqu'un qui n'a pas les clés, puis
//! des enregistrements au contenu quelconque mais bien scellés.
#![no_main]

use keyforge_domain::{
    BackupRecord, Contact, Event, FileRecord, Id, Identity, Item, KeyMaterial, Message, Project, Record,
    Revision, Settings, ShareSession, SyncPart, Vault,
};
use keyforge_fuzz::{NOW, VAULT, login, mode};
use keyforge_generator::analyze;
use keyforge_guard::{KeyFlaw, audit};
use keyforge_storage::{SCHEMA_KEY, StorageError, Store, Table};
use keyforge_vault::{ItemFilter, MasterKeys, VaultEngine, VaultError, VaultTx};
use libfuzzer_sys::fuzz_target;
use std::sync::LazyLock;

type Rows = Vec<(Table, Vec<u8>, Vec<u8>)>;

/// Une petite base et ses clés.
static BASE: LazyLock<(MasterKeys, Rows)> = LazyLock::new(|| {
    let path = std::env::temp_dir().join(format!("keyforge-fuzz-{}.redb", Id::random()));
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
    engine
        .transaction::<_, VaultError>(|tx| {
            fill(tx);
            Ok(())
        })
        .unwrap();
    engine.save_item(login(1, "Banque", "ada", "deux", "https://banque.example"), NOW).unwrap();
    engine.close().unwrap();
    let mut rows = Rows::new();
    let store = Store::open(&path).unwrap();
    for table in Table::ALL {
        store
            .read(|tx| {
                tx.iter::<StorageError>(table, |key, value| {
                    rows.push((table, key.to_vec(), value.to_vec()));
                    Ok(())
                })
            })
            .unwrap();
    }
    // Le schéma, écrit en clair, se contrôle à l'ouverture du fichier : `Store::in_memory` a
    // déjà le sien.
    rows.retain(|(_, key, _)| key != SCHEMA_KEY.as_bytes());
    std::fs::remove_file(path).unwrap();
    (masters, rows)
});

fn fill(tx: &mut VaultTx<'_>) {
    tx.put(&Vault { id: VAULT, ..Vault::new("Coffre", NOW) }).unwrap();
    tx.put(&login(1, "Banque", "ada", "un", "https://banque.example")).unwrap();
}

fuzz_target!(|data: &[u8]| {
    match mode(data, 2) {
        Some((0, data)) => tampered(data),
        Some((_, data)) => authentic(data),
        None => {}
    }
});

/// `rang de la ligne (u8) ‖ geste (u8) ‖ octets`.
fn tampered(data: &[u8]) {
    let Some((&[row, action], bytes)) = data.split_first_chunk::<2>() else { return };
    let (masters, rows) = &*BASE;
    let mut rows = rows.clone();
    let row = usize::from(row) % rows.len();
    match action % 4 {
        0 => rows[row].2 = bytes.to_vec(),
        1 => rows[row].1 = bytes.to_vec(),
        2 => {
            // Chaque octet donné change l'octet de même rang.
            rows[row].2.iter_mut().zip(bytes).for_each(|(value, byte)| *value ^= byte);
        }
        _ => {
            rows.remove(row);
        }
    }
    let mut store = Store::in_memory().unwrap();
    let written = store.write::<_, StorageError>(|tx| {
        rows.iter().try_for_each(|(table, key, value)| tx.put(*table, key, value))
    });
    if written.is_ok() && rows != BASE.1 {
        assert!(VaultEngine::open(store, masters, None).is_err(), "base modifiée acceptée");
    }
}

/// Une ligne par enregistrement : `type (en décimal), espace, JSON`.
fn authentic(data: &[u8]) {
    let mut engine = VaultEngine::create(Store::in_memory().unwrap(), &BASE.0, NOW).unwrap();
    // Une seule transaction : chaque écriture y est déjà entière ou nulle.
    engine
        .transaction::<_, VaultError>(|tx| {
            fill(tx);
            data.split(|byte| *byte == b'\n').take(32).for_each(|line| write(tx, line));
            Ok(())
        })
        .unwrap();
    // Ce qui a été écrit se relit, se cherche et s'examine.
    engine.verify().unwrap();
    let everything = ItemFilter::everything();
    let items: Vec<Item> = engine.items(&everything).into_iter().cloned().collect();
    assert_eq!(items.len(), engine.all::<Item>().unwrap().len());
    for item in &items {
        engine.search(&item.title, &everything);
        let _ = item.effective_expiry();
        let _ = keyforge_auth::Otp::of_item(item).map(|otp| otp.code_at(NOW));
    }
    let _ = audit(
        &items,
        &engine.all().unwrap(),
        &engine.all().unwrap(),
        &engine.all().unwrap(),
        NOW,
        |password| analyze(password).bits,
        |_| vec![KeyFlaw::Weak, KeyFlaw::NotYetValid],
    );
}

fn write(tx: &mut VaultTx<'_>, line: &[u8]) {
    let Some(space) = line.iter().position(|byte| *byte == b' ') else { return };
    let (kind, json) = line.split_at(space);
    match kind {
        b"1" => put::<Vault>(tx, json),
        b"2" => put::<Item>(tx, json),
        b"3" => put::<Revision>(tx, json),
        b"4" => put::<Identity>(tx, json),
        b"5" => put::<KeyMaterial>(tx, json),
        b"6" => put::<Contact>(tx, json),
        b"7" => put::<ShareSession>(tx, json),
        b"8" => put::<Event>(tx, json),
        b"9" => put::<BackupRecord>(tx, json),
        b"10" => put::<FileRecord>(tx, json),
        b"11" => put::<Project>(tx, json),
        b"12" => put::<Settings>(tx, json),
        b"13" => put::<SyncPart>(tx, json),
        b"14" => put::<Message>(tx, json),
        _ => {}
    }
}

fn put<T: Record + PartialEq + core::fmt::Debug>(tx: &mut VaultTx<'_>, json: &[u8]) {
    let Ok(record) = serde_json::from_slice::<T>(json) else { return };
    if tx.put(&record).is_ok() {
        assert_eq!(tx.get::<T>(record.id()).unwrap().as_ref(), Some(&record));
    }
}
