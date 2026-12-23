//! Comparer une entrée relue à ce que KeyForge 1 contenait, sans se fier à la conversion.

use keyforge_auth::Otp;
use keyforge_domain::{Item, Limits, Payload, SecretString};
use keyforge_formats::ItemV1;
use zeroize::Zeroizing;

/// Vrai si chaque texte de `source` est dans l'entrée : à sa place, ou dans ses notes et ses champs
/// libres.
pub(super) fn carries(item: &Item, source: &ItemV1) -> bool {
    let Payload::Login(login) = &item.payload else { return false };
    let blank = |text: &str| text.trim().is_empty();
    let elsewhere = |text: &str| holds(item, text);
    let totp = source.totp.as_ref().map(SecretString::expose).unwrap_or_default();

    // Un titre, un site ou un code fait d'espaces ne dit rien ; un mot de passe, si.
    (blank(&source.title) || item.title == source.title || elsewhere(&source.title))
        && (login.username == source.username || elsewhere(&source.username))
        && (login.password == source.password || elsewhere(source.password.expose()))
        && (blank(&source.website) || login.urls.contains(&source.website) || elsewhere(&source.website))
        && notes_kept(item, source.notes.expose())
        && (blank(totp) || same_code(login.otp.as_ref(), totp) || elsewhere(totp))
        && source.leftovers.iter().all(|field| elsewhere(field.value.expose()))
}

/// Vrai si l'entrée dit exactement la même chose que `source`, chaque texte à sa place : garder cette
/// version n'apprendrait rien.
pub(super) fn same(item: &Item, source: &ItemV1) -> bool {
    let Payload::Login(login) = &item.payload else { return false };
    let site = login.urls.first().map(String::as_str).unwrap_or_default();
    let same_totp = match &source.totp {
        Some(totp) => same_code(login.otp.as_ref(), totp.expose()),
        None => login.otp.is_none(),
    };
    item.title == source.title
        && login.username == source.username
        && login.password == source.password
        && site == source.website
        && item.notes == source.notes
        && same_totp
        && source.leftovers.is_empty()
}

/// Vrai si l'état et les dates lisibles sont ceux de `source`.
pub(super) fn same_state(item: &Item, source: &ItemV1) -> bool {
    item.favorite == source.favorite
        && source.updated_at.is_none_or(|at| item.updated_at == at)
        && source.created_at.is_none_or(|at| item.created_at <= at)
}

/// Vrai si une note est exactement ce texte, suite comprise.
pub(super) fn is_note_of(item: &Item, text: &str) -> bool {
    matches!(&item.payload, Payload::SecureNote(note) if joined(&note.content, item).as_str() == text)
}

/// Des notes trop longues sont coupées : le début à sa place, la suite dans les champs.
fn notes_kept(item: &Item, notes: &str) -> bool {
    match notes.strip_prefix(item.notes.expose()) {
        Some("") => true,
        Some(rest) => joined(&SecretString::default(), item).contains(rest),
        None => false,
    }
}

/// Vrai si un champ libre a exactement cette valeur. Un texte trop long pour un champ est découpé,
/// dans l'ordre.
fn holds(item: &Item, text: &str) -> bool {
    item.fields.iter().any(|field| field.value.expose() == text)
        || (text.len() > Limits::SECRET && joined(&SecretString::default(), item).contains(text))
}

/// Un texte et les champs libres, bout à bout.
fn joined(head: &SecretString, item: &Item) -> Zeroizing<String> {
    let size = head.len() + item.fields.iter().map(|field| field.value.len()).sum::<usize>();
    let mut whole = Zeroizing::new(String::with_capacity(size));
    whole.push_str(head.expose());
    item.fields.iter().for_each(|field| whole.push_str(field.value.expose()));
    whole
}

/// Vrai si les deux donnent les mêmes codes : un secret nu est devenu un lien complet.
fn same_code(kept: Option<&SecretString>, source: &str) -> bool {
    let Some(kept) = kept else { return false };
    if kept.expose() == source {
        return true;
    }
    match (Otp::parse(kept.expose()), Otp::parse(source)) {
        (Ok(kept), Ok(source)) => {
            kept.secret() == source.secret()
                && (kept.algorithm(), kept.format(), kept.kind())
                    == (source.algorithm(), source.format(), source.kind())
        }
        _ => false,
    }
}
