use super::{BOM, Content, Dotenv};
use keyforge_domain::SecretString;

/// Assemble des morceaux dans une zone réservée d'un coup : un agrandissement laisserait
/// une copie non effacée.
pub(super) fn join(parts: &[&str]) -> SecretString {
    let mut out = String::with_capacity(parts.iter().map(|part| part.len()).sum());
    out.extend(parts.iter().copied());
    SecretString::new(out)
}

/// Écrit une valeur de la façon que le plus d'outils relisent à l'identique :
/// telle quelle si rien n'y est spécial ; entre guillemets simples (tout y est littéral) ;
/// sinon, retour à la ligne ou guillemet simple, entre guillemets doubles échappés.
///
/// Un retour à la ligne s'écrit `\n`, comme le font les fichiers de clés PEM : Docker Compose
/// et les bibliothèques dotenv le relisent, mais un shell (`source .env`) garderait le `\n`.
pub(super) fn encode(value: &str) -> SecretString {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_-./:@%+,=".contains(&b);
    if value.bytes().all(plain) {
        return value.into();
    }
    if !value.contains(['\'', '\n', '\r']) {
        return join(&["'", value, "'"]);
    }
    let mut out = String::with_capacity(value.len().saturating_mul(2).saturating_add(2));
    out.push('"');
    for c in value.chars() {
        let escaped = match c {
            '\n' => 'n',
            '\r' => 'r',
            // `$` et « ` » : un shell les interpréterait.
            '\\' | '"' | '$' | '`' => c,
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push('\\');
        out.push(escaped);
    }
    out.push('"');
    SecretString::new(out)
}

pub(super) fn render(file: &Dotenv) -> SecretString {
    let mut bom = [0u8; 4];
    let mut parts: Vec<&str> = Vec::with_capacity(file.lines.len() * 4 + 1);
    if file.bom {
        parts.push(BOM.encode_utf8(&mut bom));
    }
    for line in &file.lines {
        match &line.content {
            Content::Verbatim(text) => parts.push(text.expose()),
            Content::Variable(entry) => {
                parts.extend([entry.before.as_str(), entry.encoded.expose(), entry.after.expose()]);
            }
        }
        parts.push(line.ending.text());
    }
    join(&parts)
}
