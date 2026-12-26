//! Sauvegarder, vérifier une sauvegarde, restaurer.

use crate::dashboard::ItemCount;
use crate::documents::DamagedFile;
use crate::error::Result;
use crate::guard::{Slot, contain};
use crate::session::{Closable, KeyForgeSession};
use crate::tracking::OperationTracker;
use crate::types::{Count, FilePath, Id, Millis, SecretBytes, SecretString, now};
use keyforge_core::{OpenBackup, Session, SyncKey, recovery};
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) use keyforge_core::domain::{BackupMode, BackupRecord, RecordKind};
pub(crate) use keyforge_core::recovery::{ConflictReason, VaultPreview};
pub(crate) use keyforge_core::{BackupFormat, BackupInfo, BackupReport, BackupRequest, BackupScope, KeyCost};

pub(crate) type BackupSelection = recovery::Selection;
pub(crate) type ConflictResolution = recovery::Resolution;
pub(crate) type MissingReference = recovery::Dangling;
pub(crate) type PassphraseCost = keyforge_core::Cost;
pub(crate) type RecordSkipReason = recovery::SkipReason;
pub(crate) type RestoreConflict = recovery::Conflict;
pub(crate) type RestoreStrategy = recovery::Strategy;
pub(crate) type RestoreSummary = recovery::PlanSummary;
pub(crate) type SkippedRecord = recovery::Skipped;

/// Ce que contient un enregistrement de la base.
#[uniffi::remote(Enum)]
pub enum RecordKind {
    /// Un coffre.
    Vault,
    /// Une entrée.
    Item,
    /// Une version passée d'une entrée.
    Revision,
    /// Une identité.
    Identity,
    /// Une clé privée d'identité.
    KeyMaterial,
    /// Un contact.
    Contact,
    /// Une session de partage.
    ShareSession,
    /// Un événement du journal.
    Event,
    /// Une sauvegarde faite.
    Backup,
    /// Un fichier chiffré.
    File,
    /// Un projet de développement.
    Project,
    /// Les réglages.
    Settings,
    /// Un morceau de l'état de la synchronisation.
    Sync,
    /// Un message reçu, pas encore rangé.
    Message,
}

/// Des éléments choisis, à compléter de ce qu'il leur faut pour être restaurés seuls.
#[uniffi::remote(Record)]
pub struct BackupSelection {
    /// Des coffres entiers.
    #[uniffi(default)]
    pub vaults: HashSet<Id>,
    /// Des entrées.
    #[uniffi(default)]
    pub items: HashSet<Id>,
    /// Des identités, avec leurs clés privées.
    #[uniffi(default)]
    pub identities: HashSet<Id>,
    /// Des contacts.
    #[uniffi(default)]
    pub contacts: HashSet<Id>,
    /// Des projets, avec leurs secrets, corbeille et archives comprises.
    #[uniffi(default)]
    pub projects: HashSet<Id>,
    /// Les réglages.
    #[uniffi(default)]
    pub settings: bool,
}

/// Ce qu'il faut sauvegarder.
#[uniffi::remote(Enum)]
pub enum BackupScope {
    /// Tout, sauf les versions passées.
    Complete,
    /// Tout, versions passées comprises.
    Archive,
    /// Des coffres et des éléments choisis.
    Selective(Box<BackupSelection>),
}

/// Ce que coûte la phrase, donc à qui voudrait la deviner.
#[uniffi::remote(Enum)]
pub enum PassphraseCost {
    /// 64 Mio, 3 passes : le défaut.
    Standard,
    /// 256 Mio, 4 passes : pour une sauvegarde gardée longtemps.
    High,
    /// Le minimum accepté. Pour les tests.
    Minimum,
}

/// Une sauvegarde à faire.
#[uniffi::remote(Record)]
pub struct BackupRequest {
    /// Son contenu.
    pub scope: BackupScope,
    /// Le coût de la phrase.
    pub cost: PassphraseCost,
    /// L'utilisateur accepte une sauvegarde sans les fichiers endommagés. Faux : un seul la fait
    /// échouer (`damaged`), et `damagedDocuments` dit lequel.
    #[uniffi(default)]
    pub without_damaged_files: bool,
}

