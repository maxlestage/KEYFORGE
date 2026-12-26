//! Le partage par Brocolis : contacts, envois, réceptions, conversations.
//!
//! `keyforge-share` calcule, ce module écrit. L'ordre est tout ce qui compte ici :
//!
//! - **à l'envoi**, la conversation est dans la base avant que le message soit rendu : la
//!   perdre ferait chiffrer deux messages par la même clé ;
//! - **à la réception**, la clé (qui retient ce qu'elle a déjà lu) et la conversation sont
//!   écrites ensemble avant que le contenu soit rendu, et relues avant le message suivant.
//!
//! Un message ne s'ouvre donc qu'une fois. Son contenu est gardé dans la base, scellé, par la même
//! transaction ([`Session::waiting_messages`]), jusqu'à ce que l'app dise qu'il est rangé ou refusé
//! ([`Session::settle_message`]) : une app tuée entre les deux ne perd rien.

use crate::change::Change;
use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_domain::{
    Contact, ContactStatus, Document, EventKind, FileRecord, Id, Identity, IdentityStatus, IdentityType,
    Item, ItemKind, KeyMaterial, Limits, Message, Millis, Payload, PublicKeyAlgorithm, SecretString,
    ShareSession,
};
use keyforge_files::{BlobReader, BlobWriter, FilesError, NewFile, safe_file_name, write_atomically};
use keyforge_identity::IdentityError;
use keyforge_identity::signing::{self, Signer};
use keyforge_share::{
    Body, Delivery, IdentityChange, PublicBundle, Sender, ShareError, SharedFile, SharedItem, Trust,
};
use keyforge_vault::fold;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Le nombre de messages qu'un seul texte collé peut contenir.
const MAX_MESSAGES: usize = 64;

/// Le nombre de messages reçus qui peuvent attendre d'être rangés. Au-delà, un message de plus est
/// refusé **avant** d'être ouvert : il s'ouvrira quand il y aura de la place.
pub const WAITING_MAX: usize = 200;

/// Les jours pendant lesquels un message reçu attend d'être rangé, au moins.
pub const WAITING_DAYS: u64 = 90;

/// Les jours pendant lesquels une échéance doit se vérifier avant que quoi que ce soit ne parte.
const CONFIRMED_DAYS: u64 = 7;

/// Un contact, tel que les listes le montrent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le nom.
    pub name: String,
    /// L'empreinte de son identité, à comparer de vive voix.
    pub fingerprint: String,
    /// Jamais vérifié, vérifié ou révoqué.
    pub status: ContactStatus,
    /// Quand son empreinte a été vérifiée.
    pub verified_at: Option<Millis>,
    /// Quand son paquet de clés a été reçu. Trop ancien, il est à redemander.
    pub bundle_at: Millis,
    /// Le dernier message échangé.
    pub last_message_at: Option<Millis>,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
    /// L'empreinte de sa seule clé d'échange, celle que portent ses messages
    /// ([`Sender::exchange_fingerprint`]). `None` si son paquet est illisible.
    pub exchange_fingerprint: Option<String>,
    /// L'empreinte de sa clé de signature, si on l'a gardée ([`Session::set_contact_signing_key`]).
    pub signing_fingerprint: Option<String>,
}

/// Ce que dit un paquet de clés collé, avant d'en faire quoi que ce soit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleInfo {
    /// L'empreinte de l'identité, à comparer de vive voix.
    pub fingerprint: String,
    /// L'empreinte de la seule clé d'échange : ce qu'un message révèle d'un expéditeur inconnu
    /// ([`Sender::exchange_fingerprint`]).
    pub exchange_fingerprint: String,
    /// Le contact qui a déjà cette clé d'échange.
    pub contact: Option<Id>,
    /// L'identité de ce coffre qui a cette clé : c'est son propre paquet.
    pub identity: Option<Id>,
}

/// Une conversation chiffrée en cours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareSessionSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le contact ; `None` pour un expéditeur inconnu.
    pub contact: Option<Id>,
    /// L'identité utilisée de ce côté.
    pub identity: Id,
    /// Le dernier message.
    pub last_used_at: Millis,
}

/// Un message chiffré, à envoyer par n'importe quel canal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentMessage {
    /// Le message (`[[BROCOLIS:v4:…]]`).
    pub token: String,
    /// Vrai si l'empreinte du destinataire n'a jamais été comparée : à dire.
    pub recipient_unverified: bool,
    /// Vrai si le paquet du destinataire est ancien : il pourrait ne pas savoir lire. Lui en
    /// demander un neuf.
    pub bundle_may_be_expired: bool,
}

