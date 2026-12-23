use super::{
    BlobInstall, Changes, Conflict, ConflictReason, Existing, Resolution, RestorePlan, SkipReason, Skipped,
    Strategy,
};
use crate::backup::Backup;
use crate::references::{IdMap, Linked, document_file, find_dangling};
use keyforge_crypto::SymmetricKey;
use keyforge_domain::{
    BackupMode, ContactStatus, FileRecord, Id, Identity, IdentityStatus, IdentityType, Item, Millis, Record,
    RecordKind, Revision, SecretBytes,
};
use std::collections::{HashMap, HashSet};

/// Ce que l'on fait d'un élément qui diffère de celui en place.
enum Verdict {
    Replace,
    Keep,
}

/// Le sort d'un élément de la sauvegarde.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Created,
    Replaced,
    Identical,
    Kept,
}

/// Le carnet du calcul : ce qui est écarté, ce qui est contredit, ce qui reste en place.
struct Journal {
    /// Nouvel identifiant vers celui de la sauvegarde.
    origins: IdMap,
    skipped: Vec<Skipped>,
    conflicts: Vec<Conflict>,
    /// Les enregistrements du coffre que la sauvegarde connaît et qui restent en place.
    kept: HashSet<(RecordKind, Id)>,
}

impl Journal {
    fn origin(&self, id: Id) -> Id {
        self.origins.get(&id).copied().unwrap_or(id)
    }

    fn skip(&mut self, kind: RecordKind, id: Id, reason: SkipReason) {
        self.skipped.push(Skipped { kind, id: self.origin(id), reason });
    }

    fn conflict(&mut self, kind: RecordKind, id: Id, reason: ConflictReason, resolution: Resolution) {
        self.conflicts.push(Conflict { kind, id: self.origin(id), reason, resolution });
    }

    /// Range un élément à côté de celui en place, s'il y en a un. `verdict` n'est consulté que
    /// s'ils diffèrent.
    fn place<T: Record + PartialEq>(
        &mut self,
        old: Option<&T>,
        new: T,
        changes: &mut Changes<T>,
        verdict: impl FnOnce(&T, &T) -> (ConflictReason, Verdict),
    ) -> Outcome {
        let id = new.id();
        let Some(old) = old else {
            changes.create.push(new);
            return Outcome::Created;
        };
        if *old == new {
            self.kept.insert((T::KIND, id));
            self.skip(T::KIND, id, SkipReason::Identical);
            return Outcome::Identical;
        }
        match verdict(old, &new) {
            (reason, Verdict::Replace) => {
                self.conflict(T::KIND, id, reason, Resolution::Replaced);
                changes.replace.push(new);
                Outcome::Replaced
            }
            (reason, Verdict::Keep) => {
                self.kept.insert((T::KIND, id));
                self.conflict(T::KIND, id, reason, Resolution::ExistingKept);
                self.skip(T::KIND, id, SkipReason::ExistingKept);
                Outcome::Kept
            }
        }
    }
}

