use super::*;
use crate::{
    Changes, ConflictReason, Existing, RecoveryError, Resolution, RestorePlan, SkipReason, Strategy,
};
use keyforge_domain::{Record, RecordKind};
use keyforge_files::FilesError;
use proptest::prelude::*;
use std::collections::HashSet;

fn existing(records: &Backup) -> Existing {
    Existing { records: records.clone(), ..Existing::default() }
}

/// Exécute un plan sur un coffre en mémoire, comme `keyforge-core` sur la base.
fn apply(plan: &RestorePlan, on: &Backup) -> Backup {
    fn write<T: Record>(records: &mut Vec<T>, changes: &Changes<T>, delete: &HashSet<(RecordKind, Id)>) {
        records.retain(|record| !delete.contains(&(T::KIND, record.id())));
        for new in &changes.replace {
            *records.iter_mut().find(|record| record.id() == new.id()).unwrap() = new.clone();
        }
        for new in &changes.create {
            assert!(records.iter().all(|record| record.id() != new.id()));
            records.push(new.clone());
        }
        records.sort_by_key(Record::id);
    }
    let delete = plan.delete.iter().copied().collect();
    let mut out = on.clone();
    write(&mut out.vaults, &plan.vaults, &delete);
    write(&mut out.items, &plan.items, &delete);
    write(&mut out.revisions, &plan.revisions, &delete);
    write(&mut out.identities, &plan.identities, &delete);
    write(&mut out.keys, &plan.keys, &delete);
    write(&mut out.contacts, &plan.contacts, &delete);
    write(&mut out.projects, &plan.projects, &delete);
    write(&mut out.files, &plan.files, &delete);
    if let Some(settings) = &plan.settings {
        out.settings = settings.clone();
    }
    out.validate().unwrap();
    out
}

fn sorted(backup: &Backup) -> Backup {
    apply(&empty_plan(), backup)
}

fn empty_plan() -> RestorePlan {
    let dir = tempfile::tempdir().unwrap();
    let files = BlobStore::new(dir.path().join("blobs")).unwrap();
    let world = World { dir, files, backup: Backup::default() };
    world.reread(BackupMode::Complete).plan_restore(&Existing::default(), Strategy::Merge, NOW)
}

fn skip_reasons(plan: &RestorePlan, kind: RecordKind) -> Vec<SkipReason> {
    plan.skipped.iter().filter(|s| s.kind == kind).map(|s| s.reason).collect()
}

#[test]
fn installation_vierge() {
    let world = world(100_000);
    let read = world.reread(BackupMode::Archive);
    for strategy in [Strategy::Merge, Strategy::Replace] {
        let plan = read.plan_restore(&Existing::default(), strategy, later(1));
        assert!(plan.skipped.is_empty() && plan.conflicts.is_empty() && plan.dangling.is_empty());
        assert!(plan.delete.is_empty() && !plan.is_empty());
        let summary = plan.summary();
        assert_eq!((summary.created, summary.replaced), (13, 0));

        let live = BlobStore::new(world.dir.path().join(format!("{strategy:?}"))).unwrap();
        plan.install_files(&read, &live, &Tracker::new()).unwrap();
        let restored = apply(&plan, &Backup::default());
        assert_eq!(without_file_keys(&restored), without_file_keys(&sorted(&world.backup)));
        let (new, old) = (&restored.files[0], &world.backup.files[0]);
        assert_eq!(live.read(new).unwrap(), world.files.read(old).unwrap());

        // Une seconde fois : plus rien à faire.
        let again = read.plan_restore(&existing(&restored), strategy, later(2));
        assert!(again.is_empty(), "{again:?}");
        assert_eq!(again.summary().unchanged, 13);
        assert!(again.blobs.is_empty());

        plan.rollback_files(&live).unwrap();
        assert!(!live.contains(new.id));
    }
}

