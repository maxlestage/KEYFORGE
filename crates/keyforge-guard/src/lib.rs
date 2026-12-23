//! Audit local et score de sécurité explicable.
//!
//! [`audit`] lit les enregistrements d'un coffre ouvert et rend un [`Report`] : des
//! constats, et un [`Score`] dont chaque point perdu a sa ligne. Le rapport ne contient que
//! des identifiants : ni mot de passe, ni empreinte de mot de passe, ni titre, ni site.
//!
//! Aucune fuite ne se vérifie hors ligne ([`LeakStatus`]). L'utilisateur peut fournir
//! lui-même une liste d'empreintes : [`check_leaks`] la parcourt sans jamais rien envoyer.

mod audit;
mod error;
mod leaks;
mod passwords;
mod report;
mod score;
mod site;

pub use audit::{BACKUP_MAX_AGE_DAYS, EXPIRING_WITHIN_DAYS, PASSWORD_MAX_AGE_DAYS, audit};
pub use error::{GuardError, Result};
pub use leaks::{Exposure, LeakCheck, MAX_LIST_BYTES, check_leaks};
pub use passwords::{VERY_WEAK_BITS, WEAK_BITS};
pub use report::{Finding, FindingKind, LeakStatus, Report, Severity, Subject};
pub use score::{Category, Deduction, Score};
