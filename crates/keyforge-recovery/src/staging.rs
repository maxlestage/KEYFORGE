use crate::Result;
use keyforge_domain::Id;
use keyforge_files::BlobStore;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

const PREFIX: &str = "restore-";

/// Le dossier où attendent les fichiers d'une sauvegarde pas encore restaurée. Il est
/// toujours neuf (aucun mélange possible avec les fichiers du coffre) et disparaît avec
/// cette valeur.
pub(crate) struct Staging {
    store: BlobStore,
}

impl Staging {
    pub(crate) fn new(parent: &Path) -> Result<Self> {
        let store = BlobStore::new(parent.join(format!("{PREFIX}{}", Id::random())))?;
        // Un fichier déjà sauvegardé se restaure quelle que soit la limite d'import actuelle :
        // sa taille est bornée par celle de la sauvegarde.
        Ok(Staging { store: store.with_max_size(u64::MAX) })
    }

    pub(crate) fn store(&self) -> &BlobStore {
        &self.store
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // Ne suit pas les liens symboliques. En cas d'échec : `sweep_staging`.
        let _ = fs::remove_dir_all(self.store.dir());
    }
}

/// Efface les dossiers temporaires laissés dans `parent` par une restauration interrompue
/// brutalement (app tuée). À appeler au lancement, quand aucune restauration n'est en cours.
/// Rend le nombre de dossiers effacés.
pub fn sweep_staging(parent: &Path) -> Result<u64> {
    let entries = match fs::read_dir(parent) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(0),
        other => other?,
    };
    let mut removed = 0u64;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let ours = name
            .to_str()
            .and_then(|name| name.strip_prefix(PREFIX))
            .is_some_and(|rest| Id::parse(rest).is_some_and(|id| id.to_string() == rest));
        if ours && entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
}
