use crate::{PublicBundle, Result, ShareError};
use brocolis_proto::Device;
use keyforge_crypto::replay;
use keyforge_crypto::system_random;
use keyforge_domain::{KeyMaterial, Millis, SecretBytes};

/// Les clés pré-signées viennent d'être renouvelées.
#[derive(Clone, Debug)]
pub struct Rotation {
    /// La clé de l'appareil, à écrire.
    pub key: KeyMaterial,
    /// Le nouveau paquet, à donner aux contacts et à ranger dans l'identité.
    pub bundle: PublicBundle,
}

/// Le paquet de clés à partager.
pub fn own_bundle(key: &KeyMaterial) -> Result<PublicBundle> {
    PublicBundle::new(load(key)?.bundle()?)
}

/// Vrai si les clés pré-signées ont une semaine ou plus, ou une date qui n'est pas encore là.
pub fn needs_rotation(key: &KeyMaterial, now: Millis) -> Result<bool> {
    let (device, now) = (load(key)?, now.seconds());
    Ok(device.needs_rotation(now)
        || replay::born_in_the_future(&device, now).map_err(|_| ShareError::State)?)
}

/// Renouvelle les clés pré-signées. L'identité et l'empreinte ne changent pas ; les
/// anciennes clés ouvrent encore les messages en retard pendant 30 jours.
pub fn rotate(key: &KeyMaterial, now: Millis) -> Result<Rotation> {
    let mut device = refresh(key, now)?;
    device.rotate(&mut system_random(), now.seconds());
    Ok(Rotation { key: store(key, &device)?, bundle: PublicBundle::new(device.bundle()?)? })
}

/// Efface les clés pré-signées remplacées depuis plus de 30 jours et les traces de messages
/// lus que plus aucune clé n'ouvre. `None` : il n'y a rien à écrire.
pub fn purge_key(key: &KeyMaterial, now: Millis) -> Result<Option<KeyMaterial>> {
    let device = refresh(key, now)?;
    let purged = store(key, &device)?;
    // Comparée à l'état relu puis réécrit, pas aux octets d'origine : un JSON d'une autre
    // mise en forme n'est pas un changement.
    let before = store(key, &load(key)?)?;
    Ok((purged != before).then_some(purged))
}

/// L'état d'un appareil Brocolis est le JSON de `brocolis-proto`, en UTF-8.
pub(crate) fn load(key: &KeyMaterial) -> Result<Device> {
    let text = core::str::from_utf8(key.secret.expose()).map_err(|_| ShareError::State)?;
    Ok(Device::from_json(text)?)
}

pub(crate) fn store(key: &KeyMaterial, device: &Device) -> Result<KeyMaterial> {
    let updated = KeyMaterial { secret: SecretBytes::from(device.to_json().as_bytes()), ..key.clone() };
    updated.validate()?;
    Ok(updated)
}

/// L'appareil de `key`, ses clés expirées effacées et ses traces de lecture encore utiles
/// redatées (voir `keyforge_crypto::replay`).
pub(crate) fn refresh(key: &KeyMaterial, now: Millis) -> Result<Device> {
    replay::refresh(&load(key)?, now.seconds()).map_err(|_| ShareError::State)
}
