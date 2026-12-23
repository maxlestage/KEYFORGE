use super::{BOM, Content, Dotenv, Ending, Entry, Issue, IssueKind, Line, is_valid_key, is_valid_value};
use crate::{DeveloperError, Result};
use keyforge_domain::SecretString;
use std::collections::HashMap;

/// Ce qui ne compte pas autour d'un nom ou d'une valeur. Le retour chariot en fait partie :
/// il peut rester seul en fin de fichier.
const BLANK: [char; 3] = [' ', '\t', '\r'];

pub(super) fn parse(text: &str) -> Result<Dotenv> {
    if text.len() > Dotenv::MAX_LEN || text.bytes().filter(|&b| b == b'\n').count() >= Dotenv::MAX_LINES {
        return Err(DeveloperError::TooLarge);
    }
    let without_bom = text.strip_prefix(BOM);
    let mut file = Dotenv { bom: without_bom.is_some(), ..Dotenv::default() };
    let mut rest = without_bom.unwrap_or(text);
    let mut number = 1usize;
    let mut first_lines: HashMap<String, usize> = HashMap::new();
    while !rest.is_empty() {
        let (line, ending, next) = split_line(rest);
        let (content, ending, next) = if is_blank_or_comment(line_start(line)) {
            (Content::Verbatim(line.into()), ending, next)
        } else {
            match read_variable(rest, line) {
                Ok((entry, tail)) => {
                    let (_, ending, next) = split_line(tail);
                    if let Some(&first_line) = first_lines.get(&entry.key) {
                        let kind = IssueKind::DuplicateKey { key: entry.key.clone(), first_line };
                        file.issues.push(Issue { line: number, kind });
                    } else {
                        first_lines.insert(entry.key.clone(), number);
                    }
                    (Content::Variable(entry), ending, next)
                }
                // Reprendre à la ligne suivante, même si un guillemet ouvert allait plus
                // loin : c'est le plus souvent lui, l'erreur.
                Err(kind) => {
                    file.issues.push(Issue { line: number, kind });
                    (Content::Verbatim(line.into()), ending, next)
                }
            }
        };
        file.lines.push(Line { content, ending });
        // Une valeur peut tenir sur plusieurs lignes.
        let consumed = rest.len() - next.len();
        number += rest.bytes().take(consumed).filter(|&b| b == b'\n').count();
        rest = next;
    }
    Ok(file)
}

/// La première ligne, sa fin, et ce qui suit.
fn split_line(text: &str) -> (&str, Ending, &str) {
    match text.split_once('\n') {
        None => (text, Ending::None, ""),
        Some((line, next)) => match line.strip_suffix('\r') {
            Some(line) => (line, Ending::CrLf, next),
            None => (line, Ending::Lf, next),
        },
    }
}

/// La ligne sans son retrait. Des fichiers mis bout à bout gardent chacun sa marque d'ordre des
/// octets : elle ne fait pas partie du nom, sinon la variable, ignorée ici, réapparaîtrait le
/// jour où sa ligne deviendrait la première.
fn line_start(line: &str) -> &str {
    line.trim_start_matches(|c| BLANK.contains(&c) || c == BOM)
}

fn is_blank_or_comment(line: &str) -> bool {
    let text = line.trim_start_matches(BLANK);
    text.is_empty() || text.starts_with('#')
}

