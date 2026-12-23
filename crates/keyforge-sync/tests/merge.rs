//! Les cas de fusion, un par un.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Device, Keychain, document, note, settle, text};
use keyforge_crypto::SymmetricKey;
use keyforge_domain::{Id, Item, Login, Millis, Payload, Project, Settings};
use keyforge_sync::{Element, Kind, Legacy, Reason, SyncKey, SyncState, Write};
use serde_json::json;
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const DAY: u64 = Millis::DAY;
const YEAR: u64 = 365 * DAY;

fn at(offset: u64) -> Millis {
    Millis(1_798_761_600_000 + offset)
}

/// Deux appareils à jour, qui partagent un coffre et une entrée.
fn pair() -> (SyncKey, [Device; 2], Keychain, Id, Id) {
    let key = SyncKey::generate().unwrap();
    let (mut a, b) = (Device::new(at(0)), Device::new(at(1)));
    let vault = *a.vaults.keys().next().unwrap();
    let item = a.add(note(vault, "v1", at(0)));
    let mut cloud = Keychain::new();
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(10));
    assert_eq!(devices[0].shared(), devices[1].shared());
    (key, devices, cloud, vault, item)
}

fn exchange(from: &Device, to: &mut Device) {
    to.keychain = from.keychain.clone();
}

fn reasons(plan: &keyforge_sync::Plan) -> Vec<Reason> {
    plan.ignored.iter().map(|ignored| ignored.reason).collect()
}

#[test]
fn deuxieme_fusion_sans_effet() {
    let (key, [mut a, mut b], cloud, vault, _) = pair();
    assert_eq!(a.vaults.len(), 1, "le coffre vide de l'arrivant ne traîne pas");
    assert!(b.vaults.contains_key(&vault));
    for device in [&mut a, &mut b] {
        assert_eq!(device.keychain, cloud);
        let plan = device.sync(&key, at(20));
        assert!(plan.is_local_noop() && plan.is_remote_noop() && plan.ignored.is_empty());
        assert_eq!(plan.state, device.plan(&key, at(30)).state);
    }
}

#[test]
fn la_plus_recente_gagne_et_l_autre_va_dans_l_historique() {
    let (key, [mut a, mut b], _, _, item) = pair();
    a.edit(item, "de a", at(100));
    b.edit(item, "de b", at(200));
    a.sync(&key, at(300));
    exchange(&a, &mut b);
    // b gagne : il garde aussi ce que a avait publié et qu'il n'avait jamais vu.
    let plan = b.sync(&key, at(301));
    assert_eq!(plan.publish.len(), 1);
    assert_eq!(plan.history.iter().map(|r| text(&r.item)).collect::<Vec<_>>(), ["de a"]);
    exchange(&b, &mut a);
    let plan = a.sync(&key, at(302));
    assert_eq!(text(&a.items[&item]), "de b");
    assert_eq!(plan.history.iter().map(|r| text(&r.item)).collect::<Vec<_>>(), ["de a"]);
    assert!(plan.is_remote_noop());
}

#[test]
fn un_favori_ne_use_pas_l_historique() {
    let (key, [mut a, mut b], _, _, item) = pair();
    let own = a.items.get_mut(&item).unwrap();
    (own.favorite, own.updated_at) = (true, at(100));
    a.sync(&key, at(100));
    exchange(&a, &mut b);
    let plan = b.sync(&key, at(101));
    assert!(b.items[&item].favorite && plan.history.is_empty());
}

#[test]
fn egalite_de_dates() {
    let (key, [mut a, mut b], mut cloud, _, item) = pair();
    a.edit(item, "de a", at(100));
    b.edit(item, "de b", at(100));
    let mut reversed = [b.clone(), a.clone()];
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud.clone(), &key, at(200));
    settle(&mut reversed, &mut cloud, &key, at(200));
    let texts: Vec<_> = devices.iter().chain(&reversed).map(|d| text(&d.items[&item])).collect();
    assert!(texts.iter().all(|t| *t == texts[0]), "{texts:?}");
}

#[test]
fn suppression_contre_modification() {
    // La modification précède : supprimée. Elle suit : gardée.
    for (edited, survives) in [(100, false), (200, false), (201, true)] {
        let (key, [mut a, mut b], mut cloud, _, item) = pair();
        a.delete(item, at(200));
        b.edit(item, "de b", at(edited));
        let mut devices = [a, b];
        settle(&mut devices, &mut cloud, &key, at(300));
        for device in &devices {
            assert_eq!(device.items.contains_key(&item), survives, "{edited}");
        }
    }
}

#[test]
fn horloge_en_retard_ou_dans_le_futur() {
    let (key, [mut a, mut b], mut cloud, _, item) = pair();
    // a vit en 2099 ; b, à l'heure, modifie ensuite.
    let far = Millis(4_070_908_800_000);
    a.edit(item, "du futur", far);
    a.sync(&key, far);
    exchange(&a, &mut b);
    b.sync(&key, at(100));
    b.edit(item, "après", at(200));
    b.sync(&key, at(200));
    exchange(&b, &mut a);
    a.sync(&key, far);
    assert_eq!(text(&a.items[&item]), "après");
    assert_eq!(a.items[&item].updated_at, at(200), "la date affichée reste la vraie");
    // Et une suppression faite à l'heure l'emporte aussi.
    b.delete(item, at(300));
    cloud.clone_from(&b.keychain);
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(301));
    assert!(devices.iter().all(|d| d.items.is_empty()));
}

