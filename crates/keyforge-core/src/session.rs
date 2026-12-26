//! La session ouverte : son dossier, ses clés, sa base, ses fichiers.
//!
//! # Pour les autres modules de cette crate
//!
//! Chacun ajoute un bloc `impl Session` dans son fichier, avec ces accès :
//!
//! | Accès | Pour |
//! |---|---|
//! | [`Session::engine`] | lire la base (`items`, `get`, `all`, `ids`…) |
//! | [`Session::change`] | **toute** écriture : une transaction, et sa ligne de journal ([`Change`]) |
//! | [`Session::blobs`] | les fichiers chiffrés ; à cloner pour s'en servir pendant un `change` |
//! | [`Session::sweep`] | effacer les chiffrés que la base ne connaît plus |
//! | [`Session::staging`] | un dossier de travail privé, vidé à l'ouverture |
//! | [`Session::journal`] | le journal, du plus ancien au plus récent |
//! | [`Session::settings`] | les réglages, un objet JSON |
//! | [`Session::keys`] | la clé de remplissage automatique |
//! | [`Session::summaries`] | des entrées en résumés sans secret |
//! | [`Session::tracker`] | le suivi de l'opération en cours, pour l'avancement et l'arrêt |
//!
//! Écrire un fichier : `blobs().import(…)` **d'abord**, puis son enregistrement dans un
//! `change`. Si celui-ci échoue, [`Session::sweep`], jamais `BlobStore::delete` : la base a pu
//! être rouverte sur l'état d'après, et `sweep` ne se fie qu'à elle.

use crate::change::Change;
use crate::{CoreError, ErrorCode, Result};
use core::fmt;
use keyforge_crypto::SymmetricKey;
use keyforge_domain::{Event, EventKind, FileRecord, Id, Millis, Settings, Vault};
use keyforge_files::{BlobStore, Sweep, Tracker};
use keyforge_storage::{StorageError, Store};
use keyforge_vault::{KeyDates, MasterKeys, TRASH_DAYS, VaultEngine, VaultError, VerifyReport};
use std::fs::{self, DirBuilder, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DATABASE: &str = "keyforge.redb";
const BLOBS: &str = "blobs";
const STAGING: &str = "staging";

/// Les trois clés que la Secure Enclave garde enveloppées. Effacées à la destruction, masquées
/// par `Debug`. Le cœur ne les écrit nulle part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionKeys {
    /// La clé maîtresse du coffre.
    pub vault: SymmetricKey,
    /// La clé maîtresse des identités.
    pub identity: SymmetricKey,
    /// La clé partagée avec l'extension de remplissage automatique.
    pub autofill: SymmetricKey,
}

impl SessionKeys {
    /// Trois clés neuves. À ranger durablement **avant** [`Session::create`] ou
    /// [`Session::rotate_keys`].
    pub fn generate() -> Self {
        SessionKeys {
            vault: SymmetricKey::random(),
            identity: SymmetricKey::random(),
            autofill: SymmetricKey::random(),
        }
    }

    /// Relit trois clés de 32 octets.
    pub fn from_slices(vault: &[u8], identity: &[u8], autofill: &[u8]) -> Result<Self> {
        let keys = SessionKeys {
            vault: SymmetricKey::from_slice(vault)?,
            identity: SymmetricKey::from_slice(identity)?,
            autofill: SymmetricKey::from_slice(autofill)?,
        };
        keys.check()?;
        Ok(keys)
    }

    /// L'extension connaît la clé de remplissage : égale à une autre, elle ouvrirait le coffre.
    fn check(&self) -> Result<()> {
        if self.vault == self.identity || self.vault == self.autofill || self.identity == self.autofill {
            return Err(CoreError::invalid("les trois clés doivent être distinctes"));
        }
        Ok(())
    }

    fn masters(&self) -> MasterKeys {
        MasterKeys { vault: self.vault.clone(), identity: self.identity.clone() }
    }
}

/// D'où vient la base.
#[derive(Debug)]
pub(crate) enum Source {
    File(PathBuf),
    /// Un disque en mémoire, qui tombe en panne sur commande.
    #[cfg(test)]
    Disk(crate::testing::disk::FaultyDisk),
}

