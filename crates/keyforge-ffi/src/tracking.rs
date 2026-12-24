//! Suivre une opération longue depuis une autre tâche, et l'arrêter.

use crate::session::KeyForgeSession;
use keyforge_core::{CoreError, Session, Tracker};
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

pub(crate) type OperationStep = keyforge_core::Step;

/// Où en est une opération longue.
#[uniffi::remote(Enum)]
pub enum OperationStep {
    /// Pas encore commencée.
    Waiting,
    /// Relit les fichiers du coffre.
    Checking,
    /// Écrit la sauvegarde, ou la copie d'un document.
    Writing,
    /// Lit et vérifie la sauvegarde, ou lit la liste de fuites.
    Reading,
    /// Range dans le coffre les fichiers de la sauvegarde, ou celui d'un document.
    Installing,
    /// Relit ce qui vient d'être restauré : c'est fait, l'arrêter ne défait rien.
    Verifying,
    /// Terminée, bien ou mal.
    Finished,
}

/// L'avancement d'une opération, à un instant.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OperationProgress {
    /// L'étape.
    pub step: OperationStep,
    /// Les octets traités dans cette étape.
    pub done: u64,
    /// Les octets de cette étape ; 0 si elle n'en a pas.
    pub total: u64,
    /// La part faite de cette étape, entre 0 et 1.
    pub fraction: f64,
}

/// Le suivi d'**une** opération : à créer avant elle, à lui passer, puis à lire ou à arrêter depuis
/// n'importe quelle tâche, sans attendre. Un suivi ne ressert pas.
#[derive(uniffi::Object)]
pub struct OperationTracker(Arc<Tracker>);

#[uniffi::export]
impl OperationTracker {
    /// Un suivi neuf.
    #[uniffi::constructor]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Arc<Self> {
        Arc::new(OperationTracker(Arc::default()))
    }

    /// Demande l'arrêt et revient aussitôt. L'opération échoue avec `cancelled` au bloc suivant, sans rien
    /// laisser. Le calcul d'une phrase et l'écriture dans la base vont à leur terme.
    pub fn cancel(&self) {
        self.0.cancel();
    }

    /// Vrai si l'arrêt a été demandé.
    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }

    /// L'avancement, à relire quelques fois par seconde.
    pub fn progress(&self) -> OperationProgress {
        let keyforge_core::Progress { step, done, total } = self.0.progress();
        let fraction = if total == 0 { 0.0 } else { done as f64 / total as f64 };
        OperationProgress { step, done, total, fraction }
    }
}

impl KeyForgeSession {
    /// Fait une opération longue sous `tracker`, ou sous un suivi à elle : `prepareToLock`
    /// l'arrête dans les deux cas.
    pub(crate) fn tracked<T>(
        &self,
        session: &mut Session,
        tracker: Option<Arc<OperationTracker>>,
        operation: impl FnOnce(&mut Session) -> keyforge_core::Result<T>,
    ) -> keyforge_core::Result<T> {
        let tracker = tracker.map(|tracker| tracker.0.clone()).unwrap_or_default();
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = Some(tracker.clone());
        // Un verrouillage annoncé juste avant n'a pas vu ce suivi : il a laissé cette marque.
        if self.is_interrupting() {
            tracker.cancel();
        }
        let result = session.tracked(&tracker, operation);
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = None;
        // L'app a demandé le verrouillage, pas l'utilisateur l'annulation.
        match result {
            Err(error) if error.code == keyforge_core::ErrorCode::Cancelled && self.is_interrupting() => {
                Err(CoreError::locked())
            }
            other => other,
        }
    }

    fn is_interrupting(&self) -> bool {
        self.interrupting.load(Ordering::SeqCst)
    }

    /// Demande l'arrêt de l'opération suivie en cours, s'il y en a une, et de celles d'après.
    pub(crate) fn interrupt(&self) {
        self.interrupting.store(true, Ordering::SeqCst);
        if let Some(tracker) = &*self.running.lock().unwrap_or_else(PoisonError::into_inner) {
            tracker.cancel();
        }
    }
}