/// Ce que contient une sauvegarde.
#[uniffi::remote(Enum)]
pub enum BackupMode {
    /// Tout : coffres, identités, fichiers, réglages.
    Complete,
    /// Des éléments choisis.
    Selective,
    /// Tout, avec l'historique des versions.
    Archive,
}

/// La trace d'une sauvegarde faite.
#[uniffi::remote(Record)]
pub struct BackupRecord {
    /// L'identifiant de la sauvegarde.
    pub id: Id,
    /// Quand.
    pub created_at: Millis,
    /// Quoi.
    pub mode: BackupMode,
    /// Le nombre d'entrées.
    pub items: u64,
    /// La taille du fichier.
    pub size: u64,
    /// L'empreinte SHA-256 du fichier, en hexadécimal.
    pub sha256: String,
    /// Quand le fichier a été relu et vérifié pour la dernière fois.
    pub verified_at: Option<Millis>,
}

/// Une sauvegarde faite, et déjà relue en entier.
#[uniffi::remote(Record)]
pub struct BackupReport {
    /// Sa trace.
    pub record: BackupRecord,
    /// Les fichiers qui n'y sont pas.
    pub omitted: Vec<DamagedFile>,
    /// Faux si la trace n'a pas pu être inscrite (disque plein) : la sauvegarde est bonne, mais
    /// KeyForge ne s'en souviendra pas.
    pub recorded: bool,
    /// Les messages reçus qui attendent d'être rangés (`waitingMessages`) : ils ne sont pas dans la
    /// sauvegarde. À dire s'il y en a.
    #[uniffi(default = 0)]
    pub waiting_messages: u64,
}

/// Le calcul que demande la phrase d'une sauvegarde : choisi par qui l'a faite.
#[uniffi::remote(Record)]
pub struct KeyCost {
    /// La mémoire, en Kio.
    pub memory_kib: u32,
    /// Le nombre de passes sur cette mémoire.
    pub passes: u32,
}

/// Le format d'une sauvegarde.
#[uniffi::remote(Enum)]
pub enum BackupFormat {
    /// Un fichier `.keyforge`.
    KeyForge,
    /// La sauvegarde texte de KeyForge 1.
    KeyForge1,
}

/// Ce qui se sait d'une sauvegarde sans sa phrase.
#[uniffi::remote(Record)]
pub struct BackupInfo {
    /// Son format.
    pub format: BackupFormat,
    /// Sa taille.
    pub size: u64,
    /// Le calcul de sa phrase, s'il est lisible.
    pub cost: Option<KeyCost>,
}

/// Reconnaît une sauvegarde et lit le calcul de sa phrase, sans la phrase.
#[uniffi::export]
pub fn inspect_backup(file: FilePath) -> Result<BackupInfo> {
    Ok(contain(|| keyforge_core::inspect_backup(&file))?)
}

/// Efface de `directory` les fichiers `.<uuid>.tmp` qu'une sauvegarde interrompue par la mort de l'app y a
/// laissés ; rend leur nombre. Rien d'autre n'est touché : ni un autre fichier, ni une sauvegarde en cours
/// (moins d'une heure). `createBackup` le fait déjà dans le dossier où elle écrit.
#[uniffi::export]
pub fn sweep_unfinished_backups(directory: FilePath) -> Result<u64> {
    Ok(contain(|| Ok(recovery::sweep_unfinished(&directory, now())?))?)
}

/// Un coffre dans une sauvegarde.
#[uniffi::remote(Record)]
pub struct VaultPreview {
    /// Son identifiant.
    pub id: Id,
    /// Son nom.
    pub name: String,
    /// Le nombre d'entrées qu'il contient, corbeille comprise.
    pub items: u64,
}

/// Une référence vers un élément absent.
#[uniffi::remote(Record)]
pub struct MissingReference {
    /// Le type de l'élément qui fait référence.
    pub from_kind: RecordKind,
    /// L'élément qui fait référence.
    pub from: Id,
    /// Le type de l'élément absent.
    pub to_kind: RecordKind,
    /// L'élément absent.
    pub to: Id,
}

