//! Les contacts, et ce qu'on s'envoie.

use crate::error::{Failure, Result};
use crate::items::{CustomField, ItemKind, Payload};
use crate::session::KeyForgeSession;
use crate::types::{FilePath, Id, Millis, SecretBytes, SecretString};

pub(crate) use keyforge_core::domain::ContactStatus;
pub(crate) use keyforge_core::{
    BundleInfo, ContactSummary, IdentityChange, SentFile, SentMessage, ShareSessionSummary, SharedFile,
    SharedItem,
};

pub(crate) type MessageDelivery = keyforge_core::Delivery;
pub(crate) type SenderTrust = keyforge_core::Trust;

/// L'état d'un contact.
#[uniffi::remote(Enum)]
pub enum ContactStatus {
    /// Empreinte jamais comparée.
    Unverified,
    /// Empreinte comparée par un autre canal.
    Verified,
    /// Révoqué : on ne lui envoie plus rien, on refuse ses messages.
    Revoked,
}

/// Un contact.
#[uniffi::remote(Record)]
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
    /// L'empreinte de sa seule clé d'échange : celle de l'expéditeur de ses messages. `nil` si son paquet
    /// est illisible.
    #[uniffi(default)]
    pub exchange_fingerprint: Option<String>,
    /// L'empreinte de sa clé de signature, si on l'a gardée (`setContactSigningKey`).
    #[uniffi(default)]
    pub signing_fingerprint: Option<String>,
}

/// Un paquet de clés lu, sans rien changer.
#[uniffi::remote(Record)]
pub struct BundleInfo {
    /// L'empreinte de l'identité, à comparer de vive voix.
    pub fingerprint: String,
    /// L'empreinte de la seule clé d'échange : ce qu'un message révèle d'un expéditeur inconnu.
    pub exchange_fingerprint: String,
    /// Le contact qui a déjà cette clé d'échange.
    pub contact: Option<Id>,
    /// L'identité de ce coffre qui a cette clé : c'est son propre paquet.
    pub identity: Option<Id>,
}

/// Que faire si le nouveau paquet d'un contact porte une autre identité.
#[uniffi::remote(Enum)]
pub enum IdentityChange {
    /// Refuser (`fingerprintMismatch`) : la réponse par défaut.
    Refuse,
    /// L'utilisateur, averti, accepte. Le contact redevient non vérifié.
    Accept,
}

/// Une conversation en cours.
#[uniffi::remote(Record)]
pub struct ShareSessionSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le contact ; `nil` pour un expéditeur inconnu.
    pub contact: Option<Id>,
    /// L'identité utilisée de ce côté.
    pub identity: Id,
    /// Le dernier message.
    pub last_used_at: Millis,
}

/// Comment envoyer.
#[uniffi::remote(Enum)]
pub enum MessageDelivery {
    /// Reprend la conversation, ou en ouvre une. Pour KeyForge 2 et les apps Brocolis.
    Conversation,
    /// Un message autonome : le seul que KeyForge 1 et le site ouvrent, et la façon de recommencer
    /// quand le correspondant a perdu la conversation.
    Standalone,
}

/// Un message prêt à envoyer.
#[uniffi::remote(Record)]
pub struct SentMessage {
    /// Le message (`[[BROCOLIS:v4:…]]`).
    pub token: String,
    /// Vrai si l'empreinte du destinataire n'a jamais été comparée : à dire.
    pub recipient_unverified: bool,
    /// Vrai si le paquet du destinataire est ancien : il pourrait ne pas savoir lire.
    pub bundle_may_be_expired: bool,
}

/// Un fichier prêt à envoyer : les deux doivent partir.
#[uniffi::remote(Record)]
pub struct SentFile {
    /// Le message : la clé et la description du fichier.
    pub message: SentMessage,
    /// Le fichier chiffré. Son nom ne dit rien du contenu.
    pub path: FilePath,
}

/// Une entrée reçue.
#[uniffi::remote(Record)]
pub struct SharedItem {
    /// Le titre.
    pub title: String,
    /// Le contenu.
    pub payload: Payload,
    /// Les notes.
    pub notes: SecretString,
    /// Les champs libres.
    pub fields: Vec<CustomField>,
}

