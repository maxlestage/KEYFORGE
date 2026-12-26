//! La clé d'un certificat : son type, sa propre signature, sa moitié privée.

use crate::armor::pem_blocks;
use crate::{IdentityError, Result};
use core::fmt;
use der::asn1::{BitStringRef, ObjectIdentifier, UintRef};
use der::{Decode, Sequence};
use ed25519_dalek::pkcs8::DecodePrivateKey;
use keyforge_domain::{Limits, SecretString};
use p256::ecdsa::signature::Verifier;
use p256::pkcs8::{EncodePublicKey, PrivateKeyInfoRef};
use spki::{AlgorithmIdentifierRef, SubjectPublicKeyInfoRef};

const ED25519: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.101.112");
const RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
const EC: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
const P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
const P521: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.35");
const ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");

const RSA_PSS: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.10");

/// En dessous, une clé RSA ne protège plus (NIST SP 800-131A, et tous les navigateurs).
pub const MIN_RSA_BITS: usize = 2048;

/// L'algorithme de la clé d'un certificat.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyAlgorithm {
    /// Ed25519.
    Ed25519,
    /// ECDSA P-256.
    P256,
    /// ECDSA P-384.
    P384,
    /// ECDSA P-521.
    P521,
    /// RSA, et la taille de son module en bits (0 : illisible).
    Rsa(usize),
    /// Un autre algorithme, par son numéro ASN.1.
    Other(String),
}

impl KeyAlgorithm {
    /// Vrai si les deux algorithmes ne peuvent pas être celui d'une même clé.
    fn excludes(&self, other: &KeyAlgorithm) -> bool {
        use KeyAlgorithm::{Other, Rsa};
        match (self, other) {
            (Rsa(_), Rsa(_)) | (Other(_), _) | (_, Other(_)) => false,
            _ => self != other,
        }
    }
}

impl fmt::Display for KeyAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyAlgorithm::Ed25519 => f.write_str("Ed25519"),
            KeyAlgorithm::P256 => f.write_str("ECDSA P-256"),
            KeyAlgorithm::P384 => f.write_str("ECDSA P-384"),
            KeyAlgorithm::P521 => f.write_str("ECDSA P-521"),
            KeyAlgorithm::Rsa(0) => f.write_str("RSA"),
            KeyAlgorithm::Rsa(bits) => write!(f, "RSA {bits} bits"),
            KeyAlgorithm::Other(oid) => f.write_str(oid),
        }
    }
}

/// L'algorithme de la signature d'un certificat, tel qu'il l'annonce.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SignatureAlgorithm {
    /// Ed25519, dont l'empreinte est fixée.
    Ed25519,
    /// ECDSA, avec cette fonction d'empreinte.
    Ecdsa(SignatureDigest),
    /// RSA (PKCS#1 v1.5 ou PSS), avec cette fonction d'empreinte.
    Rsa(SignatureDigest),
    /// DSA, avec cette fonction d'empreinte.
    Dsa(SignatureDigest),
    /// Un autre algorithme, par son numéro ASN.1.
    Other(String),
}

/// La fonction d'empreinte d'une signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignatureDigest {
    /// MD5 : contrefaite en quelques secondes.
    Md5,
    /// SHA-1 : contrefaite, à grands frais, depuis 2017.
    Sha1,
    /// SHA-224.
    Sha224,
    /// SHA-256.
    Sha256,
    /// SHA-384.
    Sha384,
    /// SHA-512.
    Sha512,
}

impl SignatureAlgorithm {
    /// La fonction d'empreinte, si elle est connue et choisie à part.
    pub fn digest(&self) -> Option<SignatureDigest> {
        match self {
            SignatureAlgorithm::Ecdsa(digest)
            | SignatureAlgorithm::Rsa(digest)
            | SignatureAlgorithm::Dsa(digest) => Some(*digest),
            SignatureAlgorithm::Ed25519 | SignatureAlgorithm::Other(_) => None,
        }
    }
}

impl fmt::Display for SignatureAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SignatureAlgorithm::Ed25519 => f.write_str("Ed25519"),
            SignatureAlgorithm::Ecdsa(digest) => write!(f, "ECDSA, {digest}"),
            SignatureAlgorithm::Rsa(digest) => write!(f, "RSA, {digest}"),
            SignatureAlgorithm::Dsa(digest) => write!(f, "DSA, {digest}"),
            SignatureAlgorithm::Other(oid) => f.write_str(oid),
        }
    }
}

impl SignatureDigest {
    /// Vrai si deux contenus de même empreinte se fabriquent : la signature ne prouve plus rien.
    pub fn is_broken(self) -> bool {
        matches!(self, SignatureDigest::Md5 | SignatureDigest::Sha1)
    }
}

impl fmt::Display for SignatureDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SignatureDigest::Md5 => "MD5",
            SignatureDigest::Sha1 => "SHA-1",
            SignatureDigest::Sha224 => "SHA-224",
            SignatureDigest::Sha256 => "SHA-256",
            SignatureDigest::Sha384 => "SHA-384",
            SignatureDigest::Sha512 => "SHA-512",
        })
    }
}

