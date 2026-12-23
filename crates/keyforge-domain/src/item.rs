use crate::{DomainError, Id, Millis, Result, SecretBytes, SecretString};
use serde::{Deserialize, Serialize};

/// Les tailles maximales acceptées (une entrée hostile ne peut pas gonfler le coffre).
pub struct Limits;

impl Limits {
    /// Un titre, un nom, une étiquette, un identifiant : 1 Kio.
    pub const NAME: usize = 1024;
    /// Un secret ou un champ libre : 64 Kio (un mot de passe, un jeton, une clé PEM).
    pub const SECRET: usize = 64 * 1024;
    /// Une note : 1 Mio.
    pub const NOTE: usize = 1024 * 1024;
    /// Le nombre d'éléments d'une liste (étiquettes, sites, codes, champs).
    pub const LIST: usize = 256;
}

pub(crate) fn text(value: &str, max: usize, field: &'static str) -> Result<()> {
    if value.len() > max { Err(DomainError::TooLong(field)) } else { Ok(()) }
}

pub(crate) fn required(value: &str, max: usize, field: &'static str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(DomainError::Missing(field));
    }
    text(value, max, field)
}

fn list<T>(values: &[T], field: &'static str) -> Result<()> {
    if values.len() > Limits::LIST { Err(DomainError::TooLong(field)) } else { Ok(()) }
}

/// Un identifiant de connexion.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Login {
    /// Le nom d'utilisateur ou l'adresse.
    pub username: String,
    /// Le mot de passe (peut être vide si l'entrée ne porte qu'un code).
    pub password: SecretString,
    /// Les sites ou adresses où il sert.
    pub urls: Vec<String>,
    /// Le générateur de codes : un lien `otpauth://` complet.
    pub otp: Option<SecretString>,
    /// Quand le mot de passe a changé pour la dernière fois.
    pub password_changed_at: Option<Millis>,
}

/// Une note confidentielle.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecureNote {
    /// Le texte.
    pub content: SecretString,
}

/// Une clé d'API, un jeton ou une variable d'environnement.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiSecret {
    /// Le nom technique (`STRIPE_SECRET_KEY`).
    pub name: String,
    /// La valeur.
    pub value: SecretString,
    /// Le service qui l'a émis.
    pub service: String,
    /// Le projet de développement auquel il appartient.
    pub project: Option<Id>,
    /// L'environnement (`production`, `test`…).
    pub environment: String,
    /// Quand il a été renouvelé pour la dernière fois.
    pub rotated_at: Option<Millis>,
    /// Tous les combien de jours le renouveler.
    pub rotate_every_days: Option<u32>,
}

/// Une clé SSH.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshKey {
    /// L'algorithme (`ssh-ed25519`…).
    pub algorithm: String,
    /// La clé publique au format OpenSSH (une ligne).
    pub public_key: String,
    /// La clé privée au format OpenSSH (PEM), chiffrée ou non par `passphrase`.
    pub private_key: SecretString,
    /// La phrase de la clé privée, si elle est chiffrée.
    pub passphrase: SecretString,
    /// L'empreinte `SHA256:…`.
    pub fingerprint: String,
}

/// Un certificat X.509.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Certificate {
    /// Le certificat (ou la chaîne), en PEM.
    pub pem: String,
    /// La clé privée associée, en PEM.
    pub private_key: SecretString,
    /// Le sujet, pour l'affichage.
    pub subject: String,
    /// L'émetteur, pour l'affichage.
    pub issuer: String,
    /// L'empreinte SHA-256 du certificat, en hexadécimal.
    pub fingerprint: String,
    /// Début de validité.
    pub not_before: Option<Millis>,
    /// Fin de validité.
    pub not_after: Option<Millis>,
}

/// Un générateur de codes seul (sans identifiant).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Otp {
    /// Le lien `otpauth://` complet (TOTP ou HOTP, compteur compris).
    pub uri: SecretString,
}

