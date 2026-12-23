use crate::draw::{buffer, pick, text};
use crate::{CharacterClass, GeneratedSecret, GeneratorError, Mode, Result, TemplateProblem, entropy_bits};
use keyforge_crypto::Random;
use serde::{Deserialize, Serialize};

/// Ce que vaut un caractère de modèle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Upper,
    Lower,
    Digit,
    Hex,
    LowerOrDigit,
    UpperOrDigit,
    LetterOrDigit,
    Symbol,
    Any,
}

impl Token {
    fn of(character: char) -> Option<Token> {
        Some(match character {
            'A' => Token::Upper,
            'a' => Token::Lower,
            '9' => Token::Digit,
            'h' => Token::Hex,
            'x' => Token::LowerOrDigit,
            'X' => Token::UpperOrDigit,
            '*' => Token::LetterOrDigit,
            '#' => Token::Symbol,
            '?' => Token::Any,
            _ => return None,
        })
    }

    fn pool(self, exclude_ambiguous: bool) -> Vec<char> {
        use CharacterClass::{Digits, Lowercase, Symbols, Uppercase};
        let classes: &[CharacterClass] = match self {
            Token::Upper => &[Uppercase],
            Token::Lower => &[Lowercase],
            Token::Digit => &[Digits],
            Token::LowerOrDigit => &[Lowercase, Digits],
            Token::UpperOrDigit => &[Uppercase, Digits],
            Token::LetterOrDigit => &[Uppercase, Lowercase, Digits],
            Token::Symbol => &[Symbols],
            Token::Any => &CharacterClass::ALL,
            // L'hexadécimal n'a pas de caractère à retirer : il ne serait plus relu.
            Token::Hex => return ('0'..='9').chain('a'..='f').collect(),
        };
        crate::charset::pool(classes, exclude_ambiguous)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Element {
    Literal(char),
    Draw { pool: Vec<char>, count: usize },
}

/// Un modèle personnalisé, lu et vérifié.
///
/// | Écrit | Tire |
/// |---|---|
/// | `A` | une majuscule |
/// | `a` | une minuscule |
/// | `9` | un chiffre |
/// | `x` | une minuscule ou un chiffre |
/// | `X` | une majuscule ou un chiffre |
/// | `*` | une lettre ou un chiffre |
/// | `h` | un chiffre hexadécimal minuscule |
/// | `#` | un symbole |
/// | `?` | n'importe quel caractère des quatre familles |
/// | `{n}` | répète `n` fois en tout le tirage qui précède (`A{8}` = `AAAAAAAA`) |
/// | `\c` | le caractère `c` tel quel |
///
/// La ponctuation restante et l'espace s'écrivent telles quelles. Une autre lettre ou un
/// autre chiffre est refusé : mieux vaut une erreur qu'un caractère fixe pris pour du
/// hasard. `AAA-999-xxxx` donne par exemple `QTB-204-k8zm`.
///
/// Le modèle et son résultat font au plus [`Template::MAX_LEN`] caractères.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    elements: Vec<Element>,
    length: usize,
}

impl Template {
    /// La taille maximale du modèle, et celle de son résultat.
    pub const MAX_LEN: usize = 256;

    /// Lit un modèle. `exclude_ambiguous` retire des tirages les caractères faciles à
    /// confondre ([`CharacterClass::AMBIGUOUS`]), sauf de l'hexadécimal.
    pub fn parse(pattern: &str, exclude_ambiguous: bool) -> Result<Template> {
        let fail = |position, problem| Err(GeneratorError::Template { position, problem });
        let mut elements: Vec<Element> = Vec::new();
        let mut length = 0usize;
        let mut characters = pattern.chars().zip(1usize..);
        while let Some((character, position)) = characters.next() {
            if position > Self::MAX_LEN {
                return fail(position, TemplateProblem::TooLong);
            }
            let added = match character {
                '\\' => match characters.next() {
                    Some((c, _)) if c == ' ' || c.is_ascii_graphic() => {
                        elements.push(Element::Literal(c));
                        1
                    }
                    _ => return fail(position, TemplateProblem::BadEscape),
                },
                '{' => {
                    let repeat = read_repeat(&mut characters);
                    match (elements.last_mut(), repeat) {
                        // `count == 1` : une seule répétition par tirage.
                        (Some(Element::Draw { count, .. }), Some(n)) if *count == 1 => {
                            *count = n;
                            n - 1
                        }
                        _ => return fail(position, TemplateProblem::BadRepeat),
                    }
                }
                c => {
                    if let Some(token) = Token::of(c) {
                        elements.push(Element::Draw { pool: token.pool(exclude_ambiguous), count: 1 });
                    } else if c == ' ' || (c.is_ascii_punctuation() && c != '}') {
                        elements.push(Element::Literal(c));
                    } else {
                        return fail(position, TemplateProblem::UnknownCharacter);
                    }
                    1
                }
            };
            length += added;
            if length > Self::MAX_LEN {
                return fail(position, TemplateProblem::TooLong);
            }
        }
        if !elements.iter().any(|e| matches!(e, Element::Draw { .. })) {
            return fail(1, TemplateProblem::NothingRandom);
        }
        Ok(Template { elements, length })
    }

    /// La longueur du résultat, en caractères.
    pub fn length(&self) -> usize {
        self.length
    }

    /// L'entropie du tirage, en bits : la somme de celle de chaque caractère tiré.
    pub fn entropy_bits(&self) -> f64 {
        self.elements
            .iter()
            .map(|element| match element {
                Element::Literal(_) => 0.0,
                Element::Draw { pool, count } => {
                    entropy_bits(u32::try_from(*count).unwrap_or(u32::MAX), pool.len())
                }
            })
            .sum()
    }

