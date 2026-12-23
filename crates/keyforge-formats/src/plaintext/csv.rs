//! L'export CSV, aux colonnes de l'app Mots de passe d'Apple.

use crate::flatten::flatten;
use crate::wipe::SecretWriter;
use keyforge_domain::{Id, Item, SecretString};

/// Un export CSV **en clair**.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaintextCsv {
    /// Le fichier, en UTF-8.
    pub text: SecretString,
    /// Les entrées dont une partie (autres sites, champs, étiquettes, cartes, clés…) est
    /// écrite dans la colonne des notes, faute de colonne.
    pub flattened: Vec<Id>,
    /// Les entrées dont une cellule commence par `=`, `+`, `-`, `@`, une tabulation ou un
    /// retour chariot. Un tableur peut l'exécuter comme une formule.
    ///
    /// Les données sont écrites **telles quelles** : l'usage de les préfixer d'une
    /// apostrophe changerait des mots de passe, qui ne marcheraient plus une fois importés
    /// ailleurs. L'app prévient donc : ce fichier est fait pour un gestionnaire de mots de
    /// passe, pas pour un tableur.
    pub formula_like: Vec<Id>,
}

/// Écrit les entrées **en clair**, au format CSV de l'app Mots de passe d'Apple
/// (`Title,URL,Username,Password,Notes,OTPAuth`), que tous les gestionnaires savent lire.
/// Toutes les entrées reçues sont écrites, y compris archivées ou à la corbeille : à
/// l'appelant de choisir. Le contenu des fichiers joints n'y est pas.
pub fn export_plaintext_csv(items: &[Item]) -> PlaintextCsv {
    let mut out = SecretWriter::default();
    out.push_str("Title,URL,Username,Password,Notes,OTPAuth\n");
    let (mut flattened, mut formula_like) = (Vec::new(), Vec::new());
    for item in items {
        let flat = flatten(item);
        let cells = [
            item.title.as_str(),
            flat.url,
            flat.username,
            flat.password.expose(),
            flat.notes.expose(),
            flat.otp.map_or("", SecretString::expose),
        ];
        for (index, cell) in cells.into_iter().enumerate() {
            if index > 0 {
                out.push_str(",");
            }
            write_cell(&mut out, cell);
        }
        out.push_str("\n");
        if flat.flattened {
            flattened.push(item.id);
        }
        if cells.iter().any(|cell| cell.starts_with(['=', '+', '-', '@', '\t', '\r'])) {
            formula_like.push(item.id);
        }
    }
    PlaintextCsv { text: out.into_secret(), flattened, formula_like }
}

/// Une cellule (RFC 4180) : entre guillemets si besoin, les guillemets doublés.
fn write_cell(out: &mut SecretWriter, cell: &str) {
    if !cell.contains(['"', ',', ';', '\t', '\n', '\r']) && cell.trim().len() == cell.len() {
        return out.push_str(cell);
    }
    out.push_str("\"");
    for (index, part) in cell.split('"').enumerate() {
        if index > 0 {
            out.push_str("\"\"");
        }
        out.push_str(part);
    }
    out.push_str("\"");
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::login;

    #[test]
    fn valeurs_exactes_et_formules_signalees() {
        let vault = Id::random();
        let items = [
            login(vault, "A, \"B\"", "moi", "=1+1", "a.fr"),
            login(vault, "C", "@moi", "a\nb", ""),
            login(vault, "D", "moi", "x-y", ""),
        ];
        let export = export_plaintext_csv(&items);
        assert_eq!(
            export.text.expose(),
            "Title,URL,Username,Password,Notes,OTPAuth\n\"A, \"\"B\"\"\",a.fr,moi,=1+1,,\nC,,@moi,\"a\nb\",,\nD,,moi,x-y,,\n"
        );
        assert_eq!(export.formula_like, [items[0].id, items[1].id]);
        assert!(export.flattened.is_empty());
    }
}
