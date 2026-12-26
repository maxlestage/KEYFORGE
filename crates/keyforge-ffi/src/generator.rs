//! Le générateur de secrets et l'analyse d'un mot de passe. Rien n'est gardé.

use crate::error::Result;
use crate::guard::contain;
use crate::types::{SecretString, now};
use core::ops::RangeInclusive;
use keyforge_core::generator::{self, Criterion, WordList};

pub(crate) use keyforge_core::generator::{CodeAlphabet, KeyAlphabet, TokenEncoding, UuidVersion};

pub(crate) type ApiKeyRecipe = generator::ApiKeyOptions;
pub(crate) type GibberishRecipe = generator::GibberishOptions;
pub(crate) type PassphraseRecipe = generator::PassphraseOptions;
pub(crate) type PasswordRecipe = generator::PasswordOptions;
pub(crate) type PinRecipe = generator::PinOptions;
pub(crate) type RecoveryCodesRecipe = generator::RecoveryOptions;
pub(crate) type SecretMode = generator::Mode;
pub(crate) type SecretProfile = generator::Profile;
pub(crate) type SecretRecipe = generator::Recipe;
pub(crate) type SecretStrength = generator::StrengthLevel;
pub(crate) type TemplateRecipe = generator::TemplateOptions;
pub(crate) type TokenRecipe = generator::TokenOptions;
pub(crate) type UuidRecipe = generator::UuidOptions;
pub(crate) type WordSeparator = generator::PassphraseSeparator;

/// Un mot de passe : au moins un caractère de chaque famille demandée.
#[uniffi::remote(Record)]
pub struct PasswordRecipe {
    /// La longueur.
    #[uniffi(default = 20)]
    pub length: u32,
    /// Au moins une majuscule.
    #[uniffi(default = true)]
    pub uppercase: bool,
    /// Au moins une minuscule.
    #[uniffi(default = true)]
    pub lowercase: bool,
    /// Au moins un chiffre.
    #[uniffi(default = true)]
    pub digits: bool,
    /// Au moins un symbole.
    #[uniffi(default = true)]
    pub symbols: bool,
    /// Écarte les caractères faciles à confondre.
    #[uniffi(default = false)]
    pub exclude_ambiguous: bool,
}

/// Le séparateur des mots d'une phrase.
#[uniffi::remote(Enum)]
pub enum WordSeparator {
    /// `-`
    Hyphen,
    /// `.`
    Dot,
    /// `_`
    Underscore,
    /// Une espace.
    Space,
    /// `/`
    Slash,
}

/// Une phrase de passe : des mots français tirés au hasard.
#[uniffi::remote(Record)]
pub struct PassphraseRecipe {
    /// Le séparateur.
    pub separator: WordSeparator,
    /// Le nombre de mots.
    #[uniffi(default = 5)]
    pub word_count: u32,
    /// Une majuscule à chaque mot.
    #[uniffi(default = false)]
    pub capitalize: bool,
    /// Un chiffre à la fin d'un des mots.
    #[uniffi(default = false)]
    pub include_number: bool,
}

/// Un code PIN.
#[uniffi::remote(Record)]
pub struct PinRecipe {
    /// Le nombre de chiffres.
    #[uniffi(default = 6)]
    pub length: u32,
}

/// Du charabia : tous les caractères visibles.
#[uniffi::remote(Record)]
pub struct GibberishRecipe {
    /// La longueur en caractères.
    #[uniffi(default = 24)]
    pub length: u32,
    /// Ajoute à l'ASCII des lettres et symboles Unicode.
    #[uniffi(default = true)]
    pub unicode: bool,
}

/// L'alphabet d'une clé d'API.
#[uniffi::remote(Enum)]
pub enum KeyAlphabet {
    /// Majuscules, minuscules et chiffres.
    Alphanumeric,
    /// Minuscules et chiffres.
    LowercaseAlphanumeric,
    /// Hexadécimal minuscule.
    Hex,
    /// Base32.
    Base32,
    /// Base64url.
    Base64Url,
}

