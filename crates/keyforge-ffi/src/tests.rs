//! Ce que le pont ajoute au cœur : le verrou, le verrouillage, l'arrêt des paniques. Le reste est
//! essayé depuis Swift (`scripts/tester-pont-swift.sh`).

use crate::backup::{BackupRequest, BackupScope, PassphraseCost};
use crate::documents::NewDocument;
use crate::error::{ErrorCode, KeyForgeError, Result};
use crate::guard::{Slot, contain};
use crate::items::{ItemFilter, ItemQuery, ItemState, Login, Payload, new_item};
use crate::migration::{KeyForge1Source, KeyForge1Sources, unreadable_keyforge_1_sources};
use crate::session::{KeyForgeSession, SessionKeys, generate_session_keys};
use crate::tracking::{OperationStep, OperationTracker};
use crate::transfer::ImportOptions;
use keyforge_core::CoreError;
use std::io::Write;
use std::sync::{Arc, mpsc};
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
    session.create_backup(file.clone(), phrase.into(), request, None).unwrap();
    let backup = session.open_backup(file, phrase.into(), None, None).unwrap();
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
    assert_eq!(code(session.preview_restore(backup, strategy, None)), Some(ErrorCode::Locked));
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
        move || session.check_leaks(list, None)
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

/// Verrouiller en arrêtant : le document fait durer la sauvegarde bien plus longtemps que l'essai.
#[test]
fn verrouiller_arrete_une_sauvegarde() {
    let (dir, keys, session) = session();
    let vault = session.vaults().unwrap()[0].id;
    let film = dir.path().join("film.mov");
    std::fs::File::create(&film).unwrap().set_len(200 << 20).unwrap();
    let document = NewDocument { vault, mime: String::new(), title: String::new(), file_name: String::new() };
    session.add_document(film, document, None).unwrap();
    let out = dir.path().join("sauvegarde");
    std::fs::create_dir(&out).unwrap();
    let request = BackupRequest {
        scope: BackupScope::Complete,
        cost: PassphraseCost::Minimum,
        without_damaged_files: false,
    };
    let tracker = OperationTracker::new();
    let backup = thread::spawn({
        let (session, tracker, file) = (session.clone(), tracker.clone(), out.join("copie.keyforge"));
        move || session.create_backup(file, "une phrase assez longue".into(), request, Some(tracker))
    });
    let start = Instant::now();
    while tracker.progress().step != OperationStep::Writing || tracker.progress().done == 0 {
        assert!(start.elapsed() < Duration::from_secs(60), "la sauvegarde n'a pas commencé");
        thread::yield_now();
    }
    let progress = tracker.progress();
    assert!(progress.total >= 200 << 20 && progress.fraction < 1.0, "{progress:?}");
    session.prepare_to_lock();
    let generation = session.lock().unwrap();
    assert_eq!(code(backup.join().unwrap()), Some(ErrorCode::Locked));
    assert!(tracker.is_cancelled());
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);

    let session = KeyForgeSession::open(dir.path().join("KeyForge"), keys, generation).unwrap();
    // Demandé par l'utilisateur, coffre ouvert, l'arrêt se dit autrement ; il peut précéder l'appel.
    let tracker = OperationTracker::new();
    tracker.cancel();
    assert_eq!(code(session.damaged_documents(Some(tracker))), Some(ErrorCode::Cancelled));
    assert!(session.damaged_documents(None).unwrap().is_empty());
}

/// Un long document, une longue liste : le verrouillage annoncé les arrête, le suivi montre où ils en sont.
#[test]
fn verrouiller_arrete_un_document_et_une_liste() {
    let (dir, keys, first) = session();
    let vault = first.vaults().unwrap()[0].id;
    let mut generation = first.lock().unwrap();
    let film = dir.path().join("film.mov");
    std::fs::File::create(&film).unwrap().set_len(400 << 20).unwrap();
    // Une liste assez longue pour durer : l'essai s'arrête bien avant la fin.
    let list = dir.path().join("liste.txt");
    std::fs::write(&list, "0000000000000000000000000000000000000000:1\n".repeat(4_000_000)).unwrap();
    for (step, leaks) in [(OperationStep::Installing, false), (OperationStep::Reading, true)] {
        let session = KeyForgeSession::open(dir.path().join("KeyForge"), keys.clone(), generation).unwrap();
        let tracker = OperationTracker::new();
        let work = thread::spawn({
            let (session, tracker) = (session.clone(), Some(tracker.clone()));
            let (film, list) = (film.clone(), list.clone());
            move || {
                if leaks {
                    return session.check_leaks(list, tracker).map(|_| ());
                }
                let document = NewDocument {
                    vault,
                    mime: String::new(),
                    title: String::new(),
                    file_name: String::new(),
                };
                session.add_document(film, document, tracker).map(|_| ())
            }
        });
        let start = Instant::now();
        while tracker.progress().step != step || tracker.progress().done == 0 {
            assert!(start.elapsed() < Duration::from_secs(60) && !work.is_finished(), "{step:?}");
            thread::yield_now();
        }
        session.prepare_to_lock();
        generation = session.lock().unwrap();
        assert_eq!(code(work.join().unwrap()), Some(ErrorCode::Locked), "{step:?}");
        assert_eq!(std::fs::read_dir(dir.path().join("KeyForge/blobs")).unwrap().count(), 0);
    }
}

