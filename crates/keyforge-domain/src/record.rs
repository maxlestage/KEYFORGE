use crate::item::{required, text};
use crate::{DomainError, Id, Item, Limits, Millis, Result, SecretBytes, SecretString};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Ce qu'un enregistrement de la base contient. La valeur numérique est écrite dans la
/// base (chiffrée) : ne jamais la réutiliser pour autre chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum RecordKind {
    /// Un coffre.
    Vault = 1,
    /// Une entrée.
    Item = 2,
    /// Une version passée d'une entrée.
    Revision = 3,
    /// Une identité (sa partie publique).
    Identity = 4,
    /// Une clé privée d'identité.
    KeyMaterial = 5,
    /// Un contact.
    Contact = 6,
    /// Une session de partage.
    ShareSession = 7,
    /// Un événement du journal.
    Event = 8,
    /// Une sauvegarde faite.
    Backup = 9,
    /// Un fichier chiffré.
    File = 10,
    /// Un projet de développement.
    Project = 11,
    /// Les réglages.
    Settings = 12,
    /// Un morceau de l'état de la synchronisation.
    Sync = 13,
    /// Un message reçu, pas encore rangé.
    Message = 14,
}

impl RecordKind {
    /// Relit la valeur écrite dans la base.
    pub fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            1 => RecordKind::Vault,
            2 => RecordKind::Item,
            3 => RecordKind::Revision,
            4 => RecordKind::Identity,
            5 => RecordKind::KeyMaterial,
            6 => RecordKind::Contact,
            7 => RecordKind::ShareSession,
            8 => RecordKind::Event,
            9 => RecordKind::Backup,
            10 => RecordKind::File,
            11 => RecordKind::Project,
            12 => RecordKind::Settings,
            13 => RecordKind::Sync,
            14 => RecordKind::Message,
            _ => return None,
        })
    }
}

/// Le compartiment qui protège un enregistrement : chacun a sa propre clé de données.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Compartment {
    /// Les données communes (liste des coffres, contacts, journal, projets, fichiers).
    System,
    /// Le contenu d'un coffre.
    Vault(Id),
    /// Les clés privées et les sessions, sous une clé maîtresse distincte.
    Identity,
}

/// Un enregistrement de la base.
pub trait Record: Serialize + DeserializeOwned + Clone {
    /// Ce qu'il contient.
    const KIND: RecordKind;
    /// Son identifiant.
    fn id(&self) -> Id;
    /// Le compartiment qui le protège.
    fn compartment(&self) -> Compartment;
    /// Vérifie les règles métier.
    fn validate(&self) -> Result<()>;
}

macro_rules! record {
    ($type:ty, $kind:ident, |$this:ident| $compartment:expr) => {
        impl Record for $type {
            const KIND: RecordKind = RecordKind::$kind;
            fn id(&self) -> Id {
                self.id
            }
            fn compartment(&self) -> Compartment {
                let $this = self;
                $compartment
            }
            fn validate(&self) -> Result<()> {
                <$type>::validate(self)
            }
        }
    };
}

/// Un coffre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    /// L'identifiant.
    pub id: Id,
    /// Le nom.
    pub name: String,
    /// Un symbole SF pour l'interface.
    #[serde(default)]
    pub icon: String,
    /// Une couleur de la palette de l'interface.
    #[serde(default)]
    pub color: String,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
}

impl Vault {
    /// Un coffre neuf.
    pub fn new(name: impl Into<String>, now: Millis) -> Self {
        Vault {
            id: Id::random(),
            name: name.into(),
            icon: String::new(),
            color: String::new(),
            created_at: now,
            updated_at: now,
        }
    }

    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        required(&self.name, Limits::NAME, "nom du coffre")?;
        text(&self.icon, Limits::NAME, "icône")?;
        text(&self.color, Limits::NAME, "couleur")
    }
}

/// Une version passée d'une entrée.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    /// L'identifiant de la version.
    pub id: Id,
    /// L'entrée telle qu'elle était.
    pub item: Item,
    /// Quand elle a été remplacée.
    pub replaced_at: Millis,
}

impl Revision {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        self.item.validate()
    }
}

/// À quoi sert une identité.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityType {
    /// Un appareil Brocolis (X25519, Ed25519, ML-KEM-768) : échanger des secrets.
    Brocolis,
    /// Une clé SSH.
    Ssh,
    /// Une clé de signature Ed25519.
    Signing,
    /// Un certificat et sa clé.
    Certificate,
}

