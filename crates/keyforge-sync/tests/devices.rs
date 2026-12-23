//! Un modèle de plusieurs appareils : actions, livraisons partielles, en désordre ou anciennes,
//! coupures et horloges fausses, tirées au hasard. À la fin, tous convergent et rien n'est perdu.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Device, Keychain, document, note, settle, text};
use keyforge_domain::{Id, Item, Millis, Settings};
use keyforge_sync::{SyncKey, item_travels};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

const T0: u64 = 1_798_761_600_000;

/// Un choix parmi ce qui existe au moment de l'action.
type Pick = prop::sample::Index;

#[derive(Clone, Debug)]
enum Action {
    Create(Pick),
    CreateDocument(Pick),
    Edit(Pick),
    Favorite(Pick),
    Move(Pick, Pick),
    Delete(Pick),
    CreateVault(bool),
    RenameVault(Pick),
    DeleteVault(Pick),
    ChangeSettings(u8),
    /// L'horloge saute, en jours.
    Jump(i64),
    /// Une fusion, coupée après `Some(n)` éléments publiés.
    Sync(Option<u8>),
    /// Une fusion calculée, puis abandonnée avant la transaction.
    Abandon,
    /// iCloud emporte une partie de ce que l'appareil a écrit.
    Push(u64),
    /// iCloud livre une partie de ce qu'il a, par-dessus ce que l'appareil a écrit.
    Pull(u64),
    /// Une version ancienne d'un élément réapparaît.
    Replay(Pick),
}

fn action(longest_jump: i64) -> impl Strategy<Value = Action> {
    use Action::*;
    prop_oneof![
        3 => any::<Pick>().prop_map(Create),
        1 => any::<Pick>().prop_map(CreateDocument),
        4 => any::<Pick>().prop_map(Edit),
        1 => any::<Pick>().prop_map(Favorite),
        2 => any::<(Pick, Pick)>().prop_map(|(item, vault)| Move(item, vault)),
        2 => any::<Pick>().prop_map(Delete),
        1 => any::<bool>().prop_map(CreateVault),
        1 => any::<Pick>().prop_map(RenameVault),
        2 => any::<Pick>().prop_map(DeleteVault),
        1 => any::<u8>().prop_map(ChangeSettings),
        1 => (-longest_jump..=longest_jump).prop_map(Jump),
        6 => prop_oneof![3 => Just(None), 1 => (0u8..4).prop_map(Some)].prop_map(Sync),
        1 => Just(Abandon),
        4 => prop_oneof![1 => Just(u64::MAX), 1 => any::<u64>()].prop_map(Push),
        4 => prop_oneof![1 => Just(u64::MAX), 1 => any::<u64>()].prop_map(Pull),
        1 => any::<Pick>().prop_map(Replay),
    ]
}

struct World {
    key: SyncKey,
    devices: Vec<Device>,
    /// L'écart de chaque horloge, en millisecondes.
    clocks: Vec<i64>,
    /// Ce que chaque appareil a écrit et qu'iCloud n'a pas encore emporté.
    pending: Vec<Keychain>,
    cloud: Keychain,
    /// Tout ce qui est passé par iCloud.
    log: Vec<(String, Vec<u8>)>,
    tick: u64,
    /// Les contenus écrits par l'utilisateur, par entrée.
    written: BTreeMap<Id, BTreeSet<String>>,
    deleted: BTreeSet<Id>,
    /// La dernière modification et la dernière suppression de chaque entrée, tous appareils
    /// confondus.
    last_edit: BTreeMap<Id, u64>,
    last_deletion: BTreeMap<Id, u64>,
}

impl World {
    fn new(devices: usize, clocks: &[i64], shared: usize) -> Self {
        let mut world = World {
            key: SyncKey::generate().unwrap(),
            devices: (0..devices).map(|n| Device::new(Millis(T0 + n as u64))).collect(),
            clocks: clocks.iter().map(|days| days * Millis::DAY as i64).collect(),
            pending: vec![Keychain::new(); devices],
            cloud: Keychain::new(),
            log: Vec::new(),
            tick: 0,
            written: BTreeMap::new(),
            deleted: BTreeSet::new(),
            last_edit: BTreeMap::new(),
            last_deletion: BTreeMap::new(),
        };
        // Les mêmes entrées, reprises de KeyForge 1 sur chaque appareil, chacun dans son coffre.
        for n in 0..shared {
            let id = Id::random();
            for device in &mut world.devices {
                let vault = *device.vaults.keys().next().unwrap();
                device.add(Item { id, ..note(vault, &format!("v1-{n}"), Millis(T0)) });
            }
            world.wrote(id, &format!("v1-{n}"), T0);
        }
        world
    }