/// Une clé d'API à préfixe.
#[uniffi::remote(Record)]
pub struct ApiKeyRecipe {
    /// L'alphabet de la partie aléatoire.
    pub alphabet: KeyAlphabet,
    /// Un préfixe public (`key_live_`), qui ne compte pas dans l'entropie.
    #[uniffi(default = "key_")]
    pub prefix: String,
    /// La longueur de la partie aléatoire.
    #[uniffi(default = 40)]
    pub length: u32,
}

/// L'écriture d'un jeton.
#[uniffi::remote(Enum)]
pub enum TokenEncoding {
    /// Hexadécimal minuscule.
    Hex,
    /// Base64url sans remplissage.
    Base64Url,
    /// Base64 ordinaire, avec remplissage.
    Base64,
    /// Base32 sans remplissage.
    Base32,
}

/// Un jeton : des octets aléatoires, encodés.
#[uniffi::remote(Record)]
pub struct TokenRecipe {
    /// L'écriture.
    pub encoding: TokenEncoding,
    /// Le nombre d'octets aléatoires.
    #[uniffi(default = 32)]
    pub bytes: u32,
}

/// L'alphabet des codes de secours.
#[uniffi::remote(Enum)]
pub enum CodeAlphabet {
    /// Minuscules et chiffres faciles à lire une fois imprimés.
    Readable,
    /// Chiffres.
    Digits,
}

/// Des codes de secours, un par ligne.
#[uniffi::remote(Record)]
pub struct RecoveryCodesRecipe {
    /// L'alphabet.
    pub alphabet: CodeAlphabet,
    /// Le nombre de codes.
    #[uniffi(default = 10)]
    pub count: u32,
    /// Le nombre de groupes par code.
    #[uniffi(default = 2)]
    pub groups: u32,
    /// La taille d'un groupe.
    #[uniffi(default = 5)]
    pub group_length: u32,
}

/// La version d'un UUID.
#[uniffi::remote(Enum)]
pub enum UuidVersion {
    /// Entièrement aléatoire.
    V4,
    /// La date (lisible par tous), puis 74 bits aléatoires.
    V7,
}

/// Des UUID, un par ligne.
#[uniffi::remote(Record)]
pub struct UuidRecipe {
    /// La version.
    pub version: UuidVersion,
    /// Le nombre d'UUID.
    #[uniffi(default = 1)]
    pub count: u32,
    /// En majuscules.
    #[uniffi(default = false)]
    pub uppercase: bool,
    /// Avec ses quatre tirets.
    #[uniffi(default = true)]
    pub hyphens: bool,
}

/// Un modèle personnalisé (`XXXXX-XXXXX`).
#[uniffi::remote(Record)]
pub struct TemplateRecipe {
    /// Le modèle.
    #[uniffi(default = "XXXXX-XXXXX-XXXXX-XXXXX")]
    pub pattern: String,
    /// Écarte les caractères faciles à confondre.
    #[uniffi(default = true)]
    pub exclude_ambiguous: bool,
}

/// Comment tirer un secret. Une longueur hors bornes (`generatorLimits`) y est ramenée.
#[uniffi::remote(Enum)]
pub enum SecretRecipe {
    /// Mot de passe.
    Password(PasswordRecipe),
    /// Phrase de passe.
    Passphrase(PassphraseRecipe),
    /// Code PIN.
    Pin(PinRecipe),
    /// Charabia.
    Gibberish(GibberishRecipe),
    /// Clé d'API.
    ApiKey(ApiKeyRecipe),
    /// Jeton.
    Token(TokenRecipe),
    /// Codes de secours, un par ligne.
    RecoveryCodes(RecoveryCodesRecipe),
    /// UUID.
    Uuid(UuidRecipe),
    /// Modèle personnalisé.
    Template(TemplateRecipe),
}

