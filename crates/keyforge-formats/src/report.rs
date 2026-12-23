//! Ce qu'un import rend : des entrées, et un rapport de tout ce qui n'est pas entré tel
//! quel. Le rapport désigne les entrées par leur identifiant ou leur rang, jamais par leur
//! contenu : il peut s'afficher et se garder.

use crate::wipe::SecretWriter;
use crate::{FormatError, Result};
use core::fmt;
use keyforge_crypto::Sha256Hasher;
use keyforge_domain::{DomainError, Id, Item, Millis, Payload, Vault};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io;

/// Les limites d'un import : ce qu'un fichier hostile peut coûter au plus.
pub struct ImportLimits;

impl ImportLimits {
    /// La taille d'un fichier : 32 Mio.
    pub const FILE: usize = 32 * 1024 * 1024;
    /// Le nombre d'entrées d'un fichier. Au-delà, il est refusé en entier : en lire le
    /// début laisserait croire que tout est là.
    pub const RECORDS: usize = 50_000;
    /// Le nombre de colonnes d'un CSV.
    pub const COLUMNS: usize = 256;
    /// La taille de toutes les entrées rendues : 128 Mio. Un petit fichier peut demander de
    /// recopier la même donnée dans chaque entrée (un nom de colonne, un nom de dossier) :
    /// sa seule taille ne borne pas la mémoire.
    pub const CONTENT: usize = 4 * Self::FILE;
}

/// D'où viennent les données.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// L'app Mots de passe d'Apple, ou l'export CSV de KeyForge (CSV).
    ApplePasswords,
    /// Chrome, Edge et les navigateurs de la même famille (CSV).
    Chrome,
    /// Firefox (CSV).
    Firefox,
    /// Bitwarden (CSV).
    BitwardenCsv,
    /// Bitwarden (JSON non chiffré).
    BitwardenJson,
    /// 1Password (CSV).
    OnePassword,
    /// Dashlane (CSV des identifiants ou des notes).
    Dashlane,
    /// Un CSV dont l'utilisateur a désigné les colonnes.
    GenericCsv,
    /// L'export JSON de KeyForge.
    KeyForgeJson,
    /// Le coffre de KeyForge 1.
    KeyForge1Vault,
    /// La sauvegarde de KeyForge 1.
    KeyForge1Backup,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Source::ApplePasswords => "Mots de passe d'Apple",
            Source::Chrome => "Chrome ou Edge",
            Source::Firefox => "Firefox",
            Source::BitwardenCsv => "Bitwarden (CSV)",
            Source::BitwardenJson => "Bitwarden (JSON)",
            Source::OnePassword => "1Password",
            Source::Dashlane => "Dashlane",
            Source::GenericCsv => "CSV",
            Source::KeyForgeJson => "KeyForge (JSON)",
            Source::KeyForge1Vault => "coffre de KeyForge 1",
            Source::KeyForge1Backup => "sauvegarde de KeyForge 1",
        })
    }
}

/// Où vont les entrées importées, et quand.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// Le coffre qui les reçoit.
    pub vault: Id,
    /// L'instant de l'import : la date des entrées qui n'en ont pas.
    pub now: Millis,
}

/// Le résultat d'un import. Rien n'est encore écrit nulle part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// Les coffres du fichier. Seul l'export JSON de KeyForge en contient.
    pub vaults: Vec<Vault>,
    /// Les entrées, toutes valides au sens de [`Item::validate`], aux identifiants distincts.
    pub items: Vec<Item>,
    /// Ce qui s'est passé.
    pub report: ImportReport,
}

/// Le rapport d'un import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportReport {
    /// Le format reconnu.
    pub source: Source,
    /// Les entrées lues dans le fichier.
    pub read: usize,
    /// Celles qui n'ont pas été importées, et pourquoi.
    pub ignored: Vec<Ignored>,
    /// Ce qui a changé de place ou de forme dans les entrées importées.
    pub notices: Vec<Notice>,
    /// Les entrées importées au contenu identique à une entrée précédente du fichier.
    pub duplicates: Vec<Duplicate>,
}

/// Une entrée du fichier qui n'a pas été importée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ignored {
    /// Son rang dans le fichier, à partir de 1 (sans compter l'en-tête d'un CSV).
    pub position: usize,
    /// La raison.
    pub reason: IgnoreReason,
}

/// Pourquoi une entrée n'a pas été importée.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IgnoreReason {
    /// Aucune donnée.
    #[error("entrée vide")]
    Empty,
    /// Même identifiant et même contenu qu'une entrée précédente : une copie, sans perte.
    #[error("copie exacte d'une autre entrée")]
    SameEntry,
    /// L'entrée n'a pas la forme attendue.
    #[error("entrée illisible")]
    Unreadable,
    /// L'entrée ne respecte pas les règles de KeyForge.
    #[error("entrée refusée : {0}")]
    Invalid(#[from] DomainError),
}

/// Une remarque sur une entrée importée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    /// L'entrée.
    pub item: Id,
    /// La remarque.
    pub kind: NoticeKind,
}

