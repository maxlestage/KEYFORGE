use crate::{GeneratedBytes, GeneratedSecret, Mode, Result};
use core::ops::RangeInclusive;
use data_encoding::{BASE32_NOPAD, BASE64, BASE64URL_NOPAD, Encoding, HEXLOWER};
use keyforge_crypto::{Random, random_bytes};
use keyforge_domain::{SecretBytes, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// L'écriture d'un jeton (RFC 4648).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenEncoding {
    /// Hexadécimal minuscule.
    Hex,
    /// Base64url sans remplissage.
    #[default]
    Base64Url,
    /// Base64 ordinaire, avec remplissage (ce qu'attendent souvent les clés de chiffrement).
    Base64,
    /// Base32 sans remplissage.
    Base32,
}

impl TokenEncoding {
    /// Toutes les écritures.
    pub const ALL: [TokenEncoding; 4] =
        [TokenEncoding::Hex, TokenEncoding::Base64Url, TokenEncoding::Base64, TokenEncoding::Base32];

    fn encoding(self) -> Encoding {
        match self {
            TokenEncoding::Hex => HEXLOWER,
            TokenEncoding::Base64Url => BASE64URL_NOPAD,
            TokenEncoding::Base64 => BASE64,
            TokenEncoding::Base32 => BASE32_NOPAD,
        }
    }

    fn encode(self, bytes: &[u8]) -> SecretString {
        let encoding = self.encoding();
        // La taille est connue d'avance : la chaîne n'est jamais agrandie.
        let mut out = String::with_capacity(encoding.encode_len(bytes.len()));
        encoding.encode_append(bytes, &mut out);
        SecretString::new(out)
    }
}

/// Les réglages d'un jeton.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TokenOptions {
    /// Le nombre d'octets aléatoires, ramené dans [`TokenOptions::BYTES`].
    pub bytes: u32,
    /// L'écriture.
    pub encoding: TokenEncoding,
}

impl Default for TokenOptions {
    fn default() -> Self {
        TokenOptions { bytes: 32, encoding: TokenEncoding::Base64Url }
    }
}

impl TokenOptions {
    /// Les nombres d'octets permis.
    pub const BYTES: RangeInclusive<u32> = 8..=256;

    /// Le nombre d'octets réellement utilisé.
    pub fn clamped_bytes(&self) -> u32 {
        self.bytes.clamp(*Self::BYTES.start(), *Self::BYTES.end())
    }

    /// L'entropie du tirage, en bits.
    pub fn entropy_bits(&self) -> f64 {
        f64::from(self.clamped_bytes()) * 8.0
    }
}

/// Des octets aléatoires bruts ; leur nombre est ramené dans [`TokenOptions::BYTES`].
pub fn random_secret_bytes(count: u32, rng: &mut (impl Random + ?Sized)) -> GeneratedBytes {
    let options = TokenOptions { bytes: count, ..TokenOptions::default() };
    let mut out = Zeroizing::new(vec![0u8; options.clamped_bytes() as usize]);
    for chunk in out.chunks_mut(32) {
        let block = Zeroizing::new(random_bytes::<32>(rng));
        for (byte, random) in chunk.iter_mut().zip(block.iter()) {
            *byte = *random;
        }
    }
    GeneratedBytes {
        value: SecretBytes::new(core::mem::take(&mut *out)),
        entropy_bits: options.entropy_bits(),
    }
}

/// Un jeton : des octets aléatoires, encodés.
pub fn token(options: &TokenOptions, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    let bytes = random_secret_bytes(options.bytes, rng);
    Ok(GeneratedSecret {
        value: options.encoding.encode(bytes.value.expose()),
        mode: Mode::Token,
        entropy_bits: bytes.entropy_bits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::deterministic;

    #[test]
    fn vecteurs_rfc_4648() {
        for (bytes, hex, base64, base32) in [
            ("f", "66", "Zg==", "MY"),
            ("fo", "666f", "Zm8=", "MZXQ"),
            ("foo", "666f6f", "Zm9v", "MZXW6"),
            ("foob", "666f6f62", "Zm9vYg==", "MZXW6YQ"),
            ("fooba", "666f6f6261", "Zm9vYmE=", "MZXW6YTB"),
            ("foobar", "666f6f626172", "Zm9vYmFy", "MZXW6YTBOI"),
        ] {
            let encode = |e: TokenEncoding| e.encode(bytes.as_bytes()).expose().to_owned();
            assert_eq!(encode(TokenEncoding::Hex), hex);
            assert_eq!(encode(TokenEncoding::Base64), base64);
            assert_eq!(encode(TokenEncoding::Base64Url), base64.trim_end_matches('='));
            assert_eq!(encode(TokenEncoding::Base32), base32);
        }
        assert_eq!(TokenEncoding::Base64Url.encode(&[0xfb, 0xff]).expose(), "-_8");
    }

    #[test]
    fn jeton_relu() {
        for encoding in TokenEncoding::ALL {
            for (asked, got) in [(0, 8), (32, 32), (33, 33), (999, 256)] {
                let mut rng = deterministic("jeton");
                let token = token(&TokenOptions { bytes: asked, encoding }, &mut rng).unwrap();
                let bytes = encoding.encoding().decode(token.value.expose().as_bytes()).unwrap();
                assert_eq!(bytes.len(), got);
                assert_eq!(token.entropy_bits, got as f64 * 8.0);
                // Les mêmes octets que le tirage brut : rien n'est perdu à l'encodage.
                let raw = random_secret_bytes(asked, &mut deterministic("jeton"));
                assert_eq!(raw.value.expose(), bytes);
            }
        }
    }
}
