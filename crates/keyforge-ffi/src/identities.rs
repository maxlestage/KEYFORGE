//! Les identités : clés SSH, certificats, signature, appareils Brocolis.

use crate::error::Result;
use crate::guard::contain;
use crate::items::{Certificate, SshKey};
use crate::session::KeyForgeSession;
use crate::sharing::ContactSummary;
use crate::types::{FilePath, Id, Millis, SecretString};
use keyforge_core::{AlternativeName, CertificateInfo};

pub(crate) use keyforge_core::domain::{IdentityStatus, IdentityType, PublicKeyAlgorithm};
pub(crate) use keyforge_core::{
    IdentitySummary, NewIdentityKind, SelfSigned, SshAlgorithm, VerifiedSignature,
};

/// L'algorithme d'une clé SSH.
#[uniffi::remote(Enum)]
pub enum SshAlgorithm {
    /// `ssh-ed25519`, le choix par défaut.
    Ed25519,
    /// `ecdsa-sha2-nistp256`, pour les serveurs qui refusent Ed25519.
    P256,
}

/// Une identité à créer.
#[uniffi::remote(Enum)]
pub enum NewIdentityKind {
    /// Une clé SSH.
    Ssh(SshAlgorithm),
    /// Une clé de signature Ed25519.
    Signing,
    /// Un appareil Brocolis, pour échanger des secrets.
    Brocolis,
}

/// À quoi sert une identité.
#[uniffi::remote(Enum)]
pub enum IdentityType {
    /// Un appareil Brocolis : échanger des secrets.
    Brocolis,
    /// Une clé SSH.
    Ssh,
    /// Une clé de signature Ed25519.
    Signing,
    /// Un certificat et sa clé.
    Certificate,
}

/// Un algorithme de clé publique.
#[uniffi::remote(Enum)]
pub enum PublicKeyAlgorithm {
    /// Ed25519 (signature).
    Ed25519,
    /// X25519 (échange).
    X25519,
    /// ML-KEM-768 (échange post-quantique).
    MlKem768,
    /// ECDSA P-256 (signature).
    P256,
    /// Un paquet de clés Brocolis complet.
    BrocolisBundle,
    /// Une clé contenue dans un certificat X.509.
    X509,
}

/// L'état d'une identité.
#[uniffi::remote(Enum)]
pub enum IdentityStatus {
    /// En service.
    Active,
    /// Remplacée par une autre.
    Rotated {
        /// Quand.
        at: Millis,
        /// Celle qui la remplace.
        by: Id,
    },
    /// Révoquée : elle ne doit plus servir.
    Revoked {
        /// Quand.
        at: Millis,
        /// Pourquoi.
        reason: String,
    },
}

/// Une identité, sans ses clés.
#[uniffi::remote(Record)]
pub struct IdentitySummary {
    /// L'identifiant.
    pub id: Id,
    /// Le nom.
    pub name: String,
    /// À quoi elle sert.
    pub identity_type: IdentityType,
    /// L'algorithme de sa clé publique.
    pub algorithm: Option<PublicKeyAlgorithm>,
    /// Son empreinte, à comparer de vive voix.
    pub fingerprint: String,
    /// Création.
    pub created_at: Millis,
    /// Expiration.
    pub expires_at: Option<Millis>,
    /// Active, remplacée ou révoquée.
    pub status: IdentityStatus,
    /// Faux pour un certificat importé sans sa clé.
    pub has_private_key: bool,
}

/// Une signature valide.
#[uniffi::remote(Record)]
pub struct VerifiedSignature {
    /// L'empreinte de la clé qui a signé.
    pub fingerprint: String,
    /// L'identité de ce coffre qui a cette clé, si c'en est une. À lire avec son état.
    pub identity: Option<IdentitySummary>,
    /// À défaut, le contact dont c'est la clé (`setContactSigningKey`). À lire avec son état : un contact
    /// révoqué est nommé aussi.
    #[uniffi(default)]
    pub contact: Option<ContactSummary>,
    /// La clé publique qui a signé (`[[KEYFORGE-PUB:v1:…]]`), à passer à `setContactSigningKey`.
    #[uniffi(default = "")]
    pub public_key: String,
}

/// Si un certificat est signé par sa propre clé.
#[uniffi::remote(Enum)]
pub enum SelfSigned {
    /// Non : l'émetteur annoncé est quelqu'un d'autre.
    No,
    /// Oui, et la signature a été vérifiée.
    Yes,
    /// Il se dit émis par lui-même, mais KeyForge ne sait pas vérifier sa signature.
    Unverified,
    /// Il se dit émis par lui-même, et la signature est fausse.
    Invalid,
}

