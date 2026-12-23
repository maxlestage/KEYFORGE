use super::*;
use crate::testing::*;
use crate::{ItemQuery, SessionKeys, UnreadableV1Source, V1Source, unreadable_v1_sources};
use keyforge_auth::Otp;
use keyforge_domain::{EventKind, Limits, Login, Payload};
use keyforge_formats::NoticeKind;
use keyforge_testkit::{NOW, login};
use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Un fichier écrit par le vrai code Swift de KeyForge 1.
fn vector(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vectors/legacy").join(name);
    std::fs::read(path).unwrap()
}

fn vector_json(name: &str) -> Value {
    serde_json::from_slice(&vector(name)).unwrap()
}

fn key(name: &str) -> SymmetricKey {
    let hex = vector_json("secrets.json")[name].as_str().unwrap().to_owned();
    let bytes: SecretBytes = serde_json::from_value(hex.into()).unwrap();
    SymmetricKey::from_slice(bytes.expose()).unwrap()
}

fn sealed(name: &str) -> V1Sources {
    V1Sources {
        vault: Some(SecretBytes::new(vector(name))),
        key: Some(key("vaultKeyHex")),
        ..V1Sources::default()
    }
}

/// Un coffre en clair, tel que les premières versions l'écrivaient.
fn plain(value: &Value) -> Option<SecretBytes> {
    Some(SecretBytes::new(value.to_string().into_bytes()))
}

fn vault(items: Vec<Value>, deleted: Value) -> Value {
    json!({ "format": "keyforge-vault", "version": 2, "items": items, "deleted": deleted })
}

/// Un instant de [`NOW`], tel que Swift l'écrivait.
fn date(milliseconds: i64) -> f64 {
    (NOW.0 as i64 + milliseconds) as f64 / 1000.0 - 978_307_200.0
}

fn uuid(n: u8) -> Id {
    Id::from_bytes([n; 16])
}

fn entry(n: u8, password: &str, updated: i64) -> Value {
    json!({
        "id": uuid(n).to_string().to_uppercase(), "title": format!("Entrée {n}"), "username": "ada",
        "website": format!("site{n}.fr"), "password": password, "notes": "", "isFavorite": false,
        "createdAt": date(-1_000_000), "updatedAt": date(updated),
    })
}

fn all(session: &Session) -> BTreeMap<Id, Item> {
    let items = session.engine().unwrap().all::<Item>().unwrap();
    items.into_iter().map(|item| (item.id, item)).collect()
}

fn active(session: &Session) -> usize {
    session.items(&ItemQuery::default()).unwrap().len()
}

fn as_login(item: &Item) -> &Login {
    match &item.payload {
        Payload::Login(login) => login,
        _ => panic!("pas un identifiant"),
    }
}

/// L'entrée est celle que Swift affichait (`*.expected.json`).
fn assert_expected(item: &Item, expected: &Value) {
    let (login, text) = (as_login(item), |name: &str| expected[name].as_str().unwrap_or_default());
    let title = text("title");
    if !title.is_empty() {
        assert_eq!(item.title, title);
    }
    assert_eq!((login.username.as_str(), login.password.expose()), (text("username"), text("password")));
    let sites: Vec<&str> = Some(text("website")).filter(|site| !site.is_empty()).into_iter().collect();
    assert_eq!(login.urls, sites);
    assert_eq!(
        (item.notes.expose(), item.favorite),
        (text("notes"), expected["favorite"].as_bool().unwrap())
    );
    let instant = |name: &str| Millis(expected[name].as_i64().unwrap().max(0) as u64);
    // La date la plus lointaine de Foundation (l'an 4001) tient dans les bornes.
    assert_eq!((item.created_at, item.updated_at), (instant("createdAt"), instant("updatedAt")));
    let code = Otp::of_item(item).map(|otp| otp.code_at(NOW).unwrap().expose().to_owned());
    assert_eq!(code.as_deref(), expected["code"].as_str(), "{title}");
    if code.is_none() && !text("totp").is_empty() {
        assert!(item.fields.iter().any(|field| field.value.expose() == text("totp")));
    }
}

