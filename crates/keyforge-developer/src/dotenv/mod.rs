//! Lecture et écriture des fichiers `.env`.
//!
//! Aucune norme ne définit ce format. Les règles suivies ici sont celles que partagent le
//! shell, Docker Compose et les bibliothèques dotenv :
//!
//! - une ligne : `NOM=valeur`, `export NOM=valeur`, un commentaire (`# …`) ou rien. Des
//!   espaces autour du nom et du `=` sont tolérés à la lecture ;
//! - **sans guillemets** : la valeur va jusqu'à la fin de la ligne, espaces de fin
//!   retirés. Un `#` précédé d'une espace ouvre un commentaire ; collé au texte, il fait
//!   partie de la valeur (`COULEUR=#fff`). Aucun échappement ;
//! - **`'…'`** : tout est littéral, retours à la ligne compris ;
//! - **`"…"`** : retours à la ligne permis ; `\n`, `\r`, `\t`, `\\`, `\"`, `\$` et `` \` ``
//!   sont interprétés, les autres `\` sont gardés ;
//! - `$NOM` et `${NOM}` ne sont **pas** remplacés : la valeur lue est celle qui est écrite ;
//! - si un nom revient, la dernière valeur l'emporte ; chaque doublon est signalé.
//!
//! Un BOM et les fins de ligne CRLF sont acceptés et conservés. Dans une valeur sur
//! plusieurs lignes, une fin de ligne CRLF se lit `\n`.
//!
//! Le texte d'origine est gardé ligne par ligne : relire puis réécrire un fichier rend les
//! mêmes octets, et changer une variable ne touche que sa valeur.

mod parse;
mod write;

use crate::{DeveloperError, Result};
use keyforge_domain::{Limits, SecretString};
use std::collections::BTreeMap;

const BOM: char = '\u{feff}';

/// Un fichier `.env`. Tout son texte est traité comme secret, commentaires compris (on y
/// trouve souvent d'anciennes clés).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dotenv {
    bom: bool,
    lines: Vec<Line>,
    issues: Vec<Issue>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    content: Content,
    ending: Ending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Content {
    /// Une ligne vide, un commentaire ou une ligne invalide : gardé tel quel.
    Verbatim(SecretString),
    Variable(Entry),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// La dernière ligne, sans retour à la ligne.
    None,
    Lf,
    CrLf,
}

impl Ending {
    fn text(self) -> &'static str {
        match self {
            Ending::None => "",
            Ending::Lf => "\n",
            Ending::CrLf => "\r\n",
        }
    }
}

/// Une variable d'un fichier `.env`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    key: String,
    value: SecretString,
    exported: bool,
    /// Le texte avant la valeur : retrait, `export`, nom, `=`.
    before: String,
    /// La valeur telle qu'écrite, guillemets compris.
    encoded: SecretString,
    /// Le texte après la valeur : espaces et commentaire.
    after: SecretString,
}

impl Entry {
    /// Le nom.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// La valeur, guillemets et échappements interprétés.
    pub fn value(&self) -> &SecretString {
        &self.value
    }

    /// Vrai si la ligne commence par `export`.
    pub fn is_exported(&self) -> bool {
        self.exported
    }
}

/// Un problème trouvé à la lecture. Ne cite jamais le texte de la ligne : une ligne mal
/// formée est souvent un secret mal collé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// Le numéro de la ligne, à partir de 1.
    pub line: usize,
    /// Le problème.
    pub kind: IssueKind,
}

/// Le genre d'un problème. Sauf [`IssueKind::DuplicateKey`], la ligne est ignorée (mais
/// conservée à la réécriture).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IssueKind {
    /// Pas de `=`.
    #[error("ligne sans « = »")]
    MissingEquals,
    /// Un nom refusé ([`is_valid_key`]).
    #[error("nom de variable invalide")]
    InvalidKey,
    /// Un guillemet ouvert et jamais refermé.
    #[error("guillemet non refermé")]
    UnterminatedQuote,
    /// Du texte entre le guillemet fermant et la fin de la ligne.
    #[error("texte inattendu après le guillemet fermant")]
    TextAfterQuote,
    /// Une valeur trop longue, ou contenant un caractère nul.
    #[error("valeur trop longue, ou contenant un caractère nul")]
    InvalidValue,
    /// Un nom déjà défini plus haut : c'est la dernière valeur qui compte.
    #[error("variable {key} déjà définie à la ligne {first_line}")]
    DuplicateKey {
        /// Le nom.
        key: String,
        /// La ligne de la première définition.
        first_line: usize,
    },
}

