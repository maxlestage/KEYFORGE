//! Entrées, versions, corbeille, coffres, fichiers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use keyforge_domain::*;
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::*;

#[test]
fn enregistrer_garde_l_ancienne_version() {
    let (mut engine, _) = memory();
    let item = login(home(&engine), "Banque", "ada", "un", "");
    let id = item.id;
    assert_eq!(engine.save_item(item.clone(), later(1)).unwrap(), Saved::Created);
    assert!(engine.revisions(id).unwrap().is_empty());
    let changed = Item { created_at: Millis(0), ..with_password(&item, "deux") };
    assert_eq!(engine.save_item(changed, later(2)).unwrap(), Saved::Updated);
    let current = engine.item(id).unwrap().clone();
    assert_eq!(password(&current), "deux");
    assert_eq!((current.created_at, current.updated_at), (NOW, later(2)), "la création ne change pas");
    match &current.payload {
        Payload::Login(login) => assert_eq!(login.password_changed_at, Some(later(2))),
        _ => unreachable!(),
    }
    let revisions = engine.revisions(id).unwrap();
    assert_eq!(revisions.len(), 1);
    assert_eq!((password(&revisions[0].item), revisions[0].replaced_at), ("un", later(2)));

    // Rien de changé hors `updated_at` : ni version, ni écriture.
    let generation = engine.generation();
    let same = Item { updated_at: Millis(5), ..current };
    assert_eq!(engine.save_item(same, later(3)).unwrap(), Saved::Unchanged);
    assert_eq!((engine.generation(), engine.revisions(id).unwrap().len()), (generation, 1));
    assert_eq!(engine.item(id).unwrap().updated_at, later(2));
}

#[test]
fn la_date_du_mot_de_passe_suit_le_mot_de_passe() {
    let (mut engine, _) = memory();
    let item = login(home(&engine), "Banque", "ada", "un", "");
    engine.save_item(item.clone(), NOW).unwrap();
    let date = |engine: &VaultEngine| match &engine.item(item.id).unwrap().payload {
        Payload::Login(login) => login.password_changed_at,
        _ => None,
    };
    let mut renamed = engine.item(item.id).unwrap().clone();
    renamed.title = "Ma banque".into();
    engine.save_item(renamed.clone(), later(1)).unwrap();
    assert_eq!(date(&engine), None, "un autre champ ne la change pas");
    let mut dated = with_password(&renamed, "deux");
    if let Payload::Login(login) = &mut dated.payload {
        login.password_changed_at = Some(Millis(42));
    }
    engine.save_item(dated, later(2)).unwrap();
    assert_eq!(date(&engine), Some(Millis(42)), "la date de l'appelant est gardée");
}

#[test]
fn historique_borne_meme_si_l_horloge_recule() {
    let (mut engine, _) = memory();
    let item = login(home(&engine), "Banque", "ada", "0", "");
    engine.save_item(item.clone(), NOW).unwrap();
    for i in 1..=30u64 {
        engine.save_item(with_password(&item, &i.to_string()), Millis(NOW.0 - i * 1000)).unwrap();
    }
    let kept: Vec<String> =
        engine.revisions(item.id).unwrap().iter().map(|r| password(&r.item).to_owned()).collect();
    let expected: Vec<String> = (10..30).rev().map(|i: u64| i.to_string()).collect();
    assert_eq!(kept, expected, "les plus récentes, dans l'ordre");
    assert_eq!(engine.verify().unwrap().records[&RecordKind::Revision], HISTORY_MAX);
}

