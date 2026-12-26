//! Réécrit `fuzz/seeds/` : `cargo +nightly run --example seeds`, depuis `fuzz/`.
//!
//! Les graines viennent des vecteurs de KeyForge 1, des fichiers d'exemple des crates et
//! d'enregistrements construits ici. Leur premier caractère choisit le chemin de la cible.

use keyforge_crypto::brocolis::{Cost, open_text, protect_key, seal_text};
use keyforge_crypto::{Context, seal, stream, wrap_key};
use keyforge_domain::*;
use keyforge_fuzz::{NOW, PHRASE, SECTIONS, VAULT, backup_clear, key, login, seal_backup};
use keyforge_identity::ssh::SshPrivateKey;
use keyforge_share::{Body, Delivery, add_contact, own_bundle, seal_file, send};
use keyforge_testkit::deterministic;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const OTP: &str = "otpauth://totp/Banque:ada?secret=JBSWY3DPEHPK3PXP&issuer=Banque&digits=6&period=30";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn file(path: &str) -> Vec<u8> {
    fs::read(root().join(path)).unwrap()
}

fn seed(target: &str, name: &str, parts: &[&[u8]]) {
    let dir = root().join("fuzz/seeds").join(target);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), parts.concat()).unwrap();
}

/// L'intérieur d'une enveloppe PEM ou d'un jeton.
fn base64(text: &str) -> Vec<u8> {
    use base64::Engine;
    let body: String = text.lines().filter(|line| !line.starts_with("-----")).collect();
    base64::engine::general_purpose::STANDARD.decode(body).unwrap()
}

fn id(byte: u8) -> Id {
    Id::from_bytes([byte; 16])
}

fn main() {
    let _ = fs::remove_dir_all(root().join("fuzz/seeds"));
    seals();
    records_and_backups();
    share();
    imports();
    legacy();
    otp();
    keys_and_certificates();
    others();
    sync();
    autofill();
}

fn seals() {
    let (key, context) = (key(), Context::new("fuzz"));
    seed("seal", "sceau", &[b"0", &seal(&key, &context, b"secret").unwrap()]);
    seed("seal", "cle", &[b"0", &wrap_key(&key, &context, &key).unwrap()]);
    seed("seal", "flux", &[b"1", &stream::seal_all(&key, &context, b"contenu").unwrap()]);
    seed("seal", "clair", &[b"2\x80\x01", b"un clair quelconque"]);
    seed("seal", "rempli", &[b"3", &brocolis_proto::remplissage::pad(b"texte")]);
    seed("seal", "texte", &[b"4", seal_text(&key, "Salut").unwrap().as_bytes()]);
    seed("seal", "phrase", &[b"4", protect_key(&key, PHRASE, Cost::Minimum).unwrap().as_bytes()]);
}

/// Un enregistrement de chaque type, tous reliés.
struct World {
    vault: Vault,
    items: Vec<Item>,
    revision: Revision,
    identity: Identity,
    key: KeyMaterial,
    contact: Contact,
    project: Project,
    file: FileRecord,
}

