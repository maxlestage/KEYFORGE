//! Les clés SSH : Ed25519 et ECDSA P-256, au format OpenSSH.
//!
//! Les clés RSA, DSA, P-384, P-521 et matérielles ne sont pas prises en charge comme clés
//! privées ; leur moitié publique se lit ([`SshPublicKey::parse`],
//! [`SshPublicKey::of_private`]), pour les reconnaître et comparer leur empreinte.

use crate::armor::{pem_blocks, printable};
use crate::pair::{self, NewIdentity, Parts};
use crate::x509::MIN_RSA_BITS;
use crate::{IdentityError, Result};
use keyforge_crypto::Random;
use keyforge_domain::{
    Identity, IdentityType, KeyMaterial, Limits, Millis, PublicKey, PublicKeyAlgorithm, SecretBytes,
    SecretString, SshKey,
};
use ssh_key::private::{EcdsaKeypair, KeypairData};
use ssh_key::{Algorithm, Cipher, EcdsaCurve, HashAlg, Kdf, LineEnding, PrivateKey, public};

/// Le nombre maximal de tours de bcrypt acceptés d'un fichier. OpenSSH en fait 24, les guides
/// prudents 100 à 500 ; au-delà, un fichier hostile gèlerait l'app pendant des minutes.
const MAX_KDF_ROUNDS: u32 = 1024;

const LABEL: &str = "OPENSSH PRIVATE KEY";

/// L'algorithme d'une clé SSH que KeyForge sait créer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SshAlgorithm {
    /// `ssh-ed25519`, le choix par défaut.
    #[default]
    Ed25519,
    /// `ecdsa-sha2-nistp256`, pour les serveurs qui refusent Ed25519.
    P256,
}

impl SshAlgorithm {
    fn wire(self) -> Algorithm {
        match self {
            SshAlgorithm::Ed25519 => Algorithm::Ed25519,
            SshAlgorithm::P256 => Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 },
        }
    }

    fn from_wire(algorithm: &Algorithm) -> Result<Self> {
        Err(IdentityError::UnsupportedAlgorithm(match algorithm {
            Algorithm::Ed25519 => return Ok(SshAlgorithm::Ed25519),
            Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 } => return Ok(SshAlgorithm::P256),
            Algorithm::Rsa { .. } => "clé privée RSA (seule sa partie publique se lit)",
            Algorithm::Ecdsa { .. } => "clé ECDSA autre que P-256",
            Algorithm::Dsa => "clé DSA",
            Algorithm::SkEd25519 | Algorithm::SkEcdsaSha2NistP256 => "clé SSH matérielle",
            _ => "type de clé SSH inconnu",
        }))
    }

    /// Le nom OpenSSH (`ssh-ed25519`…).
    pub fn name(self) -> &'static str {
        match self {
            SshAlgorithm::Ed25519 => "ssh-ed25519",
            SshAlgorithm::P256 => "ecdsa-sha2-nistp256",
        }
    }
}

/// La moitié publique d'une clé SSH, de n'importe quel algorithme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshPublicKey {
    /// L'algorithme (`ssh-ed25519`, `ssh-rsa`…).
    pub algorithm: String,
    /// La clé au format OpenSSH, sur une ligne, commentaire compris.
    pub line: String,
    /// Le commentaire (souvent `qui@machine`), vide s'il est inconnu.
    pub comment: String,
    /// L'empreinte `SHA256:…`, comme `ssh-keygen -l`.
    pub fingerprint: String,
    /// Vrai si l'algorithme ne protège plus : DSA (`ssh-dss`), ou RSA de moins de
    /// [`MIN_RSA_BITS`] bits.
    pub is_weak: bool,
}

impl SshPublicKey {
    /// Lit une ligne `algorithme base64 commentaire` (un fichier `.pub`).
    pub fn parse(line: &str) -> Result<Self> {
        if line.len() > Limits::SECRET {
            return Err(IdentityError::TooLarge);
        }
        let line = line.trim();
        if line.contains(['\n', '\r']) {
            return Err(IdentityError::Malformed("clé publique SSH"));
        }
        let key = public::PublicKey::from_openssh(line)
            .map_err(|_| IdentityError::Malformed("clé publique SSH"))?;
        Self::describe(key.key_data().clone(), key.comment().as_str_lossy())
    }

