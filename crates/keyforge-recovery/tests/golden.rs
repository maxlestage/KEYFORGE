//! Les formats de KeyForge 2, figés : une base, ses fichiers et une sauvegarde écrits une fois
//! pour toutes (`vectors/next/`), que chaque version à venir doit relire à l'identique.
//!
//! Un échec ici veut dire que des coffres existants ne s'ouvriraient plus : on corrige le
//! code, on ne refait pas les vecteurs. Un nouveau format s'ajoute à côté, dans son dossier.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Device, PHRASE, later};
use keyforge_crypto::SymmetricKey;
use keyforge_crypto::brocolis::Cost;
use keyforge_domain::*;
use keyforge_files::BlobStore;
use keyforge_recovery::{BackupOptions, read_backup, write_backup};
use keyforge_storage::Store;
use keyforge_testkit::{NOW, api_secret, login, note};
use keyforge_vault::{MasterKeys, VaultEngine};
use serde::Serialize;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const DOCUMENT: &[u8] = b"Un fichier confidentiel, factice.";

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vectors/next")
}

fn masters() -> MasterKeys {
    MasterKeys {
        vault: SymmetricKey::from_slice(&[0x11; 32]).unwrap(),
        identity: SymmetricKey::from_slice(&[0x22; 32]).unwrap(),
    }
}

/// Tous les enregistrements d'un type, dans l'ordre des identifiants.
fn all<T: Record + Serialize>(vault: &VaultEngine) -> Value {
    let mut records: Vec<Value> =
        vault.all::<T>().unwrap().iter().map(|r| serde_json::to_value(r).unwrap()).collect();
    records.sort_by_key(|r| r["id"].as_str().unwrap().to_owned());
    Value::Array(records)
}

fn everything(vault: &VaultEngine) -> Value {
    json!({
        "vaults": all::<Vault>(vault), "items": all::<Item>(vault), "revisions": all::<Revision>(vault),
        "identities": all::<Identity>(vault), "keys": all::<KeyMaterial>(vault),
        "contacts": all::<Contact>(vault), "sessions": all::<ShareSession>(vault),
        "events": all::<Event>(vault), "backups": all::<BackupRecord>(vault),
        "files": all::<FileRecord>(vault), "projects": all::<Project>(vault),
    })
}

/// Vrai si `actual` contient tout `expected` : une version future peut ajouter des champs, pas
/// en perdre ni en changer.
fn covers(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => {
            e.iter().all(|(k, v)| a.get(k).is_some_and(|found| covers(found, v)))
        }
        (Value::Array(a), Value::Array(e)) => {
            a.len() == e.len() && a.iter().zip(e).all(|(a, e)| covers(a, e))
        }
        _ => actual == expected,
    }
}

fn expected() -> Value {
    serde_json::from_slice(&fs::read(folder().join("expected.json")).unwrap()).unwrap()
}

#[test]
fn la_base_se_relit() {
    let dir = tempfile::tempdir().unwrap();
    // Une copie : ouvrir peut écrire.
    let path = dir.path().join("keyforge.redb");
    fs::copy(folder().join("keyforge.redb"), &path).unwrap();
    let expected = expected();
    let generation = expected["generation"].as_u64();
    let mut vault = VaultEngine::open(Store::open(&path).unwrap(), &masters(), generation).unwrap();
    vault.verify().unwrap();
    let actual = everything(&vault);
    for (kind, records) in expected["records"].as_object().unwrap() {
        assert!(covers(&actual[kind], records), "{kind}");
    }

    let blobs = dir.path().join("blobs");
    fs::create_dir(&blobs).unwrap();
    for entry in fs::read_dir(folder().join("blobs")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), blobs.join(entry.file_name())).unwrap();
    }
    let blobs = BlobStore::new(blobs).unwrap();
    let files = vault.all::<FileRecord>().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(blobs.read(&files[0]).unwrap().expose(), DOCUMENT);
}

#[test]
fn la_sauvegarde_se_relit() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = fs::read(folder().join("archive.keyforge")).unwrap();
    let backup = read_backup(bytes.as_slice(), PHRASE, dir.path()).unwrap();
    assert!(read_backup(bytes.as_slice(), "une autre phrase", dir.path()).is_err());

    let contents = backup.contents();
    let expected = expected();
    let sorted = |records: Value| {
        let mut records = records.as_array().unwrap().clone();
        records.sort_by_key(|r| r["id"].as_str().unwrap().to_owned());
        Value::Array(records)
    };
    for (kind, records) in [
        ("vaults", json!(contents.vaults)),
        ("items", json!(contents.items)),
        ("revisions", json!(contents.revisions)),
        ("identities", json!(contents.identities)),
        ("keys", json!(contents.keys)),
        ("contacts", json!(contents.contacts)),
        ("projects", json!(contents.projects)),
    ] {
        assert!(covers(&sorted(records), &expected["records"][kind]), "{kind}");
    }
    assert_eq!(contents.settings["apparence"], "clair");
    let staged = backup.staged_files().unwrap();
    assert_eq!(staged.read(&contents.files[0]).unwrap().expose(), DOCUMENT);
}

