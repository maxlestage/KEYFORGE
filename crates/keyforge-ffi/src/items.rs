//! Les entrées et leur contenu, tels que l'app les lit et les écrit.

use crate::types::{Count, Id, Millis, SecretBytes, SecretString};
pub(crate) use keyforge_core::domain::{
    ApiSecret, Certificate, CustomField, Document, IdentityRef, Item, ItemKind, Login, Otp, Passkey, Payload,
    Payment, RecoveryCode, RecoveryCodes, SecureNote, SshKey,
};
pub(crate) use keyforge_core::{
    ItemFilter, ItemQuery, ItemSort, ItemState, ItemSummary, LabelSummary, RevisionSummary, ValidationCode,
    VaultDetails, VaultSummary,
};

pub(crate) type SaveOutcome = keyforge_core::Saved;

/// Un identifiant de connexion.
#[uniffi::remote(Record)]
pub struct Login {
    /// Le nom d'utilisateur ou l'adresse.
    #[uniffi(default)]
    pub username: String,
    /// Le mot de passe (peut être vide si l'entrée ne porte qu'un code).
    #[uniffi(default = "")]
    pub password: SecretString,
    /// Les sites ou adresses où il sert.
    #[uniffi(default)]
    pub urls: Vec<String>,
    /// Le générateur de codes : un lien `otpauth://`, ou un secret en base32.
    #[uniffi(default)]
    pub otp: Option<SecretString>,
    /// Quand le mot de passe a changé pour la dernière fois. Tenue par le cœur.
    #[uniffi(default)]
    pub password_changed_at: Option<Millis>,
}

/// Une note confidentielle.
#[uniffi::remote(Record)]
pub struct SecureNote {
    /// Le texte.
    pub content: SecretString,
}

/// Une clé d'API, un jeton ou une variable d'environnement.
#[uniffi::remote(Record)]
pub struct ApiSecret {
    /// Le nom technique (`STRIPE_SECRET_KEY`).
    #[uniffi(default)]
    pub name: String,
    /// La valeur.
    #[uniffi(default = "")]
    pub value: SecretString,
    /// Le service qui l'a émis.
    #[uniffi(default)]
    pub service: String,
    /// Le projet de développement auquel il appartient.
    #[uniffi(default)]
    pub project: Option<Id>,
    /// L'environnement (`production`, `test`…).
    #[uniffi(default)]
    pub environment: String,
    /// Quand il a été renouvelé pour la dernière fois.
    #[uniffi(default)]
    pub rotated_at: Option<Millis>,
    /// Tous les combien de jours le renouveler.
    #[uniffi(default)]
    pub rotate_every_days: Option<u32>,
}

/// Une clé SSH.
#[uniffi::remote(Record)]
pub struct SshKey {
    /// L'algorithme (`ssh-ed25519`…).
    #[uniffi(default)]
    pub algorithm: String,
    /// La clé publique au format OpenSSH (une ligne).
    #[uniffi(default)]
    pub public_key: String,
    /// La clé privée au format OpenSSH (PEM), chiffrée ou non par `passphrase`.
    #[uniffi(default = "")]
    pub private_key: SecretString,
    /// La phrase de la clé privée, si elle est chiffrée.
    #[uniffi(default = "")]
    pub passphrase: SecretString,
    /// L'empreinte `SHA256:…`.
    #[uniffi(default)]
    pub fingerprint: String,
}

/// Un certificat X.509.
#[uniffi::remote(Record)]
pub struct Certificate {
    /// Le certificat (ou la chaîne), en PEM.
    #[uniffi(default)]
    pub pem: String,
    /// La clé privée associée, en PEM.
    #[uniffi(default = "")]
    pub private_key: SecretString,
    /// Le sujet, pour l'affichage.
    #[uniffi(default)]
    pub subject: String,
    /// L'émetteur, pour l'affichage.
    #[uniffi(default)]
    pub issuer: String,
    /// L'empreinte SHA-256 du certificat, en hexadécimal.
    #[uniffi(default)]
    pub fingerprint: String,
    /// Début de validité.
    #[uniffi(default)]
    pub not_before: Option<Millis>,
    /// Fin de validité.
    #[uniffi(default)]
    pub not_after: Option<Millis>,
}

