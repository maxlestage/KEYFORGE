//! D'une ligne de CSV à une entrée.

use super::columns::{ColumnMap, Layout, Role, guess_headers};
use super::reader::{Reader, Row};
use crate::date;
use crate::draft::Draft;
use crate::report::{Collector, IgnoreReason, Import, NoticeKind, Target};
use crate::wipe::SecretWriter;
use crate::{Result, text_of};
use keyforge_domain::{Login, Payload, SecureNote};

/// Le nom des colonnes d'un CSV quelconque (sa première ligne), pour demander à
/// l'utilisateur à quoi elles servent. [`ColumnMap::guess`] en fait une proposition.
pub fn csv_headers(data: &[u8]) -> Result<Vec<String>> {
    guess_headers(text_of(data)?).map(|(_, headers)| headers)
}

/// Importe un CSV quelconque, avec les colonnes désignées par l'utilisateur.
pub fn import_csv_with(data: &[u8], columns: &ColumnMap, target: &Target) -> Result<Import> {
    let text = text_of(data)?;
    import_csv(text, &columns.layout(text)?, target)
}

pub(crate) fn import_csv(text: &str, layout: &Layout, target: &Target) -> Result<Import> {
    let mut reader = Reader::new(text, layout.delimiter);
    let mut collector = Collector::new(layout.source);
    if layout.has_header {
        reader.next()?;
    }
    while let Some(row) = reader.next()? {
        let position = collector.next()?;
        if row.iter().all(|cell| cell.trim().is_empty()) {
            collector.ignore(position, IgnoreReason::Empty);
            continue;
        }
        read_row(&row, layout, target).finish(position, &mut collector)?;
    }
    Ok(collector.finish())
}

fn read_row(row: &Row<'_>, layout: &Layout, target: &Target) -> Draft {
    let cell = |wanted: Role| {
        layout.columns.iter().position(|(_, role)| *role == wanted).map_or("", |index| row.get(index))
    };
    let (title, username) = (cell(Role::Title), cell(Role::Username));
    let mut draft = Draft::new(target);
    draft.title(title.to_owned());

    let mut login = Login {
        username: draft.name("Identifiant", username.to_owned()),
        password: draft.secret("Mot de passe", cell(Role::Password).into()),
        otp: draft.otp(cell(Role::Otp).into(), title, username),
        ..Login::default()
    };
    draft.url(&mut login.urls, cell(Role::Url).to_owned());
    for url in split_urls(cell(Role::Urls)) {
        draft.url(&mut login.urls, url);
    }

    let mut is_note = false;
    let mut created = None;
    for (index, (name, role)) in layout.columns.iter().enumerate() {
        let value = row.get(index);
        if value.trim().is_empty() {
            continue;
        }
        match role {
            Role::Extra => draft.keep_extra(name, value.into(), true),
            Role::Folder => draft.folder(value.to_owned()),
            Role::Favorite => draft.favorite(is_true(value)),
            Role::Archived => draft.archived(is_true(value)),
            Role::Tags(separators) => value.split(*separators).for_each(|tag| draft.tag(tag)),
            Role::Kind => {
                is_note = value.eq_ignore_ascii_case("note");
                if !is_note && !value.eq_ignore_ascii_case("login") {
                    draft.keep_extra(name, value.into(), false);
                }
            }
            Role::Fields => custom_fields(value, &mut draft),
            Role::Created => match date::from_unix_millis(value) {
                Some(date) => created = Some(date.at),
                None => draft.keep_extra(name, value.into(), false),
            },
            Role::PasswordChanged => match date::from_unix_millis(value) {
                Some(date) => login.password_changed_at = Some(date.at),
                None => draft.keep_extra(name, value.into(), false),
            },
            Role::FormOrigin => {
                if value != cell(Role::Url) {
                    draft.keep_extra(name, value.into(), false);
                }
            }
            Role::Reprompt => {
                if is_true(value) {
                    draft.notice(NoticeKind::ReauthenticationNotImported);
                }
            }
            Role::Title
            | Role::Url
            | Role::Urls
            | Role::Username
            | Role::Password
            | Role::Otp
            | Role::Notes
            | Role::Ignored => {}
        }
    }
    // Une ligne plus longue que l'en-tête : des cellules sans nom, mais pas sans valeur.
    for index in layout.columns.len()..row.len() {
        draft.keep_extra(&format!("Colonne {}", index + 1), row.get(index).into(), true);
    }
    draft.dates(created, login.password_changed_at.max(created));

    let notes = cell(Role::Notes);
    let has_type = !cell(Role::Kind).is_empty();
    let no_login = login.username.is_empty()
        && login.password.is_empty()
        && login.urls.is_empty()
        && login.otp.is_none();
    if no_login && (is_note || (!has_type && !notes.trim().is_empty())) {
        let content = draft.long_text("Notes (suite)", notes.into());
        draft.payload(Payload::SecureNote(SecureNote { content }));
    } else {
        draft.notes(notes.into());
        draft.payload(Payload::Login(login));
    }
    draft
}

fn is_true(value: &str) -> bool {
    ["1", "true", "yes", "oui", "vrai"].iter().any(|word| value.trim().eq_ignore_ascii_case(word))
}

/// Les sites d'une cellule de Bitwarden, qui les joint par des virgules. Une virgule est
/// aussi permise dans une adresse : on ne coupe que devant ce qui ressemble à un schéma.
fn split_urls(cell: &str) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for part in cell.split(',') {
        let scheme = part.split_once("://").map(|(scheme, _)| scheme.trim());
        let starts = scheme.is_some_and(|s| {
            !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        });
        match urls.last_mut() {
            Some(last) if !starts => {
                last.push(',');
                last.push_str(part);
            }
            _ => urls.push(part.to_owned()),
        }
    }
    urls
}

/// Les champs de Bitwarden : `nom: valeur`, un par ligne. Une ligne sans deux-points est la
/// suite de la valeur précédente. Le CSV ne dit pas lesquels étaient masqués : tous le sont.
fn custom_fields(cell: &str, draft: &mut Draft) {
    // Un champ peut être un secret : un agrandissement ne doit pas en laisser de copie.
    let mut current: Option<(&str, SecretWriter)> = None;
    let writer = |text: &str| {
        let mut writer = SecretWriter::default();
        writer.push_str(text);
        writer
    };
    for line in cell.lines() {
        match (line.split_once(": "), &mut current) {
            (Some((name, value)), _) => {
                if let Some((name, value)) = current.replace((name, writer(value))) {
                    draft.keep(name, value.into_secret(), true);
                }
            }
            (None, Some((_, value))) => {
                value.push_str("\n");
                value.push_str(line);
            }
            (None, None) => current = Some(("Champ", writer(line))),
        }
    }
    if let Some((name, value)) = current {
        draft.keep(name, value.into_secret(), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_de_bitwarden() {
        assert_eq!(split_urls("https://a.fr"), ["https://a.fr"]);
        assert_eq!(split_urls("https://a.fr/x,y?z=1,https://b.fr"), ["https://a.fr/x,y?z=1", "https://b.fr"]);
        assert_eq!(split_urls("a.fr,androidapp://com.x"), ["a.fr", "androidapp://com.x"]);
        assert_eq!(split_urls(""), [""]);
    }
}