    /// La moitié publique d'une clé privée OpenSSH, lisible sans phrase même quand la clé est
    /// chiffrée. C'est tout ce que KeyForge lit d'une clé RSA.
    pub fn of_private(pem: &SecretString) -> Result<Self> {
        let key = decode(pem)?;
        Self::describe(key.public_key().key_data().clone(), key.comment().as_str_lossy())
    }

    fn describe(data: public::KeyData, comment: &str) -> Result<Self> {
        // Un commentaire est libre : une fin de ligne y ajouterait une clé à `authorized_keys`.
        let comment = printable(comment.trim(), Limits::NAME);
        let algorithm = data.algorithm().as_str().to_owned();
        let fingerprint = data.fingerprint(HashAlg::Sha256).to_string();
        let is_weak = match &data {
            public::KeyData::Dsa(_) => true,
            public::KeyData::Rsa(key) => {
                usize::try_from(key.key_size()).is_ok_and(|bits| bits < MIN_RSA_BITS)
            }
            _ => false,
        };
        let line = public::PublicKey::new(data, comment.as_str())
            .to_openssh()
            .map_err(|_| IdentityError::Malformed("clé publique SSH"))?;
        Ok(SshPublicKey { algorithm, line, comment, fingerprint, is_weak })
    }
}

/// Une clé privée SSH ouverte. Effacée de la mémoire à la destruction, masquée par `Debug`.
#[derive(Clone)]
pub struct SshPrivateKey {
    key: PrivateKey,
    algorithm: SshAlgorithm,
    comment: String,
}

impl core::fmt::Debug for SshPrivateKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SshPrivateKey").field("algorithm", &self.algorithm).finish_non_exhaustive()
    }
}

impl SshPrivateKey {
    /// Une clé neuve.
    pub fn generate(
        algorithm: SshAlgorithm,
        comment: &str,
        rng: &mut (impl Random + ?Sized),
    ) -> Result<Self> {
        let key = PrivateKey::random(rng, algorithm.wire())
            .map_err(|_| IdentityError::UnsupportedAlgorithm(algorithm.name()))?;
        Self::opened(key, Some(comment))
    }

    /// Lit une clé privée OpenSSH (`-----BEGIN OPENSSH PRIVATE KEY-----`).
    ///
    /// `passphrase` n'est utile que si la clé est chiffrée :
    /// [`IdentityError::PassphraseRequired`] la demande, [`IdentityError::WrongPassphrase`]
    /// dit qu'elle est fausse. Donnée pour une clé en clair, elle est ignorée.
    pub fn import(pem: &SecretString, passphrase: Option<&SecretString>) -> Result<Self> {
        let key = decode(pem)?;
        // Avant de dériver quoi que ce soit : inutile de demander une phrase pour rien.
        SshAlgorithm::from_wire(&key.algorithm())?;
        if !key.is_encrypted() {
            return Self::opened(key, None);
        }
        if key.cipher() == Cipher::TdesCbc {
            return Err(IdentityError::UnsupportedFormat("clé SSH chiffrée par 3DES"));
        }
        let passphrase = passphrase.filter(|p| !p.is_empty()).ok_or(IdentityError::PassphraseRequired)?;
        if passphrase.len() > Limits::SECRET {
            return Err(IdentityError::TooLarge);
        }
        match key.kdf() {
            Kdf::Bcrypt { rounds, .. } if *rounds <= MAX_KDF_ROUNDS => {}
            Kdf::Bcrypt { .. } => return Err(IdentityError::KdfTooExpensive),
            _ => return Err(IdentityError::UnsupportedFormat("dérivation de clé SSH inconnue")),
        }
        let key = key.decrypt(passphrase.expose().as_bytes()).map_err(|_| IdentityError::WrongPassphrase)?;
        Self::opened(key, None)
    }

    /// Rouvre la clé d'une entrée du coffre, avec la phrase qui y est rangée.
    pub fn from_payload(payload: &SshKey) -> Result<Self> {
        Self::import(&payload.private_key, Some(&payload.passphrase))
    }