impl Source {
    fn open(&self) -> core::result::Result<Store, StorageError> {
        match self {
            Source::File(path) => Store::open(path),
            #[cfg(test)]
            Source::Disk(disk) => Store::with_backend(disk.clone()),
        }
    }

    fn sync(&self) -> Result<()> {
        match self {
            Source::File(path) => Ok(File::open(path)?.sync_all()?),
            #[cfg(test)]
            Source::Disk(_) => Ok(()),
        }
    }
}

/// Une session ouverte. La fermer ([`Session::close`]) ou la détruire efface les clés et les
/// secrets de la mémoire, et les copies de travail en clair du disque.
///
/// Après chaque méthode qui prend `&mut self`, ranger [`Session::generation`] : c'est ce qui
/// permettra à [`Session::open`] de reconnaître une vieille base remise en place.
pub struct Session {
    source: Source,
    staging: PathBuf,
    keys: SessionKeys,
    /// Vide si la base a cessé de répondre et n'a pas pu être rouverte.
    engine: Option<VaultEngine>,
    generation: u64,
    blobs: BlobStore,
    /// Le même que dans la base, du plus ancien au plus récent.
    journal: Vec<Event>,
    /// Le suivi de l'opération en cours ; hors de [`Session::tracked`], personne ne le regarde.
    tracker: Arc<Tracker>,
}

/// Ce que [`Session::verify`] a relu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionReport {
    /// La base : chaque enregistrement relu et authentifié.
    pub vault: VerifyReport,
    /// Les fichiers dont l'exemplaire chiffré a disparu. Leur contenu n'est pas relu ici.
    pub missing_files: Vec<Id>,
}

impl Session {
    /// Crée le coffre dans `dir`. **Seulement** si l'appelant n'en a jamais eu : après une base
    /// disparue ou illisible, c'est [`Session::open`] qui dit quoi faire.
    ///
    /// `keys` doit être **déjà** rangé durablement. Une base existante est refusée
    /// ([`ErrorCode::AlreadyExists`]), sauf si sa création avait été interrompue : elle est
    /// alors menée à son terme. Si l'app a été tuée juste avant de noter que la création avait
    /// réussi, ce refus veut dire qu'elle l'avait : [`Session::open`], sans génération.
    pub fn create(dir: &Path, keys: &SessionKeys, now: Millis) -> Result<Self> {
        keys.check()?;
        if !dir.is_dir() {
            create_private_dir(dir)?;
        }
        let path = dir.join(DATABASE);
        let store = match Store::create(&path) {
            Err(StorageError::AlreadyExists) => Store::open(&path)?,
            other => other?,
        };
        empty_private_dir(&dir.join(STAGING))?;
        let engine = VaultEngine::create(store, &keys.masters(), now)?;
        Self::start(dir, Source::File(path), keys, engine, now, false)
    }

    /// Ouvre le coffre de `dir`, relit et authentifie tout, efface la corbeille échue et les
    /// fichiers orphelins, et renouvelle les clés de partage échues.
    ///
    /// `expected_generation` est la dernière [`Session::generation`] rangée. En cas d'échec, rien
    /// n'est effacé ni recréé, sauf les copies de travail en clair d'une app tuée, dès que la base
    /// n'est pas déjà ouverte. Le code dit pourquoi : [`ErrorCode::Missing`],
    /// [`ErrorCode::NotCreated`], [`ErrorCode::WrongKey`], [`ErrorCode::Corrupted`],
    /// [`ErrorCode::Rollback`], [`ErrorCode::NewerVersion`], [`ErrorCode::AlreadyOpen`].
    ///
    /// Un état de synchronisation illisible n'en est pas un : la corbeille échue attend, et seul ce
    /// qui efface, restaure ou synchronise est ensuite refusé.
    ///
    /// Après un [`Session::rotate_keys`] interrompu, essayer les anciennes clés puis les
    /// nouvelles : l'une des deux séries ouvre, jamais un mélange.
    pub fn open(
        dir: &Path,
        keys: &SessionKeys,
        expected_generation: Option<u64>,
        now: Millis,
    ) -> Result<Self> {
        Self::open_source(dir, Source::File(dir.join(DATABASE)), keys, expected_generation, now)
    }

