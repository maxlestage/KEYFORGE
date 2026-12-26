//! Plusieurs sessions sur disque qui échangent par un trousseau simulé.

use super::documents::add;
use crate::developer::NewSecret;
use crate::session::Source;
use crate::testing::disk::{Fault, FaultyDisk};
use crate::testing::*;
use crate::{
    Autofill, BackupRequest, BackupScope, Cost, Deposit, Environment, ErrorCode, ImportOptions, KeyCost,
    PasskeyFlags, PasskeyRequest, PlaintextFormat, Policy, Preference, SaveRequest, Session, SessionKeys,
    SyncElement, SyncKey, SyncReason, SyncReport, V1Sources, VaultDetails,
};
use keyforge_crypto::SymmetricKey;
use keyforge_domain::*;
use keyforge_recovery::Strategy as RestoreStrategy;
use keyforge_storage::Store;
use keyforge_sync::{SyncState, item_travels};
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::{HISTORY_MAX, ItemFilter, MasterKeys, TRASH_DAYS, VaultEngine};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

const PHRASE: &str = "correct cheval pile agrafe";
const DAY: u64 = Millis::DAY;

/// Un compte : sa clé, ce que contient son trousseau iCloud, et l'ancien coffre de KeyForge 1.
pub(super) struct Account {
    pub(super) key: SyncKey,
    pub(super) cloud: BTreeMap<String, Vec<u8>>,
    pub(super) v1: V1Sources,
}

impl Account {
    pub(super) fn new() -> Self {
        Account { key: SyncKey::generate().unwrap(), cloud: BTreeMap::new(), v1: V1Sources::default() }
    }

    pub(super) fn elements(&self) -> Vec<SyncElement> {
        let elements = self.cloud.iter();
        elements.map(|(name, value)| SyncElement { name: name.clone(), value: value.clone() }).collect()
    }

    /// La fusion, sans rien écrire dans le trousseau.
    pub(super) fn merge(&self, t: &mut TestSession, now: Millis) -> SyncReport {
        t.session.sync(&self.key, &self.elements(), &self.v1, now).unwrap()
    }

    pub(super) fn publish(&mut self, report: &SyncReport) {
        self.cloud.extend(report.publish.iter().map(|e| (e.name.clone(), e.value.clone())));
        report.unpublish.iter().for_each(|name| drop(self.cloud.remove(name).unwrap()));
    }

    pub(super) fn sync(&mut self, t: &mut TestSession, now: Millis) -> SyncReport {
        let report = self.merge(t, now);
        self.publish(&report);
        report
    }

    /// Synchronise tout le monde jusqu'à ce que plus rien ne bouge, et compare.
    pub(super) fn settle(&mut self, devices: &mut [&mut TestSession], now: Millis) {
        for _ in 0..6 {
            let mut quiet = true;
            for t in devices.iter_mut() {
                let report = self.sync(t, now);
                quiet &= report.received + report.deleted + report.sent == 0;
            }
            if quiet {
                let first = shared(devices[0]);
                for t in devices {
                    assert_eq!(shared(t), first);
                    t.session.verify().unwrap();
                    t.assert_consistent();
                }
                return;
            }
        }
        panic!("les appareils ne convergent pas");
    }
}

/// Les entrées et les projets que tous les appareils ont en commun, et les coffres qui en
/// contiennent.
fn shared(t: &TestSession) -> (Vec<Vault>, Vec<Item>, Vec<Project>) {
    let engine = t.session.engine().unwrap();
    let items: Vec<Item> = engine.all::<Item>().unwrap().into_iter().filter(item_travels).collect();
    let mut vaults = engine.all::<Vault>().unwrap();
    vaults.retain(|vault| items.iter().any(|item| item.vault == vault.id));
    (vaults, items, engine.all().unwrap())
}

impl TestSession {
    fn has(&self, id: Id) -> bool {
        self.session.engine().unwrap().item(id).is_some()
    }

    fn vaults(&self) -> usize {
        self.session.vaults().unwrap().len()
    }

    /// Ce qui voyage et se trouve ici.
    pub(super) fn present(&self) -> BTreeSet<Id> {
        let engine = self.session.engine().unwrap();
        let items = engine.items(&ItemFilter::everything()).into_iter().filter(|item| item_travels(item));
        let mut present: BTreeSet<Id> = items.map(|item| item.id).collect();
        present.extend(engine.vaults().iter().map(|vault| vault.id));
        present.extend(engine.ids::<Project>());
        present
    }

    /// Rien de présent n'est tenu pour supprimé, sauf un coffre gardé parce qu'il sert encore.
    pub(super) fn assert_consistent(&self) {
        let (engine, state) = (self.session.engine().unwrap(), self.session.sync_state());
        for id in self.present() {
            assert!(state.deleted_at(id).is_none() || engine.vault(id).is_some());
        }
    }

    /// Fait `action`, puis vérifie que tout ce qui a disparu a laissé une trace.
    pub(super) fn traced<T>(
        &mut self,
        name: &str,
        action: impl FnOnce(&mut TestSession) -> T,
    ) -> BTreeSet<Id> {
        let before = self.present();
        action(self);
        let after = self.present();
        let state = self.session.sync_state();
        let gone: BTreeSet<Id> = before.difference(&after).copied().collect();
        for id in &gone {
            assert!(state.deleted_at(*id).is_some(), "{name} : une suppression a échappé à l'état");
        }
        gone
    }
}

fn pair() -> (Account, TestSession, TestSession) {
    (Account::new(), session(), session())
}

pub(super) fn details(name: &str) -> VaultDetails {
    VaultDetails { name: name.into(), ..VaultDetails::default() }
}

pub(super) fn back_up(t: &mut TestSession) -> PathBuf {
    let path = t.dir.path().join("copie.keyforge");
    let request =
        BackupRequest { scope: BackupScope::Archive, cost: Cost::Minimum, without_damaged_files: false };
    t.session.create_backup(&path, PHRASE, &request, NOW).unwrap();
    path
}

pub(super) fn restore(t: &mut TestSession, path: &std::path::Path, strategy: RestoreStrategy, now: Millis) {
    let backup = t.session.open_backup(path, PHRASE, KeyCost::LIMIT, now).unwrap();
    assert!(t.session.restore_backup(&backup, strategy, now).unwrap().verified);
}

fn events(t: &TestSession, kind: EventKind) -> usize {
    t.session.journal().iter().filter(|event| event.kind == kind).count()
}

