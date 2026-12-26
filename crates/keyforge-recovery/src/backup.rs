use crate::format;
use crate::references::{Linked, document_file, find_dangling, project};
use crate::{Dangling, RecoveryError, Result};
use keyforge_domain::{
    Contact, FileRecord, Id, Identity, Item, KeyMaterial, Millis, Project, Record, RecordKind, Revision,
    SecretBytes, Vault,
};
use keyforge_files::safe_file_name;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Les réglages, tels que `keyforge-core` les connaît : un objet JSON, sans secret.
pub type Settings = serde_json::Map<String, serde_json::Value>;

/// Tout ce qu'une sauvegarde peut contenir.
///
/// Les sessions de partage et le journal n'en font pas partie : remettre en service un
/// ancien état de cliquet ferait resservir des clés de message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Backup {
    /// Les coffres.
    pub vaults: Vec<Vault>,
    /// Les entrées.
    pub items: Vec<Item>,
    /// Les versions passées (mode « archive »).
    pub revisions: Vec<Revision>,
    /// Les identités.
    pub identities: Vec<Identity>,
    /// Leurs clés privées.
    pub keys: Vec<KeyMaterial>,
    /// Les contacts.
    pub contacts: Vec<Contact>,
    /// Les projets de développement.
    pub projects: Vec<Project>,
    /// Les réglages ; vide : aucun.
    pub settings: Settings,
    /// Les fichiers. Leur clé n'est jamais écrite dans la sauvegarde : elle ne protège que
    /// l'exemplaire du coffre.
    pub files: Vec<FileRecord>,
}

/// Les éléments choisis pour une sauvegarde sélective.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Des coffres entiers.
    pub vaults: HashSet<Id>,
    /// Des entrées.
    pub items: HashSet<Id>,
    /// Des identités, avec leurs clés privées.
    pub identities: HashSet<Id>,
    /// Des contacts.
    pub contacts: HashSet<Id>,
    /// Des projets, avec leurs secrets, corbeille et archives comprises.
    pub projects: HashSet<Id>,
    /// Les réglages.
    pub settings: bool,
}

impl Backup {
    /// La partie choisie, complétée par ce dont elle a besoin pour être restaurée seule : le
    /// coffre d'une entrée, son fichier, son projet, l'identité qu'elle désigne et ses clés.
    pub fn select(&self, selection: &Selection) -> Backup {
        let items: Vec<Item> = self
            .items
            .iter()
            .filter(|item| {
                selection.items.contains(&item.id)
                    || selection.vaults.contains(&item.vault)
                    || project(item).is_some_and(|project| selection.projects.contains(&project))
            })
            .cloned()
            .collect();
        let mut wanted = [&selection.vaults, &selection.identities, &selection.contacts, &selection.projects]
            .into_iter()
            .flatten()
            .copied()
            .collect::<HashSet<Id>>();
        wanted.extend(items.iter().flat_map(Linked::references).map(|(_, id)| id));
        let kept: HashSet<Id> = items.iter().map(|item| item.id).collect();
        let vaults = pick(&self.vaults, |vault| wanted.contains(&vault.id));
        let mut files =
            pick(&self.files, |file| wanted.contains(&file.id) || selection.vaults.contains(&file.vault));
        // Un document dupliqué puis déplacé partage son fichier entre deux coffres : si celui du
        // fichier n'est pas choisi, le fichier suit l'entrée, faute de quoi il serait écarté à
        // la restauration.
        for file in &mut files {
            if !vaults.iter().any(|vault| vault.id == file.vault)
                && let Some(item) = items.iter().find(|item| document_file(item) == Some(file.id))
            {
                file.vault = item.vault;
            }
        }
        Backup {
            vaults,
            revisions: pick(&self.revisions, |revision| kept.contains(&revision.item.id)),
            identities: pick(&self.identities, |identity| wanted.contains(&identity.id)),
            keys: pick(&self.keys, |key| wanted.contains(&key.identity)),
            contacts: pick(&self.contacts, |contact| wanted.contains(&contact.id)),
            projects: pick(&self.projects, |project| wanted.contains(&project.id)),
            settings: if selection.settings { self.settings.clone() } else { Settings::new() },
            files,
            items,
        }
    }