/// Un fichier reçu : sa clé et sa description. Le fichier chiffré voyage à part.
#[uniffi::remote(Record)]
pub struct SharedFile {
    /// L'identifiant du fichier chiffré, choisi par l'expéditeur.
    pub blob: Id,
    /// Sa clé, propre à cet envoi.
    pub key: SecretBytes,
    /// Le nom d'origine.
    pub file_name: String,
    /// Le type MIME.
    pub mime: String,
    /// La taille en clair, en octets.
    pub size: u64,
    /// L'empreinte SHA-256 du clair, en hexadécimal.
    pub sha256: String,
}

/// Ce que contient un message.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ReceivedContent {
    /// Un texte.
    Text(SecretString),
    /// Une entrée, à ranger avec `acceptItem`.
    Item(SharedItem),
    /// Un fichier, à ranger avec `acceptFile`.
    File(SharedFile),
}

/// Ce que l'on sait d'un expéditeur.
#[uniffi::remote(Enum)]
pub enum SenderTrust {
    /// Un contact dont l'empreinte a été comparée.
    Verified(Id),
    /// Un contact dont l'empreinte n'a jamais été comparée : à signaler.
    Unverified(Id),
    /// Personne de connu : à signaler, avec son empreinte.
    Unknown,
    /// Cette identité elle-même.
    Myself,
}

/// L'expéditeur d'un message.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MessageSender {
    /// L'empreinte de sa clé d'échange, celle que `readBundle` donne aussi.
    pub exchange_fingerprint: String,
    /// Ce que l'on sait de lui.
    pub trust: SenderTrust,
}

/// Un message ouvert. Il est déjà marqué comme lu ; son contenu attend dans le coffre jusqu'à
/// `settleMessage`, à appeler une fois qu'il est rangé, ou refusé.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ReceivedMessage {
    /// Ce qu'il contient.
    pub content: ReceivedContent,
    /// Qui l'a écrit.
    pub sender: MessageSender,
    /// L'identité à qui il était destiné.
    pub identity: Id,
    /// L'identifiant sous lequel il attend. Toujours présent dans ce que rend le cœur.
    #[uniffi(default = None)]
    pub waiting: Option<Id>,
}

/// Ce qu'une liste montre d'un message en attente. Sans secret.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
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

/// Un message reçu qui attend d'être rangé. Sans secret.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WaitingMessage {
    /// L'identifiant.
    pub id: Id,
    /// Quand il a été ouvert.
    pub received_at: Millis,
    /// Jusqu'à quand il attend : à annoncer. Il s'efface dans la semaine qui suit, et le journal le dit.
    pub expires_at: Millis,
    /// L'identité à qui il était destiné.
    pub identity: Id,
    /// Qui l'a écrit, d'après les contacts d'aujourd'hui. Un contact révoqué depuis est `unverified` :
    /// voir son `status`.
    pub sender: MessageSender,
    /// Ce qu'il contient.
    pub content: WaitingContent,
}

impl From<keyforge_core::WaitingMessage> for WaitingMessage {
    fn from(message: keyforge_core::WaitingMessage) -> Self {
        use keyforge_core::WaitingContent as Content;
        let content = match message.content {
            Content::Text => WaitingContent::Text,
            Content::Item { title, kind } => WaitingContent::Item { title, kind },
            Content::File { file_name, mime, size, blob_name } => {
                WaitingContent::File { file_name, mime, size, blob_name }
            }
        };
        WaitingMessage {
            id: message.id,
            received_at: message.received_at,
            expires_at: message.expires_at,
            identity: message.identity,
            sender: message.sender.into(),
            content,
        }
    }
}

/// Le sort d'un des messages collés.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ReceivedResult {
    /// Ouvert.
    Opened(Box<ReceivedMessage>),
    /// Refusé, sans rien changer.
    Refused(Failure),
}

impl From<keyforge_core::ReceivedMessage> for ReceivedMessage {
    fn from(message: keyforge_core::ReceivedMessage) -> Self {
        let content = match message.body {
            keyforge_core::Body::Text(text) => ReceivedContent::Text(text),
            keyforge_core::Body::Item(item) => ReceivedContent::Item(*item),
            keyforge_core::Body::File(file) => ReceivedContent::File(file),
        };
        ReceivedMessage {
            content,
            sender: message.sender.into(),
            identity: message.identity,
            waiting: Some(message.waiting),
        }
    }
}

