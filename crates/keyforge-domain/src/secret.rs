use core::fmt;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

/// Un texte secret : effacé à la destruction, masqué par `Debug`, comparé en temps
/// constant (à longueur égale). Sa sérialisation contient la valeur : elle n'est faite
/// que pour être aussitôt chiffrée.
#[derive(Clone, Default)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    /// Prend possession d'un texte (pas de copie).
    pub fn new(text: String) -> Self {
        SecretString(Zeroizing::new(text))
    }

    /// La valeur, à n'emprunter que le temps d'un usage.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Vrai si le texte est vide.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Le nombre d'octets.
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl From<&str> for SecretString {
    fn from(text: &str) -> Self {
        SecretString::new(text.to_owned())
    }
}

impl From<String> for SecretString {
    fn from(text: String) -> Self {
        SecretString::new(text)
    }
}

impl PartialEq for SecretString {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_bytes().ct_eq(other.0.as_bytes()).into()
    }
}

impl Eq for SecretString {}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}

impl Serialize for SecretString {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SecretString {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(SecretString::new)
    }
}

/// Des octets secrets, avec les mêmes garanties que [`SecretString`]. Sérialisés en
/// hexadécimal (JSON).
#[derive(Clone, Default)]
pub struct SecretBytes(Zeroizing<Vec<u8>>);

impl SecretBytes {
    /// Prend possession des octets (pas de copie).
    pub fn new(bytes: Vec<u8>) -> Self {
        SecretBytes(Zeroizing::new(bytes))
    }

    /// La valeur, à n'emprunter que le temps d'un usage.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// Vrai s'il n'y a aucun octet.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Le nombre d'octets.
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl From<&[u8]> for SecretBytes {
    fn from(bytes: &[u8]) -> Self {
        SecretBytes::new(bytes.to_vec())
    }
}

impl PartialEq for SecretBytes {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_slice().ct_eq(other.0.as_slice()).into()
    }
}

impl Eq for SecretBytes {}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

impl Serialize for SecretBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = Zeroizing::new(String::with_capacity(self.0.len() * 2));
        for byte in self.0.iter() {
            for nibble in [byte >> 4, byte & 0x0f] {
                out.push(HEX.get(usize::from(nibble)).copied().unwrap_or(b'0') as char);
            }
        }
        serializer.serialize_str(&out)
    }
}

impl<'de> Deserialize<'de> for SecretBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let text = Zeroizing::new(String::deserialize(deserializer)?);
        if text.len() % 2 != 0 {
            return Err(D::Error::custom("hexadécimal invalide"));
        }
        let mut out = Vec::with_capacity(text.len() / 2);
        for pair in text.as_bytes().as_chunks::<2>().0 {
            let mut byte = 0u8;
            for &digit in pair {
                let value = match digit {
                    b'0'..=b'9' => digit - b'0',
                    b'a'..=b'f' => digit - b'a' + 10,
                    _ => {
                        out.zeroize();
                        return Err(D::Error::custom("hexadécimal invalide"));
                    }
                };
                byte = byte << 4 | value;
            }
            out.push(byte);
        }
        Ok(SecretBytes::new(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_masque() {
        assert_eq!(format!("{:?}", SecretString::from("hunter2")), "[secret]");
        assert_eq!(format!("{:?}", SecretBytes::new(vec![1, 2])), "[secret]");
    }

    #[test]
    fn aller_retour_json() {
        let bytes = SecretBytes::new((0..=255).collect());
        let json = serde_json::to_string(&bytes).unwrap();
        assert_eq!(serde_json::from_str::<SecretBytes>(&json).unwrap(), bytes);
        for faux in ["\"abc\"", "\"zz\"", "\"AB\"", "\"é\""] {
            assert!(serde_json::from_str::<SecretBytes>(faux).is_err(), "{faux}");
        }
    }

    #[test]
    fn egalite() {
        assert_eq!(SecretString::from("a"), SecretString::from("a"));
        assert_ne!(SecretString::from("a"), SecretString::from("ab"));
    }
}
