use brocolis_proto::hasard;

/// Une source de hasard cryptographique. En production, seulement [`system_random`].
pub use brocolis_proto::hasard::CryptoRng as Random;

/// Le générateur cryptographique du système, comme Brocolis.
pub fn system_random() -> impl Random {
    hasard::system()
}

/// Des octets aléatoires.
pub fn random_bytes<const N: usize>(rng: &mut (impl Random + ?Sized)) -> [u8; N] {
    hasard::bytes(rng)
}

/// Un entier uniforme dans `0..bound`, sans biais de modulo (rejet). 0 si `bound` vaut 0.
pub fn uniform(rng: &mut (impl Random + ?Sized), bound: u32) -> u32 {
    if bound <= 1 {
        return 0;
    }
    // Les valeurs au-delà du plus grand multiple de `bound` sont rejetées.
    let zone = u32::MAX - (u32::MAX % bound + 1) % bound;
    loop {
        let value = u32::from_le_bytes(random_bytes(rng));
        if value <= zone {
            return value % bound;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniforme_dans_les_bornes() {
        let mut rng = hasard::Deterministic::new(b"uniform");
        assert_eq!(uniform(&mut rng, 0), 0);
        assert_eq!(uniform(&mut rng, 1), 0);
        for bound in [2, 3, 7, 10, 205, 1 << 31, u32::MAX] {
            for _ in 0..200 {
                assert!(uniform(&mut rng, bound) < bound);
            }
        }
    }

    #[test]
    fn uniforme_sans_biais_grossier() {
        // Chi² à 9 degrés de liberté : 27,9 est le seuil à 0,1 %.
        let mut rng = hasard::Deterministic::new(b"chi2");
        let mut counts = [0u32; 10];
        for _ in 0..100_000 {
            counts[uniform(&mut rng, 10) as usize] += 1;
        }
        let chi2: f64 = counts.iter().map(|&c| (f64::from(c) - 10_000.0).powi(2) / 10_000.0).sum();
        assert!(chi2 < 27.9, "{chi2}");
    }
}