fn world() -> World {
    let vault =
        Vault { id: VAULT, icon: "lock".into(), color: "bleu".into(), ..Vault::new("Personnel", NOW) };
    let project = Project {
        id: id(20),
        name: "Site".into(),
        description: "Vitrine".into(),
        environments: vec!["production".into(), "test".into()],
        created_at: NOW,
        updated_at: NOW,
    };
    let identity = Identity {
        id: id(21),
        name: "Signature".into(),
        identity_type: IdentityType::Signing,
        public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: vec![1; 32] }],
        private_keys: vec![id(22)],
        fingerprint: "AAAA-1".into(),
        created_at: NOW,
        expires_at: Some(NOW.plus_days(10)),
        status: IdentityStatus::Rotated { at: NOW, by: id(21) },
        protocol_version: 1,
    };
    let file = FileRecord {
        id: id(23),
        vault: VAULT,
        key: SecretBytes::new(vec![7; 32]),
        file_name: "passeport.pdf".into(),
        mime: "application/pdf".into(),
        size: 7,
        sha256: "00".repeat(32),
        created_at: NOW,
    };
    let mut bank = login(1, "Banque", "ada", "Azerty-2026!", "https://banque.example");
    if let Payload::Login(login) = &mut bank.payload {
        login.otp = Some(OTP.into());
        login.password_changed_at = Some(NOW);
    }
    bank.tags = vec!["perso".into()];
    bank.folder = "Argent/Comptes".into();
    bank.notes = "Conseiller : Zoé".into();
    bank.fields = vec![CustomField { label: "Agence".into(), value: "12".into(), hidden: true }];
    bank.expires_at = Some(NOW.plus_days(3));
    let mut old = bank.clone();
    old.title = "Ancienne banque".into();
    let item = |byte, title: &str, payload| Item { id: id(byte), ..Item::new(VAULT, title, payload, NOW) };
    let mut trashed = item(2, "Note", Payload::SecureNote(SecureNote { content: "à jeter".into() }));
    trashed.trashed_at = Some(NOW);
    let passkey = Passkey {
        relying_party: "site.example".into(),
        username: "ada".into(),
        user_handle: SecretBytes::new(vec![1; 8]),
        credential_id: vec![2; 32],
        private_key: SecretBytes::new(vec![3; 32]),
    };
    let items = vec![
        bank,
        trashed,
        item(
            3,
            "Stripe",
            Payload::ApiSecret(ApiSecret {
                name: "STRIPE_KEY".into(),
                value: "sk_test_1".into(),
                service: "Stripe".into(),
                project: Some(project.id),
                environment: "test".into(),
                rotated_at: Some(NOW),
                rotate_every_days: Some(90),
            }),
        ),
        item(4, "Clé", Payload::Identity(IdentityRef { identity: identity.id })),
        item(
            5,
            "Passeport",
            Payload::Document(Document {
                file: file.id,
                file_name: file.file_name.clone(),
                mime: file.mime.clone(),
                size: file.size,
            }),
        ),
        item(6, "Passkey", Payload::Passkey(passkey)),
        item(
            7,
            "Secours",
            Payload::Recovery(RecoveryCodes {
                service: "Forge".into(),
                codes: vec![
                    RecoveryCode { code: "aaaa-1111".into(), used_at: Some(NOW) },
                    RecoveryCode { code: "bbbb-2222".into(), used_at: None },
                ],
            }),
        ),
        item(
            8,
            "Carte",
            Payload::Payment(Payment {
                holder: "Ada".into(),
                number: "4242424242424242".into(),
                expiry_month: 12,
                expiry_year: 2030,
                ..Payment::default()
            }),
        ),
    ];
    World {
        key: KeyMaterial { id: id(22), identity: identity.id, secret: SecretBytes::new(vec![9; 32]) },
        contact: Contact {
            id: id(24),
            name: "Grace".into(),
            bundle: vec![1; 40],
            fingerprint: "WXYZ".into(),
            bundle_at: Some(NOW),
            status: ContactStatus::Verified,
            verified_at: Some(NOW),
            signing_key: Some(vec![7; 32]),
            created_at: NOW,
            updated_at: NOW,
        },
        revision: Revision { id: id(25), item: old, replaced_at: NOW },
        vault,
        items,
        identity,
        project,
        file,
    }
}

