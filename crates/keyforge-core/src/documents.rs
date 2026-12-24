//! Les documents : un fichier chiffré à part, et l'entrée qui le montre.
//!
//! Le clair ne sort que sur demande, en copie de travail ([`Session::export_document`]) dans le
//! dossier privé que la session vide en s'ouvrant et en se fermant ; [`Session::clear_exports`]
//! l'efface plus tôt. Mettre un document à la corbeille, l'effacer, le déplacer : comme toute autre entrée.

use crate::session::create_private_dir;
use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_domain::{Document, EventKind, FileRecord, Id, Item, ItemKind, Millis, Payload, Revision};
use keyforge_files::{FilesError, NewFile, Step, safe_file_name, write_atomically};
use keyforge_vault::{ItemFilter, Saved};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Le début du nom des dossiers de copies de travail.
const EXPORT: &str = "export-";

/// La longueur d'un nom de fichier que tous les systèmes acceptent, en octets.
const FILE_NAME_MAX: usize = 200;

/// Ce que l'appelant sait d'un document à ajouter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDocument {
    /// Le coffre qui le contiendra.
    pub vault: Id,
    /// Le titre ; vide : le nom du fichier.
    pub title: String,
    /// Le nom du fichier ; vide : celui du chemin.
    pub file_name: String,
    /// Le type MIME.
    pub mime: String,
}

/// Le fichier d'un document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentDetails {
    /// L'identifiant du fichier.
    pub file: Id,
    /// Son nom, sans danger pour le système de fichiers.
    pub file_name: String,
    /// Son type MIME.
    pub mime: String,
    /// Sa taille en clair, en octets.
    pub size: u64,
    /// Quand il a été ajouté.
    pub added_at: Millis,
}

/// Un fichier que KeyForge ne peut plus rendre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamagedFile {
    /// Le fichier.
    pub file: Id,
    /// Les entrées dont le contenu, actuel ou passé, le cite.
    pub items: Vec<Id>,
    /// Vrai s'il a disparu, faux s'il est là mais altéré ou illisible.
    pub missing: bool,
}

impl Session {
    /// Chiffre et range le fichier `path`, par morceaux, et crée l'entrée qui le montre ; rend
    /// l'identifiant de l'entrée. Le fichier d'origine n'est pas touché.
    pub fn add_document(&mut self, path: &Path, new: &NewDocument, now: Millis) -> Result<Id> {
        self.engine()?.vault(new.vault).ok_or_else(CoreError::not_found)?;
        let file = self.import_file(path, new.vault, &new.file_name, &new.mime, now)?;
        let title = match new.title.trim() {
            "" => &file.file_name,
            title => title,
        };
        let item = Item::new(new.vault, title, Payload::Document(document(&file)), now);
        let id = item.id;
        self.save_document(&file, item, now)?;
        Ok(id)
    }

    /// Remplace le fichier d'un document. L'ancien reste dans l'historique de l'entrée, d'où
    /// [`Session::export_document_version`] le ressort. Rien ne change si c'est le même.
    pub fn replace_document(
        &mut self,
        id: Id,
        path: &Path,
        file_name: &str,
        mime: &str,
        now: Millis,
    ) -> Result<Saved> {
        let mut item = self.item(id)?;
        if item.kind() != ItemKind::Document {
            return Err(not_a_document());
        }
        let old = self.file_of(&item);
        let file = self.import_file(path, item.vault, file_name, mime, now)?;
        let same = old.is_ok_and(|old| {
            let same = (&old.sha256, old.size, &old.file_name, &old.mime)
                == (&file.sha256, file.size, &file.file_name, &file.mime);
            // Le même fichier, donné à nouveau, répare celui qui est endommagé.
            same && self.blobs().verify_tracked(&old, self.tracker()).is_ok()
        });
        if same && !self.tracker().is_cancelled() {
            let _ = self.sweep();
            return Ok(Saved::Unchanged);
        }
        item.payload = Payload::Document(document(&file));
        self.save_document(&file, item, now)
    }

    /// Le fichier d'un document. [`ErrorCode::Damaged`] s'il n'est pas dans KeyForge : l'entrée
    /// vient d'une sauvegarde faite sans lui.
    pub fn document(&self, id: Id) -> Result<DocumentDetails> {
        let file = self.file_of(&self.item(id)?)?;
        Ok(DocumentDetails {
            file: file.id,
            file_name: file.file_name,
            mime: file.mime,
            size: file.size,
            added_at: file.created_at,
        })
    }

