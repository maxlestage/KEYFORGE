//! Le pliage de texte de la recherche : ni casse, ni accents.

/// Les minuscules latines, grecques et cyrilliques à diacritique, par forme pliée. Tirée des
/// décompositions Unicode, plus les lettres qui n'en ont pas (`œ`, `ø`, `ß`, `ł`…). Une table
/// plutôt qu'une dépendance : c'est tout ce que la recherche demande.
const FOLDED: &[(&str, &str)] = &[
    ("a", "àáâãäåāăąǎǟǡǻȁȃȧḁạảấầẩẫậắằẳẵặ"),
    ("ae", "æǣǽ"),
    ("b", "ƀḃḅḇ"),
    ("c", "çćĉċčḉ"),
    ("d", "ðďđḋḍḏḑḓ"),
    ("dz", "ǆǳ"),
    ("e", "èéêëēĕėęěȅȇȩɇḕḗḙḛḝẹẻẽếềểễệə"),
    ("f", "ƒḟ"),
    ("ff", "ﬀ"),
    ("ffi", "ﬃ"),
    ("ffl", "ﬄ"),
    ("fi", "ﬁ"),
    ("fl", "ﬂ"),
    ("g", "ĝğġģǧǵḡ"),
    ("h", "ĥħȟḣḥḧḩḫẖ"),
    ("i", "ìíîïĩīĭįıǐȉȋḭḯỉịɨ"),
    ("ij", "ĳ"),
    ("j", "ĵǰ"),
    ("k", "ķĸǩḱḳḵ"),
    ("l", "ĺļľŀłḷḹḻḽ"),
    ("lj", "ǉ"),
    ("m", "ḿṁṃ"),
    ("n", "ñńņňŉŋǹṅṇṉṋ"),
    ("nj", "ǌ"),
    ("o", "òóôõöøōŏőơǒǫǭǿȍȏȫȭȯȱṍṏṑṓọỏốồổỗộớờởỡợ"),
    ("oe", "œ"),
    ("p", "ṕṗ"),
    ("r", "ŕŗřȑȓṙṛṝṟ"),
    ("s", "śŝşšſșṡṣṥṧṩẛ"),
    ("ss", "ß"),
    ("t", "ţťŧțṫṭṯṱẗ"),
    ("th", "þ"),
    ("u", "ùúûüũūŭůűųưǔǖǘǚǜȕȗṳṵṷṹṻụủứừửữựʉ"),
    ("v", "ṽṿ"),
    ("w", "ŵẁẃẅẇẉẘ"),
    ("x", "ẋẍ"),
    ("y", "ýÿŷȳẏẙỳỵỷỹ"),
    ("z", "źżžƶẑẓẕ"),
    ("α", "ά"),
    ("ε", "έ"),
    ("η", "ή"),
    ("ι", "ΐίϊ"),
    ("ο", "ό"),
    ("σ", "ς"),
    ("υ", "ΰϋύ"),
    ("ω", "ώ"),
    ("г", "ѓ"),
    ("е", "ѐё"),
    ("и", "ѝй"),
    ("к", "ќ"),
    ("у", "ў"),
    ("і", "ї"),
];

/// Les marques diacritiques combinantes : un texte venu de macOS ou d'iOS peut écrire `é`
/// en deux caractères.
const COMBINING: core::ops::RangeInclusive<char> = '\u{0300}'..='\u{036f}';

/// Le texte sans casse ni accents (`Éléphant` et `ELEPHANT` se plient pareil, `œ` vaut `oe`,
/// `ß` vaut `ss`). Les espaces insécables, apostrophes et tirets typographiques deviennent
/// leur forme simple. Un caractère hors de la table est gardé, en minuscule.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            _ if c.is_ascii() => out.push(c),
            _ if COMBINING.contains(&c) => {}
            '\u{00a0}' | '\u{202f}' | '\u{2009}' => out.push(' '),
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{2010}'..='\u{2014}' => out.push('-'),
            _ => match FOLDED.iter().find(|(_, letters)| letters.contains(c)) {
                Some((folded, _)) => out.push_str(folded),
                None => out.push(c),
            },
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn casse_accents_et_ligatures() {
        for (text, folded) in [
            ("Éléphant", "elephant"),
            ("E\u{301}le\u{301}phant", "elephant"),
            ("ŒUVRE Cœur", "oeuvre coeur"),
            ("Straße STRASSE", "strasse strasse"),
            ("Ærø Łódź Þór", "aero lodz thor"),
            ("İstanbul ışık", "istanbul isik"),
            ("Nguyễn", "nguyen"),
            ("ΆΡΗΣ", "αρησ"),
            ("Ёлка", "елка"),
            ("l\u{2019}été\u{a0}: 5\u{2013}7", "l'ete : 5-7"),
            ("日本 🥦", "日本 🥦"),
        ] {
            assert_eq!(fold(text), folded);
        }
    }

    #[test]
    fn la_table_est_coherente() {
        let mut seen = std::collections::HashSet::new();
        for (folded, letters) in FOLDED {
            assert_eq!(fold(folded), *folded, "forme pliée stable");
            for letter in letters.chars() {
                assert!(seen.insert(letter), "{letter} en double");
                assert!(!letter.is_ascii());
            }
        }
    }

    proptest! {
        #[test]
        fn plier_deux_fois_ne_change_rien(text in any::<String>()) {
            let once = fold(&text);
            prop_assert_eq!(fold(&once), once.clone());
        }
    }
}