#[test]
fn deux_appareils() {
    let (mut account, mut phone, mut pad) = pair();
    let bank = phone.save(login(phone.home(), "Banque", "ada", "un", "banque.fr"));
    let home = phone.home();
    let contract = add(&mut phone, home, "contrat.pdf", b"contenu");
    let work = phone.vault("Travail");
    let site = phone.save(login(work, "Site", "ada", "s", "site.fr"));
    let project = phone.session.create_project("App", "", NOW).unwrap();

    // Le premier publie tout, sauf le document. Le second reçoit : son coffre vide ne reste pas.
    let sent = account.sync(&mut phone, later(1));
    assert_eq!((sent.received, sent.deleted, sent.sent), (0, 0, 5));
    assert!(sent.autofill && !sent.settings && sent.ignored.is_empty());
    let received = account.sync(&mut pad, later(2));
    assert_eq!((received.received, received.deleted, received.sent), (5, 1, 0));
    assert!(received.autofill);
    assert_eq!(shared(&pad), shared(&phone));
    assert!(!pad.has(contract) && pad.vaults() == 2);
    assert_eq!(pad.session.projects().unwrap()[0].id, project);
    // Un seul événement pour tout, et rien au journal de celui qui n'a fait que publier.
    assert_eq!((events(&pad, EventKind::Synced), events(&phone, EventKind::Synced)), (1, 0));
    assert_eq!(pad.session.journal().last().unwrap().count, Some(6));

    // Refaite, elle ne change rien : pas même la génération.
    for t in [&mut phone, &mut pad] {
        let generation = t.session.generation();
        let again = account.sync(t, later(3));
        assert_eq!(again, SyncReport::default());
        assert_eq!(t.session.generation(), generation);
    }

    // Modifiée des deux côtés : la plus récente reste, l'autre est dans l'historique.
    phone.save_at(with_password(phone.session.item(bank).unwrap(), "téléphone"), later(100));
    pad.save_at(with_password(pad.session.item(bank).unwrap(), "tablette"), later(200));
    pad.save_at(with_password(pad.session.item(site).unwrap(), "s2"), later(200));
    account.settle(&mut [&mut phone, &mut pad], later(300));
    for t in [&phone, &pad] {
        assert_eq!(password(&t.session.item(bank).unwrap()), "tablette");
        let past = t.session.revisions(bank).unwrap();
        let past: Vec<_> = past.iter().map(|r| t.session.revision(r.id).unwrap()).collect();
        let past: Vec<_> = past.iter().map(password).collect();
        assert!(past.contains(&"téléphone"), "{past:?}");
    }
    assert_eq!(phone.session.revisions(bank).unwrap().len(), 2);

    // La corbeille voyage comme un changement, l'effacement aussi.
    pad.session.trash(&[bank], later(400)).unwrap();
    account.settle(&mut [&mut pad, &mut phone], later(500));
    assert_eq!(phone.session.item(bank).unwrap().trashed_at, Some(later(400)));
    phone.session.restore(&[bank], later(600)).unwrap();
    pad.session.purge(&[site], later(600)).unwrap();
    pad.session.delete_project(project, later(600)).unwrap();
    account.settle(&mut [&mut pad, &mut phone], later(700));
    assert!(pad.session.item(bank).unwrap().trashed_at.is_none() && !phone.has(site));
    assert!(phone.session.projects().unwrap().is_empty());
    // Tout survit à la fermeture, état compris.
    let (mut phone, mut pad) = (phone.reopen(later(800)), pad.reopen(later(800)));
    for t in [&mut phone, &mut pad] {
        assert_eq!(account.sync(t, later(900)), SyncReport::default());
    }
    assert!(phone.has(contract));
}

/// Un dossier renommé partout ne rend pas « plus récentes » des entrées que personne n'a ouvertes : un mot
/// de passe changé sur un appareil hors ligne l'emporte encore.
#[test]
fn un_dossier_renomme_n_ecrase_pas_un_changement() {
    let (mut account, mut phone, mut pad) = pair();
    let home = phone.home();
    let [bank, forum] = ["Banque", "Forum"].map(|title| {
        let mut item = login(home, title, "ada", "ancien", "");
        (item.folder, item.tags) = ("Perso".into(), vec!["à trier".into()]);
        phone.save(item)
    });
    account.settle(&mut [&mut phone, &mut pad], later(1));

    pad.save_at(with_password(pad.session.item(bank).unwrap(), "nouveau"), later(100));
    pad.session.trash(&[forum], later(100)).unwrap();
    phone.session.rename_folder("Perso", "Maison", later(200)).unwrap();
    phone.session.delete_tag("à trier", later(210)).unwrap();
    account.sync(&mut phone, later(300));
    account.settle(&mut [&mut pad, &mut phone], later(400));
    for t in [&phone, &pad] {
        assert_eq!(password(&t.session.item(bank).unwrap()), "nouveau");
        assert!(t.session.item(forum).unwrap().trashed_at.is_some());
    }

    // Sans autre changement, le nom voyage.
    phone.session.rename_folder("Perso", "Maison", later(500)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(600));
    for t in [&phone, &pad] {
        assert_eq!([bank, forum].map(|id| t.session.item(id).unwrap().folder), ["Maison", "Maison"]);
    }
}

#[test]
fn coffres() {
    let (mut account, mut phone, mut pad) = pair();
    let first = phone.save(login(phone.home(), "A", "a", "1", "a.fr"));
    let second = pad.save(login(pad.home(), "B", "b", "2", "b.fr"));
    // Les deux « Personnel » se rejoignent, le plus ancien garde son identité.
    account.settle(&mut [&mut phone, &mut pad], later(10));
    assert_eq!((phone.vaults(), pad.vaults()), (1, 1));
    assert!([&phone, &pad].iter().all(|t| t.has(first) && t.has(second)));
    let work = phone.session.create_vault(&details("Travail"), later(20)).unwrap();
    let inside = phone.save_at(login(work, "C", "c", "3", "c.fr"), later(20));
    let document = add(&mut phone, work, "plan.pdf", b"plan");
    account.settle(&mut [&mut phone, &mut pad], later(30));
    // Supprimé ici, pendant que l'autre y ajoute une entrée : le coffre et elle restent.
    let late = pad.save_at(login(work, "D", "d", "4", "d.fr"), later(40));
    phone.session.delete_vault(work, later(40)).unwrap();
    assert!(!phone.has(document));
    account.settle(&mut [&mut phone, &mut pad], later(50));
    for t in [&phone, &pad] {
        assert!(!t.has(inside) && t.has(late) && t.vaults() == 2);
    }
    // Vide, il part.
    pad.session.purge(&[late], later(60)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(70));
    assert_eq!((phone.vaults(), pad.vaults()), (1, 1));
    // Un document retient son coffre, ici seulement.
    let work = phone.session.create_vault(&details("Perso"), later(80)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(80));
    let kept = add(&mut phone, work, "bail.pdf", b"bail");
    pad.session.delete_vault(work, later(90)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(100));
    assert!(phone.has(kept) && phone.vaults() == 2 && pad.vaults() == 1);
}

/// Chaque façon d'effacer laisse sa trace, synchronisation active ou non.
#[test]
fn aucune_suppression_n_echappe() {
    for active in [false, true] {
        let mut t = session();
        let mut account = Account::new();
        let home = t.home();
        let fill = |t: &mut TestSession| -> Vec<Id> {
            (0..6).map(|n| t.save(login(home, &format!("e{n}"), "u", "p", "site.fr"))).collect()
        };
        let mut sync = |t: &mut TestSession| {
            if active {
                account.sync(t, later(5));
            }
        };
        let ids = fill(&mut t);
        sync(&mut t);
        let path = back_up(&mut t);

        assert_eq!(t.traced("purge", |t| t.session.purge(&ids[..1], later(10)).unwrap()).len(), 1);
        let gone = t.traced("purge en lot", |t| t.session.purge(&ids[1..3], later(11)).unwrap());
        assert_eq!(gone.len(), 2);
        t.session.trash(&ids[3..5], later(12)).unwrap();
        let gone = t.traced("corbeille vidée", |t| t.session.empty_trash(Some(home), later(13)).unwrap());
        assert_eq!(gone.len(), 2);

        let work = t.vault("Travail");
        let inside = t.save(login(work, "dedans", "u", "p", ""));
        let trashed = t.save(note(work, "jetée", "x"));
        t.session.trash(&[trashed], NOW).unwrap();
        sync(&mut t);
        let gone = t.traced("coffre", |t| t.session.delete_vault(work, later(14)).unwrap());
        assert_eq!(gone, BTreeSet::from([work, inside, trashed]));

        let project = t.session.create_project("App", "", NOW).unwrap();
        sync(&mut t);
        let gone = t.traced("projet", |t| t.session.delete_project(project, later(15)).unwrap());
        assert_eq!(gone, BTreeSet::from([project]));

        // Remplacer efface ce que la sauvegarde ne contient pas, et ramène le reste.
        let (extra, vault) = (t.save(note(home, "en trop", "x")), t.vault("En trop"));
        let project = t.session.create_project("En trop", "", NOW).unwrap();
        sync(&mut t);
        let gone = t.traced("remplacer", |t| restore(t, &path, RestoreStrategy::Replace, later(16)));
        assert_eq!(gone, BTreeSet::from([extra, vault, project]));
        assert!(ids.iter().all(|id| t.has(*id)));

        // La corbeille échue, purgée à l'ouverture.
        let old = t.save(note(home, "échue", "x"));
        t.session.trash(&[old], NOW).unwrap();
        sync(&mut t);
        let before = t.present();
        let t = t.reopen(Millis(NOW.0 + TRASH_DAYS * DAY));
        assert!(before.contains(&old) && !t.has(old));
        assert!(t.session.sync_state().deleted_at(old).is_some());

        // Rien de tout cela ne va dans les sauvegardes.
        let mut other = session();
        restore(&mut other, &path, RestoreStrategy::Merge, NOW);
        assert_eq!(other.session.sync_state().deleted_at(old), None);
        assert!(!other.session.is_syncing().unwrap());
    }
}