/// L'état d'une identité.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum IdentityStatus {
    /// En service.
    #[default]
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
        /// Pourquoi (texte libre, sans secret).
        reason: String,
    },
}

/// Un algorithme de clé publique.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// Une clé publique.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicKey {
    /// L'algorithme.
    pub algorithm: PublicKeyAlgorithm,
    /// Les octets de la clé, dans l'encodage usuel de l'algorithme.
    pub bytes: Vec<u8>,
}

/// Une identité numérique : sa partie publique. Les clés privées sont dans
/// [`KeyMaterial`], sous un autre compartiment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// L'identifiant.
    pub id: Id,
    /// Le nom.
    pub name: String,
    /// À quoi elle sert.
    pub identity_type: IdentityType,
    /// Ses clés publiques.
    pub public_keys: Vec<PublicKey>,
    /// Ses clés privées ([`KeyMaterial`]). Vide : identité publique seulement.
    pub private_keys: Vec<Id>,
    /// Son empreinte, à comparer de vive voix.
    pub fingerprint: String,
    /// Création.
    pub created_at: Millis,
    /// Expiration.
    #[serde(default)]
    pub expires_at: Option<Millis>,
    /// Son état.
    #[serde(default)]
    pub status: IdentityStatus,
    /// La version du protocole ou du format (4 pour Brocolis v4).
    pub protocol_version: u16,
}

impl Identity {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        required(&self.name, Limits::NAME, "nom de l'identité")?;
        required(&self.fingerprint, Limits::NAME, "empreinte")?;
        if self.public_keys.is_empty() || self.public_keys.len() > 16 {
            return Err(DomainError::Invalid("clés publiques"));
        }
        if self.public_keys.iter().any(|k| k.bytes.is_empty() || k.bytes.len() > Limits::SECRET) {
            return Err(DomainError::Invalid("clé publique"));
        }
        match &self.status {
            IdentityStatus::Revoked { reason, .. } => text(reason, Limits::NAME, "raison"),
            _ => Ok(()),
        }
    }

    /// Vrai si l'identité peut servir à `now` : active et non expirée.
    pub fn is_usable(&self, now: Millis) -> bool {
        self.status == IdentityStatus::Active && self.expires_at.is_none_or(|e| now < e)
    }
}

/// Une clé privée, dans le compartiment des identités.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMaterial {
    /// L'identifiant.
    pub id: Id,
    /// L'identité qui s'en sert.
    pub identity: Id,
    /// La clé, dans le format propre au type d'identité.
    pub secret: SecretBytes,
}

impl KeyMaterial {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        if self.secret.is_empty() || self.secret.len() > Limits::NOTE {
            return Err(DomainError::Invalid("clé privée"));
        }
        Ok(())
    }
}

/// L'état d'un contact.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactStatus {
    /// Empreinte jamais comparée.
    #[default]
    Unverified,
    /// Empreinte comparée par un autre canal.
    Verified,
    /// Révoqué : on ne lui envoie plus rien, on refuse ses messages.
    Revoked,
}

/// Un contact : quelqu'un à qui envoyer des secrets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    /// L'identifiant.
    pub id: Id,
    /// Le nom.
    pub name: String,
    /// Son paquet de clés Brocolis (octets).
    pub bundle: Vec<u8>,
    /// L'empreinte de son identité.
    pub fingerprint: String,
    /// Quand ce paquet a été reçu. Absent : inconnu.
    #[serde(default)]
    pub bundle_at: Option<Millis>,
    /// Son état.
    #[serde(default)]
    pub status: ContactStatus,
    /// Quand l'empreinte a été vérifiée.
    #[serde(default)]
    pub verified_at: Option<Millis>,
    /// Sa clé publique de signature (Ed25519), gardée après comparaison de son empreinte. Une version
    /// antérieure ne l'écrivait pas.
    #[serde(default)]
    pub signing_key: Option<Vec<u8>>,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
}