/// Un fichier chiffré et le message qui l'ouvre, à envoyer tous les deux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentFile {
    /// Le message : la clé et la description du fichier.
    pub message: SentMessage,
    /// Le fichier chiffré. Son nom ne dit rien du contenu.
    pub path: PathBuf,
}

/// Un message ouvert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedMessage {
    /// Un texte, une entrée ([`Session::accept_item`]) ou un fichier
    /// ([`Session::accept_file`], [`Session::export_received_file`]).
    pub body: Body,
    /// Qui l'a écrit, et ce qu'on sait de lui.
    pub sender: Sender,
    /// L'identité à qui il était destiné.
    pub identity: Id,
    /// Sous quel identifiant il attend ([`Session::settle_message`]).
    pub waiting: Id,
}

/// Un message reçu qui attend d'être rangé, sans son secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingMessage {
    /// L'identifiant.
    pub id: Id,
    /// Quand il a été ouvert.
    pub received_at: Millis,
    /// Jusqu'à quand il attend. Ensuite il s'efface tout seul, dans la semaine. À annoncer.
    pub expires_at: Millis,
    /// L'identité à qui il était destiné.
    pub identity: Id,
    /// Qui l'a écrit, d'après les contacts d'aujourd'hui. Un contact révoqué depuis est « non vérifié ».
    pub sender: Sender,
    /// Ce qu'il contient.
    pub content: WaitingContent,
}

/// Le contenu d'un message en attente, tel qu'une liste le montre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitingContent {
    /// Un texte.
    Text,
    /// Une entrée.
    Item {
        /// Son titre.
        title: String,
        /// Son type.
        kind: ItemKind,
    },
    /// Un fichier, dont l'exemplaire chiffré voyage à part.
    File {
        /// Son nom.
        file_name: String,
        /// Son type MIME.
        mime: String,
        /// Sa taille en clair, en octets.
        size: u64,
        /// Le nom sous lequel l'expéditeur a envoyé le fichier chiffré.
        blob_name: String,
    },
}

/// Contacts.
impl Session {
    /// Les contacts, par nom ; les révoqués à la fin.
    pub fn contacts(&self) -> Result<Vec<ContactSummary>> {
        let engine = self.engine()?;
        let sessions = engine.all::<ShareSession>()?;
        let mut contacts = engine.all::<Contact>()?;
        contacts.sort_by_cached_key(|contact| {
            (contact.status == ContactStatus::Revoked, fold(&contact.name), contact.created_at)
        });
        Ok(contacts.iter().map(|contact| summary(contact, &sessions)).collect())
    }

    /// Un contact.
    pub fn contact(&self, id: Id) -> Result<ContactSummary> {
        Ok(summary(&self.contact_record(id)?, &self.engine()?.all::<ShareSession>()?))
    }

    /// Lit un paquet de clés collé ou scanné, sans rien changer : de quoi montrer l'empreinte
    /// et dire s'il est déjà connu.
    pub fn read_bundle(&self, text: &str) -> Result<BundleInfo> {
        let bundle = PublicBundle::parse(text)?;
        let same = |bytes: &[u8]| {
            PublicBundle::from_bytes(bytes).is_ok_and(|known| known.identity_key() == bundle.identity_key())
        };
        let engine = self.engine()?;
        let contacts = engine.all::<Contact>()?;
        let identities = engine.all::<Identity>()?;
        let owns = |identity: &&Identity| {
            let mut keys = identity.public_keys.iter();
            keys.any(|key| key.algorithm == PublicKeyAlgorithm::BrocolisBundle && same(&key.bytes))
        };
        Ok(BundleInfo {
            fingerprint: bundle.fingerprint(),
            exchange_fingerprint: bundle.exchange_fingerprint(),
            contact: contacts.iter().find(|contact| same(&contact.bundle)).map(|contact| contact.id),
            identity: identities.iter().find(owns).map(|identity| identity.id),
        })
    }

    /// Ajoute un contact depuis son paquet de clés, non vérifié. Les conversations que cet
    /// expéditeur avait ouvertes quand il était inconnu lui sont rattachées.
    pub fn add_contact(&mut self, name: &str, bundle: &str, now: Millis) -> Result<Id> {
        let bundle = PublicBundle::parse(bundle)?;
        let engine = self.engine()?;
        let (contacts, sessions) = (engine.all::<Contact>()?, engine.all::<ShareSession>()?);
        let added = keyforge_share::add_contact(name, &bundle, &contacts, &sessions, now)?;
        self.change(now, |change| {
            change.tx.put(&added.contact)?;
            for session in &added.sessions {
                change.tx.put(session)?;
            }
            change.log(EventKind::ContactAdded, Some(added.contact.id), None)
        })?;
        Ok(added.contact.id)
    }

