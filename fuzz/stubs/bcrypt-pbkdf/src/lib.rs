//! Un faux `bcrypt_pbkdf` pour le fuzzing des clés SSH protégées par une phrase : une
//! empreinte à la place du calcul. **N'entre jamais dans l'app** (voir `stubs/argon2`).

use sha2::{Digest, Sha256};

/// La borne de `keyforge-identity`.
const MAX_ROUNDS: u32 = 1024;

#[derive(Debug)]
pub struct Error;

/// # Panics
/// Si le nombre de tours demandé par un fichier n'a pas été borné par l'appelant.
pub fn bcrypt_pbkdf(
    passphrase: impl AsRef<[u8]>,
    salt: &[u8],
    rounds: u32,
    output: &mut [u8],
) -> Result<(), Error> {
    assert!(rounds <= MAX_ROUNDS, "dérivation non bornée : {rounds} tours");
    let digest = Sha256::new().chain_update(salt).chain_update(passphrase).finalize();
    for (to, from) in output.iter_mut().zip(digest.iter().cycle()) {
        *to = *from;
    }
    Ok(())
}