/// Ce qui a changé de place ou de forme. Rien n'est perdu : la donnée d'origine est
/// toujours dans l'entrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoticeKind {
    /// Pas de titre : un titre a été déduit du site ou de l'identifiant.
    TitleDeduced,
    /// Une donnée trop longue pour sa place est dans un champ libre.
    TooLongKeptInField,
    /// Une donnée sans équivalent dans KeyForge est dans un champ libre.
    ExtraKeptInField,
    /// Trop de champs libres : les derniers sont dans les notes.
    FieldsKeptInNotes,
    /// Un code de validation illisible est gardé dans un champ libre.
    UnreadableOtp,
    /// Une date impossible a été ramenée entre 1970 et 9999.
    DateAdjusted,
    /// L'identifiant était absent, illisible ou déjà pris : l'entrée en a un neuf.
    NewIdentifier,
    /// Des données qui ne forment pas une entrée sont gardées dans une note.
    UnknownDataKeptInNote,
    /// Une passkey, que l'app d'origine exporte dans son propre format, est gardée telle
    /// quelle dans un champ libre : KeyForge ne s'en servira pas pour se connecter.
    PasskeyKeptInField,
    /// L'app d'origine redemandait le mot de passe maître avant de montrer cette entrée ;
    /// KeyForge protège toutes les entrées de la même façon.
    ReauthenticationNotImported,
    /// Le coffre de l'entrée n'est pas dans le fichier : elle va dans le coffre choisi.
    VaultReplaced,
}

impl fmt::Display for NoticeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NoticeKind::TitleDeduced => "titre absent : déduit du site ou de l'identifiant",
            NoticeKind::TooLongKeptInField => "donnée trop longue gardée dans un champ libre",
            NoticeKind::ExtraKeptInField => "donnée sans équivalent gardée dans un champ libre",
            NoticeKind::FieldsKeptInNotes => "trop de champs : les derniers sont dans les notes",
            NoticeKind::UnreadableOtp => "code de validation illisible gardé dans un champ libre",
            NoticeKind::DateAdjusted => "date impossible corrigée",
            NoticeKind::NewIdentifier => "nouvel identifiant",
            NoticeKind::UnknownDataKeptInNote => "données non reconnues gardées dans une note",
            NoticeKind::PasskeyKeptInField => "passkey gardée dans un champ libre, sans pouvoir servir",
            NoticeKind::ReauthenticationNotImported => {
                "l'app d'origine redemandait le mot de passe maître pour cette entrée"
            }
            NoticeKind::VaultReplaced => "coffre d'origine inconnu : entrée rangée dans le coffre choisi",
        })
    }
}

/// Une entrée au contenu identique à une autre du même coffre (titre, contenu, notes, champs…).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Duplicate {
    /// L'entrée en double.
    pub item: Id,
    /// La première entrée du même contenu.
    pub of: Id,
}

impl Import {
    /// Retire les entrées signalées en double. Aucune donnée ne disparaît : la première de
    /// chaque groupe reste, avec le même contenu.
    pub fn drop_duplicates(&mut self) {
        let extra: HashSet<Id> = self.report.duplicates.drain(..).map(|d| d.item).collect();
        self.items.retain(|item| !extra.contains(&item.id));
        self.report.notices.retain(|notice| !extra.contains(&notice.item));
    }
}

/// Rassemble les entrées d'un import et tient le rapport.
pub(crate) struct Collector {
    vaults: Vec<Vault>,
    items: Vec<Item>,
    report: ImportReport,
    /// L'empreinte du contenu de chaque identifiant.
    ids: HashMap<Id, [u8; 32]>,
    contents: HashMap<[u8; 32], Id>,
    /// La taille des entrées gardées, en octets de JSON.
    size: usize,
}

impl Collector {
    pub(crate) fn new(source: Source) -> Self {
        let report = ImportReport {
            source,
            read: 0,
            ignored: Vec::new(),
            notices: Vec::new(),
            duplicates: Vec::new(),
        };
        Collector {
            vaults: Vec::new(),
            items: Vec::new(),
            report,
            ids: HashMap::new(),
            contents: HashMap::new(),
            size: 0,
        }
    }

    /// Compte une entrée lue, et refuse le fichier s'il y en a trop. Rend son rang.
    pub(crate) fn next(&mut self) -> Result<usize> {
        self.report.read += 1;
        if self.report.read > ImportLimits::RECORDS {
            return Err(FormatError::TooManyRecords);
        }
        Ok(self.report.read)
    }

    pub(crate) fn ignore(&mut self, position: usize, reason: IgnoreReason) {
        self.report.ignored.push(Ignored { position, reason });
    }

