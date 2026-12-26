//! La lecture des certificats, face à ceux d'openssl 3.0 (`fixtures/x509`). Les valeurs
//! attendues sont celles que rend `openssl x509`.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use keyforge_domain::{Id, IdentityType, Item, Millis, Payload, SecretString};
use keyforge_identity::x509::{self, AlternativeName, CertificateInfo, KeyAlgorithm, KeyMatch, SelfSigned};
use keyforge_identity::{IdentityError, export};
use keyforge_testkit::NOW;
use proptest::prelude::*;
use std::path::Path;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/x509").join(name)).unwrap()
}

fn key(name: &str) -> SecretString {
    String::from_utf8(fixture(name)).unwrap().into()
}

fn one(name: &str) -> CertificateInfo {
    let mut chain = x509::read(&fixture(name)).unwrap();
    assert_eq!(chain.len(), 1);
    chain.remove(0)
}

#[test]
fn certificat_de_serveur() {
    let leaf = one("feuille.pem");
    assert_eq!(leaf.subject, "CN=example.org, OU=Équipe, O=Société\\, Œuvre \\+ Cie, C=FR");
    assert_eq!(leaf.issuer, "CN=Autorité de test, O=KeyForge Tests, C=FR");
    assert_eq!(leaf.serial, "f1a2b3c4d5e6f708");
    assert_eq!(leaf.not_before, Millis(1_767_268_800_000));
    // Juste au-delà de 2049 : la date passe d'UTCTime à GeneralizedTime.
    assert_eq!(leaf.not_after, Millis(2_524_608_000_000));
    assert_eq!(
        leaf.alternative_names,
        [
            AlternativeName::Dns("example.org".into()),
            AlternativeName::Dns("*.example.org".into()),
            AlternativeName::Ip("192.0.2.7".parse().unwrap()),
            AlternativeName::Ip("2001:db8::1".parse().unwrap()),
            AlternativeName::Email("admin@example.org".into()),
            AlternativeName::Uri("https://example.org/x".into()),
            AlternativeName::Other,
        ]
    );
    assert_eq!(leaf.sha256, "7e61cb460fa956dd31b195ff78c6d7d3326d4cb7c407bbf1cf1565d3144bea9f");
    assert_eq!(leaf.sha1, "08e2a4cbb580319eaf4fdca7d109558296d28390");
    assert_eq!((leaf.key.clone(), leaf.self_signed), (KeyAlgorithm::P256, SelfSigned::No));
    assert!(!leaf.is_authority);
    assert!(leaf.is_within_validity(NOW));
    assert!(!leaf.is_within_validity(Millis(0)));
}

#[test]
fn dates_avant_1970() {
    let root = one("racine.pem");
    assert_eq!((root.not_before, root.not_before_unix), (Millis(0), -631_152_000));
    assert_eq!(root.not_after, Millis(4_102_444_799_000));
    assert!(root.is_within_validity(Millis(0)));
    let old = one("p256.pem");
    assert_eq!((old.not_before_unix, old.not_after_unix), (-1, 1));
    assert!(old.is_within_validity(Millis(1_999)));
    assert!(!old.is_within_validity(Millis(2_000)));
    assert_eq!(one("rsa.pem").not_after, Millis(253_402_300_799_000));
}

#[test]
fn auto_signes() {
    for (name, algorithm, expected) in [
        ("racine.pem", KeyAlgorithm::Ed25519, SelfSigned::Yes),
        ("p256.pem", KeyAlgorithm::P256, SelfSigned::Yes),
        ("rsa.pem", KeyAlgorithm::Rsa(2048), SelfSigned::Unverified),
        ("p384.pem", KeyAlgorithm::P384, SelfSigned::Unverified),
    ] {
        let info = one(name);
        assert_eq!((info.key.clone(), info.self_signed), (algorithm, expected), "{name}");
        assert!(info.is_authority);
        assert_eq!(info.subject, info.issuer);
    }
    // Un bit de la signature (en fin de certificat) suffit.
    let mut der = one("racine.pem").der().to_vec();
    *der.last_mut().unwrap() ^= 1;
    assert_eq!(CertificateInfo::from_der(&der).unwrap().self_signed, SelfSigned::Invalid);
    assert_eq!(one("rsa.pem").subject, "E=rsa@example.org, CN=auto rsa");
    assert_eq!(one("rsa.pem").key.to_string(), "RSA 2048 bits");
}

#[test]
fn algorithme_de_signature_et_faiblesse() {
    for (name, signature, weak) in [
        ("feuille.pem", "Ed25519", false),
        ("p256.pem", "ECDSA, SHA-256", false),
        ("rsa.pem", "RSA, SHA-256", false),
        ("feuille_sha1.pem", "RSA, SHA-1", true),
        ("feuille_md5.pem", "RSA, MD5", true),
        ("feuille_pss_sha1.pem", "RSA, SHA-1", true),
        ("feuille_pss_sha256.pem", "RSA, SHA-256", false),
        // Une racine n'est crue que parce qu'elle est installée : sa propre signature ne compte pas.
        ("racine_sha1.pem", "RSA, SHA-1", false),
        ("rsa1024.pem", "RSA, SHA-256", true),
    ] {
        let info = one(name);
        assert_eq!((info.signature.to_string().as_str(), info.is_weak()), (signature, weak), "{name}");
    }
    assert_eq!(one("rsa1024.pem").key, KeyAlgorithm::Rsa(1024));
    let mut der = one("racine.pem").der().to_vec();
    *der.last_mut().unwrap() ^= 1;
    assert!(CertificateInfo::from_der(&der).unwrap().is_weak());
    let leaf = one("feuille.pem");
    assert!(leaf.is_not_yet_valid(Millis(leaf.not_before.0 - 1_000)));
    assert!(!leaf.is_not_yet_valid(leaf.not_before) && !leaf.is_not_yet_valid(Millis(u64::MAX)));
}

