//! La session ouverte : clés, coffres, entrées, codes de validation. Chaque module y ajoute ses
//! appels.

use crate::error::Result;
use crate::guard::{Slot, contain};
use crate::items::{
    Item, ItemFilter, ItemQuery, ItemSummary, LabelSummary, RevisionSummary, SaveOutcome, ValidationCode,
    VaultDetails, VaultSummary,
};
use crate::types::{Count, FilePath, Id, Millis, SecretBytes, SecretString, now};
use keyforge_core::{CoreError, Session, Tracker};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

pub(crate) use keyforge_core::KeyDates;

/// Les trois clés que la Secure Enclave garde enveloppées, de 32 octets chacune. Le cœur ne les
/// écrit nulle part.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SessionKeys {
    /// La clé maîtresse du coffre.
    pub vault: SecretBytes,
    /// La clé maîtresse des identités.
    pub identity: SecretBytes,
    /// La clé partagée avec l'extension de remplissage automatique.
    pub autofill: SecretBytes,
}

impl SessionKeys {
    fn read(&self) -> keyforge_core::Result<keyforge_core::SessionKeys> {
        let SessionKeys { vault, identity, autofill } = self;
        keyforge_core::SessionKeys::from_slices(vault.expose(), identity.expose(), autofill.expose())
    }
}

/// Trois clés neuves. À ranger durablement **avant** `create` ou `rotateKeys`.
#[uniffi::export]
pub fn generate_session_keys() -> SessionKeys {
    let keys = keyforge_core::SessionKeys::generate();
    let bytes = |key: &keyforge_core::SymmetricKey| SecretBytes::from(key.expose().as_slice());
    SessionKeys {
        vault: bytes(&keys.vault),
        identity: bytes(&keys.identity),
        autofill: bytes(&keys.autofill),
    }
}

/// Quand les clés ont été renouvelées pour la dernière fois.
#[uniffi::remote(Record)]
pub struct KeyDates {
    /// Les clés maîtresses.
    pub master: Millis,
    /// Les clés de données.
    pub data: Millis,
}

/// Ce que `verify` a relu.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct IntegrityReport {
    /// La génération vérifiée.
    pub generation: u64,
    /// Le nombre d'enregistrements relus et authentifiés.
    pub records: Count,
    /// Faux si le fichier portait un défaut mineur, que la relecture a réparé.
    pub file_intact: bool,
    /// Les fichiers dont l'exemplaire chiffré a disparu. Leur contenu n'est pas relu ici : voir
    /// `damagedDocuments`.
    pub missing_files: Vec<Id>,
}

/// Ce qui se ferme avec la session : une sauvegarde ouverte, un import en attente.
pub(crate) trait Closable: Send + Sync {
    fn close(&self);
}

impl<T: Send> Closable for Slot<T> {
    fn close(&self) {
        drop(self.take());
    }
}

/// Le coffre ouvert. Un objet par ouverture : après `lock`, tout appel échoue avec `locked`, et
/// rouvrir en crée un autre.
///
/// Après **chaque** changement, ranger `generation` hors de la base. Après un changement
/// d'entrée, refaire aussi l'instantané du remplissage automatique (`autofillSnapshot`).
#[derive(uniffi::Object)]
pub struct KeyForgeSession {
    session: Slot<Session>,
    /// Vrai dès que `lock` est appelé : les appels en attente n'ont plus lieu.
    closing: AtomicBool,
    /// Arrête la comparaison à une liste de fuites, qui peut durer des minutes.
    pub(crate) cancel: AtomicBool,
    opened: Mutex<Vec<Weak<dyn Closable>>>,
    /// Le suivi de l'opération longue en cours.
    pub(crate) running: Mutex<Option<Arc<Tracker>>>,
    /// Vrai dès que `prepare_to_lock` est appelé : une opération longue s'arrête, ou ne commence pas.
    pub(crate) interrupting: AtomicBool,
}

impl KeyForgeSession {
    fn open_with(open: impl FnOnce() -> keyforge_core::Result<Session>) -> Result<Arc<Self>> {
        let session = contain(open)?;
        Ok(Arc::new(KeyForgeSession {
            session: Slot::new(session),
            closing: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            opened: Mutex::default(),
            running: Mutex::default(),
            interrupting: AtomicBool::new(false),
        }))
    }

