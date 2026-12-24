use crate::stream::{OpenReader, SealWriter, read_full};
use crate::temp::{TempFile, create_private_dir, sync_dir, write_atomically};
use crate::{FilesError, Result, Tracker, safe_file_name};
use keyforge_crypto::stream::{CHUNK, HEADER};
use keyforge_crypto::{Context, Sha256Hasher, SymmetricKey, constant_time_eq, hex};
use keyforge_domain::{FileRecord, Id, Millis, SecretBytes};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const MAGIC: &[u8; 4] = b"KFB1";
const TAG: u64 = 16;
const BLOB: &str = "kfb";
const TEMP: &str = "tmp";

/// La taille maximale d'un fichier par défaut : 512 Mio.
pub const DEFAULT_MAX_SIZE: u64 = 512 * 1024 * 1024;

/// La taille maximale d'un fichier que [`BlobStore::read`] accepte de rendre en mémoire :
/// 64 Mio. Au-delà, exporter.
pub const READ_MAX: u64 = 64 * 1024 * 1024;

/// Le dossier des fichiers chiffrés.
#[derive(Clone, Debug)]
pub struct BlobStore {
    dir: PathBuf,
    max_size: u64,
}

/// Ce qu'on sait d'un fichier avant de l'importer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFile {
    /// L'identifiant : neuf, sauf pour un fichier restauré.
    pub id: Id,
    /// Le coffre qui le contiendra.
    pub vault: Id,
    /// Le nom d'origine ; il passe par [`safe_file_name`].
    pub file_name: String,
    /// Le type MIME.
    pub mime: String,
    /// La date de création.
    pub created_at: Millis,
}

impl NewFile {
    /// Un fichier neuf, avec un identifiant neuf.
    pub fn new(vault: Id, file_name: impl Into<String>, mime: impl Into<String>, now: Millis) -> Self {
        NewFile { id: Id::random(), vault, file_name: file_name.into(), mime: mime.into(), created_at: now }
    }
}

/// Que faire si un fichier chiffré porte déjà l'identifiant voulu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnExisting {
    /// Refuser ([`FilesError::AlreadyExists`]).
    Refuse,
    /// Le remplacer, une fois le nouveau entièrement écrit. Réservé à un fichier dont on sait
    /// qu'il est endommagé.
    Replace,
}

/// Ce que [`BlobStore::sweep`] a fait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sweep {
    /// Les fichiers effacés.
    pub removed: u64,
    /// Les octets libérés.
    pub freed: u64,
    /// Les orphelins que le système a refusé d'effacer (ils le seront la prochaine fois).
    pub failed: u64,
}