/// Ce que dit un certificat. **Aucune confiance n'en découle** : sa chaîne n'est pas validée.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CertificateDetails {
    /// Le sujet (`CN=example.org, O=…`).
    pub subject: String,
    /// L'émetteur annoncé.
    pub issuer: String,
    /// Le numéro de série, en hexadécimal.
    pub serial: String,
    /// Début de validité (au plus tôt en 1970).
    pub not_before: Millis,
    /// Fin de validité.
    pub not_after: Millis,
    /// Les noms alternatifs : domaines, adresses IP, adresses électroniques, adresses web.
    pub alternative_names: Vec<String>,
    /// Vrai si le certificat se dit autorité.
    pub is_authority: bool,
    /// L'algorithme de sa clé (`RSA 2048 bits`).
    pub key: String,
    /// S'il est signé par sa propre clé.
    pub self_signed: SelfSigned,
    /// L'empreinte SHA-256, en hexadécimal.
    pub sha256: String,
    /// L'empreinte SHA-1, pour comparer avec d'anciens outils, pas pour faire confiance.
    pub sha1: String,
    /// L'algorithme par lequel il a été signé (`RSA, SHA-256`), tel qu'il l'annonce.
    pub signature: String,
    /// Vrai s'il est trop faible, comme le constat `weakKey` : clé RSA de moins de 2048 bits, signature MD5 ou
    /// SHA-1 (sauf d'une racine par elle-même), ou signature par sa propre clé qui est fausse.
    pub is_weak: bool,
}

impl From<CertificateInfo> for CertificateDetails {
    fn from(info: CertificateInfo) -> Self {
        let names = info.alternative_names.iter().filter_map(|name| match name {
            AlternativeName::Dns(text) | AlternativeName::Email(text) | AlternativeName::Uri(text) => {
                Some(text.clone())
            }
            AlternativeName::Ip(address) => Some(address.to_string()),
            AlternativeName::Other => None,
        });
        CertificateDetails {
            is_weak: info.is_weak(),
            signature: info.signature.to_string(),
            alternative_names: names.collect(),
            subject: info.subject,
            issuer: info.issuer,
            serial: info.serial,
            not_before: info.not_before,
            not_after: info.not_after,
            is_authority: info.is_authority,
            key: info.key.to_string(),
            self_signed: info.self_signed,
            sha256: info.sha256,
            sha1: info.sha1,
        }
    }
}

/// L'empreinte d'une clé publique de signature reçue de quelqu'un (`[[KEYFORGE-PUB:v1:…]]`), à
/// comparer à celle d'une signature vérifiée.
#[uniffi::export]
pub fn signing_key_fingerprint(public_key: String) -> Result<String> {
    Ok(contain(|| keyforge_core::signing_key_fingerprint(&public_key))?)
}

/// Le contenu d'une entrée `certificate`, à partir d'un certificat ou d'une chaîne (PEM ou DER) :
/// sujet, émetteur, empreinte et échéance en sont lus. `invalid` si la clé privée n'est pas la
/// sienne.
#[uniffi::export]
pub fn read_certificate(certificate: Vec<u8>, private_key: Option<SecretString>) -> Result<Certificate> {
    Ok(contain(|| keyforge_core::read_certificate(&certificate, private_key.as_ref()))?)
}

/// Le contenu d'une entrée `sshKey`, à partir d'une clé privée OpenSSH, gardée telle quelle :
/// algorithme, clé publique et empreinte en sont lus, même si elle est chiffrée. `passphrase`,
/// donnée, est essayée (`wrongPassphrase`) et gardée.
#[uniffi::export]
pub fn read_ssh_key(private_key: SecretString, passphrase: Option<SecretString>) -> Result<SshKey> {
    Ok(contain(|| keyforge_core::read_ssh_key(&private_key, passphrase.as_ref()))?)
}

/// Les identités.
#[uniffi::export]
impl KeyForgeSession {
    /// Les identités : en service d'abord, puis par nom.
    pub fn identities(&self) -> Result<Vec<IdentitySummary>> {
        self.call(|session, _| session.identities())
    }

    /// Une identité.
    pub fn identity(&self, id: Id) -> Result<IdentitySummary> {
        self.call(|session, _| session.identity(id))
    }

    /// Ce que dit le certificat d'une identité.
    pub fn identity_certificate(&self, id: Id) -> Result<CertificateDetails> {
        self.call(|session, _| Ok(session.identity_certificate(id)?.into()))
    }

    /// Crée une identité ; rend son identifiant.
    pub fn create_identity(&self, name: String, kind: NewIdentityKind) -> Result<Id> {
        self.call(|session, now| session.create_identity(&name, kind, now))
    }

    /// Importe une clé privée OpenSSH. `passphrase` n'est utile que si elle est chiffrée ; elle n'est
    /// pas gardée.
    pub fn import_ssh_identity(
        &self,
        name: String,
        private_key: SecretString,
        passphrase: Option<SecretString>,
    ) -> Result<Id> {
        self.call(|session, now| session.import_ssh_identity(&name, &private_key, passphrase.as_ref(), now))
    }

