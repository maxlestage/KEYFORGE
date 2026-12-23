//! Les passkeys, vérifiées comme le ferait un site : octet par octet, puis avec p256.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use keyforge_crypto::{hex, sha256};
use keyforge_domain::{Id, Item, Passkey, Payload, SecretBytes};
use keyforge_identity::IdentityError;
use keyforge_identity::passkey::{self, AAGUID, ES256, Flags, NewPasskey, Registration};
use keyforge_testkit::{NOW, deterministic};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use proptest::prelude::*;

const SITE: &str = "example.org";

fn request() -> NewPasskey<'static> {
    NewPasskey { relying_party: SITE, username: "alice", user_handle: b"u-1", algorithms: &[-8, ES256, -257] }
}

fn register(flags: Flags) -> Registration {
    passkey::register(&request(), flags, &mut deterministic("passkey")).unwrap()
}

/// La clé publique telle qu'un site l'extrait des données d'authentificateur.
fn site_key(data: &[u8]) -> VerifyingKey {
    let cose = &data[87..];
    let point = [&[0x04][..], &cose[10..42], &cose[45..77]].concat();
    VerifyingKey::from_sec1_bytes(&point).unwrap()
}

#[test]
fn structure_octet_par_octet() {
    let Registration { passkey, authenticator_data: data, attestation_object } = register(Flags::VERIFIED);
    assert_eq!(data.len(), 32 + 1 + 4 + 16 + 2 + 32 + 77);
    assert_eq!(data[..32], sha256(SITE.as_bytes()));
    assert_eq!(data[32], 0b0100_1101); // AT, BE, UV, UP ; pas BS
    assert_eq!(data[33..37], [0; 4]);
    assert_eq!(data[37..53], AAGUID);
    assert_eq!(data[53..55], [0, 32]);
    assert_eq!(data[55..87], passkey.credential_id);
    // {1: 2, 3: -7, -1: 1, -2: h'…', -3: h'…'}
    let cose = &data[87..];
    assert_eq!(hex(&cose[..10]), "a5010203262001215820");
    assert_eq!(hex(&cose[42..45]), "225820");
    assert_eq!(passkey::public_key(&passkey).unwrap(), cose);

    // {"fmt": "none", "attStmt": {}, "authData": h'…'}, clés triées par longueur (CTAP2).
    let head = [&b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58\xa4"[..], &data].concat();
    assert_eq!(data.len(), 0xa4);
    assert_eq!(attestation_object, head);
}

#[test]
fn passkey_enregistrable() {
    let Registration { passkey, .. } = register(Flags::VERIFIED);
    assert_eq!(passkey.credential_id.len(), 32);
    assert_eq!(passkey.private_key.len(), 32);
    assert_eq!((passkey.username.as_str(), passkey.user_handle.expose()), ("alice", &b"u-1"[..]));
    Item::new(Id::random(), SITE, Payload::Passkey(passkey.clone()), NOW).validate().unwrap();
    let other = passkey::register(&request(), Flags::VERIFIED, &mut deterministic("autre")).unwrap();
    assert_ne!(other.passkey.credential_id, passkey.credential_id);
    assert_ne!(other.passkey.private_key, passkey.private_key);
}

#[test]
fn connexion_verifiee_par_le_site() {
    let created = register(Flags::VERIFIED);
    let site = site_key(&created.authenticator_data);
    let hash = sha256(br#"{"type":"webauthn.get","challenge":"AAAA","origin":"https://example.org"}"#);
    let answer = passkey::assert(&created.passkey, SITE, &hash, Flags::VERIFIED).unwrap();
    assert_eq!(answer.credential_id, created.passkey.credential_id);
    assert_eq!(answer.user_handle, created.passkey.user_handle);
    // Sans attestation : 37 octets, drapeau AT absent.
    assert_eq!(answer.authenticator_data, [&sha256(SITE.as_bytes())[..], &[0x0d, 0, 0, 0, 0]].concat());

    let signature = Signature::from_der(&answer.signature).unwrap();
    let signed = [answer.authenticator_data.as_slice(), &hash].concat();
    site.verify(&signed, &signature).unwrap();
    assert!(site.verify(&[answer.authenticator_data.as_slice(), &[0; 32]].concat(), &signature).is_err());
    let mut raised = signed.clone();
    raised[32] |= 0x10;
    assert!(site.verify(&raised, &signature).is_err());
}

#[test]
fn drapeaux() {
    let byte = |flags| register(flags).authenticator_data[32];
    let none = Flags::default();
    assert_eq!(byte(none), 0x48);
    assert_eq!(byte(Flags { user_present: true, ..none }), 0x49);
    assert_eq!(byte(Flags { user_verified: true, ..none }), 0x4c);
    assert_eq!(byte(Flags { backed_up: true, ..Flags::VERIFIED }), 0x5d);
    // BE ne change jamais après la création ; BS seulement le peut (WebAuthn, §7.2).
    let passkey = register(none).passkey;
    for backed_up in [false, true] {
        let flags = Flags { backed_up, ..Flags::VERIFIED };
        let data = passkey::assert(&passkey, SITE, &[0; 32], flags).unwrap().authenticator_data;
        assert_eq!((data[32] & 0x08, data[32] & 0x10), (0x08, u8::from(backed_up) << 4));
    }
}

#[test]
fn demandes_refusees() {
    let refused = |request: NewPasskey| {
        passkey::register(&request, Flags::VERIFIED, &mut deterministic("x")).unwrap_err()
    };
    assert!(matches!(
        refused(NewPasskey { algorithms: &[-257], ..request() }),
        IdentityError::UnsupportedAlgorithm(_)
    ));
    let long = "a".repeat(254);
    for relying_party in ["", "exam ple.org", "exemplé.org", "https://example.org", "a\0b", &long] {
        assert!(matches!(refused(NewPasskey { relying_party, ..request() }), IdentityError::InvalidInput(_)));
    }
    for user_handle in [&[][..], &[0; 65]] {
        assert!(matches!(refused(NewPasskey { user_handle, ..request() }), IdentityError::InvalidInput(_)));
    }
    let username = &"x".repeat(1025);
    assert!(matches!(refused(NewPasskey { username, ..request() }), IdentityError::InvalidInput(_)));
    let defaults = NewPasskey { algorithms: &[], ..request() };
    assert!(passkey::register(&defaults, Flags::VERIFIED, &mut deterministic("x")).is_ok());

    let good = register(Flags::VERIFIED).passkey;
    for site in ["example.com", "evil.example.org", "EXAMPLE.ORG", ""] {
        assert_eq!(
            passkey::assert(&good, site, &[0; 32], Flags::VERIFIED),
            Err(IdentityError::WrongRelyingParty)
        );
    }
    // Zéro et l'ordre de la courbe ne sont pas des clés.
    for key in [vec![0; 32], vec![0xFF; 32], vec![1; 31], vec![]] {
        let bad = Passkey { private_key: SecretBytes::new(key), ..good.clone() };
        assert!(passkey::assert(&bad, SITE, &[0; 32], Flags::VERIFIED).is_err());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    #[test]
    fn toute_connexion_se_verifie(seed in "[a-z]{1,8}", hash in any::<[u8; 32]>()) {
        let created = passkey::register(&request(), Flags::VERIFIED, &mut deterministic(&seed)).unwrap();
        let answer = passkey::assert(&created.passkey, SITE, &hash, Flags::VERIFIED).unwrap();
        let signed = [answer.authenticator_data.as_slice(), &hash].concat();
        let signature = Signature::from_der(&answer.signature).unwrap();
        prop_assert!(site_key(&created.authenticator_data).verify(&signed, &signature).is_ok());
    }
}
