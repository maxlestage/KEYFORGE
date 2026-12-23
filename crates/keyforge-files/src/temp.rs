use crate::stream::read_full;
use crate::{FilesError, Result};
use keyforge_domain::{Id, Millis};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// L'âge à partir duquel un temporaire est abandonné : personne n'écrit plus dedans.
const ABANDONED_AFTER: u64 = 60 * 60 * 1000;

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
    let dir = parent(path);
    let (temp, mut file) = TempFile::create(temporary(path))?;
    let value = write(&mut file)?;
    file.sync_all().map_err(FilesError::from)?;
    temp.persist(path)?;
    // Le dossier appartient à l'utilisateur : le fichier y est, même si le système refuse
    // d'ouvrir le dossier pour le synchroniser.
    let _ = sync_dir(dir);
    Ok(value)
}

/// Le dossier où `path` est ou sera.
pub fn parent(path: &Path) -> &Path {
    path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// Un nom de temporaire neuf, à côté de `path`. [`sweep_temporaries`] reconnaît ce nom.
pub fn temporary(path: &Path) -> PathBuf {
    parent(path).join(format!(".{}.tmp", Id::random()))
}

/// Efface de `dir` les temporaires qu'une écriture interrompue brutalement (app tuée) y a laissés ;
/// rend leur nombre. `dir` peut appartenir à l'utilisateur : rien d'autre n'y est touché.
///
/// Il faut les quatre : un nom que [`temporary`] a pu donner, un fichier ordinaire, une heure sans
/// écriture à `now`, et un début que `is_ours` reconnaît (vide si rien n'a été écrit).
pub fn sweep_temporaries(dir: &Path, now: Millis, is_ours: impl Fn(&[u8]) -> bool) -> Result<u64> {
    let mut removed = 0u64;
    for entry in fs::read_dir(dir)? {
        // Un fichier disparu ou illisible n'empêche pas de regarder les autres.
        let Ok(entry) = entry else { continue };
        if !entry.file_name().to_str().is_some_and(is_temporary) {
            continue;
        }
        // Ne suit pas les liens symboliques.
        let Ok(meta) = entry.metadata() else { continue };
        let written = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let written = written.and_then(|at| u64::try_from(at.as_millis()).ok());
        if !meta.is_file() || written.is_none_or(|at| now.since(Millis(at)) < ABANDONED_AFTER) {
            continue;
        }
        let mut start = [0u8; 16];
        let read = File::open(entry.path())
            .map_err(FilesError::from)
            .and_then(|mut f| read_full(&mut f, &mut start));
        let ours = read.is_ok_and(|read| is_ours(start.get(..read).unwrap_or_default()));
        if ours && fs::remove_file(entry.path()).is_ok() {
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
}

/// Vrai pour un nom que [`temporary`] a pu donner, exactement sous cette forme.
fn is_temporary(name: &str) -> bool {
    let id = name.strip_prefix('.').and_then(|name| name.strip_suffix(".tmp"));
    id.is_some_and(|text| Id::parse(text).is_some_and(|id| id.to_string() == text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn seuls_les_temporaires_abandonnes_partent() {
        let dir = tempfile::tempdir().unwrap();
        let now = Millis(1_800_000_000_000);
        let write = |name: &str, data: &[u8], age: u64| {
            let path = dir.path().join(name);
            fs::write(&path, data).unwrap();
            let at = SystemTime::UNIX_EPOCH + Duration::from_millis(now.0 - age);
            File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
            path
        };
        let name = || format!(".{}.tmp", Id::random());
        let ours = b"KFTEST et la suite, assez longue";
        let old = ABANDONED_AFTER;
        let gone = [write(&name(), ours, old), write(&name(), b"", 10 * old)];
        let upper = format!(".{}.tmp", Id::random().to_string().to_uppercase());
        let id = Id::random();
        let kept = [
            write(&name(), ours, old - 1),
            write(&name(), b"un autre logiciel", old),
            write(&upper, ours, old),
            write(&format!("{id}.tmp"), ours, old),
            write(&format!(".{id}.tmp.bak"), ours, old),
            write("coffre.keyforge", ours, old),
        ];
        fs::create_dir(dir.path().join(name())).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&kept[5], dir.path().join(name())).unwrap();
        let sweep = |now| {
            sweep_temporaries(dir.path(), now, |start| start.is_empty() || start.starts_with(b"KFTEST"))
        };
        // Une horloge en retard : rien ne paraît ancien.
        assert_eq!(sweep(Millis(0)), Ok(0));
        assert_eq!(sweep(now), Ok(2));
        assert!(gone.iter().all(|path| !path.exists()) && kept.iter().all(|path| path.exists()));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), if cfg!(unix) { 8 } else { 7 });
    }
}