fn json(value: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn records_and_backups() {
    let world = world();
    let line =
        |kind: RecordKind, json: Vec<u8>| [format!("{} ", kind as u8).as_bytes(), &json, b"\n"].concat();
    let vault = line(RecordKind::Vault, json(&world.vault));
    let items: Vec<u8> = world.items.iter().flat_map(|item| line(RecordKind::Item, json(item))).collect();
    let session = ShareSession {
        id: id(26),
        contact: world.contact.id,
        identity: world.identity.id,
        state: "{}".into(),
        last_used_at: NOW,
    };
    let event =
        Event { id: id(27), at: NOW, kind: EventKind::Imported, subject: Some(VAULT), count: Some(3) };
    let backup = BackupRecord {
        id: id(28),
        created_at: NOW,
        mode: BackupMode::Archive,
        items: 3,
        size: 10,
        sha256: "ab".into(),
        verified_at: Some(NOW),
    };
    let mut values = serde_json::Map::new();
    values.insert("lock_after".into(), 60.into());
    let settings = Settings { id: Settings::ID, values: values.clone() };
    let part = SyncPart { id: SyncPart::id_of(0), state: "{\"format\":1}".into() };
    let message = Message {
        id: id(29),
        identity: world.identity.id,
        sender: vec![5; 32],
        content: "Salut".into(),
        received_at: NOW,
        expires_at: NOW.plus_days(90),
    };
    let others = [
        line(RecordKind::Revision, json(&world.revision)),
        line(RecordKind::Identity, json(&world.identity)),
        line(RecordKind::KeyMaterial, json(&world.key)),
        line(RecordKind::Contact, json(&world.contact)),
        line(RecordKind::ShareSession, json(&session)),
        line(RecordKind::Event, json(&event)),
        line(RecordKind::Backup, json(&backup)),
        line(RecordKind::File, json(&world.file)),
        line(RecordKind::Project, json(&world.project)),
        line(RecordKind::Settings, json(&settings)),
        line(RecordKind::Sync, json(&part)),
        line(RecordKind::Message, json(&message)),
    ];
    seed("record", "entrees", &[b"1", &vault, &items]);
    seed("record", "autres", &[b"1", &vault, &others.concat()]);
    for (name, action) in [("valeur", b'0'), ("cle", b'1'), ("octets", b'2'), ("retrait", b'3')] {
        seed("record", name, &[b"0", &[4, action - b'0'], &[1; 40]]);
    }

    let mut entry = serde_json::to_value(&world.file).unwrap();
    entry.as_object_mut().unwrap().remove("key");
    let sections = [
        json(&[&world.vault]),
        json(&world.items),
        json(&[&world.revision]),
        json(&[&world.identity]),
        json(&[&world.key]),
        json(&[&world.contact]),
        json(&[&world.project]),
        json(&values),
        json(&[&entry]),
    ];
    assert_eq!(sections.len(), SECTIONS.len());
    let lines = sections.join(&b'\n');
    seed("backup", "archive", &[b"4", &lines, b"\ncontenu"]);
    let empty = b"[]".to_vec();
    let mut few = sections.clone();
    for index in [2, 3, 4, 5, 6, 8] {
        few[index] = empty.clone();
    }
    seed("backup", "complete", &[b"2", &few.join(&b'\n')]);
    few[0] = empty;
    seed("backup", "selective", &[b"3", &few.join(&b'\n')]);
    let slices: Vec<&[u8]> = few.iter().map(Vec::as_slice).collect();
    let clear = backup_clear("selective", &slices, &[]).unwrap();
    seed("backup", "clair", &[b"1", &clear]);
    let token = protect_key(&key(), PHRASE, Cost::Minimum).unwrap();
    let header = json(&serde_json::json!({ "key": token }));
    let header =
        [b"KEYFORGE-BACKUP\n".as_slice(), &[0, 1], &(header.len() as u32).to_be_bytes(), &header].concat();
    let clear = backup_clear("complete", &[], &[]).unwrap();
    seed("backup", "conteneur", &[b"0", &seal_backup(&header, &key(), &clear)]);
}

fn share() {
    // Les mêmes appareils que la cible.
    let device = |seed: &str, byte: u8| {
        let device = brocolis_proto::Device::generate(&mut deterministic(seed), NOW.seconds(), true);
        KeyMaterial {
            id: id(byte),
            identity: id(byte + 1),
            secret: SecretBytes::from(device.to_json().as_bytes()),
        }
    };
    let (alice, bob) = (device("alice", 1), device("bob", 3));
    let bundle = own_bundle(&bob).unwrap();
    let contact = add_contact("Bob", &bundle, &[], &[], NOW).unwrap().contact;
    let message = |body: &Body| send(&alice, &contact, &[], body, Delivery::Standalone, NOW).unwrap().token;
    let token = message(&Body::text("Salut"));
    seed("share", "message", &[b"0Ouvre : ", token.as_bytes()]);
    let inner = token.trim_start_matches("[[BROCOLIS:v4:").trim_end_matches("]]");
    seed("share", "jeton", &[b"1", &base64(inner)]);
    let carla = own_bundle(&device("carla", 5)).unwrap();
    seed("share", "paquet", &[b"0", carla.to_text().as_bytes()]);
    seed("share", "paquet-octets", &[b"2", &carla.to_bytes()]);
    // Le clair d'une entrée et d'un fichier, tel que le destinataire le déchiffre.
    let clear = |body: &Body| {
        let keys = std::slice::from_ref(&bob);
        let mut device =
            brocolis_proto::Device::from_json(core::str::from_utf8(keys[0].secret.expose()).unwrap())
                .unwrap();
        let token = brocolis_proto::Token4::decode(&message(body)).unwrap();
        let (_, content) = device.accept4(&token, NOW.seconds(), &mut deterministic("x")).unwrap();
        match content {
            brocolis_proto::Content::Text(text) => text,
            brocolis_proto::Content::Distribution(_) => unreachable!(),
        }
    };
    for (item, name) in world().items.iter().zip(["identifiant", "note", "api"]) {
        seed("share", name, &[b"3", clear(&Body::item(item).unwrap()).as_bytes()]);
    }
    let file = seal_file(b"contenu".as_slice(), Vec::new(), "a.pdf", "application/pdf").unwrap();
    seed("share", "fichier", &[b"3", clear(&Body::File(file)).as_bytes()]);
    seed("share", "octets", &[b"4KFB1\x01", &[0; 40]]);
}

fn imports() {
    let csv = [
        ("apple", format!("\u{FEFF}Title,URL,Username,Password,Notes,OTPAuth\r\nBanque,https://banque.example/,moi,\"p,\"\"1\"\"\n\",\"Une note\nsur deux lignes\",{OTP}\r\n,https://www.forum.example/,,p2,,\r\n,,,,,\r\n")),
        ("chrome", "name,url,username,password,note\nexemple.fr,https://exemple.fr/,moi,secret,à garder\nexemple.fr,https://exemple.fr/,moi,secret,à garder\n".into()),
        ("firefox", "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\"https://a.example\",\"moi\",\"p\",\"Zone\",\"https://a.example\",\"{dbd4b1cc-7a5f-4a1f-9e1c-6b2f7f6c1a11}\",\"1600000000000\",\"x\",\"1650000000000\"\n".into()),
        ("bitwarden", "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\nTravail,1,login,Serveur,note,\"PIN: 1234\nCommentaire: a\",1,\"https://a.example/x,y,https://b.example\",moi,p,JBSWY3DPEHPK3PXP\n,,note,Journal,Cher journal,,0,,,,\n".into()),
        ("onepassword", "Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes\nForum,https://forum.example,moi,p,,true,false,perso;travail,note\n".into()),
        ("dashlane", "username,username2,username3,title,password,note,url,category,otpSecret\nmoi,,,Site,p,note,https://site.example,Perso,\n".into()),
        ("quelconque", "Nom;Adresse;Login;Mot de passe;Autre\nSite;https://site.example;moi;secret;libre\n".into()),
    ];
    for (name, text) in csv {
        seed("import", name, &[text.as_bytes()]);
    }
    let bitwarden = r#"{"encrypted":false,"folders":[{"id":"f1","name":"Travail"}],"collections":[{"id":"c1","name":"Équipe"}],"items":[
{"id":"3b1f8a52-0c0e-4b7e-9f0a-7d2f3c4b5a69","folderId":"f1","collectionIds":["c1"],"type":1,"name":"Serveur","notes":null,"favorite":true,"reprompt":1,"fields":[{"name":"PIN","value":"1234","type":1},{"name":"Lié","value":null,"type":3,"linkedId":100}],"login":{"uris":[{"match":null,"uri":"https://a.example"}],"username":"moi","password":"p","totp":"JBSWY3DPEHPK3PXP","fido2Credentials":[]},"passwordHistory":[{"lastUsedDate":"2024-01-02T03:04:05.678Z","password":"vieux"}],"creationDate":"2020-01-02T03:04:05.678Z","revisionDate":"2021-01-02T03:04:05Z"},
{"type":2,"name":"Note","notes":"texte","secureNote":{"type":0}},
{"type":3,"name":"Carte","card":{"cardholderName":"Ada","brand":"Visa","number":"4242424242424242","expMonth":"4","expYear":"2030","code":"123"}},
{"type":4,"name":"Moi","identity":{"title":"Mme","firstName":"Ada","email":"ada@example.org"}},
{"type":5,"name":"Clé","sshKey":{"privateKey":"x","publicKey":"ssh-ed25519 AAAA","keyFingerprint":"SHA256:x"}}]}"#;
    seed("import", "bitwarden-json", &[bitwarden.as_bytes()]);
    let world = world();
    let export =
        keyforge_formats::export_plaintext_json(std::slice::from_ref(&world.vault), &world.items, NOW)
            .unwrap();
    seed("import", "keyforge-json", &[export.expose().as_bytes()]);
    seed("import", "keyforge-1", &[&file("vectors/legacy/vault-array.plain.json")]);
}

