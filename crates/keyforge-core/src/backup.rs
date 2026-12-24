//! Sauvegarder, vérifier une sauvegarde, restaurer.
//!
//! Restaurer se fait en trois appels, l'utilisateur décidant entre chacun :
//! [`Session::open_backup`] lit et vérifie **tout** le fichier, [`Session::preview_restore`] dit
//! ce qui changerait, [`Session::restore_backup`] écrit. Le format est au §6 du contrat ; ses
//! règles sont dans `keyforge-recovery`. [`Session::tracked`] les suit et les arrête.

use crate::documents::{cited_files, open_regular, read_regular};
use crate::migration::take_memory;
use crate::privacy::checked_settings;
use crate::{CoreError, DamagedFile, ErrorCode, Result, Session};
use core::fmt;
use keyforge_crypto::brocolis::{Cost, protected_key_cost};
use keyforge_domain::{
    BackupMode, BackupRecord, Contact, Event, EventKind, FileRecord, Id, Identity, Item, KeyMaterial,
    Message, Millis, Project, Record, RecordKind, Revision, Settings, ShareSession, SyncPart, Vault,
};
use keyforge_files::{BlobStore, FilesError, Step, Tracker, parent, temporary, write_atomically};
use keyforge_formats::{ImportLimits, Target, VaultV1, is_backup_v1, open_backup_v1};
use keyforge_recovery::{
    Backup, BackupOptions, Changes, Conflict, Dangling, Existing, PlanSummary, Preview, RecoveryError,
    RestorePlan, RestoreTarget, Selection, Skipped, Strategy, VerifiedBackup, is_backup, read_backup,
    sweep_unfinished, verify_backup, write_backup_tracked,
};
use keyforge_sync::{SyncState, item_travels};
use keyforge_vault::{TRASH_DAYS, VaultEngine, VaultTx};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

/// Le nombre de traces de sauvegarde gardées.
const RECORDS_MAX: usize = 100;

/// Ce qui précède l'en-tête d'une sauvegarde `.keyforge` : magie, version, longueur.
const PREFIX: usize = 22;

/// De quoi lire cet en-tête en entier.
const HEAD: u64 = PREFIX as u64 + 64 * 1024;

/// Ce qu'il faut sauvegarder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupScope {
    /// Tout, sauf les versions passées.
    Complete,
    /// Tout, versions passées comprises.
    Archive,
    /// Des coffres et des éléments choisis, et ce qu'il leur faut pour être restaurés seuls.
    Selective(Box<Selection>),
}

/// Une sauvegarde à faire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupRequest {
    /// Son contenu.
    pub scope: BackupScope,
    /// Le coût de la phrase.
    pub cost: Cost,
    /// L'utilisateur accepte une sauvegarde sans les fichiers endommagés, listés dans
    /// [`BackupReport::omitted`]. Faux : un seul la fait échouer ([`ErrorCode::Damaged`]) ;
    /// [`Session::damaged_documents`] dit alors lequel.
    pub without_damaged_files: bool,
}

/// Une sauvegarde faite, et déjà relue en entier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupReport {
    /// Sa trace.
    pub record: BackupRecord,
    /// Les fichiers qui n'y sont pas. Les entrées qui les citent y sont, sans eux.
    pub omitted: Vec<DamagedFile>,
    /// Faux si la trace n'a pas pu être inscrite (disque plein) : la sauvegarde est bonne, mais
    /// KeyForge ne s'en souviendra pas.
    pub recorded: bool,
    /// Les messages reçus qui attendent d'être rangés ([`Session::waiting_messages`]) : ils ne sont pas
    /// dans la sauvegarde. À dire s'il y en a.
    pub waiting_messages: u64,
}

/// Ce que coûte la phrase d'une sauvegarde : écrit dans le fichier, donc choisi par qui l'a fait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyCost {
    /// La mémoire, en Kio.
    pub memory_kib: u32,
    /// Le nombre de passes sur cette mémoire.
    pub passes: u32,
}

impl KeyCost {
    /// Le plus que KeyForge écrive, et la limite conseillée : au-delà, le système pourrait tuer
    /// l'app.
    pub const LIMIT: KeyCost = KeyCost { memory_kib: 256 * 1024, passes: 8 };
}

impl Default for KeyCost {
    fn default() -> Self {
        KeyCost::LIMIT
    }
}

