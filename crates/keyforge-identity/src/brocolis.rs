//! Les identités Brocolis 🥦 : un appareil v4 (X25519, Ed25519, ML-KEM-768), qui sert à
//! recevoir et envoyer des secrets.
//!
//! Le protocole et ses formats sont ceux de `brocolis-proto`, appelée telle quelle. La clé
//! privée (`KeyMaterial::secret`) est l'état JSON de son [`Device`]. Le post-quantique est
//! obligatoire : un appareil sans ML-KEM est refusé partout.
//!
//! Les clés pré-signées se renouvellent chaque semaine ; les anciennes restent un mois pour
//! les messages en retard. L'empreinte ne change pas, le paquet publié si : après
//! [`rotate_prekeys`], partager le nouveau.

use crate::pair::{self, NewIdentity, Parts};
use crate::{IdentityError, Result};
use brocolis_proto::{Device, KeyBundle};
use keyforge_crypto::Random;
use keyforge_crypto::replay;
use keyforge_domain::{
    Identity, IdentityType, KeyMaterial, Millis, PublicKey, PublicKeyAlgorithm, SecretBytes,
};

/// La version du protocole de ces identités.
pub const PROTOCOL_VERSION: u16 = 4;

/// Une identité neuve : un appareil Brocolis v4 avec ML-KEM.
pub fn create(name: &str, now: Millis, rng: &mut (impl Random + ?Sized)) -> Result<NewIdentity> {
    let device = Device::generate(rng, now.seconds(), true);
    let bundle = device.bundle()?;
    assemble(name, &device, &bundle, now)
}

pub(crate) fn assemble(
    name: &str,
    device: &Device,
    bundle: &KeyBundle,
    created_at: Millis,
) -> Result<NewIdentity> {
    NewIdentity::assemble(
        Parts {
            name: name.to_owned(),
            identity_type: IdentityType::Brocolis,
            public_key: PublicKey { algorithm: PublicKeyAlgorithm::BrocolisBundle, bytes: bundle.to_bytes() },
            fingerprint: device.identity().fingerprint(),
            protocol_version: PROTOCOL_VERSION,
            created_at,
        },
        serialize(device)?,
    )
}

/// L'appareil d'une identité, pour ouvrir ou établir une session.
///
/// L'état de l'identité n'est pas vérifié : une identité remplacée ouvre encore les messages
/// déjà envoyés. C'est à l'envoi que [`Identity::is_usable`] compte.
pub fn open(identity: &Identity, material: &KeyMaterial) -> Result<Device> {
    pair::check(identity, material, IdentityType::Brocolis)?;
    const MALFORMED: IdentityError = IdentityError::Malformed("appareil Brocolis");
    let json = core::str::from_utf8(material.secret.expose()).map_err(|_| MALFORMED)?;
    let device = Device::from_json(json).map_err(|_| MALFORMED)?;
    if !device.supports_pq() {
        return Err(IdentityError::UnsupportedAlgorithm("appareil Brocolis sans clé post-quantique"));
    }
    if device.identity().fingerprint() != identity.fingerprint {
        return Err(IdentityError::KeyMismatch);
    }
    Ok(device)
}

/// Range l'état d'un appareil après usage (un message reçu, des clés renouvelées) et met à
/// jour le paquet publié. À enregistrer **avant** de montrer un message reçu : c'est cet état
/// qui empêche de le rejouer.
pub fn store(identity: &mut Identity, material: &mut KeyMaterial, device: &Device) -> Result<()> {
    pair::check(identity, material, IdentityType::Brocolis)?;
    if device.identity().fingerprint() != identity.fingerprint {
        return Err(IdentityError::KeyMismatch);
    }
    let bundle = device.bundle()?;
    if bundle.pq.is_none() {
        return Err(IdentityError::UnsupportedAlgorithm("appareil Brocolis sans clé post-quantique"));
    }
    let bytes = bundle.to_bytes();
    let secret = serialize(device)?;
    let updated = KeyMaterial { secret, ..material.clone() };
    updated.validate()?;
    let key = identity
        .public_keys
        .iter_mut()
        .find(|k| k.algorithm == PublicKeyAlgorithm::BrocolisBundle)
        .ok_or(IdentityError::Malformed("identité sans paquet de clés"))?;
    // Tout a réussi : les deux moitiés changent ensemble.
    key.bytes = bytes;
    *material = updated;
    Ok(())
}

/// Le paquet de clés publiques, relu et vérifié (signatures comprises).
pub fn bundle(identity: &Identity) -> Result<KeyBundle> {
    if identity.identity_type != IdentityType::Brocolis {
        return Err(IdentityError::WrongType);
    }
    let bundle = KeyBundle::from_bytes(&pair::public_key(identity)?.bytes)?;
    if bundle.identity.fingerprint() != identity.fingerprint {
        return Err(IdentityError::KeyMismatch);
    }
    Ok(bundle)
}

