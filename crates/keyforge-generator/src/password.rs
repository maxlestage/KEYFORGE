use crate::charset::pool;
use crate::draw::{buffer, draw_into, pick, shuffle, text};
use crate::{CharacterClass, GeneratedSecret, Mode, Result, entropy_bits};
use core::ops::RangeInclusive;
use keyforge_crypto::Random;
use serde::{Deserialize, Serialize};

/// Les réglages d'un mot de passe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PasswordOptions {
    /// La longueur, ramenée dans [`PasswordOptions::LENGTH`].
    pub length: u32,
    /// Au moins une majuscule.
    pub uppercase: bool,
    /// Au moins une minuscule.
    pub lowercase: bool,
    /// Au moins un chiffre.
    pub digits: bool,
    /// Au moins un symbole.
    pub symbols: bool,
    /// Écarte les caractères faciles à confondre ([`CharacterClass::AMBIGUOUS`]).
    pub exclude_ambiguous: bool,
}

impl Default for PasswordOptions {
    fn default() -> Self {
        PasswordOptions {
            length: 20,
            uppercase: true,
            lowercase: true,
            digits: true,
            symbols: true,
            exclude_ambiguous: false,
        }
    }
}

impl PasswordOptions {
    /// Les longueurs permises.
    pub const LENGTH: RangeInclusive<u32> = 4..=128;

    /// La longueur réellement utilisée.
    pub fn clamped_length(&self) -> u32 {
        self.length.clamp(*Self::LENGTH.start(), *Self::LENGTH.end())
    }

    /// Les familles utilisées. Il en faut au moins une : les minuscules par défaut.
    pub fn enabled_classes(&self) -> Vec<CharacterClass> {
        let classes: Vec<_> = [
            (self.uppercase, CharacterClass::Uppercase),
            (self.lowercase, CharacterClass::Lowercase),
            (self.digits, CharacterClass::Digits),
            (self.symbols, CharacterClass::Symbols),
        ]
        .into_iter()
        .filter_map(|(enabled, class)| enabled.then_some(class))
        .collect();
        if classes.is_empty() { vec![CharacterClass::Lowercase] } else { classes }
    }

    /// Tous les caractères possibles.
    pub fn pool(&self) -> Vec<char> {
        pool(&self.enabled_classes(), self.exclude_ambiguous)
    }

    /// L'entropie exacte du tirage, en bits.
    ///
    /// KeyForge 1 annonçait `longueur × log2(réserve)`, l'entropie d'un tirage libre. Or
    /// garantir chaque famille exclut des mots de passe : cette valeur est trop haute
    /// (25,7 bits au lieu de 21,9 pour 4 caractères et 4 familles). Le calcul fait ici
    /// est celui de la vraie loi de [`password`] :
    ///
    /// avec `L` la longueur, `k` familles disjointes de tailles `fᵢ`, une réserve de
    /// taille `N = Σ fᵢ` et un mot de passe `m` contenant `nᵢ ≥ 1` caractères de la
    /// famille `i`,
    ///
    /// ```text
    /// P(m) = (L−k)!/L! × Π(nᵢ/fᵢ) × N^−(L−k)
    /// H    = Σⱼ₌₀ᵏ⁻¹ log2(L−j) + Σ log2(fᵢ) + (L−k)·log2(N) − Σ E[log2(nᵢ)]
    /// nᵢ   = 1 + Binomiale(L−k, fᵢ/N)
    /// ```
    ///
    /// Pour une seule famille, la formule redonne `L × log2(f)`.
    pub fn entropy_bits(&self) -> f64 {
        let families: Vec<usize> =
            self.enabled_classes().iter().map(|c| c.pool(self.exclude_ambiguous).len()).collect();
        guaranteed_entropy(self.clamped_length(), &families)
    }
}