impl fmt::Display for KeyCost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Mio de mémoire en {} passes", self.memory_kib.div_ceil(1024), self.passes)
    }
}

/// Le format d'une sauvegarde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupFormat {
    /// Un fichier `.keyforge`.
    KeyForge,
    /// La sauvegarde texte de KeyForge 1.
    KeyForge1,
}

/// Ce qui se sait d'une sauvegarde sans sa phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    /// Son format.
    pub format: BackupFormat,
    /// Sa taille.
    pub size: u64,
    /// Le coût de sa phrase. Absent s'il est fixe et léger (premières sauvegardes de
    /// KeyForge 1), ou illisible : l'ouverture dira pourquoi.
    pub cost: Option<KeyCost>,
}

/// Une sauvegarde relue par [`Session::verify_backup`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupVerification {
    /// Ce qu'elle contient.
    pub preview: Preview,
    /// Vrai si elle est de celles que KeyForge a inscrites ici, désormais marquée vérifiée.
    pub known: bool,
}

/// Une sauvegarde ouverte et entièrement vérifiée. Contient des secrets ; ses fichiers joints
/// attendent, chiffrés, dans le dossier de travail. Tout disparaît avec cette valeur, à lâcher au
/// plus tard en verrouillant.
#[derive(Debug)]
pub struct OpenBackup(VerifiedBackup);

impl OpenBackup {
    /// Ce qu'elle contient, sans secret.
    pub fn preview(&self) -> &Preview {
        self.0.preview()
    }
}

/// Ce qu'une restauration change. Sans secret : des identifiants et des nombres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreChanges {
    /// Les totaux.
    pub summary: PlanSummary,
    /// Ce qui serait effacé du coffre, à montrer avant de confirmer.
    pub deleted: Vec<(RecordKind, Id)>,
    /// Les éléments de la sauvegarde écartés.
    pub skipped: Vec<Skipped>,
    /// Les contradictions, et leur issue.
    pub conflicts: Vec<Conflict>,
    /// Les éléments écrits qui en citent un absent, comme un document sans son fichier.
    pub dangling: Vec<Dangling>,
    /// Les réglages qui prennent la place des actuels : un objet JSON, passé par
    /// `keyforge-privacy`. L'app applique aussitôt leur politique.
    pub settings: Option<String>,
}

/// Une restauration faite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreReport {
    /// Ce qui a changé.
    pub changes: RestoreChanges,
    /// Les sessions de partage retirées, dont le contact ou l'identité n'existe plus.
    pub sessions_removed: usize,
    /// Vrai si tout a été relu sur le disque et correspond à la sauvegarde.
    pub verified: bool,
}

/// Reconnaît une sauvegarde et lit le coût de sa phrase, sans la phrase : de quoi prévenir d'un
/// long calcul, ou demander avant de relever [`KeyCost::LIMIT`].
pub fn inspect_backup(path: &Path) -> Result<BackupInfo> {
    let mut start = Vec::new();
    let file = open_regular(path)?;
    let size = file.metadata()?.len();
    file.take(HEAD).read_to_end(&mut start)?;
    let (format, cost) = if is_backup(&start) {
        (BackupFormat::KeyForge, header_key(&start).and_then(|key| key_cost(&key).ok().flatten()))
    } else {
        let text = read_regular(path, ImportLimits::FILE)?;
        let text = core::str::from_utf8(&text).ok().filter(|text| is_backup_v1(text));
        let text = text.ok_or(RecoveryError::NotABackup)?;
        (BackupFormat::KeyForge1, key_cost(text)?)
    };
    Ok(BackupInfo { format, size, cost })
}

/// La clé protégée d'un en-tête, lue comme l'ouverture la lira : cherchée dans le texte brut, une clé
/// écrite avec des échappements JSON tairait son coût.
fn header_key(start: &[u8]) -> Option<String> {
    let len = u32::from_be_bytes(*start.get(..PREFIX)?.last_chunk()?);
    let json = start.get(PREFIX..)?.get(..usize::try_from(len).ok()?)?;
    let header: serde_json::Value = serde_json::from_slice(json).ok()?;
    header.get("key")?.as_str().map(str::to_owned)
}

/// Le coût de la première clé protégée d'un texte ; `None` pour une ancienne clé v1.
fn key_cost(text: &str) -> Result<Option<KeyCost>> {
    // Une messagerie a pu couper le jeton en lignes.
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if !text.contains("[[BROCOLIS-CLE:v2:") {
        return Ok(None);
    }
    let (memory_kib, passes) = protected_key_cost(&text)?;
    Ok(Some(KeyCost { memory_kib, passes }))
}

