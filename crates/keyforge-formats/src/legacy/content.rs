//! Le contenu d'un coffre ou d'une sauvegarde de KeyForge 1.

use super::{MAX, compact, find_token};
use crate::date::{self, Bounded};
use crate::draft::Draft;
use crate::raw::{List, Object, Taken};
use crate::report::{Collector, Import, NoticeKind, Source, Target};
use crate::{FormatError, Result};
use keyforge_crypto::{SymmetricKey, brocolis};
use keyforge_domain::{CustomField, Id, Login, Millis, Payload, SecretString};

/// Le nom du format, écrit dans le contenu lui-même.
pub(super) const FORMAT: &str = "keyforge-vault";
/// Le début d'un coffre scellé.
const SEALED: &str = "[[BROCOLIS:v4:";
/// La dernière version de contenu écrite par KeyForge 1 (1 : sauvegarde, 2 : coffre).
const VERSION: u64 = 2;

/// Une entrée de KeyForge 1, telle qu'elle était écrite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemV1 {
    /// L'identifiant (`None` : absent ou illisible).
    pub id: Option<Id>,
    /// Le titre, parfois vide.
    pub title: String,
    /// L'identifiant de connexion.
    pub username: String,
    /// Le site.
    pub website: String,
    /// Le mot de passe, parfois vide (une entrée peut ne porter qu'un code).
    pub password: SecretString,
    /// Les notes.
    pub notes: SecretString,
    /// Le générateur de codes : un lien, un secret nu, ou n'importe quel texte saisi.
    pub totp: Option<SecretString>,
    /// Favori.
    pub favorite: bool,
    /// Création.
    pub created_at: Option<Millis>,
    /// Dernière modification.
    pub updated_at: Option<Millis>,
    /// Ce que l'entrée contenait d'illisible ou d'inconnu, tel qu'écrit (JSON).
    pub leftovers: Vec<CustomField>,
    /// Vrai si une date a dû être ramenée dans les bornes. L'original est dans `leftovers`.
    pub date_adjusted: bool,
}

/// La trace d'une entrée supprimée, gardée un an pour la synchronisation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeletionV1 {
    /// L'entrée.
    pub id: Id,
    /// Quand.
    pub at: Millis,
}

/// Le contenu d'un coffre ou d'une sauvegarde de KeyForge 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultV1 {
    /// Coffre ou sauvegarde.
    pub source: Source,
    /// Les entrées, dans l'ordre du fichier.
    pub items: Vec<ItemV1>,
    /// Les suppressions. Une trace illisible est oubliée : elle ne contient aucune donnée.
    pub deleted: Vec<DeletionV1>,
    /// La date d'une sauvegarde.
    pub exported_at: Option<Millis>,
    /// Ce qui n'est ni une entrée, ni une suppression, tel qu'écrit (JSON).
    pub unknown: Vec<SecretString>,
}

/// Vrai si ces octets sont un coffre scellé, qui demande sa clé.
pub fn is_sealed_vault_v1(data: &[u8]) -> bool {
    data.trim_ascii_start().starts_with(SEALED.as_bytes())
}

/// Lit le coffre de KeyForge 1 : scellé (avec sa clé), ou en clair (versions d'avant le
/// scellement). Le contenu est `{format, version, items, deleted}`, ou la simple liste des
/// entrées des premières versions.
pub fn decode_vault_v1(data: &[u8], key: Option<&SymmetricKey>) -> Result<VaultV1> {
    if data.len() > MAX {
        return Err(FormatError::TooLarge);
    }
    let text = core::str::from_utf8(data).map_err(|_| FormatError::Encoding)?;
    if !is_sealed_vault_v1(data) {
        return VaultV1::decode(text, Source::KeyForge1Vault);
    }
    let key = key.ok_or(FormatError::KeyRequired)?;
    let text = compact(text);
    let token = find_token(&text, SEALED).ok_or(FormatError::Malformed("coffre scellé"))?;
    VaultV1::decode(&brocolis::open_text(key, token)?, Source::KeyForge1Vault)
}

