use crate::testing::*;
use crate::{ErrorCode, LabelSummary};
use keyforge_domain::*;
use keyforge_testkit::{NOW, note};
use keyforge_vault::{ItemFilter, ItemState};

/// Des entrées dans deux coffres : (titre, dossier, étiquettes).
fn filed(entries: &[(&str, &str, &[&str])]) -> (TestSession, Vec<Id>) {
    let mut t = session();
    let vaults = [t.home(), t.vault("Travail")];
    let mut ids = Vec::new();
    for (rank, (title, folder, tags)) in entries.iter().enumerate() {
        let mut item = note(vaults[rank % 2], title, "x");
        item.folder = (*folder).into();
        item.tags = tags.iter().map(|tag| (*tag).to_owned()).collect();
        ids.push(t.save(item));
    }
    (t, ids)
}

fn folders(t: &TestSession, ids: &[Id]) -> Vec<String> {
    ids.iter().map(|id| t.session.item(*id).unwrap().folder).collect()
}

fn shown(summaries: Vec<LabelSummary>) -> Vec<(String, [usize; 3])> {
    summaries.into_iter().map(|s| (s.name, [s.active, s.archived, s.trashed])).collect()
}

fn expected(rows: &[(&str, [usize; 3])]) -> Vec<(String, [usize; 3])> {
    rows.iter().map(|(name, counts)| ((*name).to_owned(), *counts)).collect()
}

fn offices() -> (TestSession, Vec<Id>) {
    let (mut t, ids) = filed(&[
        ("a", "Travail", &[]),
        ("b", "Travail/Clients/Élan", &[]),
        ("c", "travail/clients", &[]),
        ("d", "Travaux", &[]),
        ("e", "Travail perso", &[]),
        ("f", "Maison/Travail", &[]),
        ("g", "", &[]),
    ]);
    t.session.set_archived(&ids[1..2], true, NOW).unwrap();
    t.session.trash(&ids[2..3], NOW).unwrap();
    (t, ids)
}

#[test]
fn compter_par_dossier() {
    let (t, _) = offices();
    let rows = expected(&[
        ("Maison", [1, 0, 0]),
        ("Maison/Travail", [1, 0, 0]),
        ("Travail", [1, 1, 1]),
        ("Travail/Clients", [0, 1, 1]),
        ("Travail/Clients/Élan", [0, 1, 0]),
        ("Travail perso", [1, 0, 0]),
        ("Travaux", [1, 0, 0]),
    ]);
    assert_eq!(shown(t.session.folder_summaries().unwrap()), rows, "un dossier avant ses sous-dossiers");
    for (name, [active, archived, trashed]) in rows {
        let count = |state| {
            let filter = ItemFilter { folder: Some(name.clone()), state, ..ItemFilter::default() };
            t.session.engine().unwrap().count(&filter)
        };
        assert_eq!(count(ItemState::Active), active, "{name} : comme le filtre d'une liste");
        assert_eq!((count(ItemState::Archived), count(ItemState::Trashed)), (archived, trashed));
    }
}

#[test]
fn renommer_un_dossier() {
    let (mut t, ids) = offices();
    let events = t.session.journal().len();
    assert_eq!(t.session.rename_folder("TRAVAIL", " Bureau / Paris ", later(5)).unwrap(), 3);
    assert_eq!(t.session.journal().len(), events + 1, "une ligne pour le lot");
    let after =
        ["Bureau/Paris", "Bureau/Paris/Clients/Élan", "Bureau/Paris/clients", "Travaux", "Travail perso"];
    assert_eq!(folders(&t, &ids[..5]), after);
    assert_eq!(folders(&t, &ids[5..]), ["Maison/Travail", ""]);
    for (rank, id) in ids.iter().enumerate() {
        let item = t.session.item(*id).unwrap();
        // Datée, pour l'emporter sur les autres appareils ; sans user l'historique.
        assert_eq!(item.updated_at == later(5), rank < 3, "{rank}");
        assert!(t.session.revisions(*id).unwrap().is_empty());
        assert_eq!((item.archived, item.trashed_at.is_some()), (rank == 1, rank == 2));
    }

    // Vers un sous-dossier de lui-même, puis vers un dossier qui existe : réunis.
    assert_eq!(t.session.rename_folder("Bureau", "Bureau/Ancien", later(6)).unwrap(), 3);
    assert_eq!(folders(&t, &ids[..1]), ["Bureau/Ancien/Paris"]);
    assert_eq!(t.session.rename_folder("bureau/ancien/paris", "Travaux", later(7)).unwrap(), 3);
    let rows = expected(&[("Travaux", [2, 1, 1]), ("Travaux/Clients", [0, 1, 1])]);
    assert_eq!(shown(t.session.folder_summaries().unwrap())[3..5], rows);

    // Vide : à la racine. La casse seule se corrige aussi.
    assert_eq!(t.session.rename_folder("Travaux/clients", "", later(8)).unwrap(), 2);
    assert_eq!(folders(&t, &ids[..4]), ["Travaux", "Élan", "", "Travaux"]);
    assert_eq!(t.session.rename_folder("travaux", "TRAVAUX", later(9)).unwrap(), 2);
    let t = t.reopen(later(10));
    assert_eq!(folders(&t, &ids[..4]), ["TRAVAUX", "Élan", "", "TRAVAUX"]);
}

