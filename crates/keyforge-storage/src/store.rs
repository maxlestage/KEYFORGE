use crate::fuse::{Fuse, isolate};
use crate::{ReadTx, Result, SCHEMA, SCHEMA_KEY, StorageError, Table, WriteTx};
use redb::backends::{FileBackend, InMemoryBackend};
use redb::{Builder, CompactionMode, Database, Durability, ReadableDatabase, StorageBackend};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};

/// La mémoire donnée au cache de pages (redb prend 1 Gio par défaut, trop pour un téléphone).
const CACHE: usize = 8 * 1024 * 1024;

/// Une base ouverte. Un seul processus à la fois : le fichier est verrouillé.
pub struct Store {
    /// Vide seulement pendant la fermeture.
    db: Option<Database>,
    fuse: Fuse,
}

impl Store {
    /// Crée une base neuve. Refuse si un fichier existe déjà.
    ///
    /// La base est préparée sous un nom provisoire puis renommée : une interruption ne laisse
    /// jamais à `path` une base à moitié créée.
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if fs::symlink_metadata(path).is_ok() {
            return Err(StorageError::AlreadyExists);
        }
        let draft = draft_path(path);
        match fs::remove_file(&draft) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&draft)?;
        let created = Self::with_backend(FileBackend::new(file)).and_then(|store| {
            fs::rename(&draft, path)?;
            sync_parent(path)?;
            Ok(store)
        });
        if created.is_err() {
            // Au mieux : un reste serait de toute façon retiré à la prochaine création.
            let _ = fs::remove_file(&draft);
        }
        created
    }

    /// Ouvre une base existante, après avoir vérifié la somme de chaque page.
    ///
    /// Un fichier absent donne [`StorageError::NotFound`], jamais une base vide : l'app ne
    /// doit pas prendre une base disparue pour un premier lancement.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let metadata = fs::metadata(path)?;
        // redb initialiserait un fichier vide : ce serait maquiller une perte en coffre neuf.
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(StorageError::NotADatabase);
        }
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let store = Self::from_database(open_database(FileBackend::new(file))?);
        store.check_schema()?;
        Ok(store)
    }

    /// Une base en mémoire, perdue à la fermeture.
    pub fn in_memory() -> Result<Self> {
        Self::with_backend(InMemoryBackend::new())
    }

    /// Ouvre la base d'un support fourni par l'appelant, ou la crée si le support est vide.
    /// Sert aux supports particuliers et à simuler des pannes.
    pub fn with_backend(backend: impl StorageBackend) -> Result<Self> {
        let blank = backend.len().map_err(|error| StorageError::from(redb::StorageError::from(error)))? == 0;
        let mut store = Self::from_database(open_database(backend)?);
        if blank {
            store.write(|tx| {
                // Les trois tables existent dès la création : leur absence sera un dommage.
                for table in Table::ALL {
                    tx.iter::<StorageError>(table, |_, _| Ok(()))?;
                }
                tx.put(Table::Meta, SCHEMA_KEY.as_bytes(), &SCHEMA.to_be_bytes())
            })?;
        }
        store.check_schema()?;
        Ok(store)
    }

    /// Lit la base dans une vue figée.
    pub fn read<T, E: From<StorageError>>(
        &self,
        body: impl FnOnce(&ReadTx<'_>) -> core::result::Result<T, E>,
    ) -> core::result::Result<T, E> {
        let db = self.database()?;
        let txn = self.fuse.run(|| db.begin_read())?;
        body(&ReadTx { txn, fuse: &self.fuse })
    }

    /// Écrit en une transaction : tout est validé et durable, ou rien ne change.
    ///
    /// Une erreur de `body`, une panique de `body`, ou une opération échouée que `body` a
    /// ignorée annulent tout. Si c'est la **validation** qui échoue (disque plein, erreur du
    /// support), l'écriture a pu ou non atteindre le disque, entière dans les deux cas : la
    /// base refuse alors tout ([`StorageError::NeedsReopen`]) jusqu'à sa réouverture.
    pub fn write<T, E: From<StorageError>>(
        &mut self,
        body: impl FnOnce(&mut WriteTx<'_>) -> core::result::Result<T, E>,
    ) -> core::result::Result<T, E> {
        let db = self.db.as_ref().ok_or(StorageError::NeedsReopen)?;
        let txn = self.fuse.run(|| {
            let mut txn = db.begin_write()?;
            txn.set_durability(Durability::Immediate)
                .map_err(|_| redb::TransactionError::Storage(redb::StorageError::Unsupported))?;
            // Une synchronisation de plus, contre une validation à moitié écrite.
            txn.set_two_phase_commit(true);
            Ok::<_, redb::TransactionError>(txn)
        })?;
        let mut tx = WriteTx { txn, fuse: &self.fuse, failed: false };
        let outcome = catch_unwind(AssertUnwindSafe(|| body(&mut tx)));
        let WriteTx { txn, failed, .. } = tx;
        match outcome {
            Ok(Ok(value)) if !failed && !self.fuse.is_blown() => match isolate(|| txn.commit()) {
                Ok(()) => Ok(value),
                Err(error) => {
                    self.fuse.blow();
                    Err(error.into())
                }
            },
            outcome => {
                if isolate(|| txn.abort()).is_err() {
                    self.fuse.blow();
                }
                match outcome {
                    Ok(Ok(_)) => Err(StorageError::Aborted.into()),
                    Ok(Err(error)) => Err(error),
                    Err(panic) => resume_unwind(panic),
                }
            }
        }
    }

    /// Relit tout le fichier depuis le disque et vérifie ses sommes. Rend faux si un écart a
    /// été trouvé **et réparé** ; un dommage irréparable est [`StorageError::Corrupted`].
    pub fn check_integrity(&mut self) -> Result<bool> {
        let db = self.db.as_mut().ok_or(StorageError::NeedsReopen)?;
        self.fuse.run(|| db.check_integrity())
    }

    /// Rend au système la place des enregistrements effacés. Vrai si le fichier a rétréci.
    pub fn compact(&mut self) -> Result<bool> {
        let db = self.db.as_mut().ok_or(StorageError::NeedsReopen)?;
        self.fuse.run(|| db.compact(CompactionMode::Balanced))
    }

    /// Ferme la base en rendant l'erreur que `drop` tairait.
    pub fn close(mut self) -> Result<()> {
        match self.db.take() {
            Some(db) => isolate(|| db.close()),
            None => Ok(()),
        }
    }

    fn from_database(db: Database) -> Self {
        Store { db: Some(db), fuse: Fuse::default() }
    }

    fn database(&self) -> Result<&Database> {
        self.db.as_ref().ok_or(StorageError::NeedsReopen)
    }

    fn check_schema(&self) -> Result<()> {
        let schema = self.read(|tx| tx.get(Table::Meta, SCHEMA_KEY.as_bytes()))?;
        let schema: [u8; 4] =
            schema.and_then(|bytes| bytes.try_into().ok()).ok_or(StorageError::Corrupted)?;
        match u32::from_be_bytes(schema) {
            0 => Err(StorageError::Corrupted),
            1..=SCHEMA => Ok(()),
            found => Err(StorageError::NewerSchema { found }),
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // La fermeture écrit : isolée comme le reste, une panique ici arrêterait le processus
        // si une autre était en cours.
        if let Some(db) = self.db.take() {
            let _ = isolate(|| db.close());
        }
    }
}

impl core::fmt::Debug for Store {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Store")
    }
}

fn open_database(backend: impl StorageBackend) -> Result<Database> {
    isolate(|| {
        Builder::new().set_cache_size(CACHE).set_check_integrity_on_open(true).create_with_backend(backend)
    })
}

/// Le nom provisoire d'une base en cours de création.
fn draft_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(".new");
    path.with_file_name(name)
}

/// Rend un renommage durable.
fn sync_parent(path: &Path) -> Result<()> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    Ok(File::open(parent)?.sync_all()?)
}