    /// Renomme un contact.
    pub fn rename_contact(&mut self, id: Id, name: &str, now: Millis) -> Result<()> {
        let contact = self.contact_record(id)?;
        if contact.name == name.trim() {
            return Ok(());
        }
        let renamed = Contact { name: name.trim().to_owned(), updated_at: now, ..contact };
        self.put_contact(&renamed, EventKind::ContactUpdated, now)
    }

    /// Marque un contact comme vérifié. `compared` est l'empreinte réellement comparée avec lui
    /// (casse, espaces et tirets indifférents) ; une autre est refusée
    /// ([`ErrorCode::FingerprintMismatch`]).
    pub fn verify_contact(&mut self, id: Id, compared: &str, now: Millis) -> Result<()> {
        let verified = keyforge_share::verify_contact(&self.contact_record(id)?, compared, now)?;
        self.put_contact(&verified, EventKind::ContactVerified, now)
    }

    /// Révoque un contact : plus rien ne lui est envoyé, ses messages sont refusés.
    pub fn revoke_contact(&mut self, id: Id, now: Millis) -> Result<()> {
        let contact = self.contact_record(id)?;
        if contact.status == ContactStatus::Revoked {
            return Ok(());
        }
        self.put_contact(&keyforge_share::revoke_contact(&contact, now), EventKind::ContactRevoked, now)
    }

    /// Lève une révocation. Le contact redevient non vérifié.
    pub fn reinstate_contact(&mut self, id: Id, now: Millis) -> Result<()> {
        let contact = self.contact_record(id)?;
        if contact.status != ContactStatus::Revoked {
            return Ok(());
        }
        self.put_contact(&keyforge_share::reinstate_contact(&contact, now), EventKind::ContactUpdated, now)
    }

    /// Remplace le paquet de clés d'un contact ; rend vrai si son **identité** a changé.
    ///
    /// Avec [`IdentityChange::Refuse`], une autre identité est refusée
    /// ([`ErrorCode::FingerprintMismatch`]) : nouvel appareil, ou usurpation. Avec
    /// [`IdentityChange::Accept`], après avoir averti, le contact redevient non vérifié et ses
    /// anciennes conversations sont effacées.
    pub fn update_contact_bundle(
        &mut self,
        id: Id,
        bundle: &str,
        change: IdentityChange,
        now: Millis,
    ) -> Result<bool> {
        let bundle = PublicBundle::parse(bundle)?;
        let engine = self.engine()?;
        let (contacts, sessions) = (engine.all::<Contact>()?, engine.all::<ShareSession>()?);
        let contact = self.contact_record(id)?;
        let updated = keyforge_share::update_bundle(&contact, &bundle, change, &contacts, &sessions, now)?;
        self.change(now, |change| {
            change.tx.put(&updated.contact)?;
            for session in &updated.removed_sessions {
                change.tx.remove::<ShareSession>(*session)?;
            }
            change.log(EventKind::ContactUpdated, Some(id), None)
        })?;
        Ok(updated.identity_changed)
    }

    /// Garde la clé publique de signature d'un contact (`[[KEYFORGE-PUB:v1:…]]`) : une signature faite par elle
    /// le nommera ([`crate::VerifiedSignature::contact`]). Elle remplace celle d'avant, et n'a rien à voir avec
    /// son paquet de clés : vérifier l'un ne vérifie pas l'autre.
    ///
    /// `compared` est l'empreinte réellement comparée avec lui ; une autre est refusée
    /// ([`ErrorCode::FingerprintMismatch`]). Une clé n'a qu'un titulaire : celle d'une identité de ce coffre, ou
    /// d'un autre contact, est refusée ([`ErrorCode::AlreadyExists`]). Un contact révoqué n'en reçoit pas
    /// ([`ErrorCode::NotUsable`]).
    pub fn set_contact_signing_key(
        &mut self,
        id: Id,
        public_key: &str,
        compared: &str,
        now: Millis,
    ) -> Result<()> {
        let contact = self.contact_record(id)?;
        let signer = signing::parse_public_key(public_key)?;
        if contact.status == ContactStatus::Revoked {
            return Err(ShareError::ContactRevoked(id).into());
        }
        if !keyforge_share::same_fingerprint(&signer.fingerprint, compared) {
            return Err(ShareError::FingerprintMismatch.into());
        }
        let engine = self.engine()?;
        let owns = |identity: &Identity| {
            identity.identity_type == IdentityType::Signing
                && identity.public_keys.iter().any(|key| key.bytes == signer.public_key)
        };
        if engine.all::<Identity>()?.iter().any(owns) {
            return Err(CoreError::new(
                ErrorCode::AlreadyExists,
                "cette clé est celle d'une de vos identités",
            ));
        }
        let key = Some(signer.public_key.to_vec());
        if engine.all::<Contact>()?.iter().any(|other| other.id != id && other.signing_key == key) {
            return Err(CoreError::new(
                ErrorCode::AlreadyExists,
                "cette clé est déjà celle d'un autre contact",
            ));
        }
        self.store_signing_key(contact, key, now)
    }

