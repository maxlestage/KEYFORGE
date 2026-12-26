//! Les identités : créer, importer, exporter, signer, renouveler, révoquer, supprimer.
//!
//! Une identité a deux enregistrements, l'un public ([`Identity`]), l'autre secret
//! ([`KeyMaterial`]) sous une clé maîtresse distincte : ils sont toujours écrits et effacés
//! ensemble. Les clés pré-signées de Brocolis ne changent que par `keyforge-identity`, qui
//! tient les deux moitiés à jour.

use crate::change::Change;
use crate::sharing::ContactSummary;
use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_crypto::{hex, system_random};
use keyforge_domain::{
    Certificate, Contact, EventKind, Id, Identity, IdentityStatus, IdentityType, KeyMaterial, Millis,
    Payload, PublicKeyAlgorithm, SecretString, ShareSession, SshKey,
};
use keyforge_identity::signing::{self, DetachedSignature, Signer};
use keyforge_identity::ssh::{self, SshAlgorithm, SshPrivateKey, SshPublicKey};
use keyforge_identity::x509::{self, CertificateInfo};
use keyforge_identity::{IdentityError, brocolis, export, lifecycle};
use keyforge_vault::{ItemFilter, fold};
use std::fs::File;
use std::path::Path;

/// Une identité à créer. Un certificat, lui, ne s'importe que tout fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NewIdentityKind {
    /// Une clé SSH.
    Ssh(SshAlgorithm),
    /// Une clé de signature Ed25519.
    Signing,
    /// Un appareil Brocolis v4, pour échanger des secrets.
    Brocolis,
}

/// Une identité telle que les listes la montrent, sans secret.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Faux pour un certificat importé sans sa clé : elle ne peut ni signer ni s'exporter.
    pub has_private_key: bool,
}

impl IdentitySummary {
    pub(crate) fn of(identity: &Identity) -> Self {
        IdentitySummary {
            id: identity.id,
            name: identity.name.clone(),
            identity_type: identity.identity_type,
            algorithm: identity.public_keys.first().map(|key| key.algorithm),
            fingerprint: identity.fingerprint.clone(),
            created_at: identity.created_at,
            expires_at: identity.expires_at,
            status: identity.status.clone(),
            has_private_key: !identity.private_keys.is_empty(),
        }
    }
}

/// Une signature juste. Elle prouve **quelle clé** a signé, pas qui la détient : comparer
/// l'empreinte à une empreinte déjà connue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedSignature {
    /// L'empreinte de la clé qui a signé.
    pub fingerprint: String,
    /// L'identité de ce coffre qui a cette clé, si c'en est une. À lire avec son état : une
    /// signature ne dit pas si elle a été faite avant ou après une révocation.
    pub identity: Option<IdentitySummary>,
    /// À défaut, le contact dont c'est la clé ([`Session::set_contact_signing_key`]). À lire avec son état :
    /// un contact révoqué est nommé aussi.
    pub contact: Option<ContactSummary>,
    /// La clé publique qui a signé (`[[KEYFORGE-PUB:v1:…]]`), à garder pour un contact.
    pub public_key: String,
}

/// L'empreinte d'une clé publique de signature reçue de quelqu'un (`[[KEYFORGE-PUB:v1:…]]`),
/// à comparer à [`VerifiedSignature::fingerprint`].
pub fn signing_key_fingerprint(public_key: &str) -> Result<String> {
    Ok(signing::parse_public_key(public_key)?.fingerprint)
}

/// Le contenu d'une entrée, à partir d'un certificat ou d'une chaîne (PEM ou DER) : sujet,
/// émetteur, empreinte et dates sont lus dans le premier. Une clé privée qui n'est
/// certainement pas la sienne est refusée ([`ErrorCode::Invalid`]).
pub fn read_certificate(certificate: &[u8], private_key: Option<&SecretString>) -> Result<Certificate> {
    let private_key = private_key.filter(|key| !key.expose().trim().is_empty());
    Ok(x509::to_payload(certificate, private_key)?)
}