#[test]
fn renommer_un_dossier_est_entier_ou_nul() {
    let deep = format!("Travail/{}", "x".repeat(Limits::NAME - 10));
    let (mut t, ids) = filed(&[("a", "Travail", &[]), ("b", &deep, &[])]);
    let generation = t.session.generation();
    assert_eq!(t.session.rename_folder("Travail", "Travail", later(1)).unwrap(), 0);
    assert_eq!(t.session.rename_folder("Inconnu", "Ailleurs", later(1)).unwrap(), 0);
    for root in ["", " / "] {
        assert_eq!(code(t.session.rename_folder(root, "Ailleurs", later(1))), ErrorCode::Invalid);
        assert_eq!(code(t.session.delete_folder(root, later(1))), ErrorCode::Invalid);
    }
    // Trop long pour l'une des deux : aucune ne bouge.
    assert_eq!(code(t.session.rename_folder("Travail", "Travail de bureau", later(1))), ErrorCode::Invalid);
    assert_eq!(folders(&t, &ids), ["Travail", &deep]);
    assert_eq!(t.session.generation(), generation);
}

#[test]
fn supprimer_un_dossier() {
    let (mut t, ids) = offices();
    assert_eq!(t.session.delete_folder("Travail/clients", later(1)).unwrap(), 2);
    assert_eq!(folders(&t, &ids[..3]), ["Travail", "Travail/Élan", "travail"], "remontés d'un cran");
    assert_eq!(t.session.delete_folder("Travail", later(2)).unwrap(), 3);
    assert_eq!(folders(&t, &ids[..3]), ["", "Élan", ""]);
    assert_eq!(folders(&t, &ids[3..6]), ["Travaux", "Travail perso", "Maison/Travail"]);
}

#[test]
fn etiquettes() {
    let (mut t, ids) = filed(&[
        ("a", "", &["Été", "Papiers"]),
        ("b", "", &["ete", "a/b"]),
        ("c", "", &["Été", "Vacances"]),
        ("d", "", &["Étéis"]),
    ]);
    t.session.trash(&ids[2..3], NOW).unwrap();
    t.session.set_archived(&ids[..1], true, NOW).unwrap();
    let rows = [
        ("a/b", [1, 0, 0]),
        ("Été", [1, 1, 1]),
        ("Étéis", [1, 0, 0]),
        ("Papiers", [0, 1, 0]),
        ("Vacances", [0, 0, 1]),
    ];
    assert_eq!(shown(t.session.tag_summaries().unwrap()), expected(&rows), "l'écriture la plus courante");

    let tags = |t: &TestSession, rank: usize| t.session.item(ids[rank]).unwrap().tags;
    assert_eq!(t.session.rename_tag("ÉTÉ", " vacances ", later(1)).unwrap(), 3);
    assert_eq!(tags(&t, 0), ["vacances", "Papiers"]);
    assert_eq!(tags(&t, 1), ["vacances", "a/b"]);
    assert_eq!(tags(&t, 2), ["vacances"], "réunies, sans doublon");
    assert_eq!(tags(&t, 3), ["Étéis"]);
    assert_eq!(t.session.item(ids[0]).unwrap().updated_at, later(1));
    assert!(t.session.revisions(ids[0]).unwrap().is_empty());

    let generation = t.session.generation();
    assert_eq!(code(t.session.rename_tag("vacances", "  ", later(2))), ErrorCode::Invalid);
    assert_eq!(t.session.rename_tag("absente", "x", later(2)).unwrap(), 0);
    assert_eq!(t.session.delete_tag("absente", later(2)).unwrap(), 0);
    assert_eq!(t.session.generation(), generation);

    // Supprimer perd une information : chaque entrée garde sa version d'avant.
    assert_eq!(t.session.delete_tag("Vacances", later(3)).unwrap(), 3);
    assert_eq!((tags(&t, 0), tags(&t, 2)), (vec!["Papiers".to_owned()], Vec::new()));
    let version = t.session.revisions(ids[0]).unwrap()[0].id;
    t.session.restore_revision(version, later(4)).unwrap();
    assert_eq!(tags(&t, 0), ["vacances", "Papiers"]);
}