#[test]
fn restaurer_une_version_ne_perd_rien() {
    let (mut engine, _) = memory();
    let item = login(home(&engine), "Banque", "ada", "un", "");
    engine.save_item(item.clone(), NOW).unwrap();
    engine.save_item(with_password(&item, "deux"), later(1)).unwrap();
    engine.set_favorite(item.id, true, later(2)).unwrap();
    engine.trash(item.id, later(3)).unwrap();
    let first = engine.revisions(item.id).unwrap()[0].id;
    assert_eq!(engine.restore_revision(first, later(4)).unwrap(), Saved::Updated);
    let current = engine.item(item.id).unwrap();
    assert_eq!(password(current), "un");
    assert!(current.favorite && current.trashed_at.is_none());
    let passwords: Vec<String> =
        engine.revisions(item.id).unwrap().iter().map(|r| password(&r.item).to_owned()).collect();
    assert_eq!(passwords, ["deux", "un"]);
    assert_eq!(engine.restore_revision(first, later(5)).unwrap(), Saved::Unchanged);
    assert!(matches!(engine.restore_revision(Id::random(), NOW), Err(VaultError::NotFound)));

    // Historique plein : restaurer la plus ancienne la remet en service avant de l'oublier.
    for i in 0..25 {
        engine.save_item(with_password(&item, &format!("p{i}")), later(10 + i)).unwrap();
    }
    let oldest = engine.revisions(item.id).unwrap().pop().unwrap();
    engine.restore_revision(oldest.id, later(100)).unwrap();
    assert_eq!(password(engine.item(item.id).unwrap()), password(&oldest.item));
    assert_eq!(engine.revisions(item.id).unwrap().len(), HISTORY_MAX);
}

#[test]
fn etats_sans_version() {
    let (mut engine, _) = memory();
    let item = note(home(&engine), "Note", "x");
    let id = item.id;
    engine.save_item(item, NOW).unwrap();
    let shown = |engine: &VaultEngine, state| engine.count(&ItemFilter { state, ..Default::default() });
    let counts = |engine: &VaultEngine| {
        [ItemState::Active, ItemState::Archived, ItemState::Trashed, ItemState::All].map(|s| shown(engine, s))
    };
    engine.archive(id, later(1)).unwrap();
    assert_eq!(counts(&engine), [0, 1, 0, 1]);
    engine.trash(id, later(2)).unwrap();
    assert_eq!(counts(&engine), [0, 0, 1, 1]);
    engine.trash(id, later(3)).unwrap();
    assert_eq!(engine.item(id).unwrap().trashed_at, Some(later(2)), "le délai court depuis la première fois");
    engine.restore(id, later(4)).unwrap();
    assert_eq!(counts(&engine), [0, 1, 0, 1]);
    engine.unarchive(id, later(5)).unwrap();
    assert_eq!(counts(&engine), [1, 0, 0, 1]);
    // Un favori enregistré par `save_item` n'use pas l'historique non plus.
    let favorite = Item { favorite: true, ..engine.item(id).unwrap().clone() };
    assert_eq!(engine.save_item(favorite, later(6)).unwrap(), Saved::Updated);
    assert!(engine.revisions(id).unwrap().is_empty());
    assert!(matches!(engine.trash(Id::random(), NOW), Err(VaultError::NotFound)));
}

#[test]
fn la_corbeille_se_vide_a_trente_jours() {
    let (mut engine, _) = memory();
    let (old, recent, active) =
        (note(home(&engine), "A", ""), note(home(&engine), "B", ""), note(home(&engine), "C", ""));
    for item in [&old, &recent, &active] {
        engine.save_item(item.clone(), NOW).unwrap();
    }
    engine.trash(old.id, NOW).unwrap();
    engine.trash(recent.id, later(1)).unwrap();
    let limit = NOW.plus_days(TRASH_DAYS);
    assert!(engine.purge_expired_trash(Millis(limit.0 - 1)).unwrap().is_empty());
    assert_eq!(engine.purge_expired_trash(limit).unwrap(), [old.id]);
    assert_eq!(titles(engine.items(&ItemFilter::everything())), ["B", "C"]);
    assert!(engine.purge_expired_trash(Millis(0)).unwrap().is_empty(), "horloge remise à zéro");
}

