//! Imports et exports de formats tiers, et formats historiques de KeyForge.
//!
//! - **KeyForge 1** ([`decode_vault_v1`], [`open_backup_v1`]) : la
//!   migration sans perte des utilisateurs de l'app Swift, et l'écriture de sauvegardes
//!   qu'elle sait relire ([`encode_backup_v1`]) ;
//! - **imports** ([`import`]) : CSV de Mots de passe d'Apple, Chrome, Edge, Firefox,
//!   Bitwarden, 1Password et Dashlane, JSON de Bitwarden et de KeyForge ; tout autre CSV en
//!   désignant ses colonnes ([`import_csv_with`]) ;
//! - **exports en clair** ([`export_plaintext_csv`], [`export_plaintext_json`]).
//!
//! Un import n'écrit rien : il rend des entrées valides et un rapport. Il ne panique pas,
//! quels que soient les octets reçus, et ses tailles sont bornées ([`ImportLimits`]). Une
//! donnée qui n'a pas de place dans KeyForge est gardée dans un champ libre et signalée ;
//! seules sont laissées de côté les données internes à l'app d'origine (identifiants
//! techniques, date de dernière utilisation, mode de correspondance des sites).

mod bitwarden;
mod date;
mod draft;
mod error;
mod flatten;
mod legacy;
mod plaintext;
mod raw;
mod report;
mod table;
mod wipe;

pub use error::{FormatError, Result};
pub use legacy::{
    BackupV1, DeletionV1, ItemV1, VaultV1, decode_vault_v1, encode_backup_v1, is_backup_v1,
    is_sealed_vault_v1, open_backup_v1,
};
pub use plaintext::{PlaintextCsv, export_plaintext_csv, export_plaintext_json};
pub use report::{
    Duplicate, IgnoreReason, Ignored, Import, ImportLimits, ImportReport, Notice, NoticeKind, Source, Target,
};
pub use table::{ColumnMap, csv_headers, import_csv_with};

/// Le texte d'un fichier à importer : taille bornée, UTF-8, sans marque d'ordre des octets.
pub(crate) fn text_of(data: &[u8]) -> Result<&str> {
    if data.len() > ImportLimits::FILE {
        return Err(FormatError::TooLarge);
    }
    let text = core::str::from_utf8(data).map_err(|_| FormatError::Encoding)?;
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(text))
}

/// Reconnaît le format d'un fichier à son contenu, sans regarder son nom.
///
/// [`FormatError::Unrecognized`] : aucun format connu ; si c'est un CSV, [`csv_headers`] et
/// [`import_csv_with`] peuvent encore le lire.
pub fn detect(data: &[u8]) -> Result<Source> {
    let text = text_of(data)?;
    recognize(text).map(|(source, _)| source)
}

fn recognize(text: &str) -> Result<(Source, Option<table::Layout>)> {
    let source = match text.trim_start().as_bytes().first() {
        // Une sauvegarde peut suivre un texte qui commence par un crochet (« [Sauvegarde] »).
        // Un vrai JSON passe avant : une note peut citer une sauvegarde.
        Some(b'{' | b'[') if is_backup_v1(text) && !raw::is_json(text) => Source::KeyForge1Backup,
        Some(b'{') => {
            let mut object = raw::Object::parse(text).ok_or(FormatError::Malformed("JSON"))?;
            if bitwarden::matches(&object) && !object.contains("format") {
                Source::BitwardenJson
            } else if plaintext::matches_json(&mut object) {
                Source::KeyForgeJson
            } else if object.contains("items") {
                // Le nom du format vient d'être vérifié et retiré ; `decode_vault_v1` le relit.
                Source::KeyForge1Vault
            } else {
                return Err(FormatError::Unrecognized);
            }
        }
        _ if is_sealed_vault_v1(text.as_bytes()) => Source::KeyForge1Vault,
        Some(b'[') if !text.trim_start().starts_with("[[BROCOLIS") => Source::KeyForge1Vault,
        _ => match table::detect(text) {
            Some(layout) => return Ok((layout.source, Some(layout))),
            None if is_backup_v1(text) => Source::KeyForge1Backup,
            None => return Err(FormatError::Unrecognized),
        },
    };
    Ok((source, None))
}

/// Reconnaît un fichier et l'importe. Rien n'est écrit : à l'appelant de montrer le rapport,
/// de demander confirmation et d'enregistrer.
///
/// Une sauvegarde de KeyForge 1 demande sa phrase ([`FormatError::PhraseRequired`], voir
/// [`open_backup_v1`]) et un coffre scellé sa clé ([`FormatError::KeyRequired`], voir
/// [`decode_vault_v1`]).
pub fn import(data: &[u8], target: &Target) -> Result<Import> {
    let text = text_of(data)?;
    match recognize(text)? {
        (_, Some(layout)) => table::import_csv(text, &layout, target),
        (Source::BitwardenJson, _) => bitwarden::import(text, target),
        (Source::KeyForgeJson, _) => plaintext::import_json(text, target),
        (Source::KeyForge1Vault, _) => decode_vault_v1(text.as_bytes(), None)?.into_import(target),
        (Source::KeyForge1Backup, _) => Err(FormatError::PhraseRequired),
        _ => Err(FormatError::Unrecognized),
    }
}