impl Contact {
    /// La date de son paquet ; à défaut, celle de sa dernière modification.
    pub fn bundle_date(&self) -> Millis {
        self.bundle_at.unwrap_or(self.updated_at)
    }

    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        required(&self.name, Limits::NAME, "nom du contact")?;
        required(&self.fingerprint, Limits::NAME, "empreinte")?;
        if self.bundle.is_empty() || self.bundle.len() > 16 * 1024 {
            return Err(DomainError::Invalid("paquet de clés"));
        }
        if self.signing_key.as_ref().is_some_and(|key| key.len() != 32) {
            return Err(DomainError::Invalid("clé de signature"));
        }
        Ok(())
    }
}

/// Une session Brocolis v4 avec un contact (état secret du triple cliquet).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareSession {
    /// L'identifiant.
    pub id: Id,
    /// Le contact.
    pub contact: Id,
    /// L'identité utilisée de ce côté.
    pub identity: Id,
    /// L'état de la session (JSON de Brocolis).
    pub state: SecretString,
    /// Dernier usage.
    pub last_used_at: Millis,
}

impl ShareSession {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        required(self.state.expose(), 4 * Limits::NOTE, "session")
    }
}

/// Un message reçu et ouvert, gardé tant que l'utilisateur ne l'a ni rangé ni refusé : le protocole ne
/// l'ouvre qu'une fois. Propre à cette base : ni sauvegardé, ni synchronisé.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// L'identifiant.
    pub id: Id,
    /// L'identité à qui il était destiné.
    pub identity: Id,
    /// La clé d'échange de l'expéditeur, authentifiée par le protocole.
    pub sender: Vec<u8>,
    /// Le texte déchiffré, dont `keyforge-share` connaît le sens.
    pub content: SecretString,
    /// Quand il a été ouvert.
    pub received_at: Millis,
    /// Jusqu'à quand il attend, au moins.
    pub expires_at: Millis,
}

impl Message {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        text(self.content.expose(), Limits::NOTE, "message")?;
        if self.sender.len() == 32 { Ok(()) } else { Err(DomainError::Invalid("expéditeur")) }
    }
}

/// Un événement du journal local.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Coffre ouvert.
    Unlocked,
    /// Ouverture refusée ou échouée.
    UnlockFailed,
    /// Coffre verrouillé.
    Locked,
    /// Coffre créé.
    VaultCreated,
    /// Coffre modifié.
    VaultUpdated,
    /// Coffre supprimé, avec ses entrées.
    VaultDeleted,
    /// Entrée créée.
    ItemCreated,
    /// Entrée modifiée.
    ItemUpdated,
    /// Entrée mise à la corbeille.
    ItemTrashed,
    /// Entrée restaurée.
    ItemRestored,
    /// Entrée effacée pour de bon.
    ItemPurged,
    /// Secret révélé ou copié.
    SecretAccessed,
    /// Remplissage automatique.
    AutoFilled,
    /// Changements reçus des autres appareils.
    Synced,
    /// Sauvegarde exportée.
    BackupCreated,
    /// Sauvegarde vérifiée.
    BackupVerified,
    /// Sauvegarde restaurée.
    BackupRestored,
    /// Import de données.
    Imported,
    /// Export de données.
    Exported,
    /// Identité créée.
    IdentityCreated,
    /// Identité remplacée.
    IdentityRotated,
    /// Identité modifiée (nom, échéance).
    IdentityUpdated,
    /// Identité révoquée.
    IdentityRevoked,
    /// Identité supprimée, avec ses clés.
    IdentityDeleted,
    /// Contact ajouté.
    ContactAdded,
    /// Contact modifié (nom, paquet de clés, clé de signature).
    ContactUpdated,
    /// Contact vérifié.
    ContactVerified,
    /// Contact révoqué.
    ContactRevoked,
    /// Contact supprimé.
    ContactDeleted,
    /// Secret envoyé.
    ShareSent,
    /// Secret reçu.
    ShareReceived,
    /// Message refusé (altéré, rejoué, inconnu).
    ShareRejected,
    /// Message reçu retiré de l'attente : rangé, ou refusé par l'utilisateur.
    MessageSettled,
    /// Messages reçus effacés sans avoir été rangés : ils attendaient depuis trop longtemps.
    MessageExpired,
    /// Projet créé.
    ProjectCreated,
    /// Projet modifié.
    ProjectUpdated,
    /// Projet supprimé.
    ProjectDeleted,
    /// Clés du coffre renouvelées.
    KeysRotated,
    /// Réglage de sécurité modifié.
    SettingsChanged,
    /// Journal effacé par l'utilisateur.
    JournalCleared,
    /// Anomalie d'intégrité détectée.
    IntegrityAlert,
}