impl BlobStore {
    /// Ouvre le dossier, créé au besoin (accès réservé à l'app). Un lien symbolique est refusé.
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(FilesError::NotRegular),
            Err(error) if error.kind() == ErrorKind::NotFound => create_private_dir(&dir)?,
            Err(error) => return Err(error.into()),
        }
        Ok(BlobStore { dir, max_size: DEFAULT_MAX_SIZE })
    }

    /// Change la taille maximale d'un fichier importé (en clair). Un fichier déjà là se lit
    /// toujours.
    #[must_use]
    pub fn with_max_size(mut self, max_size: u64) -> Self {
        self.max_size = max_size;
        self
    }

    /// La taille maximale d'un fichier importé.
    pub fn max_size(&self) -> u64 {
        self.max_size
    }

    /// Le dossier.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Chiffre et range tout ce que `reader` contient. En cas d'échec, rien ne reste sur le
    /// disque. L'enregistrement rendu porte la clé : il doit être rangé dans la base, sinon
    /// le fichier est orphelin et [`BlobStore::sweep`] l'effacera.
    pub fn import(&self, reader: &mut (impl Read + ?Sized), file: NewFile) -> Result<FileRecord> {
        let mut writer = self.create(file)?;
        let mut buffer = Zeroizing::new(vec![0u8; CHUNK]);
        loop {
            let read = read_full(reader, &mut buffer)?;
            writer.write(buffer.get(..read).unwrap_or_default())?;
            if read < CHUNK {
                return writer.finish();
            }
        }
    }

    /// Commence l'écriture d'un fichier par morceaux ; voir [`BlobStore::import`].
    pub fn create(&self, file: NewFile) -> Result<BlobWriter<'_>> {
        let record = FileRecord {
            id: file.id,
            vault: file.vault,
            key: SecretBytes::from(SymmetricKey::random().expose().as_slice()),
            file_name: safe_file_name(&file.file_name),
            mime: file.mime,
            size: 0,
            sha256: String::new(),
            created_at: file.created_at,
        };
        self.start(record, self.max_size, OnExisting::Refuse)
    }

    /// Ouvre un fichier pour le lire par morceaux.
    pub fn open(&self, record: &FileRecord) -> Result<BlobReader> {
        let key = SymmetricKey::from_slice(record.key.expose())?;
        let mut file = self.open_blob(record)?;
        let mut magic = [0u8; MAGIC.len()];
        if read_full(&mut file, &mut magic)? != MAGIC.len() || &magic != MAGIC {
            return Err(FilesError::Damaged);
        }
        let stream = OpenReader::new(file, &key, &context(record.id)).map_err(damaged)?;
        Ok(BlobReader {
            stream,
            hasher: Some(Sha256Hasher::new()),
            read: 0,
            size: record.size,
            sha256: record.sha256.clone(),
        })
    }

    /// Déchiffre un fichier vers `writer`.
    ///
    /// **Rien de ce qui est écrit n'est sûr avant le retour `Ok`** : un fichier endommagé
    /// n'est parfois découvert qu'à son dernier bloc. En cas d'erreur, l'appelant doit jeter
    /// ce qu'il a reçu ; [`BlobStore::export_to_path`] s'en charge.
    pub fn export(&self, record: &FileRecord, writer: &mut (impl Write + ?Sized)) -> Result<()> {
        self.export_tracked(record, writer, &Tracker::new())
    }

    /// [`BlobStore::export`], suivi : chaque bloc écrit avance l'étape en cours.
    fn export_tracked(
        &self,
        record: &FileRecord,
        writer: &mut (impl Write + ?Sized),
        tracker: &Tracker,
    ) -> Result<()> {
        let mut blob = self.open(record)?;
        while let Some(chunk) = blob.next_chunk()? {
            writer.write_all(&chunk)?;
            tracker.advance(chunk.len())?;
        }
        Ok(writer.flush()?)
    }

    /// Déchiffre un fichier dans `path`. Le clair est d'abord écrit dans un temporaire du même
    /// dossier, renommé seulement une fois tout vérifié, effacé sinon : `path` contient le
    /// fichier entier, ou n'a pas changé. Un fichier déjà à cet endroit est remplacé.
    pub fn export_to_path(&self, record: &FileRecord, path: &Path) -> Result<()> {
        self.export_to_path_tracked(record, path, &Tracker::new())
    }

    /// [`BlobStore::export_to_path`], suivi. Arrêté, il n'écrit rien.
    pub fn export_to_path_tracked(&self, record: &FileRecord, path: &Path, tracker: &Tracker) -> Result<()> {
        write_atomically(path, |file| self.export_tracked(record, file, tracker))
    }

    /// Un fichier entier en mémoire, pour un aperçu. [`READ_MAX`] octets au plus.
    pub fn read(&self, record: &FileRecord) -> Result<SecretBytes> {
        if record.size > READ_MAX {
            return Err(FilesError::TooLarge);
        }
        // `open` vérifie que la taille annoncée est celle du disque : la réservation est
        // exacte, et le clair n'est jamais recopié par une réallocation.
        let mut blob = self.open(record)?;
        let size = usize::try_from(record.size).map_err(|_| FilesError::TooLarge)?;
        let mut out = Zeroizing::new(Vec::with_capacity(size));
        while let Some(chunk) = blob.next_chunk()? {
            out.extend_from_slice(&chunk);
        }
        Ok(SecretBytes::new(core::mem::take(&mut *out)))
    }

    /// Relit un fichier entier et le vérifie, sans rien garder.
    pub fn verify(&self, record: &FileRecord) -> Result<()> {
        self.verify_tracked(record, &Tracker::new())
    }

    /// [`BlobStore::verify`], suivi : chaque bloc relu avance l'étape en cours.
    pub fn verify_tracked(&self, record: &FileRecord, tracker: &Tracker) -> Result<()> {
        let mut blob = self.open(record)?;
        while let Some(chunk) = blob.next_chunk()? {
            tracker.advance(chunk.len())?;
        }
        Ok(())
    }

    /// Vrai si un fichier chiffré porte cet identifiant (son contenu n'est pas vérifié).
    pub fn contains(&self, id: Id) -> bool {
        fs::symlink_metadata(self.blob_path(id)).is_ok_and(|meta| meta.is_file())
    }

    /// Efface un fichier. Rend faux s'il n'existait pas. Sans sa clé, le chiffré est déjà
    /// illisible : effacer l'enregistrement compte autant que ceci.
    pub fn delete(&self, id: Id) -> Result<bool> {
        match fs::remove_file(self.blob_path(id)) {
            Ok(()) => {
                sync_dir(&self.dir)?;
                Ok(true)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Copie un fichier du même dossier sous un identifiant et une clé neufs (dupliquer une
    /// entrée : chacune doit pouvoir être effacée sans l'autre).
    pub fn duplicate(&self, source: &FileRecord, vault: Id, now: Millis) -> Result<FileRecord> {
        let target = FileRecord {
            id: Id::random(),
            vault,
            key: SecretBytes::from(SymmetricKey::random().expose().as_slice()),
            created_at: now,
            ..source.clone()
        };
        self.install(self, source, &target, OnExisting::Refuse, &Tracker::new())?;
        Ok(target)
    }

    /// Range ici, sous l'enregistrement `target`, le fichier `source` du dossier `from`. Les
    /// deux décrivent le même contenu ; l'identifiant et la clé peuvent changer. `from`
    /// n'est pas modifié : l'opération peut être reprise. Arrêtée par `tracker`, elle ne range rien.
    pub fn install(
        &self,
        from: &BlobStore,
        source: &FileRecord,
        target: &FileRecord,
        on_existing: OnExisting,
        tracker: &Tracker,
    ) -> Result<()> {
        if (source.size, &source.sha256) != (target.size, &target.sha256) {
            return Err(FilesError::Damaged);
        }
        tracker.check()?;
        target.validate()?;
        self.refuse_existing(target.id, on_existing)?;
        if source.id == target.id && source.key == target.key {
            self.install_copy(from, source, on_existing)?;
            // Le fichier est rangé : une demande d'arrêt attendra le suivant.
            let _ = tracker.advance(usize::try_from(source.size).unwrap_or(usize::MAX));
            return Ok(());
        }
        let mut blob = from.open(source)?;
        let mut writer = self.start(target.clone(), source.size, on_existing)?;
        while let Some(chunk) = blob.next_chunk()? {
            writer.write(&chunk)?;
            tracker.advance(chunk.len())?;
        }
        writer.finish().map(|_| ())
    }

    /// Même identifiant, même clé : le chiffré est recopié tel quel. Le système clone le
    /// fichier quand il sait le faire (APFS), sans prendre de place.
    fn install_copy(&self, from: &BlobStore, source: &FileRecord, on_existing: OnExisting) -> Result<()> {
        drop(from.open_blob(source)?);
        let temp = TempFile::adopt(self.temp_path());
        fs::copy(from.blob_path(source.id), temp.path())?;
        File::open(temp.path())?.sync_all()?;
        self.persist(temp, source.id, on_existing)
    }

    /// Efface les orphelins : les fichiers `<uuid>.kfb` ou `<uuid>.tmp` dont l'identifiant
    /// n'est pas dans `known`. Tout le reste est laissé en place : autre nom, dossier, lien
    /// symbolique. À appeler à l'ouverture, avant tout import.
    ///
    /// `known` doit venir d'une base ouverte et vérifiée, jamais d'une liste par défaut : un
    /// ensemble vide efface tous les fichiers du coffre.
    pub fn sweep(&self, known: &HashSet<Id>) -> Result<Sweep> {
        let mut report = Sweep::default();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let Some(id) = entry.file_name().to_str().and_then(blob_id) else { continue };
            // `DirEntry::metadata` ne suit pas les liens symboliques.
            let Ok(meta) = entry.metadata() else { continue };
            if known.contains(&id) || !meta.is_file() {
                continue;
            }
            match fs::remove_file(entry.path()) {
                Ok(()) => {
                    report.removed = report.removed.saturating_add(1);
                    report.freed = report.freed.saturating_add(meta.len());
                }
                Err(_) => report.failed = report.failed.saturating_add(1),
            }
        }
        Ok(report)
    }

    fn start(&self, record: FileRecord, max_size: u64, on_existing: OnExisting) -> Result<BlobWriter<'_>> {
        record.validate()?;
        self.refuse_existing(record.id, on_existing)?;
        let key = SymmetricKey::from_slice(record.key.expose())?;
        let (temp, mut file) = TempFile::create(self.temp_path())?;
        file.write_all(MAGIC)?;
        let stream = SealWriter::new(file, &key, &context(record.id))?;
        Ok(BlobWriter {
            store: self,
            temp,
            stream,
            hasher: Sha256Hasher::new(),
            written: 0,
            max_size,
            on_existing,
            record,
            failed: false,
        })
    }

    fn persist(&self, temp: TempFile, id: Id, on_existing: OnExisting) -> Result<()> {
        self.refuse_existing(id, on_existing)?;
        temp.persist(&self.blob_path(id))?;
        sync_dir(&self.dir).inspect_err(|_| {
            // L'appelant va croire que rien n'existe : que ce soit vrai.
            let _ = fs::remove_file(self.blob_path(id));
        })
    }

    fn refuse_existing(&self, id: Id, on_existing: OnExisting) -> Result<()> {
        match fs::symlink_metadata(self.blob_path(id)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
            Ok(_) if on_existing == OnExisting::Replace => Ok(()),
            Ok(_) => Err(FilesError::AlreadyExists),
        }
    }

    /// Ouvre le fichier du disque sans suivre de lien symbolique, et vérifie que sa taille est
    /// celle que l'enregistrement annonce : une troncature se voit avant le premier octet.
    fn open_blob(&self, record: &FileRecord) -> Result<File> {
        let path = self.blob_path(record.id);
        let missing = |error: std::io::Error| match error.kind() {
            ErrorKind::NotFound => FilesError::Missing,
            _ => error.into(),
        };
        let named = fs::symlink_metadata(&path).map_err(missing)?;
        if !named.is_file() {
            return Err(FilesError::NotRegular);
        }
        let file = File::open(&path).map_err(missing)?;
        let opened = file.metadata()?;
        // Le fichier a pu être échangé contre un lien entre les deux appels.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (named.dev(), named.ino()) != (opened.dev(), opened.ino()) {
                return Err(FilesError::NotRegular);
            }
        }
        if Some(opened.len()) != blob_len(record.size) {
            return Err(FilesError::Damaged);
        }
        Ok(file)
    }

    fn blob_path(&self, id: Id) -> PathBuf {
        self.dir.join(format!("{id}.{BLOB}"))
    }

    /// Un temporaire porte un identifiant à lui, jamais connu de la base : s'il survit à un
    /// arrêt brutal, [`BlobStore::sweep`] l'efface.
    fn temp_path(&self) -> PathBuf {
        self.dir.join(format!("{}.{TEMP}", Id::random()))
    }
}