/// Un code de secours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecoveryCode {
    /// Le code.
    pub code: SecretString,
    /// Quand il a servi (`None` : encore valable).
    pub used_at: Option<Millis>,
}

/// Des codes de secours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecoveryCodes {
    /// Le service.
    pub service: String,
    /// Les codes.
    pub codes: Vec<RecoveryCode>,
}

/// Un renvoi vers une identité gérée par KeyForge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityRef {
    /// L'identité.
    pub identity: Id,
}

/// Un document : ses octets sont dans un fichier chiffré à part ([`crate::FileRecord`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Payment {
    /// Le titulaire.
    pub holder: String,
    /// Le numéro.
    pub number: SecretString,
    /// Le mois d'expiration (1 à 12, 0 : inconnu).
    pub expiry_month: u8,
    /// L'année d'expiration (quatre chiffres, 0 : inconnue).
    pub expiry_year: u16,
    /// Le cryptogramme.
    pub security_code: SecretString,
    /// Le code de la carte.
    pub pin: SecretString,
}

/// Une passkey (WebAuthn) dont KeyForge est le fournisseur.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Passkey {
    /// Le site (`rp.id`).
    pub relying_party: String,
    /// Le nom d'utilisateur affiché.
    pub username: String,
    /// L'identifiant d'utilisateur du site.
    pub user_handle: SecretBytes,
    /// L'identifiant de la passkey.
    pub credential_id: Vec<u8>,
    /// La clé privée P-256 (scalaire de 32 octets).
    pub private_key: SecretBytes,
}

/// Le contenu d'une entrée, selon son type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomField {
    /// Le libellé.
    pub label: String,
    /// La valeur.
    pub value: SecretString,
    /// Faux : la valeur peut s'afficher sans être révélée.
    pub hidden: bool,
}

/// Une entrée du coffre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// L'identifiant.
    pub id: Id,
    /// Le coffre qui la contient.
    pub vault: Id,
    /// Le titre.
    pub title: String,
    /// Le contenu.
    pub payload: Payload,
    /// Des notes libres.
    #[serde(default)]
    pub notes: SecretString,
    /// Les étiquettes.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Le dossier (`Travail/Clients`), vide : à la racine.
    #[serde(default)]
    pub folder: String,
    /// Les champs libres.
    #[serde(default)]
    pub fields: Vec<CustomField>,
    /// Favori.
    #[serde(default)]
    pub favorite: bool,
    /// Archivée : gardée, mais hors des listes et du remplissage automatique.
    #[serde(default)]
    pub archived: bool,
    /// Dans la corbeille depuis cette date.
    #[serde(default)]
    pub trashed_at: Option<Millis>,
    /// L'échéance choisie par l'utilisateur.
    #[serde(default)]
    pub expires_at: Option<Millis>,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
}

impl Payload {
    /// Le type de ce contenu.
    pub fn kind(&self) -> ItemKind {
        match self {
            Payload::Login(_) => ItemKind::Login,
            Payload::SecureNote(_) => ItemKind::SecureNote,
            Payload::ApiSecret(_) => ItemKind::ApiSecret,
            Payload::SshKey(_) => ItemKind::SshKey,
            Payload::Certificate(_) => ItemKind::Certificate,
            Payload::Otp(_) => ItemKind::Otp,
            Payload::Recovery(_) => ItemKind::Recovery,
            Payload::Identity(_) => ItemKind::Identity,
            Payload::Document(_) => ItemKind::Document,
            Payload::Payment(_) => ItemKind::Payment,
            Payload::Passkey(_) => ItemKind::Passkey,
        }
    }

