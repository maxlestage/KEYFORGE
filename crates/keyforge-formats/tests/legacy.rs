//! Les données de KeyForge 1, écrites par le vrai code Swift de l'app (`vectors/legacy`),
//! relues à l'identique ; et l'inverse, avec `scripts/vecteurs-legacy.sh`.

// clippy.toml n'autorise ces raccourcis que dans les fonctions `#[test]`, pas dans leurs aides.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use brocolis_proto::paquet::IdentitySecret;
use brocolis_proto::{Content, Device, Token4};
use keyforge_auth::{Otp, OtpKind};
use keyforge_crypto::brocolis::Cost;
use keyforge_crypto::{CryptoError, SymmetricKey};
use keyforge_domain::{CustomField, Id, Item, Limits, Login, Millis, Payload, SecureNote};
use keyforge_formats::{
    FormatError, IgnoreReason, Import, NoticeKind, Source, Target, VaultV1, decode_vault_v1, detect,
    encode_backup_v1, import, is_backup_v1, is_sealed_vault_v1, open_backup_v1,
};
use keyforge_testkit::NOW;
use proptest::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// Une entrée telle que Swift la lit.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Expected {
    id: String,
    title: String,
    username: String,
    website: String,
    password: String,
    notes: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    totp: Option<String>,
    favorite: bool,
    created_at: i64,
    updated_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
}

fn read(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vectors/legacy").join(name);
    std::fs::read_to_string(path).unwrap()
}