    /// Ouvre une base plus ancienne que la dernière connue, après [`ErrorCode::Rollback`] **et**
    /// l'accord de l'utilisateur : ce qui a été fait depuis manque, documents compris. Une
    /// anomalie est inscrite au journal.
    pub fn open_accepting_older(
        dir: &Path,
        keys: &SessionKeys,
        expected_generation: u64,
        now: Millis,
    ) -> Result<Self> {
        let source = Source::File(dir.join(DATABASE));
        let store = open_store(dir, &source)?;
        let engine = VaultEngine::open_accepting_older(store, &keys.masters(), expected_generation)?;
        Self::start(dir, source, keys, engine, now, true)
    }

    pub(crate) fn open_source(
        dir: &Path,
        source: Source,
        keys: &SessionKeys,
        expected_generation: Option<u64>,
        now: Millis,
    ) -> Result<Self> {
        let engine = VaultEngine::open(open_store(dir, &source)?, &keys.masters(), expected_generation)?;
        Self::start(dir, source, keys, engine, now, false)
    }

    fn start(
        dir: &Path,
        source: Source,
        keys: &SessionKeys,
        engine: VaultEngine,
        now: Millis,
        anomaly: bool,
    ) -> Result<Self> {
        let mut session = Session {
            source,
            staging: dir.join(STAGING),
            keys: keys.clone(),
            generation: engine.generation(),
            journal: load_journal(&engine)?,
            engine: Some(engine),
            blobs: BlobStore::new(dir.join(BLOBS))?,
            tracker: Arc::default(),
        };
        let opened = match session.tidy(now, anomaly, session.clock_is_plausible(now)) {
            // La base vient d'être authentifiée : c'est l'état de la synchronisation qui ne se lit
            // pas. La corbeille attendra, puisque ses traces ne pourraient pas être gardées.
            Err(error) if matches!(error.code, ErrorCode::Corrupted | ErrorCode::NewerVersion) => {
                session.tidy(now, anomaly, false)
            }
            opened => opened,
        };
        // Ne pas pouvoir écrire ne doit pas priver l'utilisateur de ses mots de passe, tant que la
        // base se lit.
        if session.engine.is_some() { unless_unwritable(opened) } else { opened }?;
        // Au mieux : un orphelin restant est illisible, et partira la prochaine fois.
        let _ = session.sweep();
        Ok(session)
    }

    /// Vrai si l'heure est crédible au vu du journal. Après plus de [`TRASH_DAYS`] jours sans
    /// ouverture, soit l'app n'a pas servi, soit l'horloge a sauté : la corbeille attend l'ouverture
    /// suivante, pour qu'une date fausse un instant n'efface pas ce qui a été jeté la veille.
    fn clock_is_plausible(&self, now: Millis) -> bool {
        // Seules les ouvertures comptent : si l'horloge saute en cours de session, la fermeture porte
        // déjà la date fausse. Une ouverture datée du futur ne prouve rien.
        let opened =
            self.journal().iter().filter(|event| event.kind == EventKind::Unlocked && event.at <= now);
        opened.map(|event| event.at).max().is_some_and(|at| now.since(at) <= TRASH_DAYS * Millis::DAY)
    }

    /// Le changement de l'ouverture : le ménage, et sa ligne de journal.
    fn tidy(&mut self, now: Millis, anomaly: bool, purge: bool) -> Result<()> {
        self.change(now, |change| {
            if purge {
                let purged = change.purge_expired_trash()?;
                change.log_items(EventKind::ItemPurged, &purged)?;
                change.expire_messages()?;
            }
            change.tend_sharing()?;
            if anomaly {
                change.log(EventKind::IntegrityAlert, None, None)?;
            }
            change.log(EventKind::Unlocked, None, None)
        })
    }

