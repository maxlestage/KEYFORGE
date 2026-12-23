use crate::{GeneratorError, Result};
use keyforge_crypto::{Random, uniform};
use keyforge_domain::SecretString;
use zeroize::Zeroizing;

/// Un élément tiré uniformément. Une réserve vide est une erreur : la passer sous silence
/// raccourcirait le secret.
pub(crate) fn pick<'a, T>(rng: &mut (impl Random + ?Sized), items: &'a [T]) -> Result<&'a T> {
    let bound = u32::try_from(items.len()).map_err(|_| GeneratorError::EmptyPool)?;
    items.get(uniform(rng, bound) as usize).ok_or(GeneratorError::EmptyPool)
}

/// Ajoute `count` caractères tirés uniformément de `pool`.
pub(crate) fn draw_into(
    out: &mut Zeroizing<Vec<char>>,
    count: usize,
    pool: &[char],
    rng: &mut (impl Random + ?Sized),
) -> Result<()> {
    for _ in 0..count {
        out.push(*pick(rng, pool)?);
    }
    Ok(())
}

/// Mélange de Fisher-Yates : chaque ordre est équiprobable.
pub(crate) fn shuffle<T>(rng: &mut (impl Random + ?Sized), items: &mut [T]) {
    for i in (1..items.len()).rev() {
        let bound = u32::try_from(i).unwrap_or(u32::MAX).saturating_add(1);
        // `uniform` rend au plus `i` : les deux rangs existent.
        items.swap(i, uniform(rng, bound) as usize);
    }
}

/// Une réserve de caractères secrets, effacée à la destruction, qui n'est jamais agrandie
/// (un agrandissement laisserait une copie non effacée).
pub(crate) fn buffer(capacity: usize) -> Zeroizing<Vec<char>> {
    Zeroizing::new(Vec::with_capacity(capacity))
}

/// Le texte de ces caractères, écrit d'un coup dans une zone à la bonne taille.
pub(crate) fn text(characters: &[char]) -> SecretString {
    let mut out = String::with_capacity(characters.iter().map(|c| c.len_utf8()).sum());
    out.extend(characters);
    SecretString::new(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use keyforge_testkit::deterministic;

    /// Le chi² d'un comptage face à une loi uniforme. Un résultat sous le seuil à 0,1 %
    /// écarte un biais grossier ; il ne prouve pas la qualité du hasard.
    pub(crate) fn chi_squared(counts: &[u32]) -> f64 {
        let expected = counts.iter().map(|&c| f64::from(c)).sum::<f64>() / counts.len() as f64;
        counts.iter().map(|&c| (f64::from(c) - expected).powi(2) / expected).sum()
    }

    #[test]
    fn reserve_vide() {
        let mut rng = deterministic("vide");
        assert_eq!(pick::<u8>(&mut rng, &[]), Err(GeneratorError::EmptyPool));
        assert_eq!(pick(&mut rng, &[7]), Ok(&7));
    }

    #[test]
    fn melange_garde_les_elements() {
        let mut rng = deterministic("mélange");
        for n in 0..40u32 {
            let mut items: Vec<u32> = (0..n).collect();
            shuffle(&mut rng, &mut items);
            items.sort_unstable();
            assert!(items.into_iter().eq(0..n));
        }
    }

    #[test]
    fn melange_sans_biais_grossier() {
        // Les 24 ordres de 4 éléments : 23 degrés de liberté, seuil à 0,1 % : 49,7.
        let mut rng = deterministic("ordres");
        let mut counts = std::collections::BTreeMap::new();
        for _ in 0..48_000 {
            let mut items = [0u8, 1, 2, 3];
            shuffle(&mut rng, &mut items);
            *counts.entry(items).or_insert(0u32) += 1;
        }
        let counts: Vec<u32> = counts.into_values().collect();
        assert_eq!(counts.len(), 24);
        assert!(chi_squared(&counts) < 49.7, "{}", chi_squared(&counts));
    }
}
