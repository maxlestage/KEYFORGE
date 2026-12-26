//! Les certificats X.509 : lire et montrer ce qu'ils disent.
//!
//! **Rien ici ne valide une chaîne de confiance.** Lire un certificat ne dit ni qu'il est
//! authentique, ni qu'une autorité reconnue l'a émis, ni qu'il est révoqué ou non : KeyForge
//! est hors ligne et n'a pas de magasin d'autorités. Les certificats d'une chaîne sont rendus
//! dans l'ordre du fichier, sans vérifier que l'un a signé l'autre. La seule signature
//! contrôlée est celle d'un certificat par sa propre clé ([`SelfSigned`]).
//!
//! Les champs affichés viennent d'un fichier que n'importe qui a pu écrire : ils sont bornés
//! et débarrassés des caractères de contrôle.

mod keys;
mod names;
mod time;

pub use keys::{KeyAlgorithm, KeyMatch, MIN_RSA_BITS, SelfSigned, SignatureAlgorithm, SignatureDigest};
pub use names::AlternativeName;

use crate::armor::{pem, pem_blocks};
use crate::pair::{NewIdentity, Parts};
use crate::{IdentityError, Result};
use der::asn1::{AnyRef, BitStringRef};
use der::{Decode, Encode, Sequence, Tag, Tagged};
use keyforge_crypto::{hex, sha256};
use keyforge_domain::{
    Certificate, Identity, IdentityStatus, IdentityType, KeyMaterial, Limits, Millis, PublicKey,
    PublicKeyAlgorithm, SecretBytes, SecretString,
};
use sha1::{Digest, Sha1};
use spki::{AlgorithmIdentifierRef, SubjectPublicKeyInfoRef};
use x509_cert::ext::Extensions;
use x509_cert::name::Name;

const LABELS: [&str; 2] = ["CERTIFICATE", "X509 CERTIFICATE"];

/// Plus de certificats que cela n'est pas une chaîne.
const MAX_CHAIN: usize = 32;

/// Un numéro de série tient en 20 octets (RFC 5280) ; quelques autorités débordent.
const MAX_SERIAL: usize = 64;

/// L'enveloppe d'un certificat. Lue ici plutôt que par `x509_cert::Certificate`, qui refuse
/// les dates antérieures à 1970 et réécrit certaines dates : l'empreinte et la signature
/// portent sur les octets d'origine.
#[derive(Sequence)]
struct Envelope<'a> {
    tbs: AnyRef<'a>,
    algorithm: AlgorithmIdentifierRef<'a>,
    signature: BitStringRef<'a>,
}

/// Le contenu signé (RFC 5280, §4.1).
#[derive(Sequence)]
struct Tbs<'a> {
    #[asn1(context_specific = "0", default = "Default::default")]
    version: u8,
    serial: AnyRef<'a>,
    algorithm: AlgorithmIdentifierRef<'a>,
    issuer: Name,
    validity: Dates<'a>,
    subject: Name,
    key: SubjectPublicKeyInfoRef<'a>,
    #[asn1(context_specific = "1", tag_mode = "IMPLICIT", optional = "true")]
    issuer_id: Option<BitStringRef<'a>>,
    #[asn1(context_specific = "2", tag_mode = "IMPLICIT", optional = "true")]
    subject_id: Option<BitStringRef<'a>>,
    #[asn1(context_specific = "3", tag_mode = "EXPLICIT", optional = "true")]
    extensions: Option<Extensions>,
}

#[derive(Sequence)]
struct Dates<'a> {
    not_before: AnyRef<'a>,
    not_after: AnyRef<'a>,
}

/// Ce que dit un certificat. **Aucune confiance n'en découle** (voir le module).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertificateInfo {
    /// Le sujet (`CN=example.org, O=…`), le plus précis d'abord.
    pub subject: String,
    /// L'émetteur annoncé.
    pub issuer: String,
    /// Le numéro de série, en hexadécimal.
    pub serial: String,
    /// Début de validité. Une date antérieure à 1970 devient `Millis(0)`, le plus ancien
    /// instant représentable ; la date exacte est dans [`Self::not_before_unix`].
    pub not_before: Millis,
    /// Fin de validité, avec la même borne.
    pub not_after: Millis,
    /// Début de validité, en secondes depuis 1970 (négatif avant).
    pub not_before_unix: i64,
    /// Fin de validité, en secondes depuis 1970 (négatif avant).
    pub not_after_unix: i64,
    /// Les noms alternatifs : ceux que vérifie un navigateur.
    pub alternative_names: Vec<AlternativeName>,
    /// Vrai si le certificat se dit autorité (`basicConstraints`).
    pub is_authority: bool,
    /// L'algorithme de sa clé.
    pub key: KeyAlgorithm,
    /// L'algorithme par lequel il a été signé, tel qu'il l'annonce.
    pub signature: SignatureAlgorithm,
    /// S'il est signé par sa propre clé.
    pub self_signed: SelfSigned,
    /// L'empreinte SHA-256, en hexadécimal.
    pub sha256: String,
    /// L'empreinte SHA-1, en hexadécimal : pour comparer avec d'anciens outils, pas pour
    /// faire confiance (SHA-1 n'est plus sûr).
    pub sha1: String,
    der: Vec<u8>,
    spki: Vec<u8>,
}

