//! Importer d'ailleurs, exporter en clair.

use crate::backup::KeyCost;
use crate::error::Result;
use crate::guard::{Slot, contain};
use crate::items::{ItemFilter, ItemSummary};
use crate::session::{Closable, KeyForgeSession};
use crate::types::{Count, FilePath, Id, SecretString};
use std::sync::Arc;

pub(crate) use keyforge_core::{ImportOutcome, ImportStatus, PlaintextExport, PlaintextFormat};

pub(crate) type CsvColumnMap = keyforge_core::formats::ColumnMap;

/// Le rang des colonnes d'un CSV, à partir de 0.
#[uniffi::remote(Record)]
pub struct CsvColumnMap {
    /// Vrai si la première ligne donne le nom des colonnes.
    pub has_header: bool,
    /// Le titre.
    pub title: Option<Count>,
    /// Le site.
    pub url: Option<Count>,
    /// L'identifiant.
    pub username: Option<Count>,
    /// Le mot de passe.
    pub password: Option<Count>,
    /// Les notes.
    pub notes: Option<Count>,
    /// Le code de validation.
    pub otp: Option<Count>,
    /// Le dossier.
    pub folder: Option<Count>,
    /// Les étiquettes, séparées par des virgules ou des points-virgules.
    pub tags: Option<Count>,
    /// Favori.
    pub favorite: Option<Count>,
}

/// Les colonnes d'un CSV.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CsvColumns {
    /// Leurs noms, ou la première ligne.
    pub names: Vec<String>,
    /// Leur sens probable, à faire confirmer.
    pub suggested: CsvColumnMap,
}

/// Les colonnes d'un CSV que `readImport` n'a pas reconnu (`unsupported`).
#[uniffi::export]
pub fn read_csv_columns(file: FilePath) -> Result<CsvColumns> {
    let (names, suggested) = contain(|| keyforge_core::read_csv_columns(&file))?;
    Ok(CsvColumns { names, suggested })
}

/// Comment lire un fichier à importer.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct ImportOptions {
    /// La phrase d'une sauvegarde de KeyForge 1 ; sans elle, `passphraseRequired`.
    #[uniffi(default)]
    pub phrase: Option<SecretString>,
    /// Le calcul le plus lourd accepté pour cette phrase (`nil` : la limite conseillée).
    #[uniffi(default)]
    pub limit: Option<KeyCost>,
    /// Les colonnes d'un CSV non reconnu.
    #[uniffi(default)]
    pub columns: Option<CsvColumnMap>,
}

/// Le sort d'une entrée à importer.
#[uniffi::remote(Enum)]
pub enum ImportStatus {
    /// Elle est nouvelle.
    New,
    /// Le coffre, ou le début du fichier, contient déjà exactement le même contenu.
    Duplicate,
    /// Elle n'est pas importable : un document ou une identité, dont le contenu n'est pas là.
    Incomplete,
}

/// Une entrée à importer.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ImportLine {
    /// L'entrée.
    pub summary: ItemSummary,
    /// Son sort.
    pub status: ImportStatus,
    /// Ce qui a changé de place ou de forme à la lecture, à montrer tel quel.
    pub notices: Vec<String>,
}

/// Une ligne illisible.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct IgnoredLine {
    /// Son rang dans le fichier, à partir de 1.
    pub position: Count,
    /// La raison, à montrer telle quelle.
    pub reason: String,
}

/// Ce qu'un import ferait.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ImportPreview {
    /// Le nom du format reconnu.
    pub source: String,
    /// Les entrées, dans l'ordre du fichier.
    pub lines: Vec<ImportLine>,
    /// Les lignes illisibles.
    pub ignored: Vec<IgnoredLine>,
}

/// Un import fait.
#[uniffi::remote(Record)]
pub struct ImportOutcome {
    /// Les entrées créées. Les mettre à la corbeille défait l'import.
    pub created: Vec<Id>,
    /// Les doublons écartés.
    pub duplicates: Count,
    /// Les entrées impossibles à importer.
    pub incomplete: Count,
}

