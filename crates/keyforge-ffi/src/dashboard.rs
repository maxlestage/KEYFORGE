//! Le tableau de bord : constats, score, échéances, journal, fuites.

use crate::backup::BackupRecord;
use crate::error::Result;
use crate::items::ItemKind;
use crate::session::KeyForgeSession;
use crate::tracking::OperationTracker;
use crate::types::{Count, FilePath, Id, Millis};
use keyforge_core::domain::Event;
use keyforge_core::{CoreError, audit, guard};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub(crate) use keyforge_core::audit::KindCount;
pub(crate) use keyforge_core::domain::EventKind;
pub(crate) use keyforge_core::guard::{FindingKind, ReminderKind, ZoneShift};
pub(crate) use keyforge_core::{Deadline, ItemCount};

pub(crate) type EventCategory = audit::Category;
pub(crate) type EventSeverity = audit::Severity;
pub(crate) type FindingSeverity = guard::Severity;
pub(crate) type JournalDay = audit::DaySummary;
pub(crate) type JournalFilter = audit::Filter;
pub(crate) type JournalSummary = audit::Summary;
pub(crate) type LeakReport = guard::LeakCheck;
pub(crate) type LeakedPassword = guard::Exposure;
pub(crate) type ScoreCategory = guard::Category;
pub(crate) type ScoreDeduction = guard::Deduction;
pub(crate) type SecurityScore = guard::Score;
pub(crate) type SecuritySubject = guard::Subject;

/// Un nombre d'entrées d'un type.
#[uniffi::remote(Record)]
pub struct ItemCount {
    /// Leur type.
    pub kind: ItemKind,
    /// Combien.
    pub count: Count,
}

/// Ce qu'un constat ou une échéance concerne.
#[uniffi::remote(Enum)]
pub enum SecuritySubject {
    /// Une entrée.
    Item(Id),
    /// Une identité.
    Identity(Id),
    /// Un contact.
    Contact(Id),
    /// Une sauvegarde.
    Backup(Id),
}

/// Une échéance.
#[uniffi::remote(Record)]
pub struct Deadline {
    /// L'entrée ou l'identité.
    pub subject: SecuritySubject,
    /// Son titre ou son nom.
    pub title: String,
    /// Quand.
    pub at: Millis,
}

/// L'état d'ensemble.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Overview {
    /// Les coffres.
    pub vaults: Count,
    /// Les entrées en usage, par type ; un type sans entrée est absent.
    pub items: Vec<ItemCount>,
    /// Les entrées archivées.
    pub archived: Count,
    /// Les entrées à la corbeille.
    pub trashed: Count,
    /// Les identités en service.
    pub identities: Count,
    /// Les contacts non révoqués.
    pub contacts: Count,
    /// Parmi eux, ceux dont l'empreinte n'a jamais été comparée.
    pub unverified_contacts: Count,
    /// Les messages reçus qui attendent d'être rangés.
    pub waiting_messages: Count,
    /// La dernière sauvegarde **complète**.
    pub last_backup: Option<BackupRecord>,
    /// Ce qui a expiré ou expire dans les 30 jours, le plus pressé d'abord.
    pub deadlines: Vec<Deadline>,
    /// Les dernières lignes du journal, la plus récente d'abord.
    pub recent: Vec<JournalEntry>,
}

/// La gravité d'un constat.
#[uniffi::remote(Enum)]
pub enum FindingSeverity {
    /// Un conseil : ne retire aucun point.
    Advice,
    /// À faire à l'occasion.
    Low,
    /// À corriger.
    Medium,
    /// À corriger vite.
    High,
    /// À corriger maintenant.
    Critical,
}