/// Un fichier en cours de chiffrement. Abandonné sans [`BlobWriter::finish`], il disparaît.
pub struct BlobWriter<'a> {
    store: &'a BlobStore,
    temp: TempFile,
    stream: SealWriter<File>,
    hasher: Sha256Hasher,
    written: u64,
    max_size: u64,
    on_existing: OnExisting,
    record: FileRecord,
    failed: bool,
}

impl BlobWriter<'_> {
    /// Ajoute des octets. Une erreur est définitive : [`BlobWriter::finish`] refusera ensuite
    /// un fichier auquel il manque un morceau.
    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        if self.failed {
            return Err(FilesError::Damaged);
        }
        self.append(data).inspect_err(|_| self.failed = true)
    }

    fn append(&mut self, data: &[u8]) -> Result<()> {
        let written = u64::try_from(data.len())
            .ok()
            .and_then(|added| self.written.checked_add(added))
            .filter(|total| *total <= self.max_size)
            .ok_or(FilesError::TooLarge)?;
        self.hasher.update(data);
        self.stream.write(data)?;
        self.written = written;
        Ok(())
    }

    /// Termine : le fichier est écrit sur le disque, puis prend son nom définitif.
    pub fn finish(self) -> Result<FileRecord> {
        if self.failed {
            return Err(FilesError::Damaged);
        }
        let BlobWriter { store, temp, stream, hasher, written, on_existing, mut record, .. } = self;
        stream.finish()?.sync_all()?;
        record.size = written;
        record.sha256 = hex(&hasher.finalize());
        store.persist(temp, record.id, on_existing)?;
        Ok(record)
    }
}

