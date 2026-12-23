use crate::{StrengthLevel, crack_seconds, describe_seconds};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

/// Une règle vérifiée par l'analyse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Criterion {
    /// Au moins 12 caractères.
    Length,
    /// Des minuscules.
    Lowercase,
    /// Des majuscules.
    Uppercase,
    /// Des chiffres.
    Digits,
    /// Des symboles.
    Symbols,
    /// Absent des mots de passe courants.
    NotCommon,
    /// Sans répétition ni suite évidente.
    NoPatterns,
}

impl Criterion {
    /// Toutes les règles, dans l'ordre d'affichage.
    pub const ALL: [Criterion; 7] = [
        Criterion::Length,
        Criterion::Lowercase,
        Criterion::Uppercase,
        Criterion::Digits,
        Criterion::Symbols,
        Criterion::NotCommon,
        Criterion::NoPatterns,
    ];

    /// Le libellé affiché.
    pub fn title(self) -> &'static str {
        match self {
            Criterion::Length => "Au moins 12 caractères",
            Criterion::Lowercase => "Des minuscules",
            Criterion::Uppercase => "Des majuscules",
            Criterion::Digits => "Des chiffres",
            Criterion::Symbols => "Des symboles",
            Criterion::NotCommon => "Absent des mots de passe courants",
            Criterion::NoPatterns => "Sans répétition ni suite évidente",
        }
    }
}

/// Ce que l'analyse dit d'un mot de passe, sans jamais le citer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PasswordAnalysis {
    /// L'entropie estimée, en bits.
    pub bits: f64,
    /// Vrai s'il figure parmi les plus courants.
    pub is_common: bool,
    /// Vrai s'il est fait de répétitions ou de suites.
    pub has_patterns: bool,
    /// Les règles respectées.
    pub passed: BTreeSet<Criterion>,
    /// Les conseils, du plus urgent au moins urgent.
    pub suggestions: Vec<&'static str>,
}

impl PasswordAnalysis {
    /// Le niveau estimé.
    pub fn level(&self) -> StrengthLevel {
        StrengthLevel::from_bits(self.bits)
    }

    /// Le temps de craquage moyen, en secondes.
    pub fn crack_seconds(&self) -> f64 {
        crack_seconds(self.bits)
    }

    /// Le temps de craquage, en français courant.
    pub fn crack_time(&self) -> String {
        describe_seconds(self.crack_seconds())
    }
}

/// Les mots de passe les plus courants.
#[rustfmt::skip]
const COMMON: [&str; 56] = [
    "123456", "123456789", "12345678", "12345", "1234567", "1234567890", "1234",
    "111111", "000000", "123123", "654321", "666666", "121212", "112233", "123321",
    "password", "password1", "passw0rd", "motdepasse", "azerty", "azertyuiop",
    "qwerty", "qwertyuiop", "qwerty123", "azerty123", "abc123", "abcdef", "iloveyou",
    "jetaime", "soleil", "doudou", "chouchou", "loulou", "marseille", "football",
    "dragon", "monkey", "letmein", "admin", "welcome", "bonjour", "princess",
    "sunshine", "master", "shadow", "superman", "batman", "trustno1", "starwars",
    "nicolas", "camille", "qazwsx", "zaq12wsx", "aaaaaa", "1q2w3e4r", "1qaz2wsx",
];

/// Les rangées de clavier (français et anglais) et celle des chiffres.
const ROWS: [&str; 8] =
    ["azertyuiop", "qsdfghjklm", "wxcvbn", "qwertyuiop", "asdfghjkl", "zxcvbnm", "1234567890", "0123456789"];