/// Écrit les vecteurs. À lancer une seule fois par format, dans un dossier neuf :
/// `cargo test -p keyforge-recovery --test golden -- --ignored`.
#[test]
#[ignore = "écrit vectors/next, une fois pour toutes"]
fn ecrire_les_vecteurs() {
    let folder = folder();
    assert!(!folder.exists(), "les vecteurs existent déjà et ne se refont pas");
    let work = tempfile::tempdir().unwrap();
    let path = work.path().join("keyforge.redb");
    let mut device = Device::on(Store::create(&path).unwrap(), &masters());
    let home = device.home();
    let project = device.vault.create_vault("Travail 🥦", later(1)).unwrap().id;

    // Un exemplaire de chaque type d'entrée, avec tous les champs communs remplis.
    let common = |mut item: Item| {
        item.notes = "Une note\nsur deux lignes, « accentuée ».".into();
        item.tags = vec!["été".into(), "banque".into()];
        item.folder = "Perso/Banques".into();
        item.favorite = true;
        item.expires_at = Some(later(1_000_000));
        item.fields =
            vec![CustomField { label: "Code client".into(), value: "0042".into(), ..Default::default() }];
        item
    };
    let bank = common(login(home, "Banque", "ada", "premier", "https://banque.example"));
    device.vault.save_item(bank.clone(), NOW).unwrap();
    let mut changed = bank;
    if let Payload::Login(l) = &mut changed.payload {
        l.password = "second 🔑".into();
        l.otp = Some("otpauth://totp/Banque:ada?secret=JBSWY3DPEHPK3PXP&issuer=Banque".into());
    }
    device.vault.save_item(changed, later(10)).unwrap();
    device.vault.save_item(note(project, "Réunion", "ordre du jour"), NOW).unwrap();
    let mut key = api_secret(project, "STRIPE_KEY", "sk_test_factice");
    if let Payload::ApiSecret(secret) = &mut key.payload {
        secret.rotate_every_days = Some(90);
        secret.rotated_at = Some(NOW);
    }
    device.vault.save_item(key.clone(), NOW).unwrap();
    for (title, payload) in [
        ("Clé SSH", Payload::SshKey(SshKey::default())),
        ("Certificat", Payload::Certificate(Certificate::default())),
        ("Code seul", Payload::Otp(Otp { uri: "otpauth://hotp/A?secret=JBSWY3DPEHPK3PXP&counter=3".into() })),
        (
            "Secours",
            Payload::Recovery(RecoveryCodes {
                service: "Banque".into(),
                codes: vec![RecoveryCode { code: "1111-2222".into(), used_at: Some(NOW) }],
            }),
        ),
        ("Carte", Payload::Payment(Payment { expiry_month: 12, expiry_year: 2030, ..Payment::default() })),
    ] {
        device.vault.save_item(Item::new(home, title, payload, NOW), NOW).unwrap();
    }
    let passkey = Passkey {
        relying_party: "banque.example".into(),
        username: "ada".into(),
        user_handle: SecretBytes::new(vec![5; 16]),
        credential_id: vec![6; 32],
        private_key: SecretBytes::new(vec![7; 32]),
    };
    device.vault.save_item(Item::new(home, "Passkey", Payload::Passkey(passkey), NOW), NOW).unwrap();
    device.document(home, DOCUMENT, NOW);
    let (identity, material, contact) = (Id::random(), Id::random(), Id::random());
    device
        .vault
        .transaction(|tx| {
            tx.put(&Identity {
                id: identity,
                name: "Ada".into(),
                identity_type: IdentityType::Signing,
                public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: vec![1; 32] }],
                private_keys: vec![material],
                fingerprint: "ABCD-EFGH".into(),
                created_at: NOW,
                expires_at: None,
                status: IdentityStatus::Active,
                protocol_version: 1,
            })?;
            tx.put(&KeyMaterial { id: material, identity, secret: SecretBytes::new(vec![9; 32]) })?;
            tx.put(&Contact {
                id: contact,
                name: "Grace".into(),
                bundle: vec![1; 100],
                bundle_at: Some(NOW),
                fingerprint: "WXYZ".into(),
                status: ContactStatus::Verified,
                verified_at: Some(NOW),
                created_at: NOW,
                updated_at: NOW,
            })?;
            tx.put(&ShareSession {
                id: Id::random(),
                contact,
                identity,
                state: "{\"etat\":1}".into(),
                last_used_at: NOW,
            })?;
            tx.put(&Event {
                id: Id::random(),
                at: NOW,
                kind: EventKind::Unlocked,
                subject: None,
                count: Some(2),
            })?;
            tx.put(&BackupRecord {
                id: Id::random(),
                created_at: NOW,
                mode: BackupMode::Archive,
                items: 3,
                size: 10,
                sha256: "ab".into(),
                verified_at: Some(NOW),
            })
        })
        .unwrap();

    fs::create_dir_all(folder.join("blobs")).unwrap();
    let mut contents = device.contents();
    contents.settings.insert("apparence".into(), "clair".into());
    let options = BackupOptions { mode: BackupMode::Archive, cost: Cost::Minimum, now: NOW };
    let mut out = Vec::new();
    write_backup(&contents, &device.blobs, PHRASE, options, &mut out).unwrap();
    fs::write(folder.join("archive.keyforge"), out).unwrap();
    let file = contents.files[0].id;
    let name = format!("{file}.kfb");
    fs::copy(device.blobs.dir().join(&name), folder.join("blobs").join(&name)).unwrap();
    let expected = json!({
        "generation": device.vault.generation(),
        "records": everything(&device.vault),
    });
    fs::write(folder.join("expected.json"), serde_json::to_string_pretty(&expected).unwrap() + "\n").unwrap();
    device.vault.compact().unwrap();
    device.vault.close().unwrap();
    fs::copy(&path, folder.join("keyforge.redb")).unwrap();
}
