use crate::audit::{Category, Filter};
use crate::guard::{FindingKind, ReminderKind, Subject, ZoneShift};
use crate::testing::*;
use crate::{ErrorCode, NewIdentityKind, read_certificate};
use keyforge_domain::{
    BackupMode, BackupRecord, Certificate, EventKind, Id, Item, ItemKind, Millis, Payload, SshKey,
};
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

#[test]
fn echeance_d_une_identite_annoncee() {
    let mut test = session();
    let id = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let findings = |test: &TestSession, now| {
        let report = test.session.security_report(now).unwrap();
        let about: Vec<_> = report.about(Subject::Identity(id)).map(|f| f.kind).collect();
        about
    };
    assert!(findings(&test, NOW).is_empty());
    test.session.set_identity_expiry(id, Some(NOW.plus_days(20)), NOW).unwrap();
    assert_eq!(findings(&test, NOW), [FindingKind::ExpiringSoon]);
    assert_eq!(test.session.overview(NOW).unwrap().deadlines[0].subject, Subject::Identity(id));
    assert_eq!(findings(&test, NOW.plus_days(20)), [FindingKind::IdentityExpired]);
}

/// La faiblesse d'une clé se lit dans la clé, pas dans ce que l'entrée en dit.
#[test]
fn cles_et_certificats_faibles() {
    const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../keyforge-identity/tests/fixtures/");
    let read = |name: &str| fs::read_to_string(format!("{FOLDER}{name}")).unwrap();
    let mut test = session();
    let home = test.home();
    let ssh = |public: &str, private: &str| {
        Payload::SshKey(SshKey {
            public_key: public.into(),
            private_key: private.into(),
            ..SshKey::default()
        })
    };
    let certificate = |pem: String| Payload::Certificate(Certificate { pem, ..Certificate::default() });
    let after = |name: &str| read_certificate(read(name).as_bytes(), None).unwrap().not_before.unwrap();
    for (payload, weak) in [
        (ssh(&read("ssh/dsa.pub"), ""), true),
        (ssh(&read("ssh/rsa1024.pub"), ""), true),
        (ssh(&read("ssh/rsa.pub"), ""), false),
        (ssh("", &read("ssh/rsa")), false),
        (ssh("", &read("ssh/ed25519")), false),
        // Rien de lisible, rien à reprocher.
        (ssh("factice", "factice"), false),
        (certificate("factice".into()), false),
        (certificate(read("x509/rsa1024.pem")), true),
        (certificate(read("x509/feuille_sha1.pem")), true),
        (certificate(read("x509/feuille.pem")), false),
        (certificate(read("x509/racine_sha1.pem")), false),
        // L'autorité qui suit, l'utilisateur ne la choisit pas.
        (certificate(read("x509/feuille_pss_sha256.pem") + &read("x509/rsa1024.pem")), false),
    ] {
        let id = test.save(Item::new(home, "Clé", payload, NOW));
        let report = test.session.security_report(NOW).unwrap();
        assert_eq!(report.of_kind(FindingKind::WeakKey).count(), usize::from(weak));
        assert_eq!(report.of_kind(FindingKind::NotYetValid).count(), 0);
        test.session.purge(&[id], NOW).unwrap();
    }
    let pem = read("x509/feuille_md5.pem");
    let id = test.session.import_certificate("Site", pem.as_bytes(), None, NOW).unwrap();
    let kinds = |now| {
        let report = test.session.security_report(now).unwrap();
        let about: Vec<_> = report.about(Subject::Identity(id)).map(|f| f.kind).collect();
        about
    };
    assert_eq!(kinds(NOW), [FindingKind::WeakKey]);
    let before = Millis(after("x509/feuille_md5.pem").0 - 1_000);
    assert_eq!(kinds(before), [FindingKind::WeakKey, FindingKind::NotYetValid]);
}

#[test]
fn rappels_sans_rien_du_coffre() {
    let mut test = session();
    assert!(test.session.reminders(&[], NOW).unwrap().is_empty());
    let home = test.home();
    let mut item = note(home, "Bail de la rue Haute", "x");
    item.expires_at = Some(NOW.plus_days(7));
    test.save(item);
    let id = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    test.session.set_identity_expiry(id, Some(NOW.plus_days(37)), NOW).unwrap();
    let days = test.session.reminders(&[], NOW).unwrap();
    let shown: Vec<_> = days.iter().map(|d| (d.day.month, d.day.day, d.kinds.as_slice())).collect();
    use ReminderKind::{BackupDue, ExpiresInMonth, ExpiresInWeek, ExpiresToday};
    assert_eq!(
        shown,
        [
            (1, 1, &[ExpiresInWeek][..]),
            (1, 8, &[ExpiresToday, ExpiresInMonth]),
            (1, 31, &[ExpiresInWeek]),
            (2, 1, &[BackupDue]),
            (2, 7, &[ExpiresToday]),
        ]
    );
    save_backup(&mut test, &backup(0, BackupMode::Complete));
    assert_eq!(test.session.reminders(&[], NOW.plus_days(10)).unwrap().len(), 3);
    let shift = |utc_offset_minutes| ZoneShift { from: NOW, utc_offset_minutes };
    assert!(test.session.reminders(&[shift(14 * 60), shift(-14 * 60)], NOW).is_ok());
    assert_eq!(code(test.session.reminders(&[shift(14 * 60 + 1)], NOW)), ErrorCode::Invalid);
    assert_eq!(code(test.session.reminders(&[shift(i32::MIN)], NOW)), ErrorCode::Invalid);
    assert_eq!(code(test.session.reminders(&[shift(0); 2_000], NOW)), ErrorCode::Invalid);
}

#[test]
fn messages_en_attente_comptes() {
    let (mut ada, to_bob, mut bob, _) = super::sharing::pair();
    assert_eq!(bob.test.session.overview(NOW).unwrap().waiting_messages, 0);
    for text in ["un", "deux"] {
        let token = ada.write(to_bob, text);
        bob.read(&token).unwrap();
    }
    assert_eq!(bob.test.session.overview(NOW).unwrap().waiting_messages, 2);
    let first = bob.test.session.waiting_messages().unwrap()[0].id;
    bob.test.session.settle_message(first, NOW).unwrap();
    assert_eq!(bob.test.session.overview(NOW).unwrap().waiting_messages, 1);
}