/// Estime la solidité d'un mot de passe choisi par quelqu'un, sans rien envoyer.
///
/// L'estimation part de la taille de l'alphabet et de la longueur, puis retire ce qu'un
/// attaquant essaie d'abord : mots de passe courants, caractères répétés, suites (`abc`,
/// `123`) et rangées du clavier. Un « caractère » est un caractère visible (graphème),
/// comme dans KeyForge 1 : un emoji composé ou un accent décomposé compte pour un. Un accent, composé
/// ou décomposé, donne le même résultat ; c'est à un site que les deux font deux mots de passe.
pub fn analyze(password: &str) -> PasswordAnalysis {
    let count = password.graphemes(true).count();
    if count == 0 {
        return PasswordAnalysis::default();
    }

    // La taille de l'alphabet, d'après les familles présentes. Tout l'ASCII hors lettres
    // et chiffres (espace et caractères de contrôle compris) est un symbole ; une lettre
    // qui porte un accent décomposé n'est plus de l'ASCII.
    let has = |family: fn(&u8) -> bool| {
        password.graphemes(true).filter(|g| g.is_ascii()).any(|g| g.bytes().any(|b| family(&b)))
    };
    let has_lower = has(u8::is_ascii_lowercase);
    let has_upper = has(u8::is_ascii_uppercase);
    let has_digit = has(u8::is_ascii_digit);
    let has_symbol = has(|b| !b.is_ascii_alphanumeric());
    let has_other = !password.is_ascii();
    let pool: u32 = [(has_lower, 26), (has_upper, 26), (has_digit, 10), (has_symbol, 33), (has_other, 100)]
        .into_iter()
        .filter_map(|(present, size)| present.then_some(size))
        .sum();

    let lowered = Lowered::new(password, count);
    let characters: Vec<&str> = lowered.characters().collect();

    // Un caractère qui prolonge un motif ne compte que pour un quart.
    let patterned = characters.iter().zip(characters.iter().skip(1)).filter(|(a, b)| follows(a, b)).count();
    // Un bloc répété (`abcabcabc`) ne vaut guère plus que ce bloc.
    let block = repeated_block_length(&characters);
    let mut effective_length = (count - patterned) as f64 + patterned as f64 * 0.25;
    if block < count {
        effective_length = effective_length.min(block as f64 + 1.0);
    }
    let mut bits = effective_length * f64::from(pool).log2();

    // `Password123!` reste `password` pour un attaquant.
    let stripped = lowered.text.trim_matches(|c: char| c.is_ascii_digit() || "!?.*".contains(c));
    let is_common = COMMON.contains(&lowered.text.as_str()) || COMMON.contains(&stripped);
    if is_common {
        bits = bits.min(4.0);
    }
    let has_patterns = patterned.saturating_mul(3) >= count || block < count;

    let passed = [
        (count >= 12, Criterion::Length),
        (has_lower, Criterion::Lowercase),
        (has_upper, Criterion::Uppercase),
        (has_digit, Criterion::Digits),
        (has_symbol || has_other, Criterion::Symbols),
        (!is_common, Criterion::NotCommon),
        (!has_patterns, Criterion::NoPatterns),
    ];
    let advice = [
        (is_common, "Ce mot de passe figure parmi les plus utilisés : changez-le sans attendre."),
        (count < 12, "Allongez-le : chaque caractère multiplie le travail d'un attaquant."),
        (!has_upper || !has_lower, "Mélangez majuscules et minuscules."),
        (!has_digit || !(has_symbol || has_other), "Ajoutez des chiffres et des symboles."),
        (has_patterns, "Évitez les répétitions, les suites (abc, 123) et les rangées du clavier."),
    ];
    let mut suggestions: Vec<_> =
        advice.into_iter().filter_map(|(show, text)| show.then_some(text)).collect();
    if suggestions.is_empty() {
        suggestions.push("Excellent travail. Gardez-le unique : un mot de passe par compte.");
    }
    PasswordAnalysis {
        bits,
        is_common,
        has_patterns,
        passed: passed.into_iter().filter_map(|(ok, criterion)| ok.then_some(criterion)).collect(),
        suggestions,
    }
}