/// Effacer un lot ne touche, dans l'état, qu'à ce qui est effacé, même si seuls quelques morceaux sont
/// relus.
#[test]
fn un_lot_efface_garde_le_reste_de_l_etat() {
    let (mut account, mut t, _) = pair();
    let home = t.home();
    let ids: Vec<Id> = (0..100).map(|n| t.save(login(home, &format!("e{n}"), "u", "p", ""))).collect();
    account.sync(&mut t, later(1));
    let mut expected = t.session.sync_state();
    for id in &ids[..20] {
        expected.delete_item(&t.session.item(*id).unwrap(), later(2));
    }
    t.session.purge(&ids[..20], later(2)).unwrap();
    assert_eq!(t.session.sync_state(), expected);
    let stored = t.session.engine().unwrap().ids::<SyncPart>().len();
    assert_eq!(stored, expected.to_parts().unwrap().len());
    assert_eq!(account.sync(&mut t, later(3)).sent, 20);
}

/// Une trace qui a fait son temps quitte l'état, et le trousseau.
#[test]
fn traces_oubliees() {
    let (mut account, mut t, _) = pair();
    let id = t.save(login(t.home(), "A", "a", "1", "a.fr"));
    account.sync(&mut t, later(1));
    t.session.purge(&[id], later(2)).unwrap();
    for month in 0..12 {
        account.sync(&mut t, later(3 + month * 30 * DAY));
        assert!(t.session.sync_state().deleted_at(id).is_some());
    }
    assert_eq!(account.cloud.len(), 2);
    for month in 12..15 {
        account.sync(&mut t, later(3 + month * 30 * DAY));
    }
    assert_eq!((account.cloud.len(), t.session.sync_state().deleted_at(id)), (1, None));
    let stored = t.session.engine().unwrap().ids::<SyncPart>().len();
    assert_eq!(stored, t.session.sync_state().to_parts().unwrap().len());
}

/// La trace d'une corbeille échue ne vaut que pour ce qu'elle a effacé.
#[test]
fn corbeille_echue_contre_restauration() {
    let (mut account, mut phone, mut pad) = pair();
    let id = phone.save(login(phone.home(), "Banque", "ada", "un", "banque.fr"));
    phone.session.trash(&[id], later(0)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(1));
    pad.session.restore(&[id], later(29 * DAY)).unwrap();
    // Ouvert entre-temps : après une si longue absence, la corbeille aurait attendu.
    let mut phone = phone.reopen(later(15 * DAY)).reopen(later(31 * DAY));
    assert!(!phone.has(id));
    account.settle(&mut [&mut phone, &mut pad], later(32 * DAY));
    assert!(phone.has(id) && pad.session.item(id).unwrap().trashed_at.is_none());
}

#[test]
fn reglages_partages() {
    let (mut account, mut phone, mut pad) = pair();
    let strict = Policy { clipboard_clear: 120, inactivity_lock: 15, ..Policy::default() };
    phone.session.set_policy(&strict, NOW).unwrap();
    let lines = phone.session.journal().len();
    phone.session.set_preference(Preference::GeneratorMode, Some("gibberish"), NOW).unwrap();
    phone.session.set_preference(Preference::PinOptions, Some("{\"length\":0.1}"), NOW).unwrap();
    assert_eq!(phone.session.journal().len(), lines, "une préférence ne remplit pas le journal");
    let long = "x".repeat(9_000);
    assert_eq!(
        code(phone.session.set_preference(Preference::Haptics, Some(&long), NOW)),
        ErrorCode::TooLarge
    );
    account.sync(&mut phone, later(1));
    let received = account.sync(&mut pad, later(2));
    assert!(received.settings);
    // Du délai du presse-papiers, oui ; du verrouillage, non.
    let policy = pad.session.policy().unwrap();
    assert_eq!(policy, Policy { clipboard_clear: 120, ..Policy::default() });
    assert_eq!(pad.session.preference(Preference::PinOptions).unwrap().unwrap(), "{\"length\":0.1}");
    // Le dernier changement l'emporte, retour au délai par défaut compris.
    pad.session.set_policy(&Policy { auth_to_copy: true, ..Policy::default() }, later(3)).unwrap();
    pad.session.set_preference(Preference::GeneratorMode, None, later(3)).unwrap();
    account.settle(&mut [&mut pad, &mut phone], later(4));
    let policy = phone.session.policy().unwrap();
    assert_eq!(policy, Policy { clipboard_clear: Policy::default().clipboard_clear, ..strict });
    assert_eq!(phone.session.preference(Preference::GeneratorMode).unwrap(), None);
    // La mémoire de chaque appareil ne part pas : le nom d'un réglage local ne voyage jamais.
    for name in crate::preferences::SHARED {
        assert!(!name.contains("biometric") && !name.contains("appearance") && !name.contains("onboarding"));
    }
}

/// L'app tuée entre la base et le trousseau, ou le trousseau écrit à moitié.
#[test]
fn coupure_avant_le_trousseau() {
    let (mut account, mut phone, mut pad) = pair();
    let ids: Vec<Id> =
        (0..4).map(|n| phone.save(login(phone.home(), &format!("e{n}"), "u", "p", ""))).collect();
    let mut cut = account.merge(&mut phone, later(1));
    assert_eq!(cut.sent, 5);
    cut.publish.truncate(3);
    account.publish(&cut);
    // Le second ne voit encore qu'une partie.
    let partial = account.sync(&mut pad, later(2));
    assert!(partial.ignored.is_empty());
    assert_eq!(partial.received, 3);
    let mut phone = phone.reopen(later(3));
    let resumed = account.sync(&mut phone, later(3));
    assert_eq!((resumed.received, resumed.sent), (0, 2));
    account.settle(&mut [&mut pad, &mut phone], later(4));
    assert!(ids.iter().all(|id| pad.has(*id)));
    // Une suppression dont l'élément n'est jamais parti repart aussi.
    phone.session.purge(&ids[..1], later(5)).unwrap();
    account.merge(&mut phone, later(6));
    let mut phone = phone.reopen(later(7));
    account.settle(&mut [&mut phone, &mut pad], later(8));
    assert!(!pad.has(ids[0]));
    // Livrée dans le désordre, une entrée attend son coffre, et on le dit.
    let mut late = session();
    let elements = account.elements();
    let vault = account.key.element_name(pad.home()).unwrap();
    let some: Vec<_> = elements.iter().filter(|element| element.name != vault).cloned().collect();
    let report = late.session.sync(&account.key, &some, &V1Sources::default(), later(9)).unwrap();
    assert!(!report.ignored.is_empty());
    assert!(report.ignored.iter().all(|ignored| ignored.reason == SyncReason::VaultMissing));
    account.settle(&mut [&mut late, &mut phone, &mut pad], later(10));
}

/// Une coupure du disque pendant la transaction : tout y est, ou rien. À la première fusion, puis à
/// une autre qui efface, remplace et déplace.
#[test]
fn coupure_a_chaque_etape() {
    let (mut account, mut phone, _) = pair();
    let ids: Vec<Id> =
        (0..4).map(|n| phone.save(login(phone.home(), &format!("e{n}"), "u", "p", ""))).collect();
    let project = phone.session.create_project("App", "", NOW).unwrap();
    account.sync(&mut phone, later(1));

    let keys = SessionKeys::generate();
    let masters = MasterKeys { vault: keys.vault.clone(), identity: keys.identity.clone() };
    let empty = FaultyDisk::new(Vec::new());
    VaultEngine::create(Store::with_backend(empty.clone()).unwrap(), &masters, NOW).unwrap().close().unwrap();
    let bytes = at_every_step(&account, &keys, empty.current(), later(2));

    phone.session.purge(&ids[..1], later(10)).unwrap();
    phone.save_at(with_password(phone.session.item(ids[1]).unwrap(), "neuf"), later(10));
    let work = phone.session.create_vault(&details("Travail"), later(10)).unwrap();
    phone.session.move_items(&ids[2..3], work, later(10)).unwrap();
    phone.session.delete_project(project, later(10)).unwrap();
    account.sync(&mut phone, later(11));
    at_every_step(&account, &keys, bytes, later(12));
}

