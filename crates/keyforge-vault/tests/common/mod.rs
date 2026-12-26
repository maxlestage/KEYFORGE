//! Outils communs aux tests du coffre.
#![allow(dead_code, missing_docs)]

#[path = "../../../keyforge-storage/tests/common/mod.rs"]
pub mod disk;

use keyforge_domain::*;
use keyforge_storage::{StorageError, Store, Table};
use keyforge_testkit::NOW;
use keyforge_vault::{ItemFilter, MasterKeys, VaultEngine};
use std::collections::BTreeMap;

pub fn later(milliseconds: u64) -> Millis {
    Millis(NOW.0 + milliseconds)
}

pub fn memory() -> (VaultEngine, MasterKeys) {
    let masters = MasterKeys::random();
    (VaultEngine::create(Store::in_memory().unwrap(), &masters, NOW).unwrap(), masters)
}

pub fn home(engine: &VaultEngine) -> Id {
    engine.vaults()[0].id
}

pub fn titles<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<&'a str> {
    items.into_iter().map(|item| item.title.as_str()).collect()
}

pub fn password(item: &Item) -> &str {
    match &item.payload {
        Payload::Login(login) => login.password.expose(),
        _ => panic!("pas un identifiant"),
    }
}

pub fn with_password(item: &Item, password: &str) -> Item {
    let mut item = item.clone();
    match &mut item.payload {
        Payload::Login(login) => login.password = password.into(),
        _ => panic!("pas un identifiant"),
    }
    item
}

pub fn file_record(vault: Id, name: &str) -> FileRecord {
    FileRecord {
        id: Id::random(),
        vault,
        key: SecretBytes::new(vec![7; 32]),
        file_name: name.into(),
        mime: "application/pdf".into(),
        size: 12,
        sha256: "00".repeat(32),
        created_at: NOW,
    }
}

pub fn document(file: &FileRecord) -> Item {
    let payload = Payload::Document(Document {
        file: file.id,
        file_name: file.file_name.clone(),
        mime: file.mime.clone(),
        size: file.size,
    });
    Item::new(file.vault, file.file_name.clone(), payload, NOW)
}

pub fn identity(id: Id, key: Id) -> Identity {
    Identity {
        id,
        name: "Téléphone".into(),
        identity_type: IdentityType::Signing,
        public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: vec![1; 32] }],
        private_keys: vec![key],
        fingerprint: "ABCD-EFGH".into(),
        created_at: NOW,
        expires_at: None,
        status: IdentityStatus::Active,
        protocol_version: 1,
    }
}

/// Un enregistrement de chaque type, dans des coffres différents.
pub fn populate(engine: &mut VaultEngine) {
    use keyforge_testkit::{api_secret, login, note};
    let home = home(engine);
    let work = engine.create_vault("Travail", later(1)).unwrap().id;
    let bank = login(home, "Banque", "ada", "un", "https://banque.fr");
    engine.save_item(bank.clone(), NOW).unwrap();
    engine.save_item(with_password(&bank, "deux"), later(1)).unwrap();
    engine.save_item(with_password(&bank, "trois"), later(2)).unwrap();
    engine.save_item(note(work, "Réunion", "secret du projet"), NOW).unwrap();
    engine.save_item(api_secret(work, "STRIPE_KEY", "sk_test_1"), NOW).unwrap();
    engine
        .transaction(|tx| {
            let file = file_record(work, "contrat.pdf");
            tx.put(&file)?;
            tx.put(&document(&file))?;
            let (id, key) = (Id::random(), Id::random());
            tx.put(&identity(id, key))?;
            tx.put(&KeyMaterial { id: key, identity: id, secret: SecretBytes::new(vec![9; 32]) })?;
            let contact = Contact {
                id: Id::random(),
                name: "Grace".into(),
                bundle: vec![1; 100],
                bundle_at: None,
                fingerprint: "WXYZ".into(),
                status: ContactStatus::Unverified,
                verified_at: None,
                signing_key: Some(vec![7; 32]),
                created_at: NOW,
                updated_at: NOW,
            };
            tx.put(&contact)?;
            tx.put(&ShareSession {
                id: Id::random(),
                contact: contact.id,
                identity: id,
                state: "{\"etat\":1}".into(),
                last_used_at: NOW,
            })?;
            tx.put(&Event {
                id: Id::random(),
                at: NOW,
                kind: EventKind::Unlocked,
                subject: None,
                count: None,
            })?;
            tx.put(&BackupRecord {
                id: Id::random(),
                created_at: NOW,
                mode: BackupMode::Complete,
                items: 3,
                size: 10,
                sha256: "ab".into(),
                verified_at: None,
            })?;
            tx.put(&Project {
                id: Id::random(),
                name: "Site".into(),
                description: String::new(),
                environments: vec!["test".into()],
                created_at: NOW,
                updated_at: NOW,
            })
        })
        .unwrap();
}

/// Tout le contenu, type par type : deux coffres sont égaux si leurs extraits le sont.
pub fn dump(engine: &VaultEngine) -> BTreeMap<(u8, Id), String> {
    fn add<T: Record>(engine: &VaultEngine, out: &mut BTreeMap<(u8, Id), String>) {
        for record in engine.all::<T>().unwrap() {
            out.insert((T::KIND as u8, record.id()), serde_json::to_string(&record).unwrap());
        }
    }
    let mut out = BTreeMap::new();
    add::<Vault>(engine, &mut out);
    add::<Item>(engine, &mut out);
    add::<Revision>(engine, &mut out);
    add::<Identity>(engine, &mut out);
    add::<KeyMaterial>(engine, &mut out);
    add::<Contact>(engine, &mut out);
    add::<ShareSession>(engine, &mut out);
    add::<Event>(engine, &mut out);
    add::<BackupRecord>(engine, &mut out);
    add::<FileRecord>(engine, &mut out);
    add::<Project>(engine, &mut out);
    // La mémoire doit dire la même chose que le disque.
    for item in engine.items(&ItemFilter::everything()) {
        assert_eq!(out[&(RecordKind::Item as u8, item.id)], serde_json::to_string(item).unwrap());
    }
    assert_eq!(engine.count(&ItemFilter::everything()), engine.all::<Item>().unwrap().len());
    out
}

/// Le contenu brut d'une table.
pub fn raw(store: &Store, table: Table) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut out = BTreeMap::new();
    store
        .read(|tx| {
            tx.iter::<StorageError>(table, |key, value| {
                out.insert(key.to_vec(), value.to_vec());
                Ok(())
            })
        })
        .unwrap();
    out
}

/// Remplace le contenu brut d'une table.
pub fn set_raw(store: &mut Store, table: Table, content: &BTreeMap<Vec<u8>, Vec<u8>>) {
    let old = raw(store, table);
    store
        .write::<_, StorageError>(|tx| {
            for key in old.keys() {
                tx.delete(table, key)?;
            }
            content.iter().try_for_each(|(key, value)| tx.put(table, key, value))
        })
        .unwrap();
}
