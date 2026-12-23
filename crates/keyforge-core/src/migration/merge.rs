//! La fusion de `VaultMerge` (KeyForge 1), et la mémoire de ce qui a déjà été repris.

use crate::Result;
use crate::change::Change;
use keyforge_crypto::Sha256Hasher;
use keyforge_domain::{Id, Millis, Settings};
use keyforge_formats::{ItemV1, VaultV1};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// Ce que deviennent les versions d'une entrée.
#[derive(Debug)]
pub(super) struct Fate<'v> {
    /// L'entrée (`None` : sans identifiant lisible, donc sans autre version).
    pub(super) id: Option<Id>,
    /// Ses versions. La première est la plus récente ; à dates égales, celle de l'appareil.
    pub(super) versions: Vec<&'v ItemV1>,
    /// Quand elle a été supprimée, si c'est après sa dernière modification.
    pub(super) deleted: Option<Millis>,
}

/// Fusionne deux coffres comme `VaultMerge.merge` : entrée par entrée, la plus récemment modifiée
/// l'emporte ; supprimée après sa dernière modification, elle disparaît ; modifiée après sa
/// suppression, elle revient.
pub(super) fn merge<'v>(local: &'v VaultV1, cloud: &'v VaultV1) -> Vec<Fate<'v>> {
    let mut fates: Vec<Fate<'v>> = Vec::new();
    let mut known: HashMap<Id, usize> = HashMap::new();
    let mut slot = |fates: &mut Vec<Fate<'v>>, id: Option<Id>| {
        let at = id.and_then(|id| known.get(&id).copied()).unwrap_or(fates.len());
        if at == fates.len() {
            fates.push(Fate { id, versions: Vec::new(), deleted: None });
            known.extend(id.map(|id| (id, at)));
        }
        at
    };
    for item in local.items.iter().chain(&cloud.items) {
        let at = slot(&mut fates, item.id);
        if let Some(fate) = fates.get_mut(at) {
            fate.versions.push(item);
        }
    }
    for deletion in local.deleted.iter().chain(&cloud.deleted) {
        let at = slot(&mut fates, Some(deletion.id));
        if let Some(fate) = fates.get_mut(at) {
            fate.deleted = fate.deleted.max(Some(deletion.at));
        }
    }
    for fate in &mut fates {
        // Le tri est stable : à égalité, l'ordre de lecture.
        fate.versions.sort_by_key(|version| core::cmp::Reverse(version.updated_at));
        // Une version dont la date est illisible n'est jamais tenue pour supprimée.
        let latest = fate.versions.iter().map(|version| version.updated_at.unwrap_or(Millis(u64::MAX))).max();
        fate.deleted = fate.deleted.filter(|at| latest.is_none_or(|latest| *at >= latest));
    }
    fates
}

/// Le nom de cette mémoire parmi les réglages.
const SEEN: &str = "v1_seen";

/// Combien d'empreintes sont gardées. Un coffre de KeyForge 1 scellé en demandait au plus un
/// millier ; au-delà, les plus anciennes partent, et une reprise rejouée pourrait faire revenir une
/// entrée effacée depuis.
const SEEN_MAX: usize = 40_000;

/// Retire cette mémoire de réglages, et la rend : elle ne vaut que pour cette base. Une sauvegarde ne
/// l'emporte pas, une restauration n'y touche pas.
pub(crate) fn take_memory(values: &mut Map<String, Value>) -> Option<(String, Value)> {
    values.remove_entry(SEEN)
}

/// Les versions déjà reprises : de courtes empreintes, bout à bout, en hexadécimal.
///
/// Elles ne valent que pour la base qui les a écrites. Des réglages restaurés ailleurs, sans les
/// entrées, feraient passer pour effacé ce qui n'a jamais été repris.
pub(super) struct Seen {
    database: Id,
    order: Vec<u64>,
    known: HashSet<u64>,
    loaded: usize,
}

impl Seen {
    pub(super) fn load(settings: &Map<String, Value>, database: Id) -> Self {
        let text = settings.get(SEEN).and_then(Value::as_str).unwrap_or_default();
        let tokens = text.strip_prefix(&database.to_string()).unwrap_or_default().as_bytes().chunks(16);
        let tokens = tokens.filter_map(|token| core::str::from_utf8(token).ok());
        let order: Vec<u64> = tokens.filter_map(|token| u64::from_str_radix(token, 16).ok()).collect();
        Seen { database, known: order.iter().copied().collect(), loaded: order.len(), order }
    }

    pub(super) fn contains(&self, token: u64) -> bool {
        self.known.contains(&token)
    }

    /// Vrai si cette empreinte est nouvelle.
    pub(super) fn insert(&mut self, token: u64) -> bool {
        let new = self.known.insert(token);
        if new {
            self.order.push(token);
        }
        new
    }

    pub(super) fn changed(&self) -> bool {
        self.order.len() != self.loaded
    }

    pub(super) fn store(&self, change: &mut Change<'_, '_>) -> Result<()> {
        let kept = self.order.iter().skip(self.order.len().saturating_sub(SEEN_MAX));
        let mut text = self.database.to_string();
        text.extend(kept.map(|token| format!("{token:016x}")));
        let settings = change.tx.get::<Settings>(Settings::ID)?;
        let mut values = settings.map(|settings| settings.values).unwrap_or_default();
        values.insert(SEEN.to_owned(), text.into());
        change.put_settings(values)
    }
}

/// L'empreinte d'une version : la même entrée au même contenu et à la même date, d'où qu'elle
/// vienne.
pub(super) fn version_token(item: &ItemV1) -> u64 {
    let dates = [item.created_at, item.updated_at].map(|at| at.map_or(u64::MAX, |at| at.0).to_be_bytes());
    let id = item.id.map_or([0; 16], |id| *id.as_bytes());
    let favorite = [u8::from(item.favorite)];
    let mut fields = vec![
        &b"version"[..],
        &id,
        &dates[0],
        &dates[1],
        &favorite,
        item.title.as_bytes(),
        item.username.as_bytes(),
        item.website.as_bytes(),
        item.password.expose().as_bytes(),
        item.notes.expose().as_bytes(),
        item.totp.as_ref().map_or(&b""[..], |totp| totp.expose().as_bytes()),
    ];
    for field in &item.leftovers {
        fields.extend([field.label.as_bytes(), field.value.expose().as_bytes()]);
    }
    token(&fields)
}

pub(super) fn deletion_token(id: Id, at: Millis) -> u64 {
    token(&[b"deletion", id.as_bytes(), &at.0.to_be_bytes()])
}

pub(super) fn text_token(text: &str) -> u64 {
    token(&[b"text", text.as_bytes()])
}

/// Les premiers octets d'un SHA-256, chaque champ précédé de sa longueur. Les réglages sont
/// chiffrés comme le reste du coffre.
fn token(fields: &[&[u8]]) -> u64 {
    let mut hasher = Sha256Hasher::new();
    for field in fields {
        hasher.update(&(field.len() as u64).to_be_bytes());
        hasher.update(field);
    }
    let digest = hasher.finalize();
    digest.first_chunk::<8>().map_or(0, |first| u64::from_be_bytes(*first))
}