    /// Ferme la session et rend la dernière génération, à ranger. Le verrouillage est inscrit au
    /// journal si le disque le permet. Même en erreur, la session est fermée.
    pub fn close(mut self, now: Millis) -> Result<u64> {
        let logged = self.change(now, |change| change.log(EventKind::Locked, None, None));
        let generation = self.generation;
        let closed = self.engine.take().map_or(Ok(()), VaultEngine::close);
        unless_unwritable(logged)?;
        closed?;
        Ok(generation)
    }

    /// Fait une opération longue sous le suivi `tracker`, qu'un autre fil peut lire ou arrêter :
    /// [`Session::create_backup`], [`Session::verify_backup`], [`Session::open_backup`],
    /// [`Session::preview_restore`], [`Session::restore_backup`], [`Session::damaged_documents`],
    /// [`Session::add_document`], [`Session::replace_document`], [`Session::export_document`],
    /// [`Session::export_document_version`], [`Session::check_leaks`]. Les autres ne le regardent pas.
    ///
    /// Arrêtée, l'opération échoue avec [`ErrorCode::Cancelled`] et rien n'a changé : ni fichier partiel,
    /// ni restauration à moitié faite.
    pub fn tracked<T>(
        &mut self,
        tracker: &Arc<Tracker>,
        operation: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let before = core::mem::replace(&mut self.tracker, tracker.clone());
        let result = operation(self);
        self.tracker = before;
        tracker.finish();
        result
    }

    /// Le suivi de l'opération en cours.
    pub(crate) fn tracker(&self) -> &Tracker {
        &self.tracker
    }

    /// Le numéro du dernier changement, à ranger hors de la base après chacun.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Quand les clés ont été renouvelées pour la dernière fois.
    pub fn key_dates(&self) -> Result<KeyDates> {
        Ok(self.engine()?.key_dates())
    }

    /// Remplace les trois clés. `new` doit être **déjà** rangé durablement ; les anciennes ne se
    /// jettent qu'après `Ok`. En erreur, garder les deux séries et, à la prochaine ouverture,
    /// essayer les anciennes puis les nouvelles : celle qui ouvre est la bonne.
    ///
    /// Avant : verser les dépôts du remplissage automatique, scellés par l'ancienne clé. Après :
    /// refaire l'instantané, puis [`Session::compact`], car la base garde un temps, dans sa place
    /// libre, les clés de données sous leur ancienne enveloppe.
    ///
    /// Les clés de données, elles, ne changent pas : une ancienne clé et une ancienne copie de la
    /// base les livrent encore. Si l'une a pu fuiter, [`Session::rotate_data_keys`] aussi.
    pub fn rotate_keys(&mut self, new: &SessionKeys, now: Millis) -> Result<()> {
        new.check()?;
        let masters = new.masters();
        self.write(Some(new), |engine, journal| {
            let rotated = engine.rotate_master_with(&masters, now, |tx| {
                Change::new(tx, journal, now).log(EventKind::KeysRotated, None, None)
            });
            (Some(()), rotated)
        })?;
        self.keys = new.clone();
        Ok(())
    }

    /// Renouvelle les clés de données et rescelle chaque enregistrement. [`Session::compact`]
    /// rend ensuite au système la place des anciens scellés. Les clés de la session ne changent
    /// pas.
    pub fn rotate_data_keys(&mut self, now: Millis) -> Result<()> {
        self.write(None, |engine, journal| {
            let rotated = engine.rotate_data_keys_with(now, |tx| {
                Change::new(tx, journal, now).log(EventKind::KeysRotated, None, None)
            });
            (Some(()), rotated)
        })
    }

    /// Relit toute la base depuis le disque, authentifie chaque enregistrement et compare à la
    /// mémoire.
    pub fn verify(&mut self) -> Result<SessionReport> {
        let vault = self.maintain(VaultEngine::verify)?;
        let missing_files =
            self.engine()?.ids::<FileRecord>().into_iter().filter(|id| !self.blobs.contains(*id)).collect();
        Ok(SessionReport { vault, missing_files })
    }

