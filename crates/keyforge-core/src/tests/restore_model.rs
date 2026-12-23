//! Des coffres quelconques, sauvegardés puis restaurés partout : sur un téléphone neuf, sur un autre
//! déjà plein, sur le même après d'autres changements. Tout document se lit encore, et réunir ne perd
//! aucun contenu.

use super::documents::{add, outside};
use crate::testing::*;
use crate::{BackupRequest, BackupScope, Cost, KeyCost};
use keyforge_domain::*;
use keyforge_recovery::{Selection, Strategy};
use keyforge_testkit::{NOW, login};
use proptest::prelude::{Just, any, prop_assert, prop_assert_eq, prop_oneof, proptest};
use proptest::strategy::Strategy as _;
use proptest::test_runner::Config as ProptestConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const PHRASE: &str = "correct cheval pile agrafe";

type Contents = BTreeMap<Id, (String, BTreeSet<String>, usize)>;

/// Un geste de l'utilisateur. Les nombres choisissent parmi ce qui existe.
#[derive(Clone, Debug)]
enum Step {
    Vault,
    Login,
    Document,
    Change(usize),
    Trash(usize),
    Untrash(usize),
    Purge(usize),
    Duplicate(usize),
    Move(usize, usize),
    Revert(usize, usize),
    DeleteVault(usize),
}

impl Step {
    /// L'entrée visée.
    fn item(&self) -> Option<usize> {
        match self {
            Step::Vault | Step::Login | Step::Document | Step::DeleteVault(_) => None,
            Step::Change(n) | Step::Trash(n) | Step::Untrash(n) | Step::Purge(n) => Some(*n),
            Step::Duplicate(n) | Step::Move(n, _) | Step::Revert(n, _) => Some(*n),
        }
    }
}

fn steps() -> impl proptest::strategy::Strategy<Value = Vec<(Step, i64)>> {
    let any = 0..50usize;
    let step = prop_oneof![
        1 => Just(Step::Vault),
        2 => Just(Step::Login),
        3 => Just(Step::Document),
        5 => any.clone().prop_map(Step::Change),
        1 => any.clone().prop_map(Step::Trash),
        1 => any.clone().prop_map(Step::Untrash),
        1 => any.clone().prop_map(Step::Purge),
        2 => any.clone().prop_map(Step::Duplicate),
        3 => (any.clone(), any.clone()).prop_map(|(a, b)| Step::Move(a, b)),
        2 => (any.clone(), any.clone()).prop_map(|(a, b)| Step::Revert(a, b)),
        1 => any.prop_map(Step::DeleteVault),
    ];
    // L'horloge recule parfois.
    proptest::collection::vec((step, -3..20i64), 0..14)
}

struct Phone {
    t: TestSession,
    clock: i64,
    next: u32,
    name: &'static str,
}

impl Phone {
    fn new(name: &'static str) -> Self {
        Phone { t: session(), clock: 100, next: 0, name }
    }

    fn fresh(&mut self) -> String {
        self.next += 1;
        format!("{}{}", self.name, self.next)
    }

    fn items(&self) -> Vec<Item> {
        self.t.session.engine().unwrap().all::<Item>().unwrap()
    }

    fn vaults(&self) -> Vec<Id> {
        self.t.session.engine().unwrap().vaults().iter().map(|vault| vault.id).collect()
    }

