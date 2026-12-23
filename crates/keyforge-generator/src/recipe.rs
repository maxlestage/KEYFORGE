use crate::{
    ApiKeyOptions, GeneratedSecret, GibberishOptions, PassphraseOptions, PasswordOptions, PinOptions,
    RecoveryOptions, Result, TemplateOptions, TokenOptions, UuidOptions, WordList,
};
use keyforge_crypto::{Random, system_random};
use keyforge_domain::Millis;
use serde::{Deserialize, Serialize};

/// Le genre d'un secret généré.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Mot de passe.
    Password,
    /// Phrase de passe.
    Passphrase,
    /// Code PIN.
    Pin,
    /// Charabia.
    Gibberish,
    /// Clé d'API.
    ApiKey,
    /// Jeton.
    Token,
    /// Codes de secours.
    RecoveryCodes,
    /// UUID.
    Uuid,
    /// Modèle personnalisé.
    Template,
}

impl Mode {
    /// Tous les modes.
    pub const ALL: [Mode; 9] = [
        Mode::Password,
        Mode::Passphrase,
        Mode::Pin,
        Mode::Gibberish,
        Mode::ApiKey,
        Mode::Token,
        Mode::RecoveryCodes,
        Mode::Uuid,
        Mode::Template,
    ];

    /// Le nom affiché.
    pub fn title(self) -> &'static str {
        match self {
            Mode::Password => "Mot de passe",
            Mode::Passphrase => "Phrase de passe",
            Mode::Pin => "Code PIN",
            Mode::Gibberish => "Charabia",
            Mode::ApiKey => "Clé d'API",
            Mode::Token => "Jeton",
            Mode::RecoveryCodes => "Codes de secours",
            Mode::Uuid => "UUID",
            Mode::Template => "Modèle personnalisé",
        }
    }

    /// Le nom court, pour un sélecteur étroit.
    pub fn short_title(self) -> &'static str {
        match self {
            Mode::Passphrase => "Phrase",
            Mode::Pin => "PIN",
            Mode::RecoveryCodes => "Secours",
            Mode::Template => "Modèle",
            other => other.title(),
        }
    }

    /// La recette par défaut de ce mode.
    pub fn default_recipe(self) -> Recipe {
        match self {
            Mode::Password => Recipe::Password(PasswordOptions::default()),
            Mode::Passphrase => Recipe::Passphrase(PassphraseOptions::default()),
            Mode::Pin => Recipe::Pin(PinOptions::default()),
            Mode::Gibberish => Recipe::Gibberish(GibberishOptions::default()),
            Mode::ApiKey => Recipe::ApiKey(ApiKeyOptions::default()),
            Mode::Token => Recipe::Token(TokenOptions::default()),
            Mode::RecoveryCodes => Recipe::RecoveryCodes(RecoveryOptions::default()),
            Mode::Uuid => Recipe::Uuid(UuidOptions::default()),
            Mode::Template => Recipe::Template(TemplateOptions::default()),
        }
    }
}

/// Un mode et ses réglages : tout ce qu'il faut pour générer, et rien de secret. Peut
/// s'enregistrer dans les réglages de l'application.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "options", rename_all = "snake_case")]
pub enum Recipe {
    /// Mot de passe.
    Password(PasswordOptions),
    /// Phrase de passe (mots de [`WordList::bundled`]).
    Passphrase(PassphraseOptions),
    /// Code PIN.
    Pin(PinOptions),
    /// Charabia.
    Gibberish(GibberishOptions),
    /// Clé d'API.
    ApiKey(ApiKeyOptions),
    /// Jeton.
    Token(TokenOptions),
    /// Codes de secours, un par ligne.
    RecoveryCodes(RecoveryOptions),
    /// UUID.
    Uuid(UuidOptions),
    /// Modèle personnalisé.
    Template(TemplateOptions),
}

impl Recipe {
    /// Le mode de cette recette.
    pub fn mode(&self) -> Mode {
        match self {
            Recipe::Password(_) => Mode::Password,
            Recipe::Passphrase(_) => Mode::Passphrase,
            Recipe::Pin(_) => Mode::Pin,
            Recipe::Gibberish(_) => Mode::Gibberish,
            Recipe::ApiKey(_) => Mode::ApiKey,
            Recipe::Token(_) => Mode::Token,
            Recipe::RecoveryCodes(_) => Mode::RecoveryCodes,
            Recipe::Uuid(_) => Mode::Uuid,
            Recipe::Template(_) => Mode::Template,
        }
    }
}

/// Génère un secret avec le hasard du système. `now` ne sert qu'aux UUID v7.
pub fn generate(recipe: &Recipe, now: Millis) -> Result<GeneratedSecret> {
    generate_with(recipe, now, &mut system_random())
}

/// Génère un secret avec un hasard fourni (tests rejouables).
pub fn generate_with(
    recipe: &Recipe,
    now: Millis,
    rng: &mut (impl Random + ?Sized),
) -> Result<GeneratedSecret> {
    match recipe {
        Recipe::Password(options) => crate::password(options, rng),
        Recipe::Passphrase(options) => crate::passphrase(options, WordList::bundled(), rng),
        Recipe::Pin(options) => crate::pin(options, rng),
        Recipe::Gibberish(options) => crate::gibberish(options, rng),
        Recipe::ApiKey(options) => crate::api_key(options, rng),
        Recipe::Token(options) => crate::token(options, rng),
        Recipe::RecoveryCodes(options) => crate::recovery_codes(options, rng).map(|set| set.into_secret()),
        Recipe::Uuid(options) => crate::uuid(options, now, rng),
        Recipe::Template(options) => crate::template(options, rng),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::{NOW, deterministic};

    #[test]
    fn tous_les_modes() {
        for mode in Mode::ALL {
            let recipe = mode.default_recipe();
            let secret = generate(&recipe, NOW).unwrap();
            assert_eq!((recipe.mode(), secret.mode), (mode, mode));
            assert!(!secret.value.is_empty() && secret.entropy_bits > 0.0);
            assert!(!format!("{secret:?}").contains(secret.value.expose()));
            assert_ne!(secret, generate(&recipe, NOW).unwrap());
            let run = || generate_with(&recipe, NOW, &mut deterministic("recette")).unwrap();
            assert_eq!(run(), run());
        }
    }

    #[test]
    fn json_stable_et_tolerant() {
        for mode in Mode::ALL {
            let recipe = mode.default_recipe();
            let json = serde_json::to_string(&recipe).unwrap();
            assert_eq!(serde_json::from_str::<Recipe>(&json).unwrap(), recipe);
        }
        let recipe: Recipe = serde_json::from_str(r#"{"mode":"password","options":{"length":32}}"#).unwrap();
        assert_eq!(recipe, Recipe::Password(PasswordOptions { length: 32, ..Default::default() }));
        assert!(serde_json::from_str::<Recipe>(r#"{"mode":"inconnu","options":{}}"#).is_err());
    }
}
