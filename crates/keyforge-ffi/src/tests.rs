//! Ce que le pont ajoute au cœur : le verrou, le verrouillage, l'arrêt des paniques. Le reste est
//! essayé depuis Swift (`scripts/tester-pont-swift.sh`).

use crate::backup::{BackupRequest, BackupScope, PassphraseCost};
use crate::error::{ErrorCode, KeyForgeError, Result};
use crate::guard::{Slot, contain};
use crate::items::{ItemFilter, ItemQuery, ItemState, Login, Payload, new_item};
use crate::session::{KeyForgeSession, SessionKeys, generate_session_keys};
use crate::transfer::ImportOptions;
use keyforge_core::CoreError;
use std::io::Write;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn code<T>(result: Result<T>) -> Option<ErrorCode> {
    result.err().map(|KeyForgeError::Core { code, .. }| code)
}

fn session() -> (TempDir, SessionKeys, Arc<KeyForgeSession>) {
    let dir = TempDir::new().unwrap();
    let keys = generate_session_keys();
    let session = KeyForgeSession::create(dir.path().join("KeyForge"), keys.clone()).unwrap();
    (dir, keys, session)
}

fn login(password: &str) -> Payload {
    Payload::Login(Login { username: "ada".into(), password: password.into(), ..Login::default() })
}

#[test]
fn verrouiller_ferme_tout() {
    let (dir, keys, session) = session();
    let vault = session.vaults().unwrap()[0].id;
    session.save_item(new_item(vault, "Banque".into(), login("hunter2"))).unwrap();

    let file = dir.path().join("copie.keyforge");
    let phrase = "une phrase assez longue pour une sauvegarde";
    let request = BackupRequest {
        scope: BackupScope::Complete,
        cost: PassphraseCost::Minimum,
        without_damaged_files: false,
    };
    session.create_backup(file.clone(), phrase.into(), request).unwrap();
    let backup = session.open_backup(file, phrase.into(), None).unwrap();
    let csv = dir.path().join("import.csv");
    std::fs::write(&csv, "Title,URL,Username,Password,Notes,OTPAuth\nMail,https://exemple.fr,ada,x,,\n")
        .unwrap();
    let import = session.read_import(csv, ImportOptions::default()).unwrap();

    let generation = session.lock().unwrap().unwrap();
    assert_eq!(code(session.vaults()), Some(ErrorCode::Locked));
    assert_eq!(code(session.generation()), Some(ErrorCode::Locked));
    assert_eq!(session.lock(), Ok(None));

    // Une session rouverte ne se sert pas des objets de l'ancienne.
    let session = KeyForgeSession::open(dir.path().join("KeyForge"), keys, Some(generation)).unwrap();
    let strategy = crate::backup::RestoreStrategy::Merge;
    assert_eq!(code(session.preview_restore(backup, strategy)), Some(ErrorCode::Locked));
    assert_eq!(code(session.preview_import(import, vault)), Some(ErrorCode::Locked));
    let query = ItemQuery {
        filter: ItemFilter { state: ItemState::Active, ..ItemFilter::default() },
        ..ItemQuery::default()
    };
    assert_eq!(session.items(query).unwrap().len(), 1);
}

#[test]
fn une_panique_devient_une_erreur() {
    let slot = Slot::new(1);
    let defect =
        slot.with(|_| -> keyforge_core::Result<()> { panic!("mot de passe : hunter2") }).unwrap_err();
    assert_eq!(defect.code, ErrorCode::Internal);
    assert!(!defect.message.contains("hunter2"));
    // Son état n'est plus sûr : elle est fermée, sans autre dégât.
    assert_eq!(slot.with(|value| Ok(*value)), Err(CoreError::locked()));
    assert_eq!(
        contain(|| -> keyforge_core::Result<()> { panic!("x") }).unwrap_err().code,
        ErrorCode::Internal
    );
}

/// L'essai précédent, dans un processus dont la sortie d'erreur refuse tout.
#[test]
#[cfg(target_os = "linux")]
fn une_panique_impossible_a_signaler_n_arrete_rien() {
    let full = std::fs::File::options().write(true).open("/dev/full").unwrap();
    let mut again = std::process::Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", "tests::une_panique_devient_une_erreur", "--nocapture"]).stderr(full);
    let output = again.output().unwrap();
    assert!(output.status.success(), "{}", output.status);
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
fn une_panique_au_milieu_d_une_restauration_ferme_aussi_la_session() {
    let (_dir, _, session) = session();
    let backup = Slot::new(1);
    let outcome = session.call(|_, _| {
        backup.within_call(|_| -> keyforge_core::Result<()> { panic!("mot de passe : hunter2") })
    });
    assert_eq!(code(outcome), Some(ErrorCode::Internal));
    // Le cœur a été interrompu alors qu'il changeait la session : son état n'est plus sûr.
    assert_eq!(code(session.vaults()), Some(ErrorCode::Locked));
    assert_eq!(backup.with(|value| Ok(*value)), Err(CoreError::locked()));
}

#[test]
fn une_cle_de_mauvaise_taille_est_refusee() {
    let dir = TempDir::new().unwrap();
    let keys = SessionKeys { vault: b"court".as_slice().into(), ..generate_session_keys() };
    assert_eq!(code(KeyForgeSession::create(dir.path().join("KeyForge"), keys)), Some(ErrorCode::Invalid));
    assert!(!dir.path().join("KeyForge").exists());
}

#[test]
fn verrouiller_arrete_la_recherche_de_fuites() {
    let (dir, _, session) = session();
    let vault = session.vaults().unwrap()[0].id;
    session.save_item(new_item(vault, "Banque".into(), login("hunter2"))).unwrap();
    // De quoi lire bien plus longtemps que l'essai.
    let list = dir.path().join("liste.txt");
    let file = std::fs::File::create(&list).unwrap();
    let block = "0000000000000000000000000000000000000000:1\n".repeat(20_000);
    let mut writer = std::io::BufWriter::new(file);
    (0..60).for_each(|_| writer.write_all(block.as_bytes()).unwrap());
    writer.flush().unwrap();

    let start = Instant::now();
    let search = thread::spawn({
        let session = session.clone();
        move || session.check_leaks(list)
    });
    thread::sleep(Duration::from_millis(50));
    session.lock().unwrap();
    let locked = start.elapsed();
    let outcome = code(search.join().unwrap());
    assert!(matches!(outcome, Some(ErrorCode::Refused | ErrorCode::Locked)), "{outcome:?} après {locked:?}");
}

#[test]
fn les_appels_simultanes_se_suivent() {
    let (_dir, _, session) = session();
    let vault = session.vaults().unwrap()[0].id;
    let writers: Vec<_> = (0..4)
        .map(|writer| {
            let session = session.clone();
            thread::spawn(move || {
                for rank in 0..10 {
                    session.save_item(new_item(vault, format!("{writer}-{rank}"), login("x"))).unwrap();
                }
            })
        })
        .collect();
    writers.into_iter().for_each(|writer| writer.join().unwrap());
    assert_eq!(session.vaults().unwrap()[0].active, 40);
}