/// Une ligne du journal. `subject` désigne l'enregistrement concerné : jamais de titre, de
/// site, de nom ni de secret dans le journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// L'identifiant.
    pub id: Id,
    /// Quand.
    pub at: Millis,
    /// Quoi.
    pub kind: EventKind,
    /// L'enregistrement concerné.
    #[serde(default)]
    pub subject: Option<Id>,
    /// Une quantité (entrées importées, sauvegardées…).
    #[serde(default)]
    pub count: Option<u64>,
}

impl Event {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        Ok(())
    }
}

/// Ce que contient une sauvegarde.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupMode {
    /// Tout : coffres, identités, fichiers, réglages.
    Complete,
    /// Des éléments choisis.
    Selective,
    /// Tout, avec l'historique des versions.
    Archive,
}

/// La trace d'une sauvegarde exportée.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRecord {
    /// L'identifiant de la sauvegarde (écrit aussi dans le fichier).
    pub id: Id,
    /// Quand.
    pub created_at: Millis,
    /// Quoi.
    pub mode: BackupMode,
    /// Le nombre d'entrées.
    pub items: u64,
    /// La taille du fichier.
    pub size: u64,
    /// L'empreinte SHA-256 du fichier, en hexadécimal.
    pub sha256: String,
    /// Quand le fichier a été relu et vérifié pour la dernière fois.
    #[serde(default)]
    pub verified_at: Option<Millis>,
}

impl BackupRecord {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        required(&self.sha256, Limits::NAME, "empreinte de la sauvegarde")
    }
}

/// Un fichier chiffré, rangé à côté de la base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    /// L'identifiant.
    pub id: Id,
    /// Le coffre qui le contient.
    pub vault: Id,
    /// Sa clé, propre à ce fichier.
    pub key: SecretBytes,
    /// Le nom d'origine.
    pub file_name: String,
    /// Le type MIME.
    pub mime: String,
    /// La taille en clair.
    pub size: u64,
    /// L'empreinte SHA-256 du clair, en hexadécimal.
    pub sha256: String,
    /// Création.
    pub created_at: Millis,
}

impl FileRecord {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        required(&self.file_name, Limits::NAME, "nom du fichier")?;
        text(&self.mime, Limits::NAME, "type du fichier")?;
        if self.key.len() != 32 { Err(DomainError::Invalid("clé du fichier")) } else { Ok(()) }
    }
}

/// Un projet de développement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// L'identifiant.
    pub id: Id,
    /// Le nom.
    pub name: String,
    /// Une description.
    #[serde(default)]
    pub description: String,
    /// Les environnements (`production`, `test`…).
    #[serde(default)]
    pub environments: Vec<String>,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
}

impl Project {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        required(&self.name, Limits::NAME, "nom du projet")?;
        text(&self.description, Limits::SECRET, "description")?;
        if self.environments.len() > Limits::LIST {
            return Err(DomainError::TooLong("environnements"));
        }
        self.environments.iter().try_for_each(|e| required(e, Limits::NAME, "environnement"))
    }
}

/// Les réglages : un objet JSON, sans secret, dont `keyforge-core` connaît le sens. Un seul
/// enregistrement par base, d'identifiant fixe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Toujours [`Settings::ID`].
    pub id: Id,
    /// Les réglages, par nom.
    pub values: serde_json::Map<String, serde_json::Value>,
}

impl Settings {
    /// L'identifiant de l'unique enregistrement des réglages.
    pub const ID: Id = Id::from_bytes(*b"keyforge:reglage");

    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        if self.id != Self::ID {
            return Err(DomainError::Invalid("réglages"));
        }
        let size = serde_json::to_vec(&self.values).map_err(|_| DomainError::Invalid("réglages"))?.len();
        if size > Limits::NOTE { Err(DomainError::TooLong("réglages")) } else { Ok(()) }
    }
}

/// Un morceau de ce que l'appareil retient de la synchronisation : les versions convenues et les
/// traces de suppression, dont `keyforge-sync` connaît le sens. Propre à cette base : ni sauvegardé,
/// ni exporté.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPart {
    /// Toujours un [`SyncPart::id_of`].
    pub id: Id,
    /// Le contenu. Il porte des noms de coffres et des empreintes de contenus.
    pub state: SecretString,
}