/// Le type d'un constat.
#[uniffi::remote(Enum)]
pub enum FindingKind {
    /// Un mot de passe facile à deviner.
    WeakPassword,
    /// Le même mot de passe sur plusieurs entrées.
    ReusedPassword,
    /// Des mots de passe qui ne diffèrent que par la casse, les chiffres ou la ponctuation finale.
    SimilarPassword,
    /// Un mot de passe qui n'a pas changé depuis longtemps.
    OldPassword,
    /// Une entrée expirée.
    Expired,
    /// Une entrée, un certificat ou une identité qui expire bientôt.
    ExpiringSoon,
    /// Un certificat expiré.
    CertificateExpired,
    /// Une identité encore en service, mais expirée.
    IdentityExpired,
    /// Une clé dont l'échéance de renouvellement est passée.
    RotationDue,
    /// Un compte sans code de validation ni passkey dans le coffre.
    MissingSecondFactor,
    /// Un site ouvert en `http://`.
    InsecureSite,
    /// Un contact dont l'empreinte n'a jamais été comparée.
    UnverifiedContact,
    /// Aucune sauvegarde complète.
    BackupMissing,
    /// La dernière sauvegarde complète est ancienne.
    BackupStale,
    /// La dernière sauvegarde complète n'a pas été relue depuis son écriture.
    BackupUnverified,
    /// Des éléments ont changé depuis la dernière sauvegarde complète.
    BackupOutdated,
    /// Un secret de développement facile à deviner.
    WeakSecret,
    /// Le même secret dans plusieurs environnements d'un projet. Ses entrées vont ensemble.
    SharedSecret,
    /// Une clé ou un certificat dont l'algorithme, la taille ou la signature ne protège plus.
    WeakKey,
    /// Un certificat dont la validité n'a pas commencé.
    NotYetValid,
    /// Des codes de secours presque tous utilisés, ou tous.
    RecoveryCodesLow,
}

/// Le décalage de l'heure locale à partir d'un instant.
#[uniffi::remote(Record)]
pub struct ZoneShift {
    /// À partir de quand.
    pub from: Millis,
    /// Le décalage avec UTC, en minutes.
    pub utc_offset_minutes: i32,
}

/// Ce qu'il y a à rappeler, sans dire de quoi il s'agit.
#[uniffi::remote(Enum)]
pub enum ReminderKind {
    /// Une échéance tombe ce jour-là.
    ExpiresToday,
    /// Une échéance tombe sept jours plus tard.
    ExpiresInWeek,
    /// Une échéance tombe trente jours plus tard.
    ExpiresInMonth,
    /// Une clé est à renouveler, d'après le rythme choisi.
    RotationDue,
    /// La dernière sauvegarde complète a plus de trente jours, ou il n'y en a toujours pas.
    BackupDue,
}

/// Un jour où rappeler quelque chose. Ni titre, ni identifiant, ni nombre : il peut sortir du coffre.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ReminderDay {
    /// L'année, à l'heure locale (calendrier grégorien).
    pub year: Count,
    /// Le mois, de 1 à 12.
    pub month: Count,
    /// Le jour du mois, de 1 à 31.
    pub day: Count,
    /// Quoi, chaque nature une seule fois.
    pub kinds: Vec<ReminderKind>,
}

impl From<guard::ReminderDay> for ReminderDay {
    fn from(reminder: guard::ReminderDay) -> Self {
        let guard::CivilDay { year, month, day } = reminder.day;
        ReminderDay {
            year: usize::try_from(year).unwrap_or(usize::MAX),
            month: month.into(),
            day: day.into(),
            kinds: reminder.kinds,
        }
    }
}

/// Un constat.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SecurityFinding {
    /// Quoi.
    pub kind: FindingKind,
    /// Le constat, en une phrase.
    pub title: String,
    /// Pourquoi c'est un problème, et quoi faire.
    pub advice: String,
    /// Sa gravité.
    pub severity: FindingSeverity,
    /// Ce qu'il concerne. Vide pour une sauvegarde absente ; plusieurs éléments quand ils vont
    /// ensemble, comme les entrées d'un même mot de passe.
    pub subjects: Vec<SecuritySubject>,
}

/// Une catégorie du score.
#[uniffi::remote(Enum)]
pub enum ScoreCategory {
    /// Mots de passe et secrets faciles à deviner.
    Strength,
    /// Mots de passe réutilisés ou presque, secrets partagés entre environnements.
    Reuse,
    /// Sauvegardes.
    Backup,
    /// Échéances passées, clés et certificats trop faibles.
    Expiry,
    /// Mots de passe anciens.
    Age,
    /// Sites en `http://`.
    Sites,
    /// Contacts jamais vérifiés.
    Contacts,
}

/// Des points perdus, et pourquoi.
#[uniffi::remote(Record)]
pub struct ScoreDeduction {
    /// La catégorie, qui fixe le plafond.
    pub category: ScoreCategory,
    /// Le constat.
    pub kind: FindingKind,
    /// Sa gravité.
    pub severity: FindingSeverity,
    /// Le nombre d'éléments comptés.
    pub count: Count,
    /// Le prix d'un élément.
    pub points_each: u8,
    /// Les points retirés, plafond compris.
    pub points: u8,
    /// Le calcul, en une phrase.
    pub explanation: String,
}

