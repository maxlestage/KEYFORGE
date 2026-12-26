//! Les identités de signature : Ed25519 (`ed25519-dalek`, la même que Brocolis).
//!
//! Une signature est détachée du message et porte la clé qui l'a faite :
//!
//! ```text
//! [[KEYFORGE-SIG:v1:base64( usage (1) ‖ clé publique (32) ‖ signature (64) )]]
//! ```
//!
//! Les octets signés commencent par le nom de l'usage, puis la longueur et le message : une
//! signature de texte ne vaut ni pour un fichier, ni pour un autre protocole (SSH, Brocolis).
//!
//! ```text
//! texte   : "KeyForge-Signature/1"      ‖ longueur (u64 BE) ‖ message
//! fichier : "KeyForge-File-Signature/1" ‖ 32 (u64 BE)       ‖ SHA-256 du fichier
//! ```
//!
//! **Une signature valide ne dit pas qui a signé**, seulement quelle clé : comparer
//! [`Signer::fingerprint`] à une empreinte déjà connue, ou vérifier par
//! [`DetachedSignature::is_by`].

use crate::armor::{read_token, token};
use crate::pair::{self, NewIdentity, Parts};
use crate::{IdentityError, Result};
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use keyforge_crypto::{Random, Sha256Hasher, random_bytes};
use keyforge_domain::{
    Identity, IdentityType, KeyMaterial, Millis, PublicKey, PublicKeyAlgorithm, SecretBytes, SecretString,
};
use std::io::Read;
use zeroize::Zeroizing;

const TOKEN: &str = "KEYFORGE-SIG";
const KEY_TOKEN: &str = "KEYFORGE-PUB";
const TEXT_CONTEXT: &[u8] = b"KeyForge-Signature/1";
const FILE_CONTEXT: &[u8] = b"KeyForge-File-Signature/1";
const PAYLOAD: usize = 1 + 32 + 64;

/// Ce qu'une signature couvre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignatureKind {
    /// Un texte.
    Text,
    /// Un fichier, par son empreinte SHA-256.
    File,
}

impl SignatureKind {
    fn byte(self) -> u8 {
        match self {
            SignatureKind::Text => 0x01,
            SignatureKind::File => 0x02,
        }
    }

    fn signed_bytes(self, message: &[u8]) -> Vec<u8> {
        let context = match self {
            SignatureKind::Text => TEXT_CONTEXT,
            SignatureKind::File => FILE_CONTEXT,
        };
        [context, &(message.len() as u64).to_be_bytes(), message].concat()
    }
}

/// La clé qui a fait une signature vérifiée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signer {
    /// Sa clé publique Ed25519.
    pub public_key: [u8; 32],
    /// Son empreinte, à comparer à celle qu'on connaît.
    pub fingerprint: String,
}

impl Signer {
    fn new(public_key: [u8; 32]) -> Self {
        Signer { public_key, fingerprint: fingerprint(&public_key) }
    }

    /// La clé publique d'un enregistrement, relue.
    pub fn from_bytes(public_key: &[u8]) -> Result<Self> {
        let public_key =
            public_key.try_into().map_err(|_| IdentityError::Malformed("clé publique de signature"))?;
        verifying_key(&public_key)?;
        Ok(Signer::new(public_key))
    }

    /// Sa clé publique à partager (`[[KEYFORGE-PUB:v1:…]]`), que [`parse_public_key`] relit.
    pub fn encode(&self) -> String {
        token(KEY_TOKEN, &self.public_key)
    }
}

/// Une signature détachée, lue mais pas encore vérifiée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetachedSignature {
    kind: SignatureKind,
    public_key: [u8; 32],
    signature: [u8; 64],
}

impl DetachedSignature {
    /// Lit la première signature d'un texte collé.
    pub fn parse(text: &str) -> Result<Self> {
        let payload: [u8; PAYLOAD] = read_token(TOKEN, text)?;
        const MALFORMED: IdentityError = IdentityError::Malformed("signature");
        let (&kind, rest) = payload.split_first().ok_or(MALFORMED)?;
        let kind = match kind {
            0x01 => SignatureKind::Text,
            0x02 => SignatureKind::File,
            _ => return Err(MALFORMED),
        };
        let (public_key, signature) = rest.split_first_chunk::<32>().ok_or(MALFORMED)?;
        let signature = signature.try_into().map_err(|_| MALFORMED)?;
        Ok(DetachedSignature { kind, public_key: *public_key, signature })
    }