#[test]
fn fusionner_le_plus_recent_gagne() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    let mut current = world.backup.clone();
    current.revisions.clear();
    // Trois cas : le coffre est plus récent, plus ancien, différent à la même date.
    current.items[0].title = "Banque (nouvelle)".into();
    current.items[0].updated_at = later(5);
    current.items[1].title = "Ancien titre".into();
    current.items[1].updated_at = Millis(NOW.0 - 5);
    current.items[2].title = "Autre titre".into();
    let extra = login(current.vaults[0].id, "Ajout", "a", "b", "");
    current.items.push(extra.clone());

    let plan = read.plan_restore(&existing(&current), Strategy::Merge, later(9));
    assert_eq!(plan.items.replace, [world.backup.items[1].clone()]);
    assert!(plan.items.create.is_empty() && plan.delete.is_empty());
    // Des deux versions, celle qui perd devient une version passée, qu'elle soit d'ici ou d'ailleurs.
    let past: Vec<_> = plan.revisions.create.iter().map(|r| (&r.item, r.replaced_at)).collect();
    let theirs = &world.backup.items;
    assert_eq!(past, [(&current.items[1], later(9)), (&theirs[0], NOW), (&theirs[2], NOW)]);
    let conflicts: Vec<_> = plan.conflicts.iter().map(|c| (c.id, c.reason, c.resolution)).collect();
    assert_eq!(
        conflicts,
        [
            (current.items[0].id, ConflictReason::ExistingNewer, Resolution::ExistingKept),
            (current.items[1].id, ConflictReason::BackupNewer, Resolution::Replaced),
            (current.items[2].id, ConflictReason::Undated, Resolution::ExistingKept),
        ]
    );
    assert!(plan.settings.is_none());
    let after = apply(&plan, &current);
    assert_eq!(after.items.len(), 6);
    assert!(after.items.contains(&extra));
    // La refaire n'ajoute rien, et un simple changement d'état n'est pas une version.
    assert!(read.plan_restore(&existing(&after), Strategy::Merge, later(10)).is_empty());
    let mut starred = world.backup.clone();
    (starred.items[0].favorite, starred.items[0].updated_at) = (!starred.items[0].favorite, later(5));
    assert!(read.plan_restore(&existing(&starred), Strategy::Merge, later(9)).is_empty());
}

/// Favori ou corbeille ne font pas une version : elle chasserait un ancien mot de passe.
#[test]
fn un_changement_d_etat_n_use_pas_l_historique() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    let mut current = world.backup.clone();
    (current.items[0].favorite, current.items[0].updated_at) =
        (!current.items[0].favorite, Millis(NOW.0 - 5));
    let plan = read.plan_restore(&existing(&current), Strategy::Merge, later(9));
    assert_eq!(plan.items.replace.len(), 1);
    assert!(plan.revisions.create.is_empty());
}

#[test]
fn fusionner_garde_l_historique_de_l_archive() {
    let world = world(10);
    let read = world.reread(BackupMode::Archive);
    let mut current = world.backup.clone();
    current.revisions.clear();
    current.items[0].updated_at = later(5);
    let plan = read.plan_restore(&existing(&current), Strategy::Merge, later(9));
    assert_eq!(plan.revisions.create, world.backup.revisions);

    // L'entrée a changé de coffre, l'ancien n'existe plus : son histoire suit.
    let mut orphan = world.backup.clone();
    orphan.revisions[0].item.vault = Id::random();
    let moved = World { backup: orphan, ..world };
    let plan = moved.reread(BackupMode::Archive).plan_restore(&Existing::default(), Strategy::Merge, NOW);
    assert_eq!(plan.revisions.create[0].item.vault, moved.backup.items[0].vault);
}