    /// Relit et vérifie le fichier d'un document, sans rien garder.
    pub fn verify_document(&self, id: Id) -> Result<()> {
        Ok(self.blobs().verify(&self.file_of(&self.item(id)?)?)?)
    }

    /// Relit **tous** les fichiers et rend ceux qui sont perdus ou altérés. Long s'il y en a
    /// beaucoup.
    pub fn damaged_documents(&self) -> Result<Vec<DamagedFile>> {
        let engine = self.engine()?;
        let revisions = engine.all::<Revision>()?;
        let past = revisions.iter().map(|revision| &revision.item);
        self.damaged_files(&cited_files(engine.items(&ItemFilter::everything()).into_iter().chain(past)))
    }

    /// Déchiffre un document dans une copie de travail, **en clair**, et rend son chemin. À
    /// effacer dès qu'elle a servi : [`Session::clear_exports`].
    pub fn export_document(&mut self, id: Id, now: Millis) -> Result<PathBuf> {
        let item = self.item(id)?;
        self.export_file(&item, now)
    }

    /// [`Session::export_document`], pour le fichier que l'entrée avait dans une version passée.
    pub fn export_document_version(&mut self, revision: Id, now: Millis) -> Result<PathBuf> {
        let item = self.revision(revision)?;
        self.export_file(&item, now)
    }

    /// Efface toutes les copies de travail en clair : documents, exports, fichiers `.env`. À
    /// appeler dès que l'autre app a pris la sienne ; verrouiller le fait aussi.
    pub fn clear_exports(&self) -> Result<()> {
        let mut cleared = Ok(());
        for entry in fs::read_dir(self.staging())? {
            let entry = entry?;
            if entry.file_name().to_str().is_some_and(|name| name.starts_with(EXPORT)) {
                // Une copie qui résiste n'épargne pas les suivantes.
                cleared = cleared.and(fs::remove_dir_all(entry.path()).map_err(CoreError::from));
            }
        }
        cleared
    }

    fn import_file(&self, path: &Path, vault: Id, name: &str, mime: &str, now: Millis) -> Result<FileRecord> {
        let of_path = path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
        let name = if name.trim().is_empty() { &*of_path } else { name };
        let source = open_regular(path)?;
        self.tracker().begin(Step::Installing, source.metadata()?.len())?;
        let mut source = self.tracker().reader(source);
        Ok(self.blobs().import(&mut source, NewFile::new(vault, name, mime, now))?)
    }

    fn save_document(&mut self, file: &FileRecord, item: Item, now: Millis) -> Result<Saved> {
        // Dernier moment pour l'arrêter : le fichier est rangé, l'entrée pas encore.
        let saved = self.tracker().check().map_err(CoreError::from).and_then(|()| {
            self.change(now, |change| {
                change.tx.put(file)?;
                change.save_item(item)
            })
        });
        if saved.is_err() {
            let _ = self.sweep();
        }
        saved
    }

    fn file_of(&self, item: &Item) -> Result<FileRecord> {
        let Payload::Document(document) = &item.payload else {
            return Err(not_a_document());
        };
        let absent =
            || CoreError::new(ErrorCode::Damaged, "le fichier de ce document n'est pas dans KeyForge");
        self.engine()?.get(document.file)?.ok_or_else(absent)
    }

    fn export_file(&mut self, item: &Item, now: Millis) -> Result<PathBuf> {
        let file = self.file_of(item)?;
        self.export_copy(&file.file_name, Some(item.id), None, now, |session, path| {
            let tracker = session.tracker();
            tracker.begin(Step::Writing, file.size)?;
            Ok(session.blobs().export_to_path_tracked(&file, path, tracker)?)
        })
    }

    /// Écrit une copie en clair, seule dans un dossier de travail neuf, et l'inscrit au journal.
    /// Si l'un des deux échoue, il n'en reste rien.
    pub(crate) fn export_copy(
        &mut self,
        name: &str,
        subject: Option<Id>,
        count: Option<u64>,
        now: Millis,
        write: impl FnOnce(&Self, &Path) -> Result<()>,
    ) -> Result<PathBuf> {
        let dir = self.staging().join(format!("{EXPORT}{}", Id::random()));
        let path = dir.join(export_name(name));
        let done = create_private_dir(&dir)
            .and_then(|()| write(self, &path))
            .and_then(|()| self.change(now, |change| change.log(EventKind::Exported, subject, count)));
        if let Err(error) = done {
            let _ = fs::remove_dir_all(&dir);
            return Err(error);
        }
        Ok(path)
    }