#[test]
fn coffre_supprime_ici_entree_ajoutee_la() {
    let (key, [mut a, mut b], mut cloud, _, item) = pair();
    let work = a.add_vault("Travail", at(50));
    let old = a.add(note(work, "connue", at(50)));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(60));
    [a, b] = devices;
    // b ajoute une entrée avant que a ne supprime le coffre, mais a ne la voit pas.
    let added = b.add(note(work, "inconnue", at(70)));
    a.delete_vault(work, at(80));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(90));
    for device in &devices {
        assert!(device.vaults.contains_key(&work));
        assert!(device.items.contains_key(&added) && device.items.contains_key(&item));
        assert!(!device.items.contains_key(&old));
    }
    // Vidé, le coffre s'en va enfin.
    devices[1].delete(added, at(100));
    settle(&mut devices, &mut cloud, &key, at(110));
    assert!(devices.iter().all(|d| !d.vaults.contains_key(&work)));
}

#[test]
fn coffre_supprime_livre_avant_ses_entrees() {
    let (key, [mut a, mut b], mut cloud, _, _) = pair();
    let work = a.add_vault("Travail", at(50));
    let item = a.add(note(work, "x", at(50)));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(60));
    [a, b] = devices;
    a.delete_vault(work, at(80));
    a.sync(&key, at(80));
    // Seule la trace du coffre arrive : b garde tout, et n'annonce rien de faux.
    let name = key.element_name(work).unwrap();
    b.keychain.insert(name.clone(), a.keychain[&name].clone());
    let plan = b.sync(&key, at(90));
    assert!(plan.is_local_noop() && plan.is_remote_noop());
    assert!(b.items.contains_key(&item));
    exchange(&a, &mut b);
    let plan = b.sync(&key, at(91));
    assert_eq!(plan.remove, [(Kind::Item, item), (Kind::Vault, work)]);
    assert!(plan.is_remote_noop());
}

#[test]
fn entree_livree_avant_son_coffre() {
    let (key, [mut a, mut b], _, _, item) = pair();
    let work = a.add_vault("Travail", at(50));
    let added = a.add(note(work, "x", at(50)));
    let own = a.items.get_mut(&item).unwrap();
    (own.vault, own.updated_at) = (work, at(51));
    a.sync(&key, at(60));
    let name = key.element_name(work).unwrap();
    exchange(&a, &mut b);
    let vault = b.keychain.remove(&name).unwrap();
    let before = b.state.clone();
    let plan = b.sync(&key, at(70));
    assert_eq!(b.state, before);
    assert!(plan.is_local_noop() && plan.is_remote_noop());
    assert_eq!(reasons(&plan), [Reason::VaultMissing, Reason::VaultMissing]);
    b.keychain.insert(name, vault);
    let plan = b.sync(&key, at(80));
    assert!(plan.ignored.is_empty() && plan.is_remote_noop());
    assert_eq!(b.items[&added].vault, work);
    assert_eq!(b.items[&item].vault, work);
}

#[test]
fn dernier_coffre_supprime_de_part_et_d_autre() {
    let (key, [mut a, mut b], mut cloud, first, item) = pair();
    let second = a.add_vault("Travail", at(50));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(60));
    [a, b] = devices;
    a.delete_vault(first, at(70));
    b.delete(item, at(71));
    b.delete_vault(second, at(80));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(90));
    for device in &devices {
        assert_eq!(device.vaults.keys().copied().collect::<Vec<_>>(), [second]);
    }
    // Un nouveau coffre le remplace partout.
    let third = devices[0].add_vault("Neuf", at(100));
    settle(&mut devices, &mut cloud, &key, at(110));
    for device in &devices {
        assert_eq!(device.vaults.keys().copied().collect::<Vec<_>>(), [third]);
    }
}

#[test]
fn deux_coffres_personnel_se_rejoignent() {
    let key = SyncKey::generate().unwrap();
    let (mut a, mut b) = (Device::new(at(5)), Device::new(at(0)));
    let (va, vb) = (*a.vaults.keys().next().unwrap(), *b.vaults.keys().next().unwrap());
    // Reprises du même coffre de KeyForge 1 : mêmes identifiants, mêmes dates.
    for n in 0..20 {
        let item = note(va, &format!("n{n}"), at(0));
        b.add(Item { vault: vb, ..item.clone() });
        a.add(item);
    }
    let only_a = a.add(note(va, "à a", at(1)));
    let local = b.add(document(vb, at(1)));
    let file = a.add(document(va, at(1)));
    // Les deux publient avant de se voir.
    a.sync(&key, at(10));
    b.sync(&key, at(10));
    let mut cloud = a.keychain.clone();
    cloud.extend(b.keychain.clone());
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(20));
    assert_eq!(devices[0].shared(), devices[1].shared());
    for device in &devices {
        assert_eq!(device.vaults.keys().copied().collect::<Vec<_>>(), [vb], "le plus ancien");
        assert!(device.history.is_empty());
    }
    assert_eq!(devices[0].items.len(), 22);
    assert!(devices[1].items.contains_key(&only_a) && devices[1].items.contains_key(&local));
    assert_eq!(devices[0].items[&file].vault, vb, "le document suit, sans voyager");
    // Un homonyme créé ensuite est voulu.
    let twin = devices[0].add_vault("Personnel", at(30));
    settle(&mut devices, &mut cloud, &key, at(40));
    assert!(devices[1].vaults.contains_key(&twin) && devices[1].vaults.contains_key(&vb));
}

#[test]
fn homonymes_d_un_meme_appareil() {
    let key = SyncKey::generate().unwrap();
    let mut a = Device::new(at(0));
    a.add_vault("Personnel", at(1));
    let mut devices = [a, Device::default()];
    let mut cloud = Keychain::new();
    settle(&mut devices, &mut cloud, &key, at(10));
    assert_eq!(devices[1].vaults.len(), 2);
}

