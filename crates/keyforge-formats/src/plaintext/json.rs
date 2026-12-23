//! L'export JSON de KeyForge : tout le contenu des entrées, sans perte.
//!
//! ```json
//! {"format": "keyforge-export", "version": 1, "encrypted": false,
//!  "exported_at": 1798761600000, "vaults": […], "items": […]}
//! ```

use crate::raw::{List, Object, Taken};
use crate::report::{Collector, IgnoreReason, Import, NoticeKind, Source, Target, to_secret_json};
use crate::{FormatError, Result};
use keyforge_domain::{Item, Millis, SecretString, Vault};
use serde::Serialize;
use std::collections::HashSet;

const FORMAT: &str = "keyforge-export";
const VERSION: u64 = 1;

/// Écrit les coffres et les entrées **en clair**, au complet : tous les types, champs,
/// étiquettes, dates et identifiants. Seul le contenu des fichiers joints n'y est pas.
pub fn export_plaintext_json(vaults: &[Vault], items: &[Item], now: Millis) -> Result<SecretString> {
    #[derive(Serialize)]
    struct Export<'a> {
        format: &'a str,
        version: u64,
        encrypted: bool,
        exported_at: Millis,
        vaults: &'a [Vault],
        items: &'a [Item],
    }
    to_secret_json(&Export {
        format: FORMAT,
        version: VERSION,
        encrypted: false,
        exported_at: now,
        vaults,
        items,
    })
}

pub(crate) fn matches(object: &mut Object<'_>) -> bool {
    matches!(object.take::<String>("format"), Taken::Found(name) if name == FORMAT)
}

/// Relit un export. Les identifiants et les coffres sont ceux du fichier ; une entrée dont
/// le coffre n'y est pas va dans celui de `target`.
pub(crate) fn import(json: &str, target: &Target) -> Result<Import> {
    let mut object = Object::parse(json).ok_or(FormatError::Malformed("export JSON"))?;
    if !matches!(object.take::<u64>("version"), Taken::Found(VERSION)) {
        return Err(FormatError::UnsupportedVersion);
    }
    let Taken::Found(list) = object.take::<List>("items") else {
        return Err(FormatError::Malformed("liste des entrées"));
    };
    if list.too_long {
        return Err(FormatError::TooManyRecords);
    }

    let mut known = HashSet::new();
    let mut vaults = Vec::new();
    for raw in object.get::<List>("vaults").map(|list| list.values).unwrap_or_default() {
        let vault = serde_json::from_str::<Vault>(raw.get()).ok().filter(|vault| vault.validate().is_ok());
        // Un coffre illisible n'emporte pas ses entrées : elles iront dans celui de `target`.
        vaults.extend(vault.filter(|vault| known.insert(vault.id)));
    }

    let mut collector = Collector::new(Source::KeyForgeJson).with_vaults(vaults);
    for raw in list.values {
        let position = collector.next()?;
        let Ok(mut item) = serde_json::from_str::<Item>(raw.get()) else {
            collector.ignore(position, IgnoreReason::Unreadable);
            continue;
        };
        let mut notices = Vec::new();
        if !known.contains(&item.vault) {
            item.vault = target.vault;
            notices.push(NoticeKind::VaultReplaced);
        }
        collector.add(position, item, notices)?;
    }
    Ok(collector.finish())
}