    /// Oublie la clé de signature d'un contact, quel que soit son état.
    pub fn remove_contact_signing_key(&mut self, id: Id, now: Millis) -> Result<()> {
        self.store_signing_key(self.contact_record(id)?, None, now)
    }

    fn store_signing_key(&mut self, contact: Contact, key: Option<Vec<u8>>, now: Millis) -> Result<()> {
        if contact.signing_key == key {
            return Ok(());
        }
        let updated = Contact { signing_key: key, updated_at: now, ..contact };
        self.put_contact(&updated, EventKind::ContactUpdated, now)
    }

    /// Le contact qui signe par cette clé. Une restauration peut en réunir deux : un contact révoqué l'emporte,
    /// pour ne pas rouvrir une porte fermée.
    pub(crate) fn contact_signing_with(&self, public_key: &[u8; 32]) -> Result<Option<ContactSummary>> {
        let engine = self.engine()?;
        let mut contacts = engine.all::<Contact>()?;
        contacts.retain(|contact| contact.signing_key.as_deref() == Some(public_key.as_slice()));
        let found = contacts.iter().find(|contact| contact.status == ContactStatus::Revoked);
        let sessions = engine.all::<ShareSession>()?;
        Ok(found.or_else(|| contacts.first()).map(|contact| summary(contact, &sessions)))
    }

    /// Supprime un contact et ses conversations. Pour ne plus rien recevoir de lui, le
    /// **révoquer** : une fois supprimé, il redevient un expéditeur inconnu.
    pub fn delete_contact(&mut self, id: Id, now: Millis) -> Result<()> {
        self.contact_record(id)?;
        let sessions = self.engine()?.all::<ShareSession>()?;
        self.change(now, |change| {
            for session in sessions.iter().filter(|session| session.contact == id) {
                change.tx.remove::<ShareSession>(session.id)?;
            }
            change.tx.remove::<Contact>(id)?;
            change.log(EventKind::ContactDeleted, Some(id), None)
        })
    }

    fn contact_record(&self, id: Id) -> Result<Contact> {
        self.engine()?.get::<Contact>(id)?.ok_or_else(CoreError::not_found)
    }

    fn put_contact(&mut self, contact: &Contact, kind: EventKind, now: Millis) -> Result<()> {
        self.change(now, |change| {
            change.tx.put(contact)?;
            change.log(kind, Some(contact.id), None)
        })
    }
}

/// Envois. `from` : une identité Brocolis en service ; `to` : un contact non révoqué.
///
/// [`Delivery::Standalone`] est obligatoire pour qui utilise KeyForge 1 ou le site : ils ne
/// lisent que des messages autonomes.
impl Session {
    /// Chiffre un texte.
    pub fn send_text(
        &mut self,
        from: Id,
        to: Id,
        text: &SecretString,
        delivery: Delivery,
        now: Millis,
    ) -> Result<SentMessage> {
        self.send(from, to, &Body::Text(text.clone()), None, delivery, now)
    }

    /// Chiffre une copie d'une entrée, sans ce qui n'a de sens que dans ce coffre. Un document
    /// passe par [`Session::send_document`]. L'accès au secret est inscrit au journal.
    pub fn send_item(
        &mut self,
        from: Id,
        to: Id,
        item: Id,
        delivery: Delivery,
        now: Millis,
    ) -> Result<SentMessage> {
        let body = Body::item(&self.item(item)?)?;
        self.send(from, to, &body, Some(item), delivery, now)
    }

    /// Chiffre le fichier d'un document dans `directory`, sous une clé neuve, et le message qui
    /// l'ouvre. En erreur, rien n'est laissé dans le dossier.
    pub fn send_document(
        &mut self,
        from: Id,
        to: Id,
        item: Id,
        directory: &Path,
        delivery: Delivery,
        now: Millis,
    ) -> Result<SentFile> {
        let Payload::Document(document) = self.item(item)?.payload else {
            return Err(CoreError::new(ErrorCode::Refused, "cette entrée n'est pas un document"));
        };
        let record = self.engine()?.get::<FileRecord>(document.file)?.ok_or_else(CoreError::not_found)?;
        let mut blob = BlobSource { reader: self.blobs().open(&record)?, chunk: None, read: 0, error: None };
        let sealed = seal_into(directory, &mut blob, &record.file_name, &record.mime);
        // Un document endommagé n'est pas une erreur du disque : dire la vraie cause.
        if let Some(error) = blob.error {
            return Err(error.into());
        }
        self.send_sealed(from, to, sealed?, Some(item), delivery, now)
    }