/// Le paquet public en base64 : ce qu'un contact colle dans KeyForge ou Brocolis.
pub fn public_bundle(identity: &Identity) -> Result<String> {
    Ok(bundle(identity)?.to_base64())
}

/// Vrai si les clés pré-signées ont une semaine ou plus, ou une date qui n'est pas encore là.
pub fn needs_rotation(identity: &Identity, material: &KeyMaterial, now: Millis) -> Result<bool> {
    let (device, now) = (open(identity, material)?, now.seconds());
    Ok(device.needs_rotation(now) || replay::born_in_the_future(&device, now)?)
}

/// Renouvelle les clés pré-signées et efface celles remplacées depuis plus d'un mois. Un
/// échec ne change rien.
pub fn rotate_prekeys(
    identity: &mut Identity,
    material: &mut KeyMaterial,
    now: Millis,
    rng: &mut (impl Random + ?Sized),
) -> Result<()> {
    let mut device = replay::refresh(&open(identity, material)?, now.seconds())?;
    device.rotate(rng, now.seconds());
    store(identity, material, &device)
}

/// Efface les clés remplacées depuis plus d'un mois et les traces de messages lus que plus
/// aucune clé n'ouvre, sans rien renouveler. Un échec ne change rien.
pub fn purge_prekeys(identity: &mut Identity, material: &mut KeyMaterial, now: Millis) -> Result<()> {
    let device = replay::refresh(&open(identity, material)?, now.seconds())?;
    store(identity, material, &device)
}