/// Ce qu'une sauvegarde contient. Sans secret.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BackupPreview {
    /// L'identifiant de la sauvegarde.
    pub id: Id,
    /// Quand elle a été faite.
    pub created_at: Millis,
    /// Ce qu'elle annonce contenir.
    pub mode: BackupMode,
    /// La taille du fichier, 0 si inconnue (KeyForge 1).
    pub size: u64,
    /// L'empreinte SHA-256 du fichier, vide si inconnue.
    pub sha256: String,
    /// Les coffres.
    pub vaults: Vec<VaultPreview>,
    /// Le nombre d'entrées.
    pub items: u64,
    /// Le nombre d'entrées de chaque type présent.
    pub items_by_kind: Vec<ItemCount>,
    /// Celles qui sont dans la corbeille.
    pub trashed: u64,
    /// Les versions passées.
    pub revisions: u64,
    /// Les identités.
    pub identities: u64,
    /// Les contacts.
    pub contacts: u64,
    /// Les projets.
    pub projects: u64,
    /// Les fichiers.
    pub files: u64,
    /// La taille des fichiers, en clair.
    pub files_size: u64,
    /// Vrai si elle contient des réglages.
    pub has_settings: bool,
    /// Les références vers des éléments absents de la sauvegarde.
    pub missing: Vec<MissingReference>,
}

impl From<&recovery::Preview> for BackupPreview {
    fn from(preview: &recovery::Preview) -> Self {
        let by_kind = preview.items_by_kind.iter();
        BackupPreview {
            id: preview.id,
            created_at: preview.created_at,
            mode: preview.mode,
            size: preview.size,
            sha256: preview.sha256.clone(),
            vaults: preview.vaults.clone(),
            items: preview.items,
            items_by_kind: by_kind
                .map(|(kind, count)| ItemCount {
                    kind: *kind,
                    count: usize::try_from(*count).unwrap_or(usize::MAX),
                })
                .collect(),
            trashed: preview.trashed,
            revisions: preview.revisions,
            identities: preview.identities,
            contacts: preview.contacts,
            projects: preview.projects,
            files: preview.files,
            files_size: preview.files_size,
            has_settings: preview.has_settings,
            missing: preview.dangling.clone(),
        }
    }
}

/// Une sauvegarde relue par `verifyBackup`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BackupVerification {
    /// Ce qu'elle contient.
    pub preview: BackupPreview,
    /// Vrai si elle est de celles que KeyForge a inscrites ici, désormais marquée vérifiée.
    pub known: bool,
}

/// Comment réunir la sauvegarde et le coffre.
#[uniffi::remote(Enum)]
pub enum RestoreStrategy {
    /// Réunir : la version la plus récente gagne, l'autre devient une version passée. Rien n'est
    /// effacé.
    Merge,
    /// Remettre dans l'état de la sauvegarde. Si elle est complète, ce qu'elle ne contient pas est
    /// effacé.
    Replace,
    /// Tout ajouter à côté, sous des identifiants neufs.
    Copies,
}

/// Pourquoi un élément de la sauvegarde est écarté.
#[uniffi::remote(Enum)]
pub enum RecordSkipReason {
    /// Le coffre contient déjà exactement cet élément.
    Identical,
    /// Le coffre contient déjà cette identité ou ce contact, sous un autre identifiant.
    AlreadyPresent,
    /// Le coffre contient une autre version, gardée ; voir les conflits.
    ExistingKept,
    /// Son coffre n'est ni dans la sauvegarde, ni en place.
    MissingVault,
    /// L'entrée dont c'est une version passée n'existe nulle part.
    MissingItem,
    /// L'identité dont c'est la clé n'existe nulle part.
    MissingIdentity,
}

/// Un élément de la sauvegarde écarté.
#[uniffi::remote(Record)]
pub struct SkippedRecord {
    /// Son type.
    pub kind: RecordKind,
    /// Son identifiant dans la sauvegarde.
    pub id: Id,
    /// La raison.
    pub reason: RecordSkipReason,
}

