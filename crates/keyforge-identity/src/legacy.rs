//! Reprendre l'identité Brocolis de KeyForge 1.
//!
//! L'app Swift gardait dans le Trousseau le JSON d'un `BrocolisDevice` : les secrets en
//! tableaux d'octets, les dates en secondes depuis 2001. L'appareil repris a la même
//! empreinte, ouvre les messages déjà envoyés à l'ancien paquet, et refuse toujours ceux
//! qu'il avait déjà ouverts.

use crate::brocolis::assemble;
use crate::pair::NewIdentity;
use crate::{IdentityError, Result};
use brocolis_proto::paquet::IdentitySecret;
use brocolis_proto::{Device, KeyBundle, ReplayGuard};
use core::fmt;
use keyforge_crypto::replay;
use keyforge_domain::{Limits, Millis, SecretBytes};
use serde::Deserialize;
use serde::de::{Deserializer, Error, SeqAccess, Visitor};
use std::collections::HashMap;
use zeroize::Zeroizing;

/// Le 1er janvier 2001, l'époque des dates d'Apple, en secondes depuis 1970.
const APPLE_EPOCH: f64 = 978_307_200.0;

/// Des secrets, et 64 octets par message ouvert en un mois : 4 Mio laissent de la marge.
const MAX_JSON: usize = 4 * Limits::NOTE;

/// La mémoire vide d'un appareil neuf, telle que Brocolis l'écrit.
const EMPTY_GUARD: &str = r#"{"seen":[]}"#;

/// Une identité reprise de KeyForge 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyImport {
    /// L'identité, prête à être enregistrée.
    pub new: NewIdentity,
    /// Si l'ancien paquet publié correspond aux secrets (`None` : l'app n'en avait pas gardé).
    /// Sinon il est ignoré, comme le faisait l'app, et le paquet est recalculé : les secrets
    /// font foi.
    pub published_bundle_matches: Option<bool>,
}

/// `N` octets écrits en JSON comme un tableau de nombres, jamais copiés hors d'une mémoire
/// effacée.
struct SecretArray<const N: usize>(Zeroizing<[u8; N]>);

impl<'de, const N: usize> Deserialize<'de> for SecretArray<N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> core::result::Result<Self, D::Error> {
        struct Bytes<const N: usize>;
        impl<'de, const N: usize> Visitor<'de> for Bytes<N> {
            type Value = SecretArray<N>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{N} octets")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> core::result::Result<Self::Value, A::Error> {
                let mut out = Zeroizing::new([0u8; N]);
                for byte in out.iter_mut() {
                    *byte = seq.next_element()?.ok_or_else(|| A::Error::custom("trop court"))?;
                }
                if seq.next_element::<u8>()?.is_some() {
                    return Err(A::Error::custom("trop long"));
                }
                Ok(SecretArray(out))
            }
        }
        deserializer.deserialize_seq(Bytes)
    }
}

/// `struct BrocolisDevice` de `ios/KeyForge/Core/BrocolisV4.swift`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwiftDevice {
    version: u64,
    #[serde(rename = "identityDH")]
    identity_dh: SecretArray<32>,
    identity_sign: SecretArray<32>,
    #[serde(rename = "spkID")]
    spk_id: u32,
    spk_secret: SecretArray<32>,
    #[serde(rename = "pqID")]
    pq_id: u32,
    pq_seed: SecretArray<64>,
    created_at: f64,
    #[serde(default)]
    seen_ephemerals: HashMap<String, f64>,
    #[serde(default)]
    published_bundle: Option<Vec<u8>>,
}