#[test]
fn un_document_reste_mais_son_coffre_voyage() {
    let (key, [mut a, mut b], mut cloud, _, _) = pair();
    let papers = b.add_vault("Papiers", at(50));
    let file = b.add(document(papers, at(50)));
    let plan = b.sync(&key, at(60));
    assert_eq!(plan.publish.len(), 1);
    exchange(&b, &mut a);
    a.sync(&key, at(61));
    assert!(a.vaults.contains_key(&papers) && !a.items.contains_key(&file));
    // a supprime ce coffre, vide à ses yeux : b y garde son document.
    a.delete_vault(papers, at(70));
    a.sync(&key, at(70));
    a.sync(&key, at(70));
    exchange(&a, &mut b);
    let plan = b.sync(&key, at(71));
    assert!(plan.is_local_noop() && plan.is_remote_noop());
    assert!(b.items.contains_key(&file) && b.vaults.contains_key(&papers));
    // Une entrée qui voyage y ramène le coffre chez tous, même la trace effacée d'iCloud.
    let shared = b.add(note(papers, "x", at(80)));
    b.keychain.remove(&key.element_name(papers).unwrap()).unwrap();
    b.sync(&key, at(81));
    cloud.clone_from(&b.keychain);
    let mut devices = [a, b, Device::default()];
    settle(&mut devices, &mut cloud, &key, at(90));
    assert!(devices.iter().all(|d| d.items[&shared].vault == papers));
    // Supprimer un document ne laisse aucune trace.
    let before = devices[1].state.clone();
    devices[1].delete(file, at(100));
    assert_eq!(devices[1].state, before);
}

#[test]
fn traces_oubliees_au_bout_d_un_an() {
    let (key, [mut a, mut b], _, _, item) = pair();
    let name = key.element_name(item).unwrap();
    let absent = b.clone();
    a.delete(item, at(100));
    a.sync(&key, at(100));
    exchange(&a, &mut b);
    b.sync(&key, at(30 * DAY));
    assert!(a.sync(&key, at(101)).is_remote_noop());
    // Ouvert chaque mois, il la garde un an.
    for month in 1..=12 {
        assert!(a.sync(&key, at(100 + month * 30 * DAY)).is_remote_noop());
    }
    let plan = a.sync(&key, at(YEAR + 101));
    assert_eq!(plan.unpublish, [name.as_str()]);
    // b, qui l'a apprise plus tard, ne la remet pas.
    exchange(&a, &mut b);
    assert!(b.sync(&key, at(YEAR + 101)).is_remote_noop());
    assert!(!b.keychain.contains_key(&name));
    // Un appareil absent tout ce temps ramène l'entrée ; b s'en souvient encore et la supprime.
    let mut late = absent.clone();
    exchange(&a, &mut late);
    assert_eq!(late.sync(&key, at(YEAR + 200)).publish.len(), 1);
    exchange(&late, &mut b);
    assert_eq!(b.sync(&key, at(YEAR + 201)).publish.len(), 1);
    assert!(!b.items.contains_key(&item));
    // Plus aucun appareil ne s'en souvient : elle revient, plutôt que d'être perdue.
    b = Device { state: SyncState::new(), ..a.clone() };
    exchange(&late, &mut b);
    b.sync(&key, at(3 * YEAR));
    assert!(b.items.contains_key(&item));
}

#[test]
fn trace_publiee_un_an_apres() {
    // Supprimée, puis l'appareil n'est plus ouvert pendant deux ans : la trace part quand même.
    let (key, [mut a, mut b], _, _, item) = pair();
    a.delete(item, at(100));
    assert_eq!(a.sync(&key, at(2 * YEAR)).publish.len(), 1);
    assert!(a.sync(&key, at(2 * YEAR)).is_remote_noop());
    exchange(&a, &mut b);
    assert_eq!(b.sync(&key, at(2 * YEAR)).remove, [(Kind::Item, item)]);
}

#[test]
fn une_vieille_trace_agit_encore() {
    let (key, [mut a, mut b], _, _, item) = pair();
    a.delete(item, at(100));
    a.sync(&key, at(100));
    exchange(&a, &mut b);
    assert_eq!(b.sync(&key, at(2 * YEAR)).remove, [(Kind::Item, item)]);
}

#[test]
fn corbeille_videe_seule_contre_restauration() {
    let (key, [mut a, mut b], mut cloud, _, item) = pair();
    let own = a.items.get_mut(&item).unwrap();
    (own.trashed_at, own.updated_at) = (Some(at(DAY)), at(DAY));
    a.sync(&key, at(DAY));
    exchange(&a, &mut b);
    b.sync(&key, at(DAY + 1));
    // b la ressort au 29e jour ; a, sans le savoir, vide sa corbeille au 31e.
    let own = b.items.get_mut(&item).unwrap();
    (own.trashed_at, own.updated_at) = (None, at(30 * DAY));
    let trashed = a.items.remove(&item).unwrap();
    a.state.expire_item(&trashed).unwrap();
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(33 * DAY));
    assert!(devices.iter().all(|d| d.items[&item].trashed_at.is_none()));
}

#[test]
fn coupure_avant_la_publication() {
    let (key, [mut a, mut b], _, _, item) = pair();
    a.edit(item, "v2", at(100));
    let cut = a.plan(&key, at(100));
    a.commit(&cut);
    let retry = a.sync(&key, at(200));
    assert!(retry.is_local_noop());
    assert_eq!(retry.publish.len(), 1);
    exchange(&a, &mut b);
    b.sync(&key, at(201));
    assert_eq!(text(&b.items[&item]), "v2");
    // Coupé avant même la transaction : rien n'a changé.
    a.edit(item, "v3", at(300));
    let (first, second) = (a.plan(&key, at(300)), a.plan(&key, at(400)));
    assert_eq!(first.state, second.state);
}

