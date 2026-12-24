//! Les fichiers confidentiels. Ils passent par des adresses, jamais par des octets en mémoire.

use crate::error::Result;
use crate::items::SaveOutcome;
use crate::session::KeyForgeSession;
use crate::tracking::OperationTracker;
use crate::types::{FilePath, Id, Millis};
use std::sync::Arc;

pub(crate) use keyforge_core::{DamagedFile, DocumentDetails, NewDocument};

/// Un document à ajouter.
#[uniffi::remote(Record)]
pub struct NewDocument {
    /// Le coffre qui le contiendra.
    pub vault: Id,
    /// Le type MIME.
    pub mime: String,
    /// Le titre ; vide : le nom du fichier.
    #[uniffi(default)]
    pub title: String,
    /// Le nom du fichier ; vide : celui de l'adresse.
    #[uniffi(default)]
    pub file_name: String,
}

/// Le fichier d'un document.
#[uniffi::remote(Record)]
pub struct DocumentDetails {
    /// L'identifiant du fichier.
    pub file: Id,
    /// Son nom, sans danger pour le système de fichiers.
    pub file_name: String,
    /// Son type MIME.
    pub mime: String,
    /// Sa taille en clair, en octets.
    pub size: u64,
    /// Quand il a été ajouté.
    pub added_at: Millis,
}

/// Un fichier perdu ou altéré.
#[uniffi::remote(Record)]
pub struct DamagedFile {
    /// Le fichier.
    pub file: Id,
    /// Les entrées dont le contenu, actuel ou passé, le cite.
    pub items: Vec<Id>,
    /// Vrai s'il a disparu, faux s'il est là mais altéré ou illisible.
    pub missing: bool,
}

/// Les documents. Corbeille, effacement et déplacement : comme toute entrée.
#[uniffi::export]
impl KeyForgeSession {
    /// Chiffre et range un fichier, et crée l'entrée qui le montre ; rend son identifiant.
    /// L'original n'est pas touché. `tracker` le suit et l'arrête : il n'en reste alors rien.
    #[uniffi::method(default(tracker = None))]
    pub fn add_document(
        &self,
        file: FilePath,
        document: NewDocument,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<Id> {
        self.call(|session, now| {
            self.tracked(session, tracker, |session| session.add_document(&file, &document, now))
        })
    }

    /// Remplace le fichier d'un document. L'ancien reste dans l'historique.
    #[uniffi::method(default(tracker = None))]
    pub fn replace_document(
        &self,
        id: Id,
        file: FilePath,
        file_name: String,
        mime: String,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<SaveOutcome> {
        self.call(|session, now| {
            self.tracked(session, tracker, |session| {
                session.replace_document(id, &file, &file_name, &mime, now)
            })
        })
    }

    /// Le fichier d'un document. `damaged` s'il n'est pas dans KeyForge.
    pub fn document(&self, id: Id) -> Result<DocumentDetails> {
        self.call(|session, _| session.document(id))
    }

    /// Relit et vérifie le fichier d'un document.
    pub fn verify_document(&self, id: Id) -> Result<()> {
        self.call(|session, _| session.verify_document(id))
    }

    /// Relit **tous** les fichiers et rend ceux qui sont perdus ou altérés. Peut être long : `tracker` le
    /// suit et l'arrête.
    #[uniffi::method(default(tracker = None))]
    pub fn damaged_documents(&self, tracker: Option<Arc<OperationTracker>>) -> Result<Vec<DamagedFile>> {
        self.call(|session, _| self.tracked(session, tracker, |session| session.damaged_documents()))
    }

    /// Déchiffre un document dans une copie de travail, **en clair**. À effacer avec
    /// `clearExports` dès qu'elle a servi ; `lock` le fait aussi. `tracker` suit la copie et l'arrête :
    /// rien n'en reste alors sur le disque.
    #[uniffi::method(default(tracker = None))]
    pub fn export_document(&self, id: Id, tracker: Option<Arc<OperationTracker>>) -> Result<FilePath> {
        self.call(|session, now| self.tracked(session, tracker, |session| session.export_document(id, now)))
    }

    /// `exportDocument`, pour le fichier que l'entrée avait dans une version passée.
    #[uniffi::method(default(tracker = None))]
    pub fn export_document_version(
        &self,
        revision: Id,
        tracker: Option<Arc<OperationTracker>>,
    ) -> Result<FilePath> {
        self.call(|session, now| {
            self.tracked(session, tracker, |session| session.export_document_version(revision, now))
        })
    }

    /// Efface toutes les copies de travail en clair : documents, exports, fichiers `.env`.
    pub fn clear_exports(&self) -> Result<()> {
        self.call(|session, _| session.clear_exports())
    }
}