fn check_cost(cost: Option<KeyCost>, limit: KeyCost) -> Result<()> {
    match cost {
        Some(cost) if cost.memory_kib > limit.memory_kib || cost.passes > limit.passes => {
            let message =
                format!("la phrase de cette sauvegarde demande {cost}, au-delà de la limite ({limit})");
            Err(CoreError::new(ErrorCode::Refused, message))
        }
        _ => Ok(()),
    }
}

/// Ouvre une sauvegarde texte de KeyForge 1, si le calcul de sa phrase tient dans `limit`.
pub(crate) fn open_v1(text: &str, phrase: &str, limit: KeyCost) -> Result<VaultV1> {
    check_cost(key_cost(text)?, limit)?;
    Ok(open_backup_v1(text, phrase)?)
}

impl Session {
    /// Écrit dans `path` une sauvegarde chiffrée par `phrase`, et la relit en entier avant de lui
    /// donner son nom : un fichier déjà à cet endroit n'est remplacé que par une bonne
    /// sauvegarde. La phrase est donc calculée deux fois.
    ///
    /// Efface d'abord du même dossier ce qu'une sauvegarde interrompue par la mort de l'app y a laissé
    /// ([`sweep_unfinished`]).
    pub fn create_backup(
        &mut self,
        path: &Path,
        phrase: &str,
        request: &BackupRequest,
        now: Millis,
    ) -> Result<BackupReport> {
        self.check_destination(path)?;
        let mode = match request.scope {
            BackupScope::Complete => BackupMode::Complete,
            BackupScope::Archive => BackupMode::Archive,
            BackupScope::Selective(_) => BackupMode::Selective,
        };
        let mut contents = self.contents(mode == BackupMode::Archive)?;
        if let BackupScope::Selective(selection) = &request.scope {
            contents = select(&contents, selection)?;
        }
        let omitted = self.settle_files(&mut contents, request.without_damaged_files)?;
        let options = BackupOptions { mode, cost: request.cost, now };
        // Au mieux : un reste ne gêne pas la sauvegarde.
        let _ = sweep_unfinished(parent(path), now);
        let record = write_checked(&contents, self.blobs(), phrase, options, path, self.tracker())
            .map_err(|error| too_large(error, mode))?;
        let waiting_messages = self.engine()?.ids::<Message>().len() as u64;
        // Le fichier est là, et bon : ne pas pouvoir le noter n'en fait pas un échec.
        let recorded = self.change(now, |change| {
            let mut known = change.tx.all::<BackupRecord>()?;
            known.sort_by_key(|record| core::cmp::Reverse(record.created_at));
            for old in known.iter().skip(RECORDS_MAX - 1) {
                change.tx.remove::<BackupRecord>(old.id)?;
            }
            change.tx.put(&record)?;
            change.log(EventKind::BackupCreated, Some(record.id), Some(record.items))
        });
        Ok(BackupReport { record, omitted, recorded: recorded.is_ok(), waiting_messages })
    }

    /// Les sauvegardes faites depuis cet appareil, de la plus récente à la plus ancienne. Rien ne
    /// dit que leurs fichiers existent encore.
    pub fn backups(&self) -> Result<Vec<BackupRecord>> {
        let mut records = self.engine()?.all::<BackupRecord>()?;
        records.sort_by_key(|record| core::cmp::Reverse(record.created_at));
        Ok(records)
    }

    /// Relit une sauvegarde entière sans rien restaurer, et la marque vérifiée si elle a été faite ici.
    /// Une sauvegarde de KeyForge 1 aussi : elle n'est jamais connue, et son aperçu ne dit ni taille, ni
    /// empreinte.
    pub fn verify_backup(
        &mut self,
        path: &Path,
        phrase: &str,
        limit: KeyCost,
        now: Millis,
    ) -> Result<BackupVerification> {
        let info = inspect_backup(path)?;
        check_cost(info.cost, limit)?;
        self.tracker().begin(Step::Reading, info.size)?;
        let (preview, subject) = match info.format {
            BackupFormat::KeyForge => {
                let preview = verify_backup(self.tracker().reader(open_regular(path)?), phrase)?;
                let subject = preview.id;
                (preview, Some(subject))
            }
            // Elle n'a pas d'identifiant : celui de l'aperçu est tiré pour l'occasion.
            BackupFormat::KeyForge1 => (self.read_v1(path, phrase, limit, now)?.preview().clone(), None),
        };
        let known = self.change(now, |change| {
            let known = mark_verified(change.tx, &preview, now)?;
            change.log(EventKind::BackupVerified, subject, None)?;
            Ok(known)
        })?;
        Ok(BackupVerification { preview, known })
    }