#[test]
fn element_recopie_ou_remis_en_arriere() {
    let (key, [mut a, mut b], _, vault, item) = pair();
    let (item_name, vault_name) = (key.element_name(item).unwrap(), key.element_name(vault).unwrap());
    let old = a.keychain[&item_name].clone();
    a.edit(item, "v2", at(100));
    a.sync(&key, at(100));
    // L'ancienne version remise : recouverte, sans rien perdre ici.
    a.keychain.insert(item_name.clone(), old);
    let plan = a.sync(&key, at(200));
    assert!(plan.is_local_noop());
    assert_eq!(plan.publish.len(), 1);
    // Recopié sous le nom d'un autre : ignoré, et laissé en place.
    exchange(&a, &mut b);
    let copy = b.keychain[&item_name].clone();
    b.keychain.insert(vault_name.clone(), copy.clone());
    b.vaults.get_mut(&vault).unwrap().name = "Maison".into();
    let plan = b.sync(&key, at(300));
    assert_eq!(plan.ignored.len(), 1);
    assert_eq!((plan.ignored[0].id, plan.ignored[0].reason), (Some(vault), Reason::Altered));
    assert_eq!(b.keychain[&vault_name], copy);
    assert_eq!(text(&b.items[&item]), "v2");
}

#[test]
fn illisible_n_est_ni_efface_ni_remplace() {
    let (key, [mut a, _], _, _, item) = pair();
    let name = key.element_name(item).unwrap();
    let intact = a.keychain[&name].clone();
    let other = SyncKey::generate().unwrap();
    let foreign = Device::new(at(0)).plan(&other, at(0)).publish.remove(0);
    let mut newer = intact.clone();
    newer[0] = 2;
    let mut altered = intact;
    *altered.last_mut().unwrap() ^= 1;
    let huge = vec![1; keyforge_sync::MAX_ELEMENT + 1];
    let cases = [
        (newer, Reason::Newer),
        (altered, Reason::Altered),
        (foreign.value, Reason::OtherKey),
        (huge, Reason::TooLarge),
        (vec![], Reason::Altered),
        (vec![1; 12], Reason::OtherKey),
    ];
    a.edit(item, "v2", at(100));
    for (value, reason) in cases {
        let mut device = a.clone();
        device.keychain.insert(name.clone(), value.clone());
        device.sync(&key, at(150));
        device.delete(item, at(200));
        let plan = device.sync(&key, at(200));
        assert_eq!(reasons(&plan), [reason]);
        assert_eq!(plan.ignored[0].id, Some(item));
        assert_eq!(device.keychain[&name], value);
    }
}

#[test]
fn nouvelle_cle_apres_une_coupure() {
    let (_, [mut a, mut b], _, vault, item) = pair();
    let gone = a.add(note(vault, "à effacer", at(20)));
    b.items.insert(gone, a.items[&gone].clone());
    a.delete(gone, at(50));
    let key = SyncKey::generate().unwrap();
    let mut cloud = Keychain::new();
    let mut devices = [a, b, Device::default()];
    settle(&mut devices, &mut cloud, &key, at(100));
    assert_eq!(cloud.len(), 3);
    for device in &devices {
        assert!(device.items.contains_key(&item) && !device.items.contains_key(&gone));
    }
}

#[test]
fn trousseau_vide_et_enregistrement_manquant() {
    let (key, [mut a, _], cloud, _, item) = pair();
    a.keychain.clear();
    let plan = a.sync(&key, at(100));
    assert!(plan.is_local_noop());
    assert_eq!(a.keychain.len(), cloud.len());
    // Disparue sans trace, elle revient.
    let lost = a.items.remove(&item).unwrap();
    assert_eq!(a.sync(&key, at(200)).write, [Write::Item(lost)]);
}

#[test]
fn restauree_apres_suppression() {
    let (key, [mut a, b], mut cloud, _, item) = pair();
    let copy = a.items[&item].clone();
    a.delete(item, at(100));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(110));
    devices[0].add(copy);
    settle(&mut devices, &mut cloud, &key, at(120));
    assert!(devices.iter().all(|d| d.items.contains_key(&item)));
}

#[test]
fn projets_et_reglages() {
    let (key, [mut a, mut b], _, _, _) = pair();
    let project = Project {
        id: Id::random(),
        name: "Site".into(),
        description: String::new(),
        environments: vec!["production".into()],
        created_at: at(20),
        updated_at: at(20),
    };
    a.projects.insert(project.id, project.clone());
    let settings = |value| match value {
        serde_json::Value::Object(values) => Some(Settings { id: Settings::ID, values }),
        _ => None,
    };
    a.settings = settings(json!({"privacy": {"mask": false, "lock": 0}, "face_id": true}));
    b.settings = settings(json!({"face_id": false}));
    a.sync(&key, at(30));
    exchange(&a, &mut b);
    b.sync(&key, at(31));
    assert_eq!(b.projects[&project.id], project);
    // Les réglages de l'appareil restent, les partagés arrivent, valeurs fausses comprises.
    assert_eq!(b.settings, settings(json!({"privacy": {"mask": false, "lock": 0}, "face_id": false})));
    // Un appareil qui arrive prend les réglages du compte.
    let settings_of_c = settings(json!({"privacy": {"mask": true}}));
    let mut c = Device { settings: settings_of_c, ..Device::default() };
    exchange(&b, &mut c);
    assert!(c.sync(&key, at(40)).is_remote_noop());
    assert_eq!(c.settings, settings(json!({"privacy": {"mask": false, "lock": 0}})));
    // Un changement l'emporte, puis la suppression du projet.
    c.settings = settings(json!({"privacy": {"mask": true}, "theme": "nuit"}));
    c.state.delete_project(&c.projects.remove(&project.id).unwrap(), at(50));
    assert_eq!(c.sync(&key, at(50)).publish.len(), 2);
    exchange(&c, &mut b);
    b.sync(&key, at(51));
    assert_eq!(b.settings, settings(json!({"privacy": {"mask": true}, "theme": "nuit", "face_id": false})));
    assert!(b.projects.is_empty());
}