fn legacy() {
    let sealed = file("vectors/legacy/vault-v2.sealed.txt");
    let clear = open_text(&key(), core::str::from_utf8(&sealed).unwrap().trim()).unwrap();
    seed("legacy", "coffre-scelle", &[b"0", &sealed]);
    seed("legacy", "coffre", &[b"1", clear.as_bytes()]);
    seed("legacy", "liste", &[b"1", &file("vectors/legacy/vault-array.plain.json")]);
    let backup = r#"{"exportedAt":"2026-12-31T23:59:59Z","format":"keyforge-vault","items":[{"createdAt":"2025-01-01T00:00:00Z","id":"0A0A0A0A-0A0A-4A0A-8A0A-0A0A0A0A0A0A","isFavorite":true,"notes":"n","password":"p","title":"T","totp":"JBSWY3DPEHPK3PXP","updatedAt":"2025-01-02T00:00:00Z","username":"u","website":"site.example"}],"version":1}"#;
    seed("legacy", "sauvegarde", &[b"2", backup.as_bytes()]);
    seed("legacy", "sauvegarde-v4", &[b"3", &file("vectors/legacy/backup-array.txt")]);
    seed("legacy", "identite", &[b"4", &file("vectors/legacy/device.json")]);
}

fn otp() {
    seed("otp", "totp", &[b"0", OTP.as_bytes()]);
    seed(
        "otp",
        "hotp",
        &[b"0otpauth://hotp/A%3Ab?secret=JBSWY3DPEHPK3PXP&counter=41&algorithm=SHA512&digits=8"],
    );
    seed("otp", "steam", &[b"0otpauth://totp/Steam:ada?secret=JBSWY3DPEHPK3PXP&encoder=steam"]);
    seed("otp", "secret", &[b"0jbsw y3dp-ehpk 3pxp"]);
    seed("otp", "secours", &[b"0- aaaa-1111\n* bbbb 2222\n\ncccc\n"]);
    let export = "CjEKCkhlbGxvId6tvu8SGEV4YW1wbGU6YWxpY2VAZ29vZ2xlLmNvbRoHRXhhbXBsZTAC";
    seed("otp", "migration", &[b"0otpauth-migration://offline?data=", export.as_bytes()]);
    seed("otp", "protobuf", &[b"1", &base64(export)]);
    seed("otp", "protobuf-hotp", &[b"1\x0a\x18\x0a\x0aHello!\xde\xad\xbe\xef\x12\x02ab\x20\x02\x28\x02\x30\x01\x38\x29\x18\x02\x20\x01\x28\x07"]);
}

