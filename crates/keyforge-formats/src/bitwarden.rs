//! L'export JSON non chiffré de Bitwarden.

use crate::date;
use crate::draft::Draft;
use crate::raw::{List, Object, Taken};
use crate::report::{Collector, IgnoreReason, Import, NoticeKind, Source, Target};
use crate::{FormatError, Result};
use keyforge_domain::{Login, Millis, Payload, Payment, SecretString, SecureNote, SshKey};
use serde_json::value::RawValue;
use std::collections::{HashMap, HashSet};

/// Vrai si cet objet a la forme d'un export de Bitwarden.
pub(crate) fn matches(object: &Object<'_>) -> bool {
    object.contains("encrypted") && (object.contains("items") || object.contains("data"))
}

pub(crate) fn import(json: &str, target: &Target) -> Result<Import> {
    let mut object = Object::parse(json).ok_or(FormatError::Malformed("JSON de Bitwarden"))?;
    match object.take::<bool>("encrypted") {
        Taken::Found(false) => {}
        // `true`, ou autre chose : ne pas deviner.
        _ => return Err(FormatError::Encrypted),
    }
    let list = object.get::<List>("items").ok_or(FormatError::Malformed("liste des entrées"))?;
    if list.too_long {
        return Err(FormatError::TooManyRecords);
    }
    let folders = names(&mut object, "folders")?;
    let collections = names(&mut object, "collections")?;

    let mut collector = Collector::new(Source::BitwardenJson);
    for raw in list.values {
        let position = collector.next()?;
        match Object::parse(raw.get()) {
            Some(item) => {
                read_item(item, &folders, &collections, target)?.finish(position, &mut collector)?;
            }
            None => collector.ignore(position, IgnoreReason::Unreadable),
        }
    }
    Ok(collector.finish())
}

/// Les éléments d'une liste de l'export, aucun si elle manque. Trop longue, elle fait refuser
/// le fichier : la couper perdrait des données sans le dire.
fn elements<'a>(object: &mut Object<'a>, key: &str) -> Result<Vec<&'a RawValue>> {
    match object.get::<List>(key) {
        Some(list) if list.too_long => Err(FormatError::TooManyRecords),
        list => Ok(list.map(|list| list.values).unwrap_or_default()),
    }
}

/// Un texte. Une valeur d'un autre type (`1234`, `true`) est gardée telle qu'écrite : des
/// exports faits par d'autres outils en contiennent.
fn text(object: &mut Object<'_>, key: &str) -> SecretString {
    match object.take::<SecretString>(key) {
        Taken::Missing => SecretString::default(),
        Taken::Found(text) => text,
        Taken::Unexpected(raw) => raw.into(),
    }
}

/// Le nom de chaque dossier ou collection, par identifiant.
fn names(object: &mut Object<'_>, key: &str) -> Result<HashMap<String, String>> {
    let entries = elements(object, key)?.into_iter().filter_map(|raw| {
        let mut entry = Object::parse(raw.get())?;
        Some((entry.get("id")?, entry.get("name")?))
    });
    Ok(entries.collect())
}

