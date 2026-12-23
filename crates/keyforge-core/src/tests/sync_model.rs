//! Plusieurs appareils, un trousseau et un ancien coffre de KeyForge 1, des actions au hasard. On sait à
//! chaque instant ce que l'utilisateur a voulu en dernier : à la fin, rien ne manque, rien ne revient.

use super::documents::add;
use super::sync::{Account, back_up, details, entry, old_vault, restore, uuid};
use crate::testing::*;
use crate::{SyncElement, SyncKey, V1Sources};
use keyforge_domain::*;
use keyforge_recovery::Strategy as RestoreStrategy;
use keyforge_sync::item_travels;
use keyforge_testkit::{NOW, login};
use keyforge_vault::{HISTORY_MAX, ItemFilter};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

const DAY: u64 = Millis::DAY;

type Pick = prop::sample::Index;

#[derive(Clone, Debug)]
enum Action {
    Create(Pick),
    Document(Pick),
    Edit(Pick),
    Trash(Pick),
    Untrash(Pick),
    Purge(Pick),
    Move(Pick, Pick),
    Vault,
    DeleteVault(Pick),
    EmptyTrash,
    /// Fermée, puis rouverte tant de jours après.
    Reopen(u8),
    BackUp,
    Restore(bool),
    Sync,
    /// Fusionnée ici, jamais publiée.
    Cut,
    /// iCloud n'a encore livré qu'une partie des éléments.
    Partial(u64),
    /// Le compte a tout perdu ; vrai : sa clé aussi.
    Wipe(bool),
    Leave,
    /// Un appareil resté à KeyForge 1 écrit ou supprime une entrée.
    OldEdit(u8),
    OldDelete(u8),
    /// L'ancien coffre de l'appareil est celui d'iCloud, tel qu'il est maintenant.
    OldCopy,
    Migrate,
}

fn action() -> impl Strategy<Value = Action> {
    let pick = any::<Pick>;
    prop_oneof![
        4 => pick().prop_map(Action::Create),
        1 => pick().prop_map(Action::Document),
        4 => pick().prop_map(Action::Edit),
        2 => pick().prop_map(Action::Trash),
        1 => pick().prop_map(Action::Untrash),
        2 => pick().prop_map(Action::Purge),
        1 => (pick(), pick()).prop_map(|(item, vault)| Action::Move(item, vault)),
        1 => Just(Action::Vault),
        1 => pick().prop_map(Action::DeleteVault),
        1 => Just(Action::EmptyTrash),
        1 => (0u8..40).prop_map(Action::Reopen),
        1 => Just(Action::BackUp),
        1 => any::<bool>().prop_map(Action::Restore),
        6 => Just(Action::Sync),
        1 => Just(Action::Cut),
        2 => any::<u64>().prop_map(Action::Partial),
        1 => any::<bool>().prop_map(Action::Wipe),
        1 => Just(Action::Leave),
        2 => (1u8..4).prop_map(Action::OldEdit),
        1 => (1u8..4).prop_map(Action::OldDelete),
        1 => Just(Action::OldCopy),
        1 => Just(Action::Migrate),
    ]
}

/// Ce que l'utilisateur a voulu d'une entrée, tous appareils confondus.
#[derive(Clone, Debug, Default)]
struct Truth {
    /// La dernière modification, ce qu'elle a laissé, et si c'était à la corbeille.
    written: u64,
    password: String,
    trashed: bool,
    /// Le dernier effacement.
    purged: u64,
    /// La dernière fois qu'une sauvegarde l'a ramenée.
    restored: u64,
    /// Restaurée à la corbeille, puis échue : les dates ne suffisent plus à dire ce qui est voulu.
    unclear: bool,
    /// Tout ce qui a été écrit dans KeyForge 2.
    passwords: BTreeSet<String>,
}

struct World {
    account: Account,
    devices: Vec<Option<TestSession>>,
    /// L'ancien coffre resté sur chaque appareil.
    copies: Vec<Option<SecretBytes>>,
    truth: BTreeMap<Id, Truth>,
    old: BTreeMap<u8, (String, u64)>,
    old_deleted: BTreeMap<u8, u64>,
    now: u64,
}

fn items(t: &TestSession) -> BTreeMap<Id, Item> {
    let engine = t.session.engine().unwrap();
    let items = engine.items(&ItemFilter::everything()).into_iter().filter(|item| item_travels(item));
    items.map(|item| (item.id, item.clone())).collect()
}

