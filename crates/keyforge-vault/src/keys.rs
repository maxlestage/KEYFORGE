use crate::codec::compartment_bytes;
use keyforge_crypto::{Context, CryptoError, SymmetricKey, sha256};
use keyforge_domain::{Compartment, Id};

/// Les deux clés maîtresses, distinctes, que la Secure Enclave garde enveloppées. Effacées à
/// la destruction, masquées par `Debug`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterKeys {
    /// Celle du coffre : enveloppe les clés de données « system » et de chaque coffre.
    pub vault: SymmetricKey,
    /// Celle des identités : enveloppe la clé de données « identity ».
    pub identity: SymmetricKey,
}

impl MasterKeys {
    /// Deux clés neuves.
    pub fn random() -> Self {
        MasterKeys { vault: SymmetricKey::random(), identity: SymmetricKey::random() }
    }

    fn for_compartment(&self, compartment: Compartment) -> &SymmetricKey {
        match compartment {
            Compartment::Identity => &self.identity,
            Compartment::System | Compartment::Vault(_) => &self.vault,
        }
    }

    /// Enveloppe la clé de données d'un compartiment.
    pub(crate) fn wrap(
        &self,
        database: Id,
        compartment: Compartment,
        key: &SymmetricKey,
    ) -> Result<Vec<u8>, CryptoError> {
        let context = key_context(database, compartment);
        keyforge_crypto::wrap_key(self.for_compartment(compartment), &context, key)
    }

    /// Rouvre la clé de données d'un compartiment.
    pub(crate) fn unwrap(
        &self,
        database: Id,
        compartment: Compartment,
        wrapped: &[u8],
    ) -> Result<DataKey, CryptoError> {
        let context = key_context(database, compartment);
        let key = keyforge_crypto::unwrap_key(self.for_compartment(compartment), &context, wrapped)?;
        Ok(DataKey { key, digest: sha256(wrapped) })
    }
}

/// Une clé de données et l'empreinte de sa forme enveloppée, que le manifeste atteste.
#[derive(Clone, Debug)]
pub(crate) struct DataKey {
    pub(crate) key: SymmetricKey,
    pub(crate) digest: [u8; 32],
}

fn key_context(database: Id, compartment: Compartment) -> Context {
    Context::new("data-key").with(database.as_bytes()).with(&compartment_bytes(compartment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_compartiment_a_son_enveloppe() {
        let (masters, key, database) = (MasterKeys::random(), SymmetricKey::random(), Id::random());
        let (a, b) = (Compartment::Vault(Id::random()), Compartment::Vault(Id::random()));
        let wrapped = masters.wrap(database, a, &key).unwrap();
        assert_eq!(masters.unwrap(database, a, &wrapped).unwrap().key, key);
        assert!(masters.unwrap(database, b, &wrapped).is_err());
        assert!(masters.unwrap(Id::random(), a, &wrapped).is_err());
        let swapped = MasterKeys { vault: masters.identity.clone(), identity: masters.vault.clone() };
        assert!(swapped.unwrap(database, a, &wrapped).is_err());
        assert!(!format!("{masters:?}").contains("[1"));
    }
}