impl VaultV1 {
    /// Lit le JSON d'un coffre (dates en secondes depuis 2001) ou d'une sauvegarde (dates
    /// ISO 8601) : les deux écritures sont comprises partout.
    pub(super) fn decode(json: &str, source: Source) -> Result<Self> {
        let json = json.trim_start_matches('\u{FEFF}').trim();
        let mut vault = VaultV1 {
            source,
            items: Vec::new(),
            deleted: Vec::new(),
            exported_at: None,
            unknown: Vec::new(),
        };
        let list = if json.starts_with('{') {
            vault.decode_header(json)?
        } else {
            serde_json::from_str::<List>(json).map_err(|_| FormatError::Malformed("liste des entrées"))?
        };
        if list.too_long {
            return Err(FormatError::TooManyRecords);
        }
        for raw in &list.values {
            match Object::parse(raw.get()) {
                Some(object) => vault.items.push(ItemV1::decode(object)),
                None => vault.unknown.push(raw.get().into()),
            }
        }
        if vault.items.is_empty() && !list.values.is_empty() {
            // Une liste sans une seule entrée n'est pas un coffre abîmé, c'est autre chose.
            return Err(FormatError::Unrecognized);
        }
        Ok(vault)
    }

    fn decode_header<'a>(&mut self, json: &'a str) -> Result<List<'a>> {
        let mut object = Object::parse(json).ok_or(FormatError::Malformed("contenu du coffre"))?;
        match object.take::<String>("format") {
            Taken::Missing => {}
            Taken::Found(name) if name == FORMAT => {}
            _ => return Err(FormatError::Unrecognized),
        }
        match object.take::<u64>("version") {
            Taken::Missing | Taken::Found(..=VERSION) => {}
            _ => return Err(FormatError::UnsupportedVersion),
        }
        let Taken::Found(list) = object.take::<List>("items") else {
            return Err(FormatError::Malformed("liste des entrées"));
        };
        self.exported_at = match object.take::<&serde_json::value::RawValue>("exportedAt") {
            Taken::Found(raw) => read_date(raw.get()).map(|date| date.at),
            _ => None,
        };
        if let Taken::Found(raw) = object.take::<&serde_json::value::RawValue>("deleted") {
            let entries = Object::parse_large(raw.get(), List::MAX).map(Object::into_entries);
            for (id, date) in entries.unwrap_or_default() {
                if let (Some(id), Some(at)) = (Id::parse(&id), read_date(date.get())) {
                    self.deleted.push(DeletionV1 { id, at: at.at });
                }
            }
        }
        self.unknown.extend(object.rest());
        Ok(list)
    }

    /// Convertit le contenu en entrées du domaine, sous les mêmes identifiants. Toutes les
    /// entrées y sont, même vides ; ce qui n'a pas de place est dans un champ libre, et ce
    /// qui n'est pas une entrée dans une note.
    pub fn into_import(self, target: &Target) -> Result<Import> {
        let mut collector = Collector::new(self.source);
        for item in self.items {
            let position = collector.next()?;
            let mut draft = Draft::new(target);
            item.fill(&mut draft);
            draft.finish(position, &mut collector)?;
        }
        for json in self.unknown {
            let position = collector.next()?;
            let mut draft = Draft::new(target);
            draft.title("Données de KeyForge 1 non reconnues".into());
            draft.notice(NoticeKind::UnknownDataKeptInNote);
            let content = draft.long_text("Suite", json);
            draft.payload(Payload::SecureNote(keyforge_domain::SecureNote { content }));
            draft.finish(position, &mut collector)?;
        }
        Ok(collector.finish())
    }
}

/// Une date : des secondes depuis 2001 (coffre) ou un texte ISO 8601 (sauvegarde).
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum DateV1 {
    Seconds(f64),
    Text(String),
}