#[test]
fn effacer_emporte_versions_et_fichiers_orphelins() {
    let (mut engine, _) = memory();
    let (first, second) = (file_record(home(&engine), "a.pdf"), file_record(home(&engine), "b.pdf"));
    let item = document(&first);
    engine
        .transaction(|tx| {
            tx.put(&first)?;
            tx.put(&second)?;
            tx.put(&item)
        })
        .unwrap();
    assert!(matches!(engine.remove::<FileRecord>(first.id), Err(VaultError::FileInUse)));
    let replaced = Item { payload: document(&second).payload, ..item.clone() };
    engine.save_item(replaced, later(1)).unwrap();
    assert_eq!(engine.all::<FileRecord>().unwrap().len(), 2, "l'ancienne version cite encore le premier");
    let copy = engine.duplicate(item.id, later(2)).unwrap();
    engine.purge(item.id).unwrap();
    assert_eq!(
        engine.all::<FileRecord>().unwrap(),
        std::slice::from_ref(&second),
        "la copie garde son fichier"
    );
    assert!(engine.all::<Revision>().unwrap().is_empty());
    engine.purge(copy).unwrap();
    assert!(engine.all::<FileRecord>().unwrap().is_empty());
}

#[test]
fn dupliquer() {
    let (mut engine, _) = memory();
    let mut item = login(home(&engine), &"é".repeat(512), "ada", "un", "");
    item.favorite = true;
    engine.save_item(item.clone(), NOW).unwrap();
    engine.trash(item.id, NOW).unwrap();
    let copy = engine.item(engine.ids::<Item>()[0]).unwrap().id;
    let copy = engine.duplicate(copy, later(1)).unwrap();
    let copy = engine.item(copy).unwrap();
    assert!(copy.title.ends_with("é (copie)") && copy.title.len() <= Limits::NAME);
    assert!(copy.validate().is_ok());
    assert!(copy.is_active() && !copy.favorite && copy.id != item.id);
    assert_eq!((password(copy), copy.created_at), ("un", later(1)));
}

#[test]
fn deplacer_rescelle_l_entree_ses_versions_et_son_fichier() {
    let (mut engine, _) = memory();
    let work = engine.create_vault("Travail", later(1)).unwrap().id;
    let file = file_record(home(&engine), "a.pdf");
    let item = document(&file);
    engine.put(&file).unwrap();
    engine.save_item(item.clone(), NOW).unwrap();
    engine.save_item(Item { title: "Contrat".into(), ..item.clone() }, later(1)).unwrap();
    let generation = engine.generation();
    engine.move_to(item.id, work, later(2)).unwrap();
    assert_eq!(engine.generation(), generation + 1, "une seule transaction");
    assert_eq!(engine.item(item.id).unwrap().vault, work);
    assert!(engine.revisions(item.id).unwrap().iter().all(|r| r.item.vault == work));
    assert_eq!(engine.get::<FileRecord>(file.id).unwrap().unwrap().vault, work);
    // L'ancien coffre peut disparaître : plus rien n'en dépend.
    engine.delete_vault(home(&engine)).unwrap();
    assert_eq!(engine.revisions(item.id).unwrap().len(), 1);
    engine.verify().unwrap();
    assert!(matches!(engine.move_to(item.id, Id::random(), NOW), Err(VaultError::VaultNotFound)));
    assert!(matches!(engine.move_to(Id::random(), work, NOW), Err(VaultError::NotFound)));

    // Changer de coffre par `save_item` ou `put` fait la même chose.
    let other = engine.create_vault("Autre", NOW).unwrap().id;
    let moved = Item { vault: other, title: "Signé".into(), ..engine.item(item.id).unwrap().clone() };
    engine.save_item(moved.clone(), later(3)).unwrap();
    assert!(engine.revisions(item.id).unwrap().iter().all(|r| r.item.vault == other));
    engine.put(&Item { vault: work, ..moved }).unwrap();
    assert!(engine.revisions(item.id).unwrap().iter().all(|r| r.item.vault == work));
    engine.verify().unwrap();
}

