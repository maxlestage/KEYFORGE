use crate::{Level, Setting};
use core::fmt;
use core::ops::RangeInclusive;
use serde::de::{Deserializer, Error, Visitor};
use serde::{Deserialize, Serialize};

/// Un réglage refusé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PrivacyError {
    /// Une durée hors de ses bornes.
    #[error("réglage hors limites : {} (de {min} à {max} secondes)", .setting.info().name)]
    OutOfRange {
        /// Le réglage fautif.
        setting: Setting,
        /// Le minimum accepté.
        min: u32,
        /// Le maximum accepté.
        max: u32,
    },
}

/// Le résultat de la validation d'une politique.
pub type Result<T> = core::result::Result<T, PrivacyError>;

/// Les réglages de confidentialité. Les durées sont en secondes.
///
/// Par défaut : [`Level::Standard`]. À la relecture, un champ inconnu est ignoré, un champ
/// absent prend sa valeur par défaut, une durée hors bornes est ramenée à la borne la plus
/// proche : une politique d'une autre version ne bloque ni n'affaiblit l'application.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, from = "Stored")]
pub struct Policy {
    /// Verrouiller après ce temps sans toucher l'écran.
    pub inactivity_lock: u32,
    /// Verrouiller après ce temps en arrière-plan (0 : aussitôt).
    pub background_lock: u32,
    /// Verrouiller au bout de ce temps, quoi qu'il arrive.
    pub session_limit: u32,
    /// Effacer un secret du presse-papiers après ce temps.
    pub clipboard_clear: u32,
    /// Garder le presse-papiers sur cet appareil.
    pub clipboard_local_only: bool,
    /// Masquer de nouveau un secret révélé après ce temps.
    pub reveal_timeout: u32,
    /// Afficher les secrets masqués jusqu'à ce qu'on les révèle.
    pub mask_secrets: bool,
    /// Cacher le contenu dans le sélecteur d'apps.
    pub hide_in_app_switcher: bool,
    /// Cacher le contenu quand l'écran est enregistré ou recopié.
    pub hide_when_captured: bool,
    /// Pendant ce temps après une authentification, ne pas la redemander.
    pub auth_grace: u32,
    /// S'authentifier pour révéler un secret.
    pub auth_to_reveal: bool,
    /// S'authentifier pour copier un secret.
    pub auth_to_copy: bool,
    /// S'authentifier pour exporter ou sauvegarder.
    pub auth_to_export: bool,
    /// S'authentifier pour envoyer un secret à quelqu'un.
    pub auth_to_share: bool,
    /// S'authentifier pour effacer définitivement.
    pub auth_to_delete: bool,
    /// S'authentifier pour changer ces réglages.
    pub auth_to_change_settings: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Level::Standard.policy()
    }
}

/// Les bornes d'une durée, en secondes. `None` : le réglage n'est pas une durée.
pub(crate) fn bounds(setting: Setting) -> Option<RangeInclusive<u32>> {
    Some(match setting {
        Setting::InactivityLock => 15..=3_600,
        Setting::BackgroundLock => 0..=900,
        Setting::SessionLimit => 300..=86_400,
        Setting::ClipboardClear => 10..=300,
        Setting::RevealTimeout => 5..=120,
        Setting::AuthGrace => 0..=300,
        _ => return None,
    })
}

impl Policy {
    /// Vérifie que chaque durée est dans ses bornes.
    pub fn validate(&self) -> Result<()> {
        for setting in Setting::ALL {
            if let (Some(value), Some(range)) = (self.seconds(setting), bounds(setting))
                && !range.contains(&value)
            {
                return Err(PrivacyError::OutOfRange { setting, min: *range.start(), max: *range.end() });
            }
        }
        Ok(())
    }

    /// La même politique, chaque durée ramenée dans ses bornes. Toutes les décisions passent
    /// par elle.
    #[must_use]
    pub fn bounded(&self) -> Self {
        let mut policy = self.clone();
        for (setting, value) in [
            (Setting::InactivityLock, &mut policy.inactivity_lock),
            (Setting::BackgroundLock, &mut policy.background_lock),
            (Setting::SessionLimit, &mut policy.session_limit),
            (Setting::ClipboardClear, &mut policy.clipboard_clear),
            (Setting::RevealTimeout, &mut policy.reveal_timeout),
            (Setting::AuthGrace, &mut policy.auth_grace),
        ] {
            if let Some(range) = bounds(setting) {
                *value = (*value).clamp(*range.start(), *range.end());
            }
        }
        policy
    }
}

/// Une durée relue : n'importe quel nombre, ramené à un `u32`.
struct Seconds(u32);

impl<'de> Deserialize<'de> for Seconds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> core::result::Result<Self, D::Error> {
        struct Number;
        impl Visitor<'_> for Number {
            type Value = Seconds;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("un nombre de secondes")
            }

            fn visit_u64<E: Error>(self, value: u64) -> core::result::Result<Seconds, E> {
                Ok(Seconds(u32::try_from(value).unwrap_or(u32::MAX)))
            }

            fn visit_i64<E: Error>(self, value: i64) -> core::result::Result<Seconds, E> {
                self.visit_u64(u64::try_from(value).unwrap_or(0))
            }

            fn visit_f64<E: Error>(self, value: f64) -> core::result::Result<Seconds, E> {
                // Cette conversion sature aux bornes de `u32`.
                Ok(Seconds(value as u32))
            }
        }
        deserializer.deserialize_any(Number)
    }
}

