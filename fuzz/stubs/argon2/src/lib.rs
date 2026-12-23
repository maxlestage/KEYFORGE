//! Un faux Argon2 pour le fuzzing : la même interface (ce que Brocolis en appelle), une simple
//! empreinte à la place du calcul. **N'entre jamais dans l'app** : `fuzz/Cargo.toml` seul le
//! substitue au vrai.

use sha2::{Digest, Sha256};

/// Les bornes de `keyforge-recovery` et de `keyforge-core` : au-delà, le vrai calcul ferait tuer
/// l'app par le système.
const MAX_MEMORY_KIB: u32 = 256 * 1024;
const MAX_PASSES: u32 = 8;

#[derive(Clone, Copy)]
pub enum Algorithm {
    Argon2id,
}

#[derive(Clone, Copy)]
pub enum Version {
    V0x13,
}

#[derive(Debug)]
pub struct Error;

pub struct Params(u32, u32, u32);

impl Params {
    pub fn new(memory: u32, passes: u32, lanes: u32, _output: Option<usize>) -> Result<Self, Error> {
        Ok(Params(memory, passes, lanes))
    }
}

pub struct Argon2(Params);

impl Argon2 {
    pub fn new(_: Algorithm, _: Version, params: Params) -> Self {
        Argon2(params)
    }

    /// # Panics
    /// Si le coût demandé par une entrée hostile n'a pas été borné par l'appelant : c'est un
    /// défaut que le fuzzing doit signaler.
    pub fn hash_password_into(&self, password: &[u8], salt: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let Params(memory, passes, lanes) = self.0;
        assert!(memory <= MAX_MEMORY_KIB && passes <= MAX_PASSES, "dérivation non bornée : {memory} Kio");
        let mut hasher = Sha256::new();
        for number in [memory, passes, lanes] {
            hasher.update(number.to_be_bytes());
        }
        hasher.update(salt);
        hasher.update(password);
        let digest = hasher.finalize();
        for (to, from) in out.iter_mut().zip(digest.iter().cycle()) {
            *to = *from;
        }
        Ok(())
    }
}
