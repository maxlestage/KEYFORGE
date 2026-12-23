use serde::{Deserialize, Serialize};

/// L'entropie, en bits, d'un secret de `length` symboles tirés uniformément et
/// indépendamment parmi `pool_size`.
pub fn entropy_bits(length: u32, pool_size: usize) -> f64 {
    if length == 0 || pool_size <= 1 {
        return 0.0;
    }
    f64::from(length) * (pool_size as f64).log2()
}

/// La difficulté à deviner un secret, d'après son entropie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrengthLevel {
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

impl StrengthLevel {
    /// Tous les niveaux, du plus faible au plus fort.
    pub const ALL: [StrengthLevel; 5] = [
        StrengthLevel::VeryWeak,
        StrengthLevel::Weak,
        StrengthLevel::Fair,
        StrengthLevel::Strong,
        StrengthLevel::Excellent,
    ];

    /// Le niveau de `bits` bits. Une valeur qui n'est pas un nombre vaut « très faible ».
    pub fn from_bits(bits: f64) -> Self {
        if bits.is_nan() || bits < 28.0 {
            StrengthLevel::VeryWeak
        } else if bits < 36.0 {
            StrengthLevel::Weak
        } else if bits < 60.0 {
            StrengthLevel::Fair
        } else if bits < 128.0 {
            StrengthLevel::Strong
        } else {
            StrengthLevel::Excellent
        }
    }

    /// Le libellé affiché.
    pub fn title(self) -> &'static str {
        match self {
            StrengthLevel::VeryWeak => "Très faible",
            StrengthLevel::Weak => "Faible",
            StrengthLevel::Fair => "Correcte",
            StrengthLevel::Strong => "Forte",
            StrengthLevel::Excellent => "Excellente",
        }
    }

    /// La part remplie de la jauge, de 0,15 à 1.
    pub fn progress(self) -> f64 {
        match self {
            StrengthLevel::VeryWeak => 0.15,
            StrengthLevel::Weak => 0.35,
            StrengthLevel::Fair => 0.6,
            StrengthLevel::Strong => 0.82,
            StrengthLevel::Excellent => 1.0,
        }
    }
}

/// Une jauge continue (de 0,04 à 1), qui avance aussi à l'intérieur d'un niveau.
pub fn strength_progress(bits: f64) -> f64 {
    if bits.is_nan() { 0.04 } else { (bits / 128.0).clamp(0.04, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formule() {
        assert!((entropy_bits(10, 10) - 10.0 * 10f64.log2()).abs() < 1e-4);
        assert_eq!(entropy_bits(0, 10), 0.0);
        assert_eq!(entropy_bits(10, 1), 0.0);
        assert_eq!(entropy_bits(10, 0), 0.0);
    }

    #[test]
    fn niveaux() {
        for (bits, level) in [
            (0.0, StrengthLevel::VeryWeak),
            (27.9, StrengthLevel::VeryWeak),
            (28.0, StrengthLevel::Weak),
            (36.0, StrengthLevel::Fair),
            (60.0, StrengthLevel::Strong),
            (127.99, StrengthLevel::Strong),
            (128.0, StrengthLevel::Excellent),
            (f64::INFINITY, StrengthLevel::Excellent),
            (f64::NAN, StrengthLevel::VeryWeak),
        ] {
            assert_eq!(StrengthLevel::from_bits(bits), level, "{bits}");
        }
        assert!(StrengthLevel::Weak < StrengthLevel::Strong);
        assert!(StrengthLevel::ALL.windows(2).all(|w| w[0] < w[1] && w[0].progress() < w[1].progress()));
        assert_eq!(StrengthLevel::VeryWeak.title(), "Très faible");
    }

    #[test]
    fn jauge() {
        assert_eq!(strength_progress(0.0), 0.04);
        assert_eq!(strength_progress(64.0), 0.5);
        assert_eq!(strength_progress(500.0), 1.0);
        assert_eq!(strength_progress(f64::NAN), 0.04);
    }
}