/// Le score de sécurité.
#[uniffi::remote(Record)]
pub struct SecurityScore {
    /// De 0 à 100 : toujours 100 moins la somme des retraits.
    pub value: u8,
    /// Les retraits.
    pub deductions: Vec<ScoreDeduction>,
}

/// L'audit du coffre.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SecurityReport {
    /// Les constats, du plus grave au plus léger.
    pub findings: Vec<SecurityFinding>,
    /// Le score. `nil` : coffre vide, il n'y a rien à noter.
    pub score: Option<SecurityScore>,
    /// Pourquoi les fuites ne sont pas vérifiées, à montrer tel quel.
    pub leaks: String,
    /// Le nombre d'entrées examinées.
    pub items: Count,
    /// Le nombre de mots de passe examinés.
    pub passwords: Count,
}

impl From<guard::Report> for SecurityReport {
    fn from(report: guard::Report) -> Self {
        let findings = report.findings.into_iter().map(|finding| SecurityFinding {
            kind: finding.kind,
            title: finding.kind.title().to_owned(),
            advice: finding.kind.advice().to_owned(),
            severity: finding.severity,
            subjects: finding.subjects,
        });
        SecurityReport {
            findings: findings.collect(),
            score: report.score,
            leaks: report.leaks.message().to_owned(),
            items: report.items,
            passwords: report.passwords,
        }
    }
}

/// Un mot de passe présent dans une liste de fuites.
#[uniffi::remote(Record)]
pub struct LeakedPassword {
    /// L'entrée.
    pub item: Id,
    /// Combien de fois la liste dit l'avoir vu.
    pub seen: u64,
}

/// La comparaison à une liste de fuites.
#[uniffi::remote(Record)]
pub struct LeakReport {
    /// Le nombre de mots de passe comparés.
    pub passwords: Count,
    /// Le nombre d'empreintes lues. À montrer : une liste partielle ne prouve rien pour ce qu'elle
    /// ne contient pas.
    pub hashes: u64,
    /// Les entrées dont le mot de passe est dans la liste.
    pub exposed: Vec<LeakedPassword>,
}

/// Un type d'événement du journal.
#[uniffi::remote(Enum)]
pub enum EventKind {
    /// Coffre ouvert.
    Unlocked,
    /// Ouverture refusée ou échouée.
    UnlockFailed,
    /// Coffre verrouillé.
    Locked,
    /// Coffre créé.
    VaultCreated,
    /// Coffre modifié.
    VaultUpdated,
    /// Coffre supprimé, avec ses entrées.
    VaultDeleted,
    /// Entrée créée.
    ItemCreated,
    /// Entrée modifiée.
    ItemUpdated,
    /// Entrée mise à la corbeille.
    ItemTrashed,
    /// Entrée restaurée.
    ItemRestored,
    /// Entrée effacée pour de bon.
    ItemPurged,
    /// Secret révélé ou copié.
    SecretAccessed,
    /// Remplissage automatique.
    AutoFilled,
    /// Changements reçus des autres appareils.
    Synced,
    /// Sauvegarde exportée.
    BackupCreated,
    /// Sauvegarde vérifiée.
    BackupVerified,
    /// Sauvegarde restaurée.
    BackupRestored,
    /// Import de données.
    Imported,
    /// Export de données.
    Exported,
    /// Identité créée.
    IdentityCreated,
    /// Identité remplacée.
    IdentityRotated,
    /// Identité modifiée (nom, échéance).
    IdentityUpdated,
    /// Identité révoquée.
    IdentityRevoked,
    /// Identité supprimée, avec ses clés.
    IdentityDeleted,
    /// Contact ajouté.
    ContactAdded,
    /// Contact modifié (nom, paquet de clés, clé de signature).
    ContactUpdated,
    /// Contact vérifié.
    ContactVerified,
    /// Contact révoqué.
    ContactRevoked,
    /// Contact supprimé.
    ContactDeleted,
    /// Secret envoyé.
    ShareSent,
    /// Secret reçu.
    ShareReceived,
    /// Message refusé (altéré, rejoué, inconnu).
    ShareRejected,
    /// Message reçu retiré de l'attente : rangé, ou refusé.
    MessageSettled,
    /// Messages reçus effacés sans avoir été rangés : ils attendaient depuis trop longtemps.
    MessageExpired,
    /// Projet créé.
    ProjectCreated,
    /// Projet modifié.
    ProjectUpdated,
    /// Projet supprimé.
    ProjectDeleted,
    /// Clés du coffre renouvelées.
    KeysRotated,
    /// Réglage de sécurité modifié.
    SettingsChanged,
    /// Journal effacé par l'utilisateur.
    JournalCleared,
    /// Anomalie d'intégrité détectée.
    IntegrityAlert,
}

