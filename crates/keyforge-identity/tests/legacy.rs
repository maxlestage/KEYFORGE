//! La reprise de l'identité de KeyForge 1.
//!
//! `fixtures/brocolis/appareil_swift.json` est ce qu'écrivait `JSONEncoder` pour l'appareil
//! « bob » des vecteurs v4 de brocolis-proto ; `attendu.json` donne, du même vecteur, son
//! paquet, son empreinte et un message que « alice » lui a envoyé.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use brocolis_proto::{Content, Device, Erreur, KeyBundle, Token4};
use keyforge_domain::{Millis, SecretBytes};
use keyforge_identity::legacy::{LegacyImport, import_device};
use keyforge_identity::{IdentityError, brocolis};
use keyforge_testkit::deterministic;
use serde_json::{Value, json};

const DAY: u64 = 86_400;

fn swift() -> Value {
    serde_json::from_str(include_str!("fixtures/brocolis/appareil_swift.json")).unwrap()
}

fn expected() -> Value {
    serde_json::from_str(include_str!("fixtures/brocolis/attendu.json")).unwrap()
}

/// L'instant du vecteur (l'appareil y est né 250 ms après le début de la seconde).
fn now() -> Millis {
    Millis(expected()["now"].as_u64().unwrap() * 1000 + 500)
}

fn import(device: &Value) -> Result<LegacyImport, IdentityError> {
    import_device(&SecretBytes::new(device.to_string().into_bytes()), "iPhone", now())
}

fn receive(device: &mut Device, at: u64) -> Result<(String, [u8; 32]), Erreur> {
    let token = Token4::decode(expected()["token"].as_str().unwrap()).unwrap();
    match device.accept4(&token, at, &mut deterministic("reçu"))? {
        (session, Content::Text(text)) => Ok((text, session.peer_identity().unwrap())),
        _ => Err(Erreur::Format),
    }
}

#[test]
fn meme_empreinte_meme_paquet_memes_messages() {
    let LegacyImport { new, published_bundle_matches } = import(&swift()).unwrap();
    let expected = expected();
    assert_eq!(new.identity.fingerprint, expected["fingerprint"]);
    assert_eq!(new.identity.created_at, Millis(1_790_000_000_250));
    assert_eq!(published_bundle_matches, Some(true));
    assert_eq!(keyforge_crypto::hex(&new.identity.public_keys[0].bytes), expected["bundle"]);
    let mut device = brocolis::open(&new.identity, &new.material).unwrap();
    let (text, sender) = receive(&mut device, now().seconds()).unwrap();
    assert_eq!(text, expected["text"]);
    assert_eq!(keyforge_crypto::hex(&sender), expected["alice_ik"]);
    assert!(!format!("{new:?}").contains("signed_prekeys"));
}

/// Un message déjà ouvert par l'ancienne app ne se rouvre jamais, quel que soit le jour, que
/// les clés soient renouvelées aussitôt ou au bout d'une semaine.
#[test]
fn messages_deja_lus_toujours_refuses() {
    let mut old = swift();
    // Lu il y a 29 jours, avec une clé jamais renouvelée : le pire cas.
    let seconds = now().seconds() as f64 - 978_307_200.0 - 29.0 * DAY as f64;
    old["seenEphemerals"] = json!({ expected()["ephemeral"].as_str().unwrap(): seconds });
    old["createdAt"] = json!(seconds - 1.0);
    let imported = import(&old).unwrap().new;
    let mut device = brocolis::open(&imported.identity, &imported.material).unwrap();
    assert_eq!(receive(&mut device, now().seconds()), Err(Erreur::Rejoue));

    // Même si l'app n'est pas rouverte de deux mois après la reprise.
    for rotation in [0, 7, 50] {
        let (mut identity, mut material) = (imported.identity.clone(), imported.material.clone());
        assert!(brocolis::needs_rotation(&identity, &material, now()).unwrap());
        for day in 0..100 {
            let at = Millis(now().0 + day * DAY * 1000);
            if day == rotation {
                brocolis::rotate_prekeys(&mut identity, &mut material, at, &mut deterministic("r")).unwrap();
            }
            brocolis::purge_prekeys(&mut identity, &mut material, at).unwrap();
            let mut device = brocolis::open(&identity, &material).unwrap();
            assert!(receive(&mut device, at.seconds()).is_err(), "jour {day}");
        }
    }
}