    /// Ouvre une sauvegarde pour la restaurer : la lit et la vérifie **en entier**, ou échoue. Ne
    /// change rien au coffre.
    ///
    /// Si la phrase coûte plus que `limit`, refuse avant tout calcul ([`ErrorCode::Refused`]) ;
    /// [`inspect_backup`] donne ce coût. Relever la limite ne vaut que pour les sauvegardes de
    /// KeyForge 1 : aucun fichier `.keyforge` ne dépasse [`KeyCost::LIMIT`].
    ///
    /// Les entrées d'une sauvegarde de KeyForge 1, qui n'avait pas de coffres, vont dans le
    /// premier.
    pub fn open_backup(&self, path: &Path, phrase: &str, limit: KeyCost, now: Millis) -> Result<OpenBackup> {
        let info = inspect_backup(path)?;
        check_cost(info.cost, limit)?;
        self.tracker().begin(Step::Reading, info.size)?;
        if info.format == BackupFormat::KeyForge {
            let file = self.tracker().reader(open_regular(path)?);
            return Ok(OpenBackup(read_backup(file, phrase, self.staging())?));
        }
        Ok(OpenBackup(self.read_v1(path, phrase, limit, now)?))
    }

    /// Lit et vérifie en entier une sauvegarde de KeyForge 1. L'étape est déjà commencée.
    fn read_v1(&self, path: &Path, phrase: &str, limit: KeyCost, now: Millis) -> Result<VerifiedBackup> {
        let home = self.engine()?.vaults().into_iter().next().ok_or_else(CoreError::not_found)?.clone();
        let text = read_regular(path, ImportLimits::FILE)?;
        let text = core::str::from_utf8(&text).map_err(|_| RecoveryError::NotABackup)?;
        let old = open_v1(text, phrase, limit)?;
        self.tracker().check()?;
        let created_at = old.exported_at.unwrap_or(now);
        let import = old.into_import(&Target { vault: home.id, now })?;
        // Rien n'a compté ses octets, lus d'un coup.
        self.tracker().advance(text.len())?;
        Ok(VerifiedBackup::from_legacy(home, import.items, created_at)?)
    }

    /// Ce que restaurer cette sauvegarde changerait. N'écrit rien.
    pub fn preview_restore(
        &self,
        backup: &OpenBackup,
        strategy: Strategy,
        now: Millis,
    ) -> Result<RestoreChanges> {
        RestoreChanges::of(&self.plan_restore(backup, strategy, now)?)
    }

    /// Restaure, en une transaction : tout, ou rien. À l'appelant d'avoir montré
    /// [`Session::preview_restore`] et demandé confirmation ; le calcul est refait ici, sur le
    /// contenu du moment.
    ///
    /// Une entrée que la sauvegarde avait à la corbeille depuis trop longtemps y retrouve
    /// [`TRASH_DAYS`] jours. Ensuite, refaire l'instantané du remplissage automatique.
    ///
    /// Arrêtée par son suivi, elle ne laisse rien derrière elle. Une fois la transaction validée il est
    /// trop tard : la restauration est faite, seule sa relecture s'arrête, et
    /// [`RestoreReport::verified`] est faux.
    pub fn restore_backup(
        &mut self,
        backup: &OpenBackup,
        strategy: Strategy,
        now: Millis,
    ) -> Result<RestoreReport> {
        // Le chiffré d'un document effacé ferait refuser le même fichier venu de la sauvegarde.
        self.sweep()?;
        let plan = self.plan_restore(backup, strategy, now)?;
        let changes = RestoreChanges::of(&plan)?;
        let written = plan
            .install_files(&backup.0, self.blobs(), self.tracker())
            .and_then(|()| Ok(self.tracker().check()?))
            .map_err(CoreError::from)
            .and_then(|()| self.write_plan(&plan, backup, now));
        // En échec, jamais `rollback_files` : seule la base, au besoin rouverte, sait quels
        // fichiers sont les siens.
        let verified = written.is_ok() && self.holds(&plan).unwrap_or(false);
        let _ = self.sweep();
        Ok(RestoreReport { changes, sessions_removed: written?, verified })
    }