/// Le mot de passe en minuscules, dans une seule zone effacée à la destruction, et la
/// taille de chacun de ses caractères visibles (mis en minuscules un par un).
struct Lowered {
    text: Zeroizing<String>,
    sizes: Vec<usize>,
}

impl Lowered {
    fn new(password: &str, count: usize) -> Self {
        // Une forme composée tient au plus en trois fois l'original, et une minuscule en une fois et
        // demie sa majuscule (İ) : jamais d'agrandissement, donc pas de copie non effacée.
        let mut text = Zeroizing::new(String::with_capacity(password.len().saturating_mul(5)));
        let mut sizes = Vec::with_capacity(count);
        for grapheme in password.graphemes(true) {
            let start = text.len();
            // Composés, le point d'interrogation et l'accent grave grecs deviendraient « ; » et « ` » :
            // KeyForge 1 les distinguait.
            if grapheme.is_ascii() || grapheme.nfc().all(|c| c.is_ascii()) {
                text.extend(grapheme.chars().flat_map(char::to_lowercase));
            } else {
                text.extend(grapheme.nfc().flat_map(char::to_lowercase));
            }
            sizes.push(text.len() - start);
        }
        Lowered { text, sizes }
    }

    fn characters(&self) -> impl Iterator<Item = &str> {
        let mut rest = self.text.as_str();
        self.sizes.iter().map(move |&size| {
            let (character, after) = rest.split_at_checked(size).unwrap_or((rest, ""));
            rest = after;
            character
        })
    }
}

/// Vrai si `next` répète `previous`, prolonge une suite de lettres ou de chiffres (dans un
/// sens ou dans l'autre), ou le suit sur une rangée de clavier.
fn follows(previous: &str, next: &str) -> bool {
    if previous == next {
        return true;
    }
    let ([a], [b]) = (previous.as_bytes(), next.as_bytes()) else { return false };
    if !a.is_ascii_alphanumeric() || !b.is_ascii_alphanumeric() {
        return false;
    }
    a.abs_diff(*b) == 1 || ROWS.iter().any(|row| row.as_bytes().windows(2).any(|pair| pair == [*a, *b]))
}