fn keys_and_certificates() {
    let fixtures = "crates/keyforge-identity/tests/fixtures";
    for name in ["ed25519", "p256", "rsa", "ed25519_ctr"] {
        let pem = file(&format!("{fixtures}/ssh/{name}"));
        seed("ssh_key", name, &[b"0", &pem]);
        if name != "rsa" {
            seed("ssh_key", &format!("{name}-octets"), &[b"1", &base64(core::str::from_utf8(&pem).unwrap())]);
        }
        seed("ssh_key", &format!("{name}-publique"), &[b"0", &file(&format!("{fixtures}/ssh/{name}.pub"))]);
    }
    // Chiffrée par la fausse dérivation : la cible sait donc l'ouvrir.
    let pem = SecretString::from(core::str::from_utf8(&file(&format!("{fixtures}/ssh/ed25519"))).unwrap());
    let key = SshPrivateKey::import(&pem, None).unwrap();
    let pem = key.export(Some(&PHRASE.into()), &mut deterministic("ssh")).unwrap();
    seed("ssh_key", "chiffree-octets", &[b"1", &base64(pem.expose())]);

    for name in ["chaine.pem", "rsa.pem", "p384.pem"] {
        seed("certificate", name, &[b"0", &file(&format!("{fixtures}/x509/{name}"))]);
    }
    for name in ["feuille.der", "racine.pem", "p256.pem"] {
        let bytes = file(&format!("{fixtures}/x509/{name}"));
        let der = if name.ends_with(".der") { bytes } else { base64(core::str::from_utf8(&bytes).unwrap()) };
        seed("certificate", &format!("{name}-octets"), &[b"0", &der]);
    }
    for name in ["p256.key", "feuille.sec1.key", "racine.key"] {
        let pem = file(&format!("{fixtures}/x509/{name}"));
        seed("certificate", name, &[b"2", &pem]);
        seed("certificate", &format!("{name}-octets"), &[b"3", &base64(core::str::from_utf8(&pem).unwrap())]);
    }
}

