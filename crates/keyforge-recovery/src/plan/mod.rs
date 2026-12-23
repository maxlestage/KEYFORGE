//! Le plan d'une restauration : ce qu'elle changerait, sans rien changer.

mod compute;

use crate::backup::{Backup, Settings, count};
use crate::{Dangling, RecoveryError, Result, VerifiedBackup};
use keyforge_domain::{
    Contact, FileRecord, Id, Identity, Item, KeyMaterial, Millis, Project, Record, RecordKind, Revision,
    Vault,
};
use keyforge_files::{BlobStore, FilesError, OnExisting, Step, Tracker};
use std::collections::HashSet;

/// Comment restaurer dans un coffre qui contient déjà quelque chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// Réunir : la version la plus récente gagne, l'autre devient une version passée de
    /// l'entrée, qu'elle vienne d'ici ou de la sauvegarde. Rien n'est effacé ; à date égale, ce
    /// qui est en place reste.
    Merge,
    /// Remettre dans l'état de la sauvegarde. Pour une sauvegarde complète ou une archive,
    /// tout ce qu'elle ne contient pas est effacé, historique compris (voir
    /// [`RestorePlan::delete`]) ; une sauvegarde sélective ne remplace que ce qu'elle contient
    /// et n'efface rien.
    Replace,
    /// Tout ajouter à côté, sous des identifiants neufs. Une identité ou un contact déjà
    /// présent (même empreinte) n'est pas dédoublé : les copies y renvoient.
    Copies,
}

/// Ce que le coffre contient au moment de restaurer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Existing {
    /// Les enregistrements, historique et réglages compris.
    pub records: Backup,
    /// Les identifiants des enregistrements que [`Backup`] ne porte pas (journal, sessions,
    /// traces de sauvegarde, réglages) : aucun élément restauré ne prendra leur place.
    pub other_ids: HashSet<Id>,
    /// Les fichiers dont l'exemplaire du disque est absent ou endommagé
    /// ([`BlobStore::verify`]) : la sauvegarde les répare.
    pub damaged_files: HashSet<Id>,
}

/// Les changements d'un type d'enregistrement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes<T> {
    /// À créer.
    pub create: Vec<T>,
    /// À écrire à la place de l'enregistrement de même identifiant.
    pub replace: Vec<T>,
}

impl<T> Default for Changes<T> {
    fn default() -> Self {
        Changes { create: Vec::new(), replace: Vec::new() }
    }
}

impl<T> Changes<T> {
    /// Tout ce qui est à écrire.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.create.iter().chain(&self.replace)
    }
}

/// Un fichier à ranger avant d'écrire les enregistrements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlobInstall {
    /// Le fichier dans la sauvegarde ouverte.
    pub source: FileRecord,
    /// Le fichier dans le coffre : l'enregistrement que le plan crée ou remplace.
    pub target: FileRecord,
    /// Vrai s'il répare un fichier endommagé, dont il prend la place.
    pub repair: bool,
}

/// Pourquoi un élément de la sauvegarde n'est pas écrit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SkipReason {
    /// Le coffre contient déjà exactement cet élément.
    Identical,
    /// Le coffre contient déjà cette identité ou ce contact, sous un autre identifiant.
    AlreadyPresent,
    /// Le coffre contient une autre version, gardée ; voir [`RestorePlan::conflicts`].
    ExistingKept,
    /// Son coffre n'est ni dans la sauvegarde, ni en place.
    MissingVault,
    /// L'entrée dont c'est une version passée n'existe nulle part.
    MissingItem,
    /// L'identité dont c'est la clé n'existe nulle part.
    MissingIdentity,
}

/// Un élément de la sauvegarde qui n'est pas écrit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Skipped {
    /// Son type.
    pub kind: RecordKind,
    /// Son identifiant dans la sauvegarde.
    pub id: Id,
    /// La raison.
    pub reason: SkipReason,
}

/// En quoi un élément de la sauvegarde contredit le coffre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConflictReason {
    /// Celui de la sauvegarde est plus récent.
    BackupNewer,
    /// Celui du coffre est plus récent.
    ExistingNewer,
    /// Ils diffèrent sans qu'une date les départage.
    Undated,
    /// Celui du coffre a été révoqué : le fusionner ne le remet pas en service.
    Revoked,
    /// L'identifiant désigne autre chose dans le coffre.
    IdTaken,
    /// L'exemplaire du coffre est absent ou endommagé.
    Damaged,
}

/// Ce que le plan fait d'un conflit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resolution {
    /// Le coffre garde le sien.
    ExistingKept,
    /// Celui de la sauvegarde prend sa place.
    Replaced,
    /// Les deux restent ; celui de la sauvegarde reçoit cet identifiant.
    Renamed(Id),
}

/// Une contradiction entre la sauvegarde et le coffre, et ce que le plan en fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Conflict {
    /// Le type de l'élément de la sauvegarde.
    pub kind: RecordKind,
    /// Son identifiant dans la sauvegarde.
    pub id: Id,
    /// Le désaccord.
    pub reason: ConflictReason,
    /// La décision.
    pub resolution: Resolution,
}