    /// Fait un appel au cœur, à l'heure du système.
    pub(crate) fn call<T>(
        &self,
        body: impl FnOnce(&mut Session, Millis) -> keyforge_core::Result<T>,
    ) -> Result<T> {
        let result = self
            .session
            .with(|session| if self.is_closing() { Err(CoreError::locked()) } else { body(session, now()) });
        Ok(result?)
    }

    pub(crate) fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// Lie un objet à la session : ses secrets s'effacent avec elle. À appeler dans `call`, donc
    /// avant qu'un verrouillage ne passe.
    pub(crate) fn attach<T: Closable + 'static>(&self, opened: &Arc<T>) {
        let opened: Arc<dyn Closable> = opened.clone();
        let mut list = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        list.retain(|other| other.strong_count() > 0);
        list.push(Arc::downgrade(&opened));
    }

    fn close_opened(&self) {
        let list = core::mem::take(&mut *self.opened.lock().unwrap_or_else(PoisonError::into_inner));
        list.iter().filter_map(Weak::upgrade).for_each(|opened| opened.close());
    }
}

impl Drop for KeyForgeSession {
    fn drop(&mut self) {
        self.close_opened();
    }
}

#[uniffi::export]
impl KeyForgeSession {
    /// Crée le coffre dans `directory`. **Seulement** si l'app n'en a jamais eu : après une base
    /// disparue ou illisible, c'est `open` qui dit quoi faire. `keys` doit être **déjà** rangé.
    #[uniffi::constructor]
    pub fn create(directory: FilePath, keys: SessionKeys) -> Result<Arc<Self>> {
        Self::open_with(|| Session::create(&directory, &keys.read()?, now()))
    }

    /// Ouvre le coffre, le relit et l'authentifie en entier. `expected_generation` est la dernière
    /// `generation` rangée. En cas d'échec, rien n'est effacé ni recréé, et le code dit pourquoi.
    #[uniffi::constructor]
    pub fn open(
        directory: FilePath,
        keys: SessionKeys,
        expected_generation: Option<u64>,
    ) -> Result<Arc<Self>> {
        Self::open_with(|| Session::open(&directory, &keys.read()?, expected_generation, now()))
    }

    /// Ouvre une base plus ancienne que la dernière connue, après `rollback` **et** l'accord de
    /// l'utilisateur : ce qui a été fait depuis manque.
    #[uniffi::constructor]
    pub fn open_accepting_older(
        directory: FilePath,
        keys: SessionKeys,
        expected_generation: u64,
    ) -> Result<Arc<Self>> {
        Self::open_with(|| {
            Session::open_accepting_older(&directory, &keys.read()?, expected_generation, now())
        })
    }

    /// Verrouille : efface les clés et les secrets de la mémoire, les copies de travail en clair du
    /// disque, et ferme les sauvegardes et imports ouverts. Attend la fin de l'appel en cours ;
    /// ceux qui attendaient échouent. Rend la dernière génération, à ranger ; `nil` si la session
    /// était déjà fermée. Même en erreur, elle l'est.
    ///
    /// Pour ne pas attendre une opération longue : `prepareToLock` d'abord.
    pub fn lock(&self) -> Result<Option<u64>> {
        self.closing.store(true, Ordering::SeqCst);
        self.cancel.store(true, Ordering::SeqCst);
        let session = self.session.take();
        self.close_opened();
        let Some(session) = session else { return Ok(None) };
        Ok(Some(contain(|| session.close(now()))?))
    }

    /// Annonce un verrouillage, et revient aussitôt, sans attendre l'appel en cours : une sauvegarde, une
    /// vérification, une ouverture de sauvegarde, une restauration, une relecture des documents, l'ajout ou
    /// la copie d'un document, une recherche de fuites s'arrête au lieu d'aller à son terme, comme toute
    /// autre qui commencerait ensuite. Rien n'en reste, et son
    /// appel échoue avec `locked`. Une restauration déjà écrite est entière, mais pas relue.
    ///
    /// Les autres appels marchent encore, le temps de finir. Puis `lock`, sans quoi cette session ne fera
    /// plus aucune opération longue.
    pub fn prepare_to_lock(&self) {
        self.interrupt();
    }