/// Lit le JSON de l'ancienne identité et en fait une identité de KeyForge 2.
///
/// L'appelant ne doit effacer l'ancienne qu'après avoir enregistré et relu la nouvelle. Si
/// [`crate::brocolis::needs_rotation`] répond oui (l'ancienne app ne renouvelait jamais ses
/// clés), appeler [`crate::brocolis::rotate_prekeys`] : l'ancien paquet reste lisible un mois
/// de plus.
pub fn import_device(json: &SecretBytes, name: &str, now: Millis) -> Result<LegacyImport> {
    if json.len() > MAX_JSON {
        return Err(IdentityError::TooLarge);
    }
    let old: SwiftDevice = serde_json::from_slice(json.expose())
        .map_err(|_| IdentityError::Malformed("identité de KeyForge 1"))?;
    if old.version != 1 {
        return Err(IdentityError::UnsupportedVersion);
    }
    if old.spk_id == 0 || old.pq_id == 0 {
        return Err(IdentityError::Malformed("identité de KeyForge 1"));
    }
    // Une date future (horloge en avance ce jour-là) repousserait le renouvellement des clés.
    let created_at = apple_date(old.created_at)?.min(now);
    let guard = replay_guard(&old.seen_ephemerals, now)?;

    let identity = IdentitySecret { dh: *old.identity_dh.0, sign: *old.identity_sign.0 };
    let device = Device::from_secrets(
        identity,
        (old.spk_id, *old.spk_secret.0),
        Some((old.pq_id, *old.pq_seed.0)),
        created_at.seconds(),
    );
    let device = with_replay_guard(&device, &guard)?;

    let mut bundle = device.bundle()?;
    bundle.verify()?;
    let published = old
        .published_bundle
        .map(|bytes| KeyBundle::from_bytes(&bytes).ok().filter(|published| same_keys(published, &bundle)));
    let published_bundle_matches = published.as_ref().map(Option::is_some);
    // L'ancien paquet garde ses signatures (CryptoKit n'en fait jamais deux pareilles) : ce
    // que l'utilisateur a déjà partagé reste identique, octet pour octet.
    if let Some(Some(published)) = published {
        bundle = published;
    }
    Ok(LegacyImport { new: assemble(name, &device, &bundle, created_at)?, published_bundle_matches })
}

fn same_keys(a: &KeyBundle, b: &KeyBundle) -> bool {
    let pq = |bundle: &KeyBundle| bundle.pq.as_ref().map(|pq| (pq.id, pq.key.clone()));
    (a.identity, a.spk_id, a.spk, pq(a)) == (b.identity, b.spk_id, b.spk, pq(b))
}

/// Une date `Codable` de Swift.
fn apple_date(seconds: f64) -> Result<Millis> {
    let millis = (seconds + APPLE_EPOCH) * 1000.0;
    // Jusqu'à l'an 9999 : au-delà (ou avant 1970), l'horloge ou le fichier est faux.
    if !(0.0..=253_402_300_799_000.0).contains(&millis) {
        return Err(IdentityError::Malformed("date de l'identité de KeyForge 1"));
    }
    Ok(Millis(millis as u64))
}

/// La mémoire des messages déjà ouverts.
///
/// Chaque entrée est datée d'aujourd'hui, pas du jour où le message a été lu : Brocolis
/// oublie au bout de 37 jours, et l'ancienne clé, jamais renouvelée, vivra encore au moins un
/// mois. `replay` prolonge ensuite cette mémoire tant que la clé est là.
fn replay_guard(seen: &HashMap<String, f64>, now: Millis) -> Result<ReplayGuard> {
    let mut entries =
        seen.iter().map(|(key, date)| Ok((ephemeral(key)?, *date))).collect::<Result<Vec<_>>>()?;
    entries.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut guard = ReplayGuard::default();
    // Au-delà de la capacité de Brocolis, les plus anciennes partent, comme chez elle.
    for (key, _) in entries.iter().skip(entries.len().saturating_sub(ReplayGuard::MAX)) {
        guard.insert(*key, now.seconds());
    }
    Ok(guard)
}

fn ephemeral(hex: &str) -> Result<[u8; 32]> {
    serde_json::from_value::<SecretBytes>(hex.into())
        .ok()
        .and_then(|bytes| bytes.expose().try_into().ok())
        .ok_or(IdentityError::Malformed("message déjà lu par KeyForge 1"))
}

/// L'appareil neuf, avec la mémoire de l'ancien.
fn with_replay_guard(device: &Device, guard: &ReplayGuard) -> Result<Device> {
    if guard.is_empty() {
        return Ok(device.clone());
    }
    let seen = serde_json::to_string(guard)
        .map_err(|_| IdentityError::Malformed("mémoire des messages déjà lus"))?;
    Ok(replay::replace(device, EMPTY_GUARD, &seen)?)
}
