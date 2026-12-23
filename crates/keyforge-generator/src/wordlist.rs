use crate::{GeneratorError, Result};
use std::collections::HashSet;
use std::sync::LazyLock;

/// Les mots des phrases de passe : un par ligne, en minuscules, sans doublon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordList {
    words: Vec<String>,
}

static BUNDLED: LazyLock<WordList> =
    LazyLock::new(|| WordList::collect(include_str!("../../../shared/wordlist-fr.txt")));

impl WordList {
    /// Le nombre maximal de mots d'une liste.
    pub const MAX_WORDS: usize = 65_536;
    /// La taille maximale d'un mot, en octets.
    pub const MAX_WORD_LEN: usize = 64;

    /// Les 1 024 mots français livrés avec KeyForge (`shared/wordlist-fr.txt`).
    pub fn bundled() -> &'static WordList {
        &BUNDLED
    }

    /// Lit une liste, un mot par ligne : espaces autour ignorés, minuscules, doublons
    /// retirés (un mot répété fausserait l'entropie).
    pub fn parse(text: &str) -> Result<WordList> {
        if text.len() > Self::MAX_WORDS * (Self::MAX_WORD_LEN + 2) {
            return Err(GeneratorError::InvalidWordList);
        }
        let list = Self::collect(text);
        let too_long = list.words.iter().any(|word| word.len() > Self::MAX_WORD_LEN);
        if too_long || !(2..=Self::MAX_WORDS).contains(&list.words.len()) {
            return Err(GeneratorError::InvalidWordList);
        }
        Ok(list)
    }

    fn collect(text: &str) -> WordList {
        let mut seen = HashSet::new();
        // Les fins de ligne reconnues par Swift (`Character.isNewline`).
        let words = text
            .split(['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'])
            .map(|line| line.trim().to_lowercase())
            .filter(|word| !word.is_empty() && seen.insert(word.clone()))
            .collect();
        WordList { words }
    }

    /// Les mots.
    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// L'entropie d'un mot tiré de la liste, en bits.
    pub fn bits_per_word(&self) -> f64 {
        crate::entropy_bits(1, self.words.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liste_livree() {
        let list = WordList::bundled();
        assert_eq!(list.words().len(), 1024);
        assert!((list.bits_per_word() - 10.0).abs() < 1e-9);
        // Ni séparateur, ni chiffre, ni accent : la phrase se découpe d'une seule façon.
        assert!(list.words().iter().all(|w| w.len() >= 2 && w.bytes().all(|b| b.is_ascii_lowercase())));
    }

    #[test]
    fn nettoyage() {
        let list = WordList::parse("  Alpha\r\nbravo\n\nALPHA\n\tcharlie\u{2028}delta").unwrap();
        assert_eq!(list.words(), ["alpha", "bravo", "charlie", "delta"]);
    }

    #[test]
    fn bornes() {
        assert!(WordList::parse("").is_err());
        assert!(WordList::parse("seul\nseul").is_err());
        assert!(WordList::parse(&format!("a\n{}", "b".repeat(65))).is_err());
        let many = |n: usize| (0..n).map(|i| format!("m{i}\n")).collect::<String>();
        assert!(WordList::parse(&many(65_536)).is_ok());
        assert!(WordList::parse(&many(65_537)).is_err());
        assert!(WordList::parse(&" ".repeat(5_000_000)).is_err());
    }
}