/// Un générateur de codes seul (sans identifiant).
#[uniffi::remote(Record)]
pub struct Otp {
    /// Le lien `otpauth://` (TOTP ou HOTP, compteur compris), ou un secret en base32.
    pub uri: SecretString,
}

/// Un code de secours.
#[uniffi::remote(Record)]
pub struct RecoveryCode {
    /// Le code.
    pub code: SecretString,
    /// Quand il a servi (`nil` : encore valable).
    #[uniffi(default)]
    pub used_at: Option<Millis>,
}

/// Des codes de secours.
#[uniffi::remote(Record)]
pub struct RecoveryCodes {
    /// Le service.
    #[uniffi(default)]
    pub service: String,
    /// Les codes.
    #[uniffi(default)]
    pub codes: Vec<RecoveryCode>,
}

/// Un renvoi vers une identité gérée par KeyForge.
#[uniffi::remote(Record)]
pub struct IdentityRef {
    /// L'identité.
    pub identity: Id,
}

/// Un document. Il se crée avec `addDocument` : ses octets sont dans un fichier chiffré à part.
#[uniffi::remote(Record)]
pub struct Document {
    /// Le fichier chiffré.
    pub file: Id,
    /// Le nom d'origine.
    pub file_name: String,
    /// Le type MIME.
    pub mime: String,
    /// La taille en clair, en octets.
    pub size: u64,
}

/// Une carte de paiement.
#[uniffi::remote(Record)]
pub struct Payment {
    /// Le titulaire.
    #[uniffi(default)]
    pub holder: String,
    /// Le numéro.
    #[uniffi(default = "")]
    pub number: SecretString,
    /// Le mois d'expiration (1 à 12, 0 : inconnu).
    #[uniffi(default)]
    pub expiry_month: u8,
    /// L'année d'expiration (quatre chiffres, 0 : inconnue).
    #[uniffi(default)]
    pub expiry_year: u16,
    /// Le cryptogramme.
    #[uniffi(default = "")]
    pub security_code: SecretString,
    /// Le code de la carte.
    #[uniffi(default = "")]
    pub pin: SecretString,
}

/// Une passkey (WebAuthn) dont KeyForge est le fournisseur. Elle se crée depuis l'extension.
#[uniffi::remote(Record)]
pub struct Passkey {
    /// Le site (`rp.id`).
    pub relying_party: String,
    /// Le nom d'utilisateur affiché.
    pub username: String,
    /// L'identifiant d'utilisateur du site.
    pub user_handle: SecretBytes,
    /// L'identifiant de la passkey.
    pub credential_id: Vec<u8>,
    /// La clé privée P-256.
    pub private_key: SecretBytes,
}

/// Le contenu d'une entrée, selon son type.
#[uniffi::remote(Enum)]
pub enum Payload {
    /// Identifiant de connexion.
    Login(Login),
    /// Note confidentielle.
    SecureNote(SecureNote),
    /// Clé d'API, jeton, variable.
    ApiSecret(ApiSecret),
    /// Clé SSH.
    SshKey(SshKey),
    /// Certificat.
    Certificate(Certificate),
    /// Codes de validation.
    Otp(Otp),
    /// Codes de secours.
    Recovery(RecoveryCodes),
    /// Identité.
    Identity(IdentityRef),
    /// Document.
    Document(Document),
    /// Paiement.
    Payment(Payment),
    /// Passkey.
    Passkey(Passkey),
}