/// Le verrouillage annoncé à n'importe quel instant, pendant que d'autres tâches lisent le suivi et lancent
/// des opérations : rien ne se bloque, et chacune finit bien ou dit `locked`, jamais « annulée ».
#[test]
fn annoncer_le_verrouillage_a_tout_instant() {
    let (dir, keys, session) = session();
    let vault = session.vaults().unwrap()[0].id;
    let film = dir.path().join("film.mov");
    std::fs::write(&film, vec![7; 1 << 20]).unwrap();
    let document = NewDocument { vault, mime: String::new(), title: String::new(), file_name: String::new() };
    session.add_document(film, document, None).unwrap();
    let mut generation = session.lock().unwrap();
    for round in 0..40 {
        let session = KeyForgeSession::open(dir.path().join("KeyForge"), keys.clone(), generation).unwrap();
        let (done, finished) = mpsc::channel();
        for _ in 0..3 {
            let (session, done) = (session.clone(), done.clone());
            thread::spawn(move || {
                let outcome = loop {
                    let tracker = OperationTracker::new();
                    let result = session.damaged_documents(Some(tracker.clone()));
                    assert_eq!(tracker.progress().fraction.clamp(0.0, 1.0), tracker.progress().fraction);
                    if let Some(code) = code(result) {
                        break code;
                    }
                };
                done.send(outcome).unwrap();
            });
        }
        thread::sleep(Duration::from_micros(round * 150));
        session.prepare_to_lock();
        generation = session.lock().unwrap();
        for _ in 0..3 {
            let outcome = finished.recv_timeout(Duration::from_secs(30)).expect("interblocage");
            assert_eq!(outcome, ErrorCode::Locked);
        }
    }
}

#[test]
fn chaque_source_illisible_de_keyforge_1_est_nommee() {
    let sources = KeyForge1Sources {
        vault: Some(b"{".as_slice().into()),
        key: Some(b"courte".as_slice().into()),
        cloud_key: Some([1; 32].as_slice().into()),
        identity: Some(b"{}".as_slice().into()),
        ..KeyForge1Sources::default()
    };
    let unreadable = unreadable_keyforge_1_sources(sources.clone()).unwrap();
    let named: Vec<_> = unreadable.iter().map(|unreadable| unreadable.source).collect();
    assert_eq!(named, [KeyForge1Source::Key, KeyForge1Source::Vault, KeyForge1Source::Identity]);
    let (_dir, _, session) = session();
    let Err(KeyForgeError::Core { code, message }) = session.migrate_keyforge_1(sources) else {
        panic!("une source illisible a été acceptée")
    };
    assert_eq!((code, &message), (unreadable[0].failure.code, &unreadable[0].failure.message));
    assert!(unreadable_keyforge_1_sources(KeyForge1Sources::default()).unwrap().is_empty());
}

/// SEC-005 : tout ce que le cœur libère est effacé d'abord, tampons du pont et des bibliothèques compris.
/// Le témoin est sous l'allocateur de l'app : retirer ce dernier, ou n'y passer qu'en partie, se voit ici.
#[test]
fn toute_memoire_rendue_est_effacee() {
    let before = keyforge_memwatch::seen();
    let secret = "hunter2-secret-temoin";
    let (dir, keys, session) = session();
    let vault = session.vaults().unwrap()[0].id;
    let item = new_item(vault, "Banque".into(), login(secret));
    let id = item.id;
    session.save_item(item).unwrap();
    assert!(matches!(session.item(id).unwrap().payload, Payload::Login(l) if l.password.expose() == secret));
    let query = ItemQuery {
        filter: ItemFilter { state: ItemState::Active, ..ItemFilter::default() },
        text: "banque".into(),
        ..ItemQuery::default()
    };
    assert_eq!(session.items(query).unwrap().len(), 1);
    let request = BackupRequest {
        scope: BackupScope::Complete,
        cost: PassphraseCost::Minimum,
        without_damaged_files: false,
    };
    let file = dir.path().join("copie.keyforge");
    session.create_backup(file.clone(), "une phrase assez longue".into(), request, None).unwrap();
    drop(session.open_backup(file, "une phrase assez longue".into(), None, None).unwrap());

    // Un tampon d'UniFFI, lâché sans précaution, puis un texte qui grandit : chaque pas laisse l'ancien.
    drop(uniffi::RustBuffer::from_vec(secret.as_bytes().to_vec()).destroy_into_vec());
    let mut grown = String::new();
    (0..1_000).for_each(|_| grown.push_str(secret));
    drop(grown);

    let generation = session.lock().unwrap();
    drop(KeyForgeSession::open(dir.path().join("KeyForge"), keys, generation).unwrap());
    let after = keyforge_memwatch::seen();
    assert!(after.freed > before.freed + 1_000, "le témoin ne voit rien : {before:?} {after:?}");
    assert_eq!(after.dirty, 0, "zones rendues sans être effacées, depuis le lancement des tests");
}