/// Un fichier en cours de déchiffrement.
pub struct BlobReader {
    stream: OpenReader<File>,
    /// `None` une fois l'empreinte vérifiée.
    hasher: Option<Sha256Hasher>,
    read: u64,
    size: u64,
    sha256: String,
}

impl BlobReader {
    /// Le morceau suivant du clair, ou `None` à la fin. Le dernier morceau n'est rendu
    /// qu'une fois la taille et l'empreinte du fichier vérifiées.
    pub fn next_chunk(&mut self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let Some(chunk) = self.stream.next_chunk().map_err(damaged)? else {
            return if self.hasher.is_none() { Ok(None) } else { Err(FilesError::Damaged) };
        };
        self.read = self.read.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
        if let Some(hasher) = &mut self.hasher {
            hasher.update(&chunk);
        }
        if self.stream.is_finished() {
            let digest = self.hasher.clone().map(|h| hex(&h.finalize())).unwrap_or_default();
            if self.read != self.size || !constant_time_eq(digest.as_bytes(), self.sha256.as_bytes()) {
                return Err(FilesError::Damaged);
            }
            self.hasher = None;
        }
        Ok(Some(chunk))
    }
}

/// Le contexte lie le chiffré à son identifiant : un fichier renommé à la place d'un autre
/// ne s'ouvre pas.
fn context(id: Id) -> Context {
    Context::new("file").with(id.as_bytes())
}

