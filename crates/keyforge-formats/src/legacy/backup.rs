//! La sauvegarde texte de KeyForge 1 : une clé aléatoire protégée par la phrase
//! (`[[BROCOLIS-CLE:v2:…]]`), puis le contenu scellé par cette clé (`[[BROCOLIS:v4:…]]`).
//! Le site et les apps Brocolis lisent le même format.

use super::content::{FORMAT, VaultV1};
use super::{MAX, compact, find_token};
use crate::date::format_iso8601;
use crate::flatten::flatten;
use crate::report::to_secret_json;
use crate::{FormatError, Result, Source};
use keyforge_crypto::SymmetricKey;
use keyforge_crypto::brocolis::{self, Cost};
use keyforge_domain::{Id, Item, Millis};
use serde::Serialize;

const KEY_V2: &str = "[[BROCOLIS-CLE:v2:";
const KEY_V1: &str = "[[BROCOLIS-CLE:v1:";
const TOKEN_V4: &str = "[[BROCOLIS:v4:";
const TOKEN_V1: &str = "[[BROCOLIS:v1:";

/// Vrai si le texte ressemble à une sauvegarde de KeyForge 1.
pub fn is_backup_v1(text: &str) -> bool {
    let text = compact(text);
    brocolis::has_protected_key(&text) && (text.contains(TOKEN_V4) || text.contains(TOKEN_V1))
}

/// Ouvre une sauvegarde de KeyForge 1, collée ou lue d'un fichier. Le texte peut contenir
/// autre chose autour, et des retours à la ligne dans les jetons.
///
/// Le calcul de la phrase demande la mémoire inscrite dans la sauvegarde, jusqu'à 1 Gio :
/// [`keyforge_crypto::brocolis::protected_key_cost`] la donne d'avance.
pub fn open_backup_v1(text: &str, phrase: &str) -> Result<VaultV1> {
    if text.len() > MAX {
        return Err(FormatError::TooLarge);
    }
    let text = compact(text);
    let protected = find_token(&text, KEY_V2)
        .or_else(|| find_token(&text, KEY_V1))
        .ok_or(FormatError::Malformed("clé protégée absente"))?;
    // Le contenu est cherché avant de calculer la phrase : inutile de faire attendre pour rien.
    let (token, is_v4) = match (find_token(&text, TOKEN_V4), find_token(&text, TOKEN_V1)) {
        (Some(token), _) => (token, true),
        (None, Some(token)) => (token, false),
        (None, None) => return Err(FormatError::Malformed("contenu chiffré absent")),
    };
    let key = brocolis::unprotect_key(protected, phrase)?;
    let json =
        if is_v4 { brocolis::open_text(&key, token)? } else { brocolis::open_legacy_text(&key, token)? };
    VaultV1::decode(&json, Source::KeyForge1Backup)
}

/// Une sauvegarde lisible par KeyForge 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupV1 {
    /// Le texte à garder : deux jetons chiffrés, un par ligne.
    pub text: String,
    /// Les entrées que KeyForge 1 ne sait pas représenter entièrement : ce qui lui manque
    /// (autres sites, champs, étiquettes, clés, cartes…) est écrit en clair dans les notes
    /// de l'entrée, à l'intérieur du chiffré.
    pub flattened: Vec<Id>,
}

/// Écrit une sauvegarde au format de KeyForge 1, pour les anciennes apps et le site. Toutes
/// les entrées reçues sont écrites, y compris archivées ou à la corbeille : à l'appelant de
/// choisir. Les dates y sont à la seconde.
///
/// Le format ne contient que 200 Kio de texte : au-delà, [`FormatError::TooLarge`].
pub fn encode_backup_v1(items: &[Item], phrase: &str, cost: Cost, now: Millis) -> Result<BackupV1> {
    /// L'ordre des champs est celui de l'app (`sortedKeys`).
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Payload<'a> {
        exported_at: String,
        format: &'a str,
        items: Vec<Entry<'a>>,
        version: u8,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Entry<'a> {
        created_at: String,
        id: String,
        is_favorite: bool,
        notes: &'a str,
        password: &'a str,
        title: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        totp: Option<&'a str>,
        updated_at: String,
        username: &'a str,
        website: &'a str,
    }

    let flat: Vec<_> = items.iter().map(flatten).collect();
    let entries = items.iter().zip(&flat).map(|(item, flat)| Entry {
        created_at: format_iso8601(item.created_at),
        id: item.id.to_string().to_uppercase(),
        is_favorite: item.favorite,
        notes: flat.notes.expose(),
        password: flat.password.expose(),
        title: &item.title,
        totp: flat.otp.map(|otp| otp.expose()),
        updated_at: format_iso8601(item.updated_at),
        username: flat.username,
        website: flat.url,
    });
    let payload =
        Payload { exported_at: format_iso8601(now), format: FORMAT, items: entries.collect(), version: 1 };
    let json = to_secret_json(&payload)?;

    let key = SymmetricKey::random();
    // Le contenu d'abord : trop grand, il est refusé avant le long calcul de la phrase.
    let token = brocolis::seal_text(&key, json.expose()).map_err(|error| match error {
        keyforge_crypto::CryptoError::TooLarge => FormatError::TooLarge,
        other => other.into(),
    })?;
    let protected = brocolis::protect_key(&key, phrase, cost)?;
    let flattened = items.iter().zip(&flat).filter(|(_, flat)| flat.flattened).map(|(item, _)| item.id);
    Ok(BackupV1 { text: format!("{protected}\n{token}\n"), flattened: flattened.collect() })
}
