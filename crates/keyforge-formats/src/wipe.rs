//! Un tampon d'écriture qui ne laisse pas de copie derrière lui.

use keyforge_domain::SecretString;
use std::io;
use zeroize::Zeroizing;

/// Accumule un texte secret. Un `Vec` qui grandit rend son ancienne mémoire sans
/// l'effacer ; ici, chaque agrandissement efface l'ancien tampon.
#[derive(Default)]
pub(crate) struct SecretWriter(Zeroizing<Vec<u8>>);

impl SecretWriter {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        let needed = self.0.len().saturating_add(bytes.len());
        if needed > self.0.capacity() {
            let mut larger = Zeroizing::new(Vec::with_capacity(needed.saturating_mul(2).max(256)));
            larger.extend_from_slice(&self.0);
            self.0 = larger;
        }
        self.0.extend_from_slice(bytes);
    }

    pub(crate) fn push_str(&mut self, text: &str) {
        self.push(text.as_bytes());
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Le texte. Tout ce qui est écrit ici est de l'UTF-8 ; autrement, le texte est vide.
    pub(crate) fn into_secret(mut self) -> SecretString {
        SecretString::new(String::from_utf8(core::mem::take(&mut *self.0)).unwrap_or_default())
    }
}

impl io::Write for SecretWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.push(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grandit_sans_rien_perdre() {
        let mut writer = SecretWriter::default();
        assert!(writer.is_empty());
        for _ in 0..1000 {
            writer.push_str("é");
        }
        assert_eq!(writer.into_secret().expose(), "é".repeat(1000));
    }
}