/// Un mode du générateur.
#[uniffi::remote(Enum)]
pub enum SecretMode {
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

/// Un profil prêt à l'emploi.
#[uniffi::remote(Enum)]
pub enum SecretProfile {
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

/// La solidité d'un secret.
#[uniffi::remote(Enum)]
pub enum SecretStrength {
    /// Moins de 28 bits.
    VeryWeak,
    /// Moins de 36 bits.
    Weak,
    /// Moins de 60 bits.
    Fair,
    /// Moins de 128 bits.
    Strong,
    /// 128 bits et plus.
    Excellent,
}

/// Un mode, pour le sélecteur.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SecretModeInfo {
    /// Le mode.
    pub mode: SecretMode,
    /// Le nom affiché.
    pub title: String,
    /// Le nom court, pour un sélecteur étroit.
    pub short_title: String,
    /// Sa recette par défaut.
    pub recipe: SecretRecipe,
}

/// Les modes du générateur, dans l'ordre d'affichage.
#[uniffi::export]
pub fn secret_modes() -> Vec<SecretModeInfo> {
    SecretMode::ALL
        .into_iter()
        .map(|mode| SecretModeInfo {
            mode,
            title: mode.title().to_owned(),
            short_title: mode.short_title().to_owned(),
            recipe: mode.default_recipe(),
        })
        .collect()
}

/// Un profil, pour la liste.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SecretProfileInfo {
    /// Le profil.
    pub profile: SecretProfile,
    /// Le nom affiché.
    pub title: String,
    /// Ce qu'il produit, en une phrase.
    pub explanation: String,
    /// Sa recette.
    pub recipe: SecretRecipe,
}

/// Les profils prêts à l'emploi, dans l'ordre d'affichage.
#[uniffi::export]
pub fn secret_profiles() -> Vec<SecretProfileInfo> {
    SecretProfile::ALL
        .into_iter()
        .map(|profile| SecretProfileInfo {
            profile,
            title: profile.title().to_owned(),
            explanation: profile.description().to_owned(),
            recipe: profile.recipe(),
        })
        .collect()
}

/// Des bornes, comprises.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Bounds {
    /// La plus petite valeur.
    pub min: u32,
    /// La plus grande.
    pub max: u32,
}

impl From<RangeInclusive<u32>> for Bounds {
    fn from(range: RangeInclusive<u32>) -> Self {
        Bounds { min: *range.start(), max: *range.end() }
    }
}

/// Les bornes de chaque recette.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct GeneratorLimits {
    /// La longueur d'un mot de passe.
    pub password_length: Bounds,
    /// Le nombre de mots d'une phrase.
    pub passphrase_words: Bounds,
    /// La longueur d'un code PIN.
    pub pin_length: Bounds,
    /// La longueur du charabia.
    pub gibberish_length: Bounds,
    /// La longueur de la partie aléatoire d'une clé d'API.
    pub api_key_length: Bounds,
    /// Le nombre d'octets d'un jeton.
    pub token_bytes: Bounds,
    /// Le nombre de codes de secours.
    pub recovery_codes: Bounds,
    /// Le nombre de groupes d'un code de secours.
    pub recovery_groups: Bounds,
    /// La taille d'un groupe.
    pub recovery_group_length: Bounds,
    /// Le nombre d'UUID.
    pub uuid_count: Bounds,
}

/// Les bornes de chaque recette, pour les curseurs.
#[uniffi::export]
pub fn generator_limits() -> GeneratorLimits {
    GeneratorLimits {
        password_length: PasswordRecipe::LENGTH.into(),
        passphrase_words: PassphraseRecipe::WORDS.into(),
        pin_length: PinRecipe::LENGTH.into(),
        gibberish_length: GibberishRecipe::LENGTH.into(),
        api_key_length: ApiKeyRecipe::LENGTH.into(),
        token_bytes: TokenRecipe::BYTES.into(),
        recovery_codes: RecoveryCodesRecipe::COUNT.into(),
        recovery_groups: RecoveryCodesRecipe::GROUPS.into(),
        recovery_group_length: RecoveryCodesRecipe::GROUP_LENGTH.into(),
        uuid_count: UuidRecipe::COUNT.into(),
    }
}