fn expected(name: &str) -> Vec<Expected> {
    serde_json::from_str(&read(name)).unwrap()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Secrets {
    vault_key_hex: String,
    phrase: String,
}

fn secrets() -> Secrets {
    serde_json::from_str(&read("secrets.json")).unwrap()
}

fn vault_key() -> SymmetricKey {
    let hex = secrets().vault_key_hex;
    let bytes: Vec<u8> =
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    SymmetricKey::from_slice(&bytes).unwrap()
}

fn target() -> Target {
    Target { vault: Id::random(), now: NOW }
}

fn login(item: &Item) -> &Login {
    match &item.payload {
        Payload::Login(login) => login,
        other => panic!("{:?}", other.kind()),
    }
}

/// Le contenu lu est exactement celui que Swift lit, et sa conversion n'en perd rien.
fn same(vault: VaultV1, expected: &[Expected]) -> Import {
    assert_eq!(vault.items.len(), expected.len());
    assert!(vault.unknown.is_empty());
    let bounded = |millis: i64| Millis(millis.clamp(0, 253_402_300_799_999) as u64);
    for (item, wanted) in vault.items.iter().zip(expected) {
        assert_eq!(item.id, Id::parse(&wanted.id), "{}", wanted.title);
        assert_eq!(item.title, wanted.title);
        assert_eq!(item.username, wanted.username);
        assert_eq!(item.website, wanted.website);
        assert_eq!(item.password.expose(), wanted.password);
        assert_eq!(item.notes.expose(), wanted.notes);
        assert_eq!(item.totp.as_ref().map(|t| t.expose()), wanted.totp.as_deref());
        assert_eq!(item.favorite, wanted.favorite);
        assert_eq!(item.created_at, Some(bounded(wanted.created_at)));
        assert_eq!(item.updated_at, Some(bounded(wanted.updated_at)));
    }

    let target = target();
    let import = vault.into_import(&target).unwrap();
    assert!(import.report.ignored.is_empty());
    assert_eq!(import.items.len(), expected.len());
    for (item, wanted) in import.items.iter().zip(expected) {
        assert!(item.validate().is_ok());
        let has = |kind| import.report.notices.iter().any(|n| n.item == item.id && n.kind == kind);
        assert_eq!(item.id, Id::parse(&wanted.id).unwrap());
        assert_eq!(item.vault, target.vault);
        if wanted.title.trim().is_empty() {
            assert!(!item.title.trim().is_empty() && has(NoticeKind::TitleDeduced));
        } else {
            assert_eq!(item.title, wanted.title);
        }
        let login = login(item);
        assert_eq!(login.username, wanted.username);
        assert_eq!(login.password.expose(), wanted.password);
        assert_eq!(login.urls.concat(), wanted.website);
        assert_eq!(item.notes.expose(), wanted.notes);
        assert_eq!(item.favorite, wanted.favorite);
        assert_eq!(
            (item.created_at, item.updated_at),
            (bounded(wanted.created_at), bounded(wanted.updated_at))
        );
        assert_eq!(has(NoticeKind::DateAdjusted), wanted.created_at < 0);

        // Le code de validation est le même que celui de l'app, à la même heure.
        let code = Otp::of_item(item).map(|otp| {
            assert!(matches!(otp.kind(), OtpKind::Totp { .. }));
            otp.code_at(NOW).unwrap().expose().to_owned()
        });
        assert_eq!(code, wanted.code, "{}", wanted.title);
        match wanted.totp.as_deref() {
            None | Some("") => assert!(login.otp.is_none() && !has(NoticeKind::UnreadableOtp)),
            Some(link) if link.starts_with("otpauth:") => {
                assert_eq!(login.otp.as_ref().unwrap().expose(), link);
            }
            Some(_) if wanted.code.is_some() => {
                assert!(login.otp.as_ref().unwrap().expose().starts_with("otpauth://totp/"));
            }
            Some(text) => {
                assert!(has(NoticeKind::UnreadableOtp));
                assert!(item.fields.iter().any(|f| f.value.expose() == text && f.hidden));
            }
        }
    }
    import
}

#[test]
fn coffre_scelle_par_swift() {
    let sealed = read("vault-v2.sealed.txt");
    assert!(is_sealed_vault_v1(sealed.as_bytes()));
    let vault = decode_vault_v1(sealed.as_bytes(), Some(&vault_key())).unwrap();
    assert_eq!(vault.source, Source::KeyForge1Vault);

    let deleted: HashMap<String, u64> = serde_json::from_str(&read("vault-v2.deleted.json")).unwrap();
    assert_eq!(vault.deleted.len(), deleted.len());
    for deletion in &vault.deleted {
        assert_eq!(deleted[&deletion.id.to_string().to_uppercase()], deletion.at.0);
    }

    let import = same(vault, &expected("vault-v2.expected.json"));
    // Une date absurde est bornée, et son écriture d'origine reste dans l'entrée.
    let absurd = import.items.iter().find(|item| item.title == "Dates absurdes").unwrap();
    assert_eq!(absurd.created_at, Millis(0));
    assert_eq!(absurd.fields[0].label, "Création (JSON)");
    assert_eq!(absurd.fields[0].value.expose(), "-63114076800");
    // Une entrée sans mot de passe garde son code.
    let code_only = import.items.iter().find(|item| item.title == "Code seul").unwrap();
    assert!(login(code_only).password.is_empty() && login(code_only).otp.is_some());
}

#[test]
fn cinquante_entrees() {
    let sealed = read("vault-50.sealed.txt");
    let vault = decode_vault_v1(sealed.as_bytes(), Some(&vault_key())).unwrap();
    let import = same(vault, &expected("vault-50.expected.json"));
    assert_eq!(import.items.len(), 50);
    assert!(import.report.notices.is_empty() && import.report.duplicates.is_empty());
}

#[test]
fn coffres_d_avant() {
    let wanted = expected("vault-array.expected.json");
    let plain = read("vault-array.plain.json");
    assert!(!is_sealed_vault_v1(plain.as_bytes()));
    same(decode_vault_v1(plain.as_bytes(), None).unwrap(), &wanted);
    // Une clé en trop ne gêne pas : la clé du trousseau peut exister avant le scellement.
    same(decode_vault_v1(plain.as_bytes(), Some(&vault_key())).unwrap(), &wanted);
    same(decode_vault_v1(read("vault-array.sealed.txt").as_bytes(), Some(&vault_key())).unwrap(), &wanted);
    assert_eq!(import(plain.as_bytes(), &target()).unwrap().items.len(), wanted.len());
}

#[test]
fn sauvegardes_de_swift() {
    let phrase = secrets().phrase;
    for name in ["backup-v4", "backup-v1", "backup-array"] {
        let text = read(&format!("{name}.txt"));
        assert!(is_backup_v1(&text), "{name}");
        assert_eq!(import(text.as_bytes(), &target()), Err(FormatError::PhraseRequired));
        let vault = open_backup_v1(&text, &phrase).unwrap();
        assert_eq!(vault.source, Source::KeyForge1Backup);
        assert_eq!(vault.exported_at.is_some(), name != "backup-array");
        same(vault, &expected(&format!("{name}.expected.json")));
    }
    let text = read("backup-v4.txt");
    assert_eq!(
        open_backup_v1(&text, "une mauvaise phrase"),
        Err(FormatError::Crypto(CryptoError::Decryption))
    );
}

#[test]
fn jetons_coupes_en_lignes() {
    let characters: Vec<char> = read("backup-v4.txt").chars().collect();
    let wrapped: String =
        characters.chunks(11).flat_map(|line| line.iter().copied().chain(['\r', '\n', ' '])).collect();
    assert!(is_backup_v1(&wrapped));
    same(open_backup_v1(&wrapped, &secrets().phrase).unwrap(), &expected("backup-v4.expected.json"));
}

/// Du texte autour, même s'il commence comme du JSON, et les jetons dans n'importe quel ordre.
#[test]
fn sauvegarde_reconnue_malgre_le_texte_autour() {
    let text = read("backup-array.txt");
    let key = text.find("[[BROCOLIS-CLE").unwrap();
    let token = text.find("[[BROCOLIS:v4").unwrap();
    assert!(key < token);
    let swapped = format!("{}\n{}", &text[token..], &text[key..token]);
    for text in [format!("[Ma sauvegarde KeyForge]\n{text}"), format!("{{note}} {text}"), swapped] {
        assert_eq!(detect(text.as_bytes()), Ok(Source::KeyForge1Backup));
        assert_eq!(import(text.as_bytes(), &target()), Err(FormatError::PhraseRequired));
        same(open_backup_v1(&text, &secrets().phrase).unwrap(), &expected("backup-array.expected.json"));
    }
    // Un vrai coffre dont une note cite une sauvegarde reste un coffre.
    let vault = serde_json::json!([{ "title": "x", "password": "p", "notes": text }]).to_string();
    assert_eq!(detect(vault.as_bytes()), Ok(Source::KeyForge1Vault));
}

/// KeyForge 1 ne datait pas le mot de passe : la reprise ne doit pas laisser croire qu'il
/// est resté inchangé depuis la création.
#[test]
fn date_du_mot_de_passe_bornee_par_la_modification() {
    let changed = |created: i64, updated: i64, password: &str| {
        let json = serde_json::json!([{
            "id": Id::random().to_string(), "title": "x", "password": password,
            "createdAt": created, "updatedAt": updated
        }]);
        let vault = decode_vault_v1(json.to_string().as_bytes(), None).unwrap();
        login(&vault.into_import(&target()).unwrap().items[0]).password_changed_at
    };
    assert_eq!(changed(0, 86_400, "p"), Some(Millis(978_393_600_000)));
    assert_eq!(changed(86_400, 86_400, "p"), None);
    assert_eq!(changed(0, 86_400, ""), None);
    assert_eq!(changed(0, i64::MAX, "p"), None);
}

#[test]
fn coffre_altere_tronque_ou_mauvaise_cle() {
    let sealed = read("vault-v2.sealed.txt");
    assert_eq!(decode_vault_v1(sealed.as_bytes(), None), Err(FormatError::KeyRequired));
    assert_eq!(
        decode_vault_v1(sealed.as_bytes(), Some(&SymmetricKey::random())),
        Err(FormatError::Crypto(CryptoError::Decryption))
    );
    for at in (14..sealed.len() - 2).step_by(97) {
        let mut altered = sealed.clone().into_bytes();
        altered[at] = if altered[at] == b'A' { b'B' } else { b'A' };
        assert!(decode_vault_v1(&altered, Some(&vault_key())).is_err(), "octet {at}");
        assert!(decode_vault_v1(&sealed.as_bytes()[..at], Some(&vault_key())).is_err(), "tronqué à {at}");
    }
}

#[test]
fn rien_n_est_perdu() {
    // Tout ce que l'app n'a jamais écrit, mais qu'un coffre abîmé pourrait contenir.
    let json = r#"{"format":"keyforge-vault","version":2,"items":[
        {"id":"pas-un-uuid","title":7,"username":"u","password":["p"],"isFavorite":"oui","createdAt":"hier",
         "updatedAt":"2027-01-01T00:00:00Z","futur":{"a":1}},
        {"id":"4B460000-0000-4000-8000-000000000001","title":"A","password":"1"},
        {"id":"4b460000-0000-4000-8000-000000000001","title":"A","password":"2"},
        {"id":"4B460000-0000-4000-8000-000000000001","title":"A","password":"1"},
        "un texte perdu"
    ],"deleted":{"x":1,"4B460000-0000-4000-8000-000000000009":0},"autre":"donnée"}"#;
    let vault = decode_vault_v1(json.as_bytes(), None).unwrap();
    assert_eq!(vault.deleted.len(), 1);
    let import = vault.into_import(&target()).unwrap();
    assert_eq!(import.items.len(), 5);
    assert_eq!(import.report.ignored.len(), 1);
    assert_eq!(import.report.ignored[0].reason, IgnoreReason::SameEntry);

    let first = &import.items[0];
    assert_eq!(first.title, "u");
    assert_eq!(first.created_at, Millis(1_798_761_600_000));
    let field = |label: &str| {
        first.fields.iter().find(|f: &&CustomField| f.label == label).map(|f| f.value.expose().to_owned())
    };
    assert_eq!(field("Identifiant d'origine (JSON)").unwrap(), "\"pas-un-uuid\"");
    assert_eq!(field("Titre (JSON)").unwrap(), "7");
    assert_eq!(field("Mot de passe (JSON)").unwrap(), "[\"p\"]");
    assert_eq!(field("Favori (JSON)").unwrap(), "\"oui\"");
    assert_eq!(field("Création (JSON)").unwrap(), "\"hier\"");
    assert_eq!(field("Données supplémentaires (JSON)").unwrap(), r#"{"futur":{"a":1}}"#);

    // Le même identifiant avec un autre contenu : les deux entrées sont gardées.
    assert_eq!(login(&import.items[2]).password.expose(), "2");
    assert_ne!(import.items[1].id, import.items[2].id);
    let notes: Vec<_> = import.items[3..]
        .iter()
        .map(|item| match &item.payload {
            Payload::SecureNote(SecureNote { content }) => content.expose(),
            _ => panic!(),
        })
        .collect();
    assert_eq!(notes, [r#"{"autre":"donnée"}"#, "\"un texte perdu\""]);
}

#[test]
fn contenus_refuses() {
    let error = |json: &str| decode_vault_v1(json.as_bytes(), None).unwrap_err();
    assert_eq!(error(r#"{"format":"autre","items":[]}"#), FormatError::Unrecognized);
    assert_eq!(
        error(r#"{"format":"keyforge-vault","version":3,"items":[]}"#),
        FormatError::UnsupportedVersion
    );
    assert_eq!(error(r#"{"format":"keyforge-vault"}"#), FormatError::Malformed("liste des entrées"));
    assert_eq!(error("[1,2]"), FormatError::Unrecognized);
    assert!(matches!(error("[{\"title\":"), FormatError::Malformed(_)));
    assert!(matches!(error(""), FormatError::Malformed(_)));
    assert_eq!(decode_vault_v1(&vec![b' '; 9 * 1024 * 1024], None), Err(FormatError::TooLarge));
    assert_eq!(decode_vault_v1(&[0xff], None), Err(FormatError::Encoding));
    assert!(decode_vault_v1(b"[]", None).unwrap().items.is_empty());
    assert!(!format!("{:?}", decode_vault_v1(br#"[{"password":"hunter2"}]"#, None)).contains("hunter2"));
}

#[test]
fn valeurs_enormes_conservees() {
    // Bien au-delà des tailles du domaine : l'entrée reste valide et complète.
    let long = "é".repeat(Limits::NOTE);
    let json = serde_json::json!([{
        "id": Id::random().to_string(), "title": long, "username": long, "website": "x".repeat(10_000),
        "password": "p".repeat(100_000), "notes": "", "totp": "t".repeat(70_000),
        "isFavorite": true, "createdAt": 1, "updatedAt": 1
    }]);
    let import = decode_vault_v1(json.to_string().as_bytes(), None).unwrap().into_import(&target()).unwrap();
    assert!(import.report.ignored.is_empty());
    let item = &import.items[0];
    let whole = |label: &str| -> String {
        item.fields.iter().filter(|f| f.label.starts_with(label)).map(|f| f.value.expose()).collect()
    };
    assert!(whole("Titre complet") == long && whole("Identifiant") == long);
    assert_eq!(whole("Site").len(), 10_000);
    assert_eq!(whole("Mot de passe").len(), 100_000);
    assert_eq!(whole("Code de validation").len(), 70_000);
}

/// L'identité écrite par Swift est bien celle que Brocolis comprend. Sa reprise dans le
/// coffre est l'affaire de `keyforge-identity`, qui peut lire ces mêmes fichiers.
#[test]
fn identite_de_swift() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SwiftDevice {
        #[serde(rename = "identityDH")]
        identity_dh: [u8; 32],
        identity_sign: [u8; 32],
        #[serde(rename = "spkID")]
        spk_id: u32,
        spk_secret: [u8; 32],
        #[serde(rename = "pqID")]
        pq_id: u32,
        pq_seed: Vec<u8>,
        seen_ephemerals: HashMap<String, f64>,
        published_bundle: Vec<u8>,
    }
    let swift: SwiftDevice = serde_json::from_str(&read("device.json")).unwrap();
    let wanted: HashMap<String, String> = serde_json::from_str(&read("device.expected.json")).unwrap();
    let identity = IdentitySecret { dh: swift.identity_dh, sign: swift.identity_sign };
    let pq = (swift.pq_id, swift.pq_seed.try_into().unwrap());
    let mut device =
        Device::from_secrets(identity, (swift.spk_id, swift.spk_secret), Some(pq), NOW.seconds());

    use base64::Engine;
    let published = base64::engine::general_purpose::STANDARD.encode(swift.published_bundle);
    assert_eq!(published, wanted["bundle"]);
    assert_eq!(device.bundle().unwrap().to_base64(), wanted["bundle"]);

    let mut rng = keyforge_testkit::deterministic("identite");
    let token = Token4::decode(&read("device-message.txt")).unwrap();
    let (_, content) = device.accept4(&token, NOW.seconds(), &mut rng).unwrap();
    assert!(matches!(content, Content::Text(text) if text == wanted["text"]));

    // Le message déjà lu dans l'app est bien dans sa mémoire contre le rejeu.
    let Token4::Initial(preamble, _) = Token4::decode(&read("device-message-already-read.txt")).unwrap()
    else {
        panic!()
    };
    let seen: Vec<_> = swift.seen_ephemerals.keys().cloned().collect();
    assert_eq!(seen, [keyforge_crypto::hex(&preamble.ephemeral)]);
}

/// Des entrées que KeyForge 1 sait représenter, et une qui le dépasse.
fn items_for_swift() -> Vec<Item> {
    let mut items = decode_vault_v1(read("vault-v2.sealed.txt").as_bytes(), Some(&vault_key()))
        .unwrap()
        .into_import(&target())
        .unwrap()
        .items;
    items.retain(|item| item.fields.is_empty());
    let mut note = keyforge_testkit::note(Id::random(), "Note 🥦", "contenu\nsur deux lignes");
    note.tags = vec!["étiquette".into()];
    items.push(note);
    items
}

fn as_swift_reads(items: &[Item]) -> Vec<Expected> {
    let to_second = |at: Millis| (at.0 / 1000 * 1000) as i64;
    items
        .iter()
        .map(|item| {
            let login = match &item.payload {
                Payload::Login(login) => login.clone(),
                _ => Login::default(),
            };
            let notes = match &item.payload {
                Payload::SecureNote(note) => format!("{}\n\nÉtiquettes : étiquette", note.content.expose()),
                _ => item.notes.expose().to_owned(),
            };
            Expected {
                id: item.id.to_string().to_uppercase(),
                title: item.title.clone(),
                username: login.username.clone(),
                website: login.urls.concat(),
                password: login.password.expose().into(),
                notes,
                totp: login.otp.as_ref().map(|otp| otp.expose().into()),
                favorite: item.favorite,
                created_at: to_second(item.created_at),
                updated_at: to_second(item.updated_at),
                code: None,
            }
        })
        .collect()
}

#[test]
fn sauvegarde_ecrite_puis_relue() {
    let items = items_for_swift();
    let phrase = secrets().phrase;
    let backup = encode_backup_v1(&items, &phrase, Cost::Minimum, NOW).unwrap();
    assert_eq!(backup.flattened, [items.last().unwrap().id]);
    assert!(is_backup_v1(&backup.text) && !backup.text.contains("Banque"));
    let vault = open_backup_v1(&backup.text, &phrase).unwrap();
    assert_eq!(vault.exported_at, Some(NOW));
    for (item, wanted) in vault.items.iter().zip(as_swift_reads(&items)) {
        assert_eq!(item.id, Id::parse(&wanted.id));
        assert_eq!(
            (&item.title, &item.username, &item.website),
            (&wanted.title, &wanted.username, &wanted.website)
        );
        assert_eq!((item.password.expose(), item.notes.expose()), (&*wanted.password, &*wanted.notes));
        assert_eq!(item.totp.as_ref().map(|t| t.expose()), wanted.totp.as_deref());
        assert_eq!(item.updated_at, Some(Millis(wanted.updated_at as u64)));
    }
}

#[test]
fn sauvegarde_refusee() {
    let phrase = secrets().phrase;
    let weak = encode_backup_v1(&[], "court", Cost::Minimum, NOW);
    assert_eq!(weak, Err(FormatError::Crypto(CryptoError::WeakPassphrase)));
    let big = keyforge_testkit::note(Id::random(), "x", &"a".repeat(210 * 1024));
    assert_eq!(encode_backup_v1(&[big], &phrase, Cost::Minimum, NOW), Err(FormatError::TooLarge));
    for text in [
        "",
        "rien",
        "[[BROCOLIS-CLE:v2:AAAA]]",
        "[[BROCOLIS-CLE:v2:AAAA]][[BROCOLIS:v4:AAAA]]",
        "[[BROCOLIS:v4:",
    ] {
        assert!(open_backup_v1(text, &phrase).is_err(), "{text}");
    }
}

/// Pour `scripts/vecteurs-legacy.sh` : écrit une sauvegarde que le code Swift relit.
#[test]
#[ignore = "écrit dans KEYFORGE_RUST_VECTORS, pour scripts/vecteurs-legacy.sh"]
fn ecrit_une_sauvegarde_pour_swift() {
    let folder = PathBuf::from(std::env::var("KEYFORGE_RUST_VECTORS").unwrap());
    let items = items_for_swift();
    let backup = encode_backup_v1(&items, &secrets().phrase, Cost::Minimum, NOW).unwrap();
    std::fs::write(folder.join("rust-backup.txt"), backup.text).unwrap();
    let expected = serde_json::to_vec(&as_swift_reads(&items)).unwrap();
    std::fs::write(folder.join("rust-backup.expected.json"), expected).unwrap();
}

/// Un JSON quelconque, avec les clés et les types que la lecture connaît.
fn any_entry() -> impl Strategy<Value = serde_json::Value> {
    use serde_json::{Value, json};
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(|b| json!(b)),
        any::<f64>().prop_map(|n| json!(n)),
        "\\PC{0,20}".prop_map(|s| json!(s)),
        Just(json!("4B460000-0000-4000-8000-000000000001")),
        Just(json!("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP")),
        proptest::collection::vec("\\PC{0,5}", 0..3).prop_map(|v| json!(v)),
    ];
    let key = proptest::sample::select(vec![
        "id",
        "title",
        "username",
        "website",
        "password",
        "notes",
        "totp",
        "isFavorite",
        "createdAt",
        "updatedAt",
        "autre",
    ]);
    proptest::collection::hash_map(key, leaf, 0..11)
        .prop_map(|map| Value::Object(map.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()))
}

proptest! {
    /// Quoi que contienne une entrée, elle est importée, valide, et chacun de ses textes se
    /// retrouve quelque part.
    #[test]
    fn toute_entree_est_importee(entry in any_entry()) {
        let json = serde_json::json!([entry]).to_string();
        let import = decode_vault_v1(json.as_bytes(), None).unwrap().into_import(&target()).unwrap();
        prop_assert_eq!(import.items.len(), 1);
        prop_assert!(import.report.ignored.is_empty());
        let item = &import.items[0];
        prop_assert!(item.validate().is_ok());
        let everything = serde_json::to_string(item).unwrap();
        for (key, value) in entry.as_object().unwrap() {
            let Some(text) = value.as_str() else { continue };
            if text.trim().is_empty() || key == "id" || key.ends_with("At") {
                continue;
            }
            // Écrit tel quel, ou deux fois encodé dans un champ « (JSON) ».
            let once = serde_json::to_string(text).unwrap();
            let once = &once[1..once.len() - 1];
            let twice = serde_json::to_string(once).unwrap();
            let trimmed = once.trim();
            prop_assert!(
                everything.contains(trimmed) || everything.contains(&twice[1..twice.len() - 1]),
                "{} : {}", key, text
            );
        }
    }

    #[test]
    fn octets_quelconques(data in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = decode_vault_v1(&data, Some(&SymmetricKey::random()));
        let _ = open_backup_v1(&String::from_utf8_lossy(&data), "une phrase quelconque");
    }
}