impl World {
    fn new() -> Self {
        World {
            account: Account::new(),
            devices: (0..3).map(|_| Some(session())).collect(),
            copies: vec![None; 3],
            truth: BTreeMap::new(),
            old: BTreeMap::new(),
            old_deleted: BTreeMap::new(),
            now: NOW.0,
        }
    }

    fn run(&mut self, d: usize, n: usize, action: &Action) {
        self.now += 1_000;
        let mut t = self.devices[d].take().unwrap();
        let now = Millis(self.now);
        match action {
            Action::Sync => drop(self.account.sync(&mut t, now)),
            Action::Cut => drop(self.account.merge(&mut t, now)),
            Action::Partial(mask) => {
                let elements = self.account.elements().into_iter().enumerate();
                let some = elements.filter(|(n, _)| mask >> (n % 64) & 1 == 1).map(|(_, element)| element);
                let some: Vec<SyncElement> = some.collect();
                let report = t.session.sync(&self.account.key, &some, &self.account.v1, now).unwrap();
                self.account.publish(&report);
            }
            Action::Wipe(key) => {
                self.account.cloud.clear();
                if *key {
                    self.account.key = SyncKey::generate().unwrap();
                }
            }
            Action::Leave => t.session.leave_sync(now).unwrap(),
            Action::OldEdit(id) => {
                let password = format!("v1-{n}");
                self.old.insert(*id, (password.clone(), self.now));
                self.old_deleted.remove(id);
                let truth = self.truth.entry(uuid(*id)).or_default();
                (truth.written, truth.password, truth.trashed) = (self.now, password, false);
                self.write_old();
            }
            Action::OldDelete(id) => {
                if self.old.remove(id).is_some() {
                    self.old_deleted.insert(*id, self.now);
                    let truth = self.truth.entry(uuid(*id)).or_default();
                    (truth.written, truth.trashed) = (self.now, true);
                    self.write_old();
                }
            }
            Action::OldCopy => self.copies[d].clone_from(&self.account.v1.cloud_vault),
            Action::Migrate => {
                let sources = V1Sources { vault: self.copies[d].clone(), ..self.account.v1.clone() };
                assert!(t.session.migrate_v1(&sources, now).unwrap().verified);
            }
            Action::Reopen(days) => {
                self.now += u64::from(*days) * DAY;
                let (before, known) = (items(&t), t.session.sync_state());
                t = t.reopen(Millis(self.now));
                let (after, state) = (t.present(), t.session.sync_state());
                for (id, item) in before.iter().filter(|(id, _)| !after.contains(id)) {
                    assert!(state.deleted_at(*id).is_some());
                    // Elle ne vaut que pour ce qui a été effacé.
                    let truth = self.truth.get_mut(id).unwrap();
                    let at = item.updated_at.max(known.agreed_at(*id).unwrap_or_default());
                    truth.purged = truth.purged.max(at.0);
                    truth.unclear |= truth.restored > 0;
                }
            }
            _ => self.edit(&mut t, action, n, now),
        }
        self.devices[d] = Some(t);
    }

    fn write_old(&mut self) {
        let since = |at: &u64| (at - NOW.0) as i64;
        let items: Vec<_> = self.old.iter().map(|(id, (text, at))| entry(*id, text, since(at))).collect();
        let deleted: Vec<_> = self.old_deleted.iter().map(|(id, at)| (*id, since(at))).collect();
        self.account.v1.cloud_vault = old_vault(&items, &deleted);
    }

    /// Une action de l'utilisateur, et ce qu'elle dit de ce qu'il veut.
    fn edit(&mut self, t: &mut TestSession, action: &Action, n: usize, now: Millis) {
        let before = items(t);
        t.traced("modèle", |t| perform(t, action, n, now));
        let after = items(t);
        for id in before.keys().filter(|id| !after.contains_key(id)) {
            self.truth.get_mut(id).unwrap().purged = now.0;
        }
        for (id, item) in &after {
            let truth = self.truth.entry(*id).or_default();
            if matches!(action, Action::Restore(_)) {
                if t.session.sync_state().restored_at(*id) == Some(now) {
                    truth.restored = now.0;
                }
            } else if before.get(id) != Some(item) {
                (truth.written, truth.trashed) = (now.0, item.trashed_at.is_some());
                password(item).clone_into(&mut truth.password);
                truth.passwords.insert(truth.password.clone());
            }
        }
    }

