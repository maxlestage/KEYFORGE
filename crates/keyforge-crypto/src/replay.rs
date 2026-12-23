//! La mémoire des premiers messages déjà lus, tenue aussi longtemps que les clés qu'ils
//! visent.
//!
//! Brocolis oublie une clé éphémère 37 jours après l'avoir vue : le temps que vit une clé
//! pré-signée **renouvelée chaque semaine**. Une app qui n'a pas été ouverte pendant un mois
//! n'a rien renouvelé : sa clé ouvre encore le message, mais plus rien ne se souvient de
//! l'avoir lu. Avant chaque opération qui ferait oublier Brocolis, les traces encore utiles
//! sont donc redatées.

use crate::{CryptoError, Result};
use brocolis_proto::paquet::PREKEY_GRACE;
use brocolis_proto::{Device, JOUR, ReplayGuard};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Ce qu'il faut lire de l'état JSON d'un appareil. Les secrets n'y sont pas copiés.
#[derive(Deserialize)]
struct State {
    signed_prekeys: Vec<Prekey>,
    replay: Memory,
}

#[derive(Deserialize)]
struct Prekey {
    created_at: u64,
    replaced_at: Option<u64>,
}

#[derive(Deserialize, Serialize)]
struct Memory {
    seen: Vec<Seen>,
}

#[derive(Deserialize, Serialize)]
struct Seen {
    ek: String,
    at: u64,
}

/// L'appareil à l'heure `now` (en secondes) : ses clés expirées effacées, et la trace de
/// chaque message qu'une clé restante ouvrirait encore gardée au moins un jour de plus.
pub fn refresh(device: &Device, now: u64) -> Result<Device> {
    let mut device = preserve(device, now)?;
    device.purge(now);
    Ok(device)
}

/// Vrai si la clé courante est datée de plus d'un jour après `now` : l'horloge était en
/// avance quand elle est née. Brocolis attendrait cette date, parfois des années, avant de la
/// dire bonne à renouveler.
pub fn born_in_the_future(device: &Device, now: u64) -> Result<bool> {
    let state: State =
        serde_json::from_str(&Zeroizing::new(device.to_json())).map_err(|_| CryptoError::Format)?;
    Ok(state.signed_prekeys.last().is_some_and(|k| k.created_at > now.saturating_add(JOUR)))
}

fn preserve(device: &Device, now: u64) -> Result<Device> {
    let json = Zeroizing::new(device.to_json());
    let State { signed_prekeys, replay } = serde_json::from_str(&json).map_err(|_| CryptoError::Format)?;
    let oldest = signed_prekeys
        .iter()
        .filter(|k| k.replaced_at.is_none_or(|at| at.saturating_add(PREKEY_GRACE) > now))
        // Une clé datée du futur ne dit pas depuis quand elle sert.
        .map(|k| if k.created_at > now { 0 } else { k.created_at })
        .min();
    let floor = now.saturating_sub(ReplayGuard::MAX_AGE - JOUR);
    // Un jour de marge : l'horloge a pu être corrigée entre la clé et le message.
    let needed = |seen: &Seen| seen.at < floor && oldest.is_some_and(|o| seen.at.saturating_add(JOUR) >= o);
    if !replay.seen.iter().any(needed) {
        return Ok(device.clone());
    }
    let before = write(&replay)?;
    let seen =
        replay.seen.into_iter().map(|s| if needed(&s) { Seen { at: floor, ..s } } else { s }).collect();
    let after = write(&Memory { seen })?;
    replace(device, &before, &after)
}

/// Un appareil avec une autre mémoire des messages : `before` et `after` sont le JSON de
/// [`ReplayGuard`]. Brocolis ne laisse pas la remplacer : on passe par le JSON de l'appareil,
/// puis on vérifie que l'appareil relu l'a bien reprise. Si Brocolis changeait ce format,
/// l'opération échouerait au lieu de perdre la protection en silence.
pub fn replace(device: &Device, before: &str, after: &str) -> Result<Device> {
    let json = Zeroizing::new(device.to_json());
    let (head, tail) = json.split_once(before).ok_or(CryptoError::Format)?;
    let mut full = Zeroizing::new(String::with_capacity(json.len() + after.len()));
    for part in [head, after, tail] {
        full.push_str(part);
    }
    let restored = Device::from_json(&full)?;
    if !Zeroizing::new(restored.to_json()).contains(after) {
        return Err(CryptoError::Format);
    }
    Ok(restored)
}

fn write(memory: &Memory) -> Result<String> {
    serde_json::to_string(memory).map_err(|_| CryptoError::Format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system_random;

    const T0: u64 = 1_800_000_000;

    /// Un appareil créé à `T0`, qui a lu un message `day` jours plus tard.
    fn device(day: u64) -> Device {
        let mut rng = system_random();
        let mut bob = Device::generate(&mut rng, T0, true);
        let alice = Device::generate(&mut rng, T0, true);
        let token = alice.initiate4(&bob.bundle().unwrap(), &mut rng).unwrap().encrypt_token("x").unwrap();
        bob.accept4(&token, T0 + day * JOUR, &mut rng).unwrap();
        bob
    }

    fn dates(device: &Device) -> Vec<u64> {
        let state: State = serde_json::from_str(&device.to_json()).unwrap();
        state.replay.seen.iter().map(|s| (s.at - T0) / JOUR).collect()
    }

    #[test]
    fn rien_ne_change_avant_l_echeance() {
        let device = device(3);
        for day in [3, 7, 39] {
            let refreshed = refresh(&device, T0 + day * JOUR).unwrap();
            assert_eq!(refreshed.to_json(), device.to_json(), "jour {day}");
        }
    }

    #[test]
    fn la_trace_vit_autant_que_la_cle_et_pas_plus() {
        let mut device = refresh(&device(0), T0 + 100 * JOUR).unwrap();
        assert_eq!(dates(&device), [64]);
        device.rotate(&mut system_random(), T0 + 100 * JOUR);
        for day in 101..130 {
            device = refresh(&device, T0 + day * JOUR).unwrap();
            assert_eq!(dates(&device).len(), 1, "jour {day}");
        }
        // Au jour 130 la clé visée disparaît ; sa trace suit.
        device = refresh(&device, T0 + 131 * JOUR).unwrap();
        assert!(dates(&device).is_empty());
    }

    #[test]
    fn cle_datee_du_futur() {
        let mut rng = system_random();
        let mut bob = Device::generate(&mut rng, T0 + 9_999 * JOUR, true);
        let token = bob.initiate4(&bob.bundle().unwrap(), &mut rng).unwrap().encrypt_token("x").unwrap();
        bob.accept4(&token, T0, &mut rng).unwrap();
        assert_eq!(dates(&refresh(&bob, T0 + 50 * JOUR).unwrap()), [14]);
    }
}