#[test]
fn supprimer_un_coffre() {
    let (mut engine, _) = memory();
    populate(&mut engine);
    let work = engine.vaults()[1].id;
    let home = home(&engine);
    // Un document dupliqué ailleurs cite encore le fichier du coffre supprimé.
    let document = engine.search("contrat", &ItemFilter::default())[0].id;
    let copy = engine.duplicate(document, NOW).unwrap();
    engine.move_to(copy, home, NOW).unwrap();
    engine.move_to(document, work, NOW).unwrap();
    engine.put(&FileRecord { vault: work, ..engine.all::<FileRecord>().unwrap().remove(0) }).unwrap();
    engine.delete_vault(work).unwrap();
    assert_eq!(titles(engine.items(&ItemFilter::everything())), ["Banque", "contrat.pdf (copie)"]);
    assert_eq!(engine.all::<FileRecord>().unwrap()[0].vault, home, "le fichier a suivi la copie");
    assert_eq!(engine.vaults().len(), 1);
    assert!(matches!(engine.delete_vault(home), Err(VaultError::LastVault)));
    assert!(matches!(engine.remove::<Vault>(home), Err(VaultError::LastVault)));
    assert!(matches!(engine.delete_vault(work), Err(VaultError::VaultNotFound)));
    assert!(matches!(engine.save_item(note(work, "x", ""), NOW), Err(VaultError::VaultNotFound)));
    engine.verify().unwrap();
}

#[test]
fn renommer_et_habiller_un_coffre() {
    let (mut engine, _) = memory();
    let id = home(&engine);
    engine.rename_vault(id, "Famille", later(1)).unwrap();
    assert_eq!(engine.vault(id).unwrap().name, "Famille");
    let styled = Vault { icon: "house".into(), ..engine.vault(id).unwrap().clone() };
    engine.put(&styled).unwrap();
    assert_eq!(engine.vault(id), Some(&styled));
    assert!(engine.rename_vault(id, "  ", NOW).is_err());
    assert_eq!(engine.vault(id), Some(&styled));
}

#[test]
fn versions_restaurees_d_une_sauvegarde() {
    let (mut engine, _) = memory();
    let item = login(home(&engine), "Banque", "ada", "x", "");
    let revision = |i: u64| Revision {
        id: Id::random(),
        item: with_password(&item, &i.to_string()),
        replaced_at: Millis(i),
    };
    assert!(matches!(engine.put(&revision(0)), Err(VaultError::NotFound)), "entrée absente");
    engine.put(&item).unwrap();
    engine.transaction(|tx| (0..25).try_for_each(|i| tx.put(&revision(i)))).unwrap();
    let kept = engine.revisions(item.id).unwrap();
    assert_eq!(kept.len(), HISTORY_MAX);
    assert_eq!(password(&kept[0].item), "24");
    let other = engine.create_vault("Autre", NOW).unwrap().id;
    // Versée comme la dernière, elle reste, même si l'horloge a reculé ; deux fois, elle est une.
    let late = Revision { replaced_at: Millis(1), ..revision(50) };
    for _ in 0..2 {
        engine.transaction(|tx| tx.add_revision(late.clone())).unwrap();
        let kept = engine.revisions(item.id).unwrap();
        assert_eq!((kept[0].id, kept.len()), (late.id, HISTORY_MAX));
        assert!(kept[0].replaced_at > kept[1].replaced_at);
    }
    let mut astray = revision(99);
    astray.item.vault = other;
    assert!(matches!(engine.put(&astray), Err(VaultError::RevisionMismatch)));
    engine.verify().unwrap();
}