    /// Le numéro du dernier changement.
    pub fn generation(&self) -> Result<u64> {
        self.call(|session, _| Ok(session.generation()))
    }

    /// Quand les clés ont été renouvelées pour la dernière fois.
    pub fn key_dates(&self) -> Result<KeyDates> {
        self.call(|session, _| session.key_dates())
    }

    /// Remplace les trois clés, sans changer les clés de données : une ancienne clé et une ancienne copie de
    /// la base les livrent encore. Si l'une a pu fuiter, `rotateDataKeys` ensuite. Dans les deux cas finir
    /// par `compact` : la base garde un temps, dans sa place libre, ce qui vient d'y être remplacé.
    ///
    /// `keys` doit être **déjà** rangé ; les anciennes ne se jettent
    /// qu'après un succès. En erreur, garder les deux séries et essayer les anciennes puis les
    /// nouvelles à la prochaine ouverture.
    ///
    /// Avant : verser les dépôts (`ingest`). Après : refaire l'instantané.
    pub fn rotate_keys(&self, keys: SessionKeys) -> Result<()> {
        self.call(|session, now| session.rotate_keys(&keys.read()?, now))
    }

    /// Renouvelle les clés de données et rescelle chaque enregistrement. Les clés de la session ne
    /// changent pas. Finir par `compact`.
    pub fn rotate_data_keys(&self) -> Result<()> {
        self.call(|session, now| session.rotate_data_keys(now))
    }

    /// Relit toute la base depuis le disque et authentifie chaque enregistrement.
    pub fn verify(&self) -> Result<IntegrityReport> {
        self.call(|session, _| {
            let report = session.verify()?;
            Ok(IntegrityReport {
                generation: report.vault.generation,
                records: report.vault.records.values().sum(),
                file_intact: report.vault.file_intact,
                missing_files: report.missing_files,
            })
        })
    }

    /// Rend au système la place des enregistrements effacés. Vrai si le fichier a rétréci.
    pub fn compact(&self) -> Result<bool> {
        self.call(|session, _| session.compact())
    }

    /// Inscrit au journal les ouvertures refusées avant celle-ci, que l'app a comptées.
    pub fn log_unlock_failures(&self, count: u64) -> Result<()> {
        self.call(|session, now| session.log_unlock_failures(count, now))
    }
}

/// Les coffres.
#[uniffi::export]
impl KeyForgeSession {
    /// Les coffres, du plus ancien au plus récent. Il y en a toujours au moins un.
    pub fn vaults(&self) -> Result<Vec<VaultSummary>> {
        self.call(|session, _| session.vaults())
    }

    /// Crée un coffre ; rend son identifiant.
    pub fn create_vault(&self, details: VaultDetails) -> Result<Id> {
        self.call(|session, now| session.create_vault(&details, now))
    }

    /// Change le nom, l'icône et la couleur d'un coffre.
    pub fn update_vault(&self, id: Id, details: VaultDetails) -> Result<()> {
        self.call(|session, now| session.update_vault(id, &details, now))
    }

    /// Renomme un coffre.
    pub fn rename_vault(&self, id: Id, name: String) -> Result<()> {
        self.call(|session, now| session.rename_vault(id, &name, now))
    }

    /// Supprime un coffre et **tout** son contenu, après confirmation ; rend le nombre d'entrées
    /// effacées. Le dernier coffre est refusé.
    pub fn delete_vault(&self, id: Id) -> Result<u64> {
        self.call(|session, now| session.delete_vault(id, now))
    }
}

/// Les entrées. Une action sur plusieurs est entière ou nulle, et rend le nombre d'entrées
/// vraiment changées.
#[uniffi::export]
impl KeyForgeSession {
    /// Les entrées demandées, sans leurs secrets.
    pub fn items(&self, query: ItemQuery) -> Result<Vec<ItemSummary>> {
        self.call(|session, _| session.items(&query))
    }

