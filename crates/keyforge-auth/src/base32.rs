//! Base32 (RFC 4648). La lecture accepte ce que les sites affichent : minuscules, espaces,
//! tirets, retours à la ligne, remplissage présent ou non, et même une longueur que la norme
//! refuse (des sites en produisent). `data-encoding` ne va pas jusque-là, d'où ce décodeur.

use data_encoding::BASE32_NOPAD;
use keyforge_domain::SecretBytes;
use zeroize::Zeroizing;

/// Les octets, ou `None` si un caractère n'est pas en base32.
pub(crate) fn decode(text: &str) -> Option<SecretBytes> {
    // La capacité exacte évite qu'une réallocation laisse une copie du secret en mémoire.
    let mut out = Zeroizing::new(Vec::with_capacity(text.len() / 8 * 5 + 5));
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for character in text.chars() {
        let value = match character {
            ' ' | '-' | '=' | '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                continue;
            }
            'A'..='Z' => u32::from(character) - u32::from('A'),
            'a'..='z' => u32::from(character) - u32::from('a'),
            '2'..='7' => u32::from(character) - u32::from('2') + 26,
            _ => return None,
        };
        buffer = buffer << 5 | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits & 0xff) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(SecretBytes::new(core::mem::take(&mut *out)))
}

/// Ajoute à `out` les octets en base32, sans remplissage.
pub(crate) fn encode_append(bytes: &[u8], out: &mut String) {
    BASE32_NOPAD.encode_append(bytes, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn encode(bytes: &[u8]) -> String {
        let mut out = String::new();
        encode_append(bytes, &mut out);
        out
    }

    /// RFC 4648, section 10 (sans remplissage).
    #[test]
    fn vecteurs_rfc_4648() {
        for (clear, text) in [
            ("", ""),
            ("f", "MY======"),
            ("fo", "MZXQ===="),
            ("foo", "MZXW6==="),
            ("foob", "MZXW6YQ="),
            ("fooba", "MZXW6YTB"),
            ("foobar", "MZXW6YTBOI======"),
        ] {
            assert_eq!(decode(text).unwrap().expose(), clear.as_bytes());
            assert_eq!(encode(clear.as_bytes()), text.trim_end_matches('='));
        }
    }

    #[test]
    fn tolerances() {
        assert_eq!(decode("mzxw 6ytb-oi======\r\n").unwrap().expose(), b"foobar");
        for bad in ["MZXW6YTB0I", "MZXW6YTB1I", "MZXW\t6YT", "é", "ı"] {
            assert!(decode(bad).is_none(), "{bad}");
        }
        // Longueurs hors norme : les bits en trop sont ignorés.
        assert_eq!(decode("A").unwrap().len(), 0);
        assert_eq!(decode("MZXW6Z").unwrap().len(), 3);
    }

    proptest! {
        #[test]
        fn aller_retour(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let decoded = decode(&encode(&bytes)).unwrap();
            prop_assert_eq!(decoded.expose(), bytes.as_slice());
        }

        #[test]
        fn texte_quelconque(text in ".*") {
            let _ = decode(&text);
        }
    }
}
