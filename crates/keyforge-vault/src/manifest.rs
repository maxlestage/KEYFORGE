use crate::state::{State, digest_records};
use crate::{IntegrityFault, Result, VaultError};
use keyforge_crypto::{Context, SymmetricKey, hex};
use keyforge_domain::{Id, Millis};
use keyforge_storage::SCHEMA;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

/// Quand les clés ont été posées ou renouvelées pour la dernière fois.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyDates {
    /// Les clés maîtresses.
    pub master: Millis,
    /// Les clés de données.
    pub data: Millis,
}

/// Ce que la base doit contenir, scellé par la clé « system » et réécrit avec chaque
/// changement. Sans lui, un enregistrement retiré ou remis à une ancienne valeur, dont le
/// sceau reste valable, passerait inaperçu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    pub(crate) generation: u64,
    count: u64,
    /// SHA-256 de la suite triée des `uuid ‖ SHA-256(valeur)`, en hexadécimal.
    digest: String,
    /// La même chose pour les clés de données : `compartiment ‖ SHA-256(clé enveloppée)`.
    keys: String,
    pub(crate) dates: KeyDates,
}

impl Manifest {
    /// Le manifeste d'un état.
    pub(crate) fn of(state: &State, generation: u64, dates: KeyDates) -> Self {
        Manifest {
            generation,
            count: state.len() as u64,
            digest: hex(&state.records_digest()),
            keys: hex(&state.keys_digest()),
            dates,
        }
    }

    /// Compare ce qui a été lu à ce qui est attesté : les clés de données de `state`, et
    /// l'empreinte de chaque valeur.
    pub(crate) fn check(&self, state: &State, records: &BTreeMap<Id, [u8; 32]>) -> Result<()> {
        if self.keys != hex(&state.keys_digest()) {
            return Err(IntegrityFault::Keys.into());
        }
        if self.count != records.len() as u64 || self.digest != hex(&digest_records(records.iter())) {
            return Err(IntegrityFault::Records.into());
        }
        Ok(())
    }

    pub(crate) fn seal(&self, key: &SymmetricKey, database: Id) -> Result<Vec<u8>> {
        let json = Zeroizing::new(serde_json::to_vec(self).map_err(|_| VaultError::Encoding)?);
        Ok(keyforge_crypto::seal(key, &context(database), &json)?)
    }

    pub(crate) fn open(key: &SymmetricKey, database: Id, sealed: &[u8]) -> Result<Self> {
        let json =
            keyforge_crypto::open(key, &context(database), sealed).map_err(|_| IntegrityFault::Manifest)?;
        Ok(serde_json::from_slice(&json).map_err(|_| IntegrityFault::Manifest)?)
    }
}

/// Le schéma est dans le contexte : il est écrit en clair, et changé en douce il rendrait le
/// manifeste illisible.
fn context(database: Id) -> Context {
    Context::new("manifest").with(database.as_bytes()).with(&SCHEMA.to_be_bytes())
}