    /// Le texte à joindre au message.
    pub fn encode(&self) -> String {
        token(TOKEN, &[&[self.kind.byte()][..], &self.public_key, &self.signature].concat())
    }

    /// Ce que la signature dit couvrir.
    pub fn kind(&self) -> SignatureKind {
        self.kind
    }

    /// Vérifie la signature d'un texte, octet pour octet (une fin de ligne ajoutée la casse).
    pub fn verify_text(&self, message: &str) -> Result<Signer> {
        self.verify(SignatureKind::Text, message.as_bytes())
    }

    /// Vérifie la signature d'un fichier, lu en flux.
    pub fn verify_file(&self, reader: &mut impl Read) -> Result<Signer> {
        // Inutile de lire un gros fichier pour une signature d'un autre usage.
        if self.kind != SignatureKind::File {
            return Err(IdentityError::Signature);
        }
        self.verify_file_digest(&digest(reader)?)
    }

    /// Vérifie la signature d'un fichier dont l'empreinte SHA-256 est déjà calculée.
    pub fn verify_file_digest(&self, sha256: &[u8; 32]) -> Result<Signer> {
        self.verify(SignatureKind::File, sha256)
    }

    /// Vrai si la clé de cette signature est celle de `identity`. Ne vérifie pas la signature.
    pub fn is_by(&self, identity: &Identity) -> bool {
        identity
            .public_keys
            .iter()
            .any(|k| k.algorithm == PublicKeyAlgorithm::Ed25519 && k.bytes == self.public_key)
    }

    fn verify(&self, kind: SignatureKind, message: &[u8]) -> Result<Signer> {
        if self.kind != kind {
            return Err(IdentityError::Signature);
        }
        let key = verifying_key(&self.public_key)?;
        // `verify_strict` : ni clé faible, ni encodage non canonique ; une signature n'a
        // qu'une seule forme acceptée.
        key.verify_strict(
            &kind.signed_bytes(message),
            &ed25519_dalek::Signature::from_bytes(&self.signature),
        )
        .map_err(|_| IdentityError::Signature)?;
        Ok(Signer::new(self.public_key))
    }
}

/// Une identité de signature neuve.
pub fn create(name: &str, now: Millis, rng: &mut (impl Random + ?Sized)) -> Result<NewIdentity> {
    from_seed(name, &Zeroizing::new(random_bytes::<32>(rng)), now)
}

/// L'identité d'une clé exportée par KeyForge : la graine Ed25519, 64 chiffres hexadécimaux. Seuls les
/// blancs autour sont tolérés. C'est la même clé : même empreinte, mêmes signatures.
pub fn import(name: &str, seed: &SecretString, now: Millis) -> Result<NewIdentity> {
    let text = seed.expose().trim();
    if text.contains(KEY_TOKEN) {
        return Err(IdentityError::UnsupportedFormat(
            "ceci est une clé publique de signature, pas une clé privée",
        ));
    }
    from_seed(name, &*decode_seed(text).ok_or(IdentityError::Malformed("clé privée de signature"))?, now)
}

fn decode_seed(text: &str) -> Option<Zeroizing<[u8; 32]>> {
    let digits = text.as_bytes();
    if digits.len() != 64 {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16).and_then(|digit| u8::try_from(digit).ok());
    let mut seed = Zeroizing::new([0u8; 32]);
    for (byte, &[high, low]) in seed.iter_mut().zip(digits.as_chunks::<2>().0) {
        *byte = digit(high)? << 4 | digit(low)?;
    }
    Some(seed)
}