impl From<keyforge_core::Sender> for MessageSender {
    fn from(sender: keyforge_core::Sender) -> Self {
        MessageSender { exchange_fingerprint: sender.exchange_fingerprint, trust: sender.trust }
    }
}

/// Les contacts.
#[uniffi::export]
impl KeyForgeSession {
    /// Les contacts, par nom ; les révoqués à la fin.
    pub fn contacts(&self) -> Result<Vec<ContactSummary>> {
        self.call(|session, _| session.contacts())
    }

    /// Un contact.
    pub fn contact(&self, id: Id) -> Result<ContactSummary> {
        self.call(|session, _| session.contact(id))
    }

    /// Lit un paquet de clés collé ou scanné, sans rien changer.
    pub fn read_bundle(&self, text: String) -> Result<BundleInfo> {
        self.call(|session, _| session.read_bundle(&text))
    }

    /// Ajoute un contact depuis son paquet de clés, non vérifié ; rend son identifiant.
    pub fn add_contact(&self, name: String, bundle: String) -> Result<Id> {
        self.call(|session, now| session.add_contact(&name, &bundle, now))
    }

    /// Renomme un contact.
    pub fn rename_contact(&self, id: Id, name: String) -> Result<()> {
        self.call(|session, now| session.rename_contact(id, &name, now))
    }

    /// Marque un contact comme vérifié. `compared_fingerprint` est l'empreinte réellement comparée
    /// avec lui ; une autre est refusée (`fingerprintMismatch`).
    pub fn verify_contact(&self, id: Id, compared_fingerprint: String) -> Result<()> {
        self.call(|session, now| session.verify_contact(id, &compared_fingerprint, now))
    }

    /// Révoque un contact : plus rien ne lui est envoyé, ses messages sont refusés.
    pub fn revoke_contact(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.revoke_contact(id, now))
    }

    /// Lève une révocation. Le contact redevient non vérifié.
    pub fn reinstate_contact(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.reinstate_contact(id, now))
    }

    /// Remplace le paquet de clés d'un contact ; rend vrai si son **identité** a changé.
    pub fn update_contact_bundle(&self, id: Id, bundle: String, change: IdentityChange) -> Result<bool> {
        self.call(|session, now| session.update_contact_bundle(id, &bundle, change, now))
    }

    /// Garde la clé publique de signature d'un contact (`[[KEYFORGE-PUB:v1:…]]`, ou
    /// `VerifiedSignature.publicKey`) : une signature faite par elle le nommera. Elle remplace celle d'avant.
    /// `compared_fingerprint` est l'empreinte réellement comparée avec lui.
    ///
    /// `fingerprintMismatch` : une autre empreinte ; `alreadyExists` : c'est la clé d'une de vos identités, ou
    /// d'un autre contact ; `notUsable` : contact révoqué ; `damaged` : ce n'est pas une clé.
    pub fn set_contact_signing_key(
        &self,
        id: Id,
        public_key: String,
        compared_fingerprint: String,
    ) -> Result<()> {
        self.call(|session, now| session.set_contact_signing_key(id, &public_key, &compared_fingerprint, now))
    }

    /// Oublie la clé de signature d'un contact.
    pub fn remove_contact_signing_key(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.remove_contact_signing_key(id, now))
    }

    /// Supprime un contact et ses conversations. Pour ne plus rien recevoir de lui, le révoquer.
    pub fn delete_contact(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.delete_contact(id, now))
    }
}

/// Les envois. `from` est une identité Brocolis, `to` un contact.
#[uniffi::export]
impl KeyForgeSession {
    /// Chiffre un texte.
    pub fn send_text(
        &self,
        from: Id,
        to: Id,
        text: SecretString,
        delivery: MessageDelivery,
    ) -> Result<SentMessage> {
        self.call(|session, now| session.send_text(from, to, &text, delivery, now))
    }

    /// Chiffre une copie d'une entrée.
    pub fn send_item(&self, from: Id, to: Id, item: Id, delivery: MessageDelivery) -> Result<SentMessage> {
        self.call(|session, now| session.send_item(from, to, item, delivery, now))
    }