    /// Rend au système la place des enregistrements effacés ou rescellés. Vrai si le fichier a
    /// rétréci.
    pub fn compact(&mut self) -> Result<bool> {
        self.maintain(VaultEngine::compact)
    }

    /// Inscrit au journal les ouvertures refusées avant celle-ci (Face ID échoué, code faux), que
    /// l'app a comptées pendant que le coffre était fermé.
    pub fn log_unlock_failures(&mut self, count: u64, now: Millis) -> Result<()> {
        if count == 0 {
            return Ok(());
        }
        self.change(now, |change| change.log(EventKind::UnlockFailed, None, Some(count)))
    }

    /// Fait un changement : une transaction, avec ses lignes de journal et la trace de ce qu'elle a
    /// effacé, pour la synchronisation ([`Change::settle`]). La seule façon d'écrire dans la base.
    ///
    /// Si la base tombe en panne en validant, elle est rouverte aussitôt, et le résultat dit ce
    /// que le disque contient vraiment : `Ok` si le changement y est arrivé, l'erreur sinon.
    pub(crate) fn change<T>(
        &mut self,
        now: Millis,
        body: impl FnOnce(&mut Change<'_, '_>) -> Result<T>,
    ) -> Result<T> {
        self.write(None, |engine, journal| {
            let (mut value, mut logged) = (None, false);
            let before = engine.generation();
            let outcome = engine.transaction(|tx| {
                let mut change = Change::new(tx, journal, now);
                value = Some(body(&mut change)?);
                logged = change.settle()?;
                Ok(())
            });
            debug_assert!(logged || engine.generation() == before, "changement sans ligne de journal");
            (value, outcome)
        })
    }

    /// Exécute une écriture sur la base et une copie du journal, puis garde ou jette les deux.
    /// `new` : les clés qui ouvriraient la base si cette écriture les a changées.
    fn write<T>(
        &mut self,
        new: Option<&SessionKeys>,
        operation: impl FnOnce(&mut VaultEngine, &mut Vec<Event>) -> (Option<T>, Result<()>),
    ) -> Result<T> {
        let engine = self.engine.as_mut().ok_or_else(CoreError::needs_reopen)?;
        let mut journal = self.journal.clone();
        let (value, outcome) = operation(engine, &mut journal);
        let Err(error) = outcome else {
            self.generation = engine.generation();
            self.journal = journal;
            return value.ok_or_else(CoreError::needs_reopen);
        };
        if !is_broken(engine, &error) {
            return Err(error);
        }
        let before = self.generation;
        // La première erreur est la vraie cause ; la session, elle, répondra `NeedsReopen`.
        if self.reopen(new).is_err() || self.generation == before {
            return Err(error);
        }
        self.source.sync()?;
        value.ok_or(error)
    }

    /// Vérifie ou compacte la base, et la rouvre si elle y a laissé sa santé.
    fn maintain<T>(
        &mut self,
        operation: impl FnOnce(&mut VaultEngine) -> core::result::Result<T, VaultError>,
    ) -> Result<T> {
        let engine = self.engine.as_mut().ok_or_else(CoreError::needs_reopen)?;
        let error = match operation(engine) {
            Ok(value) => return Ok(value),
            Err(error) => CoreError::from(error),
        };
        if is_broken(engine, &error) {
            let _ = self.reopen(None);
        }
        Err(error)
    }

    /// Referme et rouvre la base, seule façon de savoir ce qu'une validation échouée a laissé sur
    /// le disque.
    fn reopen(&mut self, new: Option<&SessionKeys>) -> Result<()> {
        // D'abord lâcher le verrou du fichier.
        self.engine = None;
        let open = |keys: &SessionKeys| {
            VaultEngine::open(self.source.open()?, &keys.masters(), Some(self.generation))
        };
        let (engine, changed) = match (open(&self.keys), new) {
            (Err(VaultError::WrongMasterKey | VaultError::WrongIdentityKey), Some(new)) => {
                (open(new)?, Some(new))
            }
            (opened, _) => (opened?, None),
        };
        if let Some(new) = changed {
            self.keys = new.clone();
        }
        self.journal = load_journal(&engine)?;
        self.generation = engine.generation();
        self.engine = Some(engine);
        Ok(())
    }

