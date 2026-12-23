use crate::audit::{Category, Filter};
use crate::guard::{FindingKind, Subject};
use crate::testing::*;
use crate::{ErrorCode, NewIdentityKind};
use keyforge_domain::{BackupMode, BackupRecord, EventKind, Id, ItemKind, Payload};
use keyforge_testkit::{NOW, api_secret, login, note};
use std::fs;
use std::sync::atomic::AtomicBool;

const STRONG: &str = "x9$Kq2!vLm7#Rt4z";

fn backup(created_at: u64, mode: BackupMode) -> BackupRecord {
    BackupRecord {
        id: Id::random(),
        created_at: later(created_at),
        mode,
        items: 1,
        size: 1,
        sha256: "00".into(),
        verified_at: Some(NOW),
    }
}

fn save_backup(test: &mut TestSession, backup: &BackupRecord) {
    test.session
        .change(NOW, |change| {
            change.tx.put(backup)?;
            change.log(EventKind::BackupCreated, Some(backup.id), None)
        })
        .unwrap();
}

#[test]
fn rapport_sur_le_contenu_reel() {
    let mut test = session();
    assert_eq!(test.session.security_report(NOW).unwrap().score, None, "rien à noter");
    let home = test.home();
    let weak = test.save(login(home, "Banque", "ada", "123456", "https://banque.example"));
    let same = test.save(login(home, "Forum", "ada", "123456", ""));
    test.save(login(home, "Courriel", "ada", STRONG, ""));
    let report = test.session.security_report(NOW).unwrap();
    assert_eq!((report.items, report.passwords), (3, 3));
    assert_eq!(report.of_kind(FindingKind::WeakPassword).count(), 2);
    let reused = report.of_kind(FindingKind::ReusedPassword).next().unwrap();
    assert!(reused.subjects.contains(&Subject::Item(weak)) && reused.subjects.contains(&Subject::Item(same)));
    let score = report.score.clone().unwrap();
    let lost: u32 = score.deductions.iter().map(|d| u32::from(d.points)).sum();
    assert_eq!(u32::from(score.value) + lost, 100);
    assert!(score.deductions.iter().all(|d| !d.explanation.is_empty()));
    assert!(!format!("{report:?}").contains("123456"));

    // Corriger et sauvegarder remonte le score au maximum.
    test.session.purge(&[same], NOW).unwrap();
    let fixed = with_password(test.session.item(weak).unwrap(), "Un-autre=Tr3s_long&mot");
    test.save(fixed);
    save_backup(&mut test, &backup(0, BackupMode::Complete));
    assert_eq!(test.session.security_report(NOW).unwrap().score.unwrap().value, 100);
}

#[test]
fn etat_d_ensemble() {
    let mut test = session();
    let work = test.vault("Travail");
    let mut soon = note(work, "Bientôt", "x");
    soon.expires_at = Some(NOW.plus_days(30));
    let soon = test.save(soon);
    let mut late = api_secret(work, "CLE", "valeur");
    if let Payload::ApiSecret(api) = &mut late.payload {
        api.rotate_every_days = Some(1);
        api.rotated_at = Some(keyforge_domain::Millis(NOW.0 - 9 * keyforge_domain::Millis::DAY));
    }
    let late = test.save(late);
    let mut far = note(work, "Plus tard", "x");
    far.expires_at = Some(NOW.plus_days(31));
    let far = test.save(far);
    let archived = test.save(note(work, "Archivée", "x"));
    test.session.set_archived(&[archived], true, NOW).unwrap();
    let trashed = test.save(note(work, "Jetée", "x"));
    test.session.trash(&[trashed], NOW).unwrap();
    test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let gone = test.session.create_identity("Ancienne", NewIdentityKind::Signing, NOW).unwrap();
    test.session.revoke_identity(gone, "essai", NOW).unwrap();
    let complete = backup(1, BackupMode::Complete);
    for record in [&backup(0, BackupMode::Archive), &complete, &backup(2, BackupMode::Selective)] {
        save_backup(&mut test, record);
    }

    let overview = test.session.overview(NOW).unwrap();
    assert_eq!((overview.vaults, overview.archived, overview.trashed), (2, 1, 1));
    let counts: Vec<_> = overview.items.iter().map(|c| (c.kind, c.count)).collect();
    assert_eq!(counts, [(ItemKind::SecureNote, 2), (ItemKind::ApiSecret, 1)]);
    assert_eq!((overview.identities, overview.contacts), (1, 0));
    assert_eq!(overview.last_backup, Some(complete));
    let subjects: Vec<_> = overview.deadlines.iter().map(|d| (d.subject, d.title.as_str())).collect();
    assert_eq!(subjects, [(Subject::Item(late), "CLE"), (Subject::Item(soon), "Bientôt")]);
    assert_eq!(overview.recent.len(), 5);
    assert_eq!(overview.recent[0].kind, EventKind::BackupCreated);
    // Un jour de plus, et la troisième est annoncée à son tour.
    let next = test.session.overview(NOW.plus_days(1)).unwrap();
    assert!(next.deadlines.iter().any(|d| d.subject == Subject::Item(far)));
}