#[test]
fn sans_paquet_publie_ou_avec_un_mauvais() {
    let mut old = swift();
    old.as_object_mut().unwrap().remove("publishedBundle");
    let imported = import(&old).unwrap();
    assert_eq!(imported.published_bundle_matches, None);
    let bundle = brocolis::bundle(&imported.new.identity).unwrap();
    assert_eq!(bundle.identity.fingerprint(), expected()["fingerprint"].as_str().unwrap());

    let other = Device::generate(&mut deterministic("autre"), 0, true).bundle().unwrap();
    old["publishedBundle"] = json!(other.to_bytes());
    let imported = import(&old).unwrap();
    assert_eq!(imported.published_bundle_matches, Some(false));
    let kept: KeyBundle = brocolis::bundle(&imported.new.identity).unwrap();
    assert_eq!(kept.identity, bundle.identity);
}

#[test]
fn json_hostile() {
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut old = swift();
        change(&mut old);
        import(&old).unwrap_err()
    };
    assert_eq!(refused(&|d| d["version"] = json!(2)), IdentityError::UnsupportedVersion);
    for field in ["identityDH", "identitySign", "spkSecret", "pqSeed"] {
        refused(&|d| d[field].as_array_mut().unwrap().truncate(31));
        refused(&|d| d[field].as_array_mut().unwrap().push(json!(1)));
        refused(&|d| d[field][3] = json!(256));
        refused(&|d| d[field] = json!("AAAA"));
    }
    refused(&|d| d["spkID"] = json!(0));
    refused(&|d| d["pqID"] = json!(-1));
    refused(&|d| d["createdAt"] = json!(1e300));
    refused(&|d| d["createdAt"] = json!(-1e10));
    refused(&|d| d["seenEphemerals"] = json!({ "abcd": 1 }));
    refused(&|d| d["seenEphemerals"] = json!({ "zz".repeat(32): 1 }));
    for text in ["", "null", "[]", "{}"] {
        assert!(import_device(&SecretBytes::from(text.as_bytes()), "x", now()).is_err());
    }
    let huge = SecretBytes::new(vec![b' '; 5 * 1024 * 1024]);
    assert_eq!(import_device(&huge, "x", now()).unwrap_err(), IdentityError::TooLarge);
}

/// Un appareil créé quand l'horloge était en avance : gardée telle quelle, cette date
/// repousserait le renouvellement des clés de plusieurs années.
#[test]
fn creation_datee_du_futur() {
    let mut old = swift();
    old["createdAt"] = json!(now().seconds() as f64 - 978_307_200.0 + 3650.0 * DAY as f64);
    let new = import(&old).unwrap().new;
    assert_eq!(new.identity.created_at, now());
    assert!(brocolis::needs_rotation(&new.identity, &new.material, now().plus_days(7)).unwrap());
}

/// Plus de messages que la mémoire de Brocolis : les plus récents restent.
#[test]
fn memoire_pleine() {
    let mut old = swift();
    let mut seen: serde_json::Map<String, Value> =
        (0..5000u64).map(|i| (format!("{i:064x}"), json!(i))).collect();
    seen.insert(expected()["ephemeral"].as_str().unwrap().into(), json!(9999.5));
    old["seenEphemerals"] = seen.into();
    let new = import(&old).unwrap().new;
    let mut device = brocolis::open(&new.identity, &new.material).unwrap();
    assert_eq!(receive(&mut device, now().seconds()), Err(Erreur::Rejoue));
}
