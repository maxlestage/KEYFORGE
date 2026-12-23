//! Pannes du disque pendant une écriture : la session répond ce que le disque contient, et
//! continue.

use crate::session::Source;
use crate::testing::disk::{Fault, FaultyDisk};
use crate::testing::*;
use crate::{CoreError, ErrorCode, ItemQuery, Result, Session, SessionKeys};
use keyforge_domain::EventKind;
use keyforge_storage::Store;
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::{MasterKeys, VaultEngine};
use tempfile::TempDir;

/// Une base de quelques entrées, fermée, et ses clés.
fn base() -> (Vec<u8>, SessionKeys) {
    let keys = SessionKeys::generate();
    let masters = MasterKeys { vault: keys.vault.clone(), identity: keys.identity.clone() };
    let disk = FaultyDisk::new(Vec::new());
    let mut engine = VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW).unwrap();
    let home = engine.vaults()[0].id;
    engine.save_item(login(home, "Banque", "ada", "un", ""), NOW).unwrap();
    engine.close().unwrap();
    (disk.current(), keys)
}

fn open(dir: &TempDir, disk: &FaultyDisk, keys: &SessionKeys, expected: Option<u64>) -> Result<Session> {
    Session::open_source(dir.path(), Source::Disk(disk.clone()), keys, expected, NOW)
}

fn titles(session: &Session) -> Vec<String> {
    session.items(&ItemQuery::default()).unwrap().into_iter().map(|item| item.title).collect()
}

/// Joue `operation` en faisant tomber le disque à chaque étape possible. Le disque est réparé
/// juste après la panne, comme une coupure passagère, ou reste plein si `lasting`.
/// `applied` dit si la session reflète l'opération.
fn at_every_step(
    lasting: bool,
    operation: impl Fn(&mut Session) -> Result<()>,
    applied: impl Fn(&Session) -> bool,
    new: Option<&SessionKeys>,
) {
    let (bytes, keys) = base();
    let (mut kept, mut late, mut lost) = (0, 0, 0);
    for step in 0.. {
        let dir = tempfile::tempdir().unwrap();
        let disk = FaultyDisk::new(bytes.clone());
        let mut session = open(&dir, &disk, &keys, None).unwrap();
        let (generation, lines) = (session.generation(), session.journal().len());
        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        if !lasting {
            disk.heal_on_failure();
        }
        let done = operation(&mut session);
        let faulty = disk.heal() > step;
        match (&done, session.engine().is_ok()) {
            (Ok(()), usable) => {
                assert!(usable && applied(&session));
                assert_eq!(session.generation(), generation + 1);
                assert_eq!(session.journal().len(), lines + 1, "le journal suit le changement");
                late += usize::from(faulty);
            }
            (Err(error), true) => {
                assert!(!applied(&session), "{error:?} alors que c'est fait");
                assert_eq!((session.generation(), session.journal().len()), (generation, lines));
                // La session continue sans être rouverte.
                assert_eq!(titles(&session)[0], "Banque");
                kept += 1;
            }
            (Err(_), false) => {
                assert!(lasting, "un disque réparé se rouvre");
                assert_eq!(code(session.vaults()), ErrorCode::NeedsReopen);
                assert_eq!(code(session.change(NOW, |_| Ok(()))), ErrorCode::NeedsReopen);
                lost += 1;
            }
        }
        let expected = session.generation();
        drop(session);
        // Au lancement suivant : les anciennes clés, puis les nouvelles.
        let session = match open(&dir, &disk, &keys, Some(expected)) {
            Err(CoreError { code: ErrorCode::WrongKey, .. }) => {
                open(&dir, &disk, new.unwrap(), Some(expected)).unwrap()
            }
            other => other.unwrap(),
        };
        if done.is_ok() {
            assert!(applied(&session), "confirmé puis perdu");
        }
        drop(session);
        if !faulty {
            assert!(kept + lost > 4 && (lasting || late > 0), "{kept} {late} {lost}");
            return;
        }
        assert!(step < 5_000);
    }
}

fn add_note(session: &mut Session) -> Result<()> {
    let home = session.vaults()?[0].id;
    session.save_item(note(home, "Neuve", "x"), NOW).map(|_| ())
}

#[test]
fn panne_passagere_pendant_un_enregistrement() {
    at_every_step(false, add_note, |session| titles(session).len() == 2, None);
}

#[test]
fn disque_plein_pendant_un_enregistrement() {
    at_every_step(true, add_note, |session| titles(session).len() == 2, None);
}

#[test]
fn coupure_pendant_le_renouvellement_des_cles() {
    let new = SessionKeys::generate();
    for lasting in [false, true] {
        at_every_step(
            lasting,
            |session| session.rotate_keys(&new, later(1)),
            |session| session.key_dates().unwrap().master == later(1) && session.keys() == &new,
            Some(&new),
        );
    }
}

#[test]
fn coupure_pendant_le_renouvellement_des_cles_de_donnees() {
    at_every_step(
        false,
        |session| session.rotate_data_keys(later(1)),
        |session| session.key_dates().unwrap().data == later(1),
        None,
    );
}

/// L'ouverture écrit au journal : une panne passagère à ce moment ne prive pas des mots de passe,
/// et un disque plein se dit.
#[test]
fn panne_pendant_l_ouverture() {
    let (bytes, keys) = base();
    let mut silent = 0;
    for step in 0..60 {
        for lasting in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let disk = FaultyDisk::new(bytes.clone());
            disk.fail_after(step, Fault::DiskFull);
            if !lasting {
                disk.heal_on_failure();
            }
            match open(&dir, &disk, &keys, None) {
                Ok(session) => {
                    assert_eq!(titles(&session), ["Banque"]);
                    let logged = session.journal().iter().any(|event| event.kind == EventKind::Unlocked);
                    silent += usize::from(!logged);
                }
                Err(error) => assert_eq!(error.code, ErrorCode::StorageFull),
            }
            disk.heal();
            assert_eq!(titles(&open(&dir, &disk, &keys, None).unwrap()), ["Banque"]);
        }
    }
    assert!(silent > 0, "aucune ouverture sans journal");
}
