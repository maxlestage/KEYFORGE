//! Isoler redb. Sa documentation prévient qu'un fichier modifié hors de lui peut le faire
//! paniquer (et ses assertions internes le font en version de débogage). Une panique ne doit
//! jamais traverser l'app : elle est rattrapée ici, au plus près de l'appel, et la base est
//! mise hors service jusqu'à sa réouverture, qui revérifie tout.
//!
//! Suppose `panic = "unwind"`, le réglage par défaut de tous les profils du projet.

use crate::{Result, StorageError};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

/// Le fusible d'une base : une fois sauté, plus aucun appel n'atteint redb.
#[derive(Debug, Default)]
pub(crate) struct Fuse(AtomicBool);

impl Fuse {
    /// Appelle redb. Une panique devient [`StorageError::Corrupted`].
    pub(crate) fn run<T, E: Into<StorageError>>(
        &self,
        operation: impl FnOnce() -> core::result::Result<T, E>,
    ) -> Result<T> {
        if self.is_blown() {
            return Err(StorageError::NeedsReopen);
        }
        let result = isolate(operation);
        if matches!(result, Err(StorageError::Corrupted | StorageError::NeedsReopen)) {
            self.blow();
        }
        result
    }

    /// Vrai si la base est hors service.
    pub(crate) fn is_blown(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Met la base hors service.
    pub(crate) fn blow(&self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Exécute `operation` en rattrapant une panique.
///
/// `AssertUnwindSafe` est légitime : après une panique, l'appelant jette ce que l'opération
/// touchait (la base n'est pas encore ouverte) ou fait sauter le fusible.
pub(crate) fn isolate<T, E: Into<StorageError>>(
    operation: impl FnOnce() -> core::result::Result<T, E>,
) -> Result<T> {
    match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err(StorageError::Corrupted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_panique_fait_sauter_le_fusible() {
        let fuse = Fuse::default();
        assert!(fuse.run(|| Ok::<_, StorageError>(1)).is_ok());
        let result = fuse.run(|| -> Result<()> { panic!("page illisible") });
        assert!(matches!(result, Err(StorageError::Corrupted)));
        let after = fuse.run(|| Ok::<_, StorageError>(1));
        assert!(matches!(after, Err(StorageError::NeedsReopen)));
    }

    #[test]
    fn une_erreur_ordinaire_ne_le_fait_pas_sauter() {
        let fuse = Fuse::default();
        assert!(matches!(fuse.run(|| Err::<(), _>(StorageError::TooLarge)), Err(StorageError::TooLarge)));
        assert!(fuse.run(|| Ok::<_, StorageError>(1)).is_ok());
    }
}