    /// Vérifie une clé en clair et normalise son commentaire.
    fn opened(mut key: PrivateKey, comment: Option<&str>) -> Result<Self> {
        let algorithm = SshAlgorithm::from_wire(&key.algorithm())?;
        // Le format ECDSA répète la clé publique sans la lier à la privée : une paire
        // dépareillée signerait sous une autre identité que celle affichée.
        if let KeypairData::Ecdsa(EcdsaKeypair::NistP256 { public, private }) = key.key_data() {
            let derived = p256::SecretKey::from_slice(private.as_slice())
                .map_err(|_| IdentityError::Malformed("clé privée SSH"))?
                .public_key();
            if derived.to_sec1_bytes().as_ref() != public.as_bytes() {
                return Err(IdentityError::KeyMismatch);
            }
        }
        let comment = comment.unwrap_or_else(|| key.comment().as_str_lossy());
        let comment = printable(comment.trim(), Limits::NAME);
        key.set_comment(comment.as_str());
        Ok(SshPrivateKey { key, algorithm, comment })
    }

    /// L'algorithme.
    pub fn algorithm(&self) -> SshAlgorithm {
        self.algorithm
    }

    /// Le commentaire.
    pub fn comment(&self) -> &str {
        &self.comment
    }

    /// La même clé, avec un autre commentaire (l'empreinte ne change pas).
    pub fn with_comment(self, comment: &str) -> Result<Self> {
        Self::opened(self.key, Some(comment))
    }

    /// La moitié publique.
    pub fn public(&self) -> Result<SshPublicKey> {
        SshPublicKey::describe(self.key.public_key().key_data().clone(), &self.comment)
    }

    /// L'empreinte `SHA256:…`.
    pub fn fingerprint(&self) -> String {
        self.key.fingerprint(HashAlg::Sha256).to_string()
    }

    /// La clé privée au format OpenSSH, chiffrée par `passphrase` (AES-256-CTR et bcrypt,
    /// comme `ssh-keygen`) ou en clair (`None`).
    ///
    /// Une phrase vide est refusée : `ssh-keygen` l'entend comme « pas de chiffrement », et
    /// l'appelant croirait la clé protégée.
    pub fn export(
        &self,
        passphrase: Option<&SecretString>,
        rng: &mut (impl Random + ?Sized),
    ) -> Result<SecretString> {
        let failed = |_| IdentityError::Malformed("clé privée SSH");
        let pem = match passphrase {
            None => self.key.to_openssh(LineEnding::LF).map_err(failed)?,
            Some(phrase) if phrase.is_empty() => return Err(IdentityError::EmptyPassphrase),
            Some(phrase) => self
                .key
                .encrypt(rng, phrase.expose().as_bytes())
                .and_then(|key| key.to_openssh(LineEnding::LF))
                .map_err(failed)?,
        };
        Ok(SecretString::from(pem.as_str()))
    }

    /// Le contenu d'une entrée du coffre. Avec une phrase, la clé y est chiffrée et la phrase
    /// rangée à côté : c'est ce qu'on copie sur un serveur ou un ordinateur.
    pub fn to_payload(
        &self,
        passphrase: Option<&SecretString>,
        rng: &mut (impl Random + ?Sized),
    ) -> Result<SshKey> {
        let public = self.public()?;
        Ok(SshKey {
            algorithm: public.algorithm,
            public_key: public.line,
            private_key: self.export(passphrase, rng)?,
            passphrase: passphrase.cloned().unwrap_or_default(),
            fingerprint: public.fingerprint,
        })
    }

    /// Une identité SSH de KeyForge à partir de cette clé.
    pub fn into_identity(self, name: &str, now: Millis) -> Result<NewIdentity> {
        let (algorithm, bytes) = match self.key.public_key().key_data() {
            public::KeyData::Ed25519(key) => (PublicKeyAlgorithm::Ed25519, key.0.to_vec()),
            public::KeyData::Ecdsa(key) => (PublicKeyAlgorithm::P256, key.as_sec1_bytes().to_vec()),
            _ => return Err(IdentityError::WrongType),
        };
        let secret =
            self.key.to_openssh(LineEnding::LF).map_err(|_| IdentityError::Malformed("clé privée SSH"))?;
        NewIdentity::assemble(
            Parts {
                name: name.to_owned(),
                identity_type: IdentityType::Ssh,
                public_key: PublicKey { algorithm, bytes },
                fingerprint: self.fingerprint(),
                protocol_version: 1,
                created_at: now,
            },
            SecretBytes::from(secret.as_bytes()),
        )
    }
}

