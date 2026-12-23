/// Le nom donné à un fichier dont le nom d'origine n'est pas utilisable.
const FALLBACK: &str = "document";

/// Un nom de fichier sans danger : le dernier élément d'un chemin, sans caractère de
/// contrôle ni caractère qui inverse le sens de lecture (U+202E et voisins).
///
/// Un nom vient d'une autre app ou d'une sauvegarde ; il sert un jour à créer un fichier à
/// l'export. `../` ne doit alors mener nulle part.
pub fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control() && !is_directional(*c)).collect();
    match clean.trim() {
        "" | "." | ".." => FALLBACK.to_owned(),
        usable => usable.to_owned(),
    }
}

fn is_directional(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn noms_ordinaires_inchanges() {
        for name in ["passeport.pdf", "relevé 2026 (1).pdf", ".env", "日本.txt"] {
            assert_eq!(safe_file_name(name), name);
        }
    }

    #[test]
    fn noms_hostiles() {
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\Users\\a.txt"), "a.txt");
        assert_eq!(safe_file_name("a/.."), "document");
        assert_eq!(safe_file_name("dossier/"), "document");
        assert_eq!(safe_file_name("\0\n"), "document");
        assert_eq!(safe_file_name("facture\u{202E}fdp.exe"), "facturefdp.exe");
    }

    proptest! {
        #[test]
        fn jamais_un_chemin_et_stable(name in ".*") {
            let safe = safe_file_name(&name);
            prop_assert!(!safe.contains(['/', '\\']) && !safe.is_empty() && safe != "..");
            prop_assert_eq!(safe_file_name(&safe), safe);
        }
    }
}