    /// Le plan pour le contenu actuel, réglages contrôlés.
    fn plan_restore(&self, backup: &OpenBackup, strategy: Strategy, now: Millis) -> Result<RestorePlan> {
        let incoming: HashSet<Id> = backup.0.contents().files.iter().map(|file| file.id).collect();
        let records = self.contents(true)?;
        // Seuls comptent les fichiers que la sauvegarde sait réparer. Une erreur de lecture
        // passagère n'est pas un dommage : réparer un bon fichier le mettrait en danger.
        let mine: Vec<_> = records.files.iter().filter(|file| incoming.contains(&file.id)).collect();
        self.tracker()
            .begin(Step::Checking, mine.iter().map(|file| file.size).fold(0, u64::saturating_add))?;
        let mut damaged_files = HashSet::new();
        for file in mine {
            match self.blobs().verify_tracked(file, self.tracker()) {
                Err(FilesError::Cancelled) => return Err(FilesError::Cancelled.into()),
                Ok(()) | Err(FilesError::Io(_)) => {}
                Err(_) => drop(damaged_files.insert(file.id)),
            }
        }
        let current = records.settings.clone();
        let existing = Existing { records, other_ids: other_ids(self.engine()?), damaged_files };

        let mut plan = backup.0.plan_restore(&existing, strategy, now);
        for item in plan.items.create.iter_mut().chain(&mut plan.items.replace) {
            // Sinon la prochaine ouverture effacerait ce qui vient d'être restauré.
            if item.trashed_at.is_some_and(|at| at.plus_days(TRASH_DAYS) <= now) {
                item.trashed_at = Some(now);
            }
        }
        if let Some(settings) = &mut plan.settings {
            *settings = checked_settings(core::mem::take(settings))?;
            take_memory(settings);
        }
        plan.settings = plan.settings.filter(|settings| !settings.is_empty() && *settings != current);
        Ok(plan)
    }

    /// La transaction d'un plan ; rend le nombre de sessions de partage retirées.
    fn write_plan(&mut self, plan: &RestorePlan, backup: &OpenBackup, now: Millis) -> Result<usize> {
        let preview = backup.preview();
        self.change(now, |change| {
            plan.write_records(&mut Restoring(change.tx))?;
            if let Some(mut settings) = plan.settings.clone() {
                let own = change.tx.get::<Settings>(Settings::ID)?;
                settings.extend(own.and_then(|mut own| take_memory(&mut own.values)));
                change.put_settings(settings)?;
            }
            let mut orphans = change.tx.all::<ShareSession>()?;
            let contacts: HashSet<Id> = change.tx.all::<Contact>()?.iter().map(Record::id).collect();
            let identities: HashSet<Id> = change.tx.all::<Identity>()?.iter().map(Record::id).collect();
            orphans.retain(|s| !contacts.contains(&s.contact) || !identities.contains(&s.identity));
            for session in &orphans {
                change.tx.remove::<ShareSession>(session.id)?;
            }
            // Ouvrir la sauvegarde l'a relue en entier.
            mark_verified(change.tx, preview, now)?;
            let returned = returned(change.tx, plan, backup.0.contents())?;
            change.sync_state()?.restored(returned, now);
            let written = plan.items.iter().count() as u64;
            change.log(EventKind::BackupRestored, Some(preview.id), Some(written))?;
            Ok(orphans.len())
        })
    }

