//! Journal local des événements de sécurité, sans secret.
//!
//! Un événement dit **quoi** ([`EventKind`](keyforge_domain::EventKind)), **quand**, et **sur quel enregistrement** (son
//! identifiant aléatoire). Il ne porte jamais ni titre, ni site, ni nom, ni valeur : le
//! journal survit aux entrées effacées sans les trahir. L'interface retrouve le titre dans
//! le coffre ouvert ; une entrée effacée reste anonyme.
//!
//! Le journal est borné ([`MAX_EVENTS`], [`MAX_AGE_DAYS`]) et regroupe les répétitions
//! ([`record`]) : ni un usage intensif, ni une rafale d'échecs provoquée exprès ne doit
//! chasser les événements qui comptent.
//!
//! Tout est pur : des fonctions sur un `Vec<Event>`. [`record`] et [`trim`] disent à
//! l'appelant quels enregistrements écrire et effacer.

mod filter;
mod journal;
mod kind;
mod summary;

pub use filter::{Filter, filter};
pub use journal::{Change, GROUP_WINDOW_MS, MAX_AGE_DAYS, MAX_EVENTS, record, trim};
pub use kind::{ALL_KINDS, Category, Severity, category, is_repetitive, label, severity};
pub use summary::{DaySummary, KindCount, MAX_UTC_OFFSET_MINUTES, Summary, occurrences, summarize};

/// Une demande invalide au journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AuditError {
    /// La période finit avant de commencer.
    #[error("période invalide : la fin précède le début")]
    InvalidPeriod,
    /// Un décalage horaire qui n'existe pas.
    #[error("décalage horaire invalide")]
    InvalidOffset,
}

/// Le résultat des lectures du journal.
pub type Result<T> = core::result::Result<T, AuditError>;