fn from_seed(name: &str, seed: &[u8; 32], now: Millis) -> Result<NewIdentity> {
    let public = SigningKey::from_bytes(seed).verifying_key().to_bytes();
    NewIdentity::assemble(
        Parts {
            name: name.to_owned(),
            identity_type: IdentityType::Signing,
            public_key: PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: public.to_vec() },
            fingerprint: fingerprint(&public),
            protocol_version: 1,
            created_at: now,
        },
        SecretBytes::from(seed.as_slice()),
    )
}

/// Signe un texte. Refusé si l'identité est expirée, remplacée ou révoquée.
pub fn sign_text(
    identity: &Identity,
    material: &KeyMaterial,
    message: &str,
    now: Millis,
) -> Result<DetachedSignature> {
    sign(identity, material, SignatureKind::Text, message.as_bytes(), now)
}

/// Signe un fichier, lu en flux : la mémoire ne dépend pas de sa taille.
pub fn sign_file(
    identity: &Identity,
    material: &KeyMaterial,
    reader: &mut impl Read,
    now: Millis,
) -> Result<DetachedSignature> {
    // Les refus d'abord : un fichier peut être long à lire.
    signing_key(identity, material, now)?;
    sign(identity, material, SignatureKind::File, &digest(reader)?, now)
}

/// Signe un fichier dont l'empreinte SHA-256 est déjà calculée.
pub fn sign_file_digest(
    identity: &Identity,
    material: &KeyMaterial,
    sha256: &[u8; 32],
    now: Millis,
) -> Result<DetachedSignature> {
    sign(identity, material, SignatureKind::File, sha256, now)
}

/// Lit une clé publique de signature partagée ([`crate::export::public_payload`]).
pub fn parse_public_key(text: &str) -> Result<Signer> {
    let public_key = read_token::<32>(KEY_TOKEN, text)?;
    verifying_key(&public_key)?;
    Ok(Signer::new(public_key))
}

pub(crate) fn encode_public_key(identity: &Identity) -> Result<String> {
    Ok(token(KEY_TOKEN, &pair::public_key(identity)?.bytes))
}

fn fingerprint(public_key: &[u8; 32]) -> String {
    keyforge_crypto::fingerprint(public_key)
}

fn verifying_key(bytes: &[u8; 32]) -> Result<VerifyingKey> {
    VerifyingKey::from_bytes(bytes)
        .ok()
        .filter(|key| !key.is_weak())
        .ok_or(IdentityError::Malformed("clé publique de signature"))
}

fn signing_key(identity: &Identity, material: &KeyMaterial, now: Millis) -> Result<SigningKey> {
    pair::check(identity, material, IdentityType::Signing)?;
    if !identity.is_usable(now) {
        return Err(IdentityError::NotUsable);
    }
    let seed: &[u8; 32] = material
        .secret
        .expose()
        .try_into()
        .map_err(|_| IdentityError::Malformed("clé privée de signature"))?;
    let key = SigningKey::from_bytes(seed);
    if pair::public_key(identity)?.bytes != key.verifying_key().as_bytes() {
        return Err(IdentityError::KeyMismatch);
    }
    Ok(key)
}

fn sign(
    identity: &Identity,
    material: &KeyMaterial,
    kind: SignatureKind,
    message: &[u8],
    now: Millis,
) -> Result<DetachedSignature> {
    let key = signing_key(identity, material, now)?;
    let signature = key.sign(&kind.signed_bytes(message)).to_bytes();
    Ok(DetachedSignature { kind, public_key: key.verifying_key().to_bytes(), signature })
}

