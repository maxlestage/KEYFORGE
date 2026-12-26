//! Le score : 100, moins des retraits que l'utilisateur peut refaire à la main.
//!
//! Chaque constat a un prix fixe, multiplié par le nombre d'éléments, et chaque catégorie un
//! plafond. Les plafonds font 100 en tout : aucune catégorie ne cache les autres, et corriger
//! un constat ne fait jamais baisser le score.

use crate::{Finding, FindingKind, Severity};
use serde::{Deserialize, Serialize};

/// Une famille de constats, qui partagent un plafond de points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Mots de passe et secrets faciles à deviner.
    Strength,
    /// Mots de passe réutilisés ou presque, secrets partagés entre environnements.
    Reuse,
    /// Sauvegardes.
    Backup,
    /// Échéances passées, clés et certificats trop faibles.
    Expiry,
    /// Mots de passe anciens.
    Age,
    /// Sites en `http://`.
    Sites,
    /// Contacts jamais vérifiés.
    Contacts,
}

impl Category {
    /// Toutes les catégories.
    pub const ALL: [Category; 7] = [
        Category::Strength,
        Category::Reuse,
        Category::Backup,
        Category::Expiry,
        Category::Age,
        Category::Sites,
        Category::Contacts,
    ];

    /// Les points que la catégorie peut faire perdre, au plus.
    pub fn cap(self) -> u8 {
        match self {
            Category::Strength => 30,
            Category::Reuse => 25,
            Category::Backup => 20,
            Category::Expiry => 10,
            Category::Age | Category::Sites | Category::Contacts => 5,
        }
    }
}

/// Une ligne du score : ce qui a fait perdre des points, combien, et pourquoi.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deduction {
    /// La catégorie, qui fixe le plafond.
    pub category: Category,
    /// Le constat.
    pub kind: FindingKind,
    /// Sa gravité.
    pub severity: Severity,
    /// Le nombre d'éléments comptés.
    pub count: usize,
    /// Le prix d'un élément.
    pub points_each: u8,
    /// Les points retirés, plafond compris. Toujours au moins 1.
    pub points: u8,
    /// Le calcul, en une phrase.
    pub explanation: String,
}

/// Le score de sécurité.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    /// De 0 à 100 : toujours 100 moins la somme des retraits.
    pub value: u8,
    /// Les retraits.
    pub deductions: Vec<Deduction>,
}

/// La catégorie, le prix d'un élément, et son nom au singulier et au pluriel. `None` : le
/// constat informe, sans rien coûter.
fn price(kind: FindingKind, severity: Severity) -> Option<(Category, u8, &'static str, &'static str)> {
    Some(match (kind, severity) {
        (FindingKind::WeakPassword, Severity::Critical) => {
            (Category::Strength, 10, "mot de passe très faible", "mots de passe très faibles")
        }
        (FindingKind::WeakPassword, _) => {
            (Category::Strength, 6, "mot de passe faible", "mots de passe faibles")
        }
        (FindingKind::ReusedPassword, _) => (
            Category::Reuse,
            5,
            "entrée qui reprend le mot de passe d'une autre",
            "entrées qui reprennent le mot de passe d'une autre",
        ),
        (FindingKind::SimilarPassword, _) => (
            Category::Reuse,
            2,
            "entrée au mot de passe presque identique à un autre",
            "entrées au mot de passe presque identique à un autre",
        ),
        (FindingKind::BackupMissing, _) => (Category::Backup, 20, "sauvegarde complète absente", ""),
        (FindingKind::BackupStale, _) => (Category::Backup, 10, "sauvegarde de plus de 30 jours", ""),
        (FindingKind::BackupUnverified, _) => (Category::Backup, 6, "sauvegarde à vérifier", ""),
        (FindingKind::BackupOutdated, _) => {
            (Category::Backup, 4, "sauvegarde antérieure aux derniers changements", "")
        }
        (FindingKind::CertificateExpired, _) => {
            (Category::Expiry, 3, "certificat expiré", "certificats expirés")
        }
        (FindingKind::IdentityExpired, _) => (Category::Expiry, 3, "identité expirée", "identités expirées"),
        (FindingKind::Expired, _) => (Category::Expiry, 2, "entrée expirée", "entrées expirées"),
        (FindingKind::RotationDue, _) => (Category::Expiry, 2, "clé à renouveler", "clés à renouveler"),
        (FindingKind::OldPassword, _) => {
            (Category::Age, 1, "mot de passe de plus d'un an", "mots de passe de plus d'un an")
        }
        (FindingKind::InsecureSite, _) => {
            (Category::Sites, 1, "entrée avec un site en http://", "entrées avec un site en http://")
        }
        (FindingKind::UnverifiedContact, _) => {
            (Category::Contacts, 1, "contact jamais vérifié", "contacts jamais vérifiés")
        }
        (FindingKind::WeakSecret, Severity::Critical) => {
            (Category::Strength, 10, "secret très facile à deviner", "secrets très faciles à deviner")
        }
        (FindingKind::WeakSecret, _) => {
            (Category::Strength, 6, "secret facile à deviner", "secrets faciles à deviner")
        }
        (FindingKind::SharedSecret, _) => (
            Category::Reuse,
            3,
            "secret repris d'un autre environnement",
            "secrets repris d'un autre environnement",
        ),
        (FindingKind::WeakKey, _) => {
            (Category::Expiry, 3, "clé ou certificat trop faible", "clés ou certificats trop faibles")
        }
        (
            FindingKind::ExpiringSoon
            | FindingKind::MissingSecondFactor
            | FindingKind::NotYetValid
            | FindingKind::RecoveryCodesLow,
            _,
        ) => return None,
    })
}

