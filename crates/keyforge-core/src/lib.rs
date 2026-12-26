//! Orchestration du moteur : une session KeyForge ouverte.
//!
//! [`Session`] est la seule porte de l'app vers les données. Chaque module y ajoute ses
//! opérations par un bloc `impl Session` :
//!
//! | Module | Opérations |
//! |---|---|
//! | `session` | créer, ouvrir, fermer, renouveler les clés, vérifier |
//! | `change` | la transaction qui porte aussi le journal |
//! | `vaults`, `items`, `labels`, `codes` | coffres, entrées, dossiers et étiquettes, codes de validation et de secours |
//! | `sync`, `preferences` | la fusion avec le trousseau iCloud, et les réglages partagés |
//! | les autres | un module de KeyForge chacun |
//!
//! Trois règles valent partout. **Les listes rendent des résumés sans secret** ; un secret ne
//! sort que par un appel qui nomme son entrée. **Un changement est entier ou nul**, ligne de
//! journal comprise. **Après chaque changement**, l'appelant range [`Session::generation`] hors
//! de la base.

mod autofill;
mod backup;
mod change;
mod codes;
mod dashboard;
mod documents;
mod error;
mod identities;
mod items;
mod labels;
mod migration;
mod preferences;
mod privacy;
mod projects;
mod session;
mod sharing;
mod site;
mod summary;
mod sync;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod transfer;
mod vaults;

pub use autofill::{
    Autofill, AutofillCredential, AutofillEntry, AutofillIdentity, AutofillImport, AutofillKind,
    AutofillList, CreatedPasskey, Deposit, Destination, Ingested, PasskeyChoice, PasskeyRequest, Pending,
    SavePlan, SaveRequest, Wanted,
};
pub use backup::{
    BackupFormat, BackupInfo, BackupReport, BackupRequest, BackupScope, BackupVerification, KeyCost,
    OpenBackup, RestoreChanges, RestoreReport, inspect_backup,
};
pub use codes::ValidationCode;
pub use dashboard::{Deadline, ItemCount, Overview};
pub use documents::{DamagedFile, DocumentDetails, NewDocument};
pub use error::{CoreError, ErrorCode, Result};
pub use identities::{
    IdentitySummary, NewIdentityKind, VerifiedSignature, read_certificate, read_ssh_key,
    signing_key_fingerprint,
};
pub use items::{ItemQuery, ItemSort};
pub use labels::LabelSummary;
pub use migration::{MigrationReport, UnreadableV1Source, V1Source, V1Sources, unreadable_v1_sources};
pub use preferences::Preference;
pub use privacy::{read_policy, write_policy};
pub use projects::{
    DotenvChanges, DotenvFile, Environment, EnvironmentSummary, ProjectSummary, SecretSummary, read_dotenv,
};
pub use session::{Session, SessionKeys, SessionReport};
pub use sharing::{
    BundleInfo, ContactSummary, ReceivedMessage, SentFile, SentMessage, ShareSessionSummary, WAITING_DAYS,
    WAITING_MAX, WaitingContent, WaitingMessage,
};
pub use summary::{ItemSummary, RevisionSummary};
pub use sync::SyncReport;
pub use transfer::{
    ImportLine, ImportOptions, ImportOutcome, ImportPreview, ImportStatus, PendingImport, PlaintextExport,
    PlaintextFormat, read_csv_columns,
};
pub use vaults::{VaultDetails, VaultSummary};

/// Les types des autres crates qui apparaissent dans l'API de la session.
pub use keyforge_audit as audit;
pub use keyforge_crypto::SymmetricKey;
pub use keyforge_crypto::brocolis::Cost;
pub use keyforge_developer as developer;
pub use keyforge_domain as domain;
pub use keyforge_files::{Progress, Step, Tracker};
pub use keyforge_formats as formats;
pub use keyforge_generator as generator;
pub use keyforge_guard as guard;
pub use keyforge_identity::passkey::{Assertion, Flags as PasskeyFlags};
pub use keyforge_identity::ssh::SshAlgorithm;
pub use keyforge_identity::x509::{
    AlternativeName, CertificateInfo, KeyAlgorithm, SelfSigned, SignatureAlgorithm,
};
pub use keyforge_privacy::{Action, Level, LockReason, Policy, SessionTimes, Setting, SettingInfo};
pub use keyforge_recovery as recovery;
pub use keyforge_share::{Body, Delivery, IdentityChange, Sender, SharedFile, SharedItem, Trust};
pub use keyforge_sync::{Element as SyncElement, Ignored as SyncIgnored, Reason as SyncReason, SyncKey};
pub use keyforge_vault::{
    HISTORY_MAX, ItemFilter, ItemState, KeyDates, Saved, TRASH_DAYS, VerifyReport, fold,
};