impl CertificateInfo {
    /// Lit un certificat DER.
    pub fn from_der(data: &[u8]) -> Result<Self> {
        if data.len() > Limits::NOTE {
            return Err(IdentityError::TooLarge);
        }
        let malformed = |_: der::Error| IdentityError::Malformed("certificat");
        let envelope = Envelope::from_der(data).map_err(malformed)?;
        let signed = envelope.tbs.to_der().map_err(malformed)?;
        let tbs = Tbs::from_der(&signed).map_err(malformed)?;
        // Les deux algorithmes doivent être identiques (RFC 5280, §4.1.1.2) : sinon celui
        // qui est affiché n'est pas celui qui est signé.
        if tbs.version > 2 || tbs.algorithm != envelope.algorithm {
            return Err(IdentityError::Malformed("certificat"));
        }
        let not_before_unix = time::unix_seconds(tbs.validity.not_before)?;
        let not_after_unix = time::unix_seconds(tbs.validity.not_after)?;
        let extensions = tbs.extensions.as_deref().unwrap_or_default();
        Ok(CertificateInfo {
            subject: names::display(&tbs.subject),
            issuer: names::display(&tbs.issuer),
            serial: serial(tbs.serial)?,
            not_before: time::clamped_millis(not_before_unix),
            not_after: time::clamped_millis(not_after_unix),
            not_before_unix,
            not_after_unix,
            alternative_names: names::alternative_names(extensions)?,
            is_authority: names::is_authority(extensions)?,
            key: keys::algorithm(&tbs.key),
            signature: keys::signature_algorithm(&envelope.algorithm),
            self_signed: if tbs.subject == tbs.issuer {
                keys::self_signature(&tbs.key, &envelope.algorithm, &signed, envelope.signature)
            } else {
                SelfSigned::No
            },
            sha256: hex(&sha256(data)),
            sha1: hex(&Sha1::digest(data)),
            spki: tbs.key.to_der().map_err(malformed)?,
            der: data.to_vec(),
        })
    }

    /// Les octets DER d'origine.
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// Le certificat en PEM.
    pub fn to_pem(&self) -> String {
        pem("CERTIFICATE", &self.der)
    }

    /// Vrai si `now` est dans les dates de validité. Ne dit rien de l'authenticité.
    pub fn is_within_validity(&self, now: Millis) -> bool {
        let now = i64::try_from(now.seconds()).unwrap_or(i64::MAX);
        self.not_before_unix <= now && now <= self.not_after_unix
    }

    /// Vrai si le certificat, tel quel, ne prouve plus rien : clé RSA de moins de [`MIN_RSA_BITS`]
    /// bits, signature MD5 ou SHA-1, ou signature par sa propre clé qui est fausse.
    ///
    /// La signature d'une racine par elle-même ne prouve rien, quel que soit son algorithme : c'est
    /// d'être installée qui la rend de confiance. Elle ne compte donc pas.
    pub fn is_weak(&self) -> bool {
        matches!(self.key, KeyAlgorithm::Rsa(bits) if bits > 0 && bits < MIN_RSA_BITS)
            || match self.self_signed {
                SelfSigned::No => self.signature.digest().is_some_and(SignatureDigest::is_broken),
                SelfSigned::Yes | SelfSigned::Unverified => false,
                SelfSigned::Invalid => true,
            }
    }

    /// Vrai si le certificat ne vaut pas encore à `now`.
    pub fn is_not_yet_valid(&self, now: Millis) -> bool {
        i64::try_from(now.seconds()).unwrap_or(i64::MAX) < self.not_before_unix
    }

    /// Compare la clé du certificat à une clé privée PEM : PKCS#8 (`PRIVATE KEY`) ou SEC1
    /// (`EC PRIVATE KEY`). Répond pour Ed25519 et P-256 ; pour une clé RSA, chiffrée ou d'un
    /// autre type, [`KeyMatch::Unknown`].
    pub fn match_private_key(&self, private_key: &SecretString) -> Result<KeyMatch> {
        keys::compare(&self.spki, &self.key, private_key)
    }
}