fn others() {
    seed("dotenv", "complet", &["\u{FEFF}# commentaire\r\nexport A=un  # note\r\nB='litt\\éral'\r\nC=\"deux\\nlignes\r\net \\\"fin\\\"\" # x\r\nA=#fff\r\n".as_bytes()]);
    seed("dotenv", "problemes", &[b"SANS EGAL\n1A=x\nA='oubli\nB='#x'\nC=\"a\" b\nD=\nE = v \r"]);
    seed("passkey", "creation", &[b"7site.example\0ada\0utilisateur\0\xf9\x08"]);
    seed("passkey", "rangee", &[b"3site.example\0ada\0utilisateur\0", &[3; 32]]);
    let list = "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8:42\r\n0000000000000000000000000000000000000000\n9cf95dacd226dcf43da376cdb6cbba7035218921:7\n";
    seed("leaks", "liste", &[b"5\xef\xbb\xbf", list.as_bytes()]);
    seed(
        "leaks",
        "mots-de-passe",
        &["0Password123!\npassword124\nabcabcabc\nÉté🥦e\u{301}2027\n1234567890".as_bytes()],
    );
}

/// Des éléments et un état tels que `keyforge-sync` les écrit.
fn sync() {
    use keyforge_sync::SyncState;
    use serde_json::json as value;
    let world = world();
    let mut newer = world.items[0].clone();
    newer.title = "Banque, vue d'ailleurs".into();
    newer.updated_at = Millis(NOW.0 + 1);
    let element =
        |body: serde_json::Value| [json(&value!({ "at": NOW.0 + 1, "body": body })), b"\n".to_vec()].concat();
    let other = Vault { id: id(9), ..Vault::new("Coffre", NOW) };
    let contents = [
        element(value!({ "vault": { "vault": world.vault, "birth": null } })),
        element(value!({ "item": newer })),
        element(value!({ "project": world.project })),
        element(value!({ "vault": { "vault": other, "birth": id(50) } })),
        element(value!({ "settings": { "theme": "clair" } })),
    ];
    seed("sync", "contenus", &[b"1", &contents.concat()]);
    let deleted = [
        element(value!({ "deleted": { "id": id(1), "kind": "item" } })),
        element(value!({ "deleted": { "id": id(9), "kind": "vault", "vault": other } })),
        element(value!({ "deleted": { "id": id(20), "kind": "project" } })),
    ];
    seed("sync", "suppressions", &[b"1", &deleted.concat()]);
    seed("sync", "octets", &[b"0", &[1; 80]]);
    let mut state = SyncState::new();
    state.restored([id(1), id(2)], NOW);
    state.deleted_in_keyforge_1(id(3), NOW);
    state.delete_item(&world.items[2], NOW);
    state.delete_vault(&other, NOW);
    let parts: Vec<Vec<u8>> = state.to_parts().unwrap().values().map(|part| part.to_vec()).collect();
    seed("sync", "etat", &[b"2", &parts.join(&b'\n')]);
}

/// Un instantané et des dépôts, en clair : la cible les scelle.
fn autofill() {
    use serde_json::json as value;
    let passkey = match &world().items[5].payload {
        Payload::Passkey(passkey) => value!(passkey),
        _ => unreachable!(),
    };
    let entry = value!({
        "id": id(1), "title": "Banque", "sites": ["https://banque.example"], "username": "ada",
        "password": "un", "changed": NOW, "otp": OTP, "passkeys": [passkey], "favorite": true,
        "updated": NOW,
    });
    let snapshot = value!({ "version": 1, "entries": [entry], "ingested": [id(60)], "synced": true });
    let deposit =
        |action: serde_json::Value| json(&value!({ "version": 1, "at": NOW.0 + 5, "action": action }));
    let deposits = [
        deposit(value!({
            "type": "login", "item": id(1), "title": "Banque", "site": "banque.example", "username": "ada",
            "password": "deux",
        })),
        deposit(value!({
            "type": "login", "item": id(40), "title": "Forum", "site": "forum.example", "username": "ada",
            "password": "x",
        })),
        deposit(
            value!({ "type": "passkey", "item": id(41), "title": "Site", "near": id(1), "passkey": passkey }),
        ),
        deposit(value!({
            "type": "counter", "item": id(1), "otp": "otpauth://hotp/A?secret=JBSWY3DPEHPK3PXP&counter=4",
        })),
    ];
    let deposits = deposits.join(&b'\n');
    seed("autofill", "extension", &[b"1", &json(&snapshot), b"\n", &deposits]);
    seed("autofill", "depots", &[b"2", &deposits]);
    seed("autofill", "reprise", &[b"3", &json(&snapshot), b"\n", &deposits]);
    seed("autofill", "octets", &[b"0", &[1; 80]]);
}