    /// Un secret suivant ce modèle.
    pub fn generate(&self, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
        let mut characters = buffer(self.length);
        for element in &self.elements {
            match element {
                Element::Literal(c) => characters.push(*c),
                Element::Draw { pool, count } => {
                    for _ in 0..*count {
                        characters.push(*pick(rng, pool)?);
                    }
                }
            }
        }
        Ok(GeneratedSecret {
            value: text(&characters),
            mode: Mode::Template,
            entropy_bits: self.entropy_bits(),
        })
    }
}

/// Lit `n}` : un nombre de 1 à [`Template::MAX_LEN`], de trois chiffres au plus.
fn read_repeat(characters: &mut impl Iterator<Item = (char, usize)>) -> Option<usize> {
    let mut value = 0usize;
    for digits in 0..=3 {
        match characters.next()?.0 {
            '}' if digits > 0 && (1..=Template::MAX_LEN).contains(&value) => return Some(value),
            c if digits < 3 => value = value * 10 + c.to_digit(10)? as usize,
            _ => return None,
        }
    }
    None
}

/// Les réglages d'un modèle personnalisé.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateOptions {
    /// Le modèle (voir [`Template`]).
    pub pattern: String,
    /// Écarte les caractères faciles à confondre.
    pub exclude_ambiguous: bool,
}

impl Default for TemplateOptions {
    fn default() -> Self {
        TemplateOptions { pattern: "XXXXX-XXXXX-XXXXX-XXXXX".to_owned(), exclude_ambiguous: true }
    }
}

/// Un secret suivant un modèle personnalisé.
pub fn template(options: &TemplateOptions, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    Template::parse(&options.pattern, options.exclude_ambiguous)?.generate(rng)
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::deterministic;
    use proptest::prelude::*;

    fn run(pattern: &str) -> GeneratedSecret {
        Template::parse(pattern, false).unwrap().generate(&mut deterministic("modèle")).unwrap()
    }

    fn problem(pattern: &str) -> (usize, TemplateProblem) {
        match Template::parse(pattern, false) {
            Err(GeneratorError::Template { position, problem }) => (position, problem),
            other => panic!("{pattern:?} : {other:?}"),
        }
    }

    #[test]
    fn exemple_du_contrat() {
        let secret = run("AAA-999-xxxx");
        let parts: Vec<_> = secret.value.expose().split('-').collect();
        assert!(parts[0].len() == 3 && parts[0].bytes().all(|b| b.is_ascii_uppercase()));
        assert!(parts[1].len() == 3 && parts[1].bytes().all(|b| b.is_ascii_digit()));
        assert!(parts[2].len() == 4);
        assert!(parts[2].bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        let bits = 3.0 * 26f64.log2() + 3.0 * 10f64.log2() + 4.0 * 36f64.log2();
        assert!((secret.entropy_bits - bits).abs() < 1e-9);
    }

    #[test]
    fn grammaire() {
        assert_eq!(&run(r"\k\e\y_\{h{8}").value.expose()[..5], "key_{");
        let long = Template::parse("*{256}", false).unwrap();
        assert_eq!(long.length(), 256);
        assert!((long.entropy_bits() - 256.0 * 62f64.log2()).abs() < 1e-9);
        assert_eq!(Template::parse("9", true).unwrap().entropy_bits(), 3.0);
        assert_eq!(Template::parse("h", true).unwrap().entropy_bits(), 4.0);
        let any = run("?{200}#{50}");
        assert!(any.value.expose().chars().all(|c| CharacterClass::of(c).is_some()));
    }

    #[test]
    fn modeles_refuses() {
        use TemplateProblem::*;
        for (pattern, expected) in [
            ("", (1, NothingRandom)),
            (r"---\A", (1, NothingRandom)),
            ("AA-b", (4, UnknownCharacter)),
            ("Aé", (2, UnknownCharacter)),
            ("A\n", (2, UnknownCharacter)),
            ("A}", (2, UnknownCharacter)),
            ("A\\", (2, BadEscape)),
            ("A\\é", (2, BadEscape)),
            ("{3}", (1, BadRepeat)),
            ("A-{3}", (3, BadRepeat)),
            ("A{0}", (2, BadRepeat)),
            ("A{}", (2, BadRepeat)),
            ("A{3", (2, BadRepeat)),
            ("A{257}", (2, BadRepeat)),
            ("A{0003}", (2, BadRepeat)),
            ("A{2}{2}", (5, BadRepeat)),
            ("A{200}9{57}", (8, TooLong)),
        ] {
            assert_eq!(problem(pattern), expected, "{pattern:?}");
        }
        assert_eq!(problem(&"A".repeat(257)), (257, TooLong));
        assert_eq!(problem(&"-".repeat(10_000)), (257, TooLong));
    }

    #[test]
    fn message_en_francais() {
        let error = Template::parse("A{0}", false).unwrap_err().to_string();
        assert_eq!(
            error,
            "modèle invalide (caractère 2) : répétition invalide : {n} après un caractère aléatoire, n de 1 à 256"
        );
    }

    proptest! {
        #[test]
        fn jamais_de_panique(pattern in "[Aa9xXh*#?{}0-9\\\\ é-]{0,40}|.{0,300}", exclude in any::<bool>()) {
            if let Ok(template) = Template::parse(&pattern, exclude) {
                let secret = template.generate(&mut deterministic("p")).unwrap();
                prop_assert_eq!(secret.value.expose().chars().count(), template.length());
                prop_assert!(template.length() <= Template::MAX_LEN);
                prop_assert!(secret.entropy_bits > 0.0);
            }
        }
    }
}