/// Les totaux d'un plan, à montrer avant de confirmer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanSummary {
    /// Les enregistrements créés (versions passées comprises).
    pub created: u64,
    /// Les enregistrements remplacés.
    pub replaced: u64,
    /// Les enregistrements effacés.
    pub deleted: u64,
    /// Les éléments déjà en place.
    pub unchanged: u64,
    /// Les éléments écartés pour une autre raison.
    pub skipped: u64,
    /// Les conflits, quelle que soit leur issue.
    pub conflicts: u64,
}

/// Ce qu'une restauration changerait.
///
/// À exécuter dans cet ordre :
///
/// 1. [`BlobStore::sweep`] : le chiffré d'un document effacé depuis l'ouverture est encore
///    là, et ferait refuser le même fichier venu de la sauvegarde ;
/// 2. [`RestorePlan::install_files`] ;
/// 3. en **une** transaction, [`RestorePlan::write_records`], puis `settings` ;
/// 4. relire, puis [`BlobStore::sweep`] : les fichiers des enregistrements effacés sont
///    devenus orphelins.
///
/// Si la transaction échoue, voir [`RestorePlan::rollback_files`]. Le plan vaut pour le
/// contenu dont il a été tiré : si le coffre a changé entre l'aperçu et l'accord de
/// l'utilisateur, le recalculer.
#[derive(Clone, Debug, PartialEq)]
pub struct RestorePlan {
    /// La stratégie choisie.
    pub strategy: Strategy,
    /// Les coffres.
    pub vaults: Changes<Vault>,
    /// Les entrées.
    pub items: Changes<Item>,
    /// Les versions passées : celles de la sauvegarde, celles que le plan remplace, et, en
    /// fusionnant, celles de la sauvegarde qui perdent contre l'entrée en place.
    pub revisions: Changes<Revision>,
    /// Les identités.
    pub identities: Changes<Identity>,
    /// Les clés privées.
    pub keys: Changes<KeyMaterial>,
    /// Les contacts.
    pub contacts: Changes<Contact>,
    /// Les projets.
    pub projects: Changes<Project>,
    /// Les fichiers.
    pub files: Changes<FileRecord>,
    /// Les réglages à appliquer, s'ils changent.
    pub settings: Option<Settings>,
    /// Les enregistrements du coffre à effacer (seulement [`Strategy::Replace`]).
    pub delete: Vec<(RecordKind, Id)>,
    /// Les fichiers chiffrés à ranger d'abord.
    pub blobs: Vec<BlobInstall>,
    /// Les éléments de la sauvegarde qui ne sont pas écrits.
    pub skipped: Vec<Skipped>,
    /// Les contradictions, et leur issue.
    pub conflicts: Vec<Conflict>,
    /// Les références des éléments écrits vers un élément qui n'existera pas (un document dont
    /// le fichier manque…).
    pub dangling: Vec<Dangling>,
}

/// Là où [`RestorePlan::write_records`] écrit : une transaction ouverte sur le coffre. Les
/// deux méthodes sont celles de la transaction de `keyforge-vault`, que cette crate ne connaît
/// pas.
pub trait RestoreTarget {
    /// L'erreur de la transaction.
    type Error;
    /// Écrit un enregistrement, à la place de celui de même identifiant s'il existe.
    fn put<T: Record>(&mut self, record: &T) -> core::result::Result<(), Self::Error>;
    /// Retire un enregistrement et ce qui en dépend. Sans effet s'il n'existe déjà plus.
    fn remove<T: Record>(&mut self, id: Id) -> core::result::Result<(), Self::Error>;
}

impl VerifiedBackup {
    /// Calcule ce que restaurer cette sauvegarde changerait. N'écrit rien ; `now` date les
    /// versions remplacées.
    pub fn plan_restore(&self, existing: &Existing, strategy: Strategy, now: Millis) -> RestorePlan {
        compute::plan(self.contents(), self.manifest().mode, existing, strategy, now)
    }
}

impl RestorePlan {
    /// Vrai si restaurer ne changerait rien.
    pub fn is_empty(&self) -> bool {
        let summary = self.summary();
        summary.created == 0 && summary.replaced == 0 && summary.deleted == 0 && self.settings.is_none()
    }

    /// Les totaux.
    pub fn summary(&self) -> PlanSummary {
        let (mut created, mut replaced) = (0usize, 0usize);
        let mut add = |(create, replace): (usize, usize)| {
            created = created.saturating_add(create);
            replaced = replaced.saturating_add(replace);
        };
        add(sizes(&self.vaults));
        add(sizes(&self.items));
        add(sizes(&self.revisions));
        add(sizes(&self.identities));
        add(sizes(&self.keys));
        add(sizes(&self.contacts));
        add(sizes(&self.projects));
        add(sizes(&self.files));
        let unchanged = self
            .skipped
            .iter()
            .filter(|s| matches!(s.reason, SkipReason::Identical | SkipReason::AlreadyPresent))
            .count();
        PlanSummary {
            created: count(created),
            replaced: count(replaced),
            deleted: count(self.delete.len()),
            unchanged: count(unchanged),
            skipped: count(self.skipped.len().saturating_sub(unchanged)),
            conflicts: count(self.conflicts.len()),
        }
    }