    /// Une entrée, sans ses secrets.
    pub fn item_summary(&self, id: Id) -> Result<ItemSummary> {
        self.call(|session, _| session.summary(id))
    }

    /// Une entrée entière, **secrets compris**. Quand l'un d'eux est montré ou copié, le dire avec
    /// `logSecretAccess`.
    pub fn item(&self, id: Id) -> Result<Item> {
        self.call(|session, _| session.item(id))
    }

    /// Inscrit au journal qu'un secret de cette entrée a été montré ou copié.
    pub fn log_secret_access(&self, id: Id) -> Result<()> {
        self.call(|session, now| session.log_secret_access(id, now))
    }

    /// Les étiquettes des entrées qui passent le filtre, triées, sans doublon.
    pub fn tags(&self, filter: ItemFilter) -> Result<Vec<String>> {
        self.call(|session, _| session.tags(&filter))
    }

    /// Les dossiers des entrées qui passent le filtre, triés, sans doublon.
    pub fn folders(&self, filter: ItemFilter) -> Result<Vec<String>> {
        self.call(|session, _| session.folders(&filter))
    }

    /// Enregistre une entrée, neuve ou modifiée ; l'ancien contenu devient une version. Partir de
    /// `newItem` ou d'un `item` relu juste avant : une copie ancienne remettrait en arrière un code
    /// à compteur.
    pub fn save_item(&self, item: Item) -> Result<SaveOutcome> {
        self.call(|session, now| session.save_item(item, now))
    }

    /// `saveItem` pour plusieurs entrées, en une fois : toutes, ou aucune si une seule est refusée. Rend le
    /// sort de chacune, dans l'ordre.
    pub fn save_items(&self, items: Vec<Item>) -> Result<Vec<SaveOutcome>> {
        self.call(|session, now| session.save_items(items, now))
    }

    /// Met des entrées à la corbeille, d'où elles seront effacées après trente jours.
    pub fn trash(&self, ids: Vec<Id>) -> Result<Count> {
        self.call(|session, now| session.trash(&ids, now))
    }

    /// Sort des entrées de la corbeille.
    pub fn restore(&self, ids: Vec<Id>) -> Result<Count> {
        self.call(|session, now| session.restore(&ids, now))
    }

    /// Efface pour de bon des entrées, leurs versions et leurs fichiers, après confirmation.
    pub fn purge(&self, ids: Vec<Id>) -> Result<Count> {
        self.call(|session, now| session.purge(&ids, now))
    }

    /// Vide la corbeille d'un coffre, ou de tous, après confirmation.
    pub fn empty_trash(&self, vault: Option<Id>) -> Result<Count> {
        self.call(|session, now| session.empty_trash(vault, now))
    }

    /// Archive des entrées, ou les sort des archives.
    pub fn set_archived(&self, ids: Vec<Id>, archived: bool) -> Result<Count> {
        self.call(|session, now| session.set_archived(&ids, archived, now))
    }

    /// Marque ou démarque des entrées comme favorites.
    pub fn set_favorite(&self, ids: Vec<Id>, favorite: bool) -> Result<Count> {
        self.call(|session, now| session.set_favorite(&ids, favorite, now))
    }

    /// Déplace des entrées dans un autre coffre.
    pub fn move_items(&self, ids: Vec<Id>, vault: Id) -> Result<Count> {
        self.call(|session, now| session.move_items(&ids, vault, now))
    }

    /// Range des entrées dans un dossier (vide : à la racine).
    pub fn set_folder(&self, ids: Vec<Id>, folder: String) -> Result<Count> {
        self.call(|session, now| session.set_folder(&ids, &folder, now))
    }

    /// Ajoute une étiquette à des entrées.
    pub fn add_tag(&self, ids: Vec<Id>, tag: String) -> Result<Count> {
        self.call(|session, now| session.add_tag(&ids, &tag, now))
    }

    /// Retire une étiquette de certaines entrées.
    pub fn remove_tag(&self, ids: Vec<Id>, tag: String) -> Result<Count> {
        self.call(|session, now| session.remove_tag(&ids, &tag, now))
    }

