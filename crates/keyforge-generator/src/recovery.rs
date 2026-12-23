use crate::draw::{buffer, draw_into, text};
use crate::{CharacterClass, GeneratedSecret, GeneratorError, Mode, Result, StrengthLevel};
use core::ops::RangeInclusive;
use keyforge_crypto::Random;
use keyforge_domain::SecretString;
use serde::{Deserialize, Serialize};

/// L'alphabet des codes de secours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeAlphabet {
    /// Minuscules et chiffres sans `0`, `o`, `1`, `l`, `i` : lisibles une fois imprimés (31).
    #[default]
    Readable,
    /// Chiffres (10).
    Digits,
}

impl CodeAlphabet {
    /// Ses caractères.
    pub fn characters(self) -> Vec<char> {
        match self {
            CodeAlphabet::Readable => "abcdefghjkmnpqrstuvwxyz23456789".chars().collect(),
            CodeAlphabet::Digits => CharacterClass::Digits.pool(false),
        }
    }
}

/// Les réglages d'une série de codes de secours (`k7m2p-9xq4r`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecoveryOptions {
    /// Le nombre de codes, ramené dans [`RecoveryOptions::COUNT`].
    pub count: u32,
    /// Le nombre de groupes par code, ramené dans [`RecoveryOptions::GROUPS`].
    pub groups: u32,
    /// La taille d'un groupe, ramenée dans [`RecoveryOptions::GROUP_LENGTH`].
    pub group_length: u32,
    /// L'alphabet.
    pub alphabet: CodeAlphabet,
}

impl Default for RecoveryOptions {
    fn default() -> Self {
        RecoveryOptions { count: 10, groups: 2, group_length: 5, alphabet: CodeAlphabet::Readable }
    }
}

impl RecoveryOptions {
    /// Les nombres de codes permis.
    pub const COUNT: RangeInclusive<u32> = 1..=32;
    /// Les nombres de groupes permis.
    pub const GROUPS: RangeInclusive<u32> = 1..=8;
    /// Les tailles de groupe permises.
    pub const GROUP_LENGTH: RangeInclusive<u32> = 2..=8;
    /// Le nombre minimal de caractères aléatoires d'un code.
    pub const MIN_CODE: u32 = 8;

    /// Le nombre de codes réellement produit.
    pub fn clamped_count(&self) -> u32 {
        self.count.clamp(*Self::COUNT.start(), *Self::COUNT.end())
    }

    fn shape(&self) -> (u32, u32) {
        (
            self.groups.clamp(*Self::GROUPS.start(), *Self::GROUPS.end()),
            self.group_length.clamp(*Self::GROUP_LENGTH.start(), *Self::GROUP_LENGTH.end()),
        )
    }

    /// L'entropie d'**un** code, en bits, même pour qui connaît tous les autres. Les codes
    /// d'une série sont tous différents : le dernier est tiré parmi ceux qui restent.
    pub fn entropy_bits(&self) -> f64 {
        let (groups, group_length) = self.shape();
        let space = (self.alphabet.characters().len() as f64).powf(f64::from(groups * group_length));
        (space - f64::from(self.clamped_count() - 1)).log2()
    }
}

/// Une série de codes de secours.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryCodeSet {
    /// Les codes, tous différents.
    pub codes: Vec<SecretString>,
    /// L'entropie d'un code, en bits.
    pub entropy_bits: f64,
}

impl RecoveryCodeSet {
    /// Le niveau d'un code.
    pub fn strength(&self) -> StrengthLevel {
        StrengthLevel::from_bits(self.entropy_bits)
    }

    /// Un seul texte, un code par ligne. L'entropie reste celle d'un code : un seul suffit
    /// pour entrer.
    pub fn into_secret(self) -> GeneratedSecret {
        let size = self.codes.iter().map(|code| code.len() + 1).sum();
        let mut lines = String::with_capacity(size);
        for (i, code) in self.codes.iter().enumerate() {
            if i > 0 {
                lines.push('\n');
            }
            lines.push_str(code.expose());
        }
        GeneratedSecret {
            value: SecretString::new(lines),
            mode: Mode::RecoveryCodes,
            entropy_bits: self.entropy_bits,
        }
    }
}

/// Des codes de secours, en groupes séparés par un tiret.
pub fn recovery_codes(
    options: &RecoveryOptions,
    rng: &mut (impl Random + ?Sized),
) -> Result<RecoveryCodeSet> {
    let (groups, group_length) = options.shape();
    if groups * group_length < RecoveryOptions::MIN_CODE {
        return Err(GeneratorError::CodeTooShort);
    }
    let pool = options.alphabet.characters();
    let count = options.clamped_count() as usize;
    let mut codes: Vec<SecretString> = Vec::with_capacity(count);
    // Au plus 32 codes parmi 10⁸ ou plus : un doublon est très rare, et retiré au sort.
    while codes.len() < count {
        let mut characters = buffer((groups * (group_length + 1)) as usize);
        for group in 0..groups {
            if group > 0 {
                characters.push('-');
            }
            draw_into(&mut characters, group_length as usize, &pool, rng)?;
        }
        let code = text(&characters);
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    Ok(RecoveryCodeSet { codes, entropy_bits: options.entropy_bits() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::deterministic;
    use std::collections::BTreeSet;

    #[test]
    fn forme_des_codes() {
        let mut rng = deterministic("secours");
        let set = recovery_codes(&RecoveryOptions::default(), &mut rng).unwrap();
        assert_eq!(set.codes.len(), 10);
        assert_eq!(set.codes.iter().map(|c| c.expose()).collect::<BTreeSet<_>>().len(), 10);
        let pool = CodeAlphabet::Readable.characters();
        assert_eq!(pool.len(), 31);
        for code in &set.codes {
            let groups: Vec<_> = code.expose().split('-').collect();
            assert_eq!(groups.len(), 2);
            assert!(groups.iter().all(|g| g.len() == 5 && g.chars().all(|c| pool.contains(&c))));
        }
        assert!((set.entropy_bits - 10.0 * 31f64.log2()).abs() < 1e-6);
        let secret = set.clone().into_secret();
        assert_eq!(secret.value.expose().lines().count(), 10);
        assert_eq!(secret.entropy_bits, set.entropy_bits);
    }

    #[test]
    fn bornes() {
        let mut rng = deterministic("bornes");
        let digits = |groups, group_length| RecoveryOptions {
            count: 99,
            groups,
            group_length,
            alphabet: CodeAlphabet::Digits,
        };
        assert_eq!(recovery_codes(&digits(1, 6), &mut rng), Err(GeneratorError::CodeTooShort));
        let set = recovery_codes(&digits(2, 4), &mut rng).unwrap();
        assert_eq!(set.codes.len(), 32);
        assert!(set.entropy_bits < 8.0 * 10f64.log2());
        assert!((set.entropy_bits - (1e8 - 31.0f64).log2()).abs() < 1e-9);
        let huge = recovery_codes(&digits(u32::MAX, u32::MAX), &mut rng).unwrap();
        assert_eq!(huge.codes[0].len(), 8 * 9 - 1);
    }
}
