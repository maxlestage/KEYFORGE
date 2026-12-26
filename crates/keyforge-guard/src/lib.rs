//! Audit local et score de sécurité explicable.
//!
//! [`audit`] lit les enregistrements d'un coffre ouvert et rend un [`Report`] : des
//! constats, et un [`Score`] dont chaque point perdu a sa ligne. Le rapport ne contient que
//! des identifiants : ni mot de passe, ni empreinte de mot de passe, ni titre, ni site.
//! [`reminders`] n'a même pas d'identifiants : des jours, et la nature de ce qu'il y a à rappeler.
//!
//! Aucune fuite ne se vérifie hors ligne ([`LeakStatus`]). L'utilisateur peut fournir
//! lui-même une liste d'empreintes : [`check_leaks`] la parcourt sans jamais rien envoyer.

mod audit;
mod error;
mod leaks;
mod passwords;
mod reminders;
mod report;
mod score;
mod secrets;
mod site;

pub use audit::{
    BACKUP_MAX_AGE_DAYS, EXPIRING_WITHIN_DAYS, KeyFlaw, KeyHolder, PASSWORD_MAX_AGE_DAYS, RECOVERY_CODES_LOW,
    audit,
};
pub use error::{GuardError, Result};
pub use leaks::{Exposure, LeakCheck, MAX_LIST_BYTES, check_leaks};
pub use passwords::{VERY_WEAK_BITS, WEAK_BITS};
pub use reminders::{CivilDay, REMINDER_DAYS_MAX, ReminderDay, ReminderKind, ZoneShift, reminders};
pub use report::{Finding, FindingKind, LeakStatus, Report, Severity, Subject};
pub use score::{Category, Deduction, Score};
