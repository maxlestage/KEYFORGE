//! Les formats de KeyForge 2, figés : une base, ses fichiers et une sauvegarde écrits une fois
//! pour toutes (`vectors/next/`), que chaque version à venir doit relire à l'identique.
//!
//! Chaque type d'enregistrement du domaine y figure, et chaque valeur de ses énumérations : en ajouter une
//! fait échouer ces tests tant qu'elle n'a pas ses vecteurs, dans un dossier à côté.
//!
//! Un échec ici veut dire que des coffres existants ne s'ouvriraient plus : on corrige le
//! code, on ne refait pas les vecteurs. Un nouveau format s'ajoute à côté, dans son dossier.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Device, PHRASE, later};
use keyforge_crypto::SymmetricKey;
use keyforge_crypto::brocolis::Cost;
use keyforge_crypto::system_random;
use keyforge_domain::*;
use keyforge_files::BlobStore;
use keyforge_identity::NewIdentity;
use keyforge_identity::signing::Signer;
use keyforge_recovery::{BackupOptions, read_backup, write_backup};
use keyforge_share::{Body, Delivery};
use keyforge_storage::Store;
use keyforge_sync::SyncState;
use keyforge_testkit::{NOW, api_secret, login, note};
use keyforge_vault::{MasterKeys, VaultEngine, VaultError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const DOCUMENT: &[u8] = b"Un fichier confidentiel, factice.";

/// Ce qui a été ajouté au domaine depuis `next` : une petite base par dossier, avec le nouveau seulement.
const ADDED: [&str; 2] = ["next-2", "next-signature"];

/// L'empreinte de la clé de signature de `next-signature`.
const SIGNER: &str = "FE81-2C12-F3AB-4CE6";

/// Une entrée que seul l'état de la synchronisation connaît.
const ELSEWHERE: Id = Id::from_bytes([8; 16]);

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vectors/next")
}