/// Si un certificat est signé par sa propre clé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelfSigned {
    /// Non : l'émetteur annoncé est quelqu'un d'autre.
    No,
    /// Oui, et la signature a été vérifiée.
    Yes,
    /// Il se dit émis par lui-même, mais KeyForge ne sait pas vérifier sa signature (RSA…).
    Unverified,
    /// Il se dit émis par lui-même, et la signature est fausse : altéré, ou signé par une
    /// autre clé du même nom.
    Invalid,
}

/// Si une clé privée est celle d'un certificat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyMatch {
    /// C'est la sienne.
    Matches,
    /// C'est celle d'un autre.
    Different,
    /// Impossible à dire : algorithme ou protection non pris en charge.
    Unknown,
}

/// L'algorithme d'une clé publique de certificat.
pub(super) fn algorithm(key: &SubjectPublicKeyInfoRef<'_>) -> KeyAlgorithm {
    #[derive(Sequence)]
    struct RsaPublicKey<'a> {
        modulus: UintRef<'a>,
        exponent: UintRef<'a>,
    }
    match classify(&key.algorithm) {
        KeyAlgorithm::Rsa(_) => {
            let modulus = key
                .subject_public_key
                .as_bytes()
                .and_then(|bytes| RsaPublicKey::from_der(bytes).ok())
                .filter(|rsa| !rsa.exponent.is_empty())
                .map(|rsa| rsa.modulus.as_bytes());
            KeyAlgorithm::Rsa(modulus.map_or(0, bit_length))
        }
        other => other,
    }
}

/// L'algorithme annoncé d'une signature (RFC 3279, 4055, 5758, 8410).
pub(super) fn signature_algorithm(algorithm: &AlgorithmIdentifierRef<'_>) -> SignatureAlgorithm {
    use SignatureAlgorithm::{Dsa, Ecdsa, Rsa};
    use SignatureDigest::{Md5, Sha1, Sha224, Sha256, Sha384, Sha512};
    if algorithm.oid == ED25519 {
        return SignatureAlgorithm::Ed25519;
    }
    let oid = algorithm.oid.to_string();
    match oid.as_str() {
        "1.2.840.113549.1.1.4" => Rsa(Md5),
        "1.2.840.113549.1.1.5" | "1.3.14.3.2.29" => Rsa(Sha1),
        "1.2.840.113549.1.1.14" => Rsa(Sha224),
        "1.2.840.113549.1.1.11" => Rsa(Sha256),
        "1.2.840.113549.1.1.12" => Rsa(Sha384),
        "1.2.840.113549.1.1.13" => Rsa(Sha512),
        "1.2.840.10040.4.3" => Dsa(Sha1),
        "2.16.840.1.101.3.4.3.1" => Dsa(Sha224),
        "2.16.840.1.101.3.4.3.2" => Dsa(Sha256),
        "1.2.840.10045.4.1" => Ecdsa(Sha1),
        "1.2.840.10045.4.3.1" => Ecdsa(Sha224),
        "1.2.840.10045.4.3.2" => Ecdsa(Sha256),
        "1.2.840.10045.4.3.3" => Ecdsa(Sha384),
        "1.2.840.10045.4.3.4" => Ecdsa(Sha512),
        _ if algorithm.oid == RSA_PSS => pss_digest(algorithm).map_or(SignatureAlgorithm::Other(oid), Rsa),
        _ => SignatureAlgorithm::Other(oid),
    }
}

/// La fonction d'empreinte d'une signature RSA-PSS, dans ses paramètres : absente, c'est SHA-1.
fn pss_digest(algorithm: &AlgorithmIdentifierRef<'_>) -> Option<SignatureDigest> {
    #[derive(Sequence)]
    struct Parameters<'a> {
        #[asn1(context_specific = "0", optional = "true")]
        digest: Option<AlgorithmIdentifierRef<'a>>,
        #[asn1(context_specific = "1", optional = "true")]
        mask: Option<AlgorithmIdentifierRef<'a>>,
        #[asn1(context_specific = "2", optional = "true")]
        salt: Option<u16>,
        #[asn1(context_specific = "3", optional = "true")]
        trailer: Option<u8>,
    }
    let parameters: Parameters<'_> = algorithm.parameters?.decode_as().ok()?;
    let Some(digest) = parameters.digest else { return Some(SignatureDigest::Sha1) };
    Some(match digest.oid.to_string().as_str() {
        "1.3.14.3.2.26" => SignatureDigest::Sha1,
        "2.16.840.1.101.3.4.2.4" => SignatureDigest::Sha224,
        "2.16.840.1.101.3.4.2.1" => SignatureDigest::Sha256,
        "2.16.840.1.101.3.4.2.2" => SignatureDigest::Sha384,
        "2.16.840.1.101.3.4.2.3" => SignatureDigest::Sha512,
        _ => return None,
    })
}

fn bit_length(value: &[u8]) -> usize {
    value
        .first()
        .map_or(0, |&first| value.len().saturating_mul(8).saturating_sub(first.leading_zeros() as usize))
}