    /// La base, pour lire.
    pub(crate) fn engine(&self) -> Result<&VaultEngine> {
        self.engine.as_ref().ok_or_else(CoreError::needs_reopen)
    }

    /// Les fichiers chiffrés.
    pub(crate) fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// Efface les chiffrés que la base ne connaît plus : après une purge, un coffre supprimé, un
    /// `change` échoué, et avant une restauration.
    pub(crate) fn sweep(&self) -> Result<Sweep> {
        let known = self.engine()?.ids::<FileRecord>().into_iter().collect();
        Ok(self.blobs.sweep(&known)?)
    }

    /// Le dossier de travail des restaurations et des exports, vidé à l'ouverture.
    pub(crate) fn staging(&self) -> &Path {
        &self.staging
    }

    /// Refuse d'écrire un fichier par-dessus la base ouverte : ce serait effacer le coffre.
    pub(crate) fn check_destination(&self, path: &Path) -> Result<()> {
        let database = fs::canonicalize(self.staging.with_file_name(DATABASE));
        match (fs::canonicalize(path), database) {
            (Ok(path), Ok(database)) if path == database => {
                Err(CoreError::new(ErrorCode::Refused, "cet emplacement est celui du coffre"))
            }
            _ => Ok(()),
        }
    }

    /// Le journal, du plus ancien au plus récent.
    pub(crate) fn journal(&self) -> &[Event] {
        &self.journal
    }

    /// Les réglages ; vides s'il n'y en a pas. Pour les écrire : [`Change::put_settings`].
    pub(crate) fn settings(&self) -> Result<serde_json::Map<String, serde_json::Value>> {
        Ok(self.engine()?.get::<Settings>(Settings::ID)?.map(|settings| settings.values).unwrap_or_default())
    }

    /// Les clés de la session.
    pub(crate) fn keys(&self) -> &SessionKeys {
        &self.keys
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Au mieux : ce qui reste partira à l'ouverture suivante.
        let _ = self.clear_exports();
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").field("generation", &self.generation).finish_non_exhaustive()
    }
}

/// Ouvre la base et, son verrou pris, efface les copies de travail en clair d'une app tuée : elles
/// n'attendent pas que les clés soient les bonnes.
fn open_store(dir: &Path, source: &Source) -> Result<Store> {
    let store = source.open()?;
    empty_private_dir(&dir.join(STAGING))?;
    Ok(store)
}

/// Vrai si la base est à rouvrir : l'erreur vient du support, ou plus aucune lecture ne passe.
/// Rouvrir à tort ne coûte que du temps.
fn is_broken(engine: &VaultEngine, error: &CoreError) -> bool {
    matches!(error.code, ErrorCode::NeedsReopen | ErrorCode::StorageFull | ErrorCode::Io)
        || engine
            .vaults()
            .first()
            .is_some_and(|vault| matches!(engine.get::<Vault>(vault.id), Err(VaultError::Storage(_))))
}

/// Tait l'erreur d'un disque plein ou en lecture seule, quand l'écriture n'était pas l'essentiel.
fn unless_unwritable(result: Result<()>) -> Result<()> {
    match result {
        Err(error) if matches!(error.code, ErrorCode::StorageFull | ErrorCode::Io) => Ok(()),
        other => other,
    }
}

fn load_journal(engine: &VaultEngine) -> Result<Vec<Event>> {
    let mut journal = engine.all::<Event>()?;
    journal.sort_by_key(|event| event.at);
    Ok(journal)
}

pub(crate) fn create_private_dir(path: &Path) -> Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    Ok(builder.create(path)?)
}

/// Crée le dossier, ou le vide. Un lien symbolique est refusé, jamais suivi.
fn empty_private_dir(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return create_private_dir(path),
        Err(error) => return Err(error.into()),
        Ok(meta) if !meta.is_dir() => {
            return Err(CoreError::new(ErrorCode::Refused, "le dossier de travail n'est pas un dossier"));
        }
        Ok(_) => {}
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}