    fn now(&self, device: usize) -> Millis {
        Millis((T0 + self.tick * 1000).saturating_add_signed(self.clocks[device]))
    }

    fn wrote(&mut self, id: Id, content: &str, at: u64) {
        self.written.entry(id).or_default().insert(content.to_owned());
        let last = self.last_edit.entry(id).or_default();
        *last = at.max(*last);
    }

    fn erased(&mut self, id: Id, at: Millis) {
        self.deleted.insert(id);
        let last = self.last_deletion.entry(id).or_default();
        *last = at.0.max(*last);
    }

    fn run(&mut self, d: usize, action: &Action) {
        self.tick += 1;
        let now = self.now(d);
        let content = format!("texte {}", self.tick);
        let device = &mut self.devices[d];
        let vaults: Vec<Id> = device.vaults.keys().copied().collect();
        let items: Vec<Id> = device.items.keys().copied().collect();
        let pick = |pick: &Pick, ids: &[Id]| (!ids.is_empty()).then(|| *pick.get(ids));
        match action {
            Action::Create(vault) => {
                let id = device.add(note(*vault.get(&vaults), &content, now));
                self.wrote(id, &content, now.0);
            }
            Action::CreateDocument(vault) => {
                device.add(document(*vault.get(&vaults), now));
            }
            Action::Edit(item) => {
                if let Some(id) = pick(item, &items).filter(|id| item_travels(&device.items[id])) {
                    device.edit(id, &content, now);
                    self.wrote(id, &content, now.0);
                }
            }
            Action::Favorite(item) => {
                if let Some(id) = pick(item, &items) {
                    let item = device.items.get_mut(&id).unwrap();
                    (item.favorite, item.updated_at) = (!item.favorite, now);
                    self.last_edit.entry(id).and_modify(|last| *last = now.0.max(*last));
                }
            }
            Action::Move(item, vault) => {
                if let Some(id) = pick(item, &items) {
                    let vault = *vault.get(&vaults);
                    device.items.get_mut(&id).unwrap().vault = vault;
                    device.items.get_mut(&id).unwrap().updated_at = now;
                    let history = device.history.values_mut().filter(|revision| revision.item.id == id);
                    history.for_each(|revision| revision.item.vault = vault);
                    self.last_edit.entry(id).and_modify(|last| *last = now.0.max(*last));
                }
            }
            Action::Delete(item) => {
                if let Some(id) = pick(item, &items) {
                    device.delete(id, now);
                    self.erased(id, now);
                }
            }
            Action::CreateVault(twin) => {
                device.add_vault(if *twin { "Personnel" } else { "Travail" }, now);
            }
            Action::RenameVault(vault) => {
                let vault = device.vaults.get_mut(vault.get(&vaults)).unwrap();
                (vault.name, vault.updated_at) = (content, now);
            }
            Action::DeleteVault(vault) if vaults.len() > 1 => {
                let vault = *vault.get(&vaults);
                let inside = device.items.values().filter(|item| item.vault == vault);
                let inside: Vec<Id> = inside.map(|item| item.id).collect();
                device.delete_vault(vault, now);
                inside.into_iter().for_each(|id| self.erased(id, now));
            }
            Action::DeleteVault(_) => {}
            Action::ChangeSettings(value) => {
                let values = [("theme".to_owned(), (*value).into()), ("face_id".to_owned(), d.into())];
                device.settings = Some(Settings { id: Settings::ID, values: values.into_iter().collect() });
            }
            Action::Jump(days) => self.clocks[d] += days * Millis::DAY as i64,
            Action::Sync(cut) => self.sync(d, *cut),
            Action::Abandon => drop(device.plan(&self.key, now)),
            Action::Push(mask) => {
                let sent = select(&self.pending[d], *mask);
                self.pending[d].retain(|name, _| !sent.contains_key(name));
                self.log.extend(sent.clone());
                self.cloud.extend(sent);
            }
            Action::Pull(mask) => {
                let received = select(&self.cloud, *mask);
                self.pending[d].retain(|name, _| !received.contains_key(name));
                device.keychain.extend(received);
            }
            Action::Replay(old) if !self.log.is_empty() => {
                let (name, value) = old.get(&self.log).clone();
                device.keychain.insert(name, value);
            }
            Action::Replay(_) => {}
        }
    }

    fn sync(&mut self, d: usize, cut: Option<u8>) {
        let now = self.now(d);
        let device = &mut self.devices[d];
        let mut plan = device.plan(&self.key, now);
        device.commit(&plan);
        if let Some(cut) = cut {
            plan.publish.truncate(cut.into());
            plan.unpublish.clear();
        }
        device.publish(&plan);
        let sent = plan.publish.iter().map(|element| (element.name.clone(), element.value.clone()));
        self.pending[d].extend(sent);
        // Aussitôt refaite, elle ne change plus rien ici ; entière, elle ne publie plus rien.
        let again = device.plan(&self.key, now);
        assert!(again.is_local_noop());
        assert!(cut.is_some() || again.is_remote_noop());
    }