fn read_item(
    mut object: Object<'_>,
    folders: &HashMap<String, String>,
    collections: &HashMap<String, String>,
    target: &Target,
) -> Result<Draft> {
    let mut draft = Draft::new(target);
    for internal in ["id", "organizationId", "object", "secureNote"] {
        object.discard(internal);
    }
    let title: String = object.get("name").unwrap_or_default();
    draft.title(title.clone());
    draft.favorite(object.get("favorite").unwrap_or(false));
    let notes: SecretString = object.get("notes").unwrap_or_default();

    match object.take::<String>("folderId") {
        Taken::Found(id) => match folders.get(&id) {
            Some(name) => draft.folder(name.clone()),
            None => draft.keep_extra("Dossier d'origine", id.into(), false),
        },
        Taken::Missing | Taken::Unexpected(_) => {}
    }
    let mut seen = HashSet::new();
    for id in elements(&mut object, "collectionIds")? {
        // Une collection citée mille fois ne compte qu'une fois.
        let name = serde_json::from_str::<String>(id.get()).ok().and_then(|id| collections.get(&id));
        if let Some(name) = name.filter(|name| seen.insert(*name)) {
            draft.tag(name);
        }
    }
    match object.take::<u8>("reprompt") {
        Taken::Missing | Taken::Found(0) => {}
        _ => draft.notice(NoticeKind::ReauthenticationNotImported),
    }
    let created = read_date(&mut object, "creationDate");
    let updated = read_date(&mut object, "revisionDate");
    draft.dates(created, updated);
    draft.trashed_at(read_date(&mut object, "deletedDate"));

    let mut notes = Some(notes);
    let payload = match object.get::<u8>("type") {
        Some(1) => part(&mut object, "login", &mut draft, |part, draft| read_login(part, draft, &title))
            .transpose()?,
        Some(2) => None,
        Some(3) => part(&mut object, "card", &mut draft, read_card),
        Some(4) => {
            part(&mut object, "identity", &mut draft, read_identity);
            None
        }
        Some(5) => part(&mut object, "sshKey", &mut draft, read_ssh_key),
        // Un type à venir : une note, et tout son contenu dans un champ (plus bas).
        other => {
            if let Some(kind) = other {
                draft.keep_extra("Type d'origine", kind.to_string().into(), false);
            }
            None
        }
    };
    let payload = payload.unwrap_or_else(|| {
        let content = draft.long_text("Notes (suite)", notes.take().unwrap_or_default());
        Payload::SecureNote(SecureNote { content })
    });
    if let Some(notes) = notes {
        draft.notes(notes);
    }
    draft.payload(payload);

    read_fields(&mut object, &mut draft)?;
    read_history(&mut object, &mut draft)?;
    keep_rest(object, &mut draft, "Données supplémentaires (JSON)");
    Ok(draft)
}

