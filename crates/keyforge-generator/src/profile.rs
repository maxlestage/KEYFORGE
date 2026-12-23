use crate::{ApiKeyOptions, PassphraseOptions, PasswordOptions, PinOptions, Recipe};
use serde::{Deserialize, Serialize};

/// Des réglages prêts à l'emploi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Un compte sur un site.
    Website,
    /// Un secret à coller dans un fichier de configuration ou un terminal.
    Developer,
    /// Un compte à hauts privilèges.
    Administrator,
    /// Une clé d'API à préfixe.
    ApiKey,
    /// Un code à usage unique et de courte durée.
    TemporaryCode,
    /// Une phrase à retenir.
    Passphrase,
}

impl Profile {
    /// Tous les profils.
    pub const ALL: [Profile; 6] = [
        Profile::Website,
        Profile::Developer,
        Profile::Administrator,
        Profile::ApiKey,
        Profile::TemporaryCode,
        Profile::Passphrase,
    ];

    /// Le nom affiché.
    pub fn title(self) -> &'static str {
        match self {
            Profile::Website => "Site web",
            Profile::Developer => "Développeur",
            Profile::Administrator => "Administrateur",
            Profile::ApiKey => "Clé d'API",
            Profile::TemporaryCode => "Code temporaire",
            Profile::Passphrase => "Phrase secrète",
        }
    }

    /// Ce que le profil produit, en une phrase.
    pub fn description(self) -> &'static str {
        match self {
            Profile::Website => "20 caractères de toutes les familles, acceptés par la plupart des sites.",
            Profile::Developer => {
                "32 lettres et chiffres, sans symbole à échapper dans un terminal ou un fichier .env."
            }
            Profile::Administrator => "32 caractères de toutes les familles, pour un compte sensible.",
            Profile::ApiKey => "Un préfixe lisible, puis 40 lettres et chiffres aléatoires.",
            Profile::TemporaryCode => {
                "8 chiffres. À réserver à un usage unique, de courte durée, aux essais limités."
            }
            Profile::Passphrase => "7 mots français faciles à retenir et à taper.",
        }
    }

    /// Sa recette.
    pub fn recipe(self) -> Recipe {
        match self {
            Profile::Website => Recipe::Password(PasswordOptions::default()),
            Profile::Developer => {
                Recipe::Password(PasswordOptions { length: 32, symbols: false, ..Default::default() })
            }
            Profile::Administrator => Recipe::Password(PasswordOptions { length: 32, ..Default::default() }),
            Profile::ApiKey => Recipe::ApiKey(ApiKeyOptions::default()),
            Profile::TemporaryCode => Recipe::Pin(PinOptions { length: 8 }),
            Profile::Passphrase => {
                Recipe::Passphrase(PassphraseOptions { word_count: 7, ..Default::default() })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{StrengthLevel, generate};
    use keyforge_testkit::NOW;

    #[test]
    fn force_de_chaque_profil() {
        for (profile, level) in [
            (Profile::Website, StrengthLevel::Excellent),
            (Profile::Developer, StrengthLevel::Excellent),
            (Profile::Administrator, StrengthLevel::Excellent),
            (Profile::ApiKey, StrengthLevel::Excellent),
            (Profile::TemporaryCode, StrengthLevel::VeryWeak),
            (Profile::Passphrase, StrengthLevel::Strong),
        ] {
            assert_eq!(generate(&profile.recipe(), NOW).unwrap().strength(), level, "{profile:?}");
        }
    }

    #[test]
    fn developpeur_sans_rien_a_echapper() {
        let secret = generate(&Profile::Developer.recipe(), NOW).unwrap();
        assert!(secret.value.expose().bytes().all(|b| b.is_ascii_alphanumeric()));
    }
}