#[test]
fn coffre_de_swift() {
    for (name, expected) in [
        ("vault-v2.sealed.txt", "vault-v2.expected.json"),
        ("vault-50.sealed.txt", "vault-50.expected.json"),
        ("vault-array.sealed.txt", "vault-array.expected.json"),
        ("vault-array.plain.json", "vault-array.expected.json"),
    ] {
        let mut test = session();
        let report = test.session.migrate_v1(&sealed(name), NOW).unwrap();
        let expected = vector_json(expected);
        let expected = expected.as_array().unwrap();
        assert_eq!((report.read_local, report.created), (expected.len(), expected.len()), "{name}");
        assert_eq!((report.updated, report.trashed, report.deleted, report.history), (0, 0, 0, 0));
        assert!(report.verified);
        // Relu au lancement suivant.
        let test = test.reopen(later(1));
        let items = all(&test.session);
        assert_eq!(items.len(), expected.len());
        for wanted in expected {
            let id = Id::parse(wanted["id"].as_str().unwrap()).unwrap();
            assert_expected(&items[&id], wanted);
            assert_eq!(items[&id].vault, test.home());
        }
    }
}

/// La fusion de deux coffres donne exactement les entrées de `VaultMerge.merge`, exécuté par le vrai
/// code Swift sur 256 combinaisons de versions et de suppressions.
#[test]
fn fusion_de_swift() {
    let expected = vector_json("merge.expected.json");
    let expected = expected.as_array().unwrap();
    let mut sources = sealed("merge-local.sealed.txt");
    sources.cloud_vault = Some(SecretBytes::new(vector("merge-cloud.sealed.txt")));
    sources.cloud_key = Some(key("cloudKeyHex"));
    let mut test = session();
    let report = test.session.migrate_v1(&sources, NOW).unwrap();
    assert!(report.verified);
    assert_eq!((report.read_local, report.read_cloud, report.created), (192, 193, expected.len()));
    let items = all(&test.session);
    assert_eq!(items.len(), expected.len());
    let mut history = 0;
    for wanted in expected {
        let id = Id::parse(wanted["id"].as_str().unwrap()).unwrap();
        assert_expected(&items[&id], wanted);
        let revisions = test.session.revisions(id).unwrap();
        history += revisions.len();
        // L'autre version est dans l'historique, pas perdue.
        for revision in revisions {
            let old = test.session.revision(revision.id).unwrap();
            assert_ne!(password(&old), password(&items[&id]));
        }
    }
    assert!(history > 20 && report.history == history);

    // Rejouée, elle ne change rien : ni dans l'ordre d'origine, ni en inversant les coffres.
    let (generation, before) = (test.session.generation(), all(&test.session));
    let swapped = V1Sources {
        vault: sources.cloud_vault.clone(),
        key: sources.cloud_key.clone(),
        cloud_vault: sources.vault.clone(),
        cloud_key: sources.key.clone(),
        ..V1Sources::default()
    };
    for (again, at) in [(&sources, later(1)), (&swapped, later(2))] {
        let report = test.session.migrate_v1(again, at).unwrap();
        assert_eq!((report.created, report.updated, report.history, report.trashed), (0, 0, 0, 0));
        assert!(report.verified);
    }
    assert_eq!((test.session.generation(), all(&test.session)), (generation, before));
}

#[test]
fn identite_de_swift() {
    let mut test = session();
    let sources =
        V1Sources { identity: Some(SecretBytes::new(vector("device.json"))), ..V1Sources::default() };
    let report = test.session.migrate_v1(&sources, NOW).unwrap();
    let id = report.identity.unwrap();
    assert!(report.verified);
    let expected = vector_json("device.expected.json");
    let share = brocolis::public_bundle(&test.session.identity_record(id).unwrap()).unwrap();
    assert_eq!(share, expected["bundle"].as_str().unwrap());
    // Rejouée : la même identité. Effacée depuis : elle ne revient pas.
    assert_eq!(test.session.migrate_v1(&sources, later(1)).unwrap().identity, Some(id));
    test.session.delete_identity(id, later(2)).unwrap();
    let report = test.session.migrate_v1(&sources, later(3)).unwrap();
    assert_eq!((report.identity, report.verified), (None, true));
    assert!(test.session.identities().unwrap().is_empty());
}

#[test]
fn reglages_repris_une_seule_fois() {
    let mut test = session();
    let sources = V1Sources {
        settings: Some(json!({ "settings.clipboardExpiry": 120, "settings.haptics": false }).to_string()),
        ..V1Sources::default()
    };
    assert!(test.session.migrate_v1(&sources, NOW).unwrap().settings);
    let mut policy = test.session.policy().unwrap();
    assert_eq!(policy.clipboard_clear, 120);
    policy.clipboard_clear = 30;
    test.session.set_policy(&policy, NOW).unwrap();
    assert!(!test.session.migrate_v1(&sources, NOW).unwrap().settings);
    assert_eq!(test.session.policy().unwrap().clipboard_clear, 30);
}

