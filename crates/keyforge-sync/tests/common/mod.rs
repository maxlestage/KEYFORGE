//! Un appareil de test : une base en mémoire, son trousseau, et la crate core en miniature.

#![allow(dead_code, clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use keyforge_domain::{Document, Id, Item, Millis, Payload, Project, Revision, SecureNote, Settings, Vault};
use keyforge_sync::{Kind, Legacy, Local, Plan, SyncKey, SyncState, Write, item_travels, plan};
use std::collections::BTreeMap;

pub const SHARED: &[&str] = &["privacy", "theme"];

pub type Keychain = BTreeMap<String, Vec<u8>>;

#[derive(Clone, Default)]
pub struct Device {
    pub vaults: BTreeMap<Id, Vault>,
    pub items: BTreeMap<Id, Item>,
    pub projects: BTreeMap<Id, Project>,
    pub settings: Option<Settings>,
    pub history: BTreeMap<Id, Revision>,
    pub state: SyncState,
    pub keychain: Keychain,
}

pub fn note(vault: Id, text: &str, now: Millis) -> Item {
    Item::new(vault, "note", Payload::SecureNote(SecureNote { content: text.into() }), now)
}

pub fn document(vault: Id, now: Millis) -> Item {
    let document =
        Document { file: Id::random(), file_name: "bail.pdf".into(), mime: String::new(), size: 0 };
    Item::new(vault, "bail", Payload::Document(document), now)
}

pub fn text(item: &Item) -> &str {
    match &item.payload {
        Payload::SecureNote(note) => note.content.expose(),
        _ => "",
    }
}

impl Device {
    /// Un appareil neuf, avec son coffre « Personnel » vide.
    pub fn new(now: Millis) -> Self {
        let mut device = Device::default();
        device.add_vault("Personnel", now);
        device
    }

    pub fn add_vault(&mut self, name: &str, now: Millis) -> Id {
        let vault = Vault::new(name, now);
        self.vaults.insert(vault.id, vault.clone());
        vault.id
    }

    pub fn add(&mut self, item: Item) -> Id {
        assert!(self.vaults.contains_key(&item.vault));
        let id = item.id;
        self.items.insert(id, item);
        id
    }

    pub fn edit(&mut self, id: Id, content: &str, now: Millis) {
        let item = self.items.get_mut(&id).unwrap();
        let revision = Revision { id: Id::random(), item: item.clone(), replaced_at: now };
        self.history.insert(revision.id, revision);
        item.payload = Payload::SecureNote(SecureNote { content: content.into() });
        item.updated_at = now;
    }

    pub fn delete(&mut self, id: Id, now: Millis) {
        let item = self.items.remove(&id).unwrap();
        self.history.retain(|_, revision| revision.item.id != id);
        self.state.delete_item(&item, now);
    }

    pub fn delete_vault(&mut self, id: Id, now: Millis) {
        assert!(self.vaults.len() > 1, "le dernier coffre est refusé");
        let inside: Vec<Id> = self.items.values().filter(|i| i.vault == id).map(|i| i.id).collect();
        inside.into_iter().for_each(|item| self.delete(item, now));
        let vault = self.vaults.remove(&id).unwrap();
        self.state.delete_vault(&vault, now);
    }

    pub fn plan_with(&self, key: &SyncKey, legacy: &Legacy<'_>, now: Millis) -> Plan {
        let vaults: Vec<_> = self.vaults.values().cloned().collect();
        let items: Vec<_> = self.items.values().cloned().collect();
        let projects: Vec<_> = self.projects.values().cloned().collect();
        let local = Local {
            vaults: &vaults,
            items: &items,
            projects: &projects,
            settings: self.settings.as_ref(),
            shared_settings: SHARED,
        };
        let elements: Vec<_> = (self.keychain.iter())
            .map(|(name, value)| keyforge_sync::Element { name: name.clone(), value: value.clone() })
            .collect();
        plan(key, &self.state, &local, legacy, &elements, now).unwrap()
    }

    pub fn plan(&self, key: &SyncKey, now: Millis) -> Plan {
        self.plan_with(key, &Legacy::default(), now)
    }

    /// La transaction locale, avec les refus de la vraie base.
    pub fn commit(&mut self, plan: &Plan) {
        for write in &plan.write {
            match write {
                Write::Vault(vault) => drop(self.vaults.insert(vault.id, vault.clone())),
                Write::Project(project) => drop(self.projects.insert(project.id, project.clone())),
                Write::Item(item) => {
                    assert!(self.vaults.contains_key(&item.vault), "coffre introuvable");
                    self.items.insert(item.id, item.clone());
                }
                Write::Settings(settings) => self.settings = Some(settings.clone()),
            }
        }
        for revision in &plan.history {
            assert_eq!(self.items[&revision.item.id].vault, revision.item.vault);
            self.history.insert(revision.id, revision.clone());
        }
        for (kind, id) in &plan.remove {
            match kind {
                Kind::Vault => {
                    assert!(!self.items.values().any(|item| item.vault == *id), "coffre encore habité");
                    self.vaults.remove(id).unwrap();
                }
                Kind::Item => {
                    self.items.remove(id).unwrap();
                    self.history.retain(|_, revision| revision.item.id != *id);
                }
                Kind::Project => drop(self.projects.remove(id).unwrap()),
                Kind::Settings => panic!("les réglages ne s'effacent pas"),
            }
        }
        assert!(!self.vaults.is_empty(), "plus aucun coffre");
        assert!(self.items.values().all(|item| self.vaults.contains_key(&item.vault)));
        self.state = SyncState::from_bytes(&plan.state.to_bytes().unwrap()).unwrap();
        assert_eq!(self.state, plan.state);
    }

    pub fn publish(&mut self, plan: &Plan) {
        for element in &plan.publish {
            self.keychain.insert(element.name.clone(), element.value.clone());
        }
        for name in &plan.unpublish {
            self.keychain.remove(name).unwrap();
        }
    }

    pub fn sync(&mut self, key: &SyncKey, now: Millis) -> Plan {
        let plan = self.plan(key, now);
        self.commit(&plan);
        self.publish(&plan);
        plan
    }

    /// Ce que tous les appareils doivent avoir en commun.
    pub fn shared(&self) -> (Vec<Vault>, Vec<Item>) {
        let items: Vec<_> = self.items.values().filter(|item| item_travels(item)).cloned().collect();
        let only_local = |vault: &Vault| {
            let mut inside = self.items.values().filter(|item| item.vault == vault.id).peekable();
            inside.peek().is_some() && inside.all(|item| !item_travels(item))
        };
        (self.vaults.values().filter(|vault| !only_local(vault)).cloned().collect(), items)
    }
}

/// Livre tout à tout le monde, jusqu'à ce que plus rien ne bouge.
pub fn settle(devices: &mut [Device], cloud: &mut Keychain, key: &SyncKey, now: Millis) {
    for _ in 0..8 {
        let mut quiet = true;
        for device in devices.iter_mut() {
            device.keychain = cloud.clone();
            let plan = device.sync(key, now);
            quiet &= plan.is_local_noop() && plan.is_remote_noop();
            *cloud = device.keychain.clone();
        }
        if quiet {
            return;
        }
    }
    panic!("les appareils ne convergent pas");
}