/// Lit la variable au début de `source`, dont `line` est la première ligne. Rend aussi ce
/// qui suit la variable, à partir de sa fin de ligne.
fn read_variable<'a>(source: &'a str, line: &'a str) -> core::result::Result<(Entry, &'a str), IssueKind> {
    let declaration = line_start(line);
    let (exported, declaration) = strip_export(declaration);
    let (name, value) = declaration.split_once('=').ok_or(IssueKind::MissingEquals)?;
    let key = name.trim_end_matches(BLANK);
    if !is_valid_key(key) {
        return Err(IssueKind::InvalidKey);
    }
    // Ce qui suit le « = », lignes suivantes comprises.
    let equals = line.len() - value.len();
    let (before_value, after_equals) = source.split_at_checked(equals).ok_or(IssueKind::MissingEquals)?;
    let start = after_equals.trim_start_matches(BLANK);
    let quoted = match start.chars().next() {
        Some(quote @ ('"' | '\'')) => Some(quote),
        _ => None,
    };

    let (raw, value, tail) = match quoted {
        Some(quote) => {
            let body = start.strip_prefix(quote).unwrap_or(start);
            let (raw, tail) = closing_quote(body, quote)
                .and_then(|end| body.split_at_checked(end))
                .ok_or(IssueKind::UnterminatedQuote)?;
            let value = if quote == '"' { unescape(raw) } else { unfold(raw) };
            // La valeur telle qu'écrite, avec ses deux guillemets.
            let encoded = start.split_at_checked(raw.len() + 2).map_or(start, |(encoded, _)| encoded);
            (encoded, value, tail.strip_prefix(quote).unwrap_or(tail))
        }
        None => {
            let raw = unquoted(value);
            let tail = start.strip_prefix(raw).unwrap_or(start);
            (raw, raw.into(), tail)
        }
    };
    if !is_valid_value(value.expose()) {
        return Err(IssueKind::InvalidValue);
    }
    // Sans valeur, les espaces vont avec le commentaire : `NOM=␣# note` garde son espace
    // quand une valeur est donnée.
    let (blanks, raw, tail) = if raw.is_empty() {
        ("", "", after_equals)
    } else {
        let blanks = after_equals.len() - start.len();
        (after_equals.split_at_checked(blanks).map_or("", |(blanks, _)| blanks), raw, tail)
    };
    let (after, ..) = split_line(tail);
    if !is_blank_or_comment(after) {
        return Err(IssueKind::TextAfterQuote);
    }
    let end = tail.split_at_checked(after.len()).map_or("", |(_, end)| end);
    let entry = Entry {
        key: key.to_owned(),
        value,
        exported,
        before: [before_value, blanks].concat(),
        encoded: raw.into(),
        after: after.into(),
    };
    Ok((entry, end))
}

/// `export NOM=…` ; mais `export=…` définit une variable nommée `export`.
fn strip_export(declaration: &str) -> (bool, &str) {
    let name = declaration.strip_prefix("export").and_then(|rest| {
        let name = rest.trim_start_matches(BLANK);
        (name.len() < rest.len() && !name.starts_with('=')).then_some(name)
    });
    name.map_or((false, declaration), |name| (true, name))
}

/// La valeur sans guillemets d'une ligne : jusqu'au commentaire, sans espaces autour.
fn unquoted(text: &str) -> &str {
    let mut after_blank = false;
    let end = text
        .char_indices()
        .find(|&(_, c)| {
            let comment = c == '#' && after_blank;
            after_blank = BLANK.contains(&c);
            comment
        })
        .map_or(text.len(), |(index, _)| index);
    text.split_at_checked(end).map_or(text, |(value, _)| value).trim_matches(BLANK)
}

/// La position du guillemet fermant. Entre guillemets doubles, `\"` n'en est pas un.
fn closing_quote(body: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    body.char_indices()
        .find(|&(_, c)| {
            let closes = c == quote && !escaped;
            escaped = quote == '"' && c == '\\' && !escaped;
            closes
        })
        .map(|(index, _)| index)
}

/// Une valeur littérale : seules les fins de ligne CRLF deviennent `\n`.
fn unfold(raw: &str) -> SecretString {
    let mut out = String::with_capacity(raw.len());
    for (i, part) in raw.split("\r\n").enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(part);
    }
    SecretString::new(out)
}

/// Une valeur entre guillemets doubles, échappements interprétés.
fn unescape(raw: &str) -> SecretString {
    // Le résultat n'est jamais plus long : pas d'agrandissement.
    let mut out = String::with_capacity(raw.len());
    let mut characters = raw.chars().peekable();
    while let Some(c) = characters.next() {
        match (c, characters.peek()) {
            ('\r', Some('\n')) => {}
            ('\\', Some(&next)) => {
                let value = match next {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '\\' | '"' | '$' | '`' => next,
                    // Inconnu : le « \ » reste, et le caractère suivant est lu normalement.
                    _ => {
                        out.push('\\');
                        continue;
                    }
                };
                out.push(value);
                characters.next();
            }
            _ => out.push(c),
        }
    }
    SecretString::new(out)
}
