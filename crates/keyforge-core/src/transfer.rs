//! Importer des entrées d'une autre app, et en exporter **en clair**.
//!
//! Un import se fait en trois appels : [`Session::read_import`] lit le fichier,
//! [`Session::preview_import`] dit ce qui entrerait, [`Session::import`] écrit. Il n'efface et ne
//! remplace jamais rien. Pour reprendre une sauvegarde de KeyForge 1 en laissant gagner les
//! entrées les plus récentes, la restaurer ([`Session::open_backup`]).

use crate::backup::{KeyCost, known_ids, open_v1};
use crate::documents::{read_regular, write_text};
use crate::{CoreError, ErrorCode, ItemSummary, Result, Session};
use core::fmt;
use keyforge_crypto::Sha256Hasher;
use keyforge_domain::{EventKind, FileRecord, Id, Identity, Item, ItemKind, Millis, Payload, Project};
use keyforge_formats::{
    ColumnMap, FormatError, Ignored, Import, ImportLimits, NoticeKind, Source, Target, csv_headers,
    export_plaintext_csv, export_plaintext_json, import, import_csv_with, is_backup_v1,
};
use keyforge_recovery::is_backup;
use keyforge_vault::ItemFilter;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

/// Ce qu'il faut pour lire certains fichiers.
#[derive(Clone, Copy, Debug, Default)]
pub struct ImportOptions<'a> {
    /// La phrase d'une sauvegarde de KeyForge 1 ; sans elle, [`ErrorCode::PassphraseRequired`].
    pub phrase: Option<&'a str>,
    /// Le plus que cette phrase puisse coûter.
    pub limit: KeyCost,
    /// Les colonnes d'un CSV non reconnu ([`ErrorCode::Unsupported`]), que l'utilisateur a
    /// désignées d'après [`read_csv_columns`].
    pub columns: Option<&'a ColumnMap>,
}

/// Un fichier lu, prêt à importer. Contient des secrets : à lâcher au plus tard en verrouillant.
pub struct PendingImport(Import);

impl fmt::Debug for PendingImport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingImport").field("items", &self.0.items.len()).finish_non_exhaustive()
    }
}

/// Ce que deviendrait une entrée du fichier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImportStatus {
    /// Elle est nouvelle.
    New,
    /// Le coffre, ou le début du fichier, contient déjà exactement le même contenu.
    Duplicate,
    /// Elle n'est pas importable : c'est un document ou une identité, dont le fichier ou les clés
    /// ne sont pas dans un export en clair.
    Incomplete,
}

/// Une entrée du fichier, sans ses secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportLine {
    /// L'entrée.
    pub summary: ItemSummary,
    /// Son sort.
    pub status: ImportStatus,
    /// Ce qui a changé de place ou de forme à la lecture.
    pub notices: Vec<NoticeKind>,
}

/// Ce qu'un import ferait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    /// Le format reconnu.
    pub source: Source,
    /// Les entrées, dans l'ordre du fichier.
    pub lines: Vec<ImportLine>,
    /// Les lignes illisibles, par leur rang.
    pub ignored: Vec<Ignored>,
}

/// Un import fait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    /// Les entrées créées. Les mettre à la corbeille défait l'import.
    pub created: Vec<Id>,
    /// Les doublons écartés.
    pub duplicates: usize,
    /// Les entrées impossibles à importer ([`ImportStatus::Incomplete`]).
    pub incomplete: usize,
}

/// Le format d'un export en clair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaintextFormat {
    /// Le CSV de l'app Mots de passe d'Apple, que tous les gestionnaires lisent.
    Csv,
    /// Le JSON de KeyForge : tout, sauf les fichiers.
    Json,
}

/// Un export **en clair** : quiconque a le fichier lit tous les secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaintextExport {
    /// Le fichier, dans le dossier de travail. À effacer dès qu'il a servi :
    /// [`Session::clear_exports`].
    pub path: PathBuf,
    /// Le nombre d'entrées écrites.
    pub count: usize,
    /// CSV : les entrées dont une partie est dans la colonne des notes, faute de colonne.
    pub flattened: Vec<Id>,
    /// CSV : les entrées qu'un tableur pourrait exécuter comme une formule.
    pub formula_like: Vec<Id>,
    /// Les documents, dont le fichier n'est **pas** dans l'export.
    pub documents: Vec<Id>,
}