impl SyncPart {
    /// L'identifiant du morceau `number`.
    pub const fn id_of(number: u8) -> Id {
        let [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o] = *b"keyforge:synchr";
        Id::from_bytes([a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, number])
    }

    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        let [.., number] = *self.id.as_bytes();
        if self.id != Self::id_of(number) {
            return Err(DomainError::Invalid("état de la synchronisation"));
        }
        required(self.state.expose(), 32 * Limits::NOTE, "état de la synchronisation")
    }
}

record!(Vault, Vault, |_v| Compartment::System);
record!(Item, Item, |i| Compartment::Vault(i.vault));
record!(Revision, Revision, |r| Compartment::Vault(r.item.vault));
record!(Identity, Identity, |_i| Compartment::System);
record!(KeyMaterial, KeyMaterial, |_k| Compartment::Identity);
record!(Contact, Contact, |_c| Compartment::System);
record!(ShareSession, ShareSession, |_s| Compartment::Identity);
record!(Event, Event, |_e| Compartment::System);
record!(BackupRecord, Backup, |_b| Compartment::System);
record!(FileRecord, File, |f| Compartment::Vault(f.vault));
record!(Project, Project, |_p| Compartment::System);
record!(Settings, Settings, |_s| Compartment::System);
record!(SyncPart, Sync, |_s| Compartment::System);
record!(Message, Message, |_m| Compartment::Identity);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valeurs_de_type_stables() {
        for value in 1..=14u8 {
            assert_eq!(RecordKind::from_u8(value).map(|k| k as u8), Some(value));
        }
        assert_eq!(RecordKind::from_u8(0), None);
        assert_eq!(RecordKind::from_u8(15), None);
    }

    #[test]
    fn un_seul_enregistrement_de_reglages() {
        let mut settings = Settings { id: Settings::ID, values: serde_json::Map::new() };
        assert!(settings.validate().is_ok());
        settings.values.insert("x".into(), "y".repeat(Limits::NOTE).into());
        assert_eq!(settings.validate(), Err(DomainError::TooLong("réglages")));
        let other = Settings { id: Id::random(), values: serde_json::Map::new() };
        assert_eq!(other.validate(), Err(DomainError::Invalid("réglages")));
    }

    #[test]
    fn un_etat_de_synchronisation_a_sa_place() {
        let part = |id| SyncPart { id, state: "{}".into() };
        assert!(part(SyncPart::id_of(0)).validate().is_ok() && part(SyncPart::id_of(255)).validate().is_ok());
        assert_ne!(SyncPart::id_of(0), SyncPart::id_of(1));
        assert!(part(Settings::ID).validate().is_err());
    }

    #[test]
    fn un_contact_d_avant_la_cle_de_signature() {
        let id = Id::random();
        let json = format!(
            r#"{{"id":"{id}","name":"Zoé","bundle":[1],"fingerprint":"ABCD","created_at":1,"updated_at":1}}"#
        );
        let mut contact: Contact = serde_json::from_str(&json).unwrap();
        assert_eq!((contact.validate(), &contact.signing_key), (Ok(()), &None));
        contact.signing_key = Some(vec![1; 32]);
        assert_eq!(
            serde_json::from_str::<Contact>(&serde_json::to_string(&contact).unwrap()).unwrap(),
            contact
        );
        contact.signing_key = Some(vec![1; 31]);
        assert_eq!(contact.validate(), Err(DomainError::Invalid("clé de signature")));
    }

    #[test]
    fn identite_utilisable() {
        let mut identity = Identity {
            id: Id::random(),
            name: "iPhone".into(),
            identity_type: IdentityType::Signing,
            public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: vec![1; 32] }],
            private_keys: vec![],
            fingerprint: "ABCD".into(),
            created_at: Millis(0),
            expires_at: Some(Millis(10)),
            status: IdentityStatus::Active,
            protocol_version: 1,
        };
        assert!(identity.validate().is_ok());
        assert!(identity.is_usable(Millis(9)));
        assert!(!identity.is_usable(Millis(10)));
        identity.status = IdentityStatus::Revoked { at: Millis(1), reason: "perdue".into() };
        assert!(!identity.is_usable(Millis(2)));
    }
}