#[test]
fn fusionner_ne_ressuscite_ni_contact_ni_identite() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    let mut current = world.backup.clone();
    current.contacts[0].status = ContactStatus::Revoked;
    current.contacts[0].updated_at = Millis(1);
    current.identities[0].status = IdentityStatus::Revoked { at: later(1), reason: String::new() };
    let plan = read.plan_restore(&existing(&current), Strategy::Merge, NOW);
    assert!(plan.is_empty(), "{plan:?}");
    assert_eq!(plan.conflicts[1].reason, ConflictReason::Revoked);

    // Même contact ajouté sous un autre identifiant.
    current.contacts[0].id = Id::random();
    let plan = read.plan_restore(&existing(&current), Strategy::Merge, NOW);
    assert!(plan.contacts.create.is_empty());
    assert_eq!(skip_reasons(&plan, RecordKind::Contact), [SkipReason::AlreadyPresent]);

    // Dans l'autre sens, la révocation connue de la sauvegarde est reprise.
    let revoked = World { backup: current.clone(), ..world };
    let plan =
        revoked.reread(BackupMode::Complete).plan_restore(&existing(read.contents()), Strategy::Merge, NOW);
    assert_eq!(plan.identities.replace.len(), 1);
    assert_eq!(plan.identities.replace[0].status, current.identities[0].status);
}

#[test]
fn cles_d_identite() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    // La clé privée manque : elle est rendue à la même identité.
    let mut current = world.backup.clone();
    current.keys.clear();
    let plan = read.plan_restore(&existing(&current), Strategy::Merge, NOW);
    assert_eq!(plan.keys.create, world.backup.keys);
    // L'identité en place a d'autres clés publiques : la clé privée ne lui va pas.
    current.identities[0].public_keys[0].bytes = vec![42; 32];
    let plan = read.plan_restore(&existing(&current), Strategy::Merge, NOW);
    assert!(plan.is_empty());
    assert_eq!(skip_reasons(&plan, RecordKind::KeyMaterial), [SkipReason::ExistingKept]);
    // La clé en place a évolué : elle reste.
    let mut current = world.backup.clone();
    current.keys[0].secret = SecretBytes::new(vec![7; 40]);
    assert!(read.plan_restore(&existing(&current), Strategy::Merge, NOW).is_empty());
    let plan = read.plan_restore(&existing(&current), Strategy::Replace, NOW);
    assert_eq!(plan.keys.replace, world.backup.keys);
}

#[test]
fn remplacer_remet_dans_l_etat_de_la_sauvegarde() {
    let world = world(10);
    let other = super::world(20);
    let mut current = other.backup.clone();
    // Une partie commune, modifiée depuis.
    current.vaults.push(world.backup.vaults[0].clone());
    let mut newer = world.backup.items[0].clone();
    newer.title = "Plus récent".into();
    newer.updated_at = later(50);
    current.items.push(newer);
    let read = world.reread(BackupMode::Archive);
    let plan = read.plan_restore(&existing(&current), Strategy::Replace, later(60));
    assert!(plan.dangling.is_empty());
    let after = apply(&plan, &current);
    assert_eq!(without_file_keys(&after), without_file_keys(&sorted(&world.backup)));
    assert!(plan.conflicts.iter().any(|c| c.reason == ConflictReason::ExistingNewer));
    assert_eq!(plan.delete.len() as u64, plan.summary().deleted);
}

#[test]
fn remplacer_par_une_selection_n_efface_rien() {
    let world = world(10);
    let mut current = world.backup.clone();
    current.revisions.clear();
    current.items[0].title = "Plus récent".into();
    current.items[0].updated_at = later(50);
    let read = world.reread(BackupMode::Selective);
    let plan = read.plan_restore(&existing(&current), Strategy::Replace, later(60));
    assert!(plan.delete.is_empty());
    assert_eq!(plan.items.replace, [world.backup.items[0].clone()]);
    assert_eq!(plan.revisions.create[0].item, current.items[0]);

    let vault = Vault::new("KeyForge 1", NOW);
    let old = VerifiedBackup::from_legacy(vault, vec![note(Id::random(), "Note", "x")], NOW).unwrap();
    let plan = old.plan_restore(&existing(&current), Strategy::Replace, NOW);
    assert_eq!((plan.summary().created, plan.delete.len()), (2, 0));
    assert!(plan.settings.is_none());
}

