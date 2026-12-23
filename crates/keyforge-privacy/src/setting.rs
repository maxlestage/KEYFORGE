use crate::Policy;
use serde::{Deserialize, Serialize};

/// Un réglage de la politique.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    /// [`Policy::inactivity_lock`].
    InactivityLock,
    /// [`Policy::background_lock`].
    BackgroundLock,
    /// [`Policy::session_limit`].
    SessionLimit,
    /// [`Policy::clipboard_clear`].
    ClipboardClear,
    /// [`Policy::clipboard_local_only`].
    ClipboardLocalOnly,
    /// [`Policy::reveal_timeout`].
    RevealTimeout,
    /// [`Policy::mask_secrets`].
    MaskSecrets,
    /// [`Policy::hide_in_app_switcher`].
    HideInAppSwitcher,
    /// [`Policy::hide_when_captured`].
    HideWhenCaptured,
    /// [`Policy::auth_grace`].
    AuthGrace,
    /// [`Policy::auth_to_reveal`].
    AuthToReveal,
    /// [`Policy::auth_to_copy`].
    AuthToCopy,
    /// [`Policy::auth_to_export`].
    AuthToExport,
    /// [`Policy::auth_to_share`].
    AuthToShare,
    /// [`Policy::auth_to_delete`].
    AuthToDelete,
    /// [`Policy::auth_to_change_settings`].
    AuthToChangeSettings,
}

/// De quoi présenter un réglage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingInfo {
    /// Son nom.
    pub name: &'static str,
    /// Ce qu'il fait, et contre quoi, en une phrase.
    pub explanation: &'static str,
    /// Les bornes en secondes, si c'est une durée.
    pub bounds: Option<(u32, u32)>,
}

impl Setting {
    /// Tous les réglages, dans l'ordre d'affichage.
    pub const ALL: [Setting; 16] = [
        Setting::InactivityLock,
        Setting::BackgroundLock,
        Setting::SessionLimit,
        Setting::ClipboardClear,
        Setting::ClipboardLocalOnly,
        Setting::RevealTimeout,
        Setting::MaskSecrets,
        Setting::HideInAppSwitcher,
        Setting::HideWhenCaptured,
        Setting::AuthGrace,
        Setting::AuthToReveal,
        Setting::AuthToCopy,
        Setting::AuthToExport,
        Setting::AuthToShare,
        Setting::AuthToDelete,
        Setting::AuthToChangeSettings,
    ];

    /// Le nom, l'explication et les bornes du réglage.
    pub fn info(self) -> SettingInfo {
        let (name, explanation) = match self {
            Setting::InactivityLock => (
                "Verrouillage après inactivité",
                "Le coffre se referme si l'écran n'est pas touché pendant ce temps, au cas où l'appareil resterait sans surveillance.",
            ),
            Setting::BackgroundLock => (
                "Verrouillage en arrière-plan",
                "Le coffre se referme si vous restez dans une autre app plus longtemps que ce délai.",
            ),
            Setting::SessionLimit => (
                "Durée maximale d'ouverture",
                "Le coffre se referme au bout de ce temps même si vous vous en servez, pour qu'une ouverture ne dure jamais indéfiniment.",
            ),
            Setting::ClipboardClear => (
                "Effacement du presse-papiers",
                "Un secret copié disparaît du presse-papiers après ce temps, pour qu'une autre app ne le lise pas plus tard.",
            ),
            Setting::ClipboardLocalOnly => (
                "Presse-papiers local",
                "Un secret copié reste sur cet appareil et n'est pas transmis à vos autres appareils Apple.",
            ),
            Setting::RevealTimeout => (
                "Durée d'affichage d'un secret",
                "Un secret révélé se masque de nouveau tout seul après ce temps.",
            ),
            Setting::MaskSecrets => (
                "Secrets masqués",
                "Les secrets s'affichent sous forme de points jusqu'à ce que vous les révéliez, à l'abri des regards.",
            ),
            Setting::HideInAppSwitcher => (
                "Écran masqué dans le sélecteur d'apps",
                "Le contenu est caché dès que vous quittez l'app, pour qu'iOS n'en garde pas une image.",
            ),
            Setting::HideWhenCaptured => (
                "Écran masqué pendant une capture",
                "Le contenu est caché quand l'écran est enregistré, recopié ou diffusé.",
            ),
            Setting::AuthGrace => (
                "Délai entre deux authentifications",
                "Une authentification vaut pour les actions suivantes pendant ce temps ; à zéro, chaque action la redemande.",
            ),
            Setting::AuthToReveal => (
                "S'authentifier pour révéler",
                "Face ID, Touch ID ou le code est demandé avant d'afficher un secret, même coffre ouvert.",
            ),
            Setting::AuthToCopy => (
                "S'authentifier pour copier",
                "Face ID, Touch ID ou le code est demandé avant de copier un secret, même coffre ouvert.",
            ),
            Setting::AuthToExport => (
                "S'authentifier pour exporter",
                "Face ID, Touch ID ou le code est demandé avant de sortir des données de l'app, sauvegardes comprises.",
            ),
            Setting::AuthToShare => (
                "S'authentifier pour partager",
                "Face ID, Touch ID ou le code est demandé avant d'envoyer un secret à quelqu'un.",
            ),
            Setting::AuthToDelete => (
                "S'authentifier pour effacer",
                "Face ID, Touch ID ou le code est demandé avant d'effacer définitivement une donnée.",
            ),
            Setting::AuthToChangeSettings => (
                "S'authentifier pour changer ces réglages",
                "Face ID, Touch ID ou le code est demandé avant de modifier la confidentialité ; affaiblir un réglage le demande toujours.",
            ),
        };
        let bounds = crate::policy::bounds(self).map(|r| (*r.start(), *r.end()));
        SettingInfo { name, explanation, bounds }
    }
}

