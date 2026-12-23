use crate::backup::{Backup, FileEntry, count};
use crate::buffer::Metered;
use crate::format::{
    CONTACTS, END, FILES, Header, IDENTITIES, ITEMS, KEYS, MAGIC, MANIFEST, MAX_HEADER, MAX_MANIFEST,
    MAX_SETTINGS, Manifest, PROJECTS, REVISIONS, SCHEMA, SETTINGS, SectionDigest, VAULTS, VERSION,
    file_section,
};
use crate::records::{Budget, Lists, measure, write_array, write_json};
use crate::references::document_file;
use crate::{RecoveryError, Result, is_backup};
use keyforge_crypto::brocolis::{Cost, protect_key};
use keyforge_crypto::{Context, CryptoError, SymmetricKey, hex, sha256};
use keyforge_domain::{BackupMode, BackupRecord, FileRecord, Id, Millis, Revision};
use keyforge_files::stream::SealWriter;
use keyforge_files::{BlobStore, FilesError, Step, Tracker, sweep_temporaries, write_atomically};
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
    write_backup_tracked(backup, files, phrase, options, &Tracker::new(), writer)
}

/// [`write_backup`], suivi ([`Step::Writing`]). Arrêtée, elle échoue avec
/// [`RecoveryError::Cancelled`].
pub fn write_backup_tracked(
    backup: &Backup,
    files: &BlobStore,
    phrase: &str,
    options: BackupOptions,
    tracker: &Tracker,
    writer: &mut (impl Write + ?Sized),
) -> Result<BackupRecord> {
    // Ce qui ne se relirait pas ne s'écrit pas.
    backup.validate()?;
    let history: &[Revision] = if options.mode == BackupMode::Archive { &backup.revisions } else { &[] };
    let files_to_attach = attachments(backup, history);
    let entries: Vec<FileEntry> = files_to_attach.iter().copied().map(FileEntry::from).collect();
    let (manifest, lens) = manifest(backup, history, &entries, options)?;
    let json = json_bytes(&manifest, MAX_MANIFEST, MANIFEST)?;
    let attached = entries.iter().map(|entry| entry.size);
    tracker.begin(Step::Writing, lens.iter().copied().chain(attached).fold(0, u64::saturating_add))?;

    let key = SymmetricKey::random();
    let header = header(&key, phrase, options.cost)?;
    let mut out = Metered::new(writer);
    out.write_all(&header)?;
    let stream = SealWriter::new(out, &key, &Context::new("backup").with(&sha256(&header)))?;
    let mut out = Sections { stream, lens: lens.into_iter(), tracker };

    out.header(MANIFEST, count(json.len()))?;
    out.stream.write(&json)?;
    out.records(VAULTS, &backup.vaults)?;
    out.records(ITEMS, &backup.items)?;
    out.records(REVISIONS, history)?;
    out.records(IDENTITIES, &backup.identities)?;
    out.records(KEYS, &backup.keys)?;
    out.records(CONTACTS, &backup.contacts)?;
    out.records(PROJECTS, &backup.projects)?;
    let settings = json_bytes(&backup.settings, MAX_SETTINGS, SETTINGS)?;
    out.next_header(SETTINGS)?;
    out.stream.write(&settings)?;
    out.records(FILES, &entries)?;
    for file in files_to_attach {
        out.attach(files, file)?;
    }
    out.header(END, 0)?;

    let out = out.stream.finish()?;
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

/// Efface de `dir` les fichiers `.<uuid>.tmp` qu'une sauvegarde interrompue brutalement (app tuée) y a
/// laissés ; rend leur nombre. Seulement ceux qui commencent comme une sauvegarde, ou sont vides, et que
/// personne n'a touchés depuis une heure : `dir` est souvent un dossier de l'utilisateur.
pub fn sweep_unfinished(dir: &Path, now: Millis) -> Result<u64> {
    Ok(sweep_temporaries(dir, now, |start| start.is_empty() || is_backup(start))?)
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

/// Le manifeste, et la longueur de chaque section qu'il annonce, fichiers joints exceptés.
fn manifest(
    backup: &Backup,
    history: &[Revision],
    entries: &[FileEntry],
    options: BackupOptions,
) -> Result<(Manifest, Vec<u64>)> {
    let budget = &mut Budget::new();
    let settings = json_bytes(&backup.settings, MAX_SETTINGS, SETTINGS)?;
    let (lens, mut sections): (Vec<u64>, Vec<SectionDigest>) = [
        measure(VAULTS, &backup.vaults, budget)?,
        measure(ITEMS, &backup.items, budget)?,
        measure(REVISIONS, history, budget)?,
        measure(IDENTITIES, &backup.identities, budget)?,
        measure(KEYS, &backup.keys, budget)?,
        measure(CONTACTS, &backup.contacts, budget)?,
        measure(PROJECTS, &backup.projects, budget)?,
        (
            count(settings.len()),
            SectionDigest {
                name: SETTINGS.to_owned(),
                count: count(backup.settings.len()),
                sha256: hex(&sha256(&settings)),
            },
        ),
        measure(FILES, entries, budget)?,
    ]
    .into_iter()
    .unzip();
    sections.extend(entries.iter().map(|entry| SectionDigest {
        name: file_section(entry.id),
        count: 1,
        sha256: entry.sha256.clone(),
    }));
    let manifest =
        Manifest { id: Id::random(), created_at: options.now, mode: options.mode, schema: SCHEMA, sections };
    budget.manifest(&manifest)?;
    Ok((manifest, lens))
}

/// Les fichiers à joindre : tous, sauf ceux que seul l'historique citait quand il n'est pas
/// écrit. Restaurés, ils ne seraient cités par rien : ni visibles, ni jamais effacés.
fn attachments<'a>(backup: &'a Backup, history: &[Revision]) -> Vec<&'a FileRecord> {
    let written: HashSet<Id> =
        backup.items.iter().chain(history.iter().map(|r| &r.item)).filter_map(document_file).collect();
    let past: HashSet<Id> = backup.revisions.iter().filter_map(|r| document_file(&r.item)).collect();
    backup.files.iter().filter(|file| written.contains(&file.id) || !past.contains(&file.id)).collect()
}