#[test]
fn ajouter_comme_copies() {
    let world = world(70_000);
    let read = world.reread(BackupMode::Archive);
    // Le coffre contient déjà tout, sauf l'identité et le contact.
    let mut current = world.backup.clone();
    current.identities.clear();
    current.keys.clear();
    current.contacts.clear();
    let plan = read.plan_restore(&existing(&current), Strategy::Copies, NOW);
    assert!(plan.conflicts.is_empty() && plan.skipped.is_empty() && plan.dangling.is_empty());
    assert!(plan.settings.is_none() && plan.delete.is_empty());
    let after = apply(&plan, &current);
    assert_eq!(after.dangling(), current.dangling());
    assert_eq!((after.items.len(), after.vaults.len(), after.files.len()), (10, 4, 2));
    let copies = Backup {
        vaults: plan.vaults.create.clone(),
        items: plan.items.create.clone(),
        revisions: plan.revisions.create.clone(),
        identities: plan.identities.create.clone(),
        keys: plan.keys.create.clone(),
        contacts: plan.contacts.create.clone(),
        projects: plan.projects.create.clone(),
        settings: Settings::new(),
        files: plan.files.create.clone(),
    };
    // Aucun lien des copies vers les originaux, aucun identifiant commun.
    assert!(copies.dangling().is_empty());
    assert!(copies.ids().is_disjoint(&world.backup.ids()));
    assert_eq!(copies.revisions[0].item.id, copies.items[0].id);
    assert_eq!(copies.revisions[0].item.vault, copies.items[0].vault);

    plan.install_files(&read, &world.files, &Tracker::new()).unwrap();
    let (copy, original) = (&copies.files[0], &world.backup.files[0]);
    assert_ne!(copy.key, original.key);
    assert_eq!(world.files.read(copy).unwrap(), world.files.read(original).unwrap());
}

#[test]
fn les_copies_reutilisent_identites_et_contacts() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    let mut current = world.backup.clone();
    let known = Id::random();
    current.identities[0].id = known;
    current.keys[0].identity = known;
    let plan = read.plan_restore(&existing(&current), Strategy::Copies, NOW);
    assert!(
        plan.identities.create.is_empty() && plan.keys.create.is_empty() && plan.contacts.create.is_empty()
    );
    let reference = plan.items.create.iter().find_map(|item| match &item.payload {
        Payload::Identity(reference) => Some(reference.identity),
        _ => None,
    });
    assert_eq!(reference, Some(known));
    assert_eq!(plan.summary().unchanged, 3);
}

#[test]
fn references_pendantes_sans_panique() {
    let mut world = world(10);
    world.backup.vaults.remove(1);
    world.backup.files.clear();
    world.backup.identities.clear();
    let lost = Id::random();
    let mut past = world.backup.revisions[0].clone();
    past.id = Id::random();
    past.item.id = lost;
    world.backup.revisions.push(past);
    let read = world.reread(BackupMode::Archive);
    for strategy in [Strategy::Merge, Strategy::Replace, Strategy::Copies] {
        let plan = read.plan_restore(&Existing::default(), strategy, NOW);
        assert_eq!(plan.items.create.len(), 2);
        assert_eq!(skip_reasons(&plan, RecordKind::Item), [SkipReason::MissingVault; 3]);
        assert_eq!(skip_reasons(&plan, RecordKind::Revision), [SkipReason::MissingItem]);
        assert_eq!(skip_reasons(&plan, RecordKind::KeyMaterial), [SkipReason::MissingIdentity]);
        // Les éléments écartés sont nommés par leur identifiant dans la sauvegarde.
        assert!(plan.skipped.iter().any(|s| s.id == world.backup.items[1].id));
        assert_eq!(plan.dangling.len(), 1);
        assert_eq!(plan.dangling[0].to_kind, RecordKind::File);
        assert_eq!(plan.summary().skipped, 5);
    }
    // Le coffre manquant est en place : les entrées y retournent.
    let mut current = Backup::default();
    current.vaults.push(super::world(1).backup.vaults[1].clone());
    current.vaults[0].id = world.backup.items[1].vault;
    let plan = read.plan_restore(&existing(&current), Strategy::Merge, NOW);
    assert_eq!(plan.items.create.len(), 5);
}