/// La famille d'un événement.
#[uniffi::remote(Enum)]
pub enum EventCategory {
    /// Ouvertures et verrouillages.
    Access,
    /// Vie des coffres, des entrées et des projets.
    Items,
    /// Usage des secrets.
    Usage,
    /// Sauvegardes, imports, exports.
    Backup,
    /// Identités et contacts.
    Identity,
    /// Messages.
    Share,
    /// Clés, réglages, intégrité.
    Security,
}

/// L'attention que mérite un événement.
#[uniffi::remote(Enum)]
pub enum EventSeverity {
    /// La vie normale du coffre.
    Info,
    /// À remarquer : irréversible, ou des secrets sont sortis du coffre.
    Notice,
    /// À regarder : un refus ou une anomalie.
    Warning,
}

/// Un type d'événement, pour un filtre.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct JournalEventInfo {
    /// Le type.
    pub kind: EventKind,
    /// Son nom, à montrer.
    pub label: String,
    /// Sa famille.
    pub category: EventCategory,
    /// L'attention qu'il mérite.
    pub severity: EventSeverity,
}

/// Tous les types d'événements, dans l'ordre d'affichage.
#[uniffi::export]
pub fn journal_events() -> Vec<JournalEventInfo> {
    audit::ALL_KINDS
        .into_iter()
        .map(|kind| JournalEventInfo {
            kind,
            label: audit::label(kind).to_owned(),
            category: audit::category(kind),
            severity: audit::severity(kind),
        })
        .collect()
}

/// Une ligne du journal.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct JournalEntry {
    /// L'identifiant.
    pub id: Id,
    /// Quand.
    pub at: Millis,
    /// Quoi.
    pub kind: EventKind,
    /// Le nom de l'événement, à montrer.
    pub label: String,
    /// Sa famille.
    pub category: EventCategory,
    /// L'attention qu'il mérite.
    pub severity: EventSeverity,
    /// L'enregistrement concerné : une entrée, un coffre, un contact…
    pub subject: Option<Id>,
    /// Une quantité (entrées importées…) ou, si `is_repetition`, un nombre de fois.
    pub count: Option<u64>,
    /// Vrai si la ligne regroupe des répétitions.
    pub is_repetition: bool,
}

impl From<Event> for JournalEntry {
    fn from(event: Event) -> Self {
        JournalEntry {
            id: event.id,
            at: event.at,
            kind: event.kind,
            label: audit::label(event.kind).to_owned(),
            category: audit::category(event.kind),
            severity: audit::severity(event.kind),
            subject: event.subject,
            count: event.count,
            is_repetition: audit::is_repetitive(event.kind),
        }
    }
}

/// Quelles lignes du journal.
#[uniffi::remote(Record)]
pub struct JournalFilter {
    /// Seulement ces types (vide : tous).
    #[uniffi(default)]
    pub kinds: Vec<EventKind>,
    /// Seulement cette famille.
    #[uniffi(default)]
    pub category: Option<EventCategory>,
    /// Seulement à partir de cette gravité.
    #[uniffi(default)]
    pub min_severity: Option<EventSeverity>,
    /// Seulement cet enregistrement.
    #[uniffi(default)]
    pub subject: Option<Id>,
    /// À partir de cet instant, compris.
    #[uniffi(default)]
    pub from: Option<Millis>,
    /// Jusqu'à cet instant, non compris.
    #[uniffi(default)]
    pub until: Option<Millis>,
    /// Au plus ce nombre de lignes, les plus récentes.
    #[uniffi(default)]
    pub limit: Option<Count>,
}

/// Combien de fois un type d'événement a eu lieu.
#[uniffi::remote(Record)]
pub struct KindCount {
    /// Le type.
    pub kind: EventKind,
    /// Combien de fois.
    pub count: u64,
}

/// Un jour du journal.
#[uniffi::remote(Record)]
pub struct JournalDay {
    /// Minuit de ce jour, à l'heure locale demandée.
    pub start: Millis,
    /// Le nombre d'événements.
    pub total: u64,
    /// Le détail par type, du plus fréquent au plus rare.
    pub by_kind: Vec<KindCount>,
}

