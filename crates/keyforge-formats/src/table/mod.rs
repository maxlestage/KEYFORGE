//! Les imports CSV : Mots de passe d'Apple, Chrome et Edge, Firefox, Bitwarden, 1Password,
//! Dashlane, et n'importe quel CSV dont on désigne les colonnes.
//!
//! Les valeurs entrent telles quelles, y compris celles qui commencent par `=`, `+`, `-` ou
//! `@` : ce sont des mots de passe, pas des formules, et KeyForge n'évalue rien. Une
//! colonne que KeyForge ne connaît pas devient un champ libre.

mod columns;
mod import;
mod reader;

pub use columns::ColumnMap;
pub use import::{csv_headers, import_csv_with};

pub(crate) use columns::{Layout, detect};
pub(crate) use import::import_csv;