/// Fusionne sur `bytes` en coupant le disque à chaque étape possible ; rend la base d'après.
fn at_every_step(account: &Account, keys: &SessionKeys, bytes: Vec<u8>, now: Millis) -> Vec<u8> {
    let contents = |session: &Session| {
        let engine = session.engine().unwrap();
        let records = (engine.all::<Vault>().unwrap(), engine.all::<Item>().unwrap());
        let others = (engine.all::<Revision>().unwrap(), engine.all::<Project>().unwrap());
        let known = records.1.iter().map(|item| session.sync_state().agreed_at(item.id));
        (known.collect::<Vec<_>>(), records, others)
    };
    let elements = account.elements();
    let (mut before, mut seen) = (None, Vec::new());
    for step in 0..5_000 {
        let dir = tempfile::tempdir().unwrap();
        let disk = FaultyDisk::new(bytes.clone());
        let open = || Session::open_source(dir.path(), Source::Disk(disk.clone()), keys, None, NOW).unwrap();
        let mut session = open();
        before.get_or_insert_with(|| contents(&session));
        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        let done = session.sync(&account.key, &elements, &account.v1, now).is_ok();
        let faulty = disk.heal() > step;
        drop(session);
        let mut session = open();
        let state = contents(&session);
        assert!(!done || Some(&state) != before.as_ref(), "annoncée faite, et perdue");
        seen.push(state);
        // Reprise, elle finit le travail.
        let again = session.sync(&account.key, &elements, &account.v1, now).unwrap();
        assert!(again.publish.is_empty());
        let after = contents(&session);
        session.close(now).unwrap();
        if !faulty {
            let undone = seen.iter().filter(|state| Some(*state) == before.as_ref()).count();
            assert!(undone > 4 && undone < seen.len());
            assert!(
                seen.iter().all(|state| Some(state) == before.as_ref() || *state == after),
                "à moitié faite"
            );
            return disk.current();
        }
    }
    panic!("jamais entière");
}

/// Un appareil neuf restaure sa sauvegarde avant ou après sa première synchronisation : dans les deux
/// cas, ce que l'utilisateur a voulu ramener est là, et ce qui est plus récent dans le compte reste.
#[test]
fn sauvegarde_restauree() {
    let (mut account, mut phone, mut pad) = pair();
    let lost = phone.save(login(phone.home(), "Effacée par erreur", "ada", "un", "a.fr"));
    let edited = phone.save(login(phone.home(), "Modifiée", "ada", "ancien", "b.fr"));
    let emptied = phone.vault("Vidé");
    let project = phone.session.create_project("App", "", NOW).unwrap();
    let path = back_up(&mut phone);
    account.settle(&mut [&mut phone, &mut pad], later(1));
    phone.session.purge(&[lost], later(100)).unwrap();
    phone.session.delete_vault(emptied, later(100)).unwrap();
    phone.session.delete_project(project, later(100)).unwrap();
    phone.save_at(with_password(phone.session.item(edited).unwrap(), "récent"), later(100));
    account.sync(&mut phone, later(101));

    let check = |t: &TestSession| {
        assert!(t.has(lost), "restaurée volontairement");
        assert_eq!(password(&t.session.item(edited).unwrap()), "récent");
        assert!(t.session.engine().unwrap().vault(emptied).is_some());
        assert_eq!(t.session.projects().unwrap().len(), 1);
    };
    // Ce qui est fait trop tôt, `check_ready_to_restore` le refuse ; mais rien n'en souffrirait.
    let mut early = session();
    assert_eq!(code(early.session.check_ready_to_restore(Some(&account.key))), ErrorCode::Refused);
    assert!(early.session.check_ready_to_restore(None).is_ok());
    restore(&mut early, &path, RestoreStrategy::Merge, later(200));
    account.merge(&mut early, later(201));
    check(&early);
    // Dans l'ordre.
    let mut ready = session();
    account.sync(&mut ready, later(150));
    assert!(ready.session.check_ready_to_restore(Some(&account.key)).is_ok() && !ready.has(lost));
    restore(&mut ready, &path, RestoreStrategy::Merge, later(200));
    check(&ready);
    // Un appareil du compte qui n'avait pas encore appris la suppression.
    restore(&mut pad, &path, RestoreStrategy::Merge, later(200));
    account.settle(&mut [&mut pad, &mut early, &mut ready, &mut phone], later(300));
    [&pad, &early, &ready, &phone].into_iter().for_each(check);
    // Effacée de nouveau, elle l'est vraiment.
    ready.session.purge(&[lost], later(400)).unwrap();
    account.settle(&mut [&mut early, &mut ready, &mut pad, &mut phone], later(500));
    assert!([&pad, &early, &ready, &phone].iter().all(|t| !t.has(lost)));
    // Remplacer, une fois synchronisé, remplace partout.
    let extra = phone.save_at(note(phone.home(), "en trop", "x"), later(600));
    account.settle(&mut [&mut phone, &mut pad], later(601));
    restore(&mut pad, &path, RestoreStrategy::Replace, later(700));
    account.settle(&mut [&mut pad, &mut phone, &mut early, &mut ready], later(800));
    assert!(!phone.has(extra) && phone.has(lost));
    assert_eq!(password(&phone.session.item(edited).unwrap()), "ancien");
}

/// Relire un export de KeyForge ramène ses entrées, même effacées depuis sur un autre appareil.
#[test]
fn import_contre_vieille_trace() {
    let (mut account, mut phone, mut pad) = pair();
    let id = phone.save(login(phone.home(), "A", "a", "1", "a.fr"));
    let everything = ItemFilter::everything();
    let export = phone.session.export_plaintext(PlaintextFormat::Json, &everything, NOW).unwrap();
    phone.session.purge(&[id], later(100)).unwrap();
    account.sync(&mut phone, later(101));
    let home = pad.home();
    let pending = pad.session.read_import(&export.path, &ImportOptions::default(), later(200)).unwrap();
    assert_eq!(pad.session.import(&pending, home, false, later(200)).unwrap().created, [id]);
    account.settle(&mut [&mut pad, &mut phone], later(300));
    assert!(phone.has(id));
    // De même si elle est encore là, donc écartée comme doublon : la suppression n'est pas arrivée.
    phone.session.purge(&[id], later(400)).unwrap();
    let (home, options) = (pad.home(), ImportOptions::default());
    let pending = pad.session.read_import(&export.path, &options, later(500)).unwrap();
    let again = pad.session.import(&pending, home, false, later(500)).unwrap();
    assert_eq!((again.created.len(), again.duplicates), (0, 1));
    account.settle(&mut [&mut phone, &mut pad], later(600));
    assert!(phone.has(id));
}

#[test]
fn couper_puis_revenir() {
    let (mut account, mut phone, mut pad) = pair();
    let id = phone.save(login(phone.home(), "A", "a", "1", "a.fr"));
    let gone = phone.save(login(phone.home(), "B", "b", "1", "b.fr"));
    account.settle(&mut [&mut phone, &mut pad], later(1));
    // L'app efface les éléments et la clé ; chacun garde tout son coffre.
    account.cloud.clear();
    for t in [&mut phone, &mut pad] {
        let generation = t.session.generation();
        t.session.leave_sync(later(2)).unwrap();
        assert!(!t.session.is_syncing().unwrap() && t.session.generation() > generation);
        t.session.leave_sync(later(3)).unwrap();
        assert_eq!(t.session.generation(), generation + 1);
        assert!(t.has(id));
    }
    phone.session.purge(&[gone], later(10)).unwrap();
    account.key = SyncKey::generate().unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(20));
    assert!(!pad.has(gone) && pad.has(id));
}

// --- KeyForge 1 ---------------------------------------------------------------------------------

pub(super) fn uuid(n: u8) -> Id {
    Id::from_bytes([n; 16])
}

fn date(milliseconds: i64) -> f64 {
    (NOW.0 as i64 + milliseconds) as f64 / 1000.0 - 978_307_200.0
}

