use crate::backup::{Backup, FileEntry, count};
use crate::buffer::Metered;
use crate::format::{
    CONTACTS, END, FILES, Header, IDENTITIES, ITEMS, KEYS, MAGIC, MANIFEST, MAX_HEADER, MAX_MANIFEST,
    MAX_RECORDS, MAX_SETTINGS, Manifest, PROJECTS, REVISIONS, SCHEMA, SETTINGS, SectionDigest, VAULTS,
    VERSION, file_section,
};
use crate::references::document_file;
use crate::{RecoveryError, Result};
use keyforge_crypto::brocolis::{Cost, protect_key};
use keyforge_crypto::{Context, CryptoError, SymmetricKey, hex, sha256};
use keyforge_domain::{BackupMode, BackupRecord, FileRecord, Id, Millis, Revision};
use keyforge_files::stream::SealWriter;
use keyforge_files::{BlobStore, FilesError, write_atomically};
use serde::Serialize;
use std::collections::HashSet;
use std::io::{self, Write};
use std::path::Path;

/// Comment faire une sauvegarde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackupOptions {
    /// Ce qu'elle annonce contenir. L'historique n'est écrit qu'en mode « archive ».
    pub mode: BackupMode,
    /// Le coût de la phrase.
    pub cost: Cost,
    /// L'heure.
    pub now: Millis,
}

/// Écrit une sauvegarde, protégée par `phrase`.
///
/// Les fichiers joints sont lus dans `files`, vérifiés, et chiffrés à nouveau au passage : un
/// fichier illisible fait échouer la sauvegarde ([`RecoveryError::File`]) plutôt que d'y
/// manquer en silence. En cas d'erreur, ce que `writer` a reçu est à jeter ;
/// [`write_backup_to_path`] s'en charge.
///
/// Une sauvegarde n'est sûre qu'une fois relue : appeler ensuite [`crate::verify_backup`].
pub fn write_backup(
    backup: &Backup,
    files: &BlobStore,
    phrase: &str,
    options: BackupOptions,
    writer: &mut (impl Write + ?Sized),
) -> Result<BackupRecord> {
    // Ce qui ne se relirait pas ne s'écrit pas.
    backup.validate()?;
    let history: &[Revision] = if options.mode == BackupMode::Archive { &backup.revisions } else { &[] };
    let files_to_attach = attachments(backup, history);
    let entries: Vec<FileEntry> = files_to_attach.iter().copied().map(FileEntry::from).collect();
    let manifest = manifest(backup, history, &entries, options)?;

    let key = SymmetricKey::random();
    let header = header(&key, phrase, options.cost)?;
    let mut out = Metered::new(writer);
    out.write_all(&header)?;
    let mut stream = SealWriter::new(out, &key, &Context::new("backup").with(&sha256(&header)))?;

    let manifest_len = measure(&manifest, MAX_MANIFEST, MANIFEST)?.0;
    section(&mut stream, MANIFEST, manifest_len, &manifest)?;
    records(&mut stream, VAULTS, &backup.vaults)?;
    records(&mut stream, ITEMS, &backup.items)?;
    records(&mut stream, REVISIONS, &history)?;
    records(&mut stream, IDENTITIES, &backup.identities)?;
    records(&mut stream, KEYS, &backup.keys)?;
    records(&mut stream, CONTACTS, &backup.contacts)?;
    records(&mut stream, PROJECTS, &backup.projects)?;
    records(&mut stream, SETTINGS, &backup.settings)?;
    records(&mut stream, FILES, &entries)?;
    for file in files_to_attach {
        attach(&mut stream, files, file)?;
    }
    section_header(&mut stream, END, 0)?;

    let out = stream.finish()?;
    Ok(BackupRecord {
        id: manifest.id,
        created_at: manifest.created_at,
        mode: manifest.mode,
        items: count(backup.items.len()),
        size: out.len,
        sha256: hex(&out.hasher.finalize()),
        verified_at: None,
    })
}

/// Écrit une sauvegarde dans `path`, par un temporaire renommé à la fin : une ancienne
/// sauvegarde à cet endroit n'est remplacée que par une nouvelle entière.
pub fn write_backup_to_path(
    backup: &Backup,
    files: &BlobStore,
    phrase: &str,
    options: BackupOptions,
    path: &Path,
) -> Result<BackupRecord> {
    write_atomically(path, |file| write_backup(backup, files, phrase, options, file))
}

/// Tout ce qui précède le flux chiffré.
fn header(key: &SymmetricKey, phrase: &str, cost: Cost) -> Result<Vec<u8>> {
    let key = protect_key(key, phrase, cost).map_err(|error| match error {
        CryptoError::WeakPassphrase => RecoveryError::WeakPassphrase,
        _ => RecoveryError::Parameters,
    })?;
    let json = serde_json::to_vec(&Header { key }).map_err(|_| RecoveryError::Malformed("en-tête"))?;
    let len = u32::try_from(json.len())
        .ok()
        .filter(|_| json.len() <= MAX_HEADER)
        .ok_or(RecoveryError::TooLarge("en-tête"))?;
    Ok([MAGIC.as_slice(), &VERSION.to_be_bytes(), &len.to_be_bytes(), &json].concat())
}