/// Lit la partie propre au type de l'entrée ; ce qu'elle contient d'inconnu est gardé.
fn part<T>(
    object: &mut Object<'_>,
    key: &str,
    draft: &mut Draft,
    read: impl FnOnce(&mut Object<'_>, &mut Draft) -> T,
) -> Option<T> {
    let mut part = object.get::<Object<'_>>(key)?;
    let value = read(&mut part, draft);
    keep_rest(part, draft, "Données supplémentaires du contenu (JSON)");
    Some(value)
}

fn keep_rest(object: Object<'_>, draft: &mut Draft, label: &str) {
    if let Some(rest) = object.rest() {
        draft.keep_extra(label, rest, true);
    }
}

fn read_date(object: &mut Object<'_>, key: &str) -> Option<Millis> {
    object.get_map(key, |text: String| date::parse_iso8601(&text)).map(|date| date.at)
}

fn read_login(part: &mut Object<'_>, draft: &mut Draft, title: &str) -> Result<Payload> {
    let username: String = part.get("username").unwrap_or_default();
    let otp = part.get::<SecretString>("totp").and_then(|text| draft.otp(text, title, &username));
    let mut login = Login {
        username: draft.name("Identifiant", username),
        password: draft.secret("Mot de passe", part.get("password").unwrap_or_default()),
        otp,
        ..Login::default()
    };
    for raw in elements(part, "uris")? {
        let Some(mut site) = Object::parse(raw.get()) else {
            match serde_json::from_str::<String>(raw.get()) {
                Ok(uri) => draft.url(&mut login.urls, uri),
                Err(_) => draft.keep_extra("Site (JSON)", raw.get().into(), false),
            }
            continue;
        };
        if let Some(uri) = site.get::<String>("uri") {
            draft.url(&mut login.urls, uri);
        }
        // Des réglages internes de Bitwarden, pas des données.
        for internal in ["match", "uriChecksum"] {
            site.discard(internal);
        }
        keep_rest(site, draft, "Site (JSON)");
    }
    // Bitwarden répète le premier site dans `uri`.
    if let Some(uri) = part.get::<String>("uri").filter(|uri| !login.urls.contains(uri)) {
        draft.url(&mut login.urls, uri);
    }
    if let Some(date) = read_date(part, "passwordRevisionDate") {
        login.password_changed_at = Some(date);
    }
    for raw in elements(part, "fido2Credentials")? {
        draft.keep("Passkey de Bitwarden (JSON)", raw.get().into(), true);
        draft.notice(NoticeKind::PasskeyKeptInField);
    }
    Ok(Payload::Login(login))
}

fn read_card(part: &mut Object<'_>, draft: &mut Draft) -> Payload {
    let mut card = Payment {
        holder: draft.name("Titulaire", part.get("cardholderName").unwrap_or_default()),
        number: draft.short_secret("Numéro", part.get("number").unwrap_or_default()),
        security_code: draft.short_secret("Cryptogramme", part.get("code").unwrap_or_default()),
        ..Payment::default()
    };
    if let Some(month) = part.get::<String>("expMonth").filter(|text| !text.is_empty()) {
        match month.trim().parse::<u8>() {
            Ok(value @ 1..=12) => card.expiry_month = value,
            _ => draft.keep_extra("Mois d'expiration", month.into(), false),
        }
    }
    if let Some(year) = part.get::<String>("expYear").filter(|text| !text.is_empty()) {
        match year.trim().parse::<u16>() {
            Ok(value @ 0..=99) => card.expiry_year = 2000 + value,
            Ok(value @ 1970..=9999) => card.expiry_year = value,
            _ => draft.keep_extra("Année d'expiration", year.into(), false),
        }
    }
    if let Some(brand) = part.get::<String>("brand").filter(|text| !text.is_empty()) {
        draft.keep("Réseau", brand.into(), false);
    }
    Payload::Payment(card)
}

/// Une identité devient une note structurée : un champ par ligne, les numéros masqués.
fn read_identity(part: &mut Object<'_>, draft: &mut Draft) {
    const FIELDS: [(&str, &str, bool); 18] = [
        ("title", "Civilité", false),
        ("firstName", "Prénom", false),
        ("middleName", "Deuxième prénom", false),
        ("lastName", "Nom", false),
        ("username", "Identifiant", false),
        ("company", "Société", false),
        ("email", "Adresse e-mail", false),
        ("phone", "Téléphone", false),
        ("address1", "Adresse", false),
        ("address2", "Adresse (2)", false),
        ("address3", "Adresse (3)", false),
        ("postalCode", "Code postal", false),
        ("city", "Ville", false),
        ("state", "Région", false),
        ("country", "Pays", false),
        ("ssn", "Numéro de sécurité sociale", true),
        ("passportNumber", "Numéro de passeport", true),
        ("licenseNumber", "Numéro de permis", true),
    ];
    for (key, label, hidden) in FIELDS {
        if let Some(value) = part.get::<SecretString>(key).filter(|value| !value.is_empty()) {
            draft.keep(label, value, hidden);
        }
    }
}

fn read_ssh_key(part: &mut Object<'_>, draft: &mut Draft) -> Payload {
    let public_key: SecretString = part.get("publicKey").unwrap_or_default();
    let algorithm = public_key.expose().split_whitespace().next().unwrap_or("").to_owned();
    Payload::SshKey(SshKey {
        algorithm: draft.name("Algorithme", algorithm),
        public_key: draft.secret("Clé publique", public_key).expose().to_owned(),
        private_key: draft.secret("Clé privée", part.get("privateKey").unwrap_or_default()),
        passphrase: SecretString::default(),
        fingerprint: draft.name("Empreinte", part.get("keyFingerprint").unwrap_or_default()),
    })
}

/// Les champs personnalisés : texte (0), masqué (1), booléen (2), lié (3).
fn read_fields(object: &mut Object<'_>, draft: &mut Draft) -> Result<()> {
    for raw in elements(object, "fields")? {
        let Some(mut field) = Object::parse(raw.get()) else {
            draft.keep_extra("Champ (JSON)", raw.get().into(), true);
            continue;
        };
        let (name, value) = (text(&mut field, "name"), text(&mut field, "value"));
        let name = name.expose();
        let hidden = field.get::<u8>("type") == Some(1);
        match field.get::<u32>("linkedId") {
            // Un champ lié n'a pas de valeur : il renvoie à l'identifiant ou au mot de passe.
            Some(linked) if value.is_empty() => {
                draft.keep(name, format!("[lié au champ {linked} de Bitwarden]").into(), false);
            }
            _ => draft.keep(name, value, hidden),
        }
        keep_rest(field, draft, "Données supplémentaires du champ (JSON)");
    }
    Ok(())
}

fn read_history(object: &mut Object<'_>, draft: &mut Draft) -> Result<()> {
    for raw in elements(object, "passwordHistory")? {
        let Some(mut entry) = Object::parse(raw.get()) else {
            draft.keep_extra("Ancien mot de passe (JSON)", raw.get().into(), true);
            continue;
        };
        let password = text(&mut entry, "password");
        let label = match read_date(&mut entry, "lastUsedDate") {
            Some(date) => format!("Ancien mot de passe ({})", date::format_iso8601(date)),
            None => "Ancien mot de passe".to_owned(),
        };
        draft.keep_extra(&label, password, true);
        keep_rest(entry, draft, "Ancien mot de passe (JSON)");
    }
    Ok(())
}