pub(super) fn entry(n: u8, password: &str, updated: i64) -> Value {
    json!({
        "id": uuid(n).to_string(), "title": format!("Entrée {n}"), "username": "ada",
        "website": format!("site{n}.fr"), "password": password, "notes": "", "isFavorite": false,
        "createdAt": date(-1_000_000), "updatedAt": date(updated),
    })
}

pub(super) fn old_vault(items: &[Value], deleted: &[(u8, i64)]) -> Option<SecretBytes> {
    let deleted: BTreeMap<String, f64> =
        deleted.iter().map(|(n, at)| (uuid(*n).to_string(), date(*at))).collect();
    let vault = json!({ "format": "keyforge-vault", "version": 2, "items": items, "deleted": deleted });
    Some(SecretBytes::new(vault.to_string().into_bytes()))
}

/// Deux appareils qui synchronisaient avec KeyForge 1, mis à jour hors ligne chacun de leur côté avec
/// des changements pas encore échangés, et un troisième resté sous l'ancienne version.
#[test]
fn mise_a_jour_depuis_keyforge_1() {
    let common = SymmetricKey::random();
    let cloud = [entry(1, "un", -900), entry(2, "deux", -900), entry(3, "trois", -900), entry(4, "4", -900)];
    let sources = |local, cloud_items: &[Value], cloud_deleted: &[(u8, i64)]| V1Sources {
        vault: local,
        key: Some(common.clone()),
        cloud_vault: old_vault(cloud_items, cloud_deleted),
        cloud_key: Some(common.clone()),
        ..V1Sources::default()
    };
    // Le téléphone avait changé la 1 et ajouté la 5 ; la tablette, supprimé la 2 et changé la 1.
    let phone_v1 = [entry(1, "téléphone", -500), cloud[1].clone(), cloud[2].clone(), cloud[3].clone()];
    let phone_v1 = [&phone_v1[..], &[entry(5, "cinq", -400)]].concat();
    let pad_v1 = [entry(1, "tablette", -300), cloud[2].clone(), cloud[3].clone()];
    let (mut phone, mut pad) = (session(), session());
    let from_phone = sources(old_vault(&phone_v1, &[]), &cloud, &[]);
    let from_pad = sources(old_vault(&pad_v1, &[(2, -200)]), &cloud, &[]);
    assert!(phone.session.migrate_v1(&from_phone, NOW).unwrap().verified);
    assert!(pad.session.migrate_v1(&from_pad, NOW).unwrap().verified);
    assert!(phone.has(uuid(2)) && !pad.has(uuid(2)));

    // Chacun dérive la même clé, sans l'autre.
    let mut account = Account::new();
    let propose = |elements: &[SyncElement]| SyncKey::propose(Some(&common), elements).unwrap();
    account.key = propose(&[]).unwrap();
    account.v1 = sources(None, &cloud, &[]);
    // La tablette passe seule d'abord : l'ancien coffre contient encore la 2, elle n'en revient pas.
    account.sync(&mut pad, later(10));
    assert!(!pad.has(uuid(2)));
    assert_eq!(propose(&account.elements()), Some(account.key.clone()));
    account.settle(&mut [&mut phone, &mut pad], later(20));
    for t in [&phone, &pad] {
        assert_eq!(t.vaults(), 1);
        assert_eq!(password(&t.session.item(uuid(1)).unwrap()), "tablette");
        assert!(t.has(uuid(5)));
        // Supprimée dans KeyForge 1 : à la corbeille partout, jamais effacée directement.
        assert_eq!(t.session.item(uuid(2)).unwrap().trashed_at, Some(later(20)));
    }
    let past = phone.session.revisions(uuid(1)).unwrap();
    let past: Vec<_> = past.iter().map(|r| phone.session.revision(r.id).unwrap()).collect();
    assert!(past.iter().any(|item| password(item) == "téléphone"), "rien n'est perdu");

    // Dans KeyForge 2, la 3 est effacée pour de bon et la 2 ressortie de la corbeille.
    phone.session.purge(&[uuid(3)], later(100)).unwrap();
    phone.session.restore(&[uuid(2)], later(100)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(110));
    // Une reprise rejouée, avant ou après la fusion, sur l'un ou l'autre, ne contredit rien.
    for t in [&mut phone, &mut pad] {
        for source in [&from_phone, &from_pad] {
            let report = t.session.migrate_v1(source, later(120)).unwrap();
            assert_eq!((report.created, report.updated, report.trashed), (0, 0, 0));
            assert!(report.verified && !t.has(uuid(3)));
        }
    }
    account.settle(&mut [&mut pad, &mut phone], later(130));
    assert!(phone.session.item(uuid(2)).unwrap().trashed_at.is_none());

    // L'appareil resté sous KeyForge 1 modifie la 4, ajoute la 6, supprime la 5. L'ancien élément
    // est relu tant qu'il existe, jamais réécrit.
    let mut tagged = pad.session.item(uuid(4)).unwrap();
    tagged.tags = vec!["banque".into()];
    pad.save_at(tagged, later(200));
    account.sync(&mut pad, later(200));
    let newer = [entry(3, "trois", -900), entry(4, "4 bis", 300), entry(6, "six", 300)];
    account.v1 = sources(None, &newer, &[(5, 300)]);
    account.sync(&mut phone, later(400));
    account.settle(&mut [&mut phone, &mut pad], later(410));
    for t in [&phone, &pad] {
        let changed = t.session.item(uuid(4)).unwrap();
        assert_eq!((password(&changed), &changed.tags[..]), ("4 bis", &["banque".to_owned()][..]));
        assert!(t.has(uuid(6)) && !t.has(uuid(3)));
        assert_eq!(t.session.item(uuid(5)).unwrap().trashed_at, Some(later(400)));
    }
    let generations = [phone.session.generation(), pad.session.generation()];
    account.settle(&mut [&mut phone, &mut pad], later(500));
    assert_eq!([phone.session.generation(), pad.session.generation()], generations);

    // Un appareil mis à jour bien plus tard : la reprise recrée ce que le compte a effacé, la
    // fusion qui suit l'efface ; rejouée ensuite, la reprise s'en souvient.
    let mut late = session();
    let from_late = sources(old_vault(&cloud, &[]), &newer, &[(5, 300)]);
    late.session.migrate_v1(&from_late, later(600)).unwrap();
    assert!(late.has(uuid(3)));
    account.settle(&mut [&mut late, &mut phone, &mut pad], later(610));
    assert!(!late.has(uuid(3)) && phone.session.item(uuid(2)).unwrap().trashed_at.is_none());
    // Et si la fusion est passée la première.
    let mut last = session();
    account.sync(&mut last, later(700));
    let report = last.session.migrate_v1(&from_late, later(710)).unwrap();
    assert_eq!((report.created, report.trashed, last.has(uuid(3))), (0, 0, false));
    assert!(report.verified);
    account.settle(&mut [&mut last, &mut phone, &mut pad, &mut late], later(720));
}