/// Les colonnes d'un CSV, et leur sens probable, à faire confirmer.
pub fn read_csv_columns(path: &Path) -> Result<(Vec<String>, ColumnMap)> {
    let headers = csv_headers(&read_regular(path, ImportLimits::FILE)?)?;
    let guess = ColumnMap::guess(&headers);
    Ok((headers, guess))
}

impl Session {
    /// Lit un fichier à importer, dont le format est reconnu à son contenu. N'écrit rien.
    pub fn read_import(
        &self,
        path: &Path,
        options: &ImportOptions<'_>,
        now: Millis,
    ) -> Result<PendingImport> {
        let data = read_regular(path, ImportLimits::FILE)?;
        if is_backup(&data) {
            let message = "ce fichier est une sauvegarde de KeyForge : la restaurer au lieu de l'importer";
            return Err(CoreError::new(ErrorCode::Refused, message));
        }
        // Le vrai coffre n'est choisi qu'au moment d'écrire.
        let target = Target { vault: Id::random(), now };
        if let Some(columns) = options.columns {
            return Ok(PendingImport(import_csv_with(&data, columns, &target)?));
        }
        let read = match (import(&data, &target), options.phrase) {
            (Err(FormatError::PhraseRequired), Some(phrase)) => {
                let text = core::str::from_utf8(&data).ok().filter(|text| is_backup_v1(text));
                let text = text.ok_or(FormatError::Unrecognized)?;
                open_v1(text, phrase, options.limit)?.into_import(&target)?
            }
            (read, _) => read?,
        };
        Ok(PendingImport(read))
    }

    /// Ce qu'importer ce fichier dans `vault` ferait. N'écrit rien.
    pub fn preview_import(&self, pending: &PendingImport, vault: Id) -> Result<ImportPreview> {
        let PendingImport(import) = pending;
        let mut notices: HashMap<Id, Vec<NoticeKind>> = HashMap::new();
        for notice in &import.report.notices {
            notices.entry(notice.item).or_default().push(notice.kind);
        }
        let statuses = self.statuses(&import.items, vault)?;
        let summaries = self.summaries(&import.items)?;
        let lines = summaries.into_iter().zip(statuses).map(|(summary, status)| ImportLine {
            notices: notices.remove(&summary.id).unwrap_or_default(),
            summary: ItemSummary { vault, ..summary },
            status,
        });
        Ok(ImportPreview {
            source: import.report.source,
            lines: lines.collect(),
            ignored: import.report.ignored.clone(),
        })
    }

    /// Importe un fichier lu dans `vault`, en une transaction. Les doublons ne sont pris que si
    /// `keep_duplicates` le demande.
    ///
    /// Les dates du fichier sont gardées, sauf celles du futur ; une entrée à la corbeille y
    /// reste, et repart pour [`crate::TRASH_DAYS`] jours.
    pub fn import(
        &mut self,
        pending: &PendingImport,
        vault: Id,
        keep_duplicates: bool,
        now: Millis,
    ) -> Result<ImportOutcome> {
        let items = &pending.0.items;
        let statuses = self.statuses(items, vault)?;
        let engine = self.engine()?;
        let mut taken = known_ids(engine);
        let projects: HashSet<Id> = engine.ids::<Project>().into_iter().collect();
        self.change(now, |change| {
            let mut outcome = ImportOutcome::default();
            // Un fichier de KeyForge garde les identifiants : le relire, c'est vouloir ses entrées, même
            // effacées sur un autre appareil. Un doublon, encore là, compte aussi.
            let mut wanted = Vec::new();
            for (item, status) in items.iter().zip(statuses) {
                match status {
                    ImportStatus::Incomplete => outcome.incomplete += 1,
                    ImportStatus::Duplicate if !keep_duplicates => {
                        outcome.duplicates += 1;
                        wanted.extend(change.tx.item(item.id).map(|item| item.id));
                    }
                    _ => {
                        let mut item = settled(item, vault, now);
                        if !taken.insert(item.id) {
                            item.id = Id::random();
                        }
                        if let Payload::ApiSecret(secret) = &mut item.payload {
                            secret.project = secret.project.filter(|project| projects.contains(project));
                        }
                        change.tx.put(&item)?;
                        outcome.created.push(item.id);
                        wanted.push(item.id);
                    }
                }
            }
            if !wanted.is_empty() {
                change.unremarkable();
                change.sync_state()?.restored(wanted, now);
            }
            if !outcome.created.is_empty() {
                let count = outcome.created.len() as u64;
                change.log(EventKind::Imported, Some(vault), Some(count))?;
            }
            Ok(outcome)
        })
    }