fn read_date(raw: &str) -> Option<Bounded> {
    // Un tableau ou un objet n'est pas une date ; les lire pour le savoir coûterait plusieurs
    // fois leur taille en mémoire.
    if raw.starts_with(['[', '{']) {
        return None;
    }
    match serde_json::from_str(raw).ok()? {
        DateV1::Seconds(seconds) => Some(date::from_reference(seconds)),
        DateV1::Text(text) => date::parse_iso8601(&text),
    }
}

impl ItemV1 {
    fn decode(mut object: Object<'_>) -> Self {
        let mut item = ItemV1::default();
        item.id = match object.take::<&serde_json::value::RawValue>("id") {
            Taken::Found(raw) => {
                let id = serde_json::from_str::<String>(raw.get()).ok().and_then(|text| Id::parse(&text));
                if id.is_none() {
                    item.leftover("Identifiant d'origine", raw.get());
                }
                id
            }
            _ => None,
        };
        item.title = item.text(&mut object, "title", "Titre");
        item.username = item.text(&mut object, "username", "Identifiant");
        item.website = item.text(&mut object, "website", "Site");
        item.password = item.text(&mut object, "password", "Mot de passe");
        item.notes = item.text(&mut object, "notes", "Notes");
        item.totp = item.text::<Option<SecretString>>(&mut object, "totp", "Code de validation");
        item.favorite = item.text(&mut object, "isFavorite", "Favori");
        item.created_at = item.date(&mut object, "createdAt", "Création");
        item.updated_at = item.date(&mut object, "updatedAt", "Modification");
        if let Some(rest) = object.rest() {
            item.leftovers.push(CustomField {
                label: "Données supplémentaires (JSON)".into(),
                value: rest,
                hidden: true,
            });
        }
        item
    }

    fn leftover(&mut self, label: &str, raw: &str) {
        let label = format!("{label} (JSON)");
        self.leftovers.push(CustomField { label, value: raw.into(), hidden: true });
    }

    fn text<T: Default + serde::de::DeserializeOwned>(
        &mut self,
        object: &mut Object<'_>,
        key: &str,
        label: &str,
    ) -> T {
        match object.take(key) {
            Taken::Missing => T::default(),
            Taken::Found(value) => value,
            Taken::Unexpected(raw) => {
                self.leftover(label, raw);
                T::default()
            }
        }
    }

    fn date(&mut self, object: &mut Object<'_>, key: &str, label: &str) -> Option<Millis> {
        let raw = match object.take::<&serde_json::value::RawValue>(key) {
            Taken::Found(raw) => raw.get(),
            Taken::Unexpected(raw) => raw,
            Taken::Missing => return None,
        };
        match read_date(raw) {
            Some(Bounded { at, adjusted: false }) => Some(at),
            Some(Bounded { at, adjusted: true }) => {
                self.leftover(label, raw);
                self.date_adjusted = true;
                Some(at)
            }
            None => {
                self.leftover(label, raw);
                self.date_adjusted = true;
                None
            }
        }
    }

    fn fill(self, draft: &mut Draft) {
        draft.id(self.id);
        draft.title(self.title.clone());
        let otp = self.totp.and_then(|text| draft.otp(text, &self.title, &self.username));
        let mut login = Login { otp, ..Login::default() };
        login.username = draft.name("Identifiant", self.username);
        login.password = draft.secret("Mot de passe", self.password);
        draft.url(&mut login.urls, self.website);
        // KeyForge 1 ne datait pas le mot de passe : il a pu changer jusqu'à la dernière
        // modification de l'entrée. Sans cette borne, l'audit le dirait inchangé depuis la
        // création.
        if !self.date_adjusted && !login.password.is_empty() {
            login.password_changed_at = self.updated_at.filter(|at| Some(*at) > self.created_at);
        }
        draft.payload(Payload::Login(login));
        draft.notes(self.notes);
        draft.favorite(self.favorite);
        draft.dates(self.created_at, self.updated_at);
        if self.date_adjusted {
            draft.notice(NoticeKind::DateAdjusted);
        }
        for field in self.leftovers {
            draft.keep_extra(&field.label, field.value, field.hidden);
        }
    }
}