    /// Chiffre un fichier extérieur au coffre, comme [`Session::send_document`].
    #[allow(clippy::too_many_arguments)]
    pub fn send_file(
        &mut self,
        from: Id,
        to: Id,
        source: &Path,
        mime: &str,
        directory: &Path,
        delivery: Delivery,
        now: Millis,
    ) -> Result<SentFile> {
        let name = safe_file_name(&source.file_name().unwrap_or_default().to_string_lossy());
        let sealed = seal_into(directory, &mut File::open(source)?, &name, mime)?;
        self.send_sealed(from, to, sealed, None, delivery, now)
    }

    fn send_sealed(
        &mut self,
        from: Id,
        to: Id,
        (file, path): (SharedFile, PathBuf),
        item: Option<Id>,
        delivery: Delivery,
        now: Millis,
    ) -> Result<SentFile> {
        match self.send(from, to, &Body::File(file), item, delivery, now) {
            Ok(message) => Ok(SentFile { message, path }),
            Err(error) => {
                // Sans sa clé, partie avec le message, ce fichier n'est plus qu'un déchet.
                let _ = fs::remove_file(&path);
                Err(error)
            }
        }
    }

    fn send(
        &mut self,
        from: Id,
        to: Id,
        body: &Body,
        item: Option<Id>,
        delivery: Delivery,
        now: Millis,
    ) -> Result<SentMessage> {
        let identity = self.identity_record(from)?;
        if identity.identity_type != IdentityType::Brocolis {
            return Err(IdentityError::WrongType.into());
        }
        if !identity.is_usable(now) {
            return Err(IdentityError::NotUsable.into());
        }
        let key = self.identity_key(&identity)?;
        let contact = self.contact_record(to)?;
        let sessions = self.engine()?.all::<ShareSession>()?;
        let sent = keyforge_share::send(&key, &contact, &sessions, body, delivery, now)?;
        self.change(now, |change| {
            if let Some(session) = &sent.session {
                change.tx.put(session)?;
            }
            if let Some(item) = item {
                change.log(EventKind::SecretAccessed, Some(item), None)?;
            }
            change.log(EventKind::ShareSent, Some(to), None)
        })?;
        Ok(SentMessage {
            token: sent.token,
            recipient_unverified: sent.recipient_unverified,
            bundle_may_be_expired: sent.bundle_may_be_expired,
        })
    }
}

/// Réceptions.
impl Session {
    /// Ouvre les messages d'un texte collé, dans l'ordre : un résultat par message, un refus
    /// n'empêchant pas les suivants. S'il n'y en a aucun : [`ErrorCode::Invalid`], ou
    /// [`ErrorCode::Unsupported`] et [`ErrorCode::NewerVersion`] pour un message d'un format Brocolis plus
    /// ancien ou plus récent que la v4.
    ///
    /// Quand cette méthode rend un contenu, il est déjà marqué comme lu : le rouvrir sera
    /// refusé ([`ErrorCode::Replay`]). Une identité remplacée lit encore, une identité révoquée
    /// non. Un expéditeur inconnu ([`Trust::Unknown`]) ou non vérifié est à signaler.
    ///
    /// Le contenu attend aussi dans la base, écrit par la même transaction. Une fois rangé, ou refusé par
    /// l'utilisateur : [`Session::settle_message`]. Quand [`WAITING_MAX`] messages attendent, le suivant
    /// est refusé sans être ouvert ([`ErrorCode::Refused`]).
    pub fn receive(&mut self, text: &str, now: Millis) -> Result<Vec<Result<ReceivedMessage>>> {
        let messages = keyforge_share::find_messages(text);
        if messages.is_empty() {
            return Err(keyforge_share::no_message(text).into());
        }
        if messages.len() > MAX_MESSAGES {
            return Err(CoreError::new(ErrorCode::TooLarge, "trop de messages d'un coup"));
        }
        Ok(messages.into_iter().map(|message| self.receive_one(message, now)).collect())
    }