    /// Remet une clé de signature exportée par `exportIdentityPrivateKey` : 64 chiffres hexadécimaux, blancs
    /// autour tolérés. Même clé, même empreinte. `damaged` : ce n'en est pas une ; `unsupported` : c'est une clé
    /// publique ; `alreadyExists` : elle est déjà là.
    pub fn import_signing_identity(&self, name: String, private_key: SecretString) -> Result<Id> {
        self.call(|session, now| session.import_signing_identity(&name, &private_key, now))
    }

    /// Importe un certificat (PEM ou DER) et, si on l'a, sa clé privée en PEM.
    pub fn import_certificate(
        &self,
        name: String,
        certificate: Vec<u8>,
        private_key: Option<SecretString>,
    ) -> Result<Id> {
        self.call(|session, now| session.import_certificate(&name, &certificate, private_key.as_ref(), now))
    }

    /// Renomme une identité. Ses clés et son empreinte ne changent pas.
    pub fn rename_identity(&self, id: Id, name: String) -> Result<()> {
        self.call(|session, now| session.rename_identity(id, &name, now))
    }

    /// Pose, déplace ou retire (`nil`) l'échéance d'une identité en service. Échue, une clé de signature ne signe
    /// plus et un appareil Brocolis n'envoie plus, mais lit encore ; une autre échéance la remet en service.
    /// `refused` : un certificat a la sienne ; `notUsable` : remplacée ou révoquée ; `invalid` : date passée.
    pub fn set_identity_expiry(&self, id: Id, expires_at: Option<Millis>) -> Result<()> {
        self.call(|session, now| session.set_identity_expiry(id, expires_at, now))
    }

    /// La clé publique seule, dans le format qu'attendent les outils.
    pub fn identity_public_key(&self, id: Id) -> Result<String> {
        self.call(|session, _| session.identity_public_key(id))
    }

    /// Un texte à partager : nom, type, empreinte et clé publique.
    pub fn identity_share_text(&self, id: Id) -> Result<String> {
        self.call(|session, _| session.identity_share_text(id))
    }

    /// **La clé privée** d'une identité, en clair ou, pour une clé SSH, chiffrée par `passphrase`.
    /// Refusé pour un appareil Brocolis, qui ne voyage que dans une sauvegarde.
    pub fn export_identity_private_key(
        &self,
        id: Id,
        passphrase: Option<SecretString>,
    ) -> Result<SecretString> {
        self.call(|session, now| session.export_identity_private_key(id, passphrase.as_ref(), now))
    }

    /// Signe un texte ; rend la signature à joindre.
    pub fn sign_text(&self, id: Id, text: String) -> Result<String> {
        self.call(|session, now| session.sign_text(id, &text, now))
    }

    /// Signe un fichier.
    pub fn sign_file(&self, id: Id, file: FilePath) -> Result<String> {
        self.call(|session, now| session.sign_file(id, &file, now))
    }

    /// Vérifie la signature d'un texte. Fausse : `damaged`.
    pub fn verify_text(&self, text: String, signature: String) -> Result<VerifiedSignature> {
        self.call(|session, _| session.verify_text(&text, &signature))
    }

    /// Vérifie la signature d'un fichier.
    pub fn verify_file(&self, file: FilePath, signature: String) -> Result<VerifiedSignature> {
        self.call(|session, _| session.verify_file(&file, &signature))
    }

    /// Remplace une identité par une neuve, de mêmes nom et type ; rend l'identifiant de la neuve.
    /// Contacts et serveurs doivent recevoir la nouvelle clé.
    pub fn renew_identity(&self, id: Id) -> Result<Id> {
        self.call(|session, now| session.renew_identity(id, now))
    }

    /// Marque une identité comme remplacée par une autre du même type, déjà là et en service.
    pub fn replace_identity(&self, id: Id, successor: Id) -> Result<()> {
        self.call(|session, now| session.replace_identity(id, successor, now))
    }

    /// Révoque une identité, pour toujours. `reason` est obligatoire et reste sur l'appareil.
    pub fn revoke_identity(&self, id: Id, reason: String) -> Result<()> {
        self.call(|session, now| session.revoke_identity(id, &reason, now))
    }

    /// Supprime une identité, ses clés privées et ses conversations, après confirmation. Refusé tant
    /// qu'une entrée hors de la corbeille y renvoie.
    pub fn delete_identity(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.delete_identity(id, now))
    }

    /// Renouvelle tout de suite les clés pré-signées d'un appareil Brocolis. L'empreinte ne change
    /// pas ; le paquet à partager, si.
    pub fn rotate_prekeys(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.rotate_prekeys(id, now))
    }
}