    fn play(&mut self, steps: &[(Step, i64)]) {
        for (step, ticks) in steps {
            self.clock += ticks;
            let now = later(self.clock.max(0) as u64);
            let (items, vaults, text) = (self.items(), self.vaults(), self.fresh());
            let vault = |n: &usize| vaults[n % vaults.len()];
            let new = login(vaults[0], &text, "ada", &text, "");
            let item = match step.item() {
                None => new,
                Some(_) if items.is_empty() => continue,
                Some(n) => items[n % items.len()].clone(),
            };
            let (id, session) = (item.id, &mut self.t.session);
            match step {
                Step::Vault => _ = self.t.vault(&text),
                Step::Login => _ = self.t.save_at(item, now),
                Step::Document => _ = add(&mut self.t, vaults[0], &text, text.as_bytes()),
                Step::Change(_) if item.kind() == ItemKind::Document => {
                    let path = outside(&self.t, &text, text.as_bytes());
                    self.t.session.replace_document(id, &path, "", "", now).unwrap();
                }
                Step::Change(_) => _ = self.t.save_at(with_password(item, &text), now),
                Step::Trash(_) => _ = session.trash(&[id], now).unwrap(),
                Step::Untrash(_) => _ = session.restore(&[id], now).unwrap(),
                Step::Purge(_) => {
                    session.trash(&[id], now).unwrap();
                    session.purge(&[id], now).unwrap();
                }
                Step::Duplicate(_) => _ = session.duplicate(id, now).unwrap(),
                Step::Move(_, to) => _ = session.move_items(&[id], vault(to), now).unwrap(),
                Step::Revert(_, version) => {
                    let versions = session.revisions(id).unwrap();
                    if let Some(version) = versions.get(version % versions.len().max(1)) {
                        session.restore_revision(version.id, now).unwrap();
                    }
                }
                Step::DeleteVault(n) if vaults.len() > 1 => _ = session.delete_vault(vault(n), now).unwrap(),
                Step::DeleteVault(_) => {}
            }
        }
    }

    /// Le contenu d'une entrée : un mot de passe, ou le texte d'un document, relu sur le disque.
    fn content(&self, item: &Item) -> String {
        match &item.payload {
            Payload::Login(login) => login.password.expose().to_owned(),
            Payload::Document(document) => {
                let file = self.t.session.engine().unwrap().get::<FileRecord>(document.file).unwrap();
                let bytes = self.t.session.blobs().read(&file.expect("fichier perdu")).unwrap();
                assert_eq!(bytes.expose(), document.file_name.as_bytes());
                document.file_name.clone()
            }
            _ => panic!(),
        }
    }

    /// Chaque entrée, avec son contenu et ceux de son historique.
    fn contents(&self) -> Contents {
        let engine = self.t.session.engine().unwrap();
        let of = |item: Item| {
            let past = engine.revisions(item.id).unwrap();
            let count = past.len();
            let past = past.iter().map(|revision| self.content(&revision.item)).collect();
            (item.id, (self.content(&item), past, count))
        };
        self.items().into_iter().map(of).collect()
    }

    fn back_up(&mut self, scope: BackupScope, path: &Path) {
        let request = BackupRequest { scope, cost: Cost::Minimum, without_damaged_files: false };
        let report = self.t.session.create_backup(path, PHRASE, &request, NOW).unwrap();
        assert!(report.omitted.is_empty());
    }