#[test]
fn ancien_coffre_icloud() {
    let (key, [mut a, _], _, vault, item) = pair();
    let known = a.items[&item].clone();
    let fresh = note(vault, "de l'ancien iPhone", at(500));
    let edited = Item { updated_at: at(600), title: "changée".into(), ..known.clone() };
    let items = [fresh.clone(), edited.clone()];
    let legacy = Legacy { items: &items, deleted: &[] };
    let plan = a.plan_with(&key, &legacy, at(700));
    assert_eq!(plan.write.len(), 2);
    assert_eq!((plan.history.len(), plan.publish.len()), (1, 2));
    a.commit(&plan);
    a.publish(&plan);
    // Relu à chaque ouverture, il n'apporte plus rien ; converti autrement non plus.
    let items = [fresh, Item { title: "convertie autrement".into(), ..edited }];
    let legacy = Legacy { items: &items, deleted: &[] };
    let plan = a.plan_with(&key, &legacy, at(800));
    assert!(plan.is_local_noop() && plan.is_remote_noop());
    // Ce qui est supprimé ici le reste, tant que l'ancien coffre le contient.
    a.delete(item, at(900));
    for month in 1..40 {
        let plan = a.plan_with(&key, &legacy, at(900 + month * 30 * DAY));
        a.commit(&plan);
        a.publish(&plan);
        assert!(!a.items.contains_key(&item), "mois {month}");
        assert!(plan.unpublish.is_empty());
    }
    // Un élément illisible n'est pas remplacé, même par ce que l'ancien coffre apporte.
    let other = [note(vault, "autre", at(1000))];
    let mut unreadable = a.clone();
    unreadable.keychain.insert(key.element_name(other[0].id).unwrap(), vec![2; 100]);
    let plan = unreadable.plan_with(&key, &Legacy { items: &other, deleted: &[] }, at(1100));
    assert_eq!((plan.write.len(), reasons(&plan)), (1, vec![Reason::Newer]));
    assert!(plan.publish.is_empty());
    // Une suppression faite sur un appareil resté à KeyForge 1.
    let gone = *a.items.keys().next().unwrap();
    let legacy = Legacy { items: &[], deleted: &[(gone, at(50 * 30 * DAY))] };
    let plan = a.plan_with(&key, &legacy, at(51 * 30 * DAY));
    assert!(plan.remove.is_empty(), "jamais d'effacement direct");
    a.commit(&plan);
    assert_eq!(a.items[&gone].trashed_at, Some(at(51 * 30 * DAY)));
    assert!(a.plan_with(&key, &legacy, at(52 * 30 * DAY)).is_local_noop());
}

/// Une suppression de KeyForge 1 met à la corbeille sur tous les appareils, une seule fois, et
/// attend l'entrée si elle n'est pas encore arrivée.
#[test]
fn supprimee_dans_keyforge_1() {
    let (key, [mut a, mut b], mut cloud, vault, item) = pair();
    let deleted = [(item, at(100))];
    let legacy = Legacy { items: &[], deleted: &deleted };
    // Les deux l'apprennent chacun de leur côté.
    for (device, now) in [(&mut a, at(200)), (&mut b, at(300))] {
        let plan = device.plan_with(&key, &legacy, now);
        device.commit(&plan);
        assert_eq!(device.items[&item].trashed_at, Some(now));
        assert_eq!(plan.publish.len(), 1);
        assert!(plan.history.is_empty());
    }
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(400));
    assert_eq!(devices[0].shared(), devices[1].shared());
    // Ressortie de la corbeille, elle y échappe, même pour qui ne l'apprend que maintenant.
    let own = devices[1].items.get_mut(&item).unwrap();
    (own.trashed_at, own.updated_at) = (None, at(500));
    settle(&mut devices, &mut cloud, &key, at(500));
    let plan = devices[0].plan_with(&key, &legacy, at(600));
    assert!(plan.is_local_noop() && plan.is_remote_noop());
    // Modifiée après la suppression, elle reste.
    let edited = devices[0].add(note(vault, "plus récente", at(700)));
    let older = [(edited, at(650))];
    assert!(devices[0].plan_with(&key, &Legacy { items: &[], deleted: &older }, at(800)).write.is_empty());
    // Ramenée par une sauvegarde après la suppression, aussi.
    let later = [(edited, at(750))];
    devices[0].state.restored([edited], at(760));
    let plan = devices[0].plan_with(&key, &Legacy { items: &[], deleted: &later }, at(800));
    // Elle repart à la date de la restauration : un appareil qui ne connaît que la suppression ne la
    // jettera pas.
    assert_eq!((plan.write.len(), plan.publish.len()), (0, 1));
    assert_eq!(plan.state.agreed_at(edited), Some(at(760)));

    // Un appareil mis à jour sait que KeyForge 1 l'avait supprimée ; un autre l'a encore.
    let (key, [_, b], mut cloud, _, item) = pair();
    let mut late = Device::new(at(60));
    late.state.deleted_in_keyforge_1(item, at(100));
    // L'ancien coffre la contient toujours : elle n'en revient pas.
    let home = *late.vaults.keys().next().unwrap();
    let old = [Item { id: item, ..note(home, "v1", at(0)) }];
    let plan = late.plan_with(&key, &Legacy { items: &old, deleted: &[] }, at(150));
    late.commit(&plan);
    assert!(late.items.is_empty());
    let mut devices = [late, b];
    settle(&mut devices, &mut cloud, &key, at(200));
    assert!(devices.iter().all(|device| device.items[&item].trashed_at == Some(at(200))));
    assert_eq!(devices[0].state.deleted_at(item), None);
}