    /// Parmi les fichiers cités, ceux qui sont perdus ou altérés.
    pub(crate) fn damaged_files(&self, cited: &BTreeMap<Id, BTreeSet<Id>>) -> Result<Vec<DamagedFile>> {
        let engine = self.engine()?;
        let records = cited.keys().map(|file| Ok(engine.get::<FileRecord>(*file)?));
        let records = records.collect::<Result<Vec<_>>>()?;
        let sizes = records.iter().flatten().map(|record| record.size);
        self.tracker().begin(Step::Checking, sizes.fold(0, u64::saturating_add))?;
        let mut damaged = Vec::new();
        for ((file, items), record) in cited.iter().zip(records) {
            let checked = record.ok_or(FilesError::Missing);
            let checked = checked.and_then(|file| self.blobs().verify_tracked(&file, self.tracker()));
            let Err(error) = checked else { continue };
            if error == FilesError::Cancelled {
                return Err(error.into());
            }
            damaged.push(DamagedFile {
                file: *file,
                items: items.iter().copied().collect(),
                missing: error == FilesError::Missing,
            });
        }
        Ok(damaged)
    }
}

fn not_a_document() -> CoreError {
    CoreError::invalid("cette entrée n'est pas un document")
}

fn document(file: &FileRecord) -> Document {
    Document { file: file.id, file_name: file.file_name.clone(), mime: file.mime.clone(), size: file.size }
}

/// Les fichiers que citent ces entrées, et qui les cite.
pub(crate) fn cited_files<'a>(items: impl IntoIterator<Item = &'a Item>) -> BTreeMap<Id, BTreeSet<Id>> {
    let mut cited = BTreeMap::<Id, BTreeSet<Id>>::new();
    for item in items {
        if let Payload::Document(document) = &item.payload {
            cited.entry(document.file).or_default().insert(item.id);
        }
    }
    cited
}

/// Ouvre un fichier que l'utilisateur a choisi. Un dossier ou un tube est refusé : il se lirait
/// mal, ou sans fin.
pub(crate) fn open_regular(path: &Path) -> Result<File> {
    if !fs::metadata(path)?.is_file() {
        return Err(FilesError::NotRegular.into());
    }
    Ok(File::open(path)?)
}

/// Lit un petit fichier, qui contient peut-être des secrets. `max` : au-delà, refusé.
pub(crate) fn read_regular(path: &Path, max: usize) -> Result<Zeroizing<Vec<u8>>> {
    let file = open_regular(path)?;
    let len = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
    if len > max {
        return Err(FilesError::TooLarge.into());
    }
    // Un octet de plus que nécessaire : lire jusqu'à la fin n'agrandit pas le tampon, ce qui
    // laisserait une copie du clair en mémoire.
    let mut data = Zeroizing::new(Vec::with_capacity(len.saturating_add(1)));
    file.take(len as u64).read_to_end(&mut data)?;
    Ok(data)
}

/// Écrit un texte secret, lisible par l'app seule.
pub(crate) fn write_text(path: &Path, text: &str) -> Result<()> {
    Ok(write_atomically(path, |file| file.write_all(text.as_bytes()).map_err(FilesError::from))?)
}

/// Un nom sans danger et assez court, dont l'extension reste.
fn export_name(name: &str) -> String {
    let safe = safe_file_name(name);
    if safe.len() <= FILE_NAME_MAX {
        return safe;
    }
    let (stem, extension) = match safe.rsplit_once('.') {
        Some((stem, extension)) if extension.len() <= 16 => (stem, format!(".{extension}")),
        _ => (safe.as_str(), String::new()),
    };
    let mut short = String::new();
    for c in stem.chars() {
        if short.len() + c.len_utf8() + extension.len() > FILE_NAME_MAX {
            break;
        }
        short.push(c);
    }
    short + &extension
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nom_d_export() {
        assert_eq!(export_name("../contrat.pdf"), "contrat.pdf");
        let long = export_name(&format!("{}.pdf", "é".repeat(500)));
        assert!(long.len() <= FILE_NAME_MAX && long.ends_with("é.pdf"), "{long}");
        assert_eq!(export_name(&"a.".repeat(300)).len(), FILE_NAME_MAX);
    }
}
