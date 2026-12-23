//! La vie d'une identité : la remplacer, la révoquer.
//!
//! Une identité remplacée ou révoquée n'est jamais effacée ici : elle sert encore à lire
//! d'anciens messages et à reconnaître d'anciennes signatures.

use crate::pair::NewIdentity;
use crate::ssh::{self, SshAlgorithm};
use crate::{IdentityError, Result, brocolis, signing};
use keyforge_crypto::Random;
use keyforge_domain::{Identity, IdentityStatus, IdentityType, Millis};

/// Le remplacement d'une identité, à enregistrer en une seule transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rotation {
    /// L'ancienne, marquée comme remplacée.
    pub retired: Identity,
    /// La nouvelle.
    pub created: NewIdentity,
}

/// Remplace une identité active par une neuve du même type et du même nom.
///
/// Toutes ses clés changent, donc son empreinte aussi : les contacts doivent recevoir et
/// vérifier la nouvelle. Pour renouveler seulement les clés pré-signées d'une identité
/// Brocolis, voir [`brocolis::rotate_prekeys`]. Un certificat ne se recrée pas ici
/// ([`IdentityError::NotRenewable`]) : importer le nouveau, puis [`replace`].
pub fn rotate(current: &Identity, now: Millis, rng: &mut (impl Random + ?Sized)) -> Result<Rotation> {
    active(current)?;
    let name = current.name.as_str();
    let created = match current.identity_type {
        IdentityType::Brocolis => brocolis::create(name, now, rng)?,
        IdentityType::Signing => signing::create(name, now, rng)?,
        IdentityType::Ssh => {
            let algorithm: SshAlgorithm = ssh::algorithm_of(current)?;
            ssh::create(name, algorithm, now, rng)?
        }
        IdentityType::Certificate => return Err(IdentityError::NotRenewable),
    };
    Ok(Rotation { retired: replace(current, &created.identity, now)?, created })
}

/// Marque une identité active comme remplacée par `successor`, déjà créée ou importée, active
/// et non expirée.
pub fn replace(current: &Identity, successor: &Identity, now: Millis) -> Result<Identity> {
    active(current)?;
    if successor.id == current.id || successor.identity_type != current.identity_type {
        return Err(IdentityError::WrongType);
    }
    // Un certificat déjà expiré laisserait l'utilisateur sans aucune identité valable.
    if !successor.is_usable(now) {
        return Err(IdentityError::NotUsable);
    }
    let mut retired = current.clone();
    retired.status = IdentityStatus::Rotated { at: now, by: successor.id };
    Ok(retired)
}

/// Révoque une identité, active ou déjà remplacée (une ancienne clé peut fuir elle aussi).
/// Définitif. `reason` est obligatoire et reste sur l'appareil.
pub fn revoke(identity: &Identity, reason: &str, now: Millis) -> Result<Identity> {
    if matches!(identity.status, IdentityStatus::Revoked { .. }) {
        return Err(IdentityError::NotUsable);
    }
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(IdentityError::InvalidInput("raison de la révocation"));
    }
    let mut revoked = identity.clone();
    revoked.status = IdentityStatus::Revoked { at: now, reason: reason.to_owned() };
    revoked.validate()?;
    Ok(revoked)
}

fn active(identity: &Identity) -> Result<()> {
    if identity.status == IdentityStatus::Active { Ok(()) } else { Err(IdentityError::NotUsable) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{Limits, PublicKeyAlgorithm};
    use keyforge_testkit::{NOW, deterministic};

    const LATER: Millis = Millis(NOW.0 + 1);

    #[test]
    fn rotation_de_chaque_type() {
        let rng = &mut deterministic("vie");
        let all = [
            brocolis::create("a", NOW, rng).unwrap(),
            signing::create("b", NOW, rng).unwrap(),
            ssh::create("c", SshAlgorithm::Ed25519, NOW, rng).unwrap(),
            ssh::create("d", SshAlgorithm::P256, NOW, rng).unwrap(),
        ];
        for old in &all {
            let Rotation { retired, created } = rotate(&old.identity, LATER, rng).unwrap();
            assert_eq!(retired.status, IdentityStatus::Rotated { at: LATER, by: created.identity.id });
            assert!(!retired.is_usable(LATER) && created.identity.is_usable(LATER));
            assert_eq!(created.identity.name, old.identity.name);
            assert_eq!(created.identity.identity_type, old.identity.identity_type);
            assert_eq!(created.identity.public_keys[0].algorithm, old.identity.public_keys[0].algorithm);
            assert_ne!(created.identity.fingerprint, old.identity.fingerprint);
            assert_ne!(created.material.secret, old.material.secret);
            assert_eq!(rotate(&retired, LATER, rng), Err(IdentityError::NotUsable));
        }
        assert_eq!(all[3].identity.public_keys[0].algorithm, PublicKeyAlgorithm::P256);
        assert_eq!(replace(&all[0].identity, &all[1].identity, LATER), Err(IdentityError::WrongType));
        assert_eq!(replace(&all[1].identity, &all[1].identity, LATER), Err(IdentityError::WrongType));
        let successor = signing::create("b", NOW, rng).unwrap().identity;
        assert!(replace(&all[1].identity, &successor, LATER).is_ok());
        let expired = Identity { expires_at: Some(LATER), ..successor };
        assert_eq!(replace(&all[1].identity, &expired, LATER), Err(IdentityError::NotUsable));
    }

    #[test]
    fn revocation() {
        let rng = &mut deterministic("fin");
        let new = signing::create("a", NOW, rng).unwrap();
        let revoked = revoke(&new.identity, "  téléphone perdu ", LATER).unwrap();
        assert_eq!(revoked.status, IdentityStatus::Revoked { at: LATER, reason: "téléphone perdu".into() });
        assert_eq!(revoke(&revoked, "encore", LATER), Err(IdentityError::NotUsable));
        assert_eq!(rotate(&revoked, LATER, rng), Err(IdentityError::NotUsable));
        assert!(matches!(revoke(&new.identity, " ", LATER), Err(IdentityError::InvalidInput(_))));
        assert!(revoke(&new.identity, &"x".repeat(Limits::NAME + 1), LATER).is_err());
        let retired = rotate(&new.identity, LATER, rng).unwrap().retired;
        assert!(revoke(&retired, "ancienne clé divulguée", LATER).is_ok());
    }
}
