use crate::{Result, StorageError};
use redb::TableDefinition;

/// Le schéma écrit par cette version. Une base d'un schéma supérieur est refusée.
pub const SCHEMA: u32 = 1;

/// La clé de `meta` qui porte le schéma (u32 gros-boutiste).
pub const SCHEMA_KEY: &str = "schema";

/// La taille maximale d'une clé.
pub const MAX_KEY: usize = 64;

/// La taille exacte d'une clé de [`Table::Records`] : un UUID.
pub const RECORD_KEY: usize = 16;

/// La taille maximale d'une valeur : 64 Mio, bien au-delà de l'entrée la plus lourde que
/// les bornes du domaine laissent passer en pratique. Une valeur plus grande est une erreur.
pub const MAX_VALUE: usize = 64 * 1024 * 1024;

/// Les tables de la base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    /// Le schéma, l'identifiant de la base, le manifeste scellé.
    Meta,
    /// Les clés de données enveloppées, par compartiment.
    Keys,
    /// Les enregistrements scellés, par UUID.
    Records,
}

impl Table {
    /// Toutes les tables.
    pub const ALL: [Table; 3] = [Table::Meta, Table::Keys, Table::Records];

    pub(crate) fn definition(self) -> TableDefinition<'static, &'static [u8], &'static [u8]> {
        TableDefinition::new(match self {
            Table::Meta => "meta",
            Table::Keys => "keys",
            Table::Records => "records",
        })
    }

    pub(crate) fn check_key(self, key: &[u8]) -> Result<()> {
        let valid = match self {
            Table::Records => key.len() == RECORD_KEY,
            Table::Meta | Table::Keys => (1..=MAX_KEY).contains(&key.len()),
        };
        if valid { Ok(()) } else { Err(StorageError::InvalidKey) }
    }
}
