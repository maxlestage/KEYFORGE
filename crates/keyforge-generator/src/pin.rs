use crate::draw::{buffer, draw_into, text};
use crate::{CharacterClass, GeneratedSecret, Mode, Result, entropy_bits};
use core::ops::RangeInclusive;
use keyforge_crypto::Random;
use serde::{Deserialize, Serialize};

/// Les réglages d'un code PIN.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinOptions {
    /// Le nombre de chiffres, ramené dans [`PinOptions::LENGTH`].
    pub length: u32,
}

impl Default for PinOptions {
    fn default() -> Self {
        PinOptions { length: 6 }
    }
}

impl PinOptions {
    /// Les longueurs permises.
    pub const LENGTH: RangeInclusive<u32> = 4..=12;

    /// La longueur réellement utilisée.
    pub fn clamped_length(&self) -> u32 {
        self.length.clamp(*Self::LENGTH.start(), *Self::LENGTH.end())
    }

    /// L'entropie du tirage, en bits.
    pub fn entropy_bits(&self) -> f64 {
        entropy_bits(self.clamped_length(), 10)
    }
}

/// Un code PIN : des chiffres uniformes, zéros de tête compris.
pub fn pin(options: &PinOptions, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    let length = options.clamped_length() as usize;
    let mut digits = buffer(length);
    draw_into(&mut digits, length, &CharacterClass::Digits.pool(false), rng)?;
    Ok(GeneratedSecret { value: text(&digits), mode: Mode::Pin, entropy_bits: options.entropy_bits() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::chi_squared;
    use keyforge_testkit::deterministic;

    #[test]
    fn chiffres_seulement() {
        let mut rng = deterministic("pin");
        for (asked, got) in (4..=12).map(|n| (n, n as usize)).chain([(0, 4), (99, 12)]) {
            let pin = pin(&PinOptions { length: asked }, &mut rng).unwrap();
            assert_eq!(pin.value.len(), got);
            assert!(pin.value.expose().bytes().all(|b| b.is_ascii_digit()));
        }
        assert!((PinOptions::default().entropy_bits() - 6.0 * 10f64.log2()).abs() < 1e-9);
    }

    #[test]
    fn chiffres_sans_biais_grossier() {
        let mut rng = deterministic("pin chi2");
        // Premier et dernier chiffres séparément : 9 degrés de liberté, seuil à 0,1 %.
        let mut first = [0u32; 10];
        let mut last = [0u32; 10];
        for _ in 0..20_000 {
            let pin = pin(&PinOptions { length: 4 }, &mut rng).unwrap();
            let bytes = pin.value.expose().as_bytes();
            first[usize::from(bytes[0] - b'0')] += 1;
            last[usize::from(bytes[3] - b'0')] += 1;
        }
        assert!(chi_squared(&first) < 27.9 && chi_squared(&last) < 27.9);
    }
}
