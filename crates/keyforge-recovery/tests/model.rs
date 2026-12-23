//! Des restaurations au hasard, exécutées sur un vrai coffre : deux appareils divergent, une
//! sauvegarde passe de l'un à l'autre.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::Device;
use keyforge_domain::*;
use keyforge_recovery::{Existing, Strategy as Restore};
use keyforge_testkit::{NOW, login};
use keyforge_vault::{HISTORY_MAX, VaultError};
use proptest::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
enum Op {
    Add(usize),
    Edit(usize, u8),
    AddDocument(usize, u8),
    ReplaceDocument(usize, u8),
    Move(usize, usize),
    Duplicate(usize),
    Purge(usize),
    AddVault,
    DeleteVault(usize),
}

fn op() -> impl Strategy<Value = Op> {
    let i = 0usize..16;
    prop_oneof![
        3 => i.clone().prop_map(Op::Add),
        4 => (i.clone(), any::<u8>()).prop_map(|(i, t)| Op::Edit(i, t)),
        2 => (i.clone(), any::<u8>()).prop_map(|(v, d)| Op::AddDocument(v, d)),
        3 => (i.clone(), any::<u8>()).prop_map(|(i, d)| Op::ReplaceDocument(i, d)),
        3 => (i.clone(), i.clone()).prop_map(|(i, v)| Op::Move(i, v)),
        2 => i.clone().prop_map(Op::Duplicate),
        1 => i.clone().prop_map(Op::Purge),
        2 => Just(Op::AddVault),
        1 => i.prop_map(Op::DeleteVault),
    ]
}

fn pick(ids: &[Id], i: usize) -> Option<Id> {
    ids.get(i.checked_rem(ids.len())?).copied()
}

fn play(device: &mut Device, ops: &[Op], clock: &mut u64) {
    for op in ops {
        *clock += 1;
        let now = Millis(NOW.0 + *clock);
        let (items, vaults) = (device.vault.ids::<Item>(), device.vault.ids::<Vault>());
        let document = |device: &mut Device, vault, data: u8| device.document(vault, &[data; 40], now);
        let result = match op {
            Op::Add(v) => {
                let item = login(pick(&vaults, *v).unwrap(), "Banque", "ada", "s3cret", "");
                device.vault.save_item(item, now).map(drop)
            }
            Op::Edit(i, title) => pick(&items, *i).map_or(Ok(()), |id| {
                let item = Item { title: format!("t{title}"), ..device.vault.item(id).unwrap().clone() };
                device.vault.save_item(item, now).map(drop)
            }),
            Op::AddDocument(v, data) => {
                document(device, pick(&vaults, *v).unwrap(), *data);
                Ok(())
            }
            Op::ReplaceDocument(i, data) => pick(&items, *i).map_or(Ok(()), |id| {
                let old = device.vault.item(id).unwrap().clone();
                let new = document(device, old.vault, *data);
                device.vault.transaction(|tx| {
                    tx.save_item(Item { payload: new.payload, ..old }, now)?;
                    tx.purge(new.id)
                })
            }),
            Op::Move(i, v) => pick(&items, *i)
                .map_or(Ok(()), |id| device.vault.move_to(id, pick(&vaults, *v).unwrap(), now)),
            Op::Duplicate(i) => {
                pick(&items, *i).map_or(Ok(()), |id| device.vault.duplicate(id, now).map(drop))
            }
            Op::Purge(i) => pick(&items, *i).map_or(Ok(()), |id| device.vault.purge(id)),
            Op::AddVault => device.vault.create_vault("Autre", now).map(drop),
            Op::DeleteVault(v) => match device.vault.delete_vault(pick(&vaults, *v).unwrap()) {
                Err(VaultError::LastVault) => Ok(()),
                other => other,
            },
        };
        result.unwrap();
    }
}

/// Une entrée sans ce que la restauration a le droit de changer.
fn content(item: &Item) -> (Id, String, String) {
    (item.id, item.title.clone(), serde_json::to_string(&item.payload).unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn restaurer_sur_un_vrai_coffre(
        before in proptest::collection::vec(op(), 0..14),
        after in proptest::collection::vec(op(), 0..14),
        same_device in any::<bool>(),
        archive in any::<bool>(),
        strategy in prop_oneof![Just(Restore::Merge), Just(Restore::Replace), Just(Restore::Copies)],
    ) {
        let mode = if archive { BackupMode::Archive } else { BackupMode::Complete };
        let mut clock = 0;
        let mut source = Device::new();
        play(&mut source, &before, &mut clock);
        let backup = source.back_up(mode);
        let wanted = source.contents();

        let mut other = Device::new();
        let device = if same_device { &mut source } else { &mut other };
        play(device, &after, &mut clock);
        let current = device.contents();
        clock += 1;
        let plan = device.restore(&backup, strategy, Millis(NOW.0 + clock)).unwrap();
        device.check();
        let restored = device.contents();
        prop_assert!(plan.dangling.is_empty(), "{:?}", plan.dangling);

        // Aucun fichier que personne ne cite.
        let cited: HashSet<Id> = restored.items.iter().chain(restored.revisions.iter().map(|r| &r.item))
            .filter_map(|item| match &item.payload { Payload::Document(d) => Some(d.file), _ => None })
            .collect();
        prop_assert_eq!(restored.files.iter().map(|f| f.id).collect::<HashSet<_>>(), cited);

        let mut lengths: HashMap<Id, usize> = HashMap::new();
        restored.revisions.iter().for_each(|r| *lengths.entry(r.item.id).or_default() += 1);
        let versions: HashSet<_> = restored.items.iter()
            .chain(restored.revisions.iter().map(|r| &r.item)).map(content).collect();
        match strategy {
            Restore::Replace => {
                prop_assert_eq!(&restored.vaults, &wanted.vaults);
                prop_assert_eq!(&restored.items, &wanted.items);
                if archive {
                    prop_assert_eq!(&restored.revisions, &wanted.revisions);
                }
            }
            // Rien de ce qui était en place n'est perdu, sauf au-delà de l'historique borné.
            Restore::Merge | Restore::Copies => {
                for item in current.items.iter().chain(current.revisions.iter().map(|r| &r.item)) {
                    let full = lengths.get(&item.id).is_some_and(|length| *length >= HISTORY_MAX);
                    prop_assert!(full || versions.contains(&content(item)));
                }
                if strategy == Restore::Copies {
                    prop_assert_eq!(restored.items.len(), current.items.len() + wanted.items.len());
                }
            }
        }
        // Recommencer ne change plus rien.
        if strategy != Restore::Copies {
            let existing = Existing { records: restored, ..Existing::default() };
            let again = backup.plan_restore(&existing, strategy, Millis(NOW.0 + clock + 1));
            prop_assert!(again.is_empty(), "{again:?}");
        }
    }
}