    fn settle(&mut self) {
        for pending in &self.pending {
            self.cloud.extend(pending.clone());
        }
        // Chacun garde sa mauvaise heure jusqu'au bout ; seul `now` de `settle` est commun.
        for d in 0..self.devices.len() {
            self.devices[d].keychain = self.cloud.clone();
            self.sync(d, None);
            self.cloud = self.devices[d].keychain.clone();
        }
        let now = Millis(T0 + self.tick * 1000);
        settle(&mut self.devices, &mut self.cloud, &self.key, now);
    }

    fn check_convergence(&self) {
        let now = Millis(T0 + self.tick * 1000);
        let theme = |device: &Device| {
            device.settings.as_ref().and_then(|settings| settings.values.get("theme").cloned())
        };
        for device in &self.devices {
            assert_eq!(device.shared().1, self.devices[0].shared().1);
            assert_eq!(theme(device), theme(&self.devices[0]));
            assert!(device.plan(&self.key, now).ignored.is_empty());
        }
        // Les coffres aussi, sauf ceux que seul un document retient, et le dernier recours d'un
        // appareil qui n'en aurait plus d'autre.
        let inhabited = |device: &Device| {
            let (vaults, items) = device.shared();
            vaults.into_iter().filter(|v| items.iter().any(|i| i.vault == v.id)).collect::<Vec<_>>()
        };
        for device in &self.devices {
            assert_eq!(inhabited(device), inhabited(&self.devices[0]));
        }
        if self.devices.iter().all(|device| device.items.values().all(item_travels)) {
            assert!(self.devices.iter().all(|device| device.vaults == self.devices[0].vaults));
        }
    }

    fn check_no_loss(&self) {
        for (id, contents) in self.written.iter().filter(|(id, _)| !self.deleted.contains(id)) {
            for device in &self.devices {
                assert!(device.items.contains_key(id), "entrée perdue");
            }
            for content in contents {
                let found = self.devices.iter().any(|device| {
                    let past = device.history.values().map(|revision| &revision.item);
                    past.chain(device.items.values()).any(|item| item.id == *id && text(item) == content)
                });
                assert!(found, "contenu perdu : {content}");
            }
        }
    }

    /// Ce qui a été supprimé après toute modification l'est partout.
    fn check_deletions(&self) {
        for (id, deleted) in &self.last_deletion {
            if self.last_edit.get(id).is_some_and(|edited| edited + 1000 <= *deleted) {
                assert!(self.devices.iter().all(|device| !device.items.contains_key(id)), "revenue");
            }
        }
    }
}

fn select(keychain: &Keychain, mask: u64) -> Keychain {
    let chosen = keychain.iter().enumerate().filter(|(n, _)| mask >> (n % 64) & 1 == 1);
    chosen.map(|(_, (name, value))| (name.clone(), value.clone())).collect()
}

/// Quelques secondes par défaut ; `PROPTEST_CASES=5000` pour chercher vraiment.
fn config() -> ProptestConfig {
    let cases =
        if std::env::var_os("PROPTEST_CASES").is_some() { ProptestConfig::default().cases } else { 60 };
    ProptestConfig { cases, failure_persistence: None, ..ProptestConfig::default() }
}

proptest! {
    #![proptest_config(config())]

    /// Horloges fausses de plusieurs années, qui sautent de quelques mois.
    #[test]
    fn convergence_sans_perte(
        clocks in prop::collection::vec(prop_oneof![Just(0i64), -20_000..20_000i64], 2..5),
        shared in 0usize..4,
        actions in prop::collection::vec((any::<Pick>(), action(20)), 0..60),
    ) {
        let mut world = World::new(clocks.len(), &clocks, shared);
        for (device, action) in &actions {
            world.run(device.index(clocks.len()), action);
        }
        world.settle();
        world.check_convergence();
        world.check_no_loss();
        world.check_deletions();
    }

    /// Des sauts de plusieurs années font oublier des traces trop tôt : une entrée supprimée peut
    /// revenir, mais les appareils convergent, sans va-et-vient et sans perte.
    #[test]
    fn convergence_malgre_des_sauts_d_annees(
        devices in 2usize..4,
        actions in prop::collection::vec((any::<Pick>(), action(2_000)), 0..60),
    ) {
        let mut world = World::new(devices, &vec![0; devices], 2);
        for (device, action) in &actions {
            world.run(device.index(devices), action);
        }
        world.settle();
        world.check_convergence();
        world.check_no_loss();
    }
}
