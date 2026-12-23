//! Les formats de KeyForge 1 (l'app Swift) : le coffre et la sauvegarde texte. Son identité
//! post-quantique se reprend dans `keyforge-identity`.
//!
//! La migration des utilisateurs passe par ici : une donnée que ces formats contiennent se
//! retrouve toujours dans le résultat, à sa place ou dans un champ libre, et ce qui a
//! changé de place est dans le rapport.

mod backup;
mod content;

pub use backup::{BackupV1, encode_backup_v1, is_backup_v1, open_backup_v1};
pub use content::{DeletionV1, ItemV1, VaultV1, decode_vault_v1, is_sealed_vault_v1};

/// La taille maximale des données de KeyForge 1. Un coffre scellé n'a jamais dépassé
/// 200 Kio ; seul un coffre en clair, d'avant le scellement, n'avait pas de limite.
const MAX: usize = 8 * 1024 * 1024;

/// Un texte sans aucun blanc : une messagerie a pu couper les jetons en lignes, n'importe où.
/// Un jeton n'en contient pas, et rien ici n'est encore déchiffré.
fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Le premier jeton qui commence par `head`.
fn find_token<'a>(text: &'a str, head: &str) -> Option<&'a str> {
    let token = text.get(text.find(head)?..)?;
    token.get(..token.find("]]")? + 2)
}