/// Le contenu d'une entrée, à partir d'une clé privée OpenSSH, gardée telle quelle : algorithme,
/// clé publique et empreinte en sont lus, même si elle est chiffrée.
///
/// Une phrase donnée est essayée ([`ErrorCode::WrongPassphrase`]), sauf si KeyForge ne sait pas
/// ouvrir ce type de clé (RSA…).
pub fn read_ssh_key(private_key: &SecretString, passphrase: Option<&SecretString>) -> Result<SshKey> {
    let public = SshPublicKey::of_private(private_key)?;
    match SshPrivateKey::import(private_key, passphrase) {
        Ok(_) | Err(IdentityError::UnsupportedAlgorithm(_) | IdentityError::UnsupportedFormat(_)) => {}
        Err(IdentityError::PassphraseRequired) if passphrase.is_none_or(SecretString::is_empty) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(SshKey {
        algorithm: public.algorithm,
        public_key: public.line,
        private_key: private_key.clone(),
        passphrase: passphrase.cloned().unwrap_or_default(),
        fingerprint: public.fingerprint,
    })
}

impl Session {
    /// Les identités : en service d'abord, puis par nom.
    pub fn identities(&self) -> Result<Vec<IdentitySummary>> {
        let mut identities = self.engine()?.all::<Identity>()?;
        identities.sort_by_cached_key(|identity| {
            (identity.status != IdentityStatus::Active, fold(&identity.name), identity.created_at)
        });
        Ok(identities.iter().map(IdentitySummary::of).collect())
    }

    /// Une identité.
    pub fn identity(&self, id: Id) -> Result<IdentitySummary> {
        Ok(IdentitySummary::of(&self.identity_record(id)?))
    }

    /// Ce que dit le certificat d'une identité. Aucune confiance n'en découle : sa chaîne
    /// n'est pas validée.
    pub fn identity_certificate(&self, id: Id) -> Result<CertificateInfo> {
        let identity = self.identity_record(id)?;
        match identity.public_keys.first() {
            Some(key) if identity.identity_type == IdentityType::Certificate => {
                Ok(CertificateInfo::from_der(&key.bytes)?)
            }
            _ => Err(IdentityError::WrongType.into()),
        }
    }

    /// Crée une identité ; rend son identifiant.
    pub fn create_identity(&mut self, name: &str, kind: NewIdentityKind, now: Millis) -> Result<Id> {
        let (name, rng) = (name.trim(), &mut system_random());
        let new = match kind {
            NewIdentityKind::Ssh(algorithm) => ssh::create(name, algorithm, now, rng)?,
            NewIdentityKind::Signing => signing::create(name, now, rng)?,
            NewIdentityKind::Brocolis => brocolis::create(name, now, rng)?,
        };
        self.add_identity(&new.identity, Some(&new.material), now)
    }

    /// Importe une clé privée OpenSSH. `passphrase` n'est utile que si elle est chiffrée
    /// ([`ErrorCode::PassphraseRequired`], [`ErrorCode::WrongPassphrase`]) ; elle n'est pas
    /// gardée, la base chiffrant déjà la clé.
    pub fn import_ssh_identity(
        &mut self,
        name: &str,
        private_key: &SecretString,
        passphrase: Option<&SecretString>,
        now: Millis,
    ) -> Result<Id> {
        let new = SshPrivateKey::import(private_key, passphrase)?.into_identity(name.trim(), now)?;
        self.add_identity(&new.identity, Some(&new.material), now)
    }

    /// Remet une clé de signature exportée par KeyForge ([`Session::export_identity_private_key`]) : la
    /// graine Ed25519, 64 chiffres hexadécimaux. L'empreinte est la même, donc les signatures d'avant sont
    /// reconnues ; l'échéance et l'état d'alors, eux, ne sont pas dans l'export.
    pub fn import_signing_identity(&mut self, name: &str, seed: &SecretString, now: Millis) -> Result<Id> {
        let new = signing::import(name.trim(), seed, now)?;
        self.add_identity(&new.identity, Some(&new.material), now)
    }

    /// Importe un certificat (PEM ou DER ; le premier d'une chaîne) et, si on l'a, sa clé
    /// privée en PEM. Une clé qui n'est certainement pas la sienne est refusée.
    pub fn import_certificate(
        &mut self,
        name: &str,
        certificate: &[u8],
        private_key: Option<&SecretString>,
        now: Millis,
    ) -> Result<Id> {
        let chain = x509::read(certificate)?;
        let leaf = chain.first().ok_or(IdentityError::Malformed("aucun certificat"))?;
        let private_key = private_key.filter(|key| !key.expose().trim().is_empty());
        let (identity, material) = x509::into_identity(leaf, private_key, name.trim(), now)?;
        self.add_identity(&identity, material.as_ref(), now)
    }

    fn add_identity(
        &mut self,
        identity: &Identity,
        material: Option<&KeyMaterial>,
        now: Millis,
    ) -> Result<Id> {
        let known = self.engine()?.all::<Identity>()?;
        if known.iter().any(|known| known.fingerprint == identity.fingerprint) {
            return Err(CoreError::new(ErrorCode::AlreadyExists, "cette identité est déjà dans KeyForge"));
        }
        self.change(now, |change| {
            put_pair(change, identity, material)?;
            change.log(EventKind::IdentityCreated, Some(identity.id), None)
        })?;
        Ok(identity.id)
    }

    /// Renomme une identité, quel que soit son état. Ses clés, son empreinte et ce qu'elle a signé ne
    /// changent pas ; son nom ne sort de l'appareil que si elle est partagée ou exportée.
    pub fn rename_identity(&mut self, id: Id, name: &str, now: Millis) -> Result<()> {
        let identity = self.identity_record(id)?;
        if identity.name == name.trim() {
            return Ok(());
        }
        let renamed = Identity { name: name.trim().to_owned(), ..identity };
        self.change(now, |change| {
            change.tx.put(&renamed)?;
            change.log(EventKind::IdentityUpdated, Some(id), None)
        })
    }

    /// Pose, déplace ou retire (`None`) l'échéance d'une identité en service. Refusé pour un certificat, dont
    /// la date est dans le certificat ([`ErrorCode::Refused`]), pour une identité remplacée ou révoquée
    /// ([`ErrorCode::NotUsable`]), et pour une date déjà passée ([`ErrorCode::Invalid`]).
    ///
    /// Échue, une clé de signature ne signe plus et une identité Brocolis n'envoie plus ; celle-ci lit encore
    /// ce qu'elle reçoit. Repousser l'échéance, ou la retirer, la remet en service.
    pub fn set_identity_expiry(&mut self, id: Id, expires_at: Option<Millis>, now: Millis) -> Result<()> {
        let identity = self.identity_record(id)?;
        if identity.identity_type == IdentityType::Certificate {
            return Err(refused(
                "l'échéance d'un certificat vient de lui : importer celui qui le renouvelle",
            ));
        }
        if identity.status != IdentityStatus::Active {
            return Err(IdentityError::NotUsable.into());
        }
        if identity.expires_at == expires_at {
            return Ok(());
        }
        if expires_at.is_some_and(|at| at <= now) {
            return Err(CoreError::invalid("cette échéance est déjà passée"));
        }
        let updated = Identity { expires_at, ..identity };
        self.change(now, |change| {
            change.tx.put(&updated)?;
            change.log(EventKind::IdentityUpdated, Some(id), None)
        })
    }

    /// La clé publique seule, dans le format qu'attendent les outils : paquet Brocolis en
    /// base64, ligne `authorized_keys`, `[[KEYFORGE-PUB:v1:…]]` ou PEM.
    pub fn identity_public_key(&self, id: Id) -> Result<String> {
        Ok(export::public_payload(&self.identity_record(id)?)?)
    }

    /// Un texte à partager : nom, type, empreinte et clé publique. Il dit si l'identité ne doit
    /// plus servir.
    pub fn identity_share_text(&self, id: Id) -> Result<String> {
        Ok(export::share_text(&self.identity_record(id)?)?)
    }

    /// **La clé privée** d'une identité, en clair ou, pour une clé SSH, chiffrée par
    /// `passphrase`. L'export est inscrit au journal avant de la rendre.
    ///
    /// - SSH : format OpenSSH ;
    /// - certificat : le PEM importé ;
    /// - signature : la graine Ed25519 en hexadécimal ;
    /// - Brocolis : refusé ([`ErrorCode::Refused`]). Deux copies d'un même appareil relisent
    ///   chacune ce que l'autre a déjà lu : elle ne voyage que dans une sauvegarde.
    pub fn export_identity_private_key(
        &mut self,
        id: Id,
        passphrase: Option<&SecretString>,
        now: Millis,
    ) -> Result<SecretString> {
        let identity = self.identity_record(id)?;
        if identity.identity_type != IdentityType::Ssh && passphrase.is_some() {
            return Err(refused("seule une clé SSH s'exporte protégée par une phrase"));
        }
        if identity.identity_type == IdentityType::Brocolis {
            return Err(refused("une identité Brocolis ne sort que dans une sauvegarde"));
        }
        let material = self.identity_key(&identity)?;
        let exported = match identity.identity_type {
            IdentityType::Ssh => {
                let key = ssh::open(&identity, &material)?.with_comment(&identity.name)?;
                key.export(passphrase, &mut system_random())?
            }
            IdentityType::Signing => SecretString::new(hex(material.secret.expose())),
            _ => core::str::from_utf8(material.secret.expose())
                .map(SecretString::from)
                .map_err(|_| IdentityError::Malformed("clé privée"))?,
        };
        self.change(now, |change| change.log(EventKind::Exported, Some(id), None))?;
        Ok(exported)
    }

    /// Signe un texte, octet pour octet ; rend la signature à joindre
    /// (`[[KEYFORGE-SIG:v1:…]]`). Refusé si l'identité ne doit plus servir.
    pub fn sign_text(&self, id: Id, text: &str, now: Millis) -> Result<String> {
        let identity = self.identity_record(id)?;
        let material = self.identity_key(&identity)?;
        Ok(signing::sign_text(&identity, &material, text, now)?.encode())
    }

    /// Signe un fichier, lu en flux.
    pub fn sign_file(&self, id: Id, path: &Path, now: Millis) -> Result<String> {
        let identity = self.identity_record(id)?;
        let material = self.identity_key(&identity)?;
        Ok(signing::sign_file(&identity, &material, &mut File::open(path)?, now)?.encode())
    }

    /// Vérifie la signature d'un texte. Fausse, ou faite pour autre chose :
    /// [`ErrorCode::Damaged`].
    pub fn verify_text(&self, text: &str, signature: &str) -> Result<VerifiedSignature> {
        let signature = DetachedSignature::parse(signature)?;
        self.verified(&signature, signature.verify_text(text)?)
    }

    /// Vérifie la signature d'un fichier, lu en flux.
    pub fn verify_file(&self, path: &Path, signature: &str) -> Result<VerifiedSignature> {
        let signature = DetachedSignature::parse(signature)?;
        self.verified(&signature, signature.verify_file(&mut File::open(path)?)?)
    }

    fn verified(&self, signature: &DetachedSignature, signer: Signer) -> Result<VerifiedSignature> {
        let own = self.engine()?.all::<Identity>()?;
        let mut own = own.iter().filter(|i| i.identity_type == IdentityType::Signing);
        let identity = own.find(|identity| signature.is_by(identity)).map(IdentitySummary::of);
        let contact = if identity.is_none() { self.contact_signing_with(&signer.public_key)? } else { None };
        Ok(VerifiedSignature {
            public_key: signer.encode(),
            fingerprint: signer.fingerprint,
            identity,
            contact,
        })
    }

    /// Remplace une identité par une neuve, de mêmes nom et type ; rend l'identifiant de la
    /// neuve. Toutes ses clés changent : les contacts et les serveurs doivent recevoir la
    /// nouvelle. L'ancienne lit encore les messages qui lui étaient destinés, tant qu'elle n'est
    /// pas révoquée. Un certificat ne se renouvelle pas ici : importer le nouveau, puis
    /// [`Session::replace_identity`].
    pub fn renew_identity(&mut self, id: Id, now: Millis) -> Result<Id> {
        let current = self.identity_record(id)?;
        let lifecycle::Rotation { retired, created } =
            lifecycle::rotate(&current, now, &mut system_random())?;
        let successor = created.identity.id;
        self.change(now, |change| {
            put_pair(change, &created.identity, Some(&created.material))?;
            change.tx.put(&retired)?;
            change.log(EventKind::IdentityRotated, Some(id), None)?;
            change.log(EventKind::IdentityCreated, Some(successor), None)
        })?;
        Ok(successor)
    }

    /// Marque une identité comme remplacée par une autre du même type, déjà là et en service.
    pub fn replace_identity(&mut self, id: Id, successor: Id, now: Millis) -> Result<()> {
        let retired = lifecycle::replace(&self.identity_record(id)?, &self.identity_record(successor)?, now)?;
        self.change(now, |change| {
            change.tx.put(&retired)?;
            change.log(EventKind::IdentityRotated, Some(id), None)
        })
    }

    /// Révoque une identité, pour toujours : elle ne signe plus, n'envoie plus et ne lit plus
    /// aucun message. `reason` est obligatoire et reste sur l'appareil.
    pub fn revoke_identity(&mut self, id: Id, reason: &str, now: Millis) -> Result<()> {
        let revoked = lifecycle::revoke(&self.identity_record(id)?, reason, now)?;
        self.change(now, |change| {
            change.tx.put(&revoked)?;
            change.log(EventKind::IdentityRevoked, Some(id), None)
        })
    }

    /// Supprime une identité, ses clés privées et ses conversations. À l'appelant de l'avoir
    /// fait confirmer : ce qui lui était destiné devient illisible. Refusé tant qu'une entrée y
    /// renvoie, corbeille comprise : restaurée, elle ne renverrait plus à rien.
    pub fn delete_identity(&mut self, id: Id, now: Millis) -> Result<()> {
        self.identity_record(id)?;
        let engine = self.engine()?;
        let mut citing = engine.items(&ItemFilter::everything());
        citing.retain(|item| matches!(&item.payload, Payload::Identity(cited) if cited.identity == id));
        if citing.iter().any(|item| item.trashed_at.is_none()) {
            return Err(refused("une entrée du coffre renvoie à cette identité : l'effacer d'abord"));
        }
        if !citing.is_empty() {
            return Err(refused(
                "une entrée de la corbeille renvoie à cette identité : l'effacer définitivement d'abord, \
                 ou vider la corbeille",
            ));
        }
        let keys = engine.all::<KeyMaterial>()?;
        let sessions = engine.all::<ShareSession>()?;
        self.change(now, |change| {
            for key in keys.iter().filter(|key| key.identity == id) {
                change.tx.remove::<KeyMaterial>(key.id)?;
            }
            for session in sessions.iter().filter(|session| session.identity == id) {
                change.tx.remove::<ShareSession>(session.id)?;
            }
            change.tx.remove::<Identity>(id)?;
            change.log(EventKind::IdentityDeleted, Some(id), None)
        })
    }

    /// Renouvelle tout de suite les clés pré-signées d'une identité Brocolis en service (cela
    /// se fait aussi chaque semaine, à l'ouverture). L'empreinte ne change pas ; le paquet à
    /// partager, si.
    pub fn rotate_prekeys(&mut self, id: Id, now: Millis) -> Result<()> {
        let mut identity = self.identity_record(id)?;
        if identity.status != IdentityStatus::Active {
            return Err(IdentityError::NotUsable.into());
        }
        let mut material = self.identity_key(&identity)?;
        brocolis::rotate_prekeys(&mut identity, &mut material, now, &mut system_random())?;
        self.change(now, |change| {
            put_pair(change, &identity, Some(&material))?;
            change.log(EventKind::IdentityRotated, Some(id), None)
        })
    }

    pub(crate) fn identity_record(&self, id: Id) -> Result<Identity> {
        self.engine()?.get::<Identity>(id)?.ok_or_else(CoreError::not_found)
    }

    /// La clé privée d'une identité.
    pub(crate) fn identity_key(&self, identity: &Identity) -> Result<KeyMaterial> {
        let engine = self.engine()?;
        let key = identity.private_keys.first().map(|id| engine.get::<KeyMaterial>(*id)).transpose()?;
        key.flatten().ok_or_else(|| refused("cette identité n'a pas de clé privée ici"))
    }
}

impl Change<'_, '_> {
    /// L'entretien fait à chaque ouverture : renouvelle les clés pré-signées échues des
    /// identités Brocolis en service, efface celles qui ont fait leur temps, et les
    /// conversations qui ne servent plus.
    ///
    /// Une identité remplacée est seulement purgée : lui donner des clés neuves n'aurait pas de
    /// sens, son paquet n'est plus partagé. Un état illisible est laissé en place, sans gêner
    /// l'ouverture.
    pub(crate) fn tend_sharing(&mut self) -> Result<()> {
        let keys = self.tx.all::<KeyMaterial>()?;
        for old in self.tx.all::<Identity>()? {
            let revoked = matches!(old.status, IdentityStatus::Revoked { .. });
            if old.identity_type != IdentityType::Brocolis || revoked {
                continue;
            }
            for old_key in keys.iter().filter(|key| key.identity == old.id) {
                let (mut identity, mut key) = (old.clone(), old_key.clone());
                let due = old.status == IdentityStatus::Active
                    && brocolis::needs_rotation(&identity, &key, self.now).unwrap_or(false);
                let tended = if due {
                    brocolis::rotate_prekeys(&mut identity, &mut key, self.now, &mut system_random())
                } else {
                    brocolis::purge_prekeys(&mut identity, &mut key, self.now)
                };
                if tended.is_err() || (&identity, &key) == (&old, old_key) {
                    continue;
                }
                put_pair(self, &identity, Some(&key))?;
                if due {
                    self.log(EventKind::IdentityRotated, Some(old.id), None)?;
                }
            }
        }
        let (sessions, contacts) = (self.tx.all::<ShareSession>()?, self.tx.all::<Contact>()?);
        let purge = keyforge_share::purge_sessions(&sessions, &contacts, self.now);
        for session in &purge.updated {
            self.tx.put(session)?;
        }
        for id in purge.removed {
            self.tx.remove::<ShareSession>(id)?;
        }
        Ok(())
    }
}

/// Les deux moitiés d'une identité, ensemble.
fn put_pair(change: &mut Change<'_, '_>, identity: &Identity, key: Option<&KeyMaterial>) -> Result<()> {
    if let Some(key) = key {
        change.tx.put(key)?;
    }
    Ok(change.tx.put(identity)?)
}

fn refused(message: &str) -> CoreError {
    CoreError::new(ErrorCode::Refused, message)
}