    /// Les dossiers, chacun suivi de ses sous-dossiers, et leurs nombres d'entrées, sous-dossiers compris.
    /// Tous les coffres, archives et corbeille comprises.
    pub fn folder_summaries(&self) -> Result<Vec<LabelSummary>> {
        self.call(|session, _| session.folder_summaries())
    }

    /// Les étiquettes, par ordre alphabétique, et leurs nombres d'entrées. Tous les coffres, archives et
    /// corbeille comprises.
    pub fn tag_summaries(&self) -> Result<Vec<LabelSummary>> {
        self.call(|session, _| session.tag_summaries())
    }

    /// Renomme un dossier dans tous les coffres : entrées et sous-dossiers suivent, archives et corbeille
    /// comprises. `new_name` est un chemin entier ; vide, tout remonte à la racine ; s'il existe déjà, les
    /// deux dossiers sont réunis. Ne crée pas de version. Rend le nombre d'entrées changées, 0 si le
    /// dossier n'existe pas.
    pub fn rename_folder(&self, folder: String, new_name: String) -> Result<Count> {
        self.call(|session, now| session.rename_folder(&folder, &new_name, now))
    }

    /// Supprime un dossier, pas ce qu'il contient : entrées et sous-dossiers remontent dans celui
    /// d'au-dessus. Ne crée pas de version.
    pub fn delete_folder(&self, folder: String) -> Result<Count> {
        self.call(|session, now| session.delete_folder(&folder, now))
    }

    /// Renomme une étiquette dans tous les coffres, archives et corbeille comprises ; si `new_name` existe
    /// déjà, les deux sont réunies ; vide, `invalid`. Ne crée pas de version.
    pub fn rename_tag(&self, tag: String, new_name: String) -> Result<Count> {
        self.call(|session, now| session.rename_tag(&tag, &new_name, now))
    }

    /// Retire une étiquette de toutes les entrées, dans tous les coffres, archives et corbeille comprises.
    /// Chacune garde sa version d'avant.
    pub fn delete_tag(&self, tag: String) -> Result<Count> {
        self.call(|session, now| session.delete_tag(&tag, now))
    }

    /// Copie une entrée, sans son historique ; rend l'identifiant de la copie. Celle d'un secret de
    /// développement est hors du projet : à rattacher avec `assignSecret`, sous un autre nom.
    pub fn duplicate(&self, id: Id) -> Result<Id> {
        self.call(|session, now| session.duplicate(id, now))
    }

    /// Les versions passées d'une entrée, de la plus récente à la plus ancienne, sans secret.
    pub fn revisions(&self, id: Id) -> Result<Vec<RevisionSummary>> {
        self.call(|session, _| session.revisions(id))
    }

    /// L'entrée telle qu'elle était dans une version passée, **secrets compris**.
    pub fn revision(&self, id: Id) -> Result<Item> {
        self.call(|session, _| session.revision(id))
    }

    /// Ramène une entrée au contenu d'une version passée. Le contenu actuel devient une version.
    pub fn restore_revision(&self, id: Id) -> Result<SaveOutcome> {
        self.call(|session, now| session.restore_revision(id, now))
    }
}

/// Les codes de validation et de secours.
#[uniffi::export]
impl KeyForgeSession {
    /// Le code de validation d'une entrée, en ce moment. Ne change rien.
    pub fn code(&self, id: Id) -> Result<ValidationCode> {
        self.call(|session, now| session.code(id, now))
    }

    /// Le code à compteur suivant. Le compteur est enregistré avant que le code ne soit rendu.
    pub fn next_code(&self, id: Id) -> Result<SecretString> {
        self.call(|session, now| session.next_code(id, now))
    }

    /// Consomme un code de secours et le rend : celui de rang `index`, ou le premier encore
    /// valable.
    pub fn use_recovery_code(&self, id: Id, index: Option<Count>) -> Result<SecretString> {
        self.call(|session, now| session.use_recovery_code(id, index, now))
    }

    /// Rend de nouveau valable un code de secours coché par erreur. Ne crée pas de version.
    pub fn release_recovery_code(&self, id: Id, index: Count) -> Result<()> {
        self.call(|session, now| session.release_recovery_code(id, index, now))
    }
}