    /// Vérifie chaque enregistrement, et que chaque identifiant ne sert qu'une fois, tous
    /// types confondus : la base n'a qu'un espace d'identifiants.
    pub fn validate(&self) -> Result<()> {
        let mut seen = HashSet::new();
        check(format::VAULTS, &self.vaults, &mut seen)?;
        check(format::ITEMS, &self.items, &mut seen)?;
        check(format::REVISIONS, &self.revisions, &mut seen)?;
        check(format::IDENTITIES, &self.identities, &mut seen)?;
        check(format::KEYS, &self.keys, &mut seen)?;
        check(format::CONTACTS, &self.contacts, &mut seen)?;
        check(format::PROJECTS, &self.projects, &mut seen)?;
        check(format::FILES, &self.files, &mut seen)
    }

    /// Les références vers un enregistrement absent de cet ensemble.
    pub fn dangling(&self) -> Vec<Dangling> {
        let known = self.ids();
        let resolves = |kind, id| known.contains(&(kind, id));
        let mut out = Vec::new();
        find_dangling(&self.items, &resolves, &mut out);
        find_dangling(&self.revisions, &resolves, &mut out);
        find_dangling(&self.identities, &resolves, &mut out);
        find_dangling(&self.keys, &resolves, &mut out);
        find_dangling(&self.files, &resolves, &mut out);
        out
    }

    /// Tous les enregistrements, par type et identifiant.
    pub(crate) fn ids(&self) -> HashSet<(RecordKind, Id)> {
        let mut out = HashSet::new();
        collect(&self.vaults, &mut out);
        collect(&self.items, &mut out);
        collect(&self.revisions, &mut out);
        collect(&self.identities, &mut out);
        collect(&self.keys, &mut out);
        collect(&self.contacts, &mut out);
        collect(&self.projects, &mut out);
        collect(&self.files, &mut out);
        out
    }
}

fn pick<T: Clone>(records: &[T], keep: impl Fn(&T) -> bool) -> Vec<T> {
    records.iter().filter(|record| keep(record)).cloned().collect()
}

fn collect<T: Record>(records: &[T], out: &mut HashSet<(RecordKind, Id)>) {
    out.extend(records.iter().map(|record| (T::KIND, record.id())));
}

fn check<T: Record>(section: &'static str, records: &[T], seen: &mut HashSet<Id>) -> Result<()> {
    for record in records {
        let id = record.id();
        record.validate().map_err(|reason| RecoveryError::InvalidRecord { section, id, reason })?;
        if !seen.insert(id) {
            return Err(RecoveryError::DuplicateId(id));
        }
    }
    Ok(())
}

/// Une quantité en mémoire, dans un entier de largeur fixe.
pub(crate) fn count(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

/// Un fichier joint, tel que la section `files` l'écrit : tout sauf sa clé.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileEntry {
    pub(crate) id: Id,
    pub(crate) vault: Id,
    pub(crate) file_name: String,
    #[serde(default)]
    pub(crate) mime: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
    pub(crate) created_at: Millis,
}

impl From<&FileRecord> for FileEntry {
    fn from(file: &FileRecord) -> Self {
        FileEntry {
            id: file.id,
            vault: file.vault,
            file_name: file.file_name.clone(),
            mime: file.mime.clone(),
            size: file.size,
            sha256: file.sha256.clone(),
            created_at: file.created_at,
        }
    }
}

impl FileEntry {
    /// L'enregistrement, sous une clé donnée. Le nom vient d'un fichier extérieur : il est
    /// rendu inoffensif.
    pub(crate) fn into_record(self, key: SecretBytes) -> FileRecord {
        FileRecord {
            id: self.id,
            vault: self.vault,
            key,
            file_name: safe_file_name(&self.file_name),
            mime: self.mime,
            size: self.size,
            sha256: self.sha256,
            created_at: self.created_at,
        }
    }
}