fn guaranteed_entropy(length: u32, families: &[usize]) -> f64 {
    let total: usize = families.iter().sum();
    let guaranteed = u32::try_from(families.len()).unwrap_or(u32::MAX);
    if guaranteed <= 1 || length < guaranteed {
        return entropy_bits(length, total);
    }
    let free = length - guaranteed;
    let positions: f64 = (0..guaranteed).map(|j| f64::from(length - j).log2()).sum();
    let families: f64 = families
        .iter()
        .map(|&size| (size as f64).log2() - expected_log2_count(free, size as f64 / total as f64))
        .sum();
    positions + families + entropy_bits(free, total)
}

/// `E[log2(1 + X)]` pour `X` binomiale (`trials`, `p`), avec `0 < p < 1`.
fn expected_log2_count(trials: u32, p: f64) -> f64 {
    let odds = p / (1.0 - p);
    let mut probability = (1.0 - p).powf(f64::from(trials));
    let mut sum = 0.0;
    for x in 0..=trials {
        let next = f64::from(x) + 1.0;
        sum += probability * next.log2();
        probability *= f64::from(trials - x) / next * odds;
    }
    sum
}

/// Un mot de passe contenant au moins un caractère de chaque famille demandée.
pub fn password(options: &PasswordOptions, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    let length = options.clamped_length() as usize;
    let mut characters = buffer(length);
    // Un caractère de chaque famille (quatre au plus, la longueur minimale)…
    for class in options.enabled_classes() {
        characters.push(*pick(rng, &class.pool(options.exclude_ambiguous))?);
    }
    // … le reste dans toute la réserve, puis un mélange : sans lui, les caractères
    // garantis seraient toujours au début.
    let rest = length.saturating_sub(characters.len());
    draw_into(&mut characters, rest, &options.pool(), rng)?;
    shuffle(rng, &mut characters);
    Ok(GeneratedSecret {
        value: text(&characters),
        mode: Mode::Password,
        entropy_bits: options.entropy_bits(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StrengthLevel;
    use crate::draw::tests::chi_squared;
    use keyforge_crypto::system_random;
    use keyforge_testkit::deterministic;
    use std::collections::BTreeMap;

    fn forge(options: &PasswordOptions) -> String {
        password(options, &mut system_random()).unwrap().value.expose().to_owned()
    }

    const NONE: PasswordOptions = PasswordOptions {
        length: 30,
        uppercase: false,
        lowercase: false,
        digits: false,
        symbols: false,
        exclude_ambiguous: false,
    };

    #[test]
    fn longueur_demandee_puis_bornee() {
        for (asked, got) in [(4, 4), (12, 12), (20, 20), (64, 64), (128, 128), (1, 4), (0, 4), (500, 128)] {
            assert_eq!(forge(&PasswordOptions { length: asked, ..Default::default() }).len(), got);
        }
    }

    #[test]
    fn chaque_famille_est_presente() {
        let options = PasswordOptions { length: 4, ..Default::default() };
        for _ in 0..300 {
            let value = forge(&options);
            for class in CharacterClass::ALL {
                assert!(value.contains(|c| class.characters().contains(c)), "{class:?}");
            }
        }
    }

    #[test]
    fn seulement_les_familles_choisies() {
        assert!(
            forge(&PasswordOptions { digits: true, length: 64, ..NONE }).chars().all(|c| c.is_ascii_digit())
        );
        // Aucune famille : les minuscules.
        assert!(forge(&NONE).chars().all(|c| c.is_ascii_lowercase()));
    }

    #[test]
    fn sans_caracteres_ambigus() {
        let options = PasswordOptions { length: 128, exclude_ambiguous: true, ..Default::default() };
        for _ in 0..50 {
            assert!(!forge(&options).contains(|c| CharacterClass::AMBIGUOUS.contains(c)));
        }
    }

    #[test]
    fn entropie_d_une_seule_famille() {
        let options = PasswordOptions { digits: true, length: 12, ..NONE };
        assert!((options.entropy_bits() - 12.0 * 10f64.log2()).abs() < 1e-9);
    }

    #[test]
    fn entropie_sous_celle_du_tirage_libre() {
        for length in 4..=128 {
            for exclude_ambiguous in [false, true] {
                let options = PasswordOptions { length, exclude_ambiguous, ..Default::default() };
                let free = entropy_bits(length, options.pool().len());
                let bits = options.entropy_bits();
                assert!(bits < free && bits > free - 4.0, "{length} : {bits} / {free}");
            }
        }
        // Quatre caractères : 4! ordres, un caractère par famille.
        let four = PasswordOptions { length: 4, ..Default::default() }.entropy_bits();
        assert!((four - f64::from(24 * 26 * 26 * 10 * 24).log2()).abs() < 1e-9);
        // Le réglage par défaut reste « Excellente ».
        let bits = PasswordOptions::default().entropy_bits();
        assert_eq!(StrengthLevel::from_bits(bits), StrengthLevel::Excellent);
    }

    /// La formule face à la loi réelle, énumérée : tous les tirages et tous les ordres.
    #[test]
    fn entropie_exacte_par_enumeration() {
        fn permutations(items: &mut Vec<u8>, from: usize, out: &mut BTreeMap<Vec<u8>, u64>) {
            if from == items.len() {
                *out.entry(items.clone()).or_default() += 1;
                return;
            }
            for i in from..items.len() {
                items.swap(from, i);
                permutations(items, from + 1, out);
                items.swap(from, i);
            }
        }
        // Tailles des familles, longueur.
        for (sizes, length) in
            [(vec![2usize, 3], 4u32), (vec![2, 1, 2], 5), (vec![1, 1], 6), (vec![3, 2, 1], 3)]
        {
            let mut families = Vec::new();
            let mut next = 0u8;
            for &size in &sizes {
                families.push((next..next + size as u8).collect::<Vec<_>>());
                next += size as u8;
            }
            let all: Vec<u8> = (0..next).collect();
            let mut draws = vec![Vec::new()];
            for position in 0..length as usize {
                let choices = families.get(position).unwrap_or(&all);
                draws = draws
                    .into_iter()
                    .flat_map(|d| choices.iter().map(move |&c| [d.clone(), vec![c]].concat()))
                    .collect();
            }
            let mut counts = BTreeMap::new();
            for mut draw in draws {
                permutations(&mut draw, 0, &mut counts);
            }
            let total = counts.values().sum::<u64>() as f64;
            let exact: f64 = counts.values().map(|&c| c as f64 / total).map(|p| -p * p.log2()).sum();
            let computed = guaranteed_entropy(length, &sizes);
            assert!((exact - computed).abs() < 1e-9, "{sizes:?} {length} : {exact} / {computed}");
        }
    }

    #[test]
    fn premier_caractere_sans_biais_grossier() {
        // Le mélange doit rendre le premier caractère indépendant de l'ordre des familles :
        // proportion attendue des majuscules : (1 + 4 × 26/86) / 8 pour 8 caractères.
        let mut rng = deterministic("premier");
        let options = PasswordOptions { length: 8, ..Default::default() };
        let mut counts = [0u32; 4];
        let draws = 20_000;
        for _ in 0..draws {
            let value = password(&options, &mut rng).unwrap().value;
            let class = CharacterClass::of(value.expose().chars().next().unwrap()).unwrap();
            counts[class as usize] += 1;
        }
        let chi2: f64 = CharacterClass::ALL
            .iter()
            .map(|class| {
                let share = (1.0 + 4.0 * class.characters().len() as f64 / 86.0) / 8.0;
                let expected = share * f64::from(draws);
                (f64::from(counts[*class as usize]) - expected).powi(2) / expected
            })
            .sum();
        // 3 degrés de liberté, seuil à 0,1 %.
        assert!(chi2 < 16.3, "{chi2}");
    }

    #[test]
    fn minuscules_sans_biais_grossier() {
        let mut rng = deterministic("minuscules");
        let options = PasswordOptions { length: 128, ..NONE };
        let mut counts = [0u32; 26];
        for _ in 0..500 {
            for byte in password(&options, &mut rng).unwrap().value.expose().bytes() {
                counts[usize::from(byte - b'a')] += 1;
            }
        }
        // 25 degrés de liberté, seuil à 0,1 %.
        assert!(chi_squared(&counts) < 52.6, "{}", chi_squared(&counts));
    }
}
