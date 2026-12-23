use crate::{GeneratedSecret, GeneratorError, Mode, Result};
use keyforge_crypto::{Random, random_bytes};
use keyforge_domain::{Millis, SecretString};
use serde::{Deserialize, Serialize};
use uuid::Builder;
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

/// Les réglages d'un UUID.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UuidOptions {
    /// La version.
    pub version: UuidVersion,
}

impl UuidOptions {
    /// L'entropie du tirage, en bits : la version, la variante et la date n'y comptent pas.
    pub fn entropy_bits(&self) -> f64 {
        match self.version {
            UuidVersion::V4 => 122.0,
            UuidVersion::V7 => 74.0,
        }
    }
}

/// Un UUID, en minuscules avec tirets. `now` ne sert qu'à la version 7.
pub fn uuid(options: &UuidOptions, now: Millis, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    let uuid = match options.version {
        UuidVersion::V4 => Builder::from_random_bytes(random_bytes(rng)).into_uuid(),
        UuidVersion::V7 => {
            if now.0 >> 48 != 0 {
                return Err(GeneratorError::InvalidTimestamp);
            }
            Builder::from_unix_timestamp_millis(now.0, &random_bytes(rng)).into_uuid()
        }
    };
    let mut out = Zeroizing::new(uuid::Uuid::encode_buffer());
    let value = SecretString::from(&*uuid.hyphenated().encode_lower(&mut *out));
    Ok(GeneratedSecret { value, mode: Mode::Uuid, entropy_bits: options.entropy_bits() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::{NOW, deterministic};

    fn run(version: UuidVersion, now: Millis) -> Result<uuid::Uuid> {
        super::uuid(&UuidOptions { version }, now, &mut deterministic("uuid"))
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
                let secret = super::uuid(&UuidOptions { version: options }, NOW, &mut rng).unwrap();
                let bits = uuid::Uuid::parse_str(secret.value.expose()).unwrap().as_u128();
                ones |= bits;
                zeros |= !bits;
            }
            assert_eq!((ones & zeros).count_zeros(), fixed);
        }
    }
}
