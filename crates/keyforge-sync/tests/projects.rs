//! Les projets et leurs secrets, changés chacun de son côté : un secret ne se retrouve jamais dans un
//! environnement que son projet ne connaît pas, ni dans un projet supprimé.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Device, Keychain, settle};
use keyforge_domain::{ApiSecret, Id, Item, Millis, Payload, Project};
use keyforge_sync::SyncKey;
use proptest::prelude::*;

fn at(offset: u64) -> Millis {
    Millis(1_798_761_600_000 + offset)
}

fn secret(item: &Item) -> &ApiSecret {
    match &item.payload {
        Payload::ApiSecret(secret) => secret,
        _ => panic!("pas un secret de développement"),
    }
}

/// Ce que `keyforge-core` fait d'un projet, en miniature.
impl Device {
    fn add_project(&mut self, environments: &[&str], now: Millis) -> Id {
        let project = Project {
            id: Id::random(),
            name: "App".into(),
            description: String::new(),
            environments: environments.iter().map(|name| (*name).to_owned()).collect(),
            created_at: now,
            updated_at: now,
        };
        self.projects.insert(project.id, project.clone());
        project.id
    }

    fn add_secret(&mut self, project: Id, environment: &str, now: Millis) -> Id {
        let secret = ApiSecret {
            name: "CLE".into(),
            project: Some(project),
            environment: environment.into(),
            ..ApiSecret::default()
        };
        let vault = *self.vaults.keys().next().unwrap();
        self.add(Item::new(vault, "CLE", Payload::ApiSecret(secret), now))
    }

    fn assign(&mut self, id: Id, project: Option<Id>, environment: &str, now: Millis) {
        let item = self.items.get_mut(&id).unwrap();
        if let Payload::ApiSecret(secret) = &mut item.payload {
            (secret.project, secret.environment) = (project, environment.into());
        }
        item.updated_at = now;
    }

    fn environments(&mut self, id: Id, now: Millis, edit: impl FnOnce(&mut Vec<String>)) {
        if let Some(project) = self.projects.get_mut(&id) {
            edit(&mut project.environments);
            project.updated_at = now;
        }
    }

    fn citing(&self, project: Id, environment: Option<&str>) -> Vec<Id> {
        let cites = |item: &&Item| {
            let secret = secret(item);
            secret.project == Some(project) && environment.is_none_or(|name| secret.environment == name)
        };
        self.items.values().filter(cites).map(|item| item.id).collect()
    }

    fn rename(&mut self, project: Id, from: &str, to: &str, now: Millis) {
        for id in self.citing(project, Some(from)) {
            self.assign(id, Some(project), to, now);
        }
        self.environments(project, now, |names| {
            names.iter_mut().filter(|name| *name == from).for_each(|name| *name = to.into());
        });
    }

    fn delete_project(&mut self, id: Id, now: Millis) {
        for item in self.citing(id, None) {
            let environment = secret(&self.items[&item]).environment.clone();
            self.assign(item, None, &environment, now);
        }
        if let Some(project) = self.projects.remove(&id) {
            self.state.delete_project(&project, now);
        }
    }

    fn names(&self, project: Id) -> Vec<&str> {
        self.projects[&project].environments.iter().map(String::as_str).collect()
    }

    fn assert_tidy(&self) {
        for item in self.items.values().filter(|item| item.trashed_at.is_none()) {
            let secret = secret(item);
            if let Some(project) = secret.project {
                let project = self.projects.get(&project).unwrap();
                assert!(project.environments.contains(&secret.environment), "{}", secret.environment);
            }
        }
    }
}

/// Deux appareils à jour, un projet et un secret de test.
fn pair() -> (SyncKey, [Device; 2], Keychain, Id, Id) {
    let mut a = Device::new(at(0));
    let project = a.add_project(&["test", "production"], at(0));
    let item = a.add_secret(project, "test", at(0));
    let (key, mut cloud) = (SyncKey::generate().unwrap(), Keychain::new());
    let mut devices = [a, Device::new(at(1))];
    settle(&mut devices, &mut cloud, &key, at(10));
    (key, devices, cloud, project, item)
}