#[test]
fn rien_a_reprendre() {
    let mut test = session();
    let generation = test.session.generation();
    let report = test.session.migrate_v1(&V1Sources::default(), NOW).unwrap();
    assert_eq!(report, MigrationReport { verified: true, ..MigrationReport::default() });
    assert_eq!(test.session.generation(), generation);
}

/// Règle 3 : une source illisible arrête tout avant d'écrire, et dit laquelle.
#[test]
fn source_illisible() {
    let good = SecretBytes::new(vector("vault-v2.sealed.txt"));
    let mut altered = vector("vault-v2.sealed.txt");
    altered[3_000] = if altered[3_000] == b'A' { b'B' } else { b'A' };
    let base = V1Sources { vault: Some(good.clone()), key: Some(key("vaultKeyHex")), ..V1Sources::default() };
    let bytes = |bytes: &[u8]| Some(SecretBytes::from(bytes));
    let cases = [
        (V1Sources { key: None, ..base.clone() }, ErrorCode::WrongKey, V1Source::Key),
        (V1Sources { key: Some(SymmetricKey::random()), ..base.clone() }, ErrorCode::WrongKey, V1Source::Key),
        (V1Sources { vault: bytes(&altered), ..base.clone() }, ErrorCode::WrongKey, V1Source::Key),
        (
            V1Sources { vault: bytes(&good.expose()[..4_000]), ..base.clone() },
            ErrorCode::Damaged,
            V1Source::Vault,
        ),
        (V1Sources { vault: bytes(b""), ..base.clone() }, ErrorCode::Damaged, V1Source::Vault),
        (V1Sources { vault: bytes(b"\xff\xfe"), ..base.clone() }, ErrorCode::Unsupported, V1Source::Vault),
        (V1Sources { vault: bytes(b"[1, 2]"), ..base.clone() }, ErrorCode::Unsupported, V1Source::Vault),
        (
            V1Sources { vault: plain(&json!({ "version": 3, "items": [] })), ..base.clone() },
            ErrorCode::NewerVersion,
            V1Source::Vault,
        ),
        (V1Sources { cloud_vault: bytes(&altered), ..base.clone() }, ErrorCode::WrongKey, V1Source::CloudKey),
        (V1Sources { cloud_vault: bytes(b"{"), ..base.clone() }, ErrorCode::Damaged, V1Source::CloudVault),
        (V1Sources { identity: bytes(b"{}"), ..base.clone() }, ErrorCode::Damaged, V1Source::Identity),
        (V1Sources { settings: Some("[]".into()), ..base.clone() }, ErrorCode::Damaged, V1Source::Settings),
    ];
    let mut test = session();
    let generation = test.session.generation();
    for (sources, expected, source) in cases {
        let error = test.session.migrate_v1(&sources, NOW).unwrap_err();
        assert_eq!(error.code, expected, "{error}");
        assert_eq!(unreadable_v1_sources(&sources, NOW), [UnreadableV1Source { source, error }]);
        assert_eq!((test.session.generation(), active(&test.session)), (generation, 0));
    }
    // Toutes à la fois : chacune est nommée, alors que la reprise s'arrête à la première.
    let all = V1Sources {
        key: None,
        cloud_vault: bytes(b"{"),
        identity: bytes(b"{}"),
        settings: Some("[]".into()),
        ..base.clone()
    };
    let named: Vec<_> = unreadable_v1_sources(&all, NOW).iter().map(|unreadable| unreadable.source).collect();
    assert_eq!(named, [V1Source::Key, V1Source::CloudVault, V1Source::Identity, V1Source::Settings]);
    assert!(unreadable_v1_sources(&base, NOW).is_empty());
    assert!(!format!("{base:?}").contains("BROCOLIS"));
}

/// Un ralliement à la synchronisation interrompu : le coffre de l'appareil est déjà scellé par la clé
/// commune ; ou bien la clé iCloud a disparu avant le coffre.
#[test]
fn cles_croisees() {
    let mut test = session();
    let interrupted = V1Sources {
        key: Some(SymmetricKey::random()),
        cloud_key: Some(key("vaultKeyHex")),
        ..sealed("vault-v2.sealed.txt")
    };
    assert_eq!(test.session.migrate_v1(&interrupted, NOW).unwrap().created, 14);
    let orphan = V1Sources {
        cloud_vault: Some(SecretBytes::new(vector("vault-50.sealed.txt"))),
        ..sealed("vault-v2.sealed.txt")
    };
    assert_eq!(test.session.migrate_v1(&orphan, NOW).unwrap().created, 50);
}