/// Le document cité par une entrée remplacée doit survivre jusqu'à ce que l'ancienne entrée
/// soit rangée parmi les versions : c'est l'ordre d'une restauration.
#[test]
fn remplacer_un_document_puis_ranger_l_ancien_garde_son_fichier() {
    let (mut engine, _) = memory();
    let (first, second) = (file_record(home(&engine), "a.pdf"), file_record(home(&engine), "b.pdf"));
    let old = document(&first);
    engine
        .transaction(|tx| {
            tx.put(&first)?;
            tx.put(&old)
        })
        .unwrap();
    let new = Item { payload: document(&second).payload, ..old.clone() };
    let past = Revision { id: Id::random(), item: old.clone(), replaced_at: later(1) };
    engine
        .transaction(|tx| {
            tx.put(&second)?;
            tx.put(&new)?;
            tx.put(&past)
        })
        .unwrap();
    assert_eq!(engine.get::<FileRecord>(first.id).unwrap().as_ref(), Some(&first), "clé du fichier perdue");
    assert_eq!(engine.ids::<FileRecord>().len(), 2);

    // La version retirée seule, son fichier ne reste pas derrière elle.
    assert!(engine.remove::<Revision>(past.id).unwrap());
    assert_eq!(engine.ids::<FileRecord>(), [second.id]);
    // Et sans version pour le citer, un fichier remplacé s'en va avec la transaction.
    engine.put(&first).unwrap();
    engine.put(&Item { payload: document(&first).payload, ..new }).unwrap();
    assert_eq!(engine.ids::<FileRecord>(), [first.id]);
    engine.verify().unwrap();
}

#[test]
fn restaurer_une_version_identique_sort_de_la_corbeille() {
    let (mut engine, _) = memory();
    let item = login(home(&engine), "Banque", "ada", "un", "");
    engine.save_item(item.clone(), NOW).unwrap();
    engine.save_item(with_password(&item, "deux"), later(1)).unwrap();
    let first = engine.revisions(item.id).unwrap()[0].id;
    engine.restore_revision(first, later(2)).unwrap();
    engine.trash(item.id, later(3)).unwrap();
    // Le contenu est déjà celui de la version ; l'entrée doit pourtant revenir.
    assert_eq!(engine.restore_revision(first, later(4)).unwrap(), Saved::Updated);
    assert_eq!(engine.item(item.id).unwrap().trashed_at, None);
    assert_eq!(engine.revisions(item.id).unwrap().len(), 2, "aucune version de plus");
}

/// Tout ce qui disparaît dans une transaction se voit, quelle que soit l'opération.
#[test]
fn ce_qui_a_disparu() {
    let (mut engine, _) = memory();
    let home = engine.vaults()[0].id;
    let other = engine.create_vault("Travail", NOW).unwrap();
    let (purged, inside, moved, back) =
        (note(home, "a", "1"), note(other.id, "b", "2"), note(other.id, "c", "3"), note(home, "d", "4"));
    for item in [&purged, &inside, &moved, &back] {
        engine.put(item).unwrap();
    }
    let project = Project {
        id: Id::random(),
        name: "Site".into(),
        description: String::new(),
        environments: Vec::new(),
        created_at: NOW,
        updated_at: NOW,
    };
    engine.put(&project).unwrap();
    engine
        .transaction(|tx| {
            assert_eq!(tx.removed()?, Removed::default());
            // Modifiés avant d'être effacés : c'est l'état d'avant la transaction qui compte.
            tx.put(&Item { title: "modifiée".into(), ..purged.clone() })?;
            tx.purge(purged.id)?;
            tx.put(&Project { name: "Autre".into(), ..project.clone() })?;
            tx.remove::<Project>(project.id)?;
            tx.move_to(moved.id, home, NOW)?;
            tx.delete_vault(other.id)?;
            // Créée puis effacée, effacée puis remise : rien n'a disparu.
            let brief = note(home, "e", "5");
            tx.put(&brief)?;
            tx.purge(brief.id)?;
            tx.purge(back.id)?;
            tx.put(&back)?;
            let removed = tx.removed()?;
            assert_eq!(removed.items, [purged.clone(), inside.clone()]);
            assert_eq!((removed.vaults, removed.projects), (vec![other.clone()], vec![project.clone()]));
            Ok::<_, VaultError>(())
        })
        .unwrap();
}
