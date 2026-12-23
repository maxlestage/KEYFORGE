//! Suivre et arrêter les opérations longues.

use super::backup::{PHRASE, filled, request};
use super::documents::add;
use crate::testing::*;
use crate::{BackupRequest, BackupScope, ErrorCode, KeyCost, Result, Step, Tracker};
use keyforge_domain::Id;
use keyforge_recovery::Strategy;
use keyforge_testkit::NOW;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SIZE: usize = 400_000;

/// Un coffre avec un document de plusieurs blocs ; rend aussi sa sauvegarde, dans un autre dossier.
fn heavy() -> (TestSession, tempfile::TempDir, PathBuf) {
    let (mut t, ..) = filled();
    let home = t.home();
    add(&mut t, home, "film.mov", &vec![7; SIZE]);
    let out = tempfile::tempdir().unwrap();
    let path = out.path().join("copie.keyforge");
    t.session.create_backup(&path, PHRASE, &request(BackupScope::Archive), NOW).unwrap();
    (t, out, path)
}

/// Fait `operation` en demandant l'arrêt à plusieurs endroits d'une étape.
fn stopped<T>(step: Step, mut operation: impl FnMut(&Arc<Tracker>) -> Result<T>) {
    for done in [0, 1, SIZE as u64 / 2, SIZE as u64 - 1] {
        let tracker = Arc::new(Tracker::stopping_at(step, done));
        let outcome = operation(&tracker).map(|_| ());
        assert_eq!(code(outcome), ErrorCode::Cancelled, "{step:?} {done}");
        assert_eq!(tracker.progress().step, Step::Finished);
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// Arrêtée n'importe où, une sauvegarde ne laisse ni fichier partiel, ni trace, et garde l'ancienne.
#[test]
fn sauvegarde_arretee() {
    let (mut t, out, path) = heavy();
    let old = fs::read(&path).unwrap();
    let generation = t.session.generation();
    let partial = BackupRequest { without_damaged_files: true, ..request(BackupScope::Archive) };
    for step in [Step::Checking, Step::Writing, Step::Reading] {
        stopped(step, |tracker| {
            let done = t.session.tracked(tracker, |s| s.create_backup(&path, PHRASE, &partial, NOW));
            assert_eq!(names(out.path()), ["copie.keyforge"]);
            assert_eq!((t.session.generation(), &fs::read(&path).unwrap()), (generation, &old));
            done
        });
    }
    // Un suivi ne vaut que pour son opération, et compte bien des octets.
    let tracker = Arc::new(Tracker::new());
    let report = t.session.tracked(&tracker, |s| s.create_backup(&path, PHRASE, &partial, NOW)).unwrap();
    let progress = tracker.progress();
    assert_eq!(
        (progress.step, progress.done, progress.total),
        (Step::Finished, progress.total, report.record.size)
    );
    assert!(report.recorded && report.omitted.is_empty());
}

#[test]
fn verification_et_ouverture_arretees() {
    let (mut t, _out, path) = heavy();
    let generation = t.session.generation();
    let limit = KeyCost::LIMIT;
    stopped(Step::Reading, |tracker| {
        t.session.tracked(tracker, |s| s.verify_backup(&path, PHRASE, limit, NOW))
    });
    stopped(Step::Reading, |tracker| {
        let opened = t.session.tracked(tracker, |s| s.open_backup(&path, PHRASE, limit, NOW));
        assert!(names(t.session.staging()).is_empty(), "les fichiers déjà lus sont partis");
        opened
    });
    // Un arrêt n'est pas un dommage : la liste n'est pas rendue à moitié.
    stopped(Step::Checking, |tracker| t.session.tracked(tracker, |s| s.damaged_documents()));
    assert_eq!(t.session.generation(), generation);
}

/// Une restauration arrêtée n'a rien écrit ; trop tard pour l'arrêter, elle est entière.
#[test]
fn restauration_arretee() {
    let (_source, _out, path) = heavy();
    let (mut t, ..) = filled();
    let backup = t.session.open_backup(&path, PHRASE, KeyCost::LIMIT, NOW).unwrap();
    let (generation, files) = (t.session.generation(), names(&t.dir.path().join("blobs")));
    let titles = |t: &TestSession| {
        let items = t.session.items(&crate::ItemQuery::default()).unwrap();
        items.into_iter().map(|item| item.id).collect::<Vec<Id>>()
    };
    let before = titles(&t);
    for strategy in [Strategy::Merge, Strategy::Replace] {
        stopped(Step::Installing, |tracker| {
            let done = t.session.tracked(tracker, |s| s.restore_backup(&backup, strategy, later(1)));
            assert_eq!((t.session.generation(), titles(&t)), (generation, before.clone()));
            assert_eq!(names(&t.dir.path().join("blobs")), files);
            done
        });
    }
    let tracker = Arc::new(Tracker::stopping_at(Step::Verifying, 1));
    let restore = |s: &mut crate::Session| s.restore_backup(&backup, Strategy::Replace, later(1));
    let report = t.session.tracked(&tracker, restore).unwrap();
    assert!(!report.verified, "la relecture n'est pas allée au bout");
    assert!(t.session.damaged_documents().unwrap().is_empty());
    // La refaire répond de tout, et l'aperçu s'arrête aussi.
    stopped(Step::Checking, |tracker| {
        t.session.tracked(tracker, |s| s.preview_restore(&backup, Strategy::Replace, later(2)))
    });
    let again = t.session.restore_backup(&backup, Strategy::Replace, later(2)).unwrap();
    assert!(again.verified);
    assert_eq!((again.changes.summary.created, again.changes.summary.replaced), (0, 0));
}

/// Le temporaire d'une app tuée pendant une sauvegarde part avec la suivante.
#[test]
fn reste_d_une_sauvegarde_interrompue() {
    let (mut t, out, path) = heavy();
    let whole = fs::read(&path).unwrap();
    let left = [&whole[..5_000], &whole[..], b""];
    for data in left {
        let name = out.path().join(format!(".{}.tmp", Id::random()));
        fs::write(&name, data).unwrap();
        fs::File::options().write(true).open(&name).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
    }
    let recent = out.path().join(format!(".{}.tmp", Id::random()));
    fs::write(&recent, &whole).unwrap();
    let now = std::time::UNIX_EPOCH + std::time::Duration::from_millis(NOW.0);
    fs::File::options().write(true).open(&recent).unwrap().set_modified(now).unwrap();
    let mut request = request(BackupScope::Complete);
    request.without_damaged_files = true;
    t.session.create_backup(&path, PHRASE, &request, NOW).unwrap();
    let recent = recent.file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(names(out.path()), [recent, "copie.keyforge".into()]);
}