/// La reprise et la fusion partagent la même mémoire, quel que soit l'ordre.
#[test]
fn reprise_et_fusion_ne_se_contredisent_pas() {
    let sources = |items: &[Value], deleted: &[(u8, i64)]| V1Sources {
        cloud_vault: old_vault(items, deleted),
        ..V1Sources::default()
    };
    let first = [entry(1, "un", -900), entry(2, "deux", -900), entry(3, "trois", -900)];
    let (mut account, mut phone, mut pad) = pair();
    phone.session.migrate_v1(&sources(&first, &[]), NOW).unwrap();
    pad.session.migrate_v1(&sources(&first, &[]), NOW).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(10));
    phone.session.purge(&[uuid(1)], later(20)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(30));

    // Un appareil apprend une suppression par la fusion, puis lit l'ancien coffre pour la première
    // fois : l'entrée ne revient pas, sauf si KeyForge 1 l'a modifiée depuis.
    let mut late = session();
    account.sync(&mut late, later(40));
    let report = late.session.migrate_v1(&sources(&first, &[]), later(41)).unwrap();
    assert_eq!((report.erased, report.created, late.has(uuid(1))), (1, 0, false));
    let edited = [entry(1, "un bis", 100), first[1].clone(), first[2].clone()];
    let report = late.session.migrate_v1(&sources(&edited, &[]), later(200)).unwrap();
    assert_eq!((report.erased, report.created), (0, 1));
    account.settle(&mut [&mut late, &mut phone, &mut pad], later(210));
    assert!(phone.has(uuid(1)));

    // Supprimée dans KeyForge 1, apprise par l'un, qui la ressort de la corbeille ; un autre ne
    // l'apprend qu'ensuite, par la reprise. Elle n'y retourne pas.
    let gone = sources(&edited[..1], &[(2, 300)]);
    phone.session.migrate_v1(&gone, later(310)).unwrap();
    assert_eq!(phone.session.item(uuid(2)).unwrap().trashed_at, Some(later(310)));
    phone.session.restore(&[uuid(2)], later(400)).unwrap();
    assert_eq!(pad.session.migrate_v1(&gone, later(500)).unwrap().trashed, 1);
    account.settle(&mut [&mut pad, &mut phone, &mut late], later(510));
    assert!(pad.session.item(uuid(2)).unwrap().trashed_at.is_none());

    // Une version de KeyForge 1 plus ancienne que celle d'ici va dans l'historique, une seule fois,
    // que la fusion ou la reprise la voie la première.
    phone.save_at(with_password(phone.session.item(uuid(3)).unwrap(), "neuf"), later(700));
    account.v1 = sources(&[entry(3, "vieux", 600)], &[]);
    account.settle(&mut [&mut phone, &mut pad], later(710));
    let past = phone.session.revisions(uuid(3)).unwrap();
    let past: Vec<_> = past.iter().map(|r| phone.session.revision(r.id).unwrap()).collect();
    assert_eq!(past.iter().filter(|item| password(item) == "vieux").count(), 1);
    let generation = phone.session.generation();
    assert_eq!(phone.session.migrate_v1(&account.v1, later(720)).unwrap().history, 0);
    account.sync(&mut phone, later(730));
    assert_eq!(phone.session.generation(), generation);

    // Restaurée après une suppression de KeyForge 1 que cet appareil n'apprend qu'ensuite, elle reste.
    let path = back_up(&mut phone);
    let mut fresh = session();
    restore(&mut fresh, &path, RestoreStrategy::Merge, later(900));
    let gone = sources(&[], &[(3, 800)]);
    assert_eq!(fresh.session.migrate_v1(&gone, later(910)).unwrap().trashed, 0);
    account.v1 = gone;
    account.sync(&mut fresh, later(920));
    assert!(fresh.session.item(uuid(3)).unwrap().trashed_at.is_none());
}

/// Un ancien coffre illisible n'empêche pas de synchroniser, et ne passe pas pour vide.
#[test]
fn ancien_coffre_illisible() {
    let (mut account, mut phone, mut pad) = pair();
    let id = phone.save(login(phone.home(), "A", "a", "1", "a.fr"));
    account.v1.cloud_vault = Some(SecretBytes::from(&b"{"[..]));
    let report = account.sync(&mut phone, later(1));
    let error = report.keyforge_1.unwrap();
    assert_eq!(error.code, ErrorCode::Damaged);
    assert!(error.message.contains("iCloud"));
    account.sync(&mut pad, later(2));
    assert!(pad.has(id));
}

// --- Relecture ----------------------------------------------------------------------------------

/// L'horloge a reculé et l'historique est plein : ce que la fusion remplace y entre quand même.
#[test]
fn historique_plein_et_horloge_en_retard() {
    let (mut account, mut phone, mut pad) = pair();
    let id = phone.save(login(phone.home(), "Banque", "ada", "un", "banque.fr"));
    account.settle(&mut [&mut phone, &mut pad], later(1));
    for n in 0..=HISTORY_MAX as u64 {
        let item = with_password(pad.session.item(id).unwrap(), &format!("p{n}"));
        pad.save_at(item, later(10 * DAY + n));
    }
    let last = format!("p{HISTORY_MAX}");
    phone.save_at(with_password(phone.session.item(id).unwrap(), "téléphone"), later(20 * DAY));
    account.sync(&mut phone, later(20 * DAY));
    account.sync(&mut pad, later(5 * DAY));
    assert_eq!(password(&pad.session.item(id).unwrap()), "téléphone");
    let past = pad.session.revisions(id).unwrap();
    assert_eq!(password(&pad.session.revision(past[0].id).unwrap()), last, "la dernière version d'ici");
}

/// Un état illisible, ou d'une version plus récente, n'enferme pas l'utilisateur dehors : tout se
/// lit, et ce qui aurait besoin de l'état est refusé sans rien effacer.
#[test]
fn etat_illisible() {
    for (text, expected) in
        [("{\"format\":2}", ErrorCode::NewerVersion), ("{\"format\":1,\"known\":3}", ErrorCode::Corrupted)]
    {
        let (mut account, mut t, _) = pair();
        let kept = t.save(login(t.home(), "Banque", "ada", "un", "banque.fr"));
        let old = t.save(login(t.home(), "Échue", "ada", "deux", ""));
        t.session.trash(&[old], NOW).unwrap();
        account.sync(&mut t, later(1));
        let part = SyncPart { id: SyncPart::id_of(0), state: text.into() };
        let broken = t.session.change(NOW, |change| {
            change.unremarkable();
            Ok(change.tx.put(&part)?)
        });
        broken.unwrap();
        let mut t = t.reopen(later(40 * DAY));
        assert_eq!(password(&t.session.item(kept).unwrap()), "un");
        assert!(t.has(old), "rien ne disparaît sans trace");
        assert_eq!(events(&t, EventKind::Unlocked), 2);
        let snapshot = t.session.autofill_snapshot().unwrap();
        assert!(Autofill::open(&t.keys.autofill, &snapshot, &[]).is_ok());
        t.save_at(with_password(t.session.item(kept).unwrap(), "neuf"), later(40 * DAY));
        assert_eq!(code(t.session.purge(&[old], later(40 * DAY))), expected);
        let elements = account.elements();
        let merged = t.session.sync(&account.key, &elements, &account.v1, later(40 * DAY));
        assert_eq!(code(merged), expected);
        assert!(t.has(kept) && t.has(old));
        assert_eq!(t.session.engine().unwrap().get::<SyncPart>(part.id).unwrap(), Some(part));
    }
}

/// Une sauvegarde restaurée longtemps avant d'activer la synchronisation : la vieille trace peut
/// n'arriver qu'à la deuxième fusion, ou après un saut de l'horloge.
#[test]
fn restauree_longtemps_avant_de_synchroniser() {
    let (mut account, mut phone, mut pad) = pair();
    let id = phone.save(login(phone.home(), "A", "a", "1", "a.fr"));
    let path = back_up(&mut phone);
    account.settle(&mut [&mut phone, &mut pad], later(1));
    phone.session.purge(&[id], later(100)).unwrap();
    account.sync(&mut phone, later(101));
    for (first, second) in [(40, 40), (40, 60), (400, 401), (1, 20_000)] {
        let mut late = session();
        restore(&mut late, &path, RestoreStrategy::Merge, later(200));
        // iCloud n'a encore livré que le coffre.
        let vault = account.key.element_name(phone.home()).unwrap();
        let some: Vec<_> = account.elements().into_iter().filter(|e| e.name == vault).collect();
        for day in [first, second] {
            late.session.sync(&account.key, &some, &account.v1, later(day * DAY)).unwrap();
        }
        account.merge(&mut late, later(second * DAY));
        assert!(late.has(id), "restaurée, puis reprise par une suppression d'avant ({first}, {second})");
        assert!(late.session.sync_state().restored_at(id).is_some());
    }
    // Un appareil qui l'avait encore, à l'identique : la restauration n'y écrit rien, mais compte.
    restore(&mut pad, &path, RestoreStrategy::Merge, later(200));
    account.merge(&mut pad, later(201));
    assert!(pad.has(id));
}