/// Le nombre d'éléments qu'un constat fait payer.
fn count(finding: &Finding) -> usize {
    match finding.kind {
        // Un mot de passe, un secret a le droit de servir une fois : seules les reprises comptent.
        FindingKind::ReusedPassword | FindingKind::SimilarPassword | FindingKind::SharedSecret => {
            finding.subjects.len().saturating_sub(1)
        }
        _ => 1,
    }
}

fn plural(count: usize) -> &'static str {
    if count > 1 { "s" } else { "" }
}

fn explain(count: usize, names: (&str, &str), each: u8, points: u8, cap: u8) -> String {
    let name = if count > 1 { names.1 } else { names.0 };
    let full = count.saturating_mul(usize::from(each));
    let s = plural(usize::from(points));
    let mut text = format!("{count} {name} : ");
    if count > 1 {
        text += &format!("{each} point{} chacun, soit ", plural(usize::from(each)));
    }
    if full > usize::from(points) {
        text += &format!("{full} points, ramenés à {points} (plafond de la catégorie : {cap}).");
    } else {
        text += &format!("{points} point{s}.");
    }
    text
}

/// Le score de ces constats, une ligne par type de constat et par gravité.
pub(crate) fn score(findings: &[Finding]) -> Score {
    let mut lines: Vec<(FindingKind, Severity, usize)> = Vec::new();
    for finding in findings {
        match lines.iter_mut().find(|line| (line.0, line.1) == (finding.kind, finding.severity)) {
            Some(line) => line.2 = line.2.saturating_add(count(finding)),
            None => lines.push((finding.kind, finding.severity, count(finding))),
        }
    }

    let mut value = 100u8;
    let mut deductions: Vec<Deduction> = Vec::new();
    for category in Category::ALL {
        let mut left = category.cap();
        for &(kind, severity, count) in &lines {
            let Some((own, each, one, many)) = price(kind, severity) else { continue };
            if own != category || count == 0 || left == 0 {
                continue;
            }
            let full = count.saturating_mul(usize::from(each));
            let points = u8::try_from(full).unwrap_or(u8::MAX).min(left);
            left -= points;
            value = value.saturating_sub(points);
            let explanation = explain(count, (one, many), each, points, category.cap());
            deductions.push(Deduction {
                category,
                kind,
                severity,
                count,
                points_each: each,
                points,
                explanation,
            });
        }
    }
    Score { value, deductions }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Subject;
    use keyforge_domain::Id;
    use proptest::prelude::*;

    fn finding(kind: FindingKind, severity: Severity, subjects: usize) -> Finding {
        let subjects = (0..subjects).map(|_| Subject::Item(Id::random())).collect();
        Finding { kind, severity, subjects }
    }

    #[test]
    fn les_plafonds_font_cent() {
        assert_eq!(Category::ALL.iter().map(|c| u32::from(c.cap())).sum::<u32>(), 100);
    }

    #[test]
    fn rien_a_reprocher() {
        assert_eq!(score(&[]), Score { value: 100, deductions: vec![] });
        let advice = [
            finding(FindingKind::MissingSecondFactor, Severity::Advice, 3),
            finding(FindingKind::ExpiringSoon, Severity::Low, 1),
        ];
        assert_eq!(score(&advice).value, 100);
    }

    #[test]
    fn explications_exactes() {
        let mut findings = vec![finding(FindingKind::WeakPassword, Severity::Critical, 1); 2];
        findings.extend(vec![finding(FindingKind::WeakPassword, Severity::High, 1); 3]);
        findings.push(finding(FindingKind::ReusedPassword, Severity::High, 3));
        findings.push(finding(FindingKind::SimilarPassword, Severity::Medium, 2));
        findings.push(finding(FindingKind::BackupUnverified, Severity::Medium, 1));
        findings.push(finding(FindingKind::OldPassword, Severity::Low, 1));
        let score = score(&findings);
        assert_eq!(score.value, 100 - 30 - 12 - 6 - 1);
        assert_eq!(
            score.deductions.iter().map(|d| (d.points, d.explanation.as_str())).collect::<Vec<_>>(),
            [
                (20, "2 mots de passe très faibles : 10 points chacun, soit 20 points."),
                (
                    10,
                    "3 mots de passe faibles : 6 points chacun, soit 18 points, ramenés à 10 (plafond de la catégorie : 30)."
                ),
                (
                    10,
                    "2 entrées qui reprennent le mot de passe d'une autre : 5 points chacun, soit 10 points."
                ),
                (2, "1 entrée au mot de passe presque identique à un autre : 2 points."),
                (6, "1 sauvegarde à vérifier : 6 points."),
                (1, "1 mot de passe de plus d'un an : 1 point."),
            ]
        );
    }

    const KINDS: [(FindingKind, Severity); 23] = [
        (FindingKind::WeakPassword, Severity::Critical),
        (FindingKind::WeakPassword, Severity::High),
        (FindingKind::ReusedPassword, Severity::High),
        (FindingKind::SimilarPassword, Severity::Medium),
        (FindingKind::OldPassword, Severity::Low),
        (FindingKind::Expired, Severity::Medium),
        (FindingKind::ExpiringSoon, Severity::Low),
        (FindingKind::CertificateExpired, Severity::High),
        (FindingKind::IdentityExpired, Severity::High),
        (FindingKind::RotationDue, Severity::Medium),
        (FindingKind::MissingSecondFactor, Severity::Advice),
        (FindingKind::InsecureSite, Severity::Medium),
        (FindingKind::UnverifiedContact, Severity::Low),
        (FindingKind::BackupMissing, Severity::High),
        (FindingKind::BackupStale, Severity::Medium),
        (FindingKind::BackupUnverified, Severity::Medium),
        (FindingKind::BackupOutdated, Severity::Low),
        (FindingKind::WeakSecret, Severity::Critical),
        (FindingKind::WeakSecret, Severity::High),
        (FindingKind::SharedSecret, Severity::Medium),
        (FindingKind::WeakKey, Severity::High),
        (FindingKind::NotYetValid, Severity::Advice),
        (FindingKind::RecoveryCodesLow, Severity::Advice),
    ];

    #[test]
    fn le_pire_coffre_vaut_zero() {
        let findings: Vec<_> =
            KINDS.iter().flat_map(|&(kind, severity)| vec![finding(kind, severity, 9); 20]).collect();
        assert_eq!(score(&findings).value, 0);
    }

    proptest! {
        #[test]
        fn chaque_point_est_explique(picks in proptest::collection::vec((0..KINDS.len(), 1usize..6), 0..40)) {
            let findings: Vec<_> =
                picks.iter().map(|&(i, n)| finding(KINDS[i].0, KINDS[i].1, n)).collect();
            let result = score(&findings);
            let lost: u32 = result.deductions.iter().map(|d| u32::from(d.points)).sum();
            prop_assert_eq!(u32::from(result.value) + lost, 100);
            for category in Category::ALL {
                let lost: u32 = result
                    .deductions
                    .iter()
                    .filter(|d| d.category == category)
                    .map(|d| u32::from(d.points))
                    .sum();
                prop_assert!(lost <= u32::from(category.cap()));
            }
            prop_assert!(result.deductions.iter().all(|d| d.points > 0 && !d.explanation.is_empty()));
            // Corriger un constat ne fait jamais baisser le score.
            for i in 0..findings.len() {
                let mut fixed = findings.clone();
                fixed.remove(i);
                prop_assert!(score(&fixed).value >= result.value);
            }
        }
    }
}
