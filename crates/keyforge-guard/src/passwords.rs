//! Les mots de passe entre eux et chacun pour soi. Rien ici ne sort de la fonction qui
//! compare : ni mot de passe, ni base, ni empreinte.

use crate::{Finding, FindingKind, Severity, Subject};
use keyforge_domain::{Item, Payload};
use zeroize::Zeroizing;

/// En dessous, un mot de passe est très faible (mêmes niveaux que le générateur).
pub const VERY_WEAK_BITS: f64 = 28.0;
/// En dessous, un mot de passe est faible.
pub const WEAK_BITS: f64 = 36.0;

/// Une racine plus courte se retrouve par hasard dans des mots de passe sans rapport.
const MIN_BASE: usize = 4;

/// Le mot de passe d'une entrée, si elle en a un.
pub(crate) fn password(item: &Item) -> Option<&str> {
    match &item.payload {
        Payload::Login(login) if !login.password.is_empty() => Some(login.password.expose()),
        _ => None,
    }
}

pub(crate) fn weak(items: &[&Item], strength: impl Fn(&str) -> f64, out: &mut Vec<Finding>) {
    for item in items {
        let Some(password) = password(item) else { continue };
        let Some(severity) = weakness(strength(password)) else { continue };
        out.push(Finding {
            kind: FindingKind::WeakPassword,
            severity,
            subjects: vec![Subject::Item(item.id)],
        });
    }
}

/// La gravité d'une robustesse, en bits. `None` : assez solide.
pub(crate) fn weakness(bits: f64) -> Option<Severity> {
    match bits {
        bits if bits >= WEAK_BITS => None,
        bits if bits >= VERY_WEAK_BITS => Some(Severity::High),
        // Y compris une mesure impossible (NaN) : mieux vaut alerter à tort.
        _ => Some(Severity::Critical),
    }
}

/// Les groupes d'entrées qui ont exactement le même mot de passe.
pub(crate) fn reused(items: &[&Item], out: &mut Vec<Finding>) {
    let mut sorted: Vec<(&str, &Item)> = items.iter().filter_map(|i| Some((password(i)?, *i))).collect();
    // Le tri est stable : dans un groupe, les entrées gardent leur ordre.
    sorted.sort_by_key(|(password, _)| *password);
    for group in sorted.chunk_by(|a, b| a.0 == b.0).filter(|g| g.len() > 1) {
        out.push(Finding {
            kind: FindingKind::ReusedPassword,
            severity: Severity::High,
            subjects: group.iter().map(|(_, item)| Subject::Item(item.id)).collect(),
        });
    }
}

/// Les groupes d'entrées dont les mots de passe ont la même racine sans être tous égaux.
pub(crate) fn similar(items: &[&Item], out: &mut Vec<Finding>) {
    let mut sorted: Vec<(Zeroizing<String>, &str, &Item)> = items
        .iter()
        .filter_map(|item| {
            let password = password(item)?;
            Some((base(password)?, password, *item))
        })
        .collect();
    sorted.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    for group in sorted.chunk_by(|a, b| a.0.as_str() == b.0.as_str()) {
        let Some((_, first, _)) = group.first() else { continue };
        if group.iter().any(|(_, password, _)| password != first) {
            out.push(Finding {
                kind: FindingKind::SimilarPassword,
                severity: Severity::Medium,
                subjects: group.iter().map(|(_, _, item)| Subject::Item(item.id)).collect(),
            });
        }
    }
}

/// La racine : en minuscules, sans les chiffres ni la ponctuation de la fin (« Paris2024! »
/// et « paris2025 » ont la même). `None` si elle ne suffit pas à rapprocher deux mots de
/// passe : trop courte, ou moins de la moitié du tout.
fn base(password: &str) -> Option<Zeroizing<String>> {
    let kept = password.trim_end_matches(|c: char| !c.is_alphabetic());
    let count = kept.chars().count();
    if count < MIN_BASE || count * 2 < password.chars().count() {
        return None;
    }
    // Une minuscule peut être plus longue que sa majuscule : la marge évite une
    // réallocation, qui laisserait une copie en mémoire.
    let mut out = Zeroizing::new(String::with_capacity(kept.len() * 2));
    out.extend(kept.chars().flat_map(char::to_lowercase));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::Id;
    use proptest::prelude::*;

    fn items(passwords: &[&str]) -> Vec<Item> {
        let vault = Id::random();
        passwords.iter().map(|p| keyforge_testkit::login(vault, "x", "moi", p, "")).collect()
    }

    /// Les rangs des entrées de chaque constat.
    fn groups(passwords: &[&str], check: fn(&[&Item], &mut Vec<Finding>)) -> Vec<Vec<usize>> {
        let items = items(passwords);
        let mut out = Vec::new();
        check(&items.iter().collect::<Vec<_>>(), &mut out);
        let rank = |s: &Subject| items.iter().position(|i| Subject::Item(i.id) == *s).unwrap();
        let mut groups: Vec<Vec<usize>> = out.iter().map(|f| f.subjects.iter().map(rank).collect()).collect();
        groups.sort();
        groups
    }

    #[test]
    fn reutilisation_exacte() {
        assert_eq!(groups(&["a", "b", "a", "", "", "b", "a", "A"], reused), [vec![0, 2, 6], vec![1, 5]]);
        assert!(groups(&["a", "b"], reused).is_empty());
    }

    #[test]
    fn presque_reutilises() {
        assert_eq!(
            groups(
                &["Paris2024!", "paris2025", "PARIS", "Londres1", "Paris2024!", "Élan#1", "élan"],
                similar
            ),
            [vec![0, 1, 2, 4], vec![5, 6]]
        );
        // Identiques : c'est une réutilisation, pas une ressemblance.
        assert!(groups(&["Paris2024!", "Paris2024!"], similar).is_empty());
        // Racines trop courtes, ou noyées dans des chiffres, ou absentes.
        assert!(groups(&["abc1", "abc2"], similar).is_empty());
        assert!(groups(&["chat839201", "chat120394"], similar).is_empty());
        assert!(groups(&["123456", "1234567"], similar).is_empty());
        // Un chiffre au milieu fait partie de la racine.
        assert!(groups(&["bon1jour", "bon2jour"], similar).is_empty());
    }

    #[test]
    fn faiblesse() {
        let items = items(&["1", "2", "3", "4", ""]);
        let bits = |p: &str| match p {
            "1" => 27.9,
            "2" => 28.0,
            "3" => 36.0,
            "4" => f64::NAN,
            _ => panic!("un mot de passe vide ne se mesure pas"),
        };
        let mut out = Vec::new();
        weak(&items.iter().collect::<Vec<_>>(), bits, &mut out);
        let found: Vec<_> = out.iter().map(|f| (f.subjects[0], f.severity)).collect();
        assert_eq!(
            found,
            [
                (Subject::Item(items[0].id), Severity::Critical),
                (Subject::Item(items[1].id), Severity::High),
                (Subject::Item(items[3].id), Severity::Critical),
            ]
        );
    }

    proptest! {
        #[test]
        fn racine_sans_panique_et_stable(password in ".{0,60}") {
            if let Some(root) = base(&password) {
                let root = root.as_str();
                prop_assert!(root.chars().count() >= MIN_BASE);
            }
        }

        #[test]
        fn suffixe_et_casse_ne_changent_rien(root in "[a-zé]{8,20}", suffix in "[0-9!?.]{0,6}") {
            let changed = format!("{}{suffix}", root.to_uppercase());
            prop_assert_eq!(base(&root), base(&changed));
        }
    }
}