/// Une entrée supprimée dans KeyForge 1, puis ramenée par une sauvegarde sur un appareil : les
/// autres, qui n'ont pas vu la restauration, ne la jettent pas.
#[test]
fn restauree_apres_une_suppression_de_keyforge_1() {
    let gone = || V1Sources { cloud_vault: old_vault(&[], &[(1, 300)]), ..V1Sources::default() };
    let mut old = session();
    let first = V1Sources { vault: old_vault(&[entry(1, "un", -900)], &[]), ..V1Sources::default() };
    old.session.migrate_v1(&first, NOW).unwrap();
    let path = back_up(&mut old);
    for order in [false, true] {
        let (mut account, mut phone, mut pad) = pair();
        // Le téléphone l'apprend de son propre ancien coffre, ou de celui d'iCloud.
        if order {
            phone.session.migrate_v1(&gone(), later(400)).unwrap();
        } else {
            account.v1 = gone();
        }
        account.settle(&mut [&mut phone, &mut pad], later(400));
        restore(&mut phone, &path, RestoreStrategy::Merge, later(900));
        if order {
            account.settle(&mut [&mut phone, &mut pad], later(1_000));
        }
        let report = pad.session.migrate_v1(&gone(), later(1_001)).unwrap();
        assert_eq!(report.trashed, 0);
        account.settle(&mut [&mut phone, &mut pad], later(1_100));
        for t in [&phone, &pad] {
            assert_eq!(t.session.item(uuid(1)).unwrap().trashed_at, None, "restaurée après la suppression");
        }
        // Une version de KeyForge 1 d'avant la restauration va dans l'historique, sans la remplacer.
        let older = V1Sources { vault: old_vault(&[entry(1, "vieux", 500)], &[]), ..V1Sources::default() };
        let report = pad.session.migrate_v1(&older, later(1_200)).unwrap();
        assert_eq!((report.updated, report.history), (0, 1));
        assert_eq!(password(&pad.session.item(uuid(1)).unwrap()), "un");
    }
}

/// Ce que la fusion lit de l'ancien coffre ne sert qu'une fois, et seulement quand cela a servi.
#[test]
fn ancien_coffre_lu_par_la_fusion_seule() {
    let (mut account, mut phone, _) = pair();
    phone.save(note(phone.home(), "pour le coffre", "x"));
    account.v1.cloud_vault = old_vault(&[entry(1, "vieux", -900), entry(2, "deux", -900)], &[]);
    account.sync(&mut phone, later(1));
    phone.save_at(with_password(phone.session.item(uuid(1)).unwrap(), "neuf"), later(10));
    account.sync(&mut phone, later(11));
    // Le coffre n'est pas encore livré : l'entrée attend, sa vieille version aussi.
    let mut late = session();
    let vault = account.key.element_name(phone.home()).unwrap();
    let some: Vec<_> = account.elements().into_iter().filter(|element| element.name != vault).collect();
    late.session.sync(&account.key, &some, &account.v1, later(20)).unwrap();
    assert!(!late.has(uuid(1)));
    account.settle(&mut [&mut late, &mut phone], later(21));
    let past = late.session.revisions(uuid(1)).unwrap();
    assert_eq!(past.len(), 1);
    assert_eq!(password(&late.session.revision(past[0].id).unwrap()), "vieux");

    // Jetée par la fusion, puis ressortie par une horloge en retard : la reprise ne la rejette pas.
    account.v1.cloud_vault = old_vault(&[], &[(2, 300)]);
    account.sync(&mut phone, later(400));
    phone.session.restore(&[uuid(2)], later(100)).unwrap();
    assert_eq!(phone.session.migrate_v1(&account.v1, later(101)).unwrap().trashed, 0);
    account.settle(&mut [&mut phone, &mut late], later(500));
    assert_eq!(late.session.item(uuid(2)).unwrap().trashed_at, None);
}

/// Le même identifiant deux fois dans l'ancien coffre, à la même date : une dans l'entrée, l'autre
/// dans son historique.
#[test]
fn ancienne_entree_en_double() {
    let (mut account, mut t, _) = pair();
    account.v1.cloud_vault = old_vault(&[entry(1, "un", -900), entry(1, "autre", -900)], &[]);
    account.sync(&mut t, later(1));
    let past = t.session.revisions(uuid(1)).unwrap();
    assert_eq!(past.len(), 1);
    let both = [t.session.revision(past[0].id).unwrap(), t.session.item(uuid(1)).unwrap()];
    assert_eq!(both.iter().map(password).collect::<BTreeSet<_>>(), BTreeSet::from(["autre", "un"]));
    assert!(t.session.migrate_v1(&account.v1, later(2)).unwrap().verified);
    let generation = t.session.generation();
    account.sync(&mut t, later(3));
    assert_eq!(t.session.generation(), generation);
}

/// Une entrée de KeyForge 1 sans aucune date lisible ne passe pas pour la plus récente.
#[test]
fn ancienne_entree_sans_date() {
    let (mut account, mut phone, mut pad) = pair();
    let mut undated = entry(1, "ancien", 0);
    undated.as_object_mut().unwrap().retain(|name, _| !name.ends_with("At"));
    account.v1.cloud_vault = old_vault(&[undated], &[]);
    account.sync(&mut phone, later(10));
    phone.save_at(with_password(phone.session.item(uuid(1)).unwrap(), "neuf"), later(20));
    // Qu'un autre la lise pour la première fois par la fusion, ou par la reprise.
    let mut late = session();
    assert!(late.session.migrate_v1(&account.v1, later(30)).unwrap().verified);
    account.settle(&mut [&mut phone, &mut pad, &mut late], later(40));
    for t in [&phone, &pad, &late] {
        assert_eq!(password(&t.session.item(uuid(1)).unwrap()), "neuf");
    }
}

// --- Remplissage automatique --------------------------------------------------------------------

/// Un renouvellement coupé : l'extension a scellé un dépôt sous l'ancienne clé de remplissage.
#[test]
fn depots_sous_l_ancienne_cle() {
    let mut t = session();
    let old = t.keys.autofill.clone();
    let snapshot = t.session.autofill_snapshot().unwrap();
    let save = |service: &str| SaveRequest {
        service: service.into(),
        username: "ada".into(),
        password: "p".into(),
        title: None,
    };
    let mut deposits: Vec<Deposit> = Vec::new();
    let mut extension = Autofill::open(&old, &snapshot, &[]).unwrap();
    deposits.extend(extension.save(&save("a.fr"), NOW).unwrap());
    t.session.rotate_keys(&SessionKeys::generate(), NOW).unwrap();
    let new = t.session.keys().autofill.clone();
    let mut extension = Autofill::open(&new, &t.session.autofill_snapshot().unwrap(), &[]).unwrap();
    deposits.extend(extension.save(&save("b.fr"), later(1)).unwrap());
    let alone = t.session.ingest(&deposits[..1], None, later(2)).unwrap();
    assert_eq!((alone.done.len(), alone.refused.len()), (0, 1));
    let both = t.session.ingest(&deposits, Some(&old), later(2)).unwrap();
    assert_eq!((both.done.len(), both.refused.len()), (2, 0));
    let wrong = SymmetricKey::random();
    let other = Autofill::open(&new, &t.session.autofill_snapshot().unwrap(), &[]);
    let third = other.unwrap().save(&save("c.fr"), later(3)).unwrap().unwrap();
    let damaged = Deposit { id: Id::random(), ..third };
    assert_eq!(t.session.ingest(&[damaged], Some(&wrong), later(4)).unwrap().refused.len(), 1);
}

/// Effacée ailleurs après un enregistrement de l'extension : elle revient, et la fusion suivante ne la
/// reprend pas.
#[test]
fn une_entree_recreee_par_un_depot_survit_a_la_synchronisation() {
    let (mut account, mut phone, mut pad) = pair();
    let id = phone.save(login(phone.home(), "Banque", "ada", "ancien", "banque.fr"));
    account.settle(&mut [&mut phone, &mut pad], later(1));
    let snapshot = phone.session.autofill_snapshot().unwrap();
    let mut extension = Autofill::open(&phone.keys.autofill, &snapshot, &[]).unwrap();
    let request = SaveRequest {
        service: "banque.fr".into(),
        username: "ada".into(),
        password: "neuf".into(),
        title: None,
    };
    let deposit = extension.save(&request, later(10)).unwrap().unwrap();
    pad.session.purge(&[id], later(20)).unwrap();
    account.sync(&mut pad, later(30));
    account.sync(&mut phone, later(30));
    assert!(!phone.has(id));
    assert_eq!(phone.session.ingest(&[deposit], None, later(40)).unwrap().done.len(), 1);
    account.settle(&mut [&mut phone, &mut pad], later(50));
    for t in [&phone, &pad] {
        assert_eq!(password(&t.session.item(id).unwrap()), "neuf");
    }
}