fn classify(algorithm: &AlgorithmIdentifierRef<'_>) -> KeyAlgorithm {
    match (algorithm.oid, algorithm.parameters_oid().ok()) {
        (ED25519, _) => KeyAlgorithm::Ed25519,
        (RSA, _) => KeyAlgorithm::Rsa(0),
        (EC, Some(P256)) => KeyAlgorithm::P256,
        (EC, Some(P384)) => KeyAlgorithm::P384,
        (EC, Some(P521)) => KeyAlgorithm::P521,
        (EC, Some(curve)) => KeyAlgorithm::Other(curve.to_string()),
        (oid, _) => KeyAlgorithm::Other(oid.to_string()),
    }
}

/// Vérifie la signature d'un certificat par la clé qu'il contient.
pub(super) fn self_signature(
    key: &SubjectPublicKeyInfoRef<'_>,
    algorithm: &AlgorithmIdentifierRef<'_>,
    signed: &[u8],
    signature: BitStringRef<'_>,
) -> SelfSigned {
    let (Some(key_bytes), Some(signature)) = (key.subject_public_key.as_bytes(), signature.as_bytes()) else {
        return SelfSigned::Invalid;
    };
    let valid = match (classify(&key.algorithm), algorithm.oid) {
        (KeyAlgorithm::Ed25519, ED25519) => {
            let key = <&[u8; 32]>::try_from(key_bytes)
                .ok()
                .and_then(|bytes| ed25519_dalek::VerifyingKey::from_bytes(bytes).ok());
            let signature = ed25519_dalek::Signature::from_slice(signature).ok();
            key.zip(signature).is_some_and(|(k, s)| k.verify_strict(signed, &s).is_ok())
        }
        (KeyAlgorithm::P256, ECDSA_SHA256) => {
            let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(key_bytes).ok();
            let signature = p256::ecdsa::Signature::from_der(signature).ok();
            key.zip(signature).is_some_and(|(k, s)| k.verify(signed, &s).is_ok())
        }
        _ => return SelfSigned::Unverified,
    };
    if valid { SelfSigned::Yes } else { SelfSigned::Invalid }
}

/// Compare la clé publique (SPKI DER) d'un certificat à une clé privée PEM.
pub(super) fn compare(spki: &[u8], key: &KeyAlgorithm, private_key: &SecretString) -> Result<KeyMatch> {
    const MALFORMED: IdentityError = IdentityError::Malformed("clé privée");
    if private_key.len() > Limits::SECRET {
        return Err(IdentityError::TooLarge);
    }
    let blocks = pem_blocks(private_key.expose())?;
    // `openssl ecparam -genkey` écrit un bloc de paramètres avant la clé.
    let block = blocks.iter().find(|b| b.label.ends_with("PRIVATE KEY")).ok_or(MALFORMED)?;
    let (private_algorithm, public) = match block.label {
        "PRIVATE KEY" => {
            let der = block.decode()?;
            let info = PrivateKeyInfoRef::from_der(&der).map_err(|_| MALFORMED)?;
            let algorithm = classify(&info.algorithm);
            let public = match algorithm {
                KeyAlgorithm::Ed25519 => ed25519_dalek::SigningKey::from_pkcs8_der(&der)
                    .map_err(|_| MALFORMED)?
                    .verifying_key()
                    .to_public_key_der(),
                KeyAlgorithm::P256 => p256::SecretKey::from_pkcs8_der(&der)
                    .map_err(|_| MALFORMED)?
                    .public_key()
                    .to_public_key_der(),
                other => {
                    return Ok(if key.excludes(&other) { KeyMatch::Different } else { KeyMatch::Unknown });
                }
            };
            (algorithm, public)
        }
        "EC PRIVATE KEY" => match p256::SecretKey::from_sec1_der(&block.decode()?) {
            Ok(secret) => (KeyAlgorithm::P256, secret.public_key().to_public_key_der()),
            Err(_) => return Ok(KeyMatch::Unknown),
        },
        _ => return Ok(KeyMatch::Unknown),
    };
    let public = public.map_err(|_| MALFORMED)?;
    if public.as_bytes() == spki {
        return Ok(KeyMatch::Matches);
    }
    // Même courbe, autre encodage du point (compressé) : l'égalité des octets ne suffit pas.
    if key == &KeyAlgorithm::P256 && private_algorithm == KeyAlgorithm::P256 {
        let point = |der: &[u8]| {
            let info = SubjectPublicKeyInfoRef::from_der(der).ok()?;
            p256::PublicKey::from_sec1_bytes(info.subject_public_key.as_bytes()?).ok()
        };
        let theirs = point(spki).ok_or(IdentityError::Malformed("clé du certificat"))?;
        return Ok(if point(public.as_bytes()) == Some(theirs) {
            KeyMatch::Matches
        } else {
            KeyMatch::Different
        });
    }
    Ok(match key {
        KeyAlgorithm::Other(_) => KeyMatch::Unknown,
        _ => KeyMatch::Different,
    })
}