pub(super) fn plan(
    backup: &Backup,
    mode: BackupMode,
    existing: &Existing,
    strategy: Strategy,
    now: Millis,
) -> RestorePlan {
    // La sauvegarde fait foi pour tout le coffre : ce qu'elle ignore disparaît.
    let resets = strategy == Strategy::Replace && mode != BackupMode::Selective;
    let mut incoming = backup.clone();
    let mut journal =
        Journal { origins: IdMap::new(), skipped: Vec::new(), conflicts: Vec::new(), kept: HashSet::new() };
    rename(&mut incoming, existing, strategy, &mut journal);

    let current = &existing.records;
    let force = strategy == Strategy::Replace;
    let by_date = |old: Millis, new: Millis| {
        let (reason, verdict) = match new.cmp(&old) {
            core::cmp::Ordering::Greater => (ConflictReason::BackupNewer, Verdict::Replace),
            core::cmp::Ordering::Less => (ConflictReason::ExistingNewer, Verdict::Keep),
            core::cmp::Ordering::Equal => (ConflictReason::Undated, Verdict::Keep),
        };
        (reason, if force { Verdict::Replace } else { verdict })
    };

    let mut vaults = Changes::default();
    let current_vaults = index(&current.vaults);
    for vault in incoming.vaults {
        let old = current_vaults.get(&vault.id).copied();
        journal.place(old, vault, &mut vaults, |old, new| by_date(old.updated_at, new.updated_at));
    }
    let mut usable_vaults: HashSet<Id> = vaults.iter().map(|vault| vault.id).collect();
    usable_vaults.extend(
        current
            .vaults
            .iter()
            .map(|v| v.id)
            .filter(|id| !resets || journal.kept.contains(&(RecordKind::Vault, *id))),
    );

    let current_items = index(&current.items);
    // Les entrées remplacées, à ranger parmi les versions une fois connu leur coffre ; et celles
    // de la sauvegarde qui perdent contre celles en place.
    let mut replaced: Vec<&Item> = Vec::new();
    let mut beaten: Vec<Item> = Vec::new();
    let mut items: Changes<Item> = Changes::default();
    let mut revisions: Changes<Revision> = Changes::default();
    // Les fichiers que la sauvegarde rattache à quelque chose.
    let mut attached: HashSet<Id> = HashSet::new();
    attached.extend(incoming.items.iter().filter_map(document_file));
    attached.extend(incoming.revisions.iter().filter_map(|revision| document_file(&revision.item)));
    for item in incoming.items {
        let id = item.id;
        if !usable_vaults.contains(&item.vault) {
            journal.skip(RecordKind::Item, id, SkipReason::MissingVault);
            continue;
        }
        let old = current_items.get(&id).copied();
        // Un favori ou une mise à la corbeille ne fait pas une version : elle chasserait un ancien
        // mot de passe d'un historique plein.
        let other = old.filter(|old| !same_content(old, &item));
        beaten.extend(other.filter(|old| !force && item.updated_at <= old.updated_at).map(|_| item.clone()));
        let outcome =
            journal.place(old, item, &mut items, |old, new| by_date(old.updated_at, new.updated_at));
        if let (Outcome::Replaced, Some(old), false) = (outcome, other, resets) {
            replaced.push(old);
        }
    }

    // Où se trouvera chaque entrée une fois la restauration faite.
    let mut item_vaults: HashMap<Id, Id> = HashMap::new();
    let mut needed_files: HashSet<Id> = HashSet::new();
    let surviving =
        current.items.iter().filter(|item| !resets || journal.kept.contains(&(RecordKind::Item, item.id)));
    for item in surviving.chain(items.iter()) {
        item_vaults.insert(item.id, item.vault);
        needed_files.extend(document_file(item));
    }

    // Une version vit dans le même coffre que son entrée : la base refuse le contraire. Si
    // l'entrée change de coffre, ou en a changé depuis la sauvegarde, son histoire la suit.
    let beside = |item: &Item| {
        let vault = item_vaults.get(&item.id).copied().unwrap_or(item.vault);
        Item { vault, ..item.clone() }
    };
    let mut last_replaced: HashMap<Id, Millis> = HashMap::new();
    for revision in current.revisions.iter().chain(&incoming.revisions) {
        let last = last_replaced.entry(revision.item.id).or_default();
        *last = revision.replaced_at.max(*last);
    }
    for item in replaced {
        // Toujours la plus récente, même si l'horloge a reculé : l'historique est borné, et
        // c'est la plus ancienne version qu'il oublie.
        let after = last_replaced.get(&item.id).map_or(0, |last| last.0.saturating_add(1));
        let replaced_at = Millis(now.0.max(after));
        revisions.create.push(Revision { id: Id::random(), item: beside(item), replaced_at });
    }
    if !beaten.is_empty() {
        let mut past: HashMap<Id, Vec<&Item>> = HashMap::new();
        for revision in current.revisions.iter().chain(&incoming.revisions) {
            past.entry(revision.item.id).or_default().push(&revision.item);
        }
        // Déjà dans l'historique : la même restauration, refaite, n'y ajoute rien.
        beaten.retain(|item| {
            !past.get(&item.id).is_some_and(|past| past.iter().any(|old| same_content(old, item)))
        });
        // À sa date : dans un historique plein, elle ne chasse que plus ancien qu'elle.
        revisions.create.extend(beaten.iter().map(|item| Revision {
            id: Id::random(),
            item: beside(item),
            replaced_at: item.updated_at,
        }));
    }
    let current_revisions = index(&current.revisions);
    for revision in incoming.revisions {
        if !item_vaults.contains_key(&revision.item.id) {
            journal.skip(RecordKind::Revision, revision.id, SkipReason::MissingItem);
            continue;
        }
        let revision = Revision { item: beside(&revision.item), ..revision };
        // Comparée telle qu'elle sera une fois son entrée en place.
        let old = current_revisions
            .get(&revision.id)
            .map(|old| Revision { item: beside(&old.item), ..(*old).clone() });
        let verdict = if force { Verdict::Replace } else { Verdict::Keep };
        journal.place(old.as_ref(), revision, &mut revisions, |_, _| (ConflictReason::Undated, verdict));
    }
    // Les versions du coffre qui restent comptent aussi : leur fichier ne doit ni être effacé,
    // ni être oublié s'il est à réparer.
    let kept_revisions = current
        .revisions
        .iter()
        .filter(|revision| !resets || journal.kept.contains(&(RecordKind::Revision, revision.id)));
    needed_files
        .extend(kept_revisions.chain(revisions.iter()).filter_map(|revision| document_file(&revision.item)));

    let mut identities = Changes::default();
    // Les clés que peut recevoir chaque identité ; `None` : toutes.
    let mut accepted_keys: HashMap<Id, Option<HashSet<Id>>> = HashMap::new();
    if !resets {
        accepted_keys
            .extend(current.identities.iter().map(|identity| (identity.id, Some(key_ids(identity)))));
    }
    let current_identities = index(&current.identities);
    for identity in incoming.identities {
        let id = identity.id;
        let old = current_identities.get(&id).copied();
        let (identity, verdict) = match old {
            Some(old) if !force => merge_identity(old, identity),
            _ => (identity, (ConflictReason::Undated, Verdict::Replace)),
        };
        let same_keys = old.is_some_and(|old| old.public_keys == identity.public_keys);
        let accepted = match journal.place(old, identity, &mut identities, |_, _| verdict) {
            Outcome::Created => None,
            Outcome::Replaced if force => None,
            // L'identité en place a d'autres clés publiques : les clés privées de la
            // sauvegarde ne lui vont pas.
            Outcome::Kept if !same_keys => Some(HashSet::new()),
            _ => old.map(key_ids),
        };
        accepted_keys.insert(id, accepted);
    }

    let mut keys = Changes::default();
    let current_keys = index(&current.keys);
    for key in incoming.keys {
        match accepted_keys.get(&key.identity) {
            None => journal.skip(RecordKind::KeyMaterial, key.id, SkipReason::MissingIdentity),
            Some(Some(accepted)) if !accepted.contains(&key.id) => {
                journal.skip(RecordKind::KeyMaterial, key.id, SkipReason::ExistingKept);
            }
            Some(_) => {
                let old = current_keys.get(&key.id).copied();
                // Une clé Brocolis avance avec l'usage : en fusionnant, celle en place est la
                // bonne.
                let verdict = if force { Verdict::Replace } else { Verdict::Keep };
                journal.place(old, key, &mut keys, |_, _| (ConflictReason::Undated, verdict));
            }
        }
    }

    let mut contacts = Changes::default();
    let current_contacts = index(&current.contacts);
    for contact in incoming.contacts {
        let old = current_contacts.get(&contact.id).copied();
        journal.place(old, contact, &mut contacts, |old, new| {
            let revived = old.status == ContactStatus::Revoked && new.status != ContactStatus::Revoked;
            if revived && !force {
                (ConflictReason::Revoked, Verdict::Keep)
            } else {
                by_date(old.updated_at, new.updated_at)
            }
        });
    }

    let mut projects = Changes::default();
    let current_projects = index(&current.projects);
    for project in incoming.projects {
        let old = current_projects.get(&project.id).copied();
        journal.place(old, project, &mut projects, |old, new| by_date(old.updated_at, new.updated_at));
    }

    let mut files = Changes::default();
    let mut blobs = Vec::new();
    let staged = index(&backup.files);
    let current_files = index(&current.files);
    let moved_files: HashSet<Id> = items.iter().filter_map(document_file).collect();
    for mut file in incoming.files {
        let id = file.id;
        if !usable_vaults.contains(&file.vault) {
            journal.skip(RecordKind::File, id, SkipReason::MissingVault);
            continue;
        }
        // Le document de la sauvegarde a perdu contre celui du coffre, qui a un autre fichier.
        if attached.contains(&id) && !needed_files.contains(&id) {
            journal.skip(RecordKind::File, id, SkipReason::ExistingKept);
            continue;
        }
        let Some(source) = staged.get(&journal.origin(id)).copied() else { continue };
        if source.id != id {
            // Un autre identifiant est un autre chiffré : il lui faut sa propre clé.
            file.key = SecretBytes::from(SymmetricKey::random().expose().as_slice());
        }
        let old = current_files.get(&id).copied();
        let damaged = old.is_some() && existing.damaged_files.contains(&id);
        if let Some(old) = old {
            // Même contenu (vérifié par `rename`) : nom et coffre viennent de la sauvegarde si
            // son document l'emporte, sinon rien ne change.
            if !force && !moved_files.contains(&id) {
                file = FileRecord { key: file.key, ..old.clone() };
            }
            if !damaged {
                file.key = old.key.clone();
            }
        }
        if old.is_none() || damaged {
            blobs.push(BlobInstall { source: source.clone(), target: file.clone(), repair: damaged });
        }
        let reason = if damaged { ConflictReason::Damaged } else { ConflictReason::Undated };
        journal.place(old, file, &mut files, |_, _| (reason, Verdict::Replace));
    }

    let settings = match strategy {
        Strategy::Merge if current.settings.is_empty() => Some(incoming.settings),
        Strategy::Replace if current.settings != incoming.settings => Some(incoming.settings),
        _ => None,
    }
    .filter(|settings| !settings.is_empty());

    let mut present = current.ids();
    if resets {
        present.retain(|record| journal.kept.contains(record));
    }
    present.extend(ids(&vaults));
    present.extend(ids(&items));
    present.extend(ids(&identities));
    present.extend(ids(&keys));
    present.extend(ids(&projects));
    present.extend(ids(&files));
    let resolves = |kind, id| present.contains(&(kind, id));
    let mut dangling = Vec::new();
    find_dangling(items.iter(), &resolves, &mut dangling);
    find_dangling(revisions.iter(), &resolves, &mut dangling);
    find_dangling(identities.iter(), &resolves, &mut dangling);
    find_dangling(keys.iter(), &resolves, &mut dangling);
    find_dangling(files.iter(), &resolves, &mut dangling);

    let mut delete = Vec::new();
    if resets {
        present.extend(ids(&revisions));
        present.extend(ids(&contacts));
        delete.extend(current.ids().into_iter().filter(|(kind, id)| {
            // Un fichier que cite encore un élément gardé ne s'efface pas : sans sa clé, il
            // serait illisible à jamais.
            let cited = *kind == RecordKind::File && needed_files.contains(id);
            !cited && !present.contains(&(*kind, *id))
        }));
        delete.sort_unstable();
    }

    RestorePlan {
        strategy,
        vaults,
        items,
        revisions,
        identities,
        keys,
        contacts,
        projects,
        files,
        settings,
        delete,
        blobs,
        skipped: journal.skipped,
        conflicts: journal.conflicts,
        dangling,
    }
}

