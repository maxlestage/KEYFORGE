//! La confidentialité : la politique rangée avec les réglages, et ses décisions.
//!
//! Les décisions ([`Policy::must_lock`], [`Policy::clipboard_expiry`],
//! [`Policy::requires_authentication`]…) sont celles de `keyforge-privacy`, réexposées telles
//! quelles : l'app garde la politique lue à l'ouverture et n'a pas besoin de la session pour
//! les prendre.

use crate::change::Change;
use crate::preferences::adopt_v1_preferences;
use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_domain::{EventKind, Millis, Settings};
use keyforge_privacy::Policy;
use serde_json::{Map, Value};

/// Le nom de la politique parmi les réglages.
const PRIVACY: &str = "privacy";

/// Le délai d'effacement du presse-papiers de KeyForge 1, en secondes (0 : jamais).
const V1_CLIPBOARD: &str = "settings.clipboardExpiry";

/// Au-delà, ce n'est pas une politique.
const MAX_JSON: usize = 64 * 1024;

/// Lit une politique en JSON. Un champ inconnu est ignoré, un champ absent prend sa valeur par
/// défaut, une durée hors bornes est ramenée à la borne la plus proche.
pub fn read_policy(json: &str) -> Result<Policy> {
    if json.len() > MAX_JSON {
        return Err(CoreError::new(ErrorCode::TooLarge, "politique de confidentialité trop grande"));
    }
    serde_json::from_str(json).ok().and_then(|value| decoded(&value)).ok_or_else(unreadable)
}

/// La politique en JSON, que [`read_policy`] relit à l'identique.
pub fn write_policy(policy: &Policy) -> Result<String> {
    serde_json::to_string(policy).map_err(|_| unreadable())
}

impl Session {
    /// La politique de confidentialité en vigueur. Jamais choisie, ou illisible : celle du
    /// niveau Standard.
    pub fn policy(&self) -> Result<Policy> {
        Ok(stored(&self.settings()?).unwrap_or_default())
    }

    /// Change la politique. Une durée hors de ses bornes est refusée.
    ///
    /// À l'appelant d'avoir redemandé l'authentification quand
    /// [`Policy::change_requires_authentication`] le dit.
    pub fn set_policy(&mut self, policy: &Policy, now: Millis) -> Result<()> {
        policy.validate()?;
        if self.policy()? == *policy {
            return Ok(());
        }
        let mut values = self.settings()?;
        values.insert(PRIVACY.to_owned(), encoded(policy)?);
        self.change(now, |change| {
            change.put_settings(values)?;
            change.log(EventKind::SettingsChanged, None, None)
        })
    }
}

impl Change<'_, '_> {
    /// Reprend les réglages de KeyForge 1, donnés sous leurs noms de `UserDefaults`. Vrai si
    /// quelque chose a été écrit : une politique déjà en place est gardée, et rejouer la
    /// reprise ne change rien. À l'appelant de journaliser.
    pub(crate) fn adopt_v1_settings(&mut self, old: &Map<String, Value>) -> Result<bool> {
        let current = self.tx.get::<Settings>(Settings::ID)?;
        let mut values = current.map(|settings| settings.values).unwrap_or_default();
        if values.contains_key(PRIVACY) {
            return Ok(false);
        }
        values.insert(PRIVACY.to_owned(), encoded(&v1_policy(old))?);
        adopt_v1_preferences(&mut values, old);
        self.put_settings(values)?;
        Ok(true)
    }
}

/// La politique équivalente aux réglages de KeyForge 1. Seul le presse-papiers en relève : le
/// verrouillage biométrique décide comment l'app range ses clés ; les vibrations et les options du
/// générateur sont des [`crate::Preference`].
fn v1_policy(old: &Map<String, Value>) -> Policy {
    let longest = Policy { clipboard_clear: u32::MAX, ..Policy::default() }.bounded();
    match old.get(V1_CLIPBOARD).and_then(Value::as_u64) {
        None => Policy::default(),
        // « Jamais » n'existe plus : au plus près de ce choix, le délai le plus long.
        Some(0) => longest,
        Some(seconds) => {
            let clipboard_clear = u32::try_from(seconds).unwrap_or(u32::MAX);
            Policy { clipboard_clear, ..Policy::default() }.bounded()
        }
    }
}

/// Des réglages venus d'ailleurs (une sauvegarde) : leur politique ramenée dans ses bornes, ou
/// retirée si elle est illisible, ce qui rend celle par défaut. Le reste est gardé tel quel.
pub(crate) fn checked_settings(mut values: Map<String, Value>) -> Result<Map<String, Value>> {
    let policy = stored(&values);
    values.remove(PRIVACY);
    if let Some(policy) = policy {
        values.insert(PRIVACY.to_owned(), encoded(&policy)?);
    }
    Ok(values)
}

/// Le délai du presse-papiers, s'il n'est pas celui par défaut.
pub(crate) fn clipboard_clear(values: &Map<String, Value>) -> Option<u32> {
    let seconds = stored(values)?.clipboard_clear;
    (seconds != Policy::default().clipboard_clear).then_some(seconds)
}

/// Change le seul délai du presse-papiers, ramené dans ses bornes. `None` : celui par défaut.
pub(crate) fn with_clipboard_clear(
    mut values: Map<String, Value>,
    seconds: Option<u64>,
) -> Result<Map<String, Value>> {
    let policy = stored(&values).unwrap_or_default();
    let wanted = match seconds {
        Some(seconds) => u32::try_from(seconds).unwrap_or(u32::MAX),
        None => Policy::default().clipboard_clear,
    };
    let clipboard_clear = Policy { clipboard_clear: wanted, ..Policy::default() }.bounded().clipboard_clear;
    if clipboard_clear != policy.clipboard_clear {
        values.insert(PRIVACY.to_owned(), encoded(&Policy { clipboard_clear, ..policy })?);
    }
    Ok(values)
}

fn stored(values: &Map<String, Value>) -> Option<Policy> {
    decoded(values.get(PRIVACY)?)
}

/// Un objet seulement : `serde` accepterait aussi une liste, sans noms pour s'y retrouver.
fn decoded(value: &Value) -> Option<Policy> {
    value.as_object()?;
    serde_json::from_value(value.clone()).ok()
}

fn encoded(policy: &Policy) -> Result<Value> {
    serde_json::to_value(policy).map_err(|_| unreadable())
}

fn unreadable() -> CoreError {
    CoreError::invalid("politique de confidentialité illisible")
}