/// Le désaccord entre la sauvegarde et le coffre.
#[uniffi::remote(Enum)]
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

/// L'issue d'un conflit.
#[uniffi::remote(Enum)]
pub enum ConflictResolution {
    /// Le coffre garde le sien.
    ExistingKept,
    /// Celui de la sauvegarde prend sa place.
    Replaced,
    /// Les deux restent ; celui de la sauvegarde reçoit cet identifiant.
    Renamed(Id),
}

/// Une contradiction entre la sauvegarde et le coffre, et son issue.
#[uniffi::remote(Record)]
pub struct RestoreConflict {
    /// Le type de l'élément de la sauvegarde.
    pub kind: RecordKind,
    /// Son identifiant dans la sauvegarde.
    pub id: Id,
    /// Le désaccord.
    pub reason: ConflictReason,
    /// La décision.
    pub resolution: ConflictResolution,
}

/// Les totaux d'une restauration.
#[uniffi::remote(Record)]
pub struct RestoreSummary {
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

/// Un enregistrement du coffre.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RecordRef {
    /// Son type.
    pub kind: RecordKind,
    /// Son identifiant.
    pub id: Id,
}

/// Ce qu'une restauration change. Sans secret.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RestoreChanges {
    /// Les totaux.
    pub summary: RestoreSummary,
    /// Ce qui est effacé du coffre, à montrer avant de confirmer.
    pub deleted: Vec<RecordRef>,
    /// Les éléments de la sauvegarde écartés.
    pub skipped: Vec<SkippedRecord>,
    /// Les contradictions, et leur issue.
    pub conflicts: Vec<RestoreConflict>,
    /// Les éléments écrits qui en citent un absent, comme un document sans son fichier.
    pub missing: Vec<MissingReference>,
    /// Vrai si les réglages changent : après la restauration, relire `policy` et les préférences.
    pub settings: bool,
}

impl From<keyforge_core::RestoreChanges> for RestoreChanges {
    fn from(changes: keyforge_core::RestoreChanges) -> Self {
        RestoreChanges {
            summary: changes.summary,
            deleted: changes.deleted.into_iter().map(|(kind, id)| RecordRef { kind, id }).collect(),
            skipped: changes.skipped,
            conflicts: changes.conflicts,
            missing: changes.dangling,
            settings: changes.settings.is_some(),
        }
    }
}

/// Une restauration faite.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RestoreReport {
    /// Ce qui a changé.
    pub changes: RestoreChanges,
    /// Les sessions de partage retirées, dont le contact ou l'identité n'existe plus.
    pub sessions_removed: Count,
    /// Vrai si tout a été relu sur le disque et correspond à la sauvegarde.
    pub verified: bool,
}

/// Une sauvegarde ouverte et entièrement vérifiée. Contient des secrets ; `lock` la ferme.
#[derive(uniffi::Object)]
pub struct OpenedBackup {
    backup: Arc<Slot<OpenBackup>>,
    preview: BackupPreview,
}

#[uniffi::export]
impl OpenedBackup {
    /// Ce qu'elle contient, sans secret.
    pub fn preview(&self) -> BackupPreview {
        self.preview.clone()
    }

    /// La ferme tout de suite.
    pub fn close(&self) {
        self.backup.close();
    }
}

