use crate::draw::{buffer, draw_into, text};
use crate::{GeneratedSecret, Mode, Result, entropy_bits};
use core::ops::RangeInclusive;
use keyforge_crypto::Random;
use serde::{Deserialize, Serialize};

/// Lettres accentuées et grecques, symboles typographiques. Chacun est un seul point de
/// code, déjà en forme NFC, visible : ni espace, ni caractère invisible, ni diacritique
/// combinant, ni écriture de droite à gauche.
const EXTENDED: &str = "àâäáãåçéèêëíìîïñóòôöõøœúùûüýÿßæÀÂÄÁÃÅÇÉÈÊËÍÌÎÏÑÓÒÔÖÕØŒÚÙÛÜÝŸÆ\
                        αβγδεζηθλμξπσφχψωΓΔΘΛΞΠΣΦΨΩ\
                        ¡¿§¶°±÷¤£€¥¢©®™«»†‡•…‰¬";

/// Les réglages du charabia : une suite illisible de lettres, chiffres et symboles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GibberishOptions {
    /// La longueur en caractères, ramenée dans [`GibberishOptions::LENGTH`].
    pub length: u32,
    /// Ajoute aux 94 caractères ASCII visibles des lettres et symboles Unicode.
    pub unicode: bool,
}

impl Default for GibberishOptions {
    fn default() -> Self {
        GibberishOptions { length: 24, unicode: true }
    }
}

impl GibberishOptions {
    /// Les longueurs permises.
    pub const LENGTH: RangeInclusive<u32> = 8..=128;

    /// La longueur réellement utilisée.
    pub fn clamped_length(&self) -> u32 {
        self.length.clamp(*Self::LENGTH.start(), *Self::LENGTH.end())
    }

    /// Tous les caractères possibles.
    pub fn pool(&self) -> Vec<char> {
        let extended = if self.unicode { EXTENDED } else { "" };
        ('!'..='~').chain(extended.chars()).collect()
    }

    /// L'entropie du tirage, en bits.
    pub fn entropy_bits(&self) -> f64 {
        entropy_bits(self.clamped_length(), self.pool().len())
    }
}

/// Du charabia.
pub fn gibberish(options: &GibberishOptions, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    let length = options.clamped_length() as usize;
    let mut characters = buffer(length);
    draw_into(&mut characters, length, &options.pool(), rng)?;
    Ok(GeneratedSecret {
        value: text(&characters),
        mode: Mode::Gibberish,
        entropy_bits: options.entropy_bits(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::deterministic;
    use std::collections::BTreeSet;

    #[test]
    fn longueur_et_reserve() {
        let mut rng = deterministic("charabia");
        let options = GibberishOptions::default();
        let pool = options.pool();
        let value = gibberish(&options, &mut rng).unwrap().value;
        assert_eq!(value.expose().chars().count(), 24);
        assert!(value.expose().chars().all(|c| pool.contains(&c)));

        let ascii = gibberish(&GibberishOptions { length: 500, unicode: false }, &mut rng).unwrap().value;
        assert_eq!(ascii.len(), 128);
        assert!(ascii.expose().chars().all(|c| c.is_ascii_graphic()));
    }

    #[test]
    fn reserve_propre() {
        let pool = GibberishOptions::default().pool();
        assert_eq!(pool.iter().collect::<BTreeSet<_>>().len(), pool.len(), "aucun caractère en double");
        assert!(pool.iter().all(|c| !c.is_whitespace() && !c.is_control()));
        // Ni diacritique combinant, ni sosie que NFC remplacerait (ohm, kelvin, ångström).
        assert!(
            !pool.iter().any(|c| matches!(c, '\u{300}'..='\u{36f}' | '\u{2126}' | '\u{212a}' | '\u{212b}'))
        );
        // La réserve de KeyForge 1, caractère pour caractère.
        let text: String = pool.iter().collect();
        assert_eq!(pool.len(), POOL_LEN);
        assert_eq!(keyforge_crypto::hex(&keyforge_crypto::sha256(text.as_bytes())), POOL_SHA256);
    }

    const POOL_LEN: usize = 205;
    const POOL_SHA256: &str = "fa06973e75e7bc3be41aa937e2ca300d49a772bae1cca998d5d8e71234be5445";

    #[test]
    fn entropie_et_determinisme() {
        let options = GibberishOptions::default();
        let expected = 24.0 * (options.pool().len() as f64).log2();
        assert!((options.entropy_bits() - expected).abs() < 1e-9);
        assert!(options.entropy_bits() > 180.0);
        let run = || gibberish(&options, &mut deterministic("charabia")).unwrap();
        assert_eq!(run(), run());
    }
}