impl Policy {
    /// La valeur d'un réglage de durée, en secondes ; `None` pour un oui ou non.
    pub fn seconds(&self, setting: Setting) -> Option<u32> {
        Some(match setting {
            Setting::InactivityLock => self.inactivity_lock,
            Setting::BackgroundLock => self.background_lock,
            Setting::SessionLimit => self.session_limit,
            Setting::ClipboardClear => self.clipboard_clear,
            Setting::RevealTimeout => self.reveal_timeout,
            Setting::AuthGrace => self.auth_grace,
            _ => return None,
        })
    }

    /// La valeur d'un réglage oui ou non ; `None` pour une durée.
    pub fn enabled(&self, setting: Setting) -> Option<bool> {
        Some(match setting {
            Setting::ClipboardLocalOnly => self.clipboard_local_only,
            Setting::MaskSecrets => self.mask_secrets,
            Setting::HideInAppSwitcher => self.hide_in_app_switcher,
            Setting::HideWhenCaptured => self.hide_when_captured,
            Setting::AuthToReveal => self.auth_to_reveal,
            Setting::AuthToCopy => self.auth_to_copy,
            Setting::AuthToExport => self.auth_to_export,
            Setting::AuthToShare => self.auth_to_share,
            Setting::AuthToDelete => self.auth_to_delete,
            Setting::AuthToChangeSettings => self.auth_to_change_settings,
            _ => return None,
        })
    }

    /// Les réglages moins stricts ici que dans `other`. Pour toutes les durées, plus court
    /// est plus strict ; pour tous les autres, « oui » est plus strict.
    pub fn weaker_than(&self, other: &Policy) -> Vec<Setting> {
        let (own, other) = (self.bounded(), other.bounded());
        Setting::ALL
            .into_iter()
            .filter(|s| own.seconds(*s) > other.seconds(*s) || own.enabled(*s) < other.enabled(*s))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn chaque_reglage_est_explique_en_une_phrase() {
        for setting in Setting::ALL {
            let info = setting.info();
            assert!(info.explanation.ends_with('.'), "{setting:?}");
            assert_eq!(info.explanation.matches(". ").count(), 0, "{setting:?}");
            let policy = Policy::default();
            assert_eq!(policy.seconds(setting).is_some(), info.bounds.is_some());
            assert_ne!(policy.seconds(setting).is_some(), policy.enabled(setting).is_some());
        }
        assert_eq!(Setting::ALL.iter().map(|s| s.info().name).collect::<HashSet<_>>().len(), 16);
    }

    #[test]
    fn la_liste_couvre_la_politique() {
        let json = serde_json::to_value(Policy::default()).unwrap();
        let fields: HashSet<String> = json.as_object().unwrap().keys().cloned().collect();
        let listed = Setting::ALL.map(|s| serde_json::to_value(s).unwrap().as_str().unwrap().to_owned());
        assert_eq!(fields, HashSet::from(listed));
    }
}