/// Une identité SSH neuve ; le nom sert de commentaire.
pub fn create(
    name: &str,
    algorithm: SshAlgorithm,
    now: Millis,
    rng: &mut (impl Random + ?Sized),
) -> Result<NewIdentity> {
    SshPrivateKey::generate(algorithm, name, rng)?.into_identity(name, now)
}

/// La clé privée d'une identité SSH.
pub fn open(identity: &Identity, material: &KeyMaterial) -> Result<SshPrivateKey> {
    pair::check(identity, material, IdentityType::Ssh)?;
    let pem = core::str::from_utf8(material.secret.expose())
        .map_err(|_| IdentityError::Malformed("clé privée SSH"))?;
    let key = SshPrivateKey::import(&SecretString::from(pem), None)?;
    if key.fingerprint() != identity.fingerprint {
        return Err(IdentityError::KeyMismatch);
    }
    Ok(key)
}

/// L'algorithme d'une identité SSH.
pub(crate) fn algorithm_of(identity: &Identity) -> Result<SshAlgorithm> {
    match pair::public_key(identity)?.algorithm {
        PublicKeyAlgorithm::Ed25519 => Ok(SshAlgorithm::Ed25519),
        PublicKeyAlgorithm::P256 => Ok(SshAlgorithm::P256),
        _ => Err(IdentityError::WrongType),
    }
}

/// La clé publique d'une identité SSH, sur une ligne, le nom de l'identité en commentaire.
pub(crate) fn public_line(identity: &Identity) -> Result<String> {
    let key = pair::public_key(identity)?;
    const MALFORMED: IdentityError = IdentityError::Malformed("clé publique SSH");
    let data = match algorithm_of(identity)? {
        SshAlgorithm::Ed25519 => {
            let bytes: [u8; 32] = key.bytes.as_slice().try_into().map_err(|_| MALFORMED)?;
            public::KeyData::Ed25519(public::Ed25519PublicKey(bytes))
        }
        SshAlgorithm::P256 => public::KeyData::Ecdsa(
            public::EcdsaPublicKey::from_sec1_bytes(&key.bytes).map_err(|_| MALFORMED)?,
        ),
    };
    Ok(SshPublicKey::describe(data, &identity.name)?.line)
}

/// Lit l'enveloppe d'une clé privée, sans la déchiffrer.
fn decode(pem: &SecretString) -> Result<PrivateKey> {
    let text = pem.expose();
    if text.len() > Limits::SECRET {
        return Err(IdentityError::TooLarge);
    }
    if text.trim_start().starts_with("PuTTY-User-Key-File") {
        return Err(IdentityError::UnsupportedFormat(
            "clé PuTTY (l'exporter au format OpenSSH depuis PuTTYgen)",
        ));
    }
    let blocks = pem_blocks(text)?;
    let Some(block) = blocks.first() else {
        let public = SshPublicKey::parse(text).is_ok();
        return Err(if public {
            IdentityError::UnsupportedFormat("ceci est une clé publique SSH, pas une clé privée")
        } else {
            IdentityError::Malformed("aucune clé privée SSH")
        });
    };
    match block.label {
        LABEL if blocks.len() == 1 => {}
        LABEL => return Err(IdentityError::Malformed("plusieurs clés dans le même texte")),
        "RSA PRIVATE KEY"
        | "DSA PRIVATE KEY"
        | "EC PRIVATE KEY"
        | "PRIVATE KEY"
        | "ENCRYPTED PRIVATE KEY" => {
            return Err(IdentityError::UnsupportedFormat(
                "ancienne clé PEM (la convertir par « ssh-keygen -p -f fichier »)",
            ));
        }
        _ => return Err(IdentityError::UnsupportedFormat("ce bloc PEM n'est pas une clé privée SSH")),
    }
    let bytes = block.decode()?;
    PrivateKey::from_bytes(&bytes).map_err(|error| match error {
        ssh_key::Error::AlgorithmUnknown | ssh_key::Error::AlgorithmUnsupported { .. } => {
            IdentityError::UnsupportedAlgorithm("type de clé SSH inconnu")
        }
        _ => IdentityError::Malformed("clé privée SSH"),
    })
}