/// Un coffre iCloud relu à chaque ouverture, pendant que KeyForge 2 et un iPad resté sur KeyForge 1
/// continuent chacun de leur côté.
#[test]
fn relecture_du_coffre_icloud() {
    let mut test = session();
    let cloud = |items: Vec<Value>, deleted: Value| V1Sources {
        cloud_vault: plain(&vault(items, deleted)),
        ..V1Sources::default()
    };
    let first = vec![entry(1, "un", -5_000), entry(2, "deux", -5_000), entry(3, "trois", -5_000)];
    let report = test.session.migrate_v1(&cloud(first.clone(), json!({})), NOW).unwrap();
    assert_eq!((report.created, report.verified), (3, true));

    // Dans KeyForge 2 : la première est modifiée et rangée, la deuxième effacée pour de bon.
    let mut item = with_password(test.session.item(uuid(1)).unwrap(), "un bis");
    item.tags = vec!["banque".into()];
    item.folder = "Perso".into();
    test.save_at(item, later(1_000));
    test.session.purge(&[uuid(2)], later(1_000)).unwrap();
    let report = test.session.migrate_v1(&cloud(first, json!({})), later(2_000)).unwrap();
    assert_eq!((report.unchanged, report.erased, report.created, report.verified), (2, 1, 0, true));
    assert_eq!((active(&test.session), test.session.revisions(uuid(1)).unwrap().len()), (2, 1));

    // Sur l'iPad : la première a changé avant KeyForge 2, la deuxième après, la troisième est
    // supprimée, une quatrième apparaît avec une vieille date.
    let next = vec![entry(1, "un ipad", 500), entry(2, "deux ipad", 3_000), entry(4, "quatre", -9_000)];
    let gone = json!({ uuid(3).to_string().to_uppercase(): date(4_000) });
    let report = test.session.migrate_v1(&cloud(next.clone(), gone.clone()), later(5_000)).unwrap();
    assert_eq!((report.created, report.updated, report.trashed, report.history), (2, 0, 1, 1));
    assert!(report.verified);
    let first = test.session.item(uuid(1)).unwrap();
    assert_eq!((password(&first), &first.tags[..]), ("un bis", &["banque".to_owned()][..]));
    let past: Vec<_> = test.session.revisions(uuid(1)).unwrap();
    let past: Vec<_> = past.iter().map(|r| test.session.revision(r.id).unwrap()).collect();
    assert_eq!(past.iter().map(password).collect::<Vec<_>>(), ["un", "un ipad"]);
    assert_eq!(password(&test.session.item(uuid(2)).unwrap()), "deux ipad");
    assert_eq!(test.session.item(uuid(3)).unwrap().trashed_at, Some(later(5_000)));

    // L'utilisateur garde la troisième : la même suppression ne la reprend pas.
    test.session.restore(&[uuid(3)], later(3_500)).unwrap();
    let generation = test.session.generation();
    let report = test.session.migrate_v1(&cloud(next, gone), later(6_000)).unwrap();
    assert_eq!((report.trashed, report.verified, test.session.generation()), (0, true, generation));

    // Une modification plus récente sur l'iPad l'emporte, sans perdre ce que KeyForge 1 ignorait.
    let report = test.session.migrate_v1(&cloud(vec![entry(1, "un final", 9_000)], json!({})), later(9_500));
    assert_eq!(report.unwrap().updated, 1);
    let first = test.session.item(uuid(1)).unwrap();
    assert_eq!((password(&first), first.updated_at), ("un final", later(9_000)));
    assert_eq!((&first.tags[..], first.folder.as_str()), (&["banque".to_owned()][..], "Perso"));
    assert_eq!(as_login(&first).password_changed_at, Some(later(9_000)));
    assert_eq!(test.session.revisions(uuid(1)).unwrap().len(), 3);
}