#[test]
fn identifiant_deja_pris_par_autre_chose() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    let (vault, bank) = (&world.backup.vaults[0], &world.backup.items[0]);
    // Un projet du coffre porte l'identifiant d'un coffre de la sauvegarde ; un événement du
    // journal, celui d'une entrée.
    let mut squatter = world.backup.projects[0].clone();
    squatter.id = vault.id;
    let current = Existing {
        records: Backup { projects: vec![squatter], ..Backup::default() },
        other_ids: [bank.id].into(),
        ..Existing::default()
    };
    for strategy in [Strategy::Merge, Strategy::Replace] {
        let plan = read.plan_restore(&current, strategy, NOW);
        assert!(plan.dangling.is_empty());
        let renamed: Vec<_> = plan.conflicts.iter().map(|c| (c.id, c.reason)).collect();
        assert_eq!(renamed, [(vault.id, ConflictReason::IdTaken), (bank.id, ConflictReason::IdTaken)]);
        let after = apply(&plan, &current.records);
        assert!(after.dangling().is_empty());
        assert!(!after.ids().contains(&(RecordKind::Item, bank.id)));
        assert_eq!(after.items.len(), 5);
    }
}

#[test]
fn fichiers_differents_ou_endommages() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    let file = &world.backup.files[0];

    // Même identifiant, autre contenu : les deux restent.
    let mut current = Existing::default();
    current.records.vaults = world.backup.vaults.clone();
    current.records.files = vec![FileRecord { sha256: "00".repeat(32), ..file.clone() }];
    let plan = read.plan_restore(&current, Strategy::Merge, NOW);
    let created = &plan.files.create[0];
    assert_ne!(created.id, file.id);
    assert!(plan.conflicts.iter().any(|c| c.resolution == Resolution::Renamed(created.id)));
    let documents: Vec<_> = plan.items.create.iter().filter_map(crate::references::document_file).collect();
    assert_eq!(documents, [created.id]);

    // Même contenu, exemplaire endommagé : réparé sur place.
    let mut current = existing(&world.backup);
    assert!(read.plan_restore(&current, Strategy::Merge, NOW).blobs.is_empty());
    current.damaged_files.insert(file.id);
    std::fs::write(world.files.dir().join(format!("{}.kfb", file.id)), b"abc").unwrap();
    let plan = read.plan_restore(&current, Strategy::Merge, NOW);
    assert_eq!(plan.summary().replaced, 1);
    plan.install_files(&read, &world.files, &Tracker::new()).unwrap();
    world.files.verify(&plan.files.replace[0]).unwrap();
    plan.rollback_files(&world.files).unwrap();
    assert!(world.files.contains(file.id));

    // Le document du coffre est plus récent et a un autre fichier : l'ancien va dans l'historique,
    // avec le sien.
    let mut current = existing(&world.backup);
    let newer = attach(&world.files, file.vault, b"nouvelle version");
    let id = current.records.items[4].id;
    current.records.items[4] = Item { id, updated_at: later(5), ..document(&newer) };
    current.records.files = vec![newer];
    let plan = read.plan_restore(&current, Strategy::Merge, NOW);
    assert!(plan.items.replace.is_empty() && plan.dangling.is_empty());
    assert_eq!(crate::references::document_file(&plan.revisions.create[0].item), Some(file.id));
    assert_eq!((plan.files.create[0].id, plan.blobs.len()), (file.id, 1));
}

#[test]
fn installation_des_fichiers_tout_ou_rien() {
    let mut world = world(10);
    let vault = world.backup.vaults[0].id;
    let second = attach(&world.files, vault, b"second");
    world.backup.files.push(second.clone());
    let read = world.reread(BackupMode::Complete);
    let plan = read.plan_restore(&Existing::default(), Strategy::Merge, NOW);
    let live = BlobStore::new(world.dir.path().join("live")).unwrap();
    std::fs::write(live.dir().join(format!("{}.kfb", second.id)), b"autre").unwrap();
    assert_eq!(
        plan.install_files(&read, &live, &Tracker::new()),
        Err(RecoveryError::File { id: second.id, reason: FilesError::AlreadyExists })
    );
    assert!(!live.contains(world.backup.files[0].id));
    assert!(live.contains(second.id));
    // Un plan exécuté avec une autre sauvegarde n'installe rien.
    let other = VerifiedBackup::from_legacy(Vault::new("x", NOW), vec![], NOW).unwrap();
    assert!(plan.install_files(&other, &live, &Tracker::new()).is_err());
}