/// Le type d'une entrée.
#[uniffi::remote(Enum)]
pub enum ItemKind {
    /// Identifiant de connexion.
    Login,
    /// Note confidentielle.
    SecureNote,
    /// Clé d'API, jeton, variable.
    ApiSecret,
    /// Clé SSH.
    SshKey,
    /// Certificat.
    Certificate,
    /// Codes de validation.
    Otp,
    /// Codes de secours.
    Recovery,
    /// Identité.
    Identity,
    /// Document.
    Document,
    /// Paiement.
    Payment,
    /// Passkey.
    Passkey,
}

/// Un champ libre ajouté par l'utilisateur.
#[uniffi::remote(Record)]
pub struct CustomField {
    /// Le libellé.
    pub label: String,
    /// La valeur.
    pub value: SecretString,
    /// Faux : la valeur peut s'afficher sans être révélée.
    #[uniffi(default = true)]
    pub hidden: bool,
}

/// Une entrée du coffre, **secrets compris**. En créer une : `newItem`.
#[uniffi::remote(Record)]
pub struct Item {
    /// L'identifiant.
    pub id: Id,
    /// Le coffre qui la contient. Le changer déplace l'entrée.
    pub vault: Id,
    /// Le titre.
    pub title: String,
    /// Le contenu.
    pub payload: Payload,
    /// Des notes libres.
    pub notes: SecretString,
    /// Les étiquettes.
    pub tags: Vec<String>,
    /// Le dossier (`Travail/Clients`), vide : à la racine.
    pub folder: String,
    /// Les champs libres.
    pub fields: Vec<CustomField>,
    /// Favori.
    pub favorite: bool,
    /// Archivée : gardée, mais hors des listes et du remplissage automatique.
    pub archived: bool,
    /// Dans la corbeille depuis cette date. Tenue par le cœur.
    pub trashed_at: Option<Millis>,
    /// L'échéance choisie par l'utilisateur.
    pub expires_at: Option<Millis>,
    /// Création. Tenue par le cœur.
    pub created_at: Millis,
    /// Dernière modification. Tenue par le cœur.
    pub updated_at: Millis,
}

/// Une entrée neuve, à compléter puis à enregistrer avec `saveItem`.
#[uniffi::export]
pub fn new_item(vault: Id, title: String, payload: Payload) -> Item {
    Item::new(vault, title, payload, crate::types::now())
}

/// L'état des entrées demandées.
#[uniffi::remote(Enum)]
pub enum ItemState {
    /// En usage : ni archivées, ni à la corbeille.
    Active,
    /// Archivées, hors de la corbeille.
    Archived,
    /// À la corbeille, archivées ou non.
    Trashed,
    /// Toutes.
    All,
}

/// Quelles entrées.
#[uniffi::remote(Record)]
pub struct ItemFilter {
    /// Leur état.
    pub state: ItemState,
    /// Un seul coffre.
    #[uniffi(default)]
    pub vault: Option<Id>,
    /// Ces types seulement (vide : tous).
    #[uniffi(default)]
    pub kinds: Vec<ItemKind>,
    /// Portant cette étiquette (casse et accents indifférents).
    #[uniffi(default)]
    pub tag: Option<String>,
    /// Dans ce dossier ou un de ses sous-dossiers. Vide : à la racine seulement.
    #[uniffi(default)]
    pub folder: Option<String>,
    /// Les favorites seulement.
    #[uniffi(default)]
    pub favorites: bool,
}

/// L'ordre d'une liste. À égalité, par titre.
#[uniffi::remote(Enum)]
pub enum ItemSort {
    /// Les plus pertinentes d'abord pour une recherche ; par titre sinon.
    Relevance,
    /// Par titre.
    Title,
    /// Les dernières modifiées d'abord.
    Updated,
    /// Les dernières créées d'abord.
    Created,
    /// Les échéances les plus proches d'abord ; sans échéance, à la fin.
    Expiry,
}