/// Vrai si seuls le coffre, l'état (favori, archive, corbeille) et les dates diffèrent.
fn same_content(a: &Item, b: &Item) -> bool {
    a.title == b.title
        && a.payload == b.payload
        && a.notes == b.notes
        && a.tags == b.tags
        && a.folder == b.folder
        && a.fields == b.fields
        && a.expires_at == b.expires_at
}

fn index<T: Record>(records: &[T]) -> HashMap<Id, &T> {
    records.iter().map(|record| (record.id(), record)).collect()
}

fn ids<T: Record>(changes: &Changes<T>) -> impl Iterator<Item = (RecordKind, Id)> {
    changes.iter().map(|record| (T::KIND, record.id()))
}

fn key_ids(identity: &Identity) -> HashSet<Id> {
    identity.private_keys.iter().copied().collect()
}

/// Vrai pour deux exemplaires d'une même identité. Ses clés publiques ne suffisent pas à le
/// dire : le paquet d'une identité Brocolis change à chaque renouvellement de ses clés
/// pré-signées, son empreinte jamais.
fn same_identity(a: &Identity, b: &Identity) -> bool {
    a.identity_type == b.identity_type && a.fingerprint == b.fingerprint
}

/// Une identité ne change pas, sauf d'état, et seulement dans un sens : en service, remplacée,
/// révoquée. Seul un état plus avancé vient de la sauvegarde.
fn merge_identity(old: &Identity, new: Identity) -> (Identity, (ConflictReason, Verdict)) {
    let rank = |status: &IdentityStatus| match status {
        IdentityStatus::Active => 0u8,
        IdentityStatus::Rotated { .. } => 1,
        IdentityStatus::Revoked { .. } => 2,
    };
    if same_identity(old, &new) && rank(&new.status) > rank(&old.status) {
        let merged = Identity { status: new.status, ..old.clone() };
        (merged, (ConflictReason::BackupNewer, Verdict::Replace))
    } else {
        (new, (ConflictReason::Undated, Verdict::Keep))
    }
}