    /// Chiffre le fichier d'un document dans `directory`, et le message qui l'ouvre.
    pub fn send_document(
        &self,
        from: Id,
        to: Id,
        item: Id,
        directory: FilePath,
        delivery: MessageDelivery,
    ) -> Result<SentFile> {
        self.call(|session, now| session.send_document(from, to, item, &directory, delivery, now))
    }

    /// Chiffre un fichier extérieur au coffre dans `directory`, et le message qui l'ouvre.
    pub fn send_file(
        &self,
        from: Id,
        to: Id,
        file: FilePath,
        mime: String,
        directory: FilePath,
        delivery: MessageDelivery,
    ) -> Result<SentFile> {
        self.call(|session, now| session.send_file(from, to, &file, &mime, &directory, delivery, now))
    }
}

/// Les réceptions et les conversations.
#[uniffi::export]
impl KeyForgeSession {
    /// Ouvre les messages d'un texte collé, dans l'ordre. Un message ouvert ne se rouvre pas : son contenu
    /// attend dans le coffre jusqu'à `settleMessage`. Quand 200 messages attendent, le suivant est refusé
    /// (`refused`) **sans être ouvert**, donc sans être perdu. Aucun message : `invalid`, ou `unsupported` et
    /// `newerVersion` pour un message d'un format Brocolis plus ancien ou plus récent que la v4.
    pub fn receive(&self, text: String) -> Result<Vec<ReceivedResult>> {
        self.call(|session, now| {
            let results = session.receive(&text, now)?.into_iter();
            Ok(results
                .map(|result| match result {
                    Ok(message) => ReceivedResult::Opened(Box::new(message.into())),
                    Err(error) => ReceivedResult::Refused(error.into()),
                })
                .collect())
        })
    }

    /// Les messages reçus qui attendent d'être rangés, du plus récent au plus ancien : ceux d'une app
    /// fermée trop tôt y sont. Chacun attend au moins 90 jours. Ils n'entrent ni dans une sauvegarde, ni dans
    /// iCloud.
    pub fn waiting_messages(&self) -> Result<Vec<WaitingMessage>> {
        self.call(|session, _| Ok(session.waiting_messages()?.into_iter().map(Into::into).collect()))
    }

    /// Un message qui attend, **secret compris**, tel que `receive` l'a rendu.
    pub fn waiting_message(&self, id: Id) -> Result<ReceivedMessage> {
        self.call(|session, _| Ok(session.waiting_message(id)?.into()))
    }

    /// Efface un message en attente : il est rangé, ou refusé. À appeler **après** l'avoir rangé.
    pub fn settle_message(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.settle_message(id, now))
    }

    /// Range une entrée reçue dans un coffre ; rend son identifiant. `archived` : directement dans les
    /// archives, donc jamais proposée par le remplissage automatique tant que l'utilisateur ne l'en sort pas.
    #[uniffi::method(default(archived = false))]
    pub fn accept_item(&self, item: SharedItem, vault: Id, archived: bool) -> Result<Id> {
        self.call(|session, now| {
            if archived {
                session.accept_item_archived(&item, vault, now)
            } else {
                session.accept_item(&item, vault, now)
            }
        })
    }

    /// Fait d'un fichier reçu un document du coffre. `blob` est le fichier chiffré joint au message.
    pub fn accept_file(&self, file: SharedFile, blob: FilePath, vault: Id) -> Result<Id> {
        self.call(|session, now| session.accept_file(&file, &blob, vault, now))
    }

    /// Déchiffre un fichier reçu dans `destination`, **en clair**, sans le mettre au coffre.
    pub fn export_received_file(
        &self,
        file: SharedFile,
        blob: FilePath,
        destination: FilePath,
    ) -> Result<()> {
        self.call(|session, _| session.export_received_file(&file, &blob, &destination))
    }

    /// Les conversations en cours, de la plus récente à la plus ancienne.
    pub fn share_sessions(&self) -> Result<Vec<ShareSessionSummary>> {
        self.call(|session, _| session.share_sessions())
    }

    /// Met fin à une conversation : ses messages en route deviennent illisibles.
    pub fn end_share_session(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.end_share_session(id, now))
    }
}