/// Pour un fichier du disque, un échec de déchiffrement n'a qu'un sens utile.
fn damaged(error: FilesError) -> FilesError {
    match error {
        FilesError::Crypto(_) => FilesError::Damaged,
        other => other,
    }
}

/// La taille sur le disque d'un fichier de `size` octets en clair.
fn blob_len(size: u64) -> Option<u64> {
    let blocks = size.div_ceil(u64::try_from(CHUNK).ok()?).max(1);
    let fixed = u64::try_from(MAGIC.len().checked_add(HEADER)?).ok()?;
    size.checked_add(blocks.checked_mul(TAG)?)?.checked_add(fixed)
}

/// L'identifiant d'un nom que ce module a pu écrire, exactement sous cette forme.
fn blob_id(name: &str) -> Option<Id> {
    let (stem, extension) = name.rsplit_once('.')?;
    let id = Id::parse(stem)?;
    ((extension == BLOB || extension == TEMP) && id.to_string() == stem).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_reconnus() {
        let id = Id::random();
        assert_eq!(blob_id(&format!("{id}.kfb")), Some(id));
        assert_eq!(blob_id(&format!("{id}.tmp")), Some(id));
        let simple = id.to_string().replace('-', "");
        for name in [
            format!("{id}"),
            format!("{id}.kfb.bak"),
            format!("{id}.txt"),
            format!("{simple}.kfb"),
            format!("{{{id}}}.kfb"),
            format!("x{id}.kfb"),
            "keyforge.redb".into(),
            ".tmp".into(),
        ] {
            assert_eq!(blob_id(&name), None, "{name}");
        }
    }

    #[test]
    fn taille_sur_le_disque_sans_debordement() {
        assert_eq!(blob_len(0), Some(4 + 20 + 16));
        assert_eq!(blob_len(65_536), Some(4 + 20 + 65_536 + 16));
        assert_eq!(blob_len(65_537), Some(4 + 20 + 65_537 + 32));
        assert_eq!(blob_len(u64::MAX), None);
    }
}