    /// Range dans `live` les fichiers que ce plan crée ou répare. `backup` est la sauvegarde
    /// dont vient le plan ; elle n'est pas modifiée. En cas d'erreur, ce qui a été rangé est
    /// retiré. `tracker` la suit ([`Step::Installing`]) et peut l'arrêter.
    pub fn install_files(&self, backup: &VerifiedBackup, live: &BlobStore, tracker: &Tracker) -> Result<()> {
        let sizes = self.blobs.iter().map(|blob| blob.source.size);
        tracker.begin(Step::Installing, sizes.fold(0, u64::saturating_add))?;
        for (done, blob) in self.blobs.iter().enumerate() {
            let on_existing = if blob.repair { OnExisting::Replace } else { OnExisting::Refuse };
            let installed = backup
                .staged_files()
                .ok_or(FilesError::Missing)
                .and_then(|staged| live.install(staged, &blob.source, &blob.target, on_existing, tracker));
            if let Err(reason) = installed {
                // L'erreur utile est la première ; un reste éventuel est un orphelin, balayé plus tard.
                let _ = remove(self.blobs.iter().take(done), live);
                return Err(match reason {
                    FilesError::Cancelled => RecoveryError::Cancelled,
                    reason => RecoveryError::File { id: blob.source.id, reason },
                });
            }
        }
        Ok(())
    }

    /// Écrit et efface tous les enregistrements du plan (tout sauf `settings`), dans le seul
    /// ordre qu'un coffre accepte. À appeler dans une transaction : une erreur laisse `target`
    /// à moitié écrit.
    pub fn write_records<T: RestoreTarget>(&self, target: &mut T) -> core::result::Result<(), T::Error> {
        // Les nouveaux coffres d'abord : le dernier coffre en place ne peut pas être effacé.
        self.vaults.iter().try_for_each(|record| target.put(record))?;
        self.files.iter().try_for_each(|record| target.put(record))?;
        // Puis les entrées, avant tout effacement : un fichier n'est effaçable qu'une fois son
        // entrée remplacée, et une entrée qui change de coffre doit avoir quitté l'ancien.
        self.items.iter().try_for_each(|record| target.put(record))?;
        for (kind, id) in &self.delete {
            match kind {
                RecordKind::Vault => target.remove::<Vault>(*id)?,
                RecordKind::Item => target.remove::<Item>(*id)?,
                RecordKind::Revision => target.remove::<Revision>(*id)?,
                RecordKind::Identity => target.remove::<Identity>(*id)?,
                RecordKind::KeyMaterial => target.remove::<KeyMaterial>(*id)?,
                RecordKind::Contact => target.remove::<Contact>(*id)?,
                RecordKind::File => target.remove::<FileRecord>(*id)?,
                RecordKind::Project => target.remove::<Project>(*id)?,
                // Une sauvegarde ne les porte pas comme enregistrements : un plan ne les efface
                // jamais. Les réglages, eux, sont dans `settings`.
                RecordKind::ShareSession
                | RecordKind::Event
                | RecordKind::Backup
                | RecordKind::Settings
                | RecordKind::Sync
                | RecordKind::Message => {}
            }
        }
        // Les versions après l'effacement des autres : l'historique est borné, et celles qui
        // partent prendraient la place de celles qui arrivent.
        self.revisions.iter().try_for_each(|record| target.put(record))?;
        self.identities.iter().try_for_each(|record| target.put(record))?;
        self.keys.iter().try_for_each(|record| target.put(record))?;
        self.contacts.iter().try_for_each(|record| target.put(record))?;
        self.projects.iter().try_for_each(|record| target.put(record))
    }

    /// Retire de `live` les fichiers rangés par un [`RestorePlan::install_files`] réussi, quand
    /// la transaction qui devait suivre a été **annulée**. Un fichier réparé reste : ce qu'il
    /// remplaçait était déjà perdu.
    ///
    /// Ne pas l'appeler si c'est la validation de la base qui a échoué (disque plein, erreur
    /// du support) : la transaction a pu atteindre le disque malgré tout, et ces fichiers
    /// seraient alors ceux du coffre. Dans ce cas, rouvrir la base, puis [`BlobStore::sweep`]
    /// avec les fichiers qu'elle connaît. En cas de doute, ce chemin est toujours le bon.
    pub fn rollback_files(&self, live: &BlobStore) -> Result<()> {
        remove(self.blobs.iter(), live)
    }
}

fn sizes<T>(changes: &Changes<T>) -> (usize, usize) {
    (changes.create.len(), changes.replace.len())
}

fn remove<'a>(blobs: impl Iterator<Item = &'a BlobInstall>, live: &BlobStore) -> Result<()> {
    for blob in blobs.filter(|blob| !blob.repair) {
        let id = blob.target.id;
        live.delete(id).map_err(|reason| RecoveryError::File { id, reason })?;
    }
    Ok(())
}
