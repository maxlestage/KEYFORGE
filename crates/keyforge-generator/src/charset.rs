/// Les familles de caractères d'un mot de passe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CharacterClass {
    /// Les majuscules.
    Uppercase,
    /// Les minuscules.
    Lowercase,
    /// Les chiffres.
    Digits,
    /// Les symboles.
    Symbols,
}

impl CharacterClass {
    /// Toutes les familles.
    pub const ALL: [CharacterClass; 4] = [
        CharacterClass::Uppercase,
        CharacterClass::Lowercase,
        CharacterClass::Digits,
        CharacterClass::Symbols,
    ];

    /// Les caractères faciles à confondre à la lecture.
    pub const AMBIGUOUS: &'static str = "0Oo1lI|";

    /// Les caractères de la famille, dans un ordre fixe.
    pub fn characters(self) -> &'static str {
        match self {
            CharacterClass::Uppercase => "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
            CharacterClass::Lowercase => "abcdefghijklmnopqrstuvwxyz",
            CharacterClass::Digits => "0123456789",
            CharacterClass::Symbols => "!@#$%^&*()-_=+[]{};:,.?/",
        }
    }

    /// La famille d'un caractère, s'il en a une.
    pub fn of(character: char) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.characters().contains(character))
    }

    /// Les caractères utilisables, sans les ambigus si demandé.
    pub(crate) fn pool(self, exclude_ambiguous: bool) -> Vec<char> {
        pool(&[self], exclude_ambiguous)
    }
}

/// La réunion de plusieurs familles.
pub(crate) fn pool(classes: &[CharacterClass], exclude_ambiguous: bool) -> Vec<char> {
    classes
        .iter()
        .flat_map(|class| class.characters().chars())
        .filter(|c| !exclude_ambiguous || !CharacterClass::AMBIGUOUS.contains(*c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn familles() {
        assert_eq!(pool(&CharacterClass::ALL, false).len(), 26 + 26 + 10 + 24);
        assert_eq!(pool(&CharacterClass::ALL, true).len(), 24 + 24 + 8 + 24);
        assert_eq!(CharacterClass::of('Q'), Some(CharacterClass::Uppercase));
        assert_eq!(CharacterClass::of('?'), Some(CharacterClass::Symbols));
        assert_eq!(CharacterClass::of('é'), None);
        assert_eq!(CharacterClass::of('|'), None);
    }
}
