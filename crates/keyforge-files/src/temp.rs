use crate::{FilesError, Result};
use keyforge_domain::Id;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Un fichier en cours d'écriture : effacé s'il n'est pas mené à son terme, quelle que soit
/// la raison (erreur, abandon, panique de l'appelant).
pub(crate) struct TempFile {
    path: PathBuf,
    persisted: bool,
}

impl TempFile {
    /// Crée le fichier `path`, qui ne doit pas exister, lisible par l'app seule.
    pub(crate) fn create(path: PathBuf) -> Result<(Self, File)> {
        let mut options = OpenOptions::new();
        // `create_new` refuse aussi un lien symbolique déjà en place.
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path)?;
        Ok((TempFile { path, persisted: false }, file))
    }

    /// Prend en charge un fichier déjà créé par autrui (copie faite par le système).
    pub(crate) fn adopt(path: PathBuf) -> Self {
        TempFile { path, persisted: false }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Lui donne son nom définitif. Un renommage dans un même dossier est atomique : on voit
    /// l'ancien fichier ou le nouveau, jamais un mélange.
    pub(crate) fn persist(mut self, destination: &Path) -> Result<()> {
        fs::rename(&self.path, destination)?;
        self.persisted = true;
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.persisted {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Crée un dossier (et ses parents), accessible à l'app seule.
pub(crate) fn create_private_dir(path: &Path) -> Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    Ok(builder.create(path)?)
}

/// Rend durable un renommage ou une création dans `dir`.
pub(crate) fn sync_dir(dir: &Path) -> Result<()> {
    match File::open(dir).and_then(|d| d.sync_all()) {
        // Certains systèmes de fichiers ne savent pas synchroniser un dossier.
        Err(error) if matches!(error.kind(), ErrorKind::Unsupported | ErrorKind::InvalidInput) => Ok(()),
        other => Ok(other?),
    }
}

/// Écrit `path` par l'intermédiaire d'un temporaire du même dossier, renommé seulement si
/// `write` réussit, effacé sinon : `path` contient le résultat entier, ou n'a pas changé.
/// Un fichier déjà à cet endroit est remplacé ; un lien symbolique aussi, sans toucher à sa
/// cible.
pub fn write_atomically<T, E: From<FilesError>>(
    path: &Path,
    write: impl FnOnce(&mut File) -> core::result::Result<T, E>,
) -> core::result::Result<T, E> {
    // Refusé avant d'écrire le moindre octet.
    if path.file_name().is_none() || fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
        return Err(FilesError::NotRegular.into());
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let (temp, mut file) = TempFile::create(dir.join(format!(".{}.tmp", Id::random())))?;
    let value = write(&mut file)?;
    file.sync_all().map_err(FilesError::from)?;
    temp.persist(path)?;
    // Le dossier appartient à l'utilisateur : le fichier y est, même si le système refuse
    // d'ouvrir le dossier pour le synchroniser.
    let _ = sync_dir(dir);
    Ok(value)
}