    /// Écrit les entrées choisies **en clair**, sans aucune protection. À l'appelant d'avoir
    /// prévenu, redemandé l'authentification et proposé plutôt une sauvegarde chiffrée.
    pub fn export_plaintext(
        &mut self,
        format: PlaintextFormat,
        filter: &ItemFilter,
        now: Millis,
    ) -> Result<PlaintextExport> {
        let engine = self.engine()?;
        let items: Vec<Item> = engine.items(filter).into_iter().cloned().collect();
        if items.is_empty() {
            return Err(CoreError::new(ErrorCode::Refused, "aucune entrée à exporter"));
        }
        let documents = items.iter().filter(|item| item.kind() == ItemKind::Document);
        let documents = documents.map(|item| item.id).collect();
        let (name, text, flattened, formula_like) = match format {
            PlaintextFormat::Csv => {
                let csv = export_plaintext_csv(&items);
                ("KeyForge en clair.csv", csv.text, csv.flattened, csv.formula_like)
            }
            PlaintextFormat::Json => {
                let used: HashSet<Id> = items.iter().map(|item| item.vault).collect();
                let vaults = engine.vaults().into_iter().filter(|vault| used.contains(&vault.id));
                let vaults: Vec<_> = vaults.cloned().collect();
                let json = export_plaintext_json(&vaults, &items, now)?;
                ("KeyForge en clair.json", json, Vec::new(), Vec::new())
            }
        };
        let count = items.len();
        let path = self.export_copy(name, filter.vault, Some(count as u64), now, |_, path| {
            write_text(path, text.expose())
        })?;
        Ok(PlaintextExport { path, count, flattened, formula_like, documents })
    }

    /// Le sort de chaque entrée, dans l'ordre.
    fn statuses(&self, items: &[Item], vault: Id) -> Result<Vec<ImportStatus>> {
        let engine = self.engine()?;
        engine.vault(vault).ok_or_else(CoreError::not_found)?;
        let mine = ItemFilter { vault: Some(vault), ..ItemFilter::everything() };
        let mut known: HashSet<[u8; 32]> =
            engine.items(&mine).into_iter().map(content_digest).collect::<Result<_>>()?;
        let files: HashSet<Id> = engine.ids::<FileRecord>().into_iter().collect();
        let identities: HashSet<Id> = engine.ids::<Identity>().into_iter().collect();
        let status = |item: &Item| {
            let complete = match &item.payload {
                Payload::Document(document) => files.contains(&document.file),
                Payload::Identity(reference) => identities.contains(&reference.identity),
                _ => true,
            };
            Ok(match complete {
                false => ImportStatus::Incomplete,
                true if known.insert(content_digest(item)?) => ImportStatus::New,
                true => ImportStatus::Duplicate,
            })
        };
        items.iter().map(status).collect()
    }
}

/// L'entrée telle qu'elle sera rangée. Une date future ferait gagner cette copie à toutes les
/// fusions suivantes ; une vieille date de corbeille la ferait effacer à la prochaine ouverture.
fn settled(item: &Item, vault: Id, now: Millis) -> Item {
    Item {
        vault,
        created_at: item.created_at.min(now),
        updated_at: item.updated_at.min(now),
        trashed_at: item.trashed_at.map(|_| now),
        ..item.clone()
    }
}

/// L'empreinte de ce qu'une entrée contient : ni identifiant, ni coffre, ni dates, ni favori ou
/// archivage. La corbeille compte : réimporter une entrée jetée doit la rendre. Tirée de secrets,
/// l'empreinte ne quitte pas la mémoire.
fn content_digest(item: &Item) -> Result<[u8; 32]> {
    struct Hashing(Sha256Hasher);
    impl io::Write for Hashing {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut payload = item.payload.clone();
    match &mut payload {
        Payload::Login(login) => login.password_changed_at = None,
        Payload::ApiSecret(secret) => (secret.rotated_at, secret.project) = (None, None),
        _ => {}
    }
    let state = (item.trashed_at.is_some(), item.expires_at);
    let content = (&item.title, &payload, &item.notes, &item.tags, &item.folder, &item.fields, state);
    let mut hashing = Hashing(Sha256Hasher::new());
    serde_json::to_writer(&mut hashing, &content).map_err(|_| CoreError::invalid("entrée illisible"))?;
    Ok(hashing.0.finalize())
}