    fn receive_one(&mut self, message: &str, now: Millis) -> Result<ReceivedMessage> {
        // Tout est relu à chaque message : le précédent a changé la clé et sa conversation.
        let engine = self.engine()?;
        if engine.ids::<Message>().len() >= WAITING_MAX {
            let message =
                "trop de messages reçus attendent : ranger ou effacer les anciens, puis rouvrir celui-ci";
            return Err(CoreError::new(ErrorCode::Refused, message));
        }
        let reads = |identity: &Identity| {
            identity.identity_type == IdentityType::Brocolis
                && !matches!(identity.status, IdentityStatus::Revoked { .. })
        };
        let readers: Vec<Id> =
            engine.all::<Identity>()?.iter().filter(|i| reads(i)).map(|identity| identity.id).collect();
        let mut keys = engine.all::<KeyMaterial>()?;
        keys.retain(|key| readers.contains(&key.identity));
        let (sessions, contacts) = (engine.all::<ShareSession>()?, engine.all::<Contact>()?);

        let received = match keyforge_share::receive(message, &keys, &sessions, &contacts, now) {
            Ok(received) => received,
            Err(error) => {
                let subject = if let ShareError::ContactRevoked(id) = error { Some(id) } else { None };
                // Le refus est ce que l'appelant doit savoir ; sa trace est faite au mieux.
                let _ = self.change(now, |change| change.log(EventKind::ShareRejected, subject, None));
                return Err(error.into());
            }
        };
        let subject = match received.sender.trust {
            Trust::Verified(id) | Trust::Unverified(id) => Some(id),
            Trust::Unknown | Trust::Myself => None,
        };
        // Une horloge en retard ne vieillit pas d'avance ce qu'elle date : le journal sait quand on est.
        let latest = self.journal().iter().map(|event| event.at).max().map_or(now, |at| at.max(now));
        let waiting = Message {
            id: Id::random(),
            identity: received.identity,
            sender: received.sender.identity_key.to_vec(),
            content: received.text,
            received_at: now,
            expires_at: latest.plus_days(WAITING_DAYS),
        };
        self.change(now, |change| {
            if let Some(key) = &received.key {
                change.tx.put(key)?;
            }
            if let Some(session) = &received.session {
                change.tx.put(session)?;
            }
            change.tx.put(&waiting)?;
            change.log(EventKind::ShareReceived, subject, None)
        })?;
        let (body, sender, identity) = (received.body, received.sender, received.identity);
        Ok(ReceivedMessage { body, sender, identity, waiting: waiting.id })
    }

    /// Les messages reçus qui attendent d'être rangés, du plus récent au plus ancien, sans secret. Ils
    /// attendent [`WAITING_DAYS`] jours ; une ouverture de la semaine suivante les efface et l'inscrit au
    /// journal ([`EventKind::MessageExpired`]). Ils n'entrent ni dans une sauvegarde, ni dans la synchronisation.
    pub fn waiting_messages(&self) -> Result<Vec<WaitingMessage>> {
        let engine = self.engine()?;
        let mut messages = engine.all::<Message>()?;
        messages.sort_by_key(|message| core::cmp::Reverse(message.received_at));
        let known = Known::load(self)?;
        messages
            .into_iter()
            .map(|message| {
                let ReceivedMessage { body, sender, identity, waiting } = known.open(&message)?;
                let content = match body {
                    Body::Text(_) => WaitingContent::Text,
                    Body::Item(item) => WaitingContent::Item { kind: item.payload.kind(), title: item.title },
                    Body::File(file) => WaitingContent::File {
                        blob_name: file.blob_name(),
                        file_name: file.file_name,
                        mime: file.mime,
                        size: file.size,
                    },
                };
                let (received_at, expires_at) = (message.received_at, message.expires_at);
                Ok(WaitingMessage { id: waiting, received_at, expires_at, identity, sender, content })
            })
            .collect()
    }

    /// Un message qui attend, **secret compris**, tel que [`Session::receive`] l'a rendu.
    pub fn waiting_message(&self, id: Id) -> Result<ReceivedMessage> {
        let message = self.engine()?.get::<Message>(id)?.ok_or_else(CoreError::not_found)?;
        Known::load(self)?.open(&message)
    }

    /// Efface un message qui attendait : l'utilisateur l'a rangé, ou n'en veut pas. À appeler **après**
    /// l'avoir rangé : entre les deux, il est deux fois dans la base, jamais zéro.
    pub fn settle_message(&mut self, id: Id, now: Millis) -> Result<()> {
        self.engine()?.get::<Message>(id)?.ok_or_else(CoreError::not_found)?;
        self.change(now, |change| {
            change.tx.remove::<Message>(id)?;
            change.log(EventKind::MessageSettled, None, None)
        })
    }

    /// Range une entrée reçue dans un coffre ; rend son identifiant. Son contenu est gardé tel
    /// que reçu, même un code de validation que KeyForge ne sait pas lire.
    pub fn accept_item(&mut self, shared: &SharedItem, vault: Id, now: Millis) -> Result<Id> {
        self.store_shared(shared, vault, false, now)
    }