/// BS suit la synchronisation, jusqu'à l'extension, à la création comme à la connexion.
#[test]
fn une_passkey_synchronisee_le_dit() {
    const BS: u8 = 0x10;
    let mut account = Account::new();
    let mut t = session();
    let request = PasskeyRequest {
        relying_party: "banque.fr".into(),
        username: "ada".into(),
        user_handle: b"42".to_vec(),
        algorithms: Vec::new(),
        excluded: Vec::new(),
    };
    let flags = |t: &TestSession| {
        let mut extension =
            Autofill::open(&t.keys.autofill, &t.session.autofill_snapshot().unwrap(), &[]).unwrap();
        let created = extension.create_passkey(&request, PasskeyFlags::VERIFIED, NOW).unwrap().value;
        let answer =
            extension.sign_in(&created.credential_id, "banque.fr", &[], &[1; 32], PasskeyFlags::VERIFIED);
        [created.authenticator_data[32] & BS, answer.unwrap().authenticator_data[32] & BS]
    };
    assert_eq!(flags(&t), [0, 0]);
    assert!(account.sync(&mut t, later(1)).autofill, "l'instantané est à refaire");
    assert_eq!(flags(&t), [BS, BS]);
    assert!(!account.sync(&mut t, later(2)).autofill);
    t.session.leave_sync(later(3)).unwrap();
    assert_eq!(flags(&t), [0, 0]);
}

// --- Mesure -------------------------------------------------------------------------------------

/// Le coût avec 5 000 entrées. À lancer avec `--release -- --ignored --nocapture`.
#[test]
#[ignore = "mesure"]
fn cout_pour_5000_entrees() {
    let mut account = Account::new();
    let mut t = session();
    let home = t.home();
    let filled = t.session.change(NOW, |change| {
        for n in 0..5_000 {
            change.tx.put(&login(home, &format!("Entrée {n}"), "ada", "motdepasse", "site.fr"))?;
        }
        change.log(EventKind::Imported, None, Some(5_000))
    });
    filled.unwrap();
    let ids: Vec<Id> = t.present().into_iter().filter(|id| *id != home).collect();
    let mut start = Instant::now();
    let mut lap = |name: &str, count: u32| {
        eprintln!("{name} : {:?}", start.elapsed() / count);
        start = Instant::now();
    };
    for id in &ids[..20] {
        t.session.set_favorite(&[*id], true, later(1)).unwrap();
    }
    lap("favori (référence)", 20);
    for id in &ids[..20] {
        t.session.purge(&[*id], later(2)).unwrap();
    }
    lap("purge, jamais synchronisé", 20);
    account.sync(&mut t, later(3));
    lap("première fusion", 1);
    for id in &ids[100..120] {
        t.session.purge(&[*id], later(4)).unwrap();
    }
    lap("purge, synchronisé", 20);
    account.sync(&mut t, later(5));
    lap("fusion après 20 purges", 1);
    account.sync(&mut t, later(6));
    lap("fusion sans rien à faire", 1);
    t.session.purge(&ids[1_000..2_000], later(7)).unwrap();
    lap("purge de 1 000", 1);

    // Ce que coûterait en plus le même état rangé d'un seul tenant : relu, changé, récrit.
    let mut bytes = t.session.sync_state().to_bytes().unwrap();
    let item = t.session.item(ids[3_000]).unwrap();
    for n in 0..21 {
        let mut state = SyncState::from_bytes(&bytes).unwrap();
        state.delete_item(&item, later(10 + n));
        let part = SyncPart { id: SyncPart::id_of(200), state: core::str::from_utf8(&bytes).unwrap().into() };
        let stored = t.session.change(NOW, |change| {
            change.unremarkable();
            change.tx.get::<SyncPart>(part.id)?;
            Ok(change.tx.put(&part)?)
        });
        stored.unwrap();
        bytes = state.to_bytes().unwrap();
        if n == 0 {
            lap("(mise en place)", 1);
        }
    }
    lap("état d'un seul tenant, sans la purge", 20);
    eprintln!(
        "état : {} octets en {} morceaux",
        bytes.len(),
        t.session.sync_state().to_parts().unwrap().len()
    );
}

/// Ordre des environnements, affectations, renommages et suppressions, chacun de son côté.
#[test]
fn projets_changes_des_deux_cotes() {
    let (mut account, mut phone, mut pad) = pair();
    let project = phone.session.create_project("App", "", NOW).unwrap();
    let secret = |t: &mut TestSession, name: &str, environment: &str, now| {
        let new = NewSecret::new(t.home(), environment, name, "v".into());
        t.session.add_secret(project, new, now).unwrap()
    };
    let key = secret(&mut phone, "CLE", "test", NOW);
    account.settle(&mut [&mut phone, &mut pad], later(1));
    let to = |name| Some(Environment { project, name });
    let shown = |t: &TestSession| -> Vec<(String, usize)> {
        let project = t.session.projects().unwrap().remove(0);
        project.environments.into_iter().map(|e| (e.name, e.secrets)).collect()
    };
    let order = ["production", "test", "développement"].map(str::to_owned);
    phone.session.reorder_environments(project, &order, later(10)).unwrap();
    pad.session.assign_secret(key, to("production"), later(10)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(20));
    for t in [&phone, &pad] {
        let expected = [("production", 1), ("test", 0), ("développement", 0)];
        assert_eq!(shown(t), expected.map(|(name, count)| (name.to_owned(), count)));
    }

    // Renommé ici pendant qu'un secret arrive là : aucun des deux ne disparaît de l'écran.
    phone.session.rename_environment(project, "test", "recette", later(30)).unwrap();
    let late = secret(&mut pad, "AUTRE", "test", later(31));
    account.settle(&mut [&mut pad, &mut phone], later(40));
    for t in [&phone, &pad] {
        assert_eq!(
            shown(t)[1..],
            [("recette", 0), ("développement", 0), ("test", 1)].map(|(n, c)| (n.to_owned(), c))
        );
    }

    // Affecté là pendant que le projet est supprimé ici : le secret reste, détaché.
    phone.session.delete_project(project, later(50)).unwrap();
    pad.session.assign_secret(late, to("production"), later(51)).unwrap();
    account.settle(&mut [&mut pad, &mut phone], later(60));
    for t in [&mut phone, &mut pad] {
        assert!(t.session.projects().unwrap().is_empty());
        let Payload::ApiSecret(kept) = t.session.item(late).unwrap().payload else { panic!() };
        assert_eq!((kept.project, kept.value.expose()), (None, "v"));
        assert_eq!(account.sync(t, later(70)), SyncReport::default());
    }
}

/// Une identité ne voyage pas, son nom non plus ; un code de secours rendu, si.
#[test]
fn renommer_et_rendre_un_code() {
    let (mut account, mut phone, mut pad) = pair();
    let identity = phone.session.create_identity("Moi", crate::NewIdentityKind::Signing, NOW).unwrap();
    let codes = vec![RecoveryCode { code: "aaaa".into(), used_at: None }];
    let codes = Payload::Recovery(RecoveryCodes { service: String::new(), codes });
    let id = phone.save(Item::new(phone.home(), "Secours", codes, NOW));
    phone.session.use_recovery_code(id, None, later(1)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(2));
    phone.session.rename_identity(identity, "Téléphone", later(3)).unwrap();
    assert_eq!(account.sync(&mut phone, later(3)).sent, 0);
    assert!(pad.session.identities().unwrap().is_empty());
    assert_eq!(code(pad.session.use_recovery_code(id, None, later(4))), ErrorCode::NotUsable);
    phone.session.release_recovery_code(id, 0, later(5)).unwrap();
    account.settle(&mut [&mut phone, &mut pad], later(6));
    assert_eq!(pad.session.use_recovery_code(id, None, later(7)).unwrap().expose(), "aaaa");
}
