//! Du secret et d'un compteur au code affiché.

use crate::{AuthError, CodeFormat, Result};
use hmac::{Hmac, KeyInit, Mac};
use keyforge_domain::SecretString;
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use zeroize::Zeroizing;

/// L'alphabet des codes Steam : ni voyelles ni caractères qui se confondent.
const STEAM_ALPHABET: &[u8; 26] = b"23456789BCDFGHJKMNPQRTVWXY";
/// La longueur d'un code Steam.
pub(crate) const STEAM_LENGTH: u8 = 5;

/// L'algorithme de hachage du HMAC. Presque tous les sites utilisent SHA-1, encore sûr
/// dans cet usage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Algorithm {
    /// HMAC-SHA-1, le défaut.
    #[default]
    Sha1,
    /// HMAC-SHA-256.
    Sha256,
    /// HMAC-SHA-512.
    Sha512,
}

impl Algorithm {
    /// Le nom écrit dans les liens (`SHA1`).
    pub fn name(self) -> &'static str {
        match self {
            Algorithm::Sha1 => "SHA1",
            Algorithm::Sha256 => "SHA256",
            Algorithm::Sha512 => "SHA512",
        }
    }

    /// Relit un nom, sans tenir compte de la casse ni des tirets (`sha-256`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.replace('-', "").to_ascii_uppercase().as_str() {
            "SHA1" => Some(Algorithm::Sha1),
            "SHA256" => Some(Algorithm::Sha256),
            "SHA512" => Some(Algorithm::Sha512),
            _ => None,
        }
    }
}

fn mac<M: Mac + KeyInit>(secret: &[u8], message: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let mut mac = <M as KeyInit>::new_from_slice(secret).map_err(|_| AuthError::InvalidSecret)?;
    mac.update(message);
    Ok(Zeroizing::new(mac.finalize().into_bytes().to_vec()))
}

/// Le code du compteur `counter` (RFC 4226, section 5.3).
pub(crate) fn compute(
    secret: &[u8],
    algorithm: Algorithm,
    format: CodeFormat,
    counter: u64,
) -> Result<SecretString> {
    let message = counter.to_be_bytes();
    let mac = match algorithm {
        Algorithm::Sha1 => mac::<Hmac<Sha1>>(secret, &message)?,
        Algorithm::Sha256 => mac::<Hmac<Sha256>>(secret, &message)?,
        Algorithm::Sha512 => mac::<Hmac<Sha512>>(secret, &message)?,
    };
    // Troncature dynamique : 31 bits, à partir d'un décalage tiré du dernier octet. Un
    // HMAC fait au moins 20 octets et le décalage au plus 15 : l'erreur ne se produit pas.
    let offset = usize::from(mac.last().copied().unwrap_or(0) & 0x0f);
    let word = mac.get(offset..).and_then(|rest| rest.first_chunk::<4>()).ok_or(AuthError::InvalidSecret)?;
    let mut value = u32::from_be_bytes(*word) & 0x7fff_ffff;

    let length = usize::from(format.length());
    let mut code = Zeroizing::new(Vec::with_capacity(length));
    match format {
        CodeFormat::Decimal { .. } => {
            for _ in 0..length {
                code.push(b'0' + (value % 10) as u8);
                value /= 10;
            }
            // Les chiffres sortent du plus faible au plus fort.
            code.reverse();
        }
        CodeFormat::Steam => {
            for _ in 0..length {
                code.push(STEAM_ALPHABET.get((value % 26) as usize).copied().unwrap_or(b'2'));
                value /= 26;
            }
        }
    }
    Ok(SecretString::new(code.iter().copied().map(char::from).collect()))
}

/// Un code en deux groupes, pour la lecture (« 123 456 »). Un code trop court pour y gagner
/// (Steam) est rendu tel quel.
pub fn grouped(code: &SecretString) -> SecretString {
    let count = code.expose().chars().count();
    if count < 6 {
        return code.clone();
    }
    let mut out = String::with_capacity(code.len() + 1);
    for (index, character) in code.expose().chars().enumerate() {
        if index == count / 2 {
            out.push(' ');
        }
        out.push(character);
    }
    SecretString::new(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_d_algorithme() {
        for algorithm in [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512] {
            assert_eq!(Algorithm::from_name(algorithm.name()), Some(algorithm));
        }
        assert_eq!(Algorithm::from_name("sha-512"), Some(Algorithm::Sha512));
        assert_eq!(Algorithm::from_name("MD5"), None);
    }

    #[test]
    fn groupes() {
        for (code, expected) in
            [("287082", "287 082"), ("1234567", "123 4567"), ("94287082", "9428 7082"), ("FR8RV", "FR8RV")]
        {
            assert_eq!(grouped(&code.into()).expose(), expected);
        }
    }
}
