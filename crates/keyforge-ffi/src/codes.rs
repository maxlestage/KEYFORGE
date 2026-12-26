//! Les codes de validation hors du coffre : lire un lien scanné, montrer le code avant de
//! l'enregistrer.

use crate::error::Result;
use crate::guard::contain;
use crate::items::ValidationCode;
use crate::types::{Count, SecretString, now};
use keyforge_auth::{AuthError, CodeFormat, Otp};

pub(crate) use keyforge_auth::OtpKind;
pub(crate) type OtpAlgorithm = keyforge_auth::Algorithm;

/// L'algorithme d'un code de validation. SHA-1 si le site ne dit rien.
#[uniffi::remote(Enum)]
pub enum OtpAlgorithm {
    /// SHA-1, le défaut.
    Sha1,
    /// SHA-256.
    Sha256,
    /// SHA-512.
    Sha512,
}

/// Ce qui fait changer un code de validation.
#[uniffi::remote(Enum)]
pub enum OtpKind {
    /// L'heure (TOTP).
    Totp {
        /// La durée d'un code, en secondes (5 à 300 ; 30 si le site ne dit rien).
        period: u32,
    },
    /// Un compteur (HOTP).
    Hotp {
        /// Le compteur du prochain code (0 si le site ne dit rien).
        counter: u64,
    },
}

/// Un générateur de codes lu d'un lien ou d'un secret.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OtpDetails {
    /// Le lien `otpauth://` complet, à ranger dans l'entrée.
    pub uri: SecretString,
    /// Le service (vide : inconnu).
    pub issuer: String,
    /// Le compte (vide : inconnu).
    pub account: String,
    /// L'algorithme (`SHA1`).
    pub algorithm: String,
    /// Le nombre de caractères d'un code.
    pub digits: u8,
    /// La durée d'un code, en secondes ; `nil` pour un code à compteur.
    pub period: Option<u32>,
}

impl From<&Otp> for OtpDetails {
    fn from(otp: &Otp) -> Self {
        OtpDetails {
            uri: otp.uri(),
            issuer: otp.issuer().to_owned(),
            account: otp.account().to_owned(),
            algorithm: otp.algorithm().name().to_owned(),
            digits: CodeFormat::length(otp.format()),
            period: match otp.kind() {
                OtpKind::Totp { period } => Some(period),
                OtpKind::Hotp { .. } => None,
            },
        }
    }
}

/// Lit un lien `otpauth://` ou `steam://`, ou un secret en base32 saisi à la main.
#[uniffi::export]
pub fn read_otp(text: SecretString) -> Result<OtpDetails> {
    Ok(contain(|| Ok(OtpDetails::from(&Otp::parse(text.expose())?)))?)
}

/// Le lien `otpauth://` complet d'une clé en base32 dont le site donne les autres paramètres à côté :
/// à ranger dans l'entrée à la place de la clé. `digits` : 6 à 8. `invalid` si la clé n'en est pas une
/// (un lien déjà complet compris) ou si un paramètre est hors bornes.
#[uniffi::export(default(digits = 6, issuer = "", account = ""))]
pub fn otp_link(
    secret: SecretString,
    algorithm: OtpAlgorithm,
    kind: OtpKind,
    digits: u8,
    issuer: String,
    account: String,
) -> Result<SecretString> {
    Ok(contain(|| {
        let format = CodeFormat::Decimal { digits };
        Ok(Otp::from_key(secret.expose(), algorithm, format, kind, &issuer, &account)?.uri())
    })?)
}

/// Le code d'un générateur qui n'est pas dans le coffre, en ce moment. `onDemand` pour un code à
/// compteur : il ne se demande qu'une fois enregistré.
#[uniffi::export]
pub fn otp_code(text: SecretString) -> Result<ValidationCode> {
    Ok(contain(|| {
        let otp = Otp::parse(text.expose())?;
        let now = now();
        match otp.kind() {
            OtpKind::Totp { period } => Ok(ValidationCode::Timed {
                code: otp.code_at(now)?,
                seconds_remaining: otp.seconds_remaining(now).unwrap_or(period),
                period,
            }),
            OtpKind::Hotp { .. } => Ok(ValidationCode::OnDemand),
        }
    })?)
}

/// Un code en deux groupes, pour la lecture (« 123 456 »).
#[uniffi::export]
pub fn grouped_code(code: SecretString) -> SecretString {
    keyforge_auth::grouped(&code)
}

/// Un compte d'un export que KeyForge ne peut pas reprendre.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SkippedOtp {
    /// Le service.
    pub issuer: String,
    /// Le compte.
    pub account: String,
    /// Pourquoi, à montrer tel quel.
    pub reason: String,
}

/// Un QR code d'export de Google Authenticator.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OtpExport {
    /// Les générateurs lus.
    pub entries: Vec<OtpDetails>,
    /// Ceux que KeyForge ne peut pas reprendre.
    pub skipped: Vec<SkippedOtp>,
    /// Le numéro de l'export, commun à tous ses QR codes.
    pub batch: i32,
    /// Le rang de ce QR code, à partir de 0.
    pub index: Count,
    /// Le nombre de QR codes de l'export.
    pub total: Count,
}

/// Vrai si le texte est un export de Google Authenticator.
#[uniffi::export]
pub fn is_otp_export(text: SecretString) -> bool {
    keyforge_auth::is_migration(text.expose())
}

/// Lit un QR code d'export de Google Authenticator (`otpauth-migration://`).
#[uniffi::export]
pub fn read_otp_export(text: SecretString) -> Result<OtpExport> {
    let count = |value: u32| usize::try_from(value).unwrap_or(usize::MAX);
    Ok(contain(|| {
        let export = keyforge_auth::parse_migration(text.expose())?;
        let skipped = export.skipped.into_iter().map(|entry| SkippedOtp {
            issuer: entry.issuer,
            account: entry.account,
            reason: AuthError::to_string(&entry.reason),
        });
        Ok(OtpExport {
            entries: export.entries.iter().map(OtpDetails::from).collect(),
            skipped: skipped.collect(),
            batch: export.batch_id,
            index: count(export.batch_index),
            total: count(export.batch_size),
        })
    })?)
}

/// Lit une liste de codes de secours collée depuis un site : un code par ligne.
#[uniffi::export]
pub fn read_recovery_codes(text: SecretString) -> Result<Vec<crate::items::RecoveryCode>> {
    Ok(contain(|| Ok(keyforge_auth::parse_list(text.expose())?))?)
}
