//! Des suites d'opérations au hasard, comparées à la base rouverte.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::disk::FaultyDisk;
use common::*;
use keyforge_domain::*;
use keyforge_storage::Store;
use keyforge_testkit::{NOW, login};
use keyforge_vault::{Result, *};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Op {
    Save(usize, u8, u8),
    Document(u8),
    Trash(usize),
    Restore(usize),
    Archive(usize),
    Purge(usize),
    PurgeExpired,
    Duplicate(usize),
    Move(usize, usize),
    RestoreRevision(usize),
    CreateVault,
    DeleteVault(usize),
    RotateData,
    RotateMaster,
    Abort(usize),
}

fn op() -> impl Strategy<Value = Op> {
    let i = 0usize..64;
    prop_oneof![
        6 => (i.clone(), 0u8..4, 0u8..4).prop_map(|(i, t, p)| Op::Save(i, t, p)),
        2 => (0u8..4).prop_map(Op::Document),
        1 => i.clone().prop_map(Op::Trash),
        1 => i.clone().prop_map(Op::Restore),
        1 => i.clone().prop_map(Op::Archive),
        1 => i.clone().prop_map(Op::Purge),
        1 => Just(Op::PurgeExpired),
        2 => i.clone().prop_map(Op::Duplicate),
        3 => (i.clone(), i.clone()).prop_map(|(i, v)| Op::Move(i, v)),
        2 => i.clone().prop_map(Op::RestoreRevision),
        1 => Just(Op::CreateVault),
        1 => i.clone().prop_map(Op::DeleteVault),
        1 => Just(Op::RotateData),
        1 => Just(Op::RotateMaster),
        1 => i.prop_map(Op::Abort),
    ]
}

fn pick(ids: &[Id], i: usize) -> Option<Id> {
    if ids.is_empty() { None } else { Some(ids[i % ids.len()]) }
}

fn apply(engine: &mut VaultEngine, masters: &mut MasterKeys, op: &Op, now: Millis) -> Result<()> {
    let items = engine.ids::<Item>();
    let vaults = engine.ids::<Vault>();
    let on = |i: usize| pick(&items, i).ok_or(VaultError::NotFound);
    match op {
        Op::Save(i, title, secret) => {
            let (title, secret) = (format!("Titre {title}"), format!("p{secret}"));
            let item = match on(*i) {
                Ok(id) if i % 3 != 0 => {
                    let mut item = engine.item(id).unwrap().clone();
                    item.title = title;
                    item.notes = secret.as_str().into();
                    item
                }
                _ => login(pick(&vaults, *i).unwrap(), &title, "ada", &secret, ""),
            };
            engine.save_item(item, now).map(|_| ())
        }
        Op::Document(v) => {
            let file = file_record(pick(&vaults, usize::from(*v)).unwrap(), "f.pdf");
            engine.transaction(|tx| {
                tx.put(&file)?;
                tx.put(&document(&file))
            })
        }
        Op::Trash(i) => engine.trash(on(*i)?, now),
        Op::Restore(i) => engine.restore(on(*i)?, now),
        Op::Archive(i) => engine.archive(on(*i)?, now),
        Op::Purge(i) => engine.purge(on(*i)?),
        Op::PurgeExpired => engine.purge_expired_trash(now.plus_days(30)).map(|_| ()),
        Op::Duplicate(i) => engine.duplicate(on(*i)?, now).map(|_| ()),
        Op::Move(i, v) => engine.move_to(on(*i)?, pick(&vaults, *v).unwrap(), now),
        Op::RestoreRevision(i) => {
            let revision = pick(&engine.ids::<Revision>(), *i).ok_or(VaultError::NotFound)?;
            engine.restore_revision(revision, now).map(|_| ())
        }
        Op::CreateVault => engine.create_vault("Autre", now).map(|_| ()),
        Op::DeleteVault(v) => engine.delete_vault(pick(&vaults, *v).unwrap()),
        Op::RotateData => engine.rotate_data_keys(now),
        Op::RotateMaster => {
            let new = MasterKeys::random();
            engine.rotate_master(&new, now)?;
            *masters = new;
            Ok(())
        }
        Op::Abort(i) => {
            let id = on(*i)?;
            let before = dump(engine);
            let result: Result<()> = engine.transaction(|tx| {
                let vault = tx.create_vault("Bref", now)?.id;
                tx.move_to(id, vault, now)?;
                tx.duplicate(id, now)?;
                tx.purge(id)?;
                Err(VaultError::NotFound)
            });
            assert!(result.is_err());
            assert_eq!(dump(engine), before);
            Ok(())
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn la_memoire_et_le_disque_disent_la_meme_chose(ops in proptest::collection::vec(op(), 1..40)) {
        let disk = FaultyDisk::new(Vec::new());
        let mut masters = MasterKeys::random();
        let mut engine =
            VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW).unwrap();
        for (i, op) in ops.iter().enumerate() {
            let generation = engine.generation();
            match apply(&mut engine, &mut masters, op, later(i as u64)) {
                Ok(()) => prop_assert!(engine.generation() - generation <= 1),
                Err(VaultError::NotFound | VaultError::LastVault) => {
                    prop_assert_eq!(engine.generation(), generation);
                }
                Err(error) => panic!("{op:?} : {error:?}"),
            }
        }
        engine.verify().unwrap();
        // Aucun document sans son fichier, aucun fichier que personne ne cite.
        let files = engine.ids::<FileRecord>();
        let mut cited: Vec<Id> = engine.all::<Item>().unwrap().into_iter()
            .chain(engine.all::<Revision>().unwrap().into_iter().map(|r| r.item))
            .filter_map(|item| match item.payload { Payload::Document(d) => Some(d.file), _ => None })
            .collect();
        cited.sort();
        cited.dedup();
        prop_assert_eq!(files, cited);

        let copy = VaultEngine::open(
            Store::with_backend(FaultyDisk::new(disk.synced())).unwrap(),
            &masters,
            Some(engine.generation()),
        ).unwrap();
        prop_assert_eq!(dump(&copy), dump(&engine));
        for id in engine.ids::<Item>() {
            prop_assert_eq!(copy.revisions(id).unwrap(), engine.revisions(id).unwrap());
        }
    }
}