    /// Relit la base et les fichiers rangés, et les compare au plan.
    fn holds(&mut self, plan: &RestorePlan) -> Result<bool> {
        fn same<T: Record + PartialEq>(engine: &VaultEngine, changes: &Changes<T>) -> Result<bool> {
            for record in changes.iter() {
                if engine.get::<T>(record.id())?.as_ref() != Some(record) {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        self.verify()?;
        let engine = self.engine()?;
        let mut same = same(engine, &plan.vaults)?
            && same(engine, &plan.items)?
            && same(engine, &plan.identities)?
            && same(engine, &plan.keys)?
            && same(engine, &plan.contacts)?
            && same(engine, &plan.projects)?;
        // L'historique est borné : une version trop ancienne a pu en sortir aussitôt.
        for revision in plan.revisions.iter() {
            same &= engine.get::<Revision>(revision.id)?.is_none_or(|kept| kept.item == revision.item);
        }
        let sizes = plan.blobs.iter().map(|blob| blob.target.size);
        self.tracker().begin(Step::Verifying, sizes.fold(0, u64::saturating_add))?;
        for blob in &plan.blobs {
            let file = engine.get::<FileRecord>(blob.target.id)?;
            same &= file.is_some_and(|file| self.blobs().verify_tracked(&file, self.tracker()).is_ok());
        }
        let known = known_ids(engine);
        Ok(same && !plan.delete.iter().any(|(_, id)| known.contains(id)))
    }

    /// Tout ce qu'une sauvegarde peut porter ; l'historique seulement s'il est demandé.
    fn contents(&self, history: bool) -> Result<Backup> {
        let engine = self.engine()?;
        let mut settings = self.settings()?;
        take_memory(&mut settings);
        Ok(Backup {
            vaults: engine.all()?,
            items: engine.all()?,
            revisions: if history { engine.all()? } else { Vec::new() },
            identities: engine.all()?,
            keys: engine.all()?,
            contacts: engine.all()?,
            projects: engine.all()?,
            settings,
            files: engine.all()?,
        })
    }

    /// Ne garde que les fichiers cités par ce qui est sauvegardé : restaurés, les autres ne
    /// seraient ni visibles, ni jamais effacés. Rend ceux qui manqueront : déjà absents de la
    /// base, ou endommagés si l'appelant accepte de s'en passer.
    fn settle_files(&self, contents: &mut Backup, without_damaged: bool) -> Result<Vec<DamagedFile>> {
        let past = contents.revisions.iter().map(|revision| &revision.item);
        let mut cited = cited_files(contents.items.iter().chain(past));
        contents.files.retain(|file| cited.contains_key(&file.id));
        if !without_damaged {
            contents.files.iter().for_each(|file| drop(cited.remove(&file.id)));
        }
        let omitted = self.damaged_files(&cited)?;
        contents.files.retain(|file| omitted.iter().all(|damaged| damaged.file != file.id));
        Ok(omitted)
    }
}

impl RestoreChanges {
    fn of(plan: &RestorePlan) -> Result<Self> {
        let json =
            |settings| serde_json::to_string(settings).map_err(|_| CoreError::invalid("réglages illisibles"));
        Ok(RestoreChanges {
            summary: plan.summary(),
            deleted: plan.delete.clone(),
            skipped: plan.skipped.clone(),
            conflicts: plan.conflicts.clone(),
            dangling: plan.dangling.clone(),
            settings: plan.settings.as_ref().map(json).transpose()?,
        })
    }
}

/// La transaction, vue par la restauration.
struct Restoring<'a, 'tx>(&'a mut VaultTx<'tx>);

impl RestoreTarget for Restoring<'_, '_> {
    type Error = CoreError;

    fn put<T: Record>(&mut self, record: &T) -> Result<()> {
        Ok(self.0.put(record)?)
    }

    fn remove<T: Record>(&mut self, id: Id) -> Result<()> {
        self.0.remove::<T>(id)?;
        Ok(())
    }
}

/// La partie choisie. Un choix inconnu est refusé : l'utilisateur le croirait sauvegardé.
fn select(contents: &Backup, selection: &Selection) -> Result<Backup> {
    fn covers<T: Record>(records: &[T], wanted: &HashSet<Id>) -> bool {
        let known: HashSet<Id> = records.iter().map(Record::id).collect();
        wanted.is_subset(&known)
    }
    if !(covers(&contents.vaults, &selection.vaults)
        && covers(&contents.items, &selection.items)
        && covers(&contents.identities, &selection.identities)
        && covers(&contents.contacts, &selection.contacts)
        && covers(&contents.projects, &selection.projects))
    {
        return Err(CoreError::not_found());
    }
    if *selection == Selection::default() {
        return Err(CoreError::invalid("rien n'est choisi pour cette sauvegarde"));
    }
    Ok(contents.select(selection))
}

/// Une archive peut dépasser ce qu'une sauvegarde sait porter quand le coffre seul y tient : le dire.
fn too_large(error: CoreError, mode: BackupMode) -> CoreError {
    if error.code != ErrorCode::TooLarge || mode != BackupMode::Archive {
        return error;
    }
    CoreError::new(
        ErrorCode::TooLarge,
        "ce coffre et son historique sont trop gros pour une seule sauvegarde : choisir la sauvegarde \
         complète, sans l'historique",
    )
}

/// Écrit à côté de `path`, relit tout, puis seulement renomme.
fn write_checked(
    contents: &Backup,
    files: &BlobStore,
    phrase: &str,
    options: BackupOptions,
    path: &Path,
    tracker: &Tracker,
) -> Result<BackupRecord> {
    if path.file_name().is_none() {
        return Err(FilesError::NotRegular.into());
    }
    let temp = temporary(path);
    let written =
        write_atomically(&temp, |file| write_backup_tracked(contents, files, phrase, options, tracker, file));
    let written = written.and_then(|record| {
        tracker.begin(Step::Reading, record.size)?;
        verify_backup(tracker.reader(File::open(&temp)?), phrase)?;
        fs::rename(&temp, path)?;
        // Au mieux : le fichier est entier, même si le système refuse d'ouvrir son dossier.
        let _ = path.parent().map(|dir| File::open(dir).and_then(|dir| dir.sync_all()));
        Ok(record)
    });
    written.map_err(|error| {
        let _ = fs::remove_file(&temp);
        let is_file = matches!(error, RecoveryError::File { .. });
        let error = CoreError::from(error);
        if is_file && error.code == ErrorCode::Damaged {
            return CoreError::new(
                ErrorCode::Damaged,
                "un document est endommagé : la sauvegarde n'est pas faite",
            );
        }
        error
    })
}

/// Ce que la sauvegarde contient et qui est maintenant là, écrit à l'instant ou déjà présent : l'avoir
/// restauré, c'est vouloir le garder, même si un autre appareil l'avait supprimé.
fn returned(tx: &VaultTx<'_>, plan: &RestorePlan, contents: &Backup) -> Result<Vec<Id>> {
    fn ids<T: Record>(records: &[T], written: &Changes<T>) -> HashSet<Id> {
        records.iter().chain(written.iter()).map(Record::id).collect()
    }
    let vaults = ids(&contents.vaults, &plan.vaults).into_iter().filter(|id| tx.vault(*id).is_some());
    let items = ids(&contents.items, &plan.items);
    let mut returned: Vec<Id> =
        vaults.chain(items.into_iter().filter(|id| tx.item(*id).is_some_and(item_travels))).collect();
    for id in ids(&contents.projects, &plan.projects) {
        returned.extend(tx.get::<Project>(id)?.map(|project| project.id));
    }
    Ok(returned)
}

/// Date la vérification de cette sauvegarde, si sa trace est ici.
fn mark_verified(tx: &mut VaultTx<'_>, preview: &Preview, now: Millis) -> Result<bool> {
    match tx.get::<BackupRecord>(preview.id)? {
        Some(record) if record.sha256 == preview.sha256 => {
            tx.put(&BackupRecord { verified_at: Some(now), ..record })?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Les identifiants des enregistrements qu'une sauvegarde ne porte pas.
fn other_ids(engine: &VaultEngine) -> HashSet<Id> {
    let kinds = [
        engine.ids::<Event>(),
        engine.ids::<ShareSession>(),
        engine.ids::<BackupRecord>(),
        engine.ids::<Message>(),
        reserved_ids().collect(),
    ];
    kinds.into_iter().flatten().collect()
}

/// Les identifiants pris d'avance, même si rien n'y est encore : les réglages, et l'état de la
/// synchronisation, où une suppression doit toujours pouvoir laisser sa trace.
pub(crate) fn reserved_ids() -> impl Iterator<Item = Id> {
    (0..=SyncState::LAST_PART).map(SyncPart::id_of).chain([Settings::ID])
}

/// Tous les identifiants pris : la base n'en a qu'un espace, tous types confondus.
pub(crate) fn known_ids(engine: &VaultEngine) -> HashSet<Id> {
    let kinds = [
        engine.ids::<Vault>(),
        engine.ids::<Item>(),
        engine.ids::<Revision>(),
        engine.ids::<Identity>(),
        engine.ids::<KeyMaterial>(),
        engine.ids::<Contact>(),
        engine.ids::<Project>(),
        engine.ids::<FileRecord>(),
    ];
    let mut known = other_ids(engine);
    known.extend(kinds.into_iter().flatten());
    known
}
