//! Suivre et arrêter les opérations longues.

use super::backup::{PHRASE, filled, request};
use super::documents::{add, outside};
use crate::testing::*;
use crate::{BackupRequest, BackupScope, ErrorCode, KeyCost, NewDocument, Result, Step, Tracker};
use keyforge_domain::Id;
use keyforge_recovery::Strategy;
use keyforge_testkit::NOW;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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

/// Une sauvegarde de KeyForge 1 se lit d'un coup : l'arrêt demandé avant, pendant ou à la fin vaut.
#[test]
fn verification_de_keyforge_1_arretee() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vectors/legacy");
    let secrets: serde_json::Value =
        serde_json::from_slice(&fs::read(folder.join("secrets.json")).unwrap()).unwrap();
    let (path, phrase) = (folder.join("backup-v4.txt"), secrets["phrase"].as_str().unwrap());
    let size = fs::metadata(&path).unwrap().len();
    let mut t = session();
    let generation = t.session.generation();
    for done in [0, 1, size] {
        let tracker = Arc::new(Tracker::stopping_at(Step::Reading, done));
        let verify = |s: &mut crate::Session| s.verify_backup(&path, phrase, KeyCost::LIMIT, NOW);
        assert_eq!(code(t.session.tracked(&tracker, verify)), ErrorCode::Cancelled, "{done}");
        assert_eq!(t.session.generation(), generation);
    }
    let tracker = Arc::new(Tracker::new());
    t.session.tracked(&tracker, |s| s.verify_backup(&path, phrase, KeyCost::LIMIT, NOW)).unwrap();
    assert_eq!((tracker.progress().done, tracker.progress().total), (size, size));
}

/// Arrêtés n'importe où, ajouter, remplacer et exporter un document ne laissent ni entrée, ni chiffré
/// orphelin, ni copie en clair.
#[test]
fn document_arrete() {
    let mut t = session();
    let (home, blobs) = (t.home(), t.dir.path().join("blobs"));
    let film = add(&mut t, home, "film.mov", &vec![7; SIZE]);
    let other = outside(&t, "autre.mov", &vec![8; SIZE]);
    let new = NewDocument { vault: home, title: String::new(), file_name: String::new(), mime: "x/y".into() };
    let (generation, files) = (t.session.generation(), names(&blobs));
    let check = |t: &TestSession| {
        assert_eq!((t.session.generation(), names(&blobs)), (generation, files.clone()));
        assert!(names(t.session.staging()).is_empty(), "une copie en clair est restée");
    };
    stopped(Step::Installing, |tracker| {
        let done = t.session.tracked(tracker, |s| s.add_document(&other, &new, NOW));
        check(&t);
        done
    });
    stopped(Step::Installing, |tracker| {
        let done = t.session.tracked(tracker, |s| s.replace_document(film, &other, "", "x/y", NOW));
        check(&t);
        done
    });
    stopped(Step::Writing, |tracker| {
        let done = t.session.tracked(tracker, |s| s.export_document(film, NOW));
        check(&t);
        done
    });
    // Au tout dernier octet, il est encore temps : rien n'est inscrit.
    for step in [Step::Installing, Step::Writing] {
        let tracker = Arc::new(Tracker::stopping_at(step, SIZE as u64));
        let done = t.session.tracked(&tracker, |s| match step {
            Step::Installing => s.add_document(&other, &new, NOW).map(|_| ()),
            _ => s.export_document(film, NOW).map(|_| ()),
        });
        assert_eq!(code(done), ErrorCode::Cancelled);
        check(&t);
    }

    // Menés à leur terme, ils comptent chaque octet.
    let whole = |tracker: &Tracker| {
        let progress = tracker.progress();
        assert_eq!(
            (progress.step, progress.done, progress.total),
            (Step::Finished, SIZE as u64, SIZE as u64)
        );
    };
    let tracker = Arc::new(Tracker::new());
    let id = t.session.tracked(&tracker, |s| s.add_document(&other, &new, NOW)).unwrap();
    whole(&tracker);
    let tracker = Arc::new(Tracker::new());
    let copy = t.session.tracked(&tracker, |s| s.export_document(id, NOW)).unwrap();
    whole(&tracker);
    assert_eq!(fs::read(copy).unwrap(), vec![8; SIZE]);
    // Redonner le même fichier relit l'ancien : arrêtée là, la vérification ne passe pas pour un dommage.
    let generation = t.session.generation();
    let tracker = Arc::new(Tracker::stopping_at(Step::Installing, SIZE as u64 + 1));
    let same = |s: &mut crate::Session| s.replace_document(id, &other, "", "x/y", later(1));
    assert_eq!(code(t.session.tracked(&tracker, same)), ErrorCode::Cancelled);
    assert_eq!((t.session.generation(), names(&blobs).len()), (generation, 2));
    t.session.verify_document(id).unwrap();
}

/// Une liste de fuites, suivie et arrêtée. Les deux façons de l'arrêter se distinguent.
#[test]
fn recherche_de_fuites_arretee() {
    let mut t = session();
    t.save(keyforge_testkit::login(t.home(), "Banque", "ada", "password", ""));
    let line = "0000000000000000000000000000000000000000:1\n";
    let list = outside(&t, "liste.txt", line.repeat(SIZE / line.len() + 1).as_bytes());
    let size = fs::metadata(&list).unwrap().len();
    let go = AtomicBool::new(false);
    stopped(Step::Reading, |tracker| t.session.tracked(tracker, |s| s.check_leaks(&list, &go)));
    let tracker = Arc::new(Tracker::new());
    let checked = t.session.tracked(&tracker, |s| s.check_leaks(&list, &go)).unwrap();
    assert_eq!((checked.passwords, checked.exposed.len()), (1, 0));
    assert_eq!((tracker.progress().done, tracker.progress().total), (size, size));
    let stop = AtomicBool::new(true);
    let refused = t.session.tracked(&Arc::new(Tracker::new()), |s| s.check_leaks(&list, &stop));
    assert_eq!(code(refused), ErrorCode::Refused);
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