/// La forme relue. Une durée absurde s'y ramène à une borne, au lieu de rendre toute la
/// politique illisible.
#[derive(Deserialize)]
#[serde(default)]
struct Stored {
    inactivity_lock: Seconds,
    background_lock: Seconds,
    session_limit: Seconds,
    clipboard_clear: Seconds,
    clipboard_local_only: bool,
    reveal_timeout: Seconds,
    mask_secrets: bool,
    hide_in_app_switcher: bool,
    hide_when_captured: bool,
    auth_grace: Seconds,
    auth_to_reveal: bool,
    auth_to_copy: bool,
    auth_to_export: bool,
    auth_to_share: bool,
    auth_to_delete: bool,
    auth_to_change_settings: bool,
}

impl Default for Stored {
    fn default() -> Self {
        let p = Policy::default();
        Stored {
            inactivity_lock: Seconds(p.inactivity_lock),
            background_lock: Seconds(p.background_lock),
            session_limit: Seconds(p.session_limit),
            clipboard_clear: Seconds(p.clipboard_clear),
            clipboard_local_only: p.clipboard_local_only,
            reveal_timeout: Seconds(p.reveal_timeout),
            mask_secrets: p.mask_secrets,
            hide_in_app_switcher: p.hide_in_app_switcher,
            hide_when_captured: p.hide_when_captured,
            auth_grace: Seconds(p.auth_grace),
            auth_to_reveal: p.auth_to_reveal,
            auth_to_copy: p.auth_to_copy,
            auth_to_export: p.auth_to_export,
            auth_to_share: p.auth_to_share,
            auth_to_delete: p.auth_to_delete,
            auth_to_change_settings: p.auth_to_change_settings,
        }
    }
}

impl From<Stored> for Policy {
    fn from(s: Stored) -> Self {
        Policy {
            inactivity_lock: s.inactivity_lock.0,
            background_lock: s.background_lock.0,
            session_limit: s.session_limit.0,
            clipboard_clear: s.clipboard_clear.0,
            clipboard_local_only: s.clipboard_local_only,
            reveal_timeout: s.reveal_timeout.0,
            mask_secrets: s.mask_secrets,
            hide_in_app_switcher: s.hide_in_app_switcher,
            hide_when_captured: s.hide_when_captured,
            auth_grace: s.auth_grace.0,
            auth_to_reveal: s.auth_to_reveal,
            auth_to_copy: s.auth_to_copy,
            auth_to_export: s.auth_to_export,
            auth_to_share: s.auth_to_share,
            auth_to_delete: s.auth_to_delete,
            auth_to_change_settings: s.auth_to_change_settings,
        }
        .bounded()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn relecture_tolerante() {
        let read = |json: &str| serde_json::from_str::<Policy>(json).unwrap();
        assert_eq!(read("{}"), Policy::default());
        // Champ d'une version future, champs absents.
        let policy = read(r#"{"futur":[1,2],"mask_secrets":false,"clipboard_clear":60}"#);
        assert_eq!(policy, Policy { mask_secrets: false, clipboard_clear: 60, ..Policy::default() });
        // Hors bornes : la borne la plus proche, jamais « désactivé ».
        let wild = read(r#"{"inactivity_lock":999999999999,"clipboard_clear":0,"session_limit":-5}"#);
        assert_eq!((wild.inactivity_lock, wild.clipboard_clear, wild.session_limit), (3_600, 10, 300));
        for huge in ["18446744073709551615", "1e300", "99999999999999999999999"] {
            assert_eq!(read(&format!(r#"{{"inactivity_lock":{huge}}}"#)).inactivity_lock, 3_600, "{huge}");
        }
        assert_eq!(read(r#"{"clipboard_clear":45.9,"session_limit":-1e300}"#).clipboard_clear, 45);
        assert!(serde_json::from_str::<Policy>(r#"{"mask_secrets":"non"}"#).is_err());
    }

    #[test]
    fn bornes_verifiees() {
        for level in Level::ALL {
            assert_eq!(level.policy().validate(), Ok(()));
        }
        let policy = Policy { clipboard_clear: 301, ..Policy::default() };
        let error = policy.validate().unwrap_err();
        assert_eq!(error, PrivacyError::OutOfRange { setting: Setting::ClipboardClear, min: 10, max: 300 });
        assert!(error.to_string().contains("de 10 à 300 secondes"), "{error}");
        assert_eq!(policy.bounded().clipboard_clear, 300);
    }

    proptest! {
        #[test]
        fn toute_politique_relue_est_valide(a in any::<i64>(), b in any::<i64>(), c in any::<i64>(), d in any::<bool>()) {
            let json = format!(
                r#"{{"inactivity_lock":{a},"background_lock":{b},"session_limit":{c},"auth_grace":{a},
                    "clipboard_clear":{b},"reveal_timeout":{c},"auth_to_copy":{d}}}"#
            );
            let policy: Policy = serde_json::from_str(&json).unwrap();
            prop_assert_eq!(policy.validate(), Ok(()));
            let again: Policy = serde_json::from_str(&serde_json::to_string(&policy).unwrap()).unwrap();
            prop_assert_eq!(again, policy);
        }
    }
}