/// La longueur du plus court bloc qui, répété, donne toute la suite.
fn repeated_block_length(characters: &[&str]) -> usize {
    let n = characters.len();
    if n < 4 {
        return n;
    }
    (1..=n / 2)
        .filter(|size| n.is_multiple_of(*size))
        // Une suite de période `size` est égale à elle-même décalée de `size`.
        .find(|size| characters.iter().zip(characters.iter().skip(*size)).all(|(a, b)| a == b))
        .unwrap_or(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn mots_de_passe_courants() {
        for password in ["password", "azerty", "123456", "Password123!", "motdepasse"] {
            let analysis = analyze(password);
            assert!(analysis.is_common, "{password}");
            assert!(analysis.bits <= 4.0);
            assert_eq!(analysis.level(), StrengthLevel::VeryWeak);
            assert!(!analysis.passed.contains(&Criterion::NotCommon));
        }
    }

    #[test]
    fn motifs_penalises() {
        let sequence = analyze("abcdefghijkl");
        assert!(sequence.has_patterns);
        assert!(sequence.bits < analyze("qmzvhtrwpkxc").bits);
        assert!(analyze("abcabcabcabc").has_patterns);
        assert!(analyze("aaaaaaaaaaaa").has_patterns);
    }

    #[test]
    fn mot_de_passe_solide() {
        let analysis = analyze("T7#qLm!x2Vr9@Kp");
        assert!(analysis.passed.iter().eq(&Criterion::ALL));
        assert!(analysis.level() >= StrengthLevel::Strong);
        assert_eq!(
            analysis.suggestions,
            ["Excellent travail. Gardez-le unique : un mot de passe par compte."]
        );
    }

    #[test]
    fn vide() {
        assert_eq!(analyze(""), PasswordAnalysis::default());
        assert_eq!(analyze("").crack_time(), "instantané");
    }

    #[test]
    fn tres_long_sans_blocage() {
        // Beaucoup de diviseurs, et une répétition qui n'échoue qu'à la fin.
        let mut password = "a".repeat(55_439);
        password.push('b');
        assert!(analyze(&password).has_patterns);
    }

    /// Les résultats de `PasswordAnalyzer.swift` lui-même (KeyForge 1), recueillis en
    /// l'exécutant : mot de passe, bits, courant, motifs, règles respectées (dans l'ordre
    /// de [`Criterion::ALL`]), nombre de conseils, temps de craquage.
    #[rustfmt::skip]
    #[allow(clippy::approx_constant)]
    const REFERENCE: &[(&str, f64, bool, bool, &str, usize, &str)] = &[
        ("a", 4.700439718141092, false, false, "0100011", 3, "instantané"),
        ("Z", 4.700439718141092, false, false, "0010011", 3, "instantané"),
        ("7", 3.321928094887362, false, false, "0001011", 3, "instantané"),
        ("\u{e9}", 6.643856189774724, false, false, "0000111", 3, "instantané"),
        (" ", 5.044394119358453, false, false, "0000111", 3, "instantané"),
        ("ab", 5.8755496476763645, false, true, "0100010", 4, "instantané"),
        ("abc", 7.050659577211638, false, true, "0100010", 4, "instantané"),
        ("abcd", 8.22576950674691, false, true, "0100010", 4, "instantané"),
        ("aaaa", 8.22576950674691, false, true, "0100010", 4, "instantané"),
        ("abab", 8.22576950674691, false, true, "0100010", 4, "instantané"),
        ("password", 4.0, true, false, "0100001", 4, "instantané"),
        ("Password123!", 4.0, true, true, "1111100", 2, "instantané"),
        ("motdepasse", 4.0, true, false, "0100001", 4, "instantané"),
        ("...azerty???", 4.0, true, true, "1100100", 4, "instantané"),
        ("123456", 4.0, true, true, "0001000", 5, "instantané"),
        ("!!!!", 8.827689708877294, false, true, "0000110", 4, "instantané"),
        ("2024", 13.287712379549449, false, false, "0001011", 3, "instantané"),
        ("T7#qLm!x2Vr9@Kp", 93.62044241871601, false, false, "1111111", 1, "plus d'un million de siècles"),
        ("abcdefghijkl", 17.626648943029092, false, true, "1100010", 3, "instantané"),
        ("zyxwvu987", 19.38721875540867, false, true, "0101010", 4, "instantané"),
        ("qmzvhtrwpkxc", 52.87994682908728, false, false, "1100011", 2, "11 heures"),
        ("abcabcabcabc", 18.801758872564367, false, true, "1100010", 3, "instantané"),
        ("xY7xY7xY7xY7", 23.8167852415475, false, true, "1111010", 2, "instantané"),
        ("AzErTyUiOp", 4.0, true, true, "0110000", 4, "instantané"),
        ("azertyuiopqsdfghjklm", 27.027528379311278, false, true, "1100010", 3, "instantané"),
        ("correct-cheval-pile-agrafe", 144.1247547093651, false, false, "1100111", 2, "plus d'un million de siècles"),
        ("\u{c9}t\u{e9} 2026 \u{e0} Paris", 121.71728501999377, false, false, "1111111", 1, "plus d'un million de siècles"),
        ("e\u{301}e\u{301}xq", 22.67615975137473, false, false, "0100111", 3, "instantané"),
        ("\u{212a}l8", 15.946791392813264, false, true, "0101110", 3, "instantané"),
        ("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}\u{1f1eb}\u{1f1f7}ok", 27.909119693999667, false, false, "0100111", 3, "instantané"),
        ("\u{d}\u{a}\u{d}\u{a}ab", 14.706607623404604, false, true, "0100110", 4, "instantané"),
        ("\u{3a3}\u{391}\u{3a3}", 19.931568569324174, false, false, "0000111", 3, "instantané"),
        ("\u{130}stanbul34", 60.243434150627884, false, false, "0101111", 2, "2 mois"),
        ("90ba09", 23.264662506490403, false, true, "0101010", 4, "instantané"),
        ("Zz9{|}~", 41.06159755206843, false, false, "0111111", 1, "11 secondes"),
        ("motdepasse motdepasse", 97.06361031447038, false, false, "1100111", 2, "plus d'un million de siècles"),
        ("Hunter2Hunter2", 47.633570483095, false, true, "1111010", 2, "18 minutes"),
        ("0123456789!?.*", 39.34041947159021, false, true, "1001110", 2, "3 secondes"),
    ];

    #[test]
    fn memes_resultats_que_keyforge_1() {
        for &(password, bits, common, patterns, passed, suggestions, crack_time) in REFERENCE {
            let analysis = analyze(password);
            assert!((analysis.bits - bits).abs() < 1e-9, "{password:?} : {} / {bits}", analysis.bits);
            assert_eq!((analysis.is_common, analysis.has_patterns), (common, patterns), "{password:?}");
            let rules: String =
                Criterion::ALL.iter().map(|c| if analysis.passed.contains(c) { '1' } else { '0' }).collect();
            assert_eq!(rules, passed, "{password:?}");
            assert_eq!(analysis.suggestions.len(), suggestions, "{password:?}");
            assert_eq!(analysis.crack_time(), crack_time, "{password:?}");
        }
    }

    /// Un mot de passe se tape avec des accents composés, et arrive d'un fichier avec des accents
    /// décomposés : le jugement est le même.
    #[test]
    fn accents_composes_ou_non() {
        for password in ["\u{e9}\u{e9}\u{e9}\u{e9}", "\u{c9}t\u{e9}\u{c9}t\u{e9}", "\u{1e69}\u{212b}\u{ac00}"]
        {
            let composed: String = password.nfc().collect();
            let decomposed: String = password.nfd().collect();
            assert_ne!(composed, decomposed);
            assert_eq!(analyze(&composed), analyze(&decomposed), "{password}");
            // Mêlés dans un même mot de passe, ils se répètent aussi.
            assert!(analyze(&format!("{composed}{decomposed}")).has_patterns, "{password}");
        }
    }

    /// Trois signes ont un sosie ASCII pour seule décomposition. Ce ne sont pas des accents : ils restent
    /// d'un autre alphabet, comme dans KeyForge 1.
    fn has_ascii_twin(c: char) -> bool {
        !c.is_ascii() && core::iter::once(c).nfd().all(|c| c.is_ascii())
    }

    #[test]
    fn les_sosies_de_l_ascii_restent_distincts() {
        let twins: Vec<char> = (char::MIN..=char::MAX).filter(|c| has_ascii_twin(*c)).collect();
        assert_eq!(twins, ['\u{37e}', '\u{1fef}', '\u{212a}']);
        for twin in twins {
            let ascii: String = core::iter::once(twin).nfd().collect();
            assert!(analyze(&format!("A{twin}0")).bits > analyze(&format!("A{ascii}0")).bits);
        }
    }

    proptest! {
        #[test]
        fn un_accent_compte_pareil(password in "\\PC{0,30}") {
            prop_assume!(!password.chars().any(has_ascii_twin));
            let decomposed: String = password.nfd().collect();
            prop_assert_eq!(analyze(&password), analyze(&decomposed));
        }

        #[test]
        fn jamais_de_panique(password in "\\PC{0,60}|(?s:.){0,60}") {
            let analysis = analyze(&password);
            prop_assert!(analysis.bits.is_finite() && analysis.bits >= 0.0);
            prop_assert_eq!(password.is_empty(), analysis.suggestions.is_empty());
        }
    }
}