/// Donne à chaque élément de la sauvegarde l'identifiant qu'il aura dans le coffre, et réécrit
/// toutes les références. Retire les identités et contacts déjà présents sous un autre
/// identifiant ; ce qui les désignait désigne désormais ceux du coffre.
fn rename(incoming: &mut Backup, existing: &Existing, strategy: Strategy, journal: &mut Journal) {
    let current = &existing.records;
    let taken: HashMap<Id, RecordKind> = current.ids().into_iter().map(|(kind, id)| (id, kind)).collect();
    let mut map = IdMap::new();

    if strategy != Strategy::Replace {
        // En fusionnant, un élément connu sous le même identifiant se compare à lui, plus loin.
        let merges = |kind, id| strategy == Strategy::Merge && taken.get(&id) == Some(&kind);
        // Indexés : une sauvegarde piégée peut en contenir des centaines de milliers.
        let known_contacts: HashSet<&str> =
            current.contacts.iter().map(|known| known.fingerprint.as_str()).collect();
        let mut known_identities: HashMap<(IdentityType, &str), Id> = HashMap::new();
        for known in &current.identities {
            known_identities.entry((known.identity_type, &known.fingerprint)).or_insert(known.id);
        }
        // Un contact remis à neuf sous un autre identifiant effacerait une révocation. Son
        // empreinte le reconnaît même si son paquet a été renouvelé depuis.
        incoming.contacts.retain(|contact| {
            let present = !merges(RecordKind::Contact, contact.id)
                && known_contacts.contains(contact.fingerprint.as_str());
            if present {
                journal.skip(RecordKind::Contact, contact.id, SkipReason::AlreadyPresent);
            }
            !present
        });
        // Deux exemplaires d'une même clé privée ne doivent pas vivre côte à côte.
        incoming.identities.retain(|identity| {
            let twin = (!merges(RecordKind::Identity, identity.id))
                .then(|| known_identities.get(&(identity.identity_type, identity.fingerprint.as_str())))
                .flatten();
            if let Some(twin) = twin {
                map.insert(identity.id, *twin);
                journal.skip(RecordKind::Identity, identity.id, SkipReason::AlreadyPresent);
            }
            twin.is_none()
        });
        incoming.keys.retain(|key| {
            let reused = map.contains_key(&key.identity);
            if reused {
                journal.skip(RecordKind::KeyMaterial, key.id, SkipReason::AlreadyPresent);
            }
            !reused
        });
    }

    let known_files = index(&current.files);
    let content = |file: &FileRecord| (file.size, file.sha256.clone());
    let other_content: HashSet<Id> = incoming
        .files
        .iter()
        .filter(|file| known_files.get(&file.id).is_some_and(|known| content(known) != content(file)))
        .map(|file| file.id)
        .collect();

    // Trié : le plan ne dépend pas de l'ordre de parcours.
    let mut records: Vec<(RecordKind, Id)> = incoming.ids().into_iter().collect();
    records.sort_unstable();
    for (kind, id) in records {
        let reason = if existing.other_ids.contains(&id) || taken.get(&id).is_some_and(|k| *k != kind) {
            Some(ConflictReason::IdTaken)
        } else if kind == RecordKind::File && other_content.contains(&id) {
            Some(ConflictReason::Undated)
        } else {
            None
        };
        if strategy != Strategy::Copies && reason.is_none() {
            continue;
        }
        let new = Id::random();
        if let (Some(reason), true) = (reason, strategy != Strategy::Copies) {
            journal.conflict(kind, id, reason, Resolution::Renamed(new));
        }
        map.insert(id, new);
        journal.origins.insert(new, id);
    }

    incoming.vaults.iter_mut().for_each(|record| record.remap(&map));
    incoming.items.iter_mut().for_each(|record| record.remap(&map));
    incoming.revisions.iter_mut().for_each(|record| record.remap(&map));
    incoming.identities.iter_mut().for_each(|record| record.remap(&map));
    incoming.keys.iter_mut().for_each(|record| record.remap(&map));
    incoming.contacts.iter_mut().for_each(|record| record.remap(&map));
    incoming.projects.iter_mut().for_each(|record| record.remap(&map));
    incoming.files.iter_mut().for_each(|record| record.remap(&map));
}