/// Un format d'export en clair.
#[uniffi::remote(Enum)]
pub enum PlaintextFormat {
    /// Le CSV de l'app Mots de passe d'Apple, que tous les gestionnaires lisent.
    Csv,
    /// Le JSON de KeyForge : tout, sauf les fichiers.
    Json,
}

/// Un export en clair.
#[uniffi::remote(Record)]
pub struct PlaintextExport {
    /// Le fichier, dans le dossier de travail. À effacer avec `clearExports` dès qu'il a servi.
    pub path: FilePath,
    /// Le nombre d'entrées écrites.
    pub count: Count,
    /// CSV : les entrées dont une partie est dans la colonne des notes, faute de colonne.
    pub flattened: Vec<Id>,
    /// CSV : les entrées qu'un tableur pourrait exécuter comme une formule.
    pub formula_like: Vec<Id>,
    /// Les documents, dont le fichier n'est **pas** dans l'export.
    pub documents: Vec<Id>,
}

/// Un fichier lu, pas encore importé. Contient des secrets ; `lock` le ferme.
#[derive(uniffi::Object)]
pub struct PendingImport(Arc<Slot<keyforge_core::PendingImport>>);

#[uniffi::export]
impl PendingImport {
    /// L'oublie tout de suite.
    pub fn close(&self) {
        self.0.close();
    }
}

/// Les imports et les exports en clair.
#[uniffi::export]
impl KeyForgeSession {
    /// Lit un fichier à importer, dont le format est reconnu à son contenu. N'écrit rien.
    pub fn read_import(&self, file: FilePath, options: ImportOptions) -> Result<Arc<PendingImport>> {
        self.call(|session, now| {
            let options = keyforge_core::ImportOptions {
                phrase: options.phrase.as_ref().map(SecretString::expose),
                limit: options.limit.unwrap_or_default(),
                columns: options.columns.as_ref(),
            };
            let pending = Arc::new(Slot::new(session.read_import(&file, &options, now)?));
            self.attach(&pending);
            Ok(Arc::new(PendingImport(pending)))
        })
    }

    /// Ce qu'importer ce fichier dans un coffre ferait. N'écrit rien.
    pub fn preview_import(&self, pending: Arc<PendingImport>, vault: Id) -> Result<ImportPreview> {
        self.call(|session, _| {
            let preview = pending.0.within_call(|pending| session.preview_import(pending, vault))?;
            Ok(ImportPreview {
                source: preview.source.to_string(),
                lines: preview.lines.into_iter().map(ImportLine::from).collect(),
                ignored: preview.ignored.into_iter().map(IgnoredLine::from).collect(),
            })
        })
    }

    /// Importe un fichier lu dans un coffre. Les doublons ne sont pris que si `keep_duplicates` le
    /// demande.
    #[uniffi::method(default(keep_duplicates = false))]
    pub fn import_items(
        &self,
        pending: Arc<PendingImport>,
        vault: Id,
        keep_duplicates: bool,
    ) -> Result<ImportOutcome> {
        self.call(|session, now| {
            pending.0.within_call(|pending| session.import(pending, vault, keep_duplicates, now))
        })
    }

    /// Écrit les entrées choisies **en clair**, sans aucune protection. À l'app d'avoir prévenu,
    /// redemandé l'authentification et proposé plutôt une sauvegarde chiffrée.
    pub fn export_plaintext(&self, format: PlaintextFormat, filter: ItemFilter) -> Result<PlaintextExport> {
        self.call(|session, now| session.export_plaintext(format, &filter, now))
    }
}

impl From<keyforge_core::ImportLine> for ImportLine {
    fn from(line: keyforge_core::ImportLine) -> Self {
        let notices = line.notices.iter().map(ToString::to_string).collect();
        ImportLine { summary: line.summary, status: line.status, notices }
    }
}

impl From<keyforge_core::formats::Ignored> for IgnoredLine {
    fn from(line: keyforge_core::formats::Ignored) -> Self {
        IgnoredLine { position: line.position, reason: line.reason.to_string() }
    }
}