/// Une liste d'entrées.
#[uniffi::remote(Record)]
pub struct ItemQuery {
    /// Le coffre, les types, l'étiquette, le dossier, l'état.
    pub filter: ItemFilter,
    /// L'ordre.
    pub sort: ItemSort,
    /// Un texte cherché dans ce que montrent les listes (titres, sites, identifiants, comptes,
    /// titulaires), les étiquettes et les dossiers, jamais dans les secrets. Vide : tout.
    #[uniffi(default)]
    pub text: String,
    /// Seulement celles qui portent un code de validation.
    #[uniffi(default)]
    pub with_otp: bool,
}

/// Une entrée, telle que les listes la montrent. Aucun secret.
#[uniffi::remote(Record)]
pub struct ItemSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le coffre.
    pub vault: Id,
    /// Le type.
    pub kind: ItemKind,
    /// Le titre.
    pub title: String,
    /// De quoi la reconnaître, selon son type : identifiant, service, algorithme… Peut être vide.
    pub subtitle: String,
    /// Le nom d'hôte du premier site lisible.
    pub site: Option<String>,
    /// Les étiquettes.
    pub tags: Vec<String>,
    /// Le dossier (vide : à la racine).
    pub folder: String,
    /// Favorite.
    pub favorite: bool,
    /// Archivée.
    pub archived: bool,
    /// À la corbeille depuis cette date.
    pub trashed_at: Option<Millis>,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
    /// L'échéance la plus proche : choisie, de la carte, du certificat ou du renouvellement.
    pub expires_at: Option<Millis>,
    /// Porte un générateur de codes de validation.
    pub has_otp: bool,
    /// Est une passkey, ou un identifiant dont le site a une passkey active dans KeyForge.
    pub has_passkey: bool,
}

/// Un dossier ou une étiquette, et les entrées qui y sont, tous coffres confondus.
#[uniffi::remote(Record)]
pub struct LabelSummary {
    /// L'étiquette, ou le chemin du dossier (`Travail/Clients`), dans sa forme la plus courante.
    pub name: String,
    /// Les entrées en usage.
    pub active: Count,
    /// Les entrées archivées.
    pub archived: Count,
    /// Les entrées à la corbeille.
    pub trashed: Count,
}

/// Une version passée d'une entrée, sans secret.
#[uniffi::remote(Record)]
pub struct RevisionSummary {
    /// L'identifiant de la version.
    pub id: Id,
    /// Quand elle a été remplacée.
    pub replaced_at: Millis,
    /// Son titre d'alors.
    pub title: String,
    /// Son sous-titre d'alors.
    pub subtitle: String,
    /// Vrai si son mot de passe, ou la valeur de sa clé d'API, a changé depuis.
    pub secret_replaced: bool,
}

/// Ce qu'un enregistrement a changé.
#[uniffi::remote(Enum)]
pub enum SaveOutcome {
    /// L'entrée est neuve.
    Created,
    /// L'entrée a changé.
    Updated,
    /// Rien n'avait changé : rien n'a été écrit.
    Unchanged,
}

/// Le code de validation d'une entrée.
#[uniffi::remote(Enum)]
pub enum ValidationCode {
    /// Il dépend de l'heure (TOTP, Steam).
    Timed {
        /// Le code.
        code: SecretString,
        /// Les secondes avant le suivant.
        seconds_remaining: u32,
        /// La durée d'un code, en secondes.
        period: u32,
    },
    /// Il dépend d'un compteur (HOTP) : le demander avec `nextCode`.
    OnDemand,
}

/// Ce que l'utilisateur choisit d'un coffre.
#[uniffi::remote(Record)]
pub struct VaultDetails {
    /// Le nom.
    pub name: String,
    /// Un symbole SF.
    #[uniffi(default)]
    pub icon: String,
    /// Une couleur de la palette de l'interface.
    #[uniffi(default)]
    pub color: String,
}

/// Un coffre et ce qu'il contient.
#[uniffi::remote(Record)]
pub struct VaultSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le nom, l'icône, la couleur.
    pub details: VaultDetails,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
    /// Les entrées en usage.
    pub active: Count,
    /// Les entrées archivées.
    pub archived: Count,
    /// Les entrées à la corbeille.
    pub trashed: Count,
}
