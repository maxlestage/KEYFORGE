//! Le verrou de chaque objet donné à Swift, et l'arrêt des paniques.

use keyforge_core::{CoreError, ErrorCode, Result};
use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

/// Une valeur que Swift utilise depuis plusieurs tâches, et que le verrouillage retire. Ensuite,
/// tout appel rend [`ErrorCode::Locked`].
pub(crate) struct Slot<T>(Mutex<Option<T>>);

impl<T> Slot<T> {
    pub(crate) fn new(value: T) -> Self {
        Slot(Mutex::new(Some(value)))
    }

    /// Se sert de la valeur, seul. Si `body` panique, elle est détruite : plus rien ne dit que son
    /// état est sain.
    pub(crate) fn with<R>(&self, body: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
        self.attempt(body).unwrap_or_else(|| Err(defect()))
    }

    /// [`Slot::with`], depuis l'appel d'une session. Une panique a interrompu la session aussi : elle
    /// remonte jusqu'à son verrou, qui la ferme.
    pub(crate) fn within_call<R>(&self, body: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
        self.attempt(body).unwrap_or_else(|| panic::resume_unwind(Box::new(())))
    }

    /// `None` : `body` a paniqué, et la valeur est détruite.
    fn attempt<R>(&self, body: impl FnOnce(&mut T) -> Result<R>) -> Option<Result<R>> {
        let mut slot = self.lock();
        let Some(value) = slot.as_mut() else { return Some(Err(CoreError::locked())) };
        let outcome = catch(|| body(value));
        if outcome.is_none() {
            let broken = slot.take();
            catch(|| drop(broken));
        }
        outcome
    }

    /// Retire la valeur, une fois finis les appels en cours. À l'appelant de la détruire.
    pub(crate) fn take(&self) -> Option<T> {
        self.lock().take()
    }

    fn lock(&self) -> MutexGuard<'_, Option<T>> {
        // Aucune panique ne traverse le verrou : il n'est jamais empoisonné.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Fait un calcul hors de tout objet ; une panique devient [`ErrorCode::Internal`].
pub(crate) fn contain<R>(body: impl FnOnce() -> Result<R>) -> Result<R> {
    catch(body).unwrap_or_else(|| Err(defect()))
}

/// `None` : `body` a paniqué.
fn catch<R>(body: impl FnOnce() -> R) -> Option<R> {
    static QUIET: Once = Once::new();
    // Le message d'une panique peut citer le texte en cause. Seul l'endroit est écrit.
    QUIET.call_once(|| {
        panic::set_hook(Box::new(|info| {
            if let Some(place) = info.location() {
                // Pas `eprintln!` : il panique si la sortie est fermée, et arrêterait l'app.
                let _ =
                    writeln!(io::stderr(), "KeyForge : défaut interne ({}:{})", place.file(), place.line());
            }
        }));
    });
    panic::catch_unwind(AssertUnwindSafe(body)).ok()
}

fn defect() -> CoreError {
    CoreError::new(ErrorCode::Internal, "un défaut de KeyForge a interrompu l'opération")
}