    fn validate(&self) -> Result<()> {
        const NAME: usize = Limits::NAME;
        const SECRET: usize = Limits::SECRET;
        match self {
            Payload::Login(l) => {
                text(&l.username, NAME, "identifiant")?;
                text(l.password.expose(), SECRET, "mot de passe")?;
                list(&l.urls, "sites")?;
                l.urls.iter().try_for_each(|u| text(u, 8 * NAME, "site"))?;
                l.otp.as_ref().map_or(Ok(()), |o| text(o.expose(), SECRET, "code de validation"))
            }
            Payload::SecureNote(n) => text(n.content.expose(), Limits::NOTE, "note"),
            Payload::ApiSecret(a) => {
                text(&a.name, NAME, "nom")?;
                text(a.value.expose(), SECRET, "valeur")?;
                text(&a.service, NAME, "service")?;
                text(&a.environment, NAME, "environnement")
            }
            Payload::SshKey(k) => {
                text(&k.algorithm, NAME, "algorithme")?;
                text(&k.public_key, SECRET, "clé publique")?;
                text(k.private_key.expose(), SECRET, "clé privée")?;
                text(k.passphrase.expose(), SECRET, "phrase de la clé")?;
                text(&k.fingerprint, NAME, "empreinte")
            }
            Payload::Certificate(c) => {
                text(&c.pem, Limits::NOTE, "certificat")?;
                text(c.private_key.expose(), SECRET, "clé privée")?;
                text(&c.subject, 8 * NAME, "sujet")?;
                text(&c.issuer, 8 * NAME, "émetteur")?;
                text(&c.fingerprint, NAME, "empreinte")
            }
            Payload::Otp(o) => required(o.uri.expose(), SECRET, "code de validation"),
            Payload::Recovery(r) => {
                text(&r.service, NAME, "service")?;
                list(&r.codes, "codes de secours")?;
                r.codes.iter().try_for_each(|c| required(c.code.expose(), NAME, "code de secours"))
            }
            Payload::Identity(_) => Ok(()),
            Payload::Document(d) => {
                required(&d.file_name, NAME, "nom du fichier")?;
                text(&d.mime, NAME, "type du fichier")
            }
            Payload::Payment(p) => {
                text(&p.holder, NAME, "titulaire")?;
                text(p.number.expose(), NAME, "numéro")?;
                text(p.security_code.expose(), NAME, "cryptogramme")?;
                text(p.pin.expose(), NAME, "code de la carte")?;
                if p.expiry_month > 12 { Err(DomainError::Invalid("mois d'expiration")) } else { Ok(()) }
            }
            Payload::Passkey(p) => {
                required(&p.relying_party, NAME, "site")?;
                text(&p.username, NAME, "identifiant")?;
                if p.credential_id.is_empty() || p.credential_id.len() > NAME {
                    return Err(DomainError::Invalid("identifiant de la passkey"));
                }
                if p.private_key.len() != 32 {
                    return Err(DomainError::Invalid("clé de la passkey"));
                }
                if p.user_handle.len() > 64 { Err(DomainError::Invalid("utilisateur")) } else { Ok(()) }
            }
        }
    }
}