/// Une petite section, gardée entière : le manifeste et les réglages, qui n'ont pas de secret.
fn json_bytes(value: &impl Serialize, max: usize, name: &'static str) -> Result<Vec<u8>> {
    let mut json = Vec::new();
    write_json(&mut json, value)?;
    if json.len() > max { Err(RecoveryError::TooLarge(name)) } else { Ok(json) }
}

/// Le flux chiffré, section par section.
struct Sections<'t, W: Write> {
    stream: SealWriter<W>,
    /// Les longueurs déjà mesurées, dans l'ordre des sections.
    lens: std::vec::IntoIter<u64>,
    tracker: &'t Tracker,
}

impl<W: Write> Sections<'_, W> {
    /// `nom (u8 longueur ‖ UTF-8) ‖ longueur u64 BE`.
    fn header(&mut self, name: &str, len: u64) -> Result<()> {
        let name_len = u8::try_from(name.len()).map_err(|_| RecoveryError::Malformed("nom de section"))?;
        self.stream.write(&[name_len])?;
        self.stream.write(name.as_bytes())?;
        Ok(self.stream.write(&len.to_be_bytes())?)
    }

    fn next_header(&mut self, name: &str) -> Result<()> {
        let len = self.lens.next().ok_or(RecoveryError::Malformed("manifeste"))?;
        self.header(name, len)
    }

    fn records<T: Serialize + Lists>(&mut self, name: &str, records: &[T]) -> Result<()> {
        self.next_header(name)?;
        let mut out = Sealed { stream: &mut self.stream, error: None, written: 0 };
        let mut seen = 0usize;
        let written = write_array(&mut out, records, |out, _| {
            let len = out.written.saturating_sub(core::mem::replace(&mut seen, out.written));
            Ok(self.tracker.advance(len)?)
        });
        match out.error {
            Some(error) => Err(error.into()),
            None => written,
        }
    }

    fn attach(&mut self, files: &BlobStore, file: &FileRecord) -> Result<()> {
        let unreadable = |reason| RecoveryError::File { id: file.id, reason };
        // `open` vérifie que la taille est celle du disque, et la fin de la lecture que
        // l'empreinte est celle du manifeste : la section aura bien la longueur annoncée.
        let mut blob = files.open(file).map_err(unreadable)?;
        self.header(&file_section(file.id), file.size)?;
        while let Some(chunk) = blob.next_chunk().map_err(unreadable)? {
            self.stream.write(&chunk)?;
            self.tracker.advance(chunk.len())?;
        }
        Ok(())
    }
}

/// Donne à `serde_json` un [`Write`] vers le flux chiffré, sans perdre la vraie erreur.
struct Sealed<'a, W: Write> {
    stream: &'a mut SealWriter<W>,
    error: Option<FilesError>,
    written: usize,
}

impl<W: Write> Write for Sealed<'_, W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.stream.write(data).map_err(|error| {
            self.error = Some(error);
            io::Error::from(io::ErrorKind::Other)
        })?;
        self.written = self.written.saturating_add(data.len());
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