/// Le résumé du journal.
#[uniffi::remote(Record)]
pub struct JournalSummary {
    /// Le nombre d'événements, répétitions comprises.
    pub total: u64,
    /// Le plus ancien.
    pub first: Option<Millis>,
    /// Le plus récent.
    pub last: Option<Millis>,
    /// Le détail par type, du plus fréquent au plus rare.
    pub by_kind: Vec<KindCount>,
    /// Le détail par jour, du plus récent au plus ancien. Un jour sans événement est absent.
    pub by_day: Vec<JournalDay>,
}

/// Le tableau de bord et le journal.
#[uniffi::export]
impl KeyForgeSession {
    /// L'état d'ensemble.
    pub fn overview(&self) -> Result<Overview> {
        self.call(|session, now| {
            let overview = session.overview(now)?;
            Ok(Overview {
                vaults: overview.vaults,
                items: overview.items,
                archived: overview.archived,
                trashed: overview.trashed,
                identities: overview.identities,
                contacts: overview.contacts,
                unverified_contacts: overview.unverified_contacts,
                waiting_messages: overview.waiting_messages,
                last_backup: overview.last_backup,
                deadlines: overview.deadlines,
                recent: overview.recent.into_iter().map(JournalEntry::from).collect(),
            })
        })
    }

    /// L'audit du coffre : les constats, et un score dont chaque point perdu est expliqué.
    pub fn security_report(&self) -> Result<SecurityReport> {
        self.call(|session, now| Ok(session.security_report(now)?.into()))
    }

    /// Ce qu'il faut rappeler plus tard, un élément par jour, du plus proche au plus lointain, 64 au plus : les
    /// échéances à 30 jours, 7 jours et le jour même, les renouvellements, l'âge de la sauvegarde. À reprogrammer
    /// en entier après chaque ouverture et chaque changement.
    ///
    /// `zone` : les décalages de l'heure locale, dans l'ordre ou non : celui de maintenant, puis un par changement
    /// d'heure à venir (`TimeZone.nextDaylightSavingTimeTransition`). Vide : UTC. Au-delà de 14 heures : `invalid`.
    pub fn reminders(&self, zone: Vec<ZoneShift>) -> Result<Vec<ReminderDay>> {
        self.call(|session, now| {
            Ok(session.reminders(&zone, now)?.into_iter().map(ReminderDay::from).collect())
        })
    }

    /// Compare les mots de passe à une liste d'empreintes que l'utilisateur a téléchargée lui-même.
    /// Rien n'est envoyé. Peut durer des minutes, pendant lesquelles les autres appels attendent :
    /// `cancelLeakCheck` et `lock` l'arrêtent (`refused`). `tracker` la suit, et l'arrête aussi
    /// (`cancelled`).
    #[uniffi::method(default(tracker = None))]
    pub fn check_leaks(&self, list: FilePath, tracker: Option<Arc<OperationTracker>>) -> Result<LeakReport> {
        self.call(|session, _| {
            self.cancel.store(false, Ordering::SeqCst);
            // `lock` a pu passer juste avant la ligne précédente.
            if self.is_closing() {
                return Err(CoreError::locked());
            }
            self.tracked(session, tracker, |session| session.check_leaks(&list, &self.cancel))
        })
    }

    /// Arrête `checkLeaks`, depuis une autre tâche. Sans effet si la comparaison n'a pas commencé.
    pub fn cancel_leak_check(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Les lignes du journal qui répondent au filtre, de la plus récente à la plus ancienne.
    pub fn journal(&self, filter: JournalFilter) -> Result<Vec<JournalEntry>> {
        self.call(|session, _| Ok(session.events(&filter)?.into_iter().map(JournalEntry::from).collect()))
    }

    /// Le journal filtré, résumé par type et par jour. `utc_offset_minutes` : le décalage de l'heure
    /// locale.
    pub fn journal_summary(&self, filter: JournalFilter, utc_offset_minutes: i32) -> Result<JournalSummary> {
        self.call(|session, _| session.journal_summary(&filter, utc_offset_minutes))
    }

    /// Efface le journal ; rend le nombre de lignes effacées. Il en reste une, qui le dit.
    pub fn clear_journal(&self) -> Result<u64> {
        self.call(|session, now| session.clear_journal(now))
    }
}