impl Item {
    /// Une entrée neuve.
    pub fn new(vault: Id, title: impl Into<String>, payload: Payload, now: Millis) -> Self {
        Item {
            id: Id::random(),
            vault,
            title: title.into(),
            payload,
            notes: SecretString::default(),
            tags: Vec::new(),
            folder: String::new(),
            fields: Vec::new(),
            favorite: false,
            archived: false,
            trashed_at: None,
            expires_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Le type de l'entrée.
    pub fn kind(&self) -> ItemKind {
        self.payload.kind()
    }

    /// Vrai si l'entrée est en usage : ni archivée, ni dans la corbeille.
    pub fn is_active(&self) -> bool {
        !self.archived && self.trashed_at.is_none()
    }

    /// L'échéance la plus proche : celle choisie, celle du certificat ou de la carte, ou
    /// le prochain renouvellement d'un secret de développement.
    pub fn effective_expiry(&self) -> Option<Millis> {
        let own = match &self.payload {
            Payload::Certificate(c) => c.not_after,
            Payload::Payment(p) => p.expiry(),
            Payload::ApiSecret(a) => {
                // Une période nulle, venue d'un import, n'est pas une échéance.
                a.rotate_every_days
                    .filter(|days| *days > 0)
                    .map(|days| a.rotated_at.unwrap_or(self.created_at).plus_days(days.into()))
            }
            _ => None,
        };
        match (own, self.expires_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Vérifie les règles métier (champs obligatoires, tailles, bornes).
    pub fn validate(&self) -> Result<()> {
        required(&self.title, Limits::NAME, "titre")?;
        text(self.notes.expose(), Limits::NOTE, "notes")?;
        text(&self.folder, Limits::NAME, "dossier")?;
        list(&self.tags, "étiquettes")?;
        self.tags.iter().try_for_each(|t| required(t, Limits::NAME, "étiquette"))?;
        list(&self.fields, "champs")?;
        for field in &self.fields {
            required(&field.label, Limits::NAME, "libellé")?;
            text(field.value.expose(), Limits::SECRET, "champ")?;
        }
        self.payload.validate()
    }
}

impl Payment {
    /// La fin du mois d'expiration (premier instant du mois suivant, UTC).
    pub fn expiry(&self) -> Option<Millis> {
        if !(1..=12).contains(&self.expiry_month) || self.expiry_year < 1970 {
            return None;
        }
        let (year, month) = if self.expiry_month == 12 {
            (i64::from(self.expiry_year) + 1, 1)
        } else {
            (i64::from(self.expiry_year), i64::from(self.expiry_month) + 1)
        };
        // Jours depuis 1970 (algorithme civil de Howard Hinnant).
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        u64::try_from(days).ok().map(|d| Millis(d * Millis::DAY))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> Item {
        let payload = Payload::Login(Login { password: "hunter2".into(), ..Login::default() });
        Item::new(Id::random(), "Banque", payload, Millis(1_000))
    }

    #[test]
    fn aller_retour_json_et_type() {
        let item = login();
        let json = serde_json::to_string(&item).unwrap();
        assert!(json.contains(r#""type":"login""#));
        assert_eq!(serde_json::from_str::<Item>(&json).unwrap(), item);
        assert!(!format!("{item:?}").contains("hunter2"));
    }

    #[test]
    fn champs_absents_acceptes() {
        // Une version antérieure n'écrivait pas tous les champs.
        let id = Id::random();
        let json = format!(
            r#"{{"id":"{id}","vault":"{id}","title":"x","payload":{{"type":"login","data":{{}}}},"created_at":1,"updated_at":1}}"#
        );
        let item: Item = serde_json::from_str(&json).unwrap();
        assert!(item.validate().is_ok());
    }

    #[test]
    fn validation() {
        let mut item = login();
        assert!(item.validate().is_ok());
        item.title = "  ".into();
        assert_eq!(item.validate(), Err(DomainError::Missing("titre")));
        item.title = "x".repeat(Limits::NAME + 1);
        assert_eq!(item.validate(), Err(DomainError::TooLong("titre")));
    }

    #[test]
    fn echeances() {
        let carte = |m, y| Payment { expiry_month: m, expiry_year: y, ..Payment::default() }.expiry();
        assert_eq!(carte(2, 2024), Some(Millis(1_709_251_200_000))); // 1er mars 2024
        assert_eq!(carte(12, 2026), Some(Millis(1_798_761_600_000))); // 1er janvier 2027
        assert_eq!(carte(0, 2026), None);
        assert_eq!(carte(13, 2026), None);
        let zero = ApiSecret { rotate_every_days: Some(0), ..ApiSecret::default() };
        let zero = Item::new(Id::random(), "clé", Payload::ApiSecret(zero), Millis(1_000));
        assert_eq!(zero.effective_expiry(), None);
        let api = ApiSecret { rotate_every_days: Some(90), ..ApiSecret::default() };
        let mut item = Item::new(Id::random(), "API", Payload::ApiSecret(api), Millis(0));
        assert_eq!(item.effective_expiry(), Some(Millis(90 * Millis::DAY)));
        item.expires_at = Some(Millis(5));
        assert_eq!(item.effective_expiry(), Some(Millis(5)));
    }
}