    /// [`Session::accept_item`], directement dans les archives : l'entrée n'est à aucun instant proposée par
    /// le remplissage automatique, avant que l'utilisateur ne l'ait regardée.
    pub fn accept_item_archived(&mut self, shared: &SharedItem, vault: Id, now: Millis) -> Result<Id> {
        self.store_shared(shared, vault, true, now)
    }

    fn store_shared(&mut self, shared: &SharedItem, vault: Id, archived: bool, now: Millis) -> Result<Id> {
        let item = Item { archived, ..shared.clone().into_item(vault, now)? };
        self.change(now, |change| {
            change.tx.put(&item)?;
            change.log(EventKind::ItemCreated, Some(item.id), None)
        })?;
        Ok(item.id)
    }

    /// Déchiffre un fichier reçu et en fait un document du coffre ; rend l'identifiant de
    /// l'entrée. `blob` est le fichier chiffré joint au message. Le clair n'est jamais écrit sur
    /// le disque. S'il ne correspond pas au message, rien n'est gardé
    /// ([`ErrorCode::Damaged`]).
    pub fn accept_file(&mut self, file: &SharedFile, blob: &Path, vault: Id, now: Millis) -> Result<Id> {
        self.engine()?.vault(vault).ok_or_else(CoreError::not_found)?;
        let store = self.blobs().clone();
        // L'identifiant est neuf : celui du message est choisi par l'expéditeur.
        let new = NewFile::new(vault, &file.file_name, &file.mime, now);
        let mut sink = BlobSink { writer: store.create(new)?, error: None };
        let opened = keyforge_share::open_file(file, File::open(blob)?, &mut sink);
        if let Some(error) = sink.error {
            return Err(error.into());
        }
        opened?;
        let record = sink.writer.finish()?;
        let document = Document {
            file: record.id,
            file_name: record.file_name.clone(),
            mime: record.mime.clone(),
            size: record.size,
        };
        let item = Item::new(vault, record.file_name.clone(), Payload::Document(document), now);
        let id = item.id;
        let saved = self.change(now, |change| {
            change.tx.put(&record)?;
            change.save_item(item)
        });
        if saved.is_err() {
            let _ = self.sweep();
        }
        saved.map(|_| id)
    }

    /// Déchiffre un fichier reçu dans `destination`, **en clair**, sans le mettre au coffre. Le
    /// fichier n'y apparaît qu'entier et vérifié.
    pub fn export_received_file(&self, file: &SharedFile, blob: &Path, destination: &Path) -> Result<()> {
        self.check_destination(destination)?;
        write_atomically(destination, |output| {
            Ok::<_, CoreError>(keyforge_share::open_file(file, File::open(blob)?, output)?)
        })
    }
}

/// Conversations.
impl Session {
    /// Les conversations en cours, de la plus récente à la plus ancienne.
    pub fn share_sessions(&self) -> Result<Vec<ShareSessionSummary>> {
        let engine = self.engine()?;
        let contacts = engine.ids::<Contact>();
        let mut sessions = engine.all::<ShareSession>()?;
        sessions.sort_by_key(|session| core::cmp::Reverse(session.last_used_at));
        let summary = |session: ShareSession| ShareSessionSummary {
            id: session.id,
            contact: Some(session.contact).filter(|contact| contacts.contains(contact)),
            identity: session.identity,
            last_used_at: session.last_used_at,
        };
        Ok(sessions.into_iter().map(summary).collect())
    }

    /// Met fin à une conversation : ses clés sont effacées, ses messages en route deviennent
    /// illisibles, et le prochain envoi en ouvre une neuve.
    pub fn end_share_session(&mut self, id: Id, now: Millis) -> Result<()> {
        let session = self.engine()?.get::<ShareSession>(id)?.ok_or_else(CoreError::not_found)?;
        let contact = self.engine()?.get::<Contact>(session.contact)?.map(|contact| contact.id);
        self.change(now, |change| {
            change.tx.remove::<ShareSession>(id)?;
            change.log(EventKind::ContactUpdated, contact, None)
        })
    }
}

/// Ce qu'il faut savoir pour dire d'où vient un message gardé.
struct Known {
    contacts: Vec<Contact>,
    identities: Vec<Identity>,
}

impl Known {
    fn load(session: &Session) -> Result<Self> {
        let engine = session.engine()?;
        Ok(Known { contacts: engine.all()?, identities: engine.all()? })
    }