/// Un des dossiers de [`ADDED`].
fn added(name: &str) -> PathBuf {
    folder().with_file_name(name)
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

/// Tous les types d'enregistrement que la base sait relire.
fn kinds() -> impl Iterator<Item = RecordKind> {
    (0..=u8::MAX).filter_map(RecordKind::from_u8)
}

/// Le nom d'un type dans `expected.json`, et ses enregistrements. Sans cas par défaut : un type ajouté au
/// domaine ne compile pas ici, et [`la_base_se_relit`] échoue tant que les vecteurs n'en ont pas.
fn records(kind: RecordKind, vault: &VaultEngine) -> (&'static str, Value) {
    match kind {
        RecordKind::Vault => ("vaults", all::<Vault>(vault)),
        RecordKind::Item => ("items", all::<Item>(vault)),
        RecordKind::Revision => ("revisions", all::<Revision>(vault)),
        RecordKind::Identity => ("identities", all::<Identity>(vault)),
        RecordKind::KeyMaterial => ("keys", all::<KeyMaterial>(vault)),
        RecordKind::Contact => ("contacts", all::<Contact>(vault)),
        RecordKind::ShareSession => ("sessions", all::<ShareSession>(vault)),
        RecordKind::Event => ("events", all::<Event>(vault)),
        RecordKind::Backup => ("backups", all::<BackupRecord>(vault)),
        RecordKind::File => ("files", all::<FileRecord>(vault)),
        RecordKind::Project => ("projects", all::<Project>(vault)),
        RecordKind::Settings => ("settings", all::<Settings>(vault)),
        RecordKind::Sync => ("sync", all::<SyncPart>(vault)),
        RecordKind::Message => ("messages", all::<Message>(vault)),
    }
}

fn everything(vault: &VaultEngine) -> Value {
    Value::Object(kinds().map(|kind| records(kind, vault)).map(|(name, all)| (name.into(), all)).collect())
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

/// Toutes les valeurs d'une énumération, sous leur nom écrit : `serde` les énumère en refusant une inconnue.
fn values<T: DeserializeOwned + std::fmt::Debug>(unknown: Value) -> BTreeSet<String> {
    let refusal = serde_json::from_value::<T>(unknown).unwrap_err().to_string();
    let expected = refusal.split_once("expected ").unwrap().1;
    expected.split('`').skip(1).step_by(2).map(str::to_owned).collect()
}

/// Chaque valeur de `T`, qui n'a pas de contenu.
fn each<T: DeserializeOwned + std::fmt::Debug>() -> Vec<T> {
    values::<T>("?".into()).into_iter().map(|name| serde_json::from_value(name.into()).unwrap()).collect()
}

fn expected() -> Value {
    expected_in(&folder())
}

fn expected_in(folder: &Path) -> Value {
    serde_json::from_slice(&fs::read(folder.join("expected.json")).unwrap()).unwrap()
}

#[test]
fn les_ajouts_se_relisent() {
    for folder in ADDED.map(added) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keyforge.redb");
        fs::copy(folder.join("keyforge.redb"), &path).unwrap();
        let expected = expected_in(&folder);
        let generation = expected["generation"].as_u64();
        let mut vault = VaultEngine::open(Store::open(&path).unwrap(), &masters(), generation).unwrap();
        vault.verify().unwrap();
        let expected = expected["records"].as_object().unwrap();
        assert!(!expected.is_empty());
        for (name, actual) in kinds().map(|kind| records(kind, &vault)) {
            assert!(expected.get(name).is_none_or(|expected| covers(&actual, expected)), "{name}");
        }
    }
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
    for kind in kinds() {
        let (name, actual) = records(kind, &vault);
        let expected = &expected["records"][name];
        assert!(
            !expected.as_array().unwrap().is_empty(),
            "les vecteurs n'ont aucun enregistrement « {name} »"
        );
        assert!(covers(&actual, expected), "{name}");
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

/// Renommer une valeur rendrait des coffres illisibles : les vecteurs les ont toutes, telles qu'écrites.
#[test]
fn chaque_valeur_a_ses_vecteurs() {
    let records = &expected()["records"];
    let added = ADDED.map(|name| expected_in(&added(name)));
    let found = |kind: &str, place: &str| -> BTreeSet<String> {
        let added = added.iter().filter_map(|added| added["records"][kind].as_array()).flatten();
        let records = records[kind].as_array().unwrap().iter().chain(added);
        records.map(|record| record.pointer(place).unwrap().as_str().unwrap().to_owned()).collect()
    };
    let unknown = || Value::from("?");
    assert_eq!(found("items", "/payload/type"), values::<ItemKind>(unknown()));
    assert_eq!(found("events", "/kind"), values::<EventKind>(unknown()));
    assert_eq!(found("identities", "/identity_type"), values::<IdentityType>(unknown()));
    assert_eq!(found("identities", "/status/state"), values::<IdentityStatus>(json!({"state": "?"})));
    assert_eq!(found("contacts", "/status"), values::<ContactStatus>(unknown()));
    assert_eq!(found("backups", "/mode"), values::<BackupMode>(unknown()));
    let identities = records["identities"].as_array().unwrap().iter();
    let algorithms = identities.flat_map(|identity| identity["public_keys"].as_array().unwrap());
    let algorithms: BTreeSet<_> =
        algorithms.map(|key| key["algorithm"].as_str().unwrap().to_owned()).collect();
    assert_eq!(algorithms, values::<PublicKeyAlgorithm>(unknown()));
    // Un champ vide ne prouve pas qu'il se relit.
    for item in records["items"].as_array().unwrap() {
        for (name, value) in item["payload"]["data"].as_object().unwrap() {
            assert!(!value.is_null() && value != "" && value != 0, "{} : {name}", item["title"]);
        }
    }
}

/// Trois enregistrements ne sont qu'un texte pour la base : leur propre crate doit encore les lire.
#[test]
fn ce_que_la_base_ne_comprend_pas_se_relit_aussi() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    fs::copy(folder().join("keyforge.redb"), &path).unwrap();
    let vault = VaultEngine::open(Store::open(&path).unwrap(), &masters(), None).unwrap();

    let messages = vault.all::<Message>().unwrap();
    let mut read = BTreeSet::new();
    for message in &messages {
        read.insert(match Body::decode(message.content.clone()).unwrap() {
            Body::Text(text) => text.expose().to_owned(),
            Body::Item(item) => item.title,
            Body::File(file) => {
                let (mut clear, sealed) = (Vec::new(), fs::read(folder().join("recu.kfb")).unwrap());
                keyforge_share::open_file(&file, sealed.as_slice(), &mut clear).unwrap();
                assert_eq!(clear, DOCUMENT);
                file.file_name
            }
        });
    }
    assert_eq!(read, ["Wi-Fi", "bonjour 🥦", "relevé.pdf"].map(String::from).into());
    let contacts = vault.all::<Contact>().unwrap();
    let grace = contacts.iter().find(|contact| contact.name == "Grace").unwrap();
    for message in &messages {
        let sender = keyforge_share::recognize(message.sender.as_slice().try_into().unwrap(), &contacts);
        assert_eq!(sender.trust, keyforge_share::Trust::Verified(grace.id));
    }

    // La conversation reprend là où elle s'était arrêtée.
    let sessions = vault.all::<ShareSession>().unwrap();
    let keys = vault.all::<KeyMaterial>().unwrap();
    let key = keys.iter().find(|key| key.identity == messages[0].identity).unwrap();
    let answer = Body::text("merci");
    let sent = keyforge_share::send(key, grace, &sessions, &answer, Delivery::Conversation, NOW).unwrap();
    assert_eq!(sent.session.unwrap().id, sessions[0].id);

    let parts = vault.all::<SyncPart>().unwrap();
    let state = SyncState::from_parts(parts.iter().map(|part| part.state.expose().as_bytes())).unwrap();
    assert_eq!(state.restored_at(ELSEWHERE), Some(NOW));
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
    assert_eq!(json!(contents.settings), expected["records"]["settings"][0]["values"]);
    let staged = backup.staged_files().unwrap();
    assert_eq!(staged.read(&contents.files[0]).unwrap().expose(), DOCUMENT);
}

/// La clé de signature d'un contact, ajoutée après `next` : ses octets, et ce que l'app en montre.
#[test]
fn la_cle_de_signature_d_un_contact_se_relit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    fs::copy(added("next-signature").join("keyforge.redb"), &path).unwrap();
    let vault = VaultEngine::open(Store::open(&path).unwrap(), &masters(), None).unwrap();
    let contacts = vault.all::<Contact>().unwrap();
    let signer = Signer::from_bytes(contacts[0].signing_key.as_ref().unwrap()).unwrap();
    assert_eq!((contacts.len(), signer.fingerprint.as_str()), (1, SIGNER));
    // Un contact d'avant n'en a pas.
    let older = expected()["records"]["contacts"].clone();
    let older: Vec<Contact> = serde_json::from_value(older).unwrap();
    assert!(older.iter().all(|contact| contact.signing_key.is_none()));
}

/// Écrit le dernier dossier de [`ADDED`], une seule fois. Le suivant aura le sien.
#[test]
#[ignore = "écrit vectors/next-signature, une fois pour toutes"]
fn ecrire_les_ajouts() {
    let folder = added("next-signature");
    assert!(!folder.exists(), "les vecteurs existent déjà et ne se refont pas");
    let work = tempfile::tempdir().unwrap();
    let path = work.path().join("keyforge.redb");
    let mut device = Device::on(Store::create(&path).unwrap(), &masters());
    // La graine publique et factice 07…07.
    let signer = keyforge_identity::signing::import("Grace signe", &"07".repeat(32).into(), NOW).unwrap();
    let contact = Contact {
        id: Id::from_bytes([3; 16]),
        name: "Grace".into(),
        bundle: vec![1; 40],
        fingerprint: "ABCD-EFGH-JKLM-NPQR".into(),
        bundle_at: Some(NOW),
        status: ContactStatus::Verified,
        verified_at: Some(NOW),
        signing_key: Some(signer.identity.public_keys[0].bytes.clone()),
        created_at: NOW,
        updated_at: later(1),
    };
    device.vault.transaction(|tx| tx.put(&contact)).unwrap();
    let expected = json!({
        "generation": device.vault.generation(),
        "records": { "contacts": all::<Contact>(&device.vault) },
    });
    device.vault.compact().unwrap();
    device.vault.close().unwrap();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("expected.json"), serde_json::to_string_pretty(&expected).unwrap() + "\n").unwrap();
    fs::copy(&path, folder.join("keyforge.redb")).unwrap();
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
    let site = Project {
        id: Id::random(),
        name: "Site vitrine".into(),
        description: "Paiements".into(),
        environments: vec!["production".into(), "test".into()],
        created_at: NOW,
        updated_at: later(3),
    };
    device.vault.transaction(|tx| tx.put(&site)).unwrap();
    let mut key = api_secret(project, "STRIPE_KEY", "sk_test_factice");
    if let Payload::ApiSecret(secret) = &mut key.payload {
        secret.rotate_every_days = Some(90);
        secret.rotated_at = Some(NOW);
        secret.project = Some(site.id);
        secret.service = "Stripe".into();
        secret.environment = "production".into();
    }
    device.vault.save_item(key.clone(), NOW).unwrap();
    for (title, payload) in [
        (
            "Clé SSH",
            Payload::SshKey(SshKey {
                algorithm: "ssh-ed25519".into(),
                public_key: "ssh-ed25519 AAAAfactice ada@mac".into(),
                private_key: "-----BEGIN OPENSSH PRIVATE KEY-----\nfactice\n".into(),
                passphrase: "ouvre la clé".into(),
                fingerprint: "SHA256:factice".into(),
            }),
        ),
        (
            "Certificat",
            Payload::Certificate(Certificate {
                pem: "-----BEGIN CERTIFICATE-----\nfactice\n".into(),
                private_key: "-----BEGIN PRIVATE KEY-----\nfactice\n".into(),
                subject: "CN=ada.example".into(),
                issuer: "CN=Autorité factice".into(),
                fingerprint: "ab".repeat(32),
                not_before: Some(NOW),
                not_after: Some(later(2_000_000)),
            }),
        ),
        ("Code seul", Payload::Otp(Otp { uri: "otpauth://hotp/A?secret=JBSWY3DPEHPK3PXP&counter=3".into() })),
        (
            "Secours",
            Payload::Recovery(RecoveryCodes {
                service: "Banque".into(),
                codes: vec![RecoveryCode { code: "1111-2222".into(), used_at: Some(NOW) }],
            }),
        ),
        (
            "Carte",
            Payload::Payment(Payment {
                holder: "Ada Lovelace".into(),
                number: "4242 4242 4242 4242".into(),
                expiry_month: 12,
                expiry_year: 2030,
                security_code: "123".into(),
                pin: "0000".into(),
            }),
        ),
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
    // Grace écrit à Ada : une vraie conversation, et son message encore à ranger.
    let ada = keyforge_identity::brocolis::create("Ada", NOW, &mut system_random()).unwrap();
    let grace = keyforge_identity::brocolis::create("Grace", NOW, &mut system_random()).unwrap();
    let bundle = |new: &NewIdentity| keyforge_share::own_bundle(&new.material).unwrap();
    let contact = |name, new: &NewIdentity| {
        let added = keyforge_share::add_contact(name, &bundle(new), &[], &[], NOW).unwrap().contact;
        keyforge_share::verify_contact(&added, &added.fingerprint, NOW).unwrap()
    };
    let (to_ada, from_grace) = (contact("Ada", &ada), contact("Grace", &grace));
    // Un message de chaque sorte, dans la même conversation. Le fichier voyage à part.
    let mut sealed = Vec::new();
    let shared = keyforge_share::seal_file(DOCUMENT, &mut sealed, "relevé.pdf", "application/pdf").unwrap();
    let gift = login(home, "Wi-Fi", "maison", "mot de passe factice", "");
    let bodies = [Body::text("bonjour 🥦"), Body::item(&gift).unwrap(), Body::File(shared)];
    let (mut key, mut sessions, mut waiting) = (ada.material.clone(), Vec::new(), Vec::new());
    let mut sending = Vec::new();
    for body in &bodies {
        let delivery = Delivery::Conversation;
        let sent = keyforge_share::send(&grace.material, &to_ada, &sending, body, delivery, NOW).unwrap();
        sending = sent.session.into_iter().collect();
        let (keys, contacts) = ([key.clone()], [from_grace.clone()]);
        let received = keyforge_share::receive(&sent.token, &keys, &sessions, &contacts, NOW).unwrap();
        key = received.key.unwrap_or(key);
        sessions = received.session.into_iter().collect();
        waiting.push(Message {
            id: Id::random(),
            identity: received.identity,
            sender: received.sender.identity_key.to_vec(),
            content: received.text,
            received_at: NOW,
            expires_at: NOW.plus_days(90),
        });
    }
    let signer = keyforge_identity::signing::create("Ada signe", NOW, &mut system_random()).unwrap();
    // Ce que ces deux-là n'ont pas : les autres types, états et algorithmes.
    let other = |name: &str, identity_type, status, algorithms: &[PublicKeyAlgorithm]| Identity {
        id: Id::random(),
        name: name.into(),
        identity_type,
        public_keys: algorithms
            .iter()
            .map(|&algorithm| PublicKey { algorithm, bytes: vec![9; 32] })
            .collect(),
        private_keys: Vec::new(),
        fingerprint: "SHA256:factice".into(),
        created_at: NOW,
        expires_at: Some(later(3_000_000)),
        status,
        protocol_version: 1,
    };
    let revoked = IdentityStatus::Revoked { at: later(4), reason: "Mac vendu".into() };
    let rotated = IdentityStatus::Rotated { at: later(5), by: signer.identity.id };
    let others = [
        other("Ancien Mac", IdentityType::Ssh, revoked, &each::<PublicKeyAlgorithm>()),
        other("ada.example", IdentityType::Certificate, rotated, &[PublicKeyAlgorithm::X509]),
    ];
    let card = Payload::Identity(IdentityRef { identity: ada.identity.id });
    device.vault.save_item(Item::new(home, "Mon identité", card, NOW), NOW).unwrap();

    let mut state = SyncState::new();
    state.restored([ELSEWHERE], NOW);
    let mut settings = Settings { id: Settings::ID, values: Default::default() };
    settings.values.insert("apparence".into(), "clair".into());
    device
        .vault
        .transaction(|tx| {
            for new in [&ada, &signer] {
                tx.put(&new.identity)?;
                tx.put(&new.material)?;
            }
            tx.put(&key)?;
            tx.put(&sessions[0])?;
            for identity in &others {
                tx.put(identity)?;
            }
            tx.put(&from_grace)?;
            for status in each::<ContactStatus>() {
                if status != ContactStatus::Verified {
                    let name = format!("Un contact {status:?}");
                    tx.put(&Contact {
                        id: Id::random(),
                        name,
                        bundle: vec![1; 40],
                        status,
                        ..from_grace.clone()
                    })?;
                }
            }
            for message in &waiting {
                tx.put(message)?;
            }
            tx.put(&settings)?;
            for (number, part) in state.to_parts().unwrap() {
                let state = String::from_utf8(part.to_vec()).unwrap().into();
                tx.put(&SyncPart { id: SyncPart::id_of(number), state })?;
            }
            for kind in each::<EventKind>() {
                tx.put(&Event { id: Id::random(), at: NOW, kind, subject: Some(home), count: Some(2) })?;
            }
            for mode in each::<BackupMode>() {
                tx.put(&BackupRecord {
                    id: Id::random(),
                    created_at: NOW,
                    mode,
                    items: 3,
                    size: 10,
                    sha256: "ab".into(),
                    verified_at: Some(NOW),
                })?;
            }
            Ok::<_, VaultError>(())
        })
        .unwrap();

    fs::create_dir_all(folder.join("blobs")).unwrap();
    let mut contents = device.contents();
    contents.settings = settings.values;
    let options = BackupOptions { mode: BackupMode::Archive, cost: Cost::Minimum, now: NOW };
    let mut out = Vec::new();
    write_backup(&contents, &device.blobs, PHRASE, options, &mut out).unwrap();
    fs::write(folder.join("archive.keyforge"), out).unwrap();
    fs::write(folder.join("recu.kfb"), sealed).unwrap();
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