/// Une suppression de KeyForge 1 ne compte qu'une fois, même si l'entrée était déjà à la corbeille et
/// que l'horloge de l'iPad avance : l'utilisateur qui la ressort la garde.
#[test]
fn suppression_d_une_entree_deja_jetee() {
    let mut test = session();
    let gone = json!({ uuid(1).to_string(): date(9_000) });
    let sources = |deleted: Value| V1Sources {
        cloud_vault: plain(&vault(vec![entry(1, "un", 0), entry(2, "deux", 0)], deleted)),
        ..V1Sources::default()
    };
    test.session.migrate_v1(&sources(json!({})), NOW).unwrap();
    test.session.trash(&[uuid(1)], later(1_000)).unwrap();
    test.session.migrate_v1(&sources(gone.clone()), later(2_000)).unwrap();
    test.session.restore(&[uuid(1)], later(3_000)).unwrap();
    let report = test.session.migrate_v1(&sources(gone), later(4_000)).unwrap();
    assert_eq!((report.trashed, active(&test.session)), (0, 2));
}

/// Ce que KeyForge 2 a ajouté à une entrée survit à une version plus récente de KeyForge 1.
#[test]
fn ajouts_de_keyforge_2_gardes() {
    let mut test = session();
    let home = test.home();
    let mut current = login(home, "Avant", "ada", "un", "premier.fr");
    current.id = uuid(1);
    if let Payload::Login(login) = &mut current.payload {
        login.urls.push("second.fr".into());
        login.otp = Some("otpauth://totp/a?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into());
    }
    let other = test.vault("Travail");
    current.vault = other;
    test.save(current.clone());
    let sources = V1Sources { vault: plain(&json!([entry(1, "deux", 5_000)])), ..V1Sources::default() };
    let report = test.session.migrate_v1(&sources, later(10_000)).unwrap();
    assert_eq!((report.updated, report.verified), (1, true));
    let item = test.session.item(uuid(1)).unwrap();
    let kept = as_login(&item);
    assert_eq!((item.vault, item.title.as_str()), (other, "Entrée 1"));
    assert_eq!(kept.urls, ["site1.fr", "second.fr"]);
    assert_eq!(kept.password.expose(), "deux");
    assert!(kept.otp.is_some());
    let past = test.session.revisions(uuid(1)).unwrap();
    assert_eq!(password(&test.session.revision(past[0].id).unwrap()), "un");
}

/// Ce que le nouveau domaine refuserait est gardé, et signalé.
#[test]
fn entrees_hors_des_regles() {
    let long = "t".repeat(3 * Limits::NAME);
    let huge = "é".repeat(Limits::NOTE);
    let secret = "s".repeat(2 * Limits::SECRET + 5);
    let odd = vec![
        json!({ "id": uuid(1), "title": "  ", "username": "", "website": " ", "password": "   " }),
        json!({ "id": uuid(2), "title": long, "username": long, "website": "x".repeat(10_000),
                "password": secret, "notes": huge, "totp": "illisible" }),
        // Sans identifiant, sans date, avec des champs inconnus ou d'un autre type.
        json!({ "title": 12, "password": ["a"], "futur": { "clé": "valeur" }, "updatedAt": "hier" }),
        json!({ "title": "Sans identifiant", "password": "p" }),
        json!({ "id": "pas un uuid", "title": "Autre", "password": "q" }),
        json!("ni une entrée"),
        json!(["ni", "ceci"]),
    ];
    let mut test = session();
    let sources =
        V1Sources { vault: plain(&vault(odd, json!({ "x": 1, "y": "z" }))), ..V1Sources::default() };
    let report = test.session.migrate_v1(&sources, NOW).unwrap();
    assert_eq!((report.read_local, report.created, report.verified), (5, 7, true));
    for kind in [
        NoticeKind::TitleDeduced,
        NoticeKind::TooLongKeptInField,
        NoticeKind::ExtraKeptInField,
        NoticeKind::UnreadableOtp,
        NoticeKind::DateAdjusted,
        NoticeKind::NewIdentifier,
        NoticeKind::UnknownDataKeptInNote,
    ] {
        assert!(report.notices.iter().any(|notice| notice.kind == kind), "{kind}");
    }
    let whole = test.session.item(uuid(2)).unwrap();
    let parts = |label: &str| -> String {
        let parts = whole.fields.iter().filter(|field| field.label.starts_with(label));
        parts.map(|field| field.value.expose()).collect()
    };
    assert_eq!((parts("Mot de passe"), parts("Titre complet")), (secret, long));
    assert_eq!(format!("{}{}", whole.notes.expose(), parts("Notes")), huge);
    assert_eq!(password(&test.session.item(uuid(1)).unwrap()), "   ");

    // Même sans identifiant, rien n'est ajouté deux fois.
    let generation = test.session.generation();
    let report = test.session.migrate_v1(&sources, later(1)).unwrap();
    assert_eq!((report.created, report.unchanged, report.verified), (0, 5, true));
    assert_eq!((test.session.generation(), active(&test.session)), (generation, 7));
}

/// Un coffre d'avant le scellement n'avait pas de limite de taille.
#[test]
fn entree_enorme() {
    let mut test = session();
    let password = "é".repeat(3 << 20);
    let sources = V1Sources { vault: plain(&json!([entry(1, &password, 0)])), ..V1Sources::default() };
    let report = test.session.migrate_v1(&sources, NOW).unwrap();
    assert_eq!((report.created, report.verified), (1, true));
}

/// Deux versions du même identifiant dans un seul coffre : la plus récente, et l'autre à côté.
#[test]
fn identifiant_en_double() {
    let mut test = session();
    let twice = json!([entry(1, "vieux", 0), entry(1, "neuf", 5), entry(1, "vieux", 0)]);
    let report = test.session.migrate_v1(&V1Sources { vault: plain(&twice), ..V1Sources::default() }, NOW);
    let report = report.unwrap();
    assert_eq!((report.created, report.history, report.verified), (1, 1, true));
    assert_eq!(password(&test.session.item(uuid(1)).unwrap()), "neuf");
    // À dates égales, celle de l'appareil, comme `VaultMerge` ; l'autre dans l'historique.
    let tied = V1Sources {
        vault: plain(&json!([entry(2, "appareil", 0)])),
        cloud_vault: plain(&json!([entry(2, "icloud", 0)])),
        ..V1Sources::default()
    };
    assert_eq!(test.session.migrate_v1(&tied, NOW).unwrap().history, 1);
    assert_eq!(password(&test.session.item(uuid(2)).unwrap()), "appareil");
}

/// Une perte dans l'écriture ou la conversion se verrait : la relecture compare aux sources.
#[test]
fn la_relecture_voit_une_difference() {
    let source = |value: Value| decode_vault_v1(value.to_string().as_bytes(), None).unwrap().items.remove(0);
    let original = source(json!([{
        "id": uuid(1), "title": "Banane", "username": "an", "website": "a.fr", "password": "a",
        "notes": "une banane", "totp": "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
    }]));
    let mut test = session();
    let sources = json!([{
        "id": uuid(1), "title": "Banane", "username": "an", "website": "a.fr", "password": "a",
        "notes": "une banane", "totp": "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
    }]);
    test.session.migrate_v1(&V1Sources { vault: plain(&sources), ..V1Sources::default() }, NOW).unwrap();
    let item = test.session.item(uuid(1)).unwrap();
    assert!(check::carries(&item, &original));
    let broken: [fn(&mut Item, &mut Login); 6] = [
        |item, _| item.title = "Banan".into(),
        |item, _| item.notes = "une".into(),
        |_, login| login.username.clear(),
        // Présent dans les notes, mais pas à sa place : perdu.
        |_, login| login.password = "".into(),
        |_, login| login.urls.clear(),
        |_, login| login.otp = Some("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJA".into()),
    ];
    for (index, change) in broken.into_iter().enumerate() {
        let (mut altered, mut login) = (item.clone(), as_login(&item).clone());
        change(&mut altered, &mut login);
        altered.payload = Payload::Login(login);
        assert!(!check::carries(&altered, &original), "cas {index}");
    }
}

/// La synchronisation a retenu, à la même date, la version d'un autre appareil. Rejouée, la reprise
/// retrouve la sienne dans l'historique ; si elle n'y est pas non plus, elle est perdue et cela se voit.
#[test]
fn version_perdante_retrouvee_dans_l_historique() {
    for in_history in [true, false] {
        let mut test = session();
        let sources =
            V1Sources { vault: plain(&vault(vec![entry(1, "ici", 10)], json!({}))), ..V1Sources::default() };
        assert!(test.session.migrate_v1(&sources, NOW).unwrap().verified);
        let ours = test.session.item(uuid(1)).unwrap();
        let mut login = as_login(&ours).clone();
        login.password = "ailleurs".into();
        let theirs = Item { payload: Payload::Login(login), ..ours.clone() };
        test.session
            .change(later(1), |change| {
                change.tx.put(&theirs)?;
                if in_history {
                    change.tx.put(&Revision { id: Id::random(), item: ours, replaced_at: later(1) })?;
                }
                change.log(EventKind::ItemUpdated, Some(uuid(1)), None)
            })
            .unwrap();
        assert_eq!(test.session.migrate_v1(&sources, later(2)).unwrap().verified, in_history);
        assert_eq!(as_login(&test.session.item(uuid(1)).unwrap()).password.expose(), "ailleurs");
    }
}

/// Une coupure à n'importe quel moment : tout est là ou rien n'y est, et rejouer termine.
#[test]
fn coupure_a_chaque_etape() {
    use crate::session::Source as Disk;
    use crate::testing::disk::{Fault, FaultyDisk};
    use keyforge_storage::Store;
    use keyforge_vault::{MasterKeys, VaultEngine};

    let keys = SessionKeys::generate();
    let masters = MasterKeys { vault: keys.vault.clone(), identity: keys.identity.clone() };
    let empty = FaultyDisk::new(Vec::new());
    VaultEngine::create(Store::with_backend(empty.clone()).unwrap(), &masters, NOW).unwrap().close().unwrap();
    let bytes = empty.current();
    let sources = V1Sources {
        vault: plain(&json!([entry(1, "un", 0), entry(2, "deux", 0)])),
        cloud_vault: plain(&vault(vec![entry(1, "un bis", 5), entry(3, "trois", 0)], json!({}))),
        identity: Some(SecretBytes::new(vector("device.json"))),
        settings: Some(json!({ "settings.clipboardExpiry": 60 }).to_string()),
        ..V1Sources::default()
    };
    let (mut undone, mut recovered) = (0, 0);
    for step in 0.. {
        let dir = tempfile::tempdir().unwrap();
        let disk = FaultyDisk::new(bytes.clone());
        let open = || Session::open_source(dir.path(), Disk::Disk(disk.clone()), &keys, None, NOW);
        let mut session = open().unwrap();
        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        let done = session.migrate_v1(&sources, NOW);
        let faulty = disk.heal() > step;
        // L'app est tuée ici.
        drop(session);
        let mut session = open().unwrap();
        let state =
            (active(&session), session.identities().unwrap().len(), session.settings().unwrap().len());
        match (&done, state) {
            (_, (3, 1, 2)) => recovered += usize::from(faulty),
            (Err(_), (0, 0, 0)) => undone += 1,
            _ => panic!("à moitié fait à l'étape {step} : {state:?}, {done:?}"),
        }
        let report = session.migrate_v1(&sources, NOW).unwrap();
        assert!(report.verified);
        assert_eq!((active(&session), session.identities().unwrap().len()), (3, 1));
        assert_eq!(session.revisions(uuid(1)).unwrap().len(), 1);
        if !faulty {
            assert!(undone > 4 && done.unwrap().verified, "{undone} {recovered}");
            return;
        }
        assert!(step < 5_000);
    }
}

/// La mémoire des versions reprises ne contient aucun texte, et ne vaut que pour cette base.
#[test]
fn memoire_des_versions() {
    let mut test = session();
    let sources = sealed("vault-v2.sealed.txt");
    test.session.migrate_v1(&sources, NOW).unwrap();
    let settings = test.session.settings().unwrap();
    let database = test.session.engine().unwrap().database();
    let tokens = settings["v1_seen"].as_str().unwrap().strip_prefix(&database.to_string()).unwrap();
    assert_eq!(tokens.len(), 14 * 16);
    assert!(tokens.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let mut seen = Seen::load(&settings, database);
    assert!(!seen.changed() && seen.insert(1) && !seen.insert(1) && seen.changed());
    // Abîmée, elle n'empêche rien.
    let mut broken = serde_json::Map::new();
    broken.insert("v1_seen".into(), format!("{database}zz\u{e9}0123").into());
    assert!(!Seen::load(&broken, database).changed());

    // Des réglages restaurés sur un autre appareil, sans les entrées : tout est repris.
    let mut other = session();
    let restored = other.session.change(NOW, |change| {
        change.put_settings(settings.clone())?;
        change.log(EventKind::BackupRestored, None, None)
    });
    restored.unwrap();
    let report = other.session.migrate_v1(&sources, NOW).unwrap();
    assert_eq!((report.created, report.erased), (14, 0));
}

/// `VaultMerge.merge`, réécrit naïvement : ce que Swift aurait gardé.
fn oracle(local: &[(u8, i64, u8)], cloud: &[(u8, i64, u8)], gone: &[(u8, i64)]) -> BTreeMap<u8, u8> {
    let mut newest: BTreeMap<u8, (i64, u8)> = BTreeMap::new();
    for (id, at, password) in local.iter().chain(cloud) {
        match newest.get(id) {
            Some((known, _)) if at <= known => {}
            _ => drop(newest.insert(*id, (*at, *password))),
        }
    }
    newest.retain(|id, (at, _)| !gone.iter().any(|(dead, when)| dead == id && *when >= *at));
    newest.into_iter().map(|(id, (_, password))| (id, password)).collect()
}

fn versions() -> impl Strategy<Value = Vec<(u8, i64, u8)>> {
    proptest::collection::vec((1..6u8, 0..6i64, any::<u8>()), 0..8)
}

fn deletions() -> impl Strategy<Value = Vec<(u8, i64)>> {
    proptest::collection::btree_map(1..6u8, 0..6i64, 0..4).prop_map(|map| map.into_iter().collect())
}

fn source(versions: &[(u8, i64, u8)], gone: &[(u8, i64)]) -> Option<SecretBytes> {
    let items = versions.iter().map(|(id, at, password)| entry(*id, &format!("p{password}"), *at)).collect();
    let gone: serde_json::Map<String, Value> =
        gone.iter().map(|(id, at)| (uuid(*id).to_string(), date(*at).into())).collect();
    plain(&vault(items, gone.into()))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn comme_vaultmerge_et_sans_perte(
        local in versions(), cloud in versions(), here in deletions(), there in deletions(),
    ) {
        let sources = V1Sources {
            vault: source(&local, &here),
            cloud_vault: source(&cloud, &there),
            ..V1Sources::default()
        };
        let mut test = session();
        let report = test.session.migrate_v1(&sources, NOW).unwrap();
        prop_assert!(report.verified);
        let gone = [here, there].concat();
        let expected = oracle(&local, &cloud, &gone);
        let items = all(&test.session);
        prop_assert_eq!(items.len(), expected.len());
        for (id, winner) in expected {
            let mut kept = vec![password(&items[&uuid(id)]).to_owned()];
            prop_assert_eq!(&kept[0], &format!("p{winner}"));
            for revision in test.session.revisions(uuid(id)).unwrap() {
                kept.push(password(&test.session.revision(revision.id).unwrap()).to_owned());
            }
            // Chaque version des deux coffres est dans l'entrée ou dans son historique.
            for (_, _, old) in local.iter().chain(&cloud).filter(|(other, ..)| *other == id) {
                let old = format!("p{old}");
                prop_assert!(kept.contains(&old));
            }
        }
        let generation = test.session.generation();
        prop_assert!(test.session.migrate_v1(&sources, later(1)).unwrap().verified);
        prop_assert_eq!(test.session.generation(), generation);
    }

    /// Des valeurs de n'importe quel type à n'importe quelle clé : tout est repris et relu.
    #[test]
    fn entree_quelconque(
        entry in proptest::collection::btree_map(
            prop_oneof![
                Just("id"), Just("title"), Just("username"), Just("website"), Just("password"), Just("notes"),
                Just("totp"), Just("isFavorite"), Just("createdAt"), Just("updatedAt"), Just("autre"),
            ],
            prop_oneof![
                ".{0,12}".prop_map(Value::from),
                any::<i64>().prop_map(Value::from),
                any::<f64>().prop_map(Value::from),
                any::<bool>().prop_map(Value::from),
                Just(Value::Null),
                Just(json!(["x", { "y": 1 }])),
            ],
            0..11,
        ),
    ) {
        let sources = V1Sources { vault: plain(&json!([entry])), ..V1Sources::default() };
        let mut test = session();
        let report = test.session.migrate_v1(&sources, NOW).unwrap();
        prop_assert_eq!((report.created, report.verified), (1, true));
        prop_assert_eq!(test.session.migrate_v1(&sources, later(1)).unwrap().created, 0);
    }

    #[test]
    fn octets_quelconques(data in proptest::collection::vec(any::<u8>(), 0..200)) {
        let mut test = session();
        let sources = V1Sources {
            vault: Some(SecretBytes::new(data.clone())),
            identity: Some(SecretBytes::new(data)),
            ..V1Sources::default()
        };
        prop_assert!(test.session.migrate_v1(&sources, NOW).is_err());
        prop_assert_eq!(active(&test.session), 0);
    }
}
