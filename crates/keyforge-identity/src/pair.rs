use crate::{IdentityError, Result};
use keyforge_domain::{
    Id, Identity, IdentityStatus, IdentityType, KeyMaterial, Millis, PublicKey, SecretBytes,
};

/// Une identité neuve : ses deux moitiés, à enregistrer dans la même transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewIdentity {
    /// La partie publique.
    pub identity: Identity,
    /// La clé privée.
    pub material: KeyMaterial,
}

/// Ce qui distingue une identité neuve d'une autre.
pub(crate) struct Parts {
    pub(crate) name: String,
    pub(crate) identity_type: IdentityType,
    pub(crate) public_key: PublicKey,
    pub(crate) fingerprint: String,
    pub(crate) protocol_version: u16,
    pub(crate) created_at: Millis,
}

impl NewIdentity {
    pub(crate) fn assemble(parts: Parts, secret: SecretBytes) -> Result<Self> {
        let (id, key) = (Id::random(), Id::random());
        let identity = Identity {
            id,
            name: parts.name,
            identity_type: parts.identity_type,
            public_keys: vec![parts.public_key],
            private_keys: vec![key],
            fingerprint: parts.fingerprint,
            created_at: parts.created_at,
            expires_at: None,
            status: IdentityStatus::Active,
            protocol_version: parts.protocol_version,
        };
        let material = KeyMaterial { id: key, identity: id, secret };
        identity.validate()?;
        material.validate()?;
        Ok(NewIdentity { identity, material })
    }
}

/// Vérifie que l'identité est du bon type et que la clé privée est bien la sienne.
pub(crate) fn check(identity: &Identity, material: &KeyMaterial, expected: IdentityType) -> Result<()> {
    if identity.identity_type != expected {
        return Err(IdentityError::WrongType);
    }
    if material.identity != identity.id || !identity.private_keys.contains(&material.id) {
        return Err(IdentityError::KeyMismatch);
    }
    Ok(())
}

/// La première clé publique d'une identité.
pub(crate) fn public_key(identity: &Identity) -> Result<&PublicKey> {
    identity.public_keys.first().ok_or(IdentityError::Malformed("identité sans clé publique"))
}