    fn open(&self, message: &Message) -> Result<ReceivedMessage> {
        let key: [u8; 32] = message.sender.as_slice().try_into().map_err(|_| ShareError::State)?;
        let mut sender = keyforge_share::recognize(key, &self.contacts);
        let own = self.identities.iter().filter(|identity| identity.id == message.identity);
        if own.flat_map(|identity| &identity.public_keys).any(|known| {
            known.algorithm == PublicKeyAlgorithm::BrocolisBundle
                && PublicBundle::from_bytes(&known.bytes).is_ok_and(|bundle| bundle.identity_key() == key)
        }) {
            sender.trust = Trust::Myself;
        }
        let body = Body::decode(message.content.clone())?;
        Ok(ReceivedMessage { body, sender, identity: message.identity, waiting: message.id })
    }
}

impl Change<'_, '_> {
    /// Efface les messages qui attendent d'être rangés depuis trop longtemps, et le dit au journal.
    ///
    /// L'échéance devait déjà être passée à une ouverture d'il y a [`CONFIRMED_DAYS`] jours : l'app se
    /// rouvre plusieurs fois par jour, et une horloge en avance une heure n'emporte rien.
    pub(crate) fn expire_messages(&mut self) -> Result<()> {
        let Some(confirmed) = self.last_opening_before(CONFIRMED_DAYS) else { return Ok(()) };
        let mut expired = self.tx.all::<Message>()?;
        expired.retain(|message| message.expires_at <= confirmed);
        for message in &expired {
            self.tx.remove::<Message>(message.id)?;
        }
        if expired.is_empty() {
            return Ok(());
        }
        self.log(EventKind::MessageExpired, None, Some(expired.len() as u64))
    }
}

fn summary(contact: &Contact, sessions: &[ShareSession]) -> ContactSummary {
    let own = sessions.iter().filter(|session| session.contact == contact.id);
    ContactSummary {
        id: contact.id,
        name: contact.name.clone(),
        fingerprint: contact.fingerprint.clone(),
        status: contact.status,
        verified_at: contact.verified_at,
        bundle_at: contact.bundle_date(),
        last_message_at: own.map(|session| session.last_used_at).max(),
        created_at: contact.created_at,
        updated_at: contact.updated_at,
        exchange_fingerprint: PublicBundle::from_bytes(&contact.bundle)
            .ok()
            .map(|bundle| bundle.exchange_fingerprint()),
        signing_fingerprint: contact
            .signing_key
            .as_ref()
            .and_then(|key| Signer::from_bytes(key).ok())
            .map(|signer| signer.fingerprint),
    }
}

/// Chiffre `reader` dans `directory`, sous un nom qui ne dit rien.
fn seal_into(
    directory: &Path,
    reader: &mut impl Read,
    name: &str,
    mime: &str,
) -> Result<(SharedFile, PathBuf)> {
    // Un nom trop long pour un message n'empêche pas l'envoi.
    let end = name.char_indices().map(|(at, c)| at + c.len_utf8()).take_while(|end| *end <= Limits::NAME);
    let name = name.get(..end.last().unwrap_or_default()).unwrap_or_default();
    let draft = directory.join(format!("{}.kfb", Id::random()));
    let file = write_atomically(&draft, |output| {
        Ok::<_, CoreError>(keyforge_share::seal_file(reader, output, name, mime)?)
    })?;
    // Le nom définitif reprend l'identifiant du fichier, connu seulement une fois chiffré.
    let path = directory.join(file.blob_name());
    if let Err(error) = fs::rename(&draft, &path) {
        let _ = fs::remove_file(&draft);
        return Err(error.into());
    }
    Ok((file, path))
}

/// Un fichier du coffre, lu comme un flux ordinaire. `error` garde la vraie cause d'un échec,
/// que [`io::Error`] ne sait pas dire.
struct BlobSource {
    reader: BlobReader,
    chunk: Option<Zeroizing<Vec<u8>>>,
    read: usize,
    error: Option<FilesError>,
}

impl Read for BlobSource {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let left = self.chunk.as_deref().and_then(|chunk| chunk.get(self.read..)).unwrap_or_default();
            if !left.is_empty() {
                let count = left.len().min(buffer.len());
                for (to, from) in buffer.iter_mut().zip(left) {
                    *to = *from;
                }
                self.read = self.read.saturating_add(count);
                return Ok(count);
            }
            match self.reader.next_chunk() {
                Ok(None) => return Ok(0),
                Ok(chunk) => (self.chunk, self.read) = (chunk, 0),
                Err(error) => {
                    self.error = Some(error);
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
        }
    }
}

/// Le pendant de [`BlobSource`], pour écrire dans le coffre.
struct BlobSink<'a> {
    writer: BlobWriter<'a>,
    error: Option<FilesError>,
}

impl Write for BlobSink<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self.writer.write(data) {
            Ok(()) => Ok(data.len()),
            Err(error) => {
                self.error = Some(error);
                Err(io::ErrorKind::Other.into())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