    fn check(mut self) {
        let now = Millis(self.now + 1_000);
        let mut devices: Vec<TestSession> = self.devices.into_iter().flatten().collect();
        self.account.settle(&mut devices.iter_mut().collect::<Vec<_>>(), now);
        let present = items(&devices[0]);
        for (id, truth) in &self.truth {
            // Au-delà, une très vieille suppression peut reprendre ce qu'une sauvegarde a ramené.
            let faded = truth.restored > 0 && now.0 - truth.restored > 50 * DAY;
            if truth.unclear || faded {
                continue;
            }
            let wanted = truth.written.max(truth.restored) > truth.purged;
            // Supprimée dans KeyForge 1 avant d'être venue ici, elle n'a pas à y paraître.
            let never_here = self.old_deleted.values().any(|at| *at == truth.written) && truth.restored == 0;
            assert!(present.contains_key(id) == wanted || wanted && never_here, "{id} : {truth:?}");
            let Some(item) = present.get(id).filter(|_| truth.restored == 0) else { continue };
            assert_eq!(item.trashed_at.is_some(), truth.trashed, "{id} : {truth:?}");
            // La corbeille, comme tout changement, emporte le contenu que l'appareil connaissait.
            assert!(password(item) == truth.password || never_here, "{id} : {truth:?}");
            if truth.purged > 0 || truth.passwords.len() >= HISTORY_MAX {
                continue;
            }
            let mut kept = BTreeSet::from([password(item).to_owned()]);
            for t in &devices {
                for past in t.session.revisions(*id).unwrap() {
                    kept.insert(password(&t.session.revision(past.id).unwrap()).to_owned());
                }
            }
            assert!(truth.passwords.is_subset(&kept), "perdu : {truth:?}, reste {kept:?}");
        }
        assert!(present.keys().all(|id| self.truth.contains_key(id)));
    }
}

fn perform(t: &mut TestSession, action: &Action, n: usize, now: Millis) {
    let engine = t.session.engine().unwrap();
    let vaults: Vec<Id> = engine.vaults().iter().map(|vault| vault.id).collect();
    let items: Vec<Id> = engine.items(&ItemFilter::everything()).iter().map(|item| item.id).collect();
    let picked = |pick: &Pick| (!items.is_empty()).then(|| *pick.get(&items));
    let path = t.dir.path().join("copie.keyforge");
    match action {
        Action::Create(vault) => {
            let item = login(*vault.get(&vaults), &format!("e{n}"), "u", &format!("p{n}"), "");
            t.save_at(item, now);
        }
        Action::Document(vault) => drop(add(t, *vault.get(&vaults), &format!("d{n}.pdf"), b"document")),
        Action::Edit(pick) => {
            if let Some(item) = picked(pick).map(|id| t.session.item(id).unwrap()).filter(item_travels) {
                t.save_at(with_password(item, &format!("p{n}")), now);
            }
        }
        Action::Trash(pick) => {
            let _ = picked(pick).map(|id| t.session.trash(&[id], now).unwrap());
        }
        Action::Untrash(pick) => {
            let _ = picked(pick).map(|id| t.session.restore(&[id], now).unwrap());
        }
        Action::Purge(pick) => {
            let _ = picked(pick).map(|id| t.session.purge(&[id], now).unwrap());
        }
        Action::Move(pick, vault) => {
            let vault = *vault.get(&vaults);
            let _ = picked(pick).map(|id| t.session.move_items(&[id], vault, now).unwrap());
        }
        Action::Vault => drop(t.session.create_vault(&details(&format!("v{n}")), now).unwrap()),
        Action::DeleteVault(vault) if vaults.len() > 1 => {
            t.session.delete_vault(*vault.get(&vaults), now).unwrap();
        }
        Action::EmptyTrash => drop(t.session.empty_trash(None, now).unwrap()),
        Action::BackUp => drop(back_up(t)),
        Action::Restore(replace) if path.exists() => {
            let strategy = if *replace { RestoreStrategy::Replace } else { RestoreStrategy::Merge };
            restore(t, &path, strategy, now);
        }
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(24),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Trois appareils : aucune suppression n'échappe à l'état, tous convergent vers ce qui a été voulu
    /// en dernier, et la base reste saine.
    #[test]
    fn trois_appareils(actions in prop::collection::vec((0usize..3, action()), 1..40)) {
        let mut world = World::new();
        for (n, (d, action)) in actions.iter().enumerate() {
            world.run(*d, n, action);
        }
        world.check();
    }
}