fn converge(devices: &mut [Device], cloud: &mut Keychain, key: &SyncKey, now: Millis) {
    settle(devices, cloud, key, now);
    for device in devices.iter() {
        assert_eq!((&device.items, &device.projects), (&devices[0].items, &devices[0].projects));
        device.assert_tidy();
    }
}

#[test]
fn l_ordre_et_l_affectation_voyagent() {
    let (key, mut devices, mut cloud, project, item) = pair();
    devices[0].environments(project, at(20), |names| names.reverse());
    devices[1].assign(item, Some(project), "production", at(20));
    converge(&mut devices, &mut cloud, &key, at(30));
    assert_eq!(devices[1].names(project), ["production", "test"]);
    assert_eq!(secret(&devices[0].items[&item]).environment, "production");
}

/// Renommé ou retiré ici, un environnement où un autre appareil venait de ranger un secret revient, à la
/// fin de la liste : le secret reste visible.
#[test]
fn un_environnement_qui_sert_encore_revient() {
    for removed in [false, true] {
        let (key, mut devices, mut cloud, project, item) = pair();
        if removed {
            devices[0].assign(item, Some(project), "production", at(20));
            devices[0].environments(project, at(20), |names| names.retain(|name| name != "test"));
        } else {
            devices[0].rename(project, "test", "recette", at(20));
        }
        let late = devices[1].add_secret(project, "test", at(30));
        converge(&mut devices, &mut cloud, &key, at(40));
        let expected: &[&str] =
            if removed { &["production", "test"] } else { &["recette", "production", "test"] };
        assert_eq!(devices[0].names(project), expected);
        assert_eq!(secret(&devices[0].items[&late]).environment, "test");
    }
}

/// Renommé en ne changeant que la casse : ce serait deux fois le même nom.
#[test]
fn un_nom_a_la_casse_pres_est_le_meme() {
    let (key, mut devices, mut cloud, project, _) = pair();
    devices[0].rename(project, "test", "Test", at(20));
    let late = devices[1].add_secret(project, "test", at(30));
    // Deux secrets inconnus du projet, qui ne diffèrent que par la casse.
    let others = ["Essai", "essai"].map(|name| devices[1].add_secret(project, name, at(30)));
    converge(&mut devices, &mut cloud, &key, at(40));
    assert_eq!(devices[1].names(project), ["Test", "production", "Essai"]);
    assert_eq!(secret(&devices[0].items[&late]).environment, "Test");
    assert!(others.iter().all(|id| secret(&devices[0].items[id]).environment == "Essai"));
}

#[test]
fn affecte_a_un_projet_supprime_ailleurs() {
    let (key, mut devices, mut cloud, project, item) = pair();
    devices[0].delete_project(project, at(20));
    let late = devices[1].add_secret(project, "production", at(30));
    converge(&mut devices, &mut cloud, &key, at(40));
    for id in [item, late] {
        let kept = secret(&devices[1].items[&id]);
        assert_eq!((kept.project, kept.environment.is_empty()), (None, false));
    }
}

/// Supprimé ici, mais l'élément du projet vient d'une version plus récente de KeyForge : il vit peut-être
/// encore ailleurs. Le secret que l'autre appareil y range ne lui est pas repris.
#[test]
fn projet_d_une_version_plus_recente() {
    let (key, mut devices, mut cloud, project, _) = pair();
    devices[0].delete_project(project, at(20));
    let late = devices[1].add_secret(project, "test", at(30));
    devices[1].keychain = cloud.clone();
    devices[1].sync(&key, at(31));
    cloud = devices[1].keychain.clone();
    cloud.get_mut(&key.element_name(project).unwrap()).unwrap()[0] = 2;
    devices[0].keychain = cloud.clone();
    devices[0].sync(&key, at(40));
    assert_eq!(
        devices[0].keychain[&key.element_name(late).unwrap()],
        cloud[&key.element_name(late).unwrap()]
    );
    assert_eq!(secret(&devices[0].items[&late]).project, Some(project));
}

