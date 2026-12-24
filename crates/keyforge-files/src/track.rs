//! Suivre une opération longue depuis un autre fil, et l'arrêter.

use crate::{FilesError, Result};
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

/// Où en est une opération longue. Chaque étape a son propre compte d'octets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Step {
    /// Pas encore commencée.
    #[default]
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

impl Step {
    const ALL: [Step; 7] = [
        Step::Waiting,
        Step::Checking,
        Step::Writing,
        Step::Reading,
        Step::Installing,
        Step::Verifying,
        Step::Finished,
    ];
}

/// L'avancement d'une opération, à un instant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// L'étape.
    pub step: Step,
    /// Les octets traités dans cette étape.
    pub done: u64,
    /// Les octets de cette étape ; 0 si elle n'en a pas.
    pub total: u64,
}

/// Le suivi d'**une** opération : elle y écrit son avancement, un autre fil le lit ou demande l'arrêt.
///
/// Une demande d'arrêt est prise en compte au bloc suivant (64 Kio), sauf pendant le calcul d'une phrase
/// et la transaction de la base, qui vont à leur terme. Elle est définitive : un suivi ne ressert pas.
#[derive(Debug, Default)]
pub struct Tracker {
    cancelled: AtomicBool,
    step: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
    /// Pour les tests ([`Tracker::stopping_at`]).
    stop_at: Option<(Step, u64)>,
}

impl Tracker {
    /// Un suivi neuf.
    pub fn new() -> Self {
        Self::default()
    }

    /// Un suivi qui demande lui-même l'arrêt à cet endroit : un test s'arrête où il veut, sans dépendre
    /// de la vitesse d'un autre fil.
    #[doc(hidden)]
    pub fn stopping_at(step: Step, done: u64) -> Self {
        Tracker { stop_at: Some((step, done)), ..Self::default() }
    }

    /// Demande l'arrêt : l'opération échouera avec [`FilesError::Cancelled`], sans rien laisser.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Vrai si l'arrêt a été demandé.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// L'avancement. Les trois valeurs sont lues l'une après l'autre : entre deux étapes, elles peuvent
    /// un instant ne pas aller ensemble.
    pub fn progress(&self) -> Progress {
        let total = self.total.load(Ordering::SeqCst);
        Progress { step: self.step(), done: self.done.load(Ordering::SeqCst).min(total), total }
    }

    fn step(&self) -> Step {
        Step::ALL.get(usize::from(self.step.load(Ordering::SeqCst))).copied().unwrap_or_default()
    }

    /// Commence une étape de `total` octets, si l'arrêt n'a pas été demandé.
    pub fn begin(&self, step: Step, total: u64) -> Result<()> {
        self.check()?;
        self.done.store(0, Ordering::SeqCst);
        self.total.store(total, Ordering::SeqCst);
        self.step.store(step as u8, Ordering::SeqCst);
        self.advance(0)
    }

    /// Compte des octets traités ; [`FilesError::Cancelled`] si l'arrêt a été demandé.
    pub fn advance(&self, bytes: usize) -> Result<()> {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        let done = self.done.fetch_add(bytes, Ordering::SeqCst).saturating_add(bytes);
        if self.stop_at.is_some_and(|(step, at)| self.step() == step && done >= at) {
            self.cancel();
        }
        self.check()
    }

    /// [`FilesError::Cancelled`] si l'arrêt a été demandé.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() { Err(FilesError::Cancelled) } else { Ok(()) }
    }

    /// Note la fin de l'opération.
    pub fn finish(&self) {
        self.step.store(Step::Finished as u8, Ordering::SeqCst);
    }

    /// `inner`, dont chaque lecture avance le suivi et s'interrompt avec lui.
    pub fn reader<R: Read>(&self, inner: R) -> Tracked<'_, R> {
        Tracked { inner, tracker: self }
    }
}

/// Un lecteur suivi ([`Tracker::reader`]).
#[derive(Debug)]
pub struct Tracked<'t, R> {
    inner: R,
    tracker: &'t Tracker,
}

impl<R: Read> Read for Tracked<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.tracker.check().map_err(|_| io::Error::other(Stopped))?;
        let read = self.inner.read(buffer)?;
        let _ = self.tracker.advance(read);
        Ok(read)
    }
}

/// L'arrêt demandé, le temps de traverser une [`io::Error`] : [`FilesError`] l'y reconnaît.
#[derive(Debug, thiserror::Error)]
#[error("opération annulée")]
pub(crate) struct Stopped;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avancement_et_arret() {
        let tracker = Tracker::new();
        assert_eq!(tracker.progress(), Progress::default());
        tracker.begin(Step::Reading, 10).unwrap();
        let mut reader = tracker.reader([7u8; 20].as_slice());
        let mut buffer = [0; 6];
        reader.read_exact(&mut buffer).unwrap();
        assert_eq!(tracker.progress(), Progress { step: Step::Reading, done: 6, total: 10 });
        reader.read_exact(&mut buffer).unwrap();
        // Une taille annoncée trop petite ne fait pas dépasser la fin.
        assert_eq!(tracker.progress().done, 10);
        tracker.cancel();
        let error = reader.read(&mut buffer).unwrap_err();
        assert_eq!(FilesError::from(error), FilesError::Cancelled);
        assert_eq!(tracker.begin(Step::Writing, 1), Err(FilesError::Cancelled));
        assert_eq!(tracker.progress().step, Step::Reading);
        tracker.finish();
        assert_eq!(tracker.progress().step, Step::Finished);
    }

    #[test]
    fn chaque_etape_se_relit() {
        for (rank, step) in Step::ALL.into_iter().enumerate() {
            assert_eq!(step as usize, rank);
        }
    }
}
