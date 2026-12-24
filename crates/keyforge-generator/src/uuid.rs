use crate::{GeneratedSecret, GeneratorError, Mode, Result};
use core::ops::RangeInclusive;
use keyforge_crypto::{Random, random_bytes};
use keyforge_domain::{Millis, SecretString};
use serde::{Deserialize, Serialize};
use uuid::Builder;
use uuid::fmt::Hyphenated;
use zeroize::Zeroizing;

/// La version d'un UUID (RFC 9562).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UuidVersion {
    /// Entièrement aléatoire : 122 bits.
    #[default]
    V4,
    /// La date (lisible par tous), puis 74 bits aléatoires. Se trie par date de création.
    V7,
}

/// Les réglages d'une série d'UUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UuidOptions {
    /// La version.
    pub version: UuidVersion,
    /// Le nombre d'UUID, ramené dans [`UuidOptions::COUNT`].
    pub count: u32,
    /// En majuscules.
    pub uppercase: bool,
    /// Avec ses quatre tirets.
    pub hyphens: bool,
}

impl Default for UuidOptions {
    fn default() -> Self {
        UuidOptions { version: UuidVersion::default(), count: 1, uppercase: false, hyphens: true }
    }
}

impl UuidOptions {
    /// Les nombres d'UUID permis.
    pub const COUNT: RangeInclusive<u32> = 1..=32;

    /// Le nombre d'UUID réellement produit.
    pub fn clamped_count(&self) -> u32 {
        self.count.clamp(*Self::COUNT.start(), *Self::COUNT.end())
    }

    /// L'entropie d'**un** UUID, en bits : la version, la variante et la date n'y comptent pas.
    pub fn entropy_bits(&self) -> f64 {
        match self.version {
            UuidVersion::V4 => 122.0,
            UuidVersion::V7 => 74.0,
        }
    }
}

/// Des UUID, un par ligne. `now` ne sert qu'à la version 7.
pub fn uuid(options: &UuidOptions, now: Millis, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    if options.version == UuidVersion::V7 && now.0 >> 48 != 0 {
        return Err(GeneratorError::InvalidTimestamp);
    }
    let count = options.clamped_count() as usize;
    let mut lines = String::with_capacity(count * (Hyphenated::LENGTH + 1));
    let mut out = Zeroizing::new(uuid::Uuid::encode_buffer());
    for i in 0..count {
        let uuid = match options.version {
            UuidVersion::V4 => Builder::from_random_bytes(random_bytes(rng)).into_uuid(),
            UuidVersion::V7 => Builder::from_unix_timestamp_millis(now.0, &random_bytes(rng)).into_uuid(),
        };
        if i > 0 {
            lines.push('\n');
        }
        lines.push_str(match (options.hyphens, options.uppercase) {
            (true, false) => uuid.hyphenated().encode_lower(&mut *out),
            (true, true) => uuid.hyphenated().encode_upper(&mut *out),
            (false, false) => uuid.simple().encode_lower(&mut *out),
            (false, true) => uuid.simple().encode_upper(&mut *out),
        });
    }
    Ok(GeneratedSecret {
        value: SecretString::new(lines),
        mode: Mode::Uuid,
        entropy_bits: options.entropy_bits(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::{NOW, deterministic};

    fn run(version: UuidVersion, now: Millis) -> Result<uuid::Uuid> {
        super::uuid(&UuidOptions { version, ..Default::default() }, now, &mut deterministic("uuid"))
            .map(|s| uuid::Uuid::parse_str(s.value.expose()).unwrap())
    }

    #[test]
    fn versions_et_variante() {
        let v4 = run(UuidVersion::V4, NOW).unwrap();
        assert_eq!((v4.get_version_num(), v4.get_variant()), (4, uuid::Variant::RFC4122));
        let v7 = run(UuidVersion::V7, NOW).unwrap();
        assert_eq!((v7.get_version_num(), v7.get_variant()), (7, uuid::Variant::RFC4122));
        assert_eq!(v7.as_u128() >> 80, u128::from(NOW.0));
    }

    #[test]
    fn date_du_vecteur_rfc_9562() {
        // Annexe A.6 : 0x017F22E279B0 est le 22 février 2022, 19:22:22 UTC.
        let v7 = run(UuidVersion::V7, Millis(0x017F_22E2_79B0)).unwrap();
        assert!(v7.to_string().starts_with("017f22e2-79b0-7"));
    }

    #[test]
    fn date_hors_bornes() {
        assert!(run(UuidVersion::V7, Millis((1 << 48) - 1)).is_ok());
        assert_eq!(run(UuidVersion::V7, Millis(1 << 48)), Err(GeneratorError::InvalidTimestamp));
        assert!(run(UuidVersion::V4, Millis(u64::MAX)).is_ok());
    }

    #[test]
    fn chaque_bit_aleatoire_varie() {
        // Tous les bits libres prennent les deux valeurs, et eux seulement.
        for (options, fixed) in [(UuidVersion::V4, 6), (UuidVersion::V7, 54)] {
            let mut rng = deterministic("bits");
            let (mut ones, mut zeros) = (0u128, 0u128);
            for _ in 0..200 {
                let secret =
                    super::uuid(&UuidOptions { version: options, ..Default::default() }, NOW, &mut rng)
                        .unwrap();
                let bits = uuid::Uuid::parse_str(secret.value.expose()).unwrap().as_u128();
                ones |= bits;
                zeros |= !bits;
            }
            assert_eq!((ones & zeros).count_zeros(), fixed);
        }
    }
    #[test]
    fn serie_et_ecriture() {
        let make = |count, uppercase, hyphens| {
            let options = UuidOptions { count, uppercase, hyphens, ..Default::default() };
            let secret = super::uuid(&options, NOW, &mut deterministic("série")).unwrap();
            // La robustesse reste celle d'un seul, quel que soit leur nombre.
            assert_eq!(secret.entropy_bits, 122.0);
            secret.value.expose().lines().map(str::to_owned).collect::<Vec<_>>()
        };
        for (asked, got) in [(0, 1), (1, 1), (5, 5), (32, 32), (99, 32)] {
            let lines = make(asked, false, true);
            assert_eq!(lines.len(), got);
            assert_eq!(lines.iter().collect::<std::collections::BTreeSet<_>>().len(), got);
        }
        let usual = make(3, false, true);
        assert!(usual.iter().all(|l| l.len() == 36 && *l == l.to_lowercase() && l.matches('-').count() == 4));
        // Le même tirage, écrit autrement.
        for (uppercase, hyphens) in [(true, true), (false, false), (true, false)] {
            let same: Vec<_> = usual
                .iter()
                .map(|l| if hyphens { l.clone() } else { l.replace('-', "") })
                .map(|l| if uppercase { l.to_uppercase() } else { l })
                .collect();
            assert_eq!(make(3, uppercase, hyphens), same);
        }
    }

    #[test]
    fn reglages_d_avant_la_serie() {
        let options: UuidOptions = serde_json::from_str(r#"{"version":"v7"}"#).unwrap();
        assert_eq!(options, UuidOptions { version: UuidVersion::V7, ..Default::default() });
    }
}
