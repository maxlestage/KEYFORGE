use crate::draw::pick;
use crate::{GeneratedSecret, Mode, Result, WordList};
use core::ops::RangeInclusive;
use keyforge_crypto::{Random, uniform};
use keyforge_domain::SecretString;
use serde::{Deserialize, Serialize};

/// Ce qui sépare les mots d'une phrase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassphraseSeparator {
    /// `-`
    #[default]
    Hyphen,
    /// `.`
    Dot,
    /// `_`
    Underscore,
    /// Une espace.
    Space,
    /// `/`
    Slash,
}

impl PassphraseSeparator {
    /// Tous les séparateurs.
    pub const ALL: [PassphraseSeparator; 5] = [
        PassphraseSeparator::Hyphen,
        PassphraseSeparator::Dot,
        PassphraseSeparator::Underscore,
        PassphraseSeparator::Space,
        PassphraseSeparator::Slash,
    ];

    /// Le caractère.
    pub fn character(self) -> char {
        match self {
            PassphraseSeparator::Hyphen => '-',
            PassphraseSeparator::Dot => '.',
            PassphraseSeparator::Underscore => '_',
            PassphraseSeparator::Space => ' ',
            PassphraseSeparator::Slash => '/',
        }
    }

    /// Le libellé affiché.
    pub fn label(self) -> &'static str {
        match self {
            PassphraseSeparator::Hyphen => "-",
            PassphraseSeparator::Dot => ".",
            PassphraseSeparator::Underscore => "_",
            PassphraseSeparator::Space => "Espace",
            PassphraseSeparator::Slash => "/",
        }
    }
}

/// Les réglages d'une phrase de passe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PassphraseOptions {
    /// Le nombre de mots, ramené dans [`PassphraseOptions::WORDS`].
    pub word_count: u32,
    /// Le séparateur.
    pub separator: PassphraseSeparator,
    /// Une majuscule à chaque mot.
    pub capitalize: bool,
    /// Un chiffre à la fin d'un des mots.
    pub include_number: bool,
}

impl Default for PassphraseOptions {
    fn default() -> Self {
        PassphraseOptions {
            word_count: 5,
            separator: PassphraseSeparator::Hyphen,
            capitalize: false,
            include_number: false,
        }
    }
}

impl PassphraseOptions {
    /// Les nombres de mots permis.
    pub const WORDS: RangeInclusive<u32> = 3..=20;

    /// Le nombre de mots réellement utilisé.
    pub fn clamped_word_count(&self) -> u32 {
        self.word_count.clamp(*Self::WORDS.start(), *Self::WORDS.end())
    }

    /// L'entropie du tirage, en bits.
    ///
    /// Comme dans KeyForge 1, le chiffre compte pour log2(10) ; le choix du mot qui le
    /// porte (log2 du nombre de mots) est laissé de côté : c'est une borne inférieure.
    /// Avec une liste fournie par l'appelant, le calcul suppose qu'aucun mot ne contient
    /// le séparateur ni ne finit par un chiffre ; c'est vrai de la liste livrée.
    pub fn entropy_bits(&self, words: &WordList) -> f64 {
        let number = if self.include_number { 10f64.log2() } else { 0.0 };
        f64::from(self.clamped_word_count()) * words.bits_per_word() + number
    }
}

/// Une phrase de passe : des mots tirés de `words`, avec remise.
pub fn passphrase(
    options: &PassphraseOptions,
    words: &WordList,
    rng: &mut (impl Random + ?Sized),
) -> Result<GeneratedSecret> {
    let count = options.clamped_word_count();
    let mut chosen = Vec::with_capacity(count as usize);
    for _ in 0..count {
        chosen.push(pick(rng, words.words())?.as_str());
    }
    let number = options.include_number.then(|| {
        let position = uniform(rng, count) as usize;
        (position, char::from_digit(uniform(rng, 10), 10).unwrap_or('0'))
    });
    // Réservé d'un coup (une majuscule peut tenir sur plus d'octets que sa minuscule) :
    // un agrandissement laisserait une copie non effacée.
    let capacity = chosen.iter().map(|word| word.len() + 16).sum();
    let mut phrase = String::with_capacity(capacity);
    for (i, word) in chosen.iter().enumerate() {
        if i > 0 {
            phrase.push(options.separator.character());
        }
        let mut letters = word.chars();
        if options.capitalize {
            phrase.extend(letters.by_ref().take(1).flat_map(char::to_uppercase));
        }
        phrase.push_str(letters.as_str());
        if let Some((position, digit)) = number
            && position == i
        {
            phrase.push(digit);
        }
    }
    Ok(GeneratedSecret {
        value: SecretString::new(phrase),
        mode: Mode::Passphrase,
        entropy_bits: options.entropy_bits(words),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StrengthLevel;
    use crate::draw::tests::chi_squared;
    use keyforge_testkit::deterministic;

    #[test]
    fn nombre_de_mots_et_separateur() {
        let words = WordList::parse("alpha\nbravo\ncharlie\ndelta").unwrap();
        let mut rng = deterministic("phrase");
        for separator in PassphraseSeparator::ALL {
            let options = PassphraseOptions { word_count: 7, separator, ..Default::default() };
            let phrase = passphrase(&options, &words, &mut rng).unwrap().value;
            let parts: Vec<_> = phrase.expose().split(separator.character()).collect();
            assert_eq!(parts.len(), 7);
            assert!(parts.iter().all(|p| words.words().iter().any(|w| w == p)));
        }
    }

    #[test]
    fn majuscules_et_chiffre() {
        let words = WordList::parse("alpha\nétoile").unwrap();
        let options = PassphraseOptions {
            word_count: 4,
            separator: PassphraseSeparator::Dot,
            capitalize: true,
            include_number: true,
        };
        let mut rng = deterministic("chiffre");
        let mut positions = [0u32; 4];
        for _ in 0..4_000 {
            let phrase = passphrase(&options, &words, &mut rng).unwrap().value;
            let parts: Vec<_> = phrase.expose().split('.').collect();
            assert!(parts.iter().all(|p| p.starts_with(char::is_uppercase)));
            let digits: Vec<_> =
                (0..4).filter(|&i| parts[i].ends_with(|c: char| c.is_ascii_digit())).collect();
            assert_eq!(digits.len(), 1);
            positions[digits[0]] += 1;
        }
        // 3 degrés de liberté, seuil à 0,1 %.
        assert!(chi_squared(&positions) < 16.3);
    }

    #[test]
    fn entropie() {
        let words = WordList::parse(&(0..1024).map(|i| format!("w{i}\n")).collect::<String>()).unwrap();
        let five = PassphraseOptions::default();
        assert!((five.entropy_bits(&words) - 50.0).abs() < 1e-9);
        let with_number = PassphraseOptions { include_number: true, ..five };
        assert!((with_number.entropy_bits(&words) - 50.0 - 10f64.log2()).abs() < 1e-9);
        // 20 mots suffisent pour « Excellente » ; au-delà, la longueur est bornée.
        let twenty = PassphraseOptions { word_count: 20, ..five };
        let bits = twenty.entropy_bits(WordList::bundled());
        assert_eq!(StrengthLevel::from_bits(bits), StrengthLevel::Excellent);
        assert_eq!(PassphraseOptions { word_count: 99, ..five }.clamped_word_count(), 20);
        assert_eq!(PassphraseOptions { word_count: 0, ..five }.clamped_word_count(), 3);
    }
}
