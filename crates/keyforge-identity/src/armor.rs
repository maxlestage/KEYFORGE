//! Les enveloppes texte : blocs PEM, jetons `[[KEYFORGE-…]]`, et le nettoyage de ce qui
//! vient d'un fichier avant de l'afficher.

use crate::{IdentityError, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use zeroize::Zeroizing;

/// Plus de blocs que cela dans un même texte : ce n'est pas un trousseau, c'est un abus.
const MAX_BLOCKS: usize = 64;

/// Un bloc PEM, repéré mais pas encore décodé.
pub(crate) struct PemBlock<'a> {
    pub(crate) label: &'a str,
    body: &'a str,
}

impl PemBlock<'_> {
    /// Les octets du bloc. Tolère les fins de ligne, espaces et largeurs de tout éditeur ;
    /// pas les en-têtes (`Proc-Type:` d'une vieille clé chiffrée), ni un base64 abîmé.
    pub(crate) fn decode(&self) -> Result<Zeroizing<Vec<u8>>> {
        let mut compact = Zeroizing::new(String::with_capacity(self.body.len()));
        compact.extend(self.body.chars().filter(|c| !c.is_ascii_whitespace()));
        decode_base64(&compact)
    }
}

/// Les blocs PEM d'un texte, dans l'ordre ; le texte autour est ignoré.
pub(crate) fn pem_blocks(text: &str) -> Result<Vec<PemBlock<'_>>> {
    const BEGIN: &str = "-----BEGIN ";
    const DASHES: &str = "-----";
    const MALFORMED: IdentityError = IdentityError::Malformed("bloc PEM incomplet");
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some((_, after)) = rest.split_once(BEGIN) {
        if blocks.len() == MAX_BLOCKS {
            return Err(IdentityError::TooLarge);
        }
        let (label, after) = after.split_once(DASHES).ok_or(MALFORMED)?;
        let plain = |b: u8| b == b' ' || b.is_ascii_uppercase() || b.is_ascii_digit();
        if label.is_empty() || label.len() > 64 || !label.bytes().all(plain) {
            return Err(MALFORMED);
        }
        let (body, after) = after.split_once("-----END ").ok_or(MALFORMED)?;
        rest = after.strip_prefix(label).and_then(|r| r.strip_prefix(DASHES)).ok_or(MALFORMED)?;
        blocks.push(PemBlock { label, body });
    }
    Ok(blocks)
}

/// Écrit un bloc PEM (lignes de 64 caractères, comme openssl).
pub(crate) fn pem(label: &str, data: &[u8]) -> String {
    let mut out = format!("-----BEGIN {label}-----\n");
    // 48 octets donnent exactement 64 caractères, sans remplissage.
    for line in data.chunks(48) {
        STANDARD.encode_string(line, &mut out);
        out.push('\n');
    }
    out.push_str("-----END ");
    out.push_str(label);
    out.push_str("-----\n");
    out
}

/// Du base64 standard et strict.
pub(crate) fn decode_base64(text: &str) -> Result<Zeroizing<Vec<u8>>> {
    STANDARD.decode(text).map(Zeroizing::new).map_err(|_| IdentityError::Malformed("base64"))
}

/// Un jeton `[[<name>:v1:<base64>]]`.
pub(crate) fn token(name: &str, payload: &[u8]) -> String {
    format!("[[{name}:v1:{}]]", STANDARD.encode(payload))
}

/// Le contenu du premier jeton `name` d'un texte collé, de `N` octets exactement.
pub(crate) fn read_token<const N: usize>(name: &str, text: &str) -> Result<[u8; N]> {
    let (_, after) =
        text.split_once(&format!("[[{name}:")).ok_or(IdentityError::Malformed("jeton absent"))?;
    let (inner, _) = after.split_once("]]").ok_or(IdentityError::Malformed("jeton incomplet"))?;
    let (version, body) = inner.split_once(':').ok_or(IdentityError::Malformed("jeton incomplet"))?;
    if version != "v1" {
        return Err(IdentityError::UnsupportedVersion);
    }
    if body.len() != N.div_ceil(3).saturating_mul(4) {
        return Err(IdentityError::Malformed("longueur du jeton"));
    }
    decode_base64(body)?.as_slice().try_into().map_err(|_| IdentityError::Malformed("longueur du jeton"))
}

