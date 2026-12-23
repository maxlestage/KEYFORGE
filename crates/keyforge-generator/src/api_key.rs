use crate::draw::{buffer, draw_into, text};
use crate::{CharacterClass, GeneratedSecret, GeneratorError, Mode, Result, entropy_bits};
use core::ops::RangeInclusive;
use keyforge_crypto::Random;
use serde::{Deserialize, Serialize};

/// L'alphabet de la partie aléatoire d'une clé d'API.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyAlphabet {
    /// Majuscules, minuscules et chiffres (62).
    #[default]
    Alphanumeric,
    /// Minuscules et chiffres (36).
    LowercaseAlphanumeric,
    /// Hexadécimal minuscule (16).
    Hex,
    /// Base32 de la RFC 4648 (32).
    Base32,
    /// Base64url de la RFC 4648 (64).
    Base64Url,
}

impl KeyAlphabet {
    /// Tous les alphabets.
    pub const ALL: [KeyAlphabet; 5] = [
        KeyAlphabet::Alphanumeric,
        KeyAlphabet::LowercaseAlphanumeric,
        KeyAlphabet::Hex,
        KeyAlphabet::Base32,
        KeyAlphabet::Base64Url,
    ];

    /// Ses caractères.
    pub fn characters(self) -> Vec<char> {
        use CharacterClass::{Digits, Lowercase, Uppercase};
        match self {
            KeyAlphabet::Alphanumeric => crate::charset::pool(&[Uppercase, Lowercase, Digits], false),
            KeyAlphabet::LowercaseAlphanumeric => crate::charset::pool(&[Lowercase, Digits], false),
            KeyAlphabet::Hex => ('0'..='9').chain('a'..='f').collect(),
            KeyAlphabet::Base32 => ('A'..='Z').chain('2'..='7').collect(),
            KeyAlphabet::Base64Url => {
                let mut all = crate::charset::pool(&[Uppercase, Lowercase, Digits], false);
                all.extend(['-', '_']);
                all
            }
        }
    }
}

/// Les réglages d'une clé d'API.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiKeyOptions {
    /// Un préfixe public (`key_live_`) : il dit à quoi sert la clé, et permet de la
    /// repérer dans un dépôt de code. Il ne compte pas dans l'entropie.
    pub prefix: String,
    /// L'alphabet de la partie aléatoire.
    pub alphabet: KeyAlphabet,
    /// La longueur de la partie aléatoire, ramenée dans [`ApiKeyOptions::LENGTH`].
    pub length: u32,
}

impl Default for ApiKeyOptions {
    fn default() -> Self {
        ApiKeyOptions { prefix: "key_".to_owned(), alphabet: KeyAlphabet::Alphanumeric, length: 40 }
    }
}

impl ApiKeyOptions {
    /// Les longueurs permises pour la partie aléatoire.
    pub const LENGTH: RangeInclusive<u32> = 16..=256;
    /// La longueur maximale du préfixe.
    pub const MAX_PREFIX: usize = 32;

    /// La longueur réellement utilisée.
    pub fn clamped_length(&self) -> u32 {
        self.length.clamp(*Self::LENGTH.start(), *Self::LENGTH.end())
    }

    /// L'entropie du tirage, en bits.
    pub fn entropy_bits(&self) -> f64 {
        entropy_bits(self.clamped_length(), self.alphabet.characters().len())
    }
}

/// Une clé d'API : le préfixe, puis des caractères uniformes.
pub fn api_key(options: &ApiKeyOptions, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    let prefix = &options.prefix;
    if prefix.len() > ApiKeyOptions::MAX_PREFIX || !prefix.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(GeneratorError::InvalidPrefix);
    }
    let length = options.clamped_length() as usize;
    let mut characters = buffer(prefix.len() + length);
    characters.extend(prefix.chars());
    draw_into(&mut characters, length, &options.alphabet.characters(), rng)?;
    Ok(GeneratedSecret { value: text(&characters), mode: Mode::ApiKey, entropy_bits: options.entropy_bits() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::chi_squared;
    use keyforge_testkit::deterministic;

    #[test]
    fn prefixe_alphabet_longueur() {
        let mut rng = deterministic("clé");
        for (alphabet, size) in KeyAlphabet::ALL.into_iter().zip([62, 36, 16, 32, 64]) {
            let options = ApiKeyOptions { prefix: "kf_test_".into(), alphabet, length: 48 };
            let key = api_key(&options, &mut rng).unwrap();
            let random = key.value.expose().strip_prefix("kf_test_").unwrap();
            let pool = alphabet.characters();
            assert_eq!(pool.len(), size);
            assert_eq!(random.len(), 48);
            assert!(random.chars().all(|c| pool.contains(&c)));
            assert!((key.entropy_bits - 48.0 * (size as f64).log2()).abs() < 1e-9);
        }
    }

    #[test]
    fn bornes() {
        let mut rng = deterministic("bornes");
        let mut run = |prefix: &str, length| {
            api_key(&ApiKeyOptions { prefix: prefix.into(), length, ..Default::default() }, &mut rng)
        };
        assert_eq!(run("", 0).unwrap().value.len(), 16);
        assert_eq!(run("", u32::MAX).unwrap().value.len(), 256);
        for prefix in ["a b", "clé_", "x\n", &"p".repeat(33)] {
            assert_eq!(run(prefix, 32), Err(GeneratorError::InvalidPrefix));
        }
    }

    #[test]
    fn alphabet_sans_biais_grossier() {
        // 62 ne divise pas une puissance de deux : un modulo se verrait ici.
        let mut rng = deterministic("62");
        let options = ApiKeyOptions { prefix: String::new(), length: 256, ..Default::default() };
        let pool = options.alphabet.characters();
        let mut counts = [0u32; 62];
        for _ in 0..400 {
            for c in api_key(&options, &mut rng).unwrap().value.expose().chars() {
                counts[pool.iter().position(|&p| p == c).unwrap()] += 1;
            }
        }
        // 61 degrés de liberté, seuil à 0,1 %.
        assert!(chi_squared(&counts) < 100.9, "{}", chi_squared(&counts));
    }
}