    /// Ajoute une entrée, ou dit pourquoi elle ne l'est pas. Échoue quand le fichier fait
    /// grandir l'import au-delà de [`ImportLimits::CONTENT`].
    pub(crate) fn add(
        &mut self,
        position: usize,
        mut item: Item,
        mut notices: Vec<NoticeKind>,
    ) -> Result<()> {
        if let Err(error) = item.validate() {
            self.ignore(position, error.into());
            return Ok(());
        }
        let (digest, size) = content_digest(&item);
        self.size = self.size.saturating_add(size);
        if self.size > ImportLimits::CONTENT {
            return Err(FormatError::TooLarge);
        }
        if let Some(known) = self.ids.get(&item.id) {
            if *known == digest {
                self.ignore(position, IgnoreReason::SameEntry);
                return Ok(());
            }
            item.id = Id::random();
            notices.push(NoticeKind::NewIdentifier);
        }
        self.ids.insert(item.id, digest);
        match self.contents.get(&digest) {
            Some(&of) => self.report.duplicates.push(Duplicate { item: item.id, of }),
            None => {
                self.contents.insert(digest, item.id);
            }
        }
        self.report.notices.extend(notices.into_iter().map(|kind| Notice { item: item.id, kind }));
        self.items.push(item);
        Ok(())
    }

    pub(crate) fn finish(self) -> Import {
        Import { vaults: self.vaults, items: self.items, report: self.report }
    }

    pub(crate) fn with_vaults(mut self, vaults: Vec<Vault>) -> Self {
        self.vaults = vaults;
        self
    }
}

/// L'empreinte de ce que l'utilisateur voit d'une entrée, et sa taille en octets : ni son
/// identifiant, ni ses dates. Son coffre compte : la même entrée rangée dans deux coffres
/// n'est pas un doublon. L'empreinte ne quitte jamais la mémoire de l'import.
fn content_digest(item: &Item) -> ([u8; 32], usize) {
    #[derive(Serialize)]
    struct Content<'a>(
        Id,
        &'a str,
        &'a Payload,
        &'a keyforge_domain::SecretString,
        &'a [String],
        &'a str,
        &'a [keyforge_domain::CustomField],
        bool,
        bool,
        bool,
    );
    struct Hashing(Sha256Hasher, usize);
    impl io::Write for Hashing {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.update(bytes);
            self.1 = self.1.saturating_add(bytes.len());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let content = Content(
        item.vault,
        &item.title,
        &item.payload,
        &item.notes,
        &item.tags,
        &item.folder,
        &item.fields,
        item.favorite,
        item.archived,
        item.trashed_at.is_some(),
    );
    let mut hasher = Hashing(Sha256Hasher::new(), 0);
    if serde_json::to_writer(&mut hasher, &content).is_err() {
        // Impossible en pratique ; l'identifiant garantit alors une empreinte unique.
        hasher.0.update(item.id.as_bytes());
    }
    (hasher.0.finalize(), hasher.1)
}

/// Un texte JSON secret.
pub(crate) fn to_secret_json<T: Serialize>(value: &T) -> Result<keyforge_domain::SecretString> {
    let mut out = SecretWriter::default();
    serde_json::to_writer(&mut out, value).map_err(|_| FormatError::Malformed("écriture"))?;
    Ok(out.into_secret())
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::{NOW, login};

    /// Un nom de colonne ou de dossier très long, recopié dans chaque entrée : 200 Kio de CSV
    /// (500 lignes) donnaient 100 Mo d'entrées.
    #[test]
    fn taille_totale_bornee() {
        let mut collector = Collector::new(Source::GenericCsv);
        collector.size = ImportLimits::CONTENT - 1000;
        let item = |password: &str| login(Id::random(), "A", "moi", password, "a.fr");
        assert_eq!(collector.add(1, item("p"), Vec::new()), Ok(()));
        assert_eq!(collector.add(2, item(&"p".repeat(1000)), Vec::new()), Err(FormatError::TooLarge));
        assert_eq!(collector.finish().items.len(), 1);
    }

    #[test]
    fn doublons_et_identifiants() {
        let vault = Id::random();
        let a = login(vault, "A", "moi", "p", "a.fr");
        let mut same_content = login(vault, "A", "moi", "p", "a.fr");
        same_content.created_at = Millis(NOW.0 + 5);
        let mut same_id = login(vault, "B", "moi", "p", "b.fr");
        same_id.id = a.id;
        let mut invalid = a.clone();
        invalid.title.clear();

        let mut collector = Collector::new(Source::GenericCsv);
        for item in [a.clone(), same_content.clone(), same_id, a.clone(), invalid] {
            let position = collector.next().unwrap();
            collector.add(position, item, Vec::new()).unwrap();
        }
        let mut import = collector.finish();
        assert_eq!(import.report.read, 5);
        assert_eq!(import.items.len(), 3);
        assert_eq!(import.report.duplicates, [Duplicate { item: same_content.id, of: a.id }]);
        assert_eq!(import.report.notices.len(), 1);
        assert_eq!(import.report.notices[0].kind, NoticeKind::NewIdentifier);
        assert_ne!(import.report.notices[0].item, a.id);
        assert_eq!(
            import.report.ignored,
            [
                Ignored { position: 4, reason: IgnoreReason::SameEntry },
                Ignored { position: 5, reason: IgnoreReason::Invalid(DomainError::Missing("titre")) },
            ]
        );
        import.drop_duplicates();
        assert_eq!(import.items.len(), 2);
        assert!(import.report.duplicates.is_empty());
    }
}