/// Une sauvegarde restaurée l'emporte sur les suppressions d'avant, même apprises après elle, et
/// jamais sur un contenu plus récent.
#[test]
fn restauration_contre_vieille_trace() {
    let (key, [mut a, mut b], mut cloud, vault, item) = pair();
    let edited = b.add(note(vault, "v1", at(20)));
    b.sync(&key, at(20));
    cloud.extend(b.keychain.clone());
    let backup = [b.items[&item].clone(), b.items[&edited].clone(), document(vault, at(20))];
    // Depuis, l'autre appareil a supprimé la première et modifié la seconde.
    a.keychain = cloud.clone();
    a.sync(&key, at(30));
    a.delete(item, at(100));
    a.edit(edited, "v2", at(100));
    a.sync(&key, at(100));
    cloud.extend(a.keychain.clone());

    // Un appareil neuf restaure la sauvegarde avant sa première synchronisation, ou un appareil du
    // compte avant d'avoir appris la suppression.
    let mut fresh = Device::new(at(190));
    fresh.vaults.insert(vault, b.vaults[&vault].clone());
    for mut device in [fresh, b] {
        for item in &backup {
            device.items.insert(item.id, item.clone());
        }
        device.state.restored(backup.iter().map(|item| item.id), at(200));
        device.keychain = cloud.clone();
        let plan = device.sync(&key, at(300));
        assert!(plan.remove.iter().all(|(kind, _)| *kind != Kind::Item));
        assert_eq!(text(&device.items[&edited]), "v2", "le contenu le plus récent reste");
        let mut devices = [device, a.clone()];
        let mut cloud = cloud.clone();
        settle(&mut devices, &mut cloud, &key, at(400));
        assert!(devices.iter().all(|device| device.items.contains_key(&item)));
        // La supprimer ensuite la supprime, même depuis un appareil dont l'horloge retarde.
        devices[1].delete(item, at(50));
        settle(&mut devices, &mut cloud, &key, at(500));
        assert!(devices.iter().all(|device| !device.items.contains_key(&item)));
    }
}

/// La vieille trace peut arriver bien après la première fusion, ou après un saut de l'horloge.
#[test]
fn une_restauration_attend_les_vieilles_traces() {
    let (key, [mut a, mut b], _, _, item) = pair();
    let content = b.items[&item].clone();
    a.sync(&key, at(30));
    a.delete(item, at(100));
    a.sync(&key, at(100));
    b.keychain.clear();
    b.state = SyncState::new();
    b.state.restored([content.id], at(200));
    // Synchronisation activée bien plus tard, puis une horloge fausse un instant : la marque tient.
    for day in [300, 310, 90_000, 311, 320] {
        b.sync(&key, at(day * DAY));
        assert_eq!(b.state.restored_at(item), Some(at(200)), "{day}");
    }
    exchange(&a, &mut b);
    b.sync(&key, at(321 * DAY));
    assert!(b.items.contains_key(&item));
    // Coupée puis réactivée, le compte peut encore livrer les siennes : elle repart.
    b.state.leave();
    for day in [340, 365, 390] {
        b.sync(&key, at(day * DAY));
        assert_eq!(b.state.restored_at(item), Some(at(200)), "{day}");
    }
    // Et finit par s'effacer.
    for day in 391..420 {
        b.sync(&key, at(day * DAY));
    }
    assert_eq!(b.state.restored_at(item), None);
}

/// Deux appareils mis à jour hors ligne dérivent la même clé ; et une clé qui n'est pas encore
/// arrivée n'est jamais remplacée.
#[test]
fn cle_venue_de_keyforge_1() {
    let old = SymmetricKey::from_slice(&[7; 32]).unwrap();
    let key = SyncKey::from_keyforge_1(&old).unwrap();
    // Figée : la changer couperait en deux les comptes déjà mis à jour.
    assert_eq!(
        keyforge_crypto::hex(key.expose()),
        "afc068ca6cc1ad6e747162bb52e880b83973c170d3ba58994e57d0673d24d64f"
    );
    assert_ne!(key.expose(), old.expose());
    assert_eq!(SyncKey::propose(Some(&old), &[]).unwrap(), Some(key.clone()));
    let element = |key: &SyncKey| {
        let device = Device::new(at(0));
        device.plan(key, at(0)).publish
    };
    assert_eq!(SyncKey::propose(Some(&old), &element(&key)).unwrap(), Some(key));
    let other = element(&SyncKey::generate().unwrap());
    assert_eq!(SyncKey::propose(Some(&old), &other).unwrap(), None);
    assert_eq!(SyncKey::propose(None, &other).unwrap(), None);
    assert!(SyncKey::propose(None, &[]).unwrap().is_some());
}