fn digest(reader: &mut impl Read) -> Result<[u8; 32]> {
    let mut hasher = Sha256Hasher::new();
    let mut buffer = Zeroizing::new(vec![0u8; 64 * 1024]);
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(hasher.finalize()),
            // `get` : un lecteur fautif pourrait annoncer plus qu'il n'a écrit.
            Ok(n) => {
                hasher.update(buffer.get(..n).ok_or(IdentityError::Io(std::io::ErrorKind::InvalidData))?)
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(IdentityError::Io(error.kind())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::revoke;
    use keyforge_testkit::{NOW, deterministic};
    use proptest::prelude::*;

    fn identity(seed: &str) -> NewIdentity {
        create("Signature", NOW, &mut deterministic(seed)).unwrap()
    }

    /// RFC 8032, §7.1, test 3 : la primitive est bien Ed25519.
    #[test]
    fn vecteur_rfc_8032() {
        let hex = |s: &str| -> Vec<u8> {
            (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
        };
        let seed = hex("c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7");
        let key = SigningKey::from_bytes(seed.as_slice().try_into().unwrap());
        let public = hex("fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025");
        assert_eq!(key.verifying_key().as_bytes().as_slice(), public);
        let signature = hex(
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        );
        assert_eq!(key.sign(&hex("af82")).to_bytes().as_slice(), signature);
    }

    #[test]
    fn octets_signes_figes() {
        let text = SignatureKind::Text.signed_bytes(b"ab");
        assert_eq!(text, b"KeyForge-Signature/1\0\0\0\0\0\0\0\x02ab");
        let file = SignatureKind::File.signed_bytes(&[9; 32]);
        assert_eq!(file, [&b"KeyForge-File-Signature/1\0\0\0\0\0\0\0\x20"[..], &[9; 32]].concat());
    }

    #[test]
    fn texte_signe_et_verifie() {
        let me = identity("a");
        let text = sign_text(&me.identity, &me.material, "Bonjour 🥦", NOW).unwrap().encode();
        assert!(text.starts_with("[[KEYFORGE-SIG:v1:") && text.ends_with("]]"));
        let signature = DetachedSignature::parse(&format!("Signé : {text}\n")).unwrap();
        let signer = signature.verify_text("Bonjour 🥦").unwrap();
        assert_eq!(signer.fingerprint, me.identity.fingerprint);
        assert!(signature.is_by(&me.identity));
        assert!(!signature.is_by(&identity("b").identity));
        assert_eq!(signature.verify_text("Bonjour 🥦\n"), Err(IdentityError::Signature));
        assert_eq!(signature.verify_file(&mut &b"Bonjour"[..]), Err(IdentityError::Signature));
    }

    #[test]
    fn texte_et_fichier_ne_se_confondent_pas() {
        let me = identity("a");
        // Le texte égal aux 32 octets d'une empreinte : mêmes octets, autre usage.
        let digest = [b'x'; 32];
        let file = sign_file_digest(&me.identity, &me.material, &digest, NOW).unwrap();
        assert!(file.verify_file_digest(&digest).is_ok());
        let relabeled = DetachedSignature { kind: SignatureKind::Text, ..file };
        assert_eq!(relabeled.verify_text(&"x".repeat(32)), Err(IdentityError::Signature));
    }

    #[test]
    fn fichier_en_flux() {
        let me = identity("a");
        let data: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let signature = sign_file(&me.identity, &me.material, &mut data.as_slice(), NOW).unwrap();
        assert!(signature.verify_file(&mut data.as_slice()).is_ok());
        assert!(signature.verify_file_digest(&keyforge_crypto::sha256(&data)).is_ok());
        assert_eq!(signature.verify_file(&mut &data[1..]), Err(IdentityError::Signature));

        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::PermissionDenied.into())
            }
        }
        assert_eq!(
            signature.verify_file(&mut Broken),
            Err(IdentityError::Io(std::io::ErrorKind::PermissionDenied))
        );
    }

    #[test]
    fn chaque_bit_compte() {
        let me = identity("a");
        let good = sign_text(&me.identity, &me.material, "x", NOW).unwrap();
        for i in 0..32 {
            let mut bad = good.clone();
            bad.public_key[i] ^= 1;
            assert!(bad.verify_text("x").is_err(), "clé {i}");
        }
        for i in 0..64 {
            let mut bad = good.clone();
            bad.signature[i] ^= 1;
            assert!(bad.verify_text("x").is_err(), "signature {i}");
        }
    }

    #[test]
    fn cle_faible_refusee() {
        // Le point neutre « vérifie » n'importe quel message sans la règle stricte.
        let mut public_key = [0u8; 32];
        public_key[0] = 1;
        let mut signature = [0u8; 64];
        signature[0] = 1;
        let forged = DetachedSignature { kind: SignatureKind::Text, public_key, signature };
        assert!(forged.verify_text("n'importe quoi").is_err());
        assert!(parse_public_key(&token(KEY_TOKEN, &public_key)).is_err());
    }

    #[test]
    fn identite_inutilisable_ou_depareillee() {
        let (a, b) = (identity("a"), identity("b"));
        assert_eq!(sign_text(&a.identity, &b.material, "x", NOW), Err(IdentityError::KeyMismatch));
        let mut swapped = a.material.clone();
        swapped.secret = b.material.secret.clone();
        assert_eq!(sign_text(&a.identity, &swapped, "x", NOW), Err(IdentityError::KeyMismatch));
        swapped.secret = SecretBytes::new(vec![1; 31]);
        assert!(sign_text(&a.identity, &swapped, "x", NOW).is_err());
        let revoked = revoke(&a.identity, "téléphone perdu", NOW).unwrap();
        assert_eq!(sign_text(&revoked, &a.material, "x", NOW), Err(IdentityError::NotUsable));
        assert_eq!(sign_file(&revoked, &a.material, &mut &b"x"[..], NOW), Err(IdentityError::NotUsable));
    }

    #[test]
    fn graine_exportee_puis_importee() {
        let me = identity("a");
        let seed = keyforge_crypto::hex(me.material.secret.expose());
        for text in [seed.clone(), format!(" {}\r\n", seed.to_uppercase())] {
            let back = import("Moi", &text.into(), NOW).unwrap();
            assert_eq!(back.identity.fingerprint, me.identity.fingerprint);
            assert_eq!(back.identity.public_keys, me.identity.public_keys);
            assert_eq!(back.material.secret, me.material.secret);
            assert_ne!(back.identity.id, me.identity.id);
        }
        for bad in ["", &seed[1..], &format!("{seed}0"), &format!("0x{}", &seed[2..]), &"+1".repeat(32)] {
            let error = import("Moi", &bad.into(), NOW).unwrap_err();
            assert_eq!(error, IdentityError::Malformed("clé privée de signature"), "{bad}");
        }
        // 64 octets, mais pas 64 chiffres ; et une graine coupée en deux lignes n'est pas la nôtre.
        assert!(import("Moi", &"é".repeat(32).into(), NOW).is_err());
        assert!(import("Moi", &format!("{}\n{}", &seed[..31], &seed[32..]).into(), NOW).is_err());
        let public = encode_public_key(&me.identity).unwrap();
        assert!(matches!(import("Moi", &public.into(), NOW), Err(IdentityError::UnsupportedFormat(_))));
    }

    #[test]
    fn cle_publique_relue() {
        let me = identity("a");
        let signer = Signer::from_bytes(&me.identity.public_keys[0].bytes).unwrap();
        assert_eq!(signer.fingerprint, me.identity.fingerprint);
        assert_eq!(parse_public_key(&signer.encode()).unwrap(), signer);
        assert_eq!(signer.encode(), encode_public_key(&me.identity).unwrap());
        assert!(Signer::from_bytes(&[1; 31]).is_err());
        let mut weak = [0u8; 32];
        weak[0] = 1;
        assert!(Signer::from_bytes(&weak).is_err());
    }

    #[test]
    fn jetons_hostiles() {
        let me = identity("a");
        let good = sign_text(&me.identity, &me.material, "x", NOW).unwrap().encode();
        for i in 0..good.len() {
            assert!(DetachedSignature::parse(&good[..i]).is_err());
        }
        assert_eq!(
            DetachedSignature::parse(&good.replace(":v1:", ":v2:")),
            Err(IdentityError::UnsupportedVersion)
        );
        assert!(DetachedSignature::parse(&token(TOKEN, &[3; PAYLOAD])).is_err());
    }

    proptest! {
        #[test]
        fn aller_retour(message in ".{0,200}", other in ".{0,20}") {
            let me = identity("p");
            let text = sign_text(&me.identity, &me.material, &message, NOW).unwrap().encode();
            let signature = DetachedSignature::parse(&text).unwrap();
            prop_assert!(signature.verify_text(&message).is_ok());
            prop_assert_eq!(signature.verify_text(&other).is_ok(), other == message);
        }
    }
}