/// Un secret à la corbeille ne ramène pas un environnement retiré depuis, sans quoi il ne pourrait plus
/// l'être.
#[test]
fn la_corbeille_ne_retient_pas_un_environnement() {
    let (key, mut devices, mut cloud, project, item) = pair();
    let trashed = devices[0].items.get_mut(&item).unwrap();
    (trashed.trashed_at, trashed.updated_at) = (Some(at(20)), at(20));
    devices[0].environments(project, at(20), |names| names.retain(|name| name != "test"));
    converge(&mut devices, &mut cloud, &key, at(30));
    assert_eq!(devices[1].names(project), ["production"]);
}

#[derive(Clone, Debug)]
enum Action {
    Add(u8),
    Assign(prop::sample::Index, u8),
    Rename(u8, u8),
    Remove(u8),
    Reverse,
    Trash(prop::sample::Index),
    Delete,
    Sync,
}

const NAMES: [&str; 5] = ["test", "production", "Test", "recette", "essai"];

fn name(rank: u8) -> &'static str {
    NAMES[usize::from(rank) % NAMES.len()]
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => any::<u8>().prop_map(Action::Add),
        3 => any::<(prop::sample::Index, u8)>().prop_map(|(item, to)| Action::Assign(item, to)),
        3 => any::<(u8, u8)>().prop_map(|(from, to)| Action::Rename(from, to)),
        2 => any::<u8>().prop_map(Action::Remove),
        1 => Just(Action::Reverse),
        1 => any::<prop::sample::Index>().prop_map(Action::Trash),
        1 => Just(Action::Delete),
        4 => Just(Action::Sync),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Trois appareils qui font n'importe quoi, chacun de son côté, à la même heure ou non : ils
    /// convergent, aucun secret ne se perd, et chacun est dans un environnement qui existe.
    #[test]
    fn chaque_secret_reste_visible(steps in prop::collection::vec((0usize..3, action(), 0u64..3), 1..30)) {
        let (key, [a, b], mut cloud, project, _) = pair();
        let mut devices = [a, b, Device::new(at(2))];
        settle(&mut devices, &mut cloud, &key, at(11));
        let (mut now, mut added) = (20, 1);
        for (device, action, wait) in steps {
            now += wait;
            let device = &mut devices[device];
            let known = |device: &Device, name: &str| {
                let project = device.projects.get(&project);
                project.is_some_and(|project| project.environments.iter().any(|known| known == name))
            };
            let items: Vec<Id> = device.items.keys().copied().collect();
            match action {
                Action::Add(to) if known(device, name(to)) => {
                    device.add_secret(project, name(to), at(now));
                    added += 1;
                }
                Action::Assign(item, to) if known(device, name(to)) => {
                    device.assign(*item.get(&items), Some(project), name(to), at(now));
                }
                Action::Rename(from, to)
                    if known(device, name(from))
                        && !device.names(project).iter().any(|other| {
                            *other != name(from) && other.eq_ignore_ascii_case(name(to))
                        }) =>
                {
                    device.rename(project, name(from), name(to), at(now));
                }
                Action::Remove(from) if device.citing(project, Some(name(from))).is_empty() => {
                    device.environments(project, at(now), |names| names.retain(|other| other != name(from)));
                }
                Action::Reverse => device.environments(project, at(now), |names| names.reverse()),
                Action::Trash(item) => {
                    let item = device.items.get_mut(item.get(&items)).unwrap();
                    (item.trashed_at, item.updated_at) = (Some(at(now)), at(now));
                }
                Action::Delete => device.delete_project(project, at(now)),
                Action::Sync => {
                    device.keychain = cloud.clone();
                    device.sync(&key, at(now));
                    device.assert_tidy();
                    cloud = device.keychain.clone();
                }
                _ => {}
            }
        }
        converge(&mut devices, &mut cloud, &key, at(now + 1));
        prop_assert_eq!(devices[0].items.len(), added);
        if let Some(project) = devices[0].projects.get(&project) {
            let mut names: Vec<_> = project.environments.iter().map(|name| name.to_lowercase()).collect();
            names.sort();
            names.dedup();
            prop_assert_eq!(names.len(), project.environments.len());
        }
    }
}