#[test]
fn liste_de_fuites_locale() {
    let mut test = session();
    let home = test.home();
    let leaked = test.save(login(home, "Banque", "ada", "password", ""));
    test.save(login(home, "Forum", "ada", STRONG, ""));
    let path = test.dir.path().join("liste.txt");
    let go = AtomicBool::new(false);
    assert_eq!(code(test.session.check_leaks(&path, &go)), ErrorCode::NotFound);
    fs::write(&path, "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8:12\r\n").unwrap();
    let generation = test.session.generation();
    let check = test.session.check_leaks(&path, &go).unwrap();
    assert_eq!((check.passwords, check.hashes), (2, 1));
    assert_eq!((check.exposed[0].item, check.exposed[0].seen, check.exposed.len()), (leaked, 12, 1));
    assert_eq!(test.session.generation(), generation);
    assert_eq!(code(test.session.check_leaks(&path, &AtomicBool::new(true))), ErrorCode::Refused);
    fs::write(&path, "ce n'est pas une liste").unwrap();
    assert_eq!(code(test.session.check_leaks(&path, &go)), ErrorCode::Unsupported);
    assert!(test.session.check_leaks(test.dir.path(), &go).is_err());
}

#[test]
fn journal_filtre_resume_efface() {
    let mut test = session();
    let home = test.home();
    let id = test.save_at(note(home, "Mémo", "x"), later(1));
    test.session.log_secret_access(id, later(2)).unwrap();
    test.session.log_secret_access(id, later(3)).unwrap();
    let about = Filter { subject: Some(id), ..Filter::default() };
    let kinds: Vec<_> = test.session.events(&about).unwrap().iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EventKind::SecretAccessed, EventKind::ItemCreated]);
    let summary = test.session.journal_summary(&about, 60).unwrap();
    assert_eq!((summary.total, summary.by_day.len()), (3, 1));
    let access = Filter { category: Some(Category::Access), ..Filter::default() };
    assert_eq!(test.session.events(&access).unwrap().len(), 1);
    assert_eq!(code(test.session.journal_summary(&about, 100_000)), ErrorCode::Invalid);
    let backwards = Filter { from: Some(later(2)), until: Some(later(1)), ..Filter::default() };
    assert_eq!(code(test.session.events(&backwards)), ErrorCode::Invalid);

    let lines = test.session.journal().len() as u64;
    assert_eq!(test.session.clear_journal(later(4)).unwrap(), lines);
    let left = test.session.events(&Filter::default()).unwrap();
    assert_eq!((left.len(), left[0].kind, left[0].count), (1, EventKind::JournalCleared, Some(lines)));
    test.session.verify().unwrap();
    let test = test.reopen(later(5));
    let kinds: Vec<_> = test.session.journal().iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EventKind::JournalCleared, EventKind::Locked, EventKind::Unlocked]);
}
