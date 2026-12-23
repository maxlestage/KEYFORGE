//! Les exports **en clair** : tous les secrets y sont lisibles par quiconque a le fichier.
//!
//! Le nom des fonctions le dit, pour qu'aucun appel ne se fasse par mégarde. L'app demande
//! une authentification et prévient avant, propose d'effacer le fichier après, et conseille
//! plutôt la sauvegarde chiffrée.

mod csv;
mod json;

pub use csv::{PlaintextCsv, export_plaintext_csv};
pub use json::export_plaintext_json;

pub(crate) use json::{import as import_json, matches as matches_json};