/// Lit un certificat ou une chaîne, PEM ou DER. Le premier est celui du serveur ou de la
/// personne ; les suivants, si le fichier est bien fait, sont ses autorités. Rien n'est
/// vérifié de l'un à l'autre. Les autres blocs PEM (clé privée, paramètres) sont ignorés.
pub fn read(data: &[u8]) -> Result<Vec<CertificateInfo>> {
    if data.len() > Limits::NOTE {
        return Err(IdentityError::TooLarge);
    }
    // Un DER commence par une séquence (0x30, « 0 » en ASCII) de longueur longue.
    if data.first() == Some(&0x30) && data.get(1).is_some_and(|b| b & 0x80 != 0) {
        return Ok(vec![CertificateInfo::from_der(data)?]);
    }
    let text = core::str::from_utf8(data).map_err(|_| IdentityError::Malformed("certificat"))?;
    let mut chain = Vec::new();
    for block in pem_blocks(text)?.iter().filter(|b| LABELS.contains(&b.label)) {
        if chain.len() == MAX_CHAIN {
            return Err(IdentityError::TooLarge);
        }
        chain.push(CertificateInfo::from_der(&block.decode()?)?);
    }
    if chain.is_empty() {
        return Err(IdentityError::Malformed("aucun certificat"));
    }
    Ok(chain)
}

/// Le contenu d'une entrée du coffre. Les champs décrivent le premier certificat ; la chaîne
/// entière est gardée, réécrite en PEM. Une clé privée qui ne correspond certainement pas
/// est refusée ; une clé dont on ne peut rien dire est acceptée.
pub fn to_payload(data: &[u8], private_key: Option<&SecretString>) -> Result<Certificate> {
    let chain = read(data)?;
    let leaf = chain.first().ok_or(IdentityError::Malformed("aucun certificat"))?;
    if let Some(key) = private_key
        && leaf.match_private_key(key)? == KeyMatch::Different
    {
        return Err(IdentityError::KeyMismatch);
    }
    Ok(Certificate {
        pem: chain.iter().map(CertificateInfo::to_pem).collect(),
        private_key: private_key.cloned().unwrap_or_default(),
        subject: leaf.subject.clone(),
        issuer: leaf.issuer.clone(),
        fingerprint: leaf.sha256.clone(),
        not_before: Some(leaf.not_before),
        not_after: Some(leaf.not_after),
    })
}

/// Une identité à partir d'un certificat et, si on l'a, de sa clé privée. L'identité expire
/// avec le certificat ; sa clé publique est le certificat DER entier.
pub fn into_identity(
    certificate: &CertificateInfo,
    private_key: Option<&SecretString>,
    name: &str,
    now: Millis,
) -> Result<(Identity, Option<KeyMaterial>)> {
    let public_key = PublicKey { algorithm: PublicKeyAlgorithm::X509, bytes: certificate.der.clone() };
    let parts = Parts {
        name: name.to_owned(),
        identity_type: IdentityType::Certificate,
        public_key,
        fingerprint: certificate.sha256.clone(),
        protocol_version: 1,
        created_at: now,
    };
    let expires_at = Some(certificate.not_after);
    match private_key {
        Some(key) => {
            if certificate.match_private_key(key)? == KeyMatch::Different {
                return Err(IdentityError::KeyMismatch);
            }
            let secret = SecretBytes::from(key.expose().as_bytes());
            let mut new = NewIdentity::assemble(parts, secret)?;
            new.identity.expires_at = expires_at;
            Ok((new.identity, Some(new.material)))
        }
        None => {
            let identity = Identity {
                id: keyforge_domain::Id::random(),
                name: parts.name,
                identity_type: parts.identity_type,
                public_keys: vec![parts.public_key],
                private_keys: Vec::new(),
                fingerprint: parts.fingerprint,
                created_at: now,
                expires_at,
                status: IdentityStatus::Active,
                protocol_version: parts.protocol_version,
            };
            identity.validate()?;
            Ok((identity, None))
        }
    }
}

/// Le numéro de série en hexadécimal, sans l'octet nul qui ne sert qu'au signe.
fn serial(value: AnyRef<'_>) -> Result<String> {
    let bytes = value.value();
    if value.tag() != Tag::Integer || bytes.is_empty() || bytes.len() > MAX_SERIAL {
        return Err(IdentityError::Malformed("numéro de série"));
    }
    Ok(hex(match bytes {
        [0, rest @ ..] if !rest.is_empty() => rest,
        _ => bytes,
    }))
}