/// Les sauvegardes. Restaurer se fait en trois appels, l'utilisateur décidant entre chacun :
/// `openBackup`, `previewRestore`, `restoreBackup`.
///
/// `tracker` suit chacune et l'arrête depuis une autre tâche : l'appel échoue alors avec `cancelled`, sans
/// fichier partiel ni restauration à moitié faite.
#[uniffi::export]
impl KeyForgeSession {
    /// Écrit une sauvegarde chiffrée par `phrase`, et la relit en entier avant de lui donner son
    /// nom. Peut être long.
    #[uniffi::method(default(tracker = None))]
    pub fn create_backup(
        &self,
        file: FilePath,
        phrase: SecretString,
        request: BackupRequest,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<BackupReport> {
        self.call(|session, now| {
            self.tracked(session, tracker, |session| {
                session.create_backup(&file, phrase.expose(), &request, now)
            })
        })
    }

    /// Les sauvegardes faites, de la plus récente à la plus ancienne.
    pub fn backups(&self) -> Result<Vec<BackupRecord>> {
        self.call(|session, _| session.backups())
    }

    /// Relit et vérifie une sauvegarde `.keyforge`, sans rien restaurer.
    ///
    /// `limit`, ici et ailleurs : le calcul le plus lourd accepté pour la phrase (`nil` : la
    /// limite conseillée). Au-delà, `refused` ; `inspectBackup` le dit d'avance.
    #[uniffi::method(default(tracker = None))]
    pub fn verify_backup(
        &self,
        file: FilePath,
        phrase: SecretString,
        limit: Option<KeyCost>,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<BackupVerification> {
        self.call(|session, now| {
            let limit = limit.unwrap_or_default();
            let keyforge_core::BackupVerification { preview, known } =
                self.tracked(session, tracker, |session| {
                    session.verify_backup(&file, phrase.expose(), limit, now)
                })?;
            Ok(BackupVerification { preview: (&preview).into(), known })
        })
    }

    /// Ouvre une sauvegarde pour la restaurer : la lit et la vérifie **en entier**, ou échoue. Lit
    /// aussi celles de KeyForge 1.
    #[uniffi::method(default(tracker = None))]
    pub fn open_backup(
        &self,
        file: FilePath,
        phrase: SecretString,
        limit: Option<KeyCost>,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<Arc<OpenedBackup>> {
        self.call(|session, now| {
            let limit = limit.unwrap_or_default();
            let backup = self.tracked(session, tracker, |session| {
                session.open_backup(&file, phrase.expose(), limit, now)
            })?;
            let preview = backup.preview().into();
            let backup = Arc::new(Slot::new(backup));
            self.attach(&backup);
            Ok(Arc::new(OpenedBackup { backup, preview }))
        })
    }

    /// Refuse (`refused`) si cet appareil doit synchroniser avant de restaurer une sauvegarde. À
    /// appeler avant `previewRestore`, avec la clé du trousseau iCloud (`nil` : la synchronisation
    /// est coupée).
    pub fn check_ready_to_restore(&self, sync_key: Option<SecretBytes>) -> Result<()> {
        self.call(|session, _| {
            let key = sync_key.map(|key| SyncKey::from_bytes(key.expose())).transpose()?;
            session.check_ready_to_restore(key.as_ref())
        })
    }

    /// Ce que restaurer cette sauvegarde changerait. N'écrit rien.
    #[uniffi::method(default(tracker = None))]
    pub fn preview_restore(
        &self,
        backup: Arc<OpenedBackup>,
        strategy: RestoreStrategy,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<RestoreChanges> {
        self.call(|session, now| {
            backup.backup.within_call(|backup| {
                let preview = |session: &mut Session| session.preview_restore(backup, strategy, now);
                Ok(self.tracked(session, tracker, preview)?.into())
            })
        })
    }

    /// Restaure : tout, ou rien. Le calcul est refait sur le contenu du moment. Ensuite, refaire
    /// l'instantané du remplissage automatique.
    ///
    /// Arrêtée une fois écrite (`verifying`), la restauration est faite : seule sa relecture manque, et
    /// `verified` est faux.
    #[uniffi::method(default(tracker = None))]
    pub fn restore_backup(
        &self,
        backup: Arc<OpenedBackup>,
        strategy: RestoreStrategy,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<RestoreReport> {
        self.call(|session, now| {
            backup.backup.within_call(|backup| {
                let restore = |session: &mut Session| session.restore_backup(backup, strategy, now);
                let report = self.tracked(session, tracker, restore)?;
                Ok(RestoreReport {
                    changes: report.changes.into(),
                    sessions_removed: report.sessions_removed,
                    verified: report.verified,
                })
            })
        })
    }
}