fn serialize(device: &Device) -> Result<SecretBytes> {
    let json = device.to_json();
    // `to_json` rend un texte vide en cas d'échec : ne jamais l'enregistrer.
    if json.is_empty() {
        return Err(IdentityError::Malformed("appareil Brocolis"));
    }
    Ok(SecretBytes::from(json.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use brocolis_proto::paquet::{PREKEY_GRACE, PREKEY_ROTATION};
    use brocolis_proto::{Content, Erreur, Token4};
    use keyforge_domain::Id;
    use keyforge_testkit::{NOW, deterministic};

    fn after(seconds: u64) -> Millis {
        Millis(NOW.0 + seconds * 1000)
    }

    fn message_to(bundle: &str, text: &str) -> Token4 {
        let mut rng = deterministic("expéditeur");
        let sender = Device::generate(&mut rng, NOW.seconds(), true);
        let recipient = KeyBundle::from_base64(bundle).unwrap();
        sender.initiate4(&recipient, &mut rng).unwrap().encrypt_token(text).unwrap()
    }

    fn receive(device: &mut Device, token: &Token4, now: Millis) -> core::result::Result<String, Erreur> {
        match device.accept4(token, now.seconds(), &mut deterministic("réception"))? {
            (_, Content::Text(text)) => Ok(text),
            _ => Err(Erreur::Format),
        }
    }

    #[test]
    fn identite_post_quantique_complete() {
        let new = create("iPhone", NOW, &mut deterministic("moi")).unwrap();
        assert_eq!(new.identity.protocol_version, 4);
        assert_eq!(new.identity.public_keys[0].bytes.len(), 1418);
        let bundle = bundle(&new.identity).unwrap();
        assert!(bundle.pq.is_some());
        assert_eq!(bundle.identity.fingerprint(), new.identity.fingerprint);
        assert!(!format!("{new:?}").contains("identity\":{"));

        let mut device = open(&new.identity, &new.material).unwrap();
        let token = message_to(&public_bundle(&new.identity).unwrap(), "Salut 🥦");
        assert_eq!(receive(&mut device, &token, NOW).unwrap(), "Salut 🥦");
    }

    #[test]
    fn rejeu_refuse_apres_enregistrement() {
        let NewIdentity { mut identity, mut material } = create("a", NOW, &mut deterministic("moi")).unwrap();
        let token = message_to(&public_bundle(&identity).unwrap(), "x");
        let mut device = open(&identity, &material).unwrap();
        receive(&mut device, &token, NOW).unwrap();
        store(&mut identity, &mut material, &device).unwrap();
        let mut device = open(&identity, &material).unwrap();
        assert_eq!(receive(&mut device, &token, after(5)), Err(Erreur::Rejoue));
    }

    #[test]
    fn rotation_des_cles_pre_signees() {
        let NewIdentity { mut identity, mut material } = create("a", NOW, &mut deterministic("moi")).unwrap();
        let old = public_bundle(&identity).unwrap();
        let fingerprint = identity.fingerprint.clone();
        assert!(!needs_rotation(&identity, &material, after(PREKEY_ROTATION - 1)).unwrap());
        assert!(needs_rotation(&identity, &material, after(PREKEY_ROTATION)).unwrap());

        // Créée alors que l'horloge avait un an d'avance : à renouveler sans attendre un an.
        let early = Millis(NOW.0 - 365 * Millis::DAY);
        assert!(needs_rotation(&identity, &material, early).unwrap());
        assert!(!needs_rotation(&identity, &material, Millis(NOW.0 - 60_000)).unwrap());
        let (mut a, mut b) = (identity.clone(), material.clone());
        rotate_prekeys(&mut a, &mut b, early, &mut deterministic("suite")).unwrap();
        assert!(!needs_rotation(&a, &b, early).unwrap());

        let rotated = after(PREKEY_ROTATION);
        rotate_prekeys(&mut identity, &mut material, rotated, &mut deterministic("suite")).unwrap();
        assert!(!needs_rotation(&identity, &material, rotated).unwrap());
        assert_eq!(identity.fingerprint, fingerprint);
        assert_ne!(public_bundle(&identity).unwrap(), old);

        // Un message pour l'ancien paquet s'ouvre encore, jusqu'à la purge.
        let late = message_to(&old, "en retard");
        purge_prekeys(&mut identity, &mut material, after(PREKEY_ROTATION + PREKEY_GRACE - 1)).unwrap();
        let mut device = open(&identity, &material).unwrap();
        assert_eq!(receive(&mut device, &late, rotated).unwrap(), "en retard");
        purge_prekeys(&mut identity, &mut material, after(PREKEY_ROTATION + PREKEY_GRACE)).unwrap();
        let mut device = open(&identity, &material).unwrap();
        assert_eq!(receive(&mut device, &late, rotated), Err(Erreur::CleInconnue));
    }

    /// Une app fermée pendant des mois n'a rien renouvelé : sa clé ouvre encore le message, sa
    /// mémoire doit donc toujours dire qu'il a été lu.
    #[test]
    fn rejeu_refuse_apres_une_longue_absence() {
        const DAY: u64 = 86_400;
        let NewIdentity { mut identity, mut material } = create("a", NOW, &mut deterministic("moi")).unwrap();
        let token = message_to(&public_bundle(&identity).unwrap(), "x");
        let mut device = open(&identity, &material).unwrap();
        receive(&mut device, &token, NOW).unwrap();
        store(&mut identity, &mut material, &device).unwrap();
        for (day, rotates) in [(38, false), (90, true), (110, false), (119, true), (121, false)] {
            let at = after(day * DAY);
            if rotates {
                rotate_prekeys(&mut identity, &mut material, at, &mut deterministic("suite")).unwrap();
            } else {
                purge_prekeys(&mut identity, &mut material, at).unwrap();
            }
            let expected = if day < 120 { Erreur::Rejoue } else { Erreur::CleInconnue };
            let mut device = open(&identity, &material).unwrap();
            assert_eq!(receive(&mut device, &token, at), Err(expected), "jour {day}");
        }
    }

    #[test]
    fn moities_depareillees_ou_sans_ml_kem() {
        let a = create("a", NOW, &mut deterministic("a")).unwrap();
        let b = create("b", NOW, &mut deterministic("b")).unwrap();
        assert!(matches!(open(&a.identity, &b.material), Err(IdentityError::KeyMismatch)));
        let forged = KeyMaterial { secret: b.material.secret.clone(), ..a.material.clone() };
        assert!(matches!(open(&a.identity, &forged), Err(IdentityError::KeyMismatch)));

        let classic = Device::generate(&mut deterministic("c"), 0, false);
        let mut identity = a.identity.clone();
        identity.fingerprint = classic.identity().fingerprint();
        let material = KeyMaterial { secret: serialize(&classic).unwrap(), ..a.material.clone() };
        assert!(matches!(open(&identity, &material), Err(IdentityError::UnsupportedAlgorithm(_))));

        // Un enregistrement refusé ne change aucune des deux moitiés.
        let (mut identity, mut material) = (a.identity.clone(), a.material.clone());
        let other = open(&b.identity, &b.material).unwrap();
        assert_eq!(store(&mut identity, &mut material, &other), Err(IdentityError::KeyMismatch));
        assert_eq!((identity, material), (a.identity.clone(), a.material.clone()));

        for json in ["", "{}", "{\"v\":1}", "\u{0}"] {
            let secret = SecretBytes::from(json.as_bytes());
            let broken = KeyMaterial { id: a.material.id, identity: a.identity.id, secret };
            assert!(open(&a.identity, &broken).is_err());
        }
        let mut tampered = a.identity.clone();
        tampered.public_keys[0].bytes[200] ^= 1;
        assert!(public_bundle(&tampered).is_err());
        let stranger = KeyMaterial { identity: Id::random(), ..a.material };
        assert!(open(&a.identity, &stranger).is_err());
    }
}