/// L'état en morceaux : relu à l'identique, et une suppression n'en change qu'un.
#[test]
fn etat_en_morceaux() {
    let (key, [mut a, _], _, vault, item) = pair();
    let more: Vec<Id> = (0..200).map(|n| a.add(note(vault, &n.to_string(), at(20)))).collect();
    a.state.restored([more[0]], at(25));
    a.sync(&key, at(30));
    a.state.deleted_in_keyforge_1(Id::random(), at(31));
    let parts = a.state.to_parts().unwrap();
    let read = |parts: &BTreeMap<u8, _>| {
        SyncState::from_parts(parts.values().map(|part: &Zeroizing<Vec<u8>>| part.as_slice())).unwrap()
    };
    assert_eq!(read(&parts), a.state);
    let content = a.items[&item].clone();
    a.delete(item, at(100));
    let changed = a.state.to_parts().unwrap();
    let different: Vec<_> = changed.iter().filter(|(n, part)| parts.get(n) != Some(part)).collect();
    assert_eq!(different.iter().map(|(n, _)| **n).collect::<Vec<_>>(), [SyncState::part_of(item)]);
    // Le même résultat avec les seuls morceaux utiles.
    let few = BTreeMap::from([0, SyncState::part_of(item)].map(|n| (n, parts[&n].clone())));
    let mut partial = read(&few);
    partial.delete_item(&content, at(100));
    assert!(partial.to_parts().unwrap().iter().all(|(n, part)| changed[n] == *part));
    assert!(SyncState::from_parts([&b"{\"format\":2}"[..]]).is_err());
}

/// Coupée puis réactivée, même sous la même clé : tout est republié, suppressions comprises.
#[test]
fn coupee_puis_reactivee() {
    let (key, [mut a, mut b], _, _, item) = pair();
    a.delete(item, at(100));
    a.sync(&key, at(100));
    assert!(a.state.is_active() && a.state.has_merged(&key));
    a.state.leave();
    a.keychain.clear();
    assert!(!a.state.is_active() && !a.state.has_merged(&key));
    assert_eq!(a.sync(&key, at(200)).publish.len(), 2);
    exchange(&a, &mut b);
    assert_eq!(b.sync(&key, at(300)).remove, [(Kind::Item, item)]);
}

#[test]
fn identifiant_deja_pris() {
    let (key, [mut a, mut b], _, vault, item) = pair();
    // Ici, la même entrée est devenue un document.
    let file = Item { id: item, ..document(vault, at(50)) };
    b.items.insert(item, file.clone());
    a.edit(item, "v2", at(100));
    a.sync(&key, at(100));
    exchange(&a, &mut b);
    let plan = b.sync(&key, at(110));
    assert_eq!(reasons(&plan), [Reason::Conflict]);
    assert!(plan.is_remote_noop());
    assert_eq!(b.items[&item], file);
}

#[test]
fn trop_grande_pour_voyager() {
    let (key, [mut a, _], _, vault, _) = pair();
    let big = a.add(note(vault, &"x".repeat(600 * 1024), at(50)));
    let plan = a.sync(&key, at(60));
    assert_eq!((plan.ignored[0].id, plan.ignored[0].reason), (Some(big), Reason::TooLarge));
    assert!(plan.is_remote_noop() && a.items.contains_key(&big));
}

#[test]
fn ce_que_voit_un_observateur() {
    let (key, [mut a, _], _, vault, item) = pair();
    let login = |password: &str| {
        let payload = Payload::Login(Login {
            username: "moi@exemple.fr".into(),
            password: password.into(),
            urls: vec!["https://banque.example/connexion".into()],
            ..Login::default()
        });
        Item::new(vault, "Banque", payload, at(50))
    };
    a.add(login("court"));
    a.add(login(&"long".repeat(40)));
    a.delete(item, at(60));
    let plan = a.sync(&key, at(70));
    // Deux identifiants et une trace : même taille, rien de lisible.
    assert_eq!(plan.publish.len(), 3);
    for element in &plan.publish {
        assert_eq!(element.value.len(), plan.publish[0].value.len());
        assert_eq!(element.name.len(), 64);
        let shown = String::from_utf8_lossy(&element.value);
        assert!(!shown.contains("Banque") && !shown.contains("vault"));
    }
    let printed = format!("{:?} {key:?}", a.state);
    assert!(!printed.contains("court") && printed.contains("[empreinte]") && printed.contains("[secret]"));
}

#[test]
fn cle_et_etat_relus() {
    let key = SyncKey::generate().unwrap();
    let again = SyncKey::from_bytes(key.expose()).unwrap();
    let id = Id::random();
    assert_eq!(key, again);
    assert_eq!(key.element_name(id), again.element_name(id));
    assert_ne!(key.element_name(id), SyncKey::generate().unwrap().element_name(id));
    assert!(!key.element_name(id).unwrap().contains(&id.to_string()[..8]));
    assert!(SyncKey::from_bytes(&[0; 31]).is_err());
    assert_eq!(SyncState::from_bytes(b"{\"format\":2}"), Err(keyforge_sync::SyncError::NewerState));
    assert_eq!(SyncState::from_bytes(b"[]"), Err(keyforge_sync::SyncError::State));
}

#[test]
fn elements_en_double() {
    let (key, [mut a, b], _, _, item) = pair();
    let name = key.element_name(item).unwrap();
    let old = Element { name: name.clone(), value: a.keychain[&name].clone() };
    a.edit(item, "v2", at(100));
    a.sync(&key, at(100));
    let new = Element { name: name.clone(), value: a.keychain[&name].clone() };
    let vaults: Vec<_> = b.vaults.values().cloned().collect();
    let items: Vec<_> = b.items.values().cloned().collect();
    let local = keyforge_sync::Local { vaults: &vaults, items: &items, ..Default::default() };
    for elements in [[old.clone(), new.clone()], [new, old]] {
        let plan =
            keyforge_sync::plan(&key, &b.state, &local, &Legacy::default(), &elements, at(200)).unwrap();
        assert_eq!(plan.write.len(), 1);
    }
}