#[test]
fn reglages() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    let mut current = Existing::default();
    current.records.settings.insert("lock_after".into(), 30.into());
    let settings = |strategy| read.plan_restore(&current, strategy, NOW).settings;
    assert_eq!(settings(Strategy::Merge), None);
    assert_eq!(settings(Strategy::Copies), None);
    assert_eq!(settings(Strategy::Replace), Some(world.backup.settings.clone()));
}

/// Restaurer deux fois une sauvegarde piégée, pleine de contacts et d'identités : la borne,
/// large, ne sert qu'à voir un algorithme devenu quadratique.
#[test]
fn beaucoup_d_elements_deja_presents() {
    const COUNT: usize = 20_000;
    let numbered = |i: usize| format!("AAAA-{i}");
    let identities = (0..COUNT).map(|i| Identity { fingerprint: numbered(i), ..identity("a", 1).0 });
    let contacts = (0..COUNT).map(|i| Contact { fingerprint: numbered(i), ..contact("a", 1) });
    let (identities, contacts) = (identities.collect(), contacts.collect());
    let mut world = world(10);
    world.backup = Backup { vaults: vec![Vault::new("V", NOW)], identities, contacts, ..Backup::default() };
    let read = world.reread(BackupMode::Complete);
    let start = std::time::Instant::now();
    let plan = read.plan_restore(&existing(&world.backup), Strategy::Copies, NOW);
    assert!(start.elapsed() < std::time::Duration::from_secs(3), "{:?}", start.elapsed());
    assert_eq!(plan.skipped.len(), 2 * COUNT);
    assert!(plan.skipped.iter().all(|skipped| skipped.reason == SkipReason::AlreadyPresent));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Quel que soit le mélange de dates et d'absences : rien d'existant n'est perdu en
    /// fusionnant, tout reste relié, et recommencer ne change plus rien.
    #[test]
    fn fusionner_ne_perd_rien(changes in proptest::collection::vec((0u8..4, 0u64..3), 8)) {
        let base: Vec<Item> = {
            let vault = Vault::new("V", NOW).id;
            (0..8).map(|i| login(vault, &format!("n{i}"), "u", "p", "")).collect()
        };
        let mut vault = Vault::new("V", NOW);
        vault.id = base[0].vault;
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        for (item, (presence, age)) in base.iter().zip(&changes) {
            if presence & 1 == 0 {
                ours.push(Item { title: "le nôtre".into(), updated_at: Millis(NOW.0 - 1), ..item.clone() });
            }
            if presence & 2 == 0 {
                theirs.push(Item { updated_at: Millis(NOW.0 - age), ..item.clone() });
            }
        }
        let read = VerifiedBackup::from_legacy(vault.clone(), theirs.clone(), NOW).unwrap();
        let before = Backup { vaults: vec![vault], items: ours, ..Backup::default() };
        let plan = read.plan_restore(&existing(&before), Strategy::Merge, NOW);
        let after = apply(&plan, &before);
        prop_assert!(after.dangling().is_empty());
        let versions: Vec<&Item> =
            after.items.iter().chain(after.revisions.iter().map(|r| &r.item)).collect();
        prop_assert!(before.items.iter().all(|item| versions.contains(&item)));
        for item in &theirs {
            let kept = after.items.iter().find(|i| i.id == item.id).unwrap();
            prop_assert!(kept.updated_at >= item.updated_at);
        }
        prop_assert!(read.plan_restore(&existing(&after), Strategy::Merge, NOW).is_empty());

        let copies = read.plan_restore(&existing(&before), Strategy::Copies, NOW);
        prop_assert_eq!(copies.items.create.len(), theirs.len());
        prop_assert!(apply(&copies, &before).dangling().is_empty());
    }
}