fn manifest(
    backup: &Backup,
    history: &[Revision],
    entries: &[FileEntry],
    options: BackupOptions,
) -> Result<Manifest> {
    let mut sections = vec![
        digest(VAULTS, backup.vaults.len(), &backup.vaults)?,
        digest(ITEMS, backup.items.len(), &backup.items)?,
        digest(REVISIONS, history.len(), &history)?,
        digest(IDENTITIES, backup.identities.len(), &backup.identities)?,
        digest(KEYS, backup.keys.len(), &backup.keys)?,
        digest(CONTACTS, backup.contacts.len(), &backup.contacts)?,
        digest(PROJECTS, backup.projects.len(), &backup.projects)?,
        digest(SETTINGS, backup.settings.len(), &backup.settings)?,
        digest(FILES, entries.len(), &entries)?,
    ];
    sections.extend(entries.iter().map(|entry| SectionDigest {
        name: file_section(entry.id),
        count: 1,
        sha256: entry.sha256.clone(),
    }));
    Ok(Manifest { id: Id::random(), created_at: options.now, mode: options.mode, schema: SCHEMA, sections })
}

/// Les fichiers à joindre : tous, sauf ceux que seul l'historique citait quand il n'est pas
/// écrit. Restaurés, ils ne seraient cités par rien : ni visibles, ni jamais effacés.
fn attachments<'a>(backup: &'a Backup, history: &[Revision]) -> Vec<&'a FileRecord> {
    let written: HashSet<Id> =
        backup.items.iter().chain(history.iter().map(|r| &r.item)).filter_map(document_file).collect();
    let past: HashSet<Id> = backup.revisions.iter().filter_map(|r| document_file(&r.item)).collect();
    backup.files.iter().filter(|file| written.contains(&file.id) || !past.contains(&file.id)).collect()
}

fn limit(name: &str) -> usize {
    if name == SETTINGS { MAX_SETTINGS } else { MAX_RECORDS }
}

fn digest(name: &'static str, len: usize, value: &impl Serialize) -> Result<SectionDigest> {
    let (_, sha256) = measure(value, limit(name), name)?;
    Ok(SectionDigest { name: name.to_owned(), count: count(len), sha256 })
}

/// La longueur et l'empreinte de la forme JSON, sans la garder en mémoire : elle est écrite
/// une seconde fois, directement chiffrée. L'écriture de `serde_json` est déterministe.
fn measure(value: &impl Serialize, max: usize, name: &'static str) -> Result<(u64, String)> {
    let mut sink = Metered::new(io::sink());
    serde_json::to_writer(&mut sink, value).map_err(|_| RecoveryError::Malformed("enregistrement"))?;
    if sink.len > count(max) {
        return Err(RecoveryError::TooLarge(name));
    }
    Ok((sink.len, hex(&sink.hasher.finalize())))
}

fn records<W: Write>(stream: &mut SealWriter<W>, name: &'static str, value: &impl Serialize) -> Result<()> {
    let (len, _) = measure(value, limit(name), name)?;
    section(stream, name, len, value)
}

fn section<W: Write>(stream: &mut SealWriter<W>, name: &str, len: u64, value: &impl Serialize) -> Result<()> {
    section_header(stream, name, len)?;
    let mut target = Sealed { stream, error: None };
    let written = serde_json::to_writer(&mut target, value);
    if let Some(error) = target.error {
        return Err(error.into());
    }
    written.map_err(|_| RecoveryError::Malformed("enregistrement"))
}

/// `nom (u8 longueur ‖ UTF-8) ‖ longueur u64 BE`.
fn section_header<W: Write>(stream: &mut SealWriter<W>, name: &str, len: u64) -> Result<()> {
    let name_len = u8::try_from(name.len()).map_err(|_| RecoveryError::Malformed("nom de section"))?;
    stream.write(&[name_len])?;
    stream.write(name.as_bytes())?;
    Ok(stream.write(&len.to_be_bytes())?)
}

fn attach<W: Write>(stream: &mut SealWriter<W>, files: &BlobStore, file: &FileRecord) -> Result<()> {
    let unreadable = |reason| RecoveryError::File { id: file.id, reason };
    // `open` vérifie que la taille est celle du disque, et la fin de la lecture que
    // l'empreinte est celle du manifeste : la section aura bien la longueur annoncée.
    let mut blob = files.open(file).map_err(unreadable)?;
    section_header(stream, &file_section(file.id), file.size)?;
    while let Some(chunk) = blob.next_chunk().map_err(unreadable)? {
        stream.write(&chunk)?;
    }
    Ok(())
}

/// Donne à `serde_json` un [`Write`] vers le flux chiffré, sans perdre la vraie erreur.
struct Sealed<'a, W: Write> {
    stream: &'a mut SealWriter<W>,
    error: Option<FilesError>,
}

impl<W: Write> Write for Sealed<'_, W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.stream.write(data).map_err(|error| {
            self.error = Some(error);
            io::Error::from(io::ErrorKind::Other)
        })?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