/// Une date absurde (un import, une base restaurée) ne fige pas l'entrée : on peut toujours la
/// modifier, la supprimer et la recréer.
#[test]
fn date_sans_borne() {
    let (key, [mut a, mut b], mut cloud, _, item) = pair();
    a.edit(item, "absurde", Millis(u64::MAX));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(100));
    [a, b] = devices;
    for n in 0..10 {
        let content = format!("v{n}");
        b.edit(item, &content, at(200 + n));
        let mut devices = [b, a];
        settle(&mut devices, &mut cloud, &key, at(200 + n));
        [b, a] = devices;
        assert_eq!((text(&a.items[&item]), text(&b.items[&item])), (&*content, &*content));
    }
    let copy = a.items[&item].clone();
    a.delete(item, at(300));
    let mut devices = [a, b];
    settle(&mut devices, &mut cloud, &key, at(300));
    assert!(devices.iter().all(|d| d.items.is_empty()));
    devices[0].add(copy);
    settle(&mut devices, &mut cloud, &key, at(400));
    assert!(devices.iter().all(|d| d.items.contains_key(&item)));
}

/// Une horloge fausse le temps d'une fusion n'efface aucune trace : sinon l'appareil hors ligne
/// ce jour-là ferait revenir tout ce qui a été supprimé.
#[test]
fn horloge_fausse_un_instant_garde_les_traces() {
    for wrong in [Millis(0), Millis(4_070_908_800_000)] {
        let (key, [mut a, mut late], _, _, item) = pair();
        a.delete(item, at(DAY));
        for now in [at(DAY), wrong, at(2 * DAY), at(3 * DAY)] {
            assert!(a.sync(&key, now).unpublish.is_empty());
        }
        assert!(a.keychain.contains_key(&key.element_name(item).unwrap()));
        exchange(&a, &mut late);
        assert_eq!(late.sync(&key, at(3 * DAY)).remove, [(Kind::Item, item)]);
    }
}

/// À égalité de dates aussi, ce qu'un autre appareil avait publié et qui va être recouvert est
/// gardé : cet appareil n'est peut-être plus là pour le faire.
#[test]
fn egalite_de_dates_garde_ce_qui_est_recouvert() {
    let (key, [a, b], _, _, item) = pair();
    let mut covered = 0;
    for n in 0..16 {
        let (mut a, mut b) = (a.clone(), b.clone());
        a.edit(item, &format!("de a {n}"), at(100));
        b.edit(item, &format!("de b {n}"), at(100));
        b.sync(&key, at(100)); // hors ligne : b retient sa version
        a.sync(&key, at(100));
        exchange(&a, &mut b);
        let plan = b.sync(&key, at(101));
        if text(&b.items[&item]).starts_with("de b") {
            covered += 1;
            let kept: Vec<_> = plan.history.iter().map(|r| text(&r.item)).collect();
            assert_eq!(kept, [format!("de a {n}")]);
            assert!(b.plan(&key, at(102)).history.is_empty(), "une seule fois");
        }
    }
    assert!(covered > 0);
}

/// L'appareil mis à jour rejoint le compte avec son coffre d'office : les entrées de l'ancien
/// coffre iCloud y ont été converties, et arrivent dès la première fusion.
#[test]
fn ancien_coffre_et_coffre_d_office() {
    let (key, [a, _], _, vault, _) = pair();
    let mut c = Device::new(at(50));
    let home = *c.vaults.keys().next().unwrap();
    let old = [note(home, "de l'ancien iPhone", at(40))];
    exchange(&a, &mut c);
    let plan = c.plan_with(&key, &Legacy { items: &old, deleted: &[] }, at(60));
    assert!(plan.ignored.is_empty());
    c.commit(&plan);
    assert_eq!(c.items[&old[0].id].vault, vault, "les deux « Personnel » se joignent");
    assert_eq!(c.vaults.len(), 1);
}

/// L'ancienne app ne connaît ni coffre, ni étiquette, ni dossier : y modifier une entrée ne la
/// déplace pas et ne les efface pas.
#[test]
fn modifiee_dans_keyforge_1() {
    let (key, [mut a, _], _, vault, _) = pair();
    let work = a.add_vault("Travail", at(20));
    let login = |password: &str, urls: &[&str], otp: Option<&str>| {
        Payload::Login(Login {
            password: password.into(),
            urls: urls.iter().map(|url| (*url).to_owned()).collect(),
            otp: otp.map(Into::into),
            ..Login::default()
        })
    };
    let mut item = Item::new(work, "Banque", login("ancien", &["a.fr", "b.fr"], Some("otpauth://x")), at(20));
    item.tags = vec!["argent".into()];
    item.folder = "Comptes".into();
    let id = a.add(item);
    a.sync(&key, at(30));
    let edited =
        Item { id, updated_at: at(40), ..Item::new(vault, "Banque", login("neuf", &["c.fr"], None), at(20)) };
    let invalid = Item { title: String::new(), ..note(vault, "x", at(40)) };
    let old = [edited, invalid.clone()];
    let plan = a.plan_with(&key, &Legacy { items: &old, deleted: &[] }, at(50));
    assert_eq!(plan.history.len(), 1);
    // Ce que la base refuserait ferait échouer toute la transaction.
    assert_eq!(
        (plan.ignored.len(), plan.ignored[0].id, plan.ignored[0].reason),
        (1, Some(invalid.id), Reason::Invalid)
    );
    a.commit(&plan);
    assert!(!a.items.contains_key(&invalid.id));
    let item = &a.items[&id];
    assert_eq!((item.vault, &*item.folder, &item.tags[..]), (work, "Comptes", &["argent".to_owned()][..]));
    let Payload::Login(kept) = &item.payload else { panic!("un identifiant") };
    assert_eq!(kept.password_changed_at, Some(at(40)));
    let kept = Login { password_changed_at: None, ..kept.clone() };
    assert_eq!(Payload::Login(kept), login("neuf", &["c.fr", "b.fr"], Some("otpauth://x")));
}