/// Une solidité, prête à montrer.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StrengthReading {
    /// L'entropie, en bits.
    pub bits: f64,
    /// Le niveau.
    pub level: SecretStrength,
    /// Le nom du niveau.
    pub title: String,
    /// La jauge, de 0 à 1.
    pub gauge: f64,
    /// Le temps de craquage, en français courant.
    pub crack_time: String,
}

impl StrengthReading {
    fn of(bits: f64) -> Self {
        let level = SecretStrength::from_bits(bits);
        StrengthReading {
            bits,
            level,
            title: level.title().to_owned(),
            gauge: generator::strength_progress(bits),
            crack_time: generator::describe_bits(bits),
        }
    }
}

/// Ce que valent `bits` bits d'entropie.
#[uniffi::export]
pub fn strength_of(bits: f64) -> StrengthReading {
    StrengthReading::of(bits)
}

/// Un secret tiré au hasard.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ForgedSecret {
    /// La valeur.
    pub value: SecretString,
    /// Le mode qui l'a produite.
    pub mode: SecretMode,
    /// Sa solidité, calculée sur le procédé de tirage. Pour des codes de secours, celle d'un code.
    pub strength: StrengthReading,
}

/// Tire un secret au hasard.
#[uniffi::export]
pub fn forge_secret(recipe: SecretRecipe) -> Result<ForgedSecret> {
    Ok(contain(|| {
        let secret = generator::generate(&recipe, now())?;
        let strength = StrengthReading::of(secret.entropy_bits);
        Ok(ForgedSecret { value: secret.value, mode: secret.mode, strength })
    })?)
}

/// Les mots des phrases de passe, pour compléter la saisie.
#[uniffi::export]
pub fn passphrase_words() -> Vec<String> {
    WordList::bundled().words().to_vec()
}

/// Un texte sans casse ni accents, tel que le cœur compare les noms : deux dossiers ou deux étiquettes au
/// même pliage n'en font qu'un.
#[uniffi::export]
pub fn folded_name(text: String) -> String {
    keyforge_core::fold(&text)
}

/// Une règle de l'analyse.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PasswordRule {
    /// Son libellé.
    pub title: String,
    /// Vrai si le mot de passe la respecte.
    pub passed: bool,
}

/// L'analyse d'un mot de passe choisi par quelqu'un.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PasswordReview {
    /// Sa solidité estimée.
    pub strength: StrengthReading,
    /// Le temps de craquage moyen, en secondes.
    pub crack_seconds: f64,
    /// Vrai s'il figure parmi les plus courants.
    pub is_common: bool,
    /// Vrai s'il est fait de répétitions ou de suites.
    pub has_patterns: bool,
    /// Les règles, dans l'ordre d'affichage.
    pub rules: Vec<PasswordRule>,
    /// Les conseils, du plus urgent au moins urgent.
    pub suggestions: Vec<String>,
}

/// Estime la solidité d'un mot de passe, sans rien envoyer ni garder.
#[uniffi::export]
pub fn review_password(password: SecretString) -> Result<PasswordReview> {
    Ok(contain(|| {
        let analysis = generator::analyze(password.expose());
        let rules = Criterion::ALL.map(|rule| PasswordRule {
            title: rule.title().to_owned(),
            passed: analysis.passed.contains(&rule),
        });
        Ok(PasswordReview {
            strength: StrengthReading::of(analysis.bits),
            crack_seconds: analysis.crack_seconds(),
            is_common: analysis.is_common,
            has_patterns: analysis.has_patterns,
            rules: rules.into(),
            suggestions: analysis.suggestions.iter().map(|&text| text.to_owned()).collect(),
        })
    })?)
}