/// Vrai pour un nom de variable portable : lettres ASCII, chiffres et `_`, sans chiffre au
/// début.
pub fn is_valid_key(key: &str) -> bool {
    key.len() <= Limits::NAME
        && !key.starts_with(|c: char| c.is_ascii_digit())
        && !key.is_empty()
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_valid_value(value: &str) -> bool {
    value.len() <= Limits::SECRET && !value.contains('\0')
}

impl Dotenv {
    /// La taille maximale d'un fichier, en octets.
    pub const MAX_LEN: usize = Limits::NOTE;
    /// Le nombre maximal de lignes.
    pub const MAX_LINES: usize = 10_000;

    /// Un fichier vide.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lit un fichier. Une ligne invalide n'arrête pas la lecture : elle est signalée dans
    /// [`Dotenv::issues`].
    pub fn parse(text: &str) -> Result<Self> {
        parse::parse(text)
    }

    /// Lit les octets d'un fichier, qui doit être en UTF-8.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > Self::MAX_LEN {
            return Err(DeveloperError::TooLarge);
        }
        Self::parse(core::str::from_utf8(bytes).map_err(|_| DeveloperError::NotUtf8)?)
    }

    /// Les problèmes trouvés à la lecture, dans l'ordre des lignes.
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    /// Les définitions, dans l'ordre du fichier, doublons compris.
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.lines.iter().filter_map(|line| match &line.content {
            Content::Variable(entry) => Some(entry),
            Content::Verbatim(_) => None,
        })
    }

    /// La valeur d'une variable : la dernière définie si le nom revient.
    pub fn get(&self, key: &str) -> Option<&SecretString> {
        self.entries().rev().find(|entry| entry.key == key).map(Entry::value)
    }

    /// Les variables et leur valeur effective, triées par nom.
    pub fn variables(&self) -> BTreeMap<&str, &SecretString> {
        // Un doublon remplace le précédent : le dernier l'emporte.
        self.entries().map(|entry| (entry.key.as_str(), &entry.value)).collect()
    }

    /// Change une variable, ou l'ajoute à la fin. Une ligne existante garde sa place, son
    /// `export` et son commentaire ; si le nom revient, c'est la dernière, celle qui
    /// compte, qui change.
    ///
    /// [`DeveloperError::BrokenQuote`] : le guillemet mal fermé d'une ligne ignorée se
    /// refermerait sur la nouvelle valeur. Rien n'est alors changé.
    pub fn set(&mut self, key: &str, value: SecretString) -> Result<()> {
        if !is_valid_key(key) {
            return Err(DeveloperError::InvalidKey);
        }
        if !is_valid_value(value.expose()) {
            return Err(DeveloperError::InvalidValue);
        }
        self.edit(|file| file.replace_or_push(key, value))
    }

    fn replace_or_push(&mut self, key: &str, value: SecretString) -> Result<()> {
        let existing = self.lines.iter_mut().rev().find_map(|line| match &mut line.content {
            Content::Variable(entry) if entry.key == key => Some(entry),
            _ => None,
        });
        if let Some(entry) = existing {
            entry.encoded = write::encode(value.expose());
            entry.value = value;
            if entry.after.expose().starts_with('#') {
                // Collé à une valeur sans guillemets, le commentaire en ferait partie.
                entry.after = write::join(&[" ", entry.after.expose()]);
            }
            return Ok(());
        }
        let encoded = write::encode(value.expose());
        self.push(Content::Variable(Entry {
            key: key.to_owned(),
            value,
            exported: false,
            before: format!("{key}="),
            encoded,
            after: SecretString::default(),
        }))
    }

    /// Retire toutes les définitions d'une variable. Rend vrai s'il y en avait. Échoue sans
    /// rien changer dans le même cas que [`Dotenv::set`].
    pub fn remove(&mut self, key: &str) -> Result<bool> {
        self.edit(|file| {
            let before = file.lines.len();
            file.lines.retain(|line| !matches!(&line.content, Content::Variable(entry) if entry.key == key));
            Ok(file.lines.len() != before)
        })
    }

    /// Ajoute un commentaire à la fin, une ligne `# …` par ligne de `text`. Échoue sans
    /// rien changer dans le même cas que [`Dotenv::set`].
    pub fn push_comment(&mut self, text: &str) -> Result<()> {
        self.edit(|file| {
            // Un retour chariot seul est aussi coupé : aucun lecteur ne doit voir une
            // variable dans un commentaire.
            for line in text.split(['\n', '\r']) {
                file.push(Content::Verbatim(write::join(&["# ", line])))?;
            }
            Ok(())
        })
    }

    /// Le texte du fichier. Un fichier relu sans changement rend exactement le même texte.
    pub fn render(&self) -> SecretString {
        write::render(self)
    }

    /// Fait un changement, et garantit que le fichier se relira comme il est en mémoire.
    ///
    /// Seule une ligne au guillemet mal fermé peut en décider autrement : ignorée à la
    /// lecture, elle devient une valeur sur plusieurs lignes si la suite du fichier la
    /// referme (`A='oubli` puis `B='#x'` : B disparaît dans A). Il faut alors relire. Sans
    /// une telle ligne, chaque ligne se lit seule et rien n'est à vérifier.
    fn edit<T>(&mut self, change: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        use IssueKind::{InvalidValue, TextAfterQuote, UnterminatedQuote};
        let is_open = |issue: &Issue| matches!(issue.kind, UnterminatedQuote | TextAfterQuote | InvalidValue);
        if !self.issues.iter().any(is_open) {
            return change(self);
        }
        let mut changed = self.clone();
        let out = change(&mut changed)?;
        let read = Self::parse(changed.render().expose())?;
        let same =
            read.entries().map(|e| (&e.key, &e.value)).eq(changed.entries().map(|e| (&e.key, &e.value)));
        if !same {
            return Err(DeveloperError::BrokenQuote);
        }
        *self = changed;
        Ok(out)
    }

    fn push(&mut self, content: Content) -> Result<()> {
        if self.lines.len() >= Self::MAX_LINES {
            return Err(DeveloperError::TooLarge);
        }
        // Les fins de ligne suivent celles du fichier.
        let ending = match self.lines.first().map(|line| line.ending) {
            Some(Ending::CrLf) => Ending::CrLf,
            _ => Ending::Lf,
        };
        if let Some(last) = self.lines.last_mut()
            && last.ending == Ending::None
        {
            last.ending = ending;
        }
        self.lines.push(Line { content, ending });
        Ok(())
    }
}

#[cfg(test)]
mod tests;