#[test]
fn chaine_pem_et_der() {
    let chain = x509::read(&fixture("chaine.pem")).unwrap();
    assert_eq!(chain.len(), 2);
    assert_eq!(chain[0], one("feuille.pem"));
    assert_eq!(chain[1], one("racine.pem"));
    assert_eq!(x509::read(&fixture("feuille.der")).unwrap(), [one("feuille.pem")]);
    assert_eq!(chain[0].to_pem().into_bytes(), fixture("feuille.pem"));
    // La clé privée collée avec le certificat est ignorée, pas prise pour un certificat.
    let both = [fixture("feuille.key"), fixture("feuille.pem")].concat();
    assert_eq!(x509::read(&both).unwrap().len(), 1);
    assert!(x509::read(&fixture("feuille.key")).is_err());
    assert_eq!(x509::read(&fixture("feuille.pem").repeat(33)), Err(IdentityError::TooLarge));
    assert_eq!(x509::read(&vec![b' '; 1024 * 1024 + 1]), Err(IdentityError::TooLarge));
    assert!(x509::read(b"").is_err());
    assert!(x509::read(&[0xFF; 10]).is_err());
}

#[test]
fn cle_privee_correspondante() {
    let compare =
        |certificate: &str, private: &str| one(certificate).match_private_key(&key(private)).unwrap();
    assert_eq!(compare("racine.pem", "racine.key"), KeyMatch::Matches);
    assert_eq!(compare("feuille.pem", "feuille.key"), KeyMatch::Matches);
    assert_eq!(compare("feuille.pem", "feuille.sec1.key"), KeyMatch::Matches);
    assert_eq!(compare("feuille.pem", "p256.key"), KeyMatch::Different);
    assert_eq!(compare("feuille.pem", "racine.key"), KeyMatch::Different);
    assert_eq!(compare("racine.pem", "rsa.key"), KeyMatch::Different);
    assert_eq!(compare("rsa.pem", "racine.key"), KeyMatch::Different);
    assert_eq!(compare("p384.pem", "p256.key"), KeyMatch::Different);
    assert_eq!(compare("rsa.pem", "rsa.key"), KeyMatch::Unknown);
    assert_eq!(compare("feuille.pem", "feuille.chiffree.key"), KeyMatch::Unknown);
    let leaf = one("feuille.pem");
    assert!(leaf.match_private_key(&key("feuille.pem")).is_err());
    let truncated = "-----BEGIN PRIVATE KEY-----\nMIGHAgEA\n-----END PRIVATE KEY-----".into();
    assert!(leaf.match_private_key(&truncated).is_err());
}

#[test]
fn entree_du_coffre() {
    let payload = x509::to_payload(&fixture("chaine.pem"), Some(&key("feuille.key"))).unwrap();
    assert_eq!(payload.pem.matches("BEGIN CERTIFICATE").count(), 2);
    assert!(payload.subject.starts_with("CN=example.org"));
    assert_eq!(payload.not_after, Some(Millis(2_524_608_000_000)));
    assert_eq!(x509::read(payload.pem.as_bytes()).unwrap().len(), 2);
    let item = Item::new(Id::random(), "Serveur", Payload::Certificate(payload), NOW);
    item.validate().unwrap();
    assert_eq!(
        x509::to_payload(&fixture("chaine.pem"), Some(&key("racine.key"))),
        Err(IdentityError::KeyMismatch)
    );
    assert!(x509::to_payload(&fixture("rsa.pem"), None).unwrap().private_key.is_empty());
}

#[test]
fn identite_de_certificat() {
    let leaf = one("feuille.pem");
    let (identity, material) = x509::into_identity(&leaf, Some(&key("feuille.key")), "site", NOW).unwrap();
    assert_eq!(identity.identity_type, IdentityType::Certificate);
    assert_eq!(identity.expires_at, Some(leaf.not_after));
    assert_eq!(identity.private_keys, [material.unwrap().id]);
    assert_eq!(export::public_payload(&identity).unwrap(), leaf.to_pem().trim_end());
    let (public, none) = x509::into_identity(&leaf, None, "site", NOW).unwrap();
    assert!(public.private_keys.is_empty() && none.is_none());
    assert!(x509::into_identity(&leaf, Some(&key("p256.key")), "site", NOW).is_err());
}

#[test]
fn certificats_tronques() {
    let der = fixture("feuille.der");
    for end in 0..der.len() {
        assert!(CertificateInfo::from_der(&der[..end]).is_err(), "{end}");
    }
    assert!(CertificateInfo::from_der(&[der.as_slice(), &[0]].concat()).is_err());
}

proptest! {
    #[test]
    fn certificats_alteres(position in any::<prop::sample::Index>(), value in any::<u8>(), rsa in any::<bool>()) {
        let mut der = one(if rsa { "rsa.pem" } else { "feuille.pem" }).der().to_vec();
        let position = position.index(der.len());
        der[position] = value;
        if let Ok(info) = CertificateInfo::from_der(&der) {
            prop_assert!(!info.subject.contains('\n'));
            let _ = info.match_private_key(&key("feuille.key"));
        }
    }

    #[test]
    fn octets_quelconques(data in proptest::collection::vec(any::<u8>(), 0..200)) {
        let _ = x509::read(&data);
        let _ = CertificateInfo::from_der(&data);
    }
}