/// Un texte venu d'un fichier, rendu inoffensif à l'affichage : ni caractère de contrôle
/// (une fin de ligne ferait croire à un autre champ), ni inversion du sens de lecture
/// (« gro.elpmaxe »), et borné à `max` octets.
pub(crate) fn printable(text: &str, max: usize) -> String {
    const ELLIPSIS: char = '…';
    let mut out = String::new();
    for c in text.chars() {
        let hidden = c.is_control()
            || matches!(c, '\u{061C}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
        let c = if hidden { '\u{FFFD}' } else { c };
        if out.len() + c.len_utf8() + ELLIPSIS.len_utf8() > max {
            out.push(ELLIPSIS);
            break;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn pem_tolerant_mais_strict_sur_le_contenu() {
        let text =
            format!("avant\r\n{}entre\n{}", pem("A", &[1; 100]).replace('\n', " \r\n"), pem("B C", b"x"));
        let blocks = pem_blocks(&text).unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].decode().unwrap().as_slice(), [1; 100]);
        assert_eq!((blocks[1].label, blocks[1].decode().unwrap().as_slice()), ("B C", &b"x"[..]));
        for bad in [
            "-----BEGIN A-----\nAA==\n",
            "-----BEGIN A-----\nAA==\n-----END B-----",
            "-----BEGIN -----\n-----END -----",
            "-----BEGIN A",
        ] {
            assert!(pem_blocks(bad).is_err(), "{bad}");
        }
        assert!(pem_blocks("rien").unwrap().is_empty());
        let block = pem_blocks("-----BEGIN A-----\nProc-Type: 4\nAA==\n-----END A-----").unwrap();
        assert!(block[0].decode().is_err());
        assert_eq!(pem_blocks(&pem("A", b"").repeat(65)).err(), Some(IdentityError::TooLarge));
    }

    #[test]
    fn jetons() {
        let text = format!("Voici : {} merci", token("KEYFORGE-X", &[7; 5]));
        assert_eq!(read_token::<5>("KEYFORGE-X", &text).unwrap(), [7; 5]);
        assert!(read_token::<6>("KEYFORGE-X", &text).is_err());
        assert!(read_token::<4>("KEYFORGE-X", &text).is_err());
        assert!(read_token::<5>("KEYFORGE-Y", &text).is_err());
        let newer = text.replace(":v1:", ":v2:");
        assert_eq!(read_token::<5>("KEYFORGE-X", &newer), Err(IdentityError::UnsupportedVersion));
    }

    #[test]
    fn affichage_inoffensif() {
        assert_eq!(printable("a\nb\u{202E}c", 100), "a\u{FFFD}b\u{FFFD}c");
        // La propriété Unicode `Bidi_Control`, en entier.
        for hidden in
            "\u{061C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}\u{2069}"
                .chars()
        {
            assert_eq!(printable(&hidden.to_string(), 100), "\u{FFFD}", "{hidden:?}");
        }
        assert_eq!(printable("éééééé", 7), "éé…");
    }

    proptest! {
        #[test]
        fn rien_ne_panique(text in "(-----BEGIN |-----END |-----|A|\\[\\[K:v1:|\\]\\]|=|\n|é){0,30}", max in 3usize..40) {
            if let Ok(blocks) = pem_blocks(&text) {
                for block in blocks { let _ = block.decode(); }
            }
            let _ = read_token::<3>("K", &text);
            prop_assert!(printable(&text, max).len() <= max);
        }
    }
}