    fn restore(&mut self, path: &Path, strategy: Strategy) {
        let now = later(self.clock.max(0) as u64);
        let backup = self.t.session.open_backup(path, PHRASE, KeyCost::LIMIT, now).unwrap();
        let preview = self.t.session.preview_restore(&backup, strategy, now).unwrap();
        let report = self.t.session.restore_backup(&backup, strategy, now).unwrap();
        assert!(report.verified);
        assert_eq!(report.changes.summary, preview.summary);
        assert!(report.changes.dangling.is_empty(), "{:?}", report.changes.dangling);
        assert!(self.t.session.damaged_documents().unwrap().is_empty());
        assert_eq!(self.t.session.sweep().unwrap().removed, 0);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn restaurer_partout(
        before in steps(), after in steps(), elsewhere in steps(), archive in any::<bool>(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.keyforge");
        let mut old = Phone::new("a");
        old.play(&before);
        old.back_up(if archive { BackupScope::Archive } else { BackupScope::Complete }, &path);
        let saved = old.contents();
        let same = |found: &Contents| {
            assert_eq!(found.keys().collect::<Vec<_>>(), saved.keys().collect::<Vec<_>>());
            for (id, (content, past, count)) in found {
                assert_eq!(content, &saved[id].0);
                if archive {
                    assert_eq!((past, count), (&saved[id].1, &saved[id].2));
                }
            }
        };

        // Un téléphone neuf, puis un autre déjà plein.
        let mut new = Phone::new("n");
        new.restore(&path, Strategy::Replace);
        same(&new.contents());
        let mut full = Phone::new("f");
        full.play(&elsewhere);
        full.restore(&path, Strategy::Replace);
        same(&full.contents());

        // Réunir : tout ce qui était là y est encore, et tout ce qui vient aussi.
        for strategy in [Strategy::Merge, Strategy::Copies] {
            let mut full = Phone::new("m");
            full.play(&elsewhere);
            let mine = full.contents();
            full.restore(&path, strategy);
            let all = full.contents();
            prop_assert_eq!(all.len(), mine.len() + saved.len());
            prop_assert!(mine.iter().all(|(id, item)| all[id] == *item));
        }

        // Une partie : le premier coffre, et une entrée sur deux. Elle n'efface rien, nulle part.
        let part = dir.path().join("partie.keyforge");
        let first = old.vaults()[0];
        let chosen: Vec<Item> = old.items();
        let one_in_two = chosen.iter().step_by(2).map(|item| item.id).collect();
        let selection = Selection { vaults: [first].into(), items: one_in_two, ..Selection::default() };
        let chosen: Vec<Id> = chosen
            .iter()
            .filter(|item| item.vault == first || selection.items.contains(&item.id))
            .map(|item| item.id)
            .collect();
        old.back_up(BackupScope::Selective(Box::new(selection)), &part);
        for strategy in [Strategy::Merge, Strategy::Replace] {
            let mut full = Phone::new("p");
            full.play(&elsewhere);
            let mine = full.contents();
            full.restore(&part, strategy);
            let all = full.contents();
            prop_assert_eq!(all.len(), mine.len() + chosen.len());
            prop_assert!(chosen.iter().all(|id| all[id].0 == saved[id].0));
            prop_assert!(mine.iter().all(|(id, item)| all[id] == *item));
        }

        // Le même téléphone, après d'autres changements.
        old.play(&after);
        let mine = old.contents();
        old.restore(&part, Strategy::Replace);
        let all = old.contents();
        prop_assert!(chosen.iter().all(|id| all[id].0 == saved[id].0));
        for (id, (content, ..)) in &mine {
            prop_assert!(all[id].0 == *content || all[id].1.contains(content), "{content} a disparu");
        }
        old.restore(&path, Strategy::Merge);
        let all = old.contents();
        for (id, (content, ..)) in mine.iter().chain(&saved) {
            let (current, past, _) = &all[id];
            prop_assert!(content == current || past.contains(content), "{content} a disparu");
        }
        for (id, (_, past, _)) in &mine {
            prop_assert!(past.is_subset(&all[id].1), "une version a disparu");
        }
        old.restore(&path, Strategy::Replace);
        same(&old.contents());
        old.clock += 1;
        let now = later(old.clock.max(0) as u64);
        let mut old = Phone { t: old.t.reopen(now), ..Phone::new("z") };
        same(&old.contents());
        old.t.session.verify().unwrap();

        // Le téléphone neuf vit sa vie, puis les deux coffres sont réunis.
        new.play(&elsewhere);
        old.play(&after);
        let (mine, theirs) = (old.contents(), new.contents());
        new.back_up(BackupScope::Complete, &path);
        old.restore(&path, Strategy::Merge);
        let all = old.contents();
        for (id, (content, ..)) in mine.iter().chain(&theirs) {
            let (current, past, _) = &all[id];
            prop_assert!(content == current || past.contains(content), "{content} a disparu");
        }
        // La refaire ne change rien.
        let before_again = old.contents();
        old.restore(&path, Strategy::Merge);
        prop_assert_eq!(before_again, old.contents());
    }
}
