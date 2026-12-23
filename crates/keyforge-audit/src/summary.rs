use crate::{ALL_KINDS, AuditError, Result, is_repetitive};
use keyforge_domain::{Event, EventKind, Millis};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Le plus grand décalage horaire accepté (dans les faits, UTC+14).
pub const MAX_UTC_OFFSET_MINUTES: i32 = 14 * 60;

/// Un type d'événement et son nombre d'occurrences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindCount {
    /// Le type.
    pub kind: EventKind,
    /// Combien de fois.
    pub count: u64,
}

/// Une journée du journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaySummary {
    /// Minuit de ce jour, à l'heure locale demandée.
    pub start: Millis,
    /// Le nombre d'événements.
    pub total: u64,
    /// Le détail par type, du plus fréquent au plus rare.
    pub by_kind: Vec<KindCount>,
}

/// Le résumé du journal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// Le nombre d'événements, répétitions comprises.
    pub total: u64,
    /// Le plus ancien.
    pub first: Option<Millis>,
    /// Le plus récent.
    pub last: Option<Millis>,
    /// Le détail par type, du plus fréquent au plus rare.
    pub by_kind: Vec<KindCount>,
    /// Le détail par jour, du plus récent au plus ancien. Un jour sans événement est absent.
    pub by_day: Vec<DaySummary>,
}

/// Combien de fois un événement a eu lieu : son `count` s'il est regroupé, une fois sinon
/// (importer 500 entrées est un seul import).
pub fn occurrences(event: &Event) -> u64 {
    if is_repetitive(event.kind) { event.count.unwrap_or(1).max(1) } else { 1 }
}

/// Résume des événements par type et par jour. Accepte aussi bien le journal que le
/// résultat de [`crate::filter`].
///
/// `utc_offset_minutes` : le décalage de l'heure locale, pour que « aujourd'hui » soit
/// celui de l'utilisateur.
pub fn summarize<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    utc_offset_minutes: i32,
) -> Result<Summary> {
    if !(-MAX_UTC_OFFSET_MINUTES..=MAX_UTC_OFFSET_MINUTES).contains(&utc_offset_minutes) {
        return Err(AuditError::InvalidOffset);
    }
    let mut summary = Summary::default();
    let mut all = HashMap::new();
    let mut days: BTreeMap<Millis, HashMap<EventKind, u64>> = BTreeMap::new();
    for event in events {
        let count = occurrences(event);
        let day = days.entry(day_start(event.at, utc_offset_minutes)).or_default();
        for counts in [&mut all, day] {
            let total: &mut u64 = counts.entry(event.kind).or_default();
            *total = total.saturating_add(count);
        }
        summary.first = Some(summary.first.map_or(event.at, |f| f.min(event.at)));
        summary.last = Some(summary.last.map_or(event.at, |l| l.max(event.at)));
    }
    summary.by_kind = ranked(&all);
    summary.total = total(&summary.by_kind);
    summary.by_day = days
        .into_iter()
        .rev()
        .map(|(start, counts)| {
            let by_kind = ranked(&counts);
            DaySummary { start, total: total(&by_kind), by_kind }
        })
        .collect();
    Ok(summary)
}

/// Minuit local du jour qui contient `at`. Pour le tout premier jour de l'époque Unix,
/// minuit local peut tomber avant zéro : il est ramené à zéro.
fn day_start(at: Millis, utc_offset_minutes: i32) -> Millis {
    let offset = i128::from(utc_offset_minutes) * 60_000;
    let day = i128::from(Millis::DAY);
    let local = i128::from(at.0) + offset;
    let start = local.div_euclid(day) * day - offset;
    Millis(u64::try_from(start.max(0)).unwrap_or(u64::MAX))
}

fn total(counts: &[KindCount]) -> u64 {
    counts.iter().fold(0, |sum, k| sum.saturating_add(k.count))
}

/// Du plus fréquent au plus rare ; à égalité, dans l'ordre d'affichage.
fn ranked(counts: &HashMap<EventKind, u64>) -> Vec<KindCount> {
    let mut out: Vec<KindCount> = ALL_KINDS
        .iter()
        .filter_map(|kind| counts.get(kind).map(|count| KindCount { kind: *kind, count: *count }))
        .collect();
    out.sort_by_key(|k| core::cmp::Reverse(k.count));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record;
    use keyforge_testkit::NOW;
    use proptest::prelude::*;

    #[test]
    fn par_type_et_par_jour() {
        let mut journal = Vec::new();
        for i in 0..3 {
            record(&mut journal, EventKind::SecretAccessed, None, None, Millis(NOW.0 + i));
        }
        record(&mut journal, EventKind::Imported, None, Some(500), NOW);
        record(&mut journal, EventKind::Unlocked, None, None, Millis(NOW.0 - 1));
        let summary = summarize(&journal, 0).unwrap();
        assert_eq!((summary.total, summary.first, summary.last), (5, Some(Millis(NOW.0 - 1)), Some(NOW)));
        // À égalité, l'ordre d'affichage.
        let kinds: Vec<_> = summary.by_kind.iter().map(|k| (k.kind, k.count)).collect();
        assert_eq!(
            kinds,
            [(EventKind::SecretAccessed, 3), (EventKind::Unlocked, 1), (EventKind::Imported, 1)]
        );
        let days: Vec<_> = summary.by_day.iter().map(|d| (d.start, d.total)).collect();
        assert_eq!(days, [(NOW, 4), (Millis(NOW.0 - Millis::DAY), 1)]);
        // À Paris l'hiver, il est déjà une heure du matin : tout tombe le même jour.
        let paris = summarize(&journal, 60).unwrap();
        assert_eq!(paris.by_day.len(), 1);
        assert_eq!(paris.by_day[0].start, Millis(NOW.0 - 3_600_000));
    }

    #[test]
    fn vide_et_bornes() {
        assert_eq!(summarize(&[], 0).unwrap(), Summary::default());
        for offset in [MAX_UTC_OFFSET_MINUTES + 1, i32::MIN, i32::MAX] {
            assert_eq!(summarize(&[], offset), Err(AuditError::InvalidOffset));
        }
        assert_eq!(day_start(Millis(0), 60), Millis(0));
        assert!(day_start(Millis(u64::MAX), -840).0 > u64::MAX - 2 * Millis::DAY);
    }

    proptest! {
        #[test]
        fn chaque_evenement_est_compte_une_fois(
            events in proptest::collection::vec((0usize..ALL_KINDS.len(), any::<u64>(), 0u64..1000), 0..60),
            offset in -840i32..=840,
        ) {
            let mut journal = Vec::new();
            let mut expected = 0;
            for (kind, at, count) in events {
                let event = Event {
                    id: keyforge_domain::Id::random(),
                    at: Millis(at),
                    kind: ALL_KINDS[kind],
                    subject: None,
                    count: Some(count),
                };
                expected += occurrences(&event);
                journal.push(event);
            }
            let summary = summarize(&journal, offset).unwrap();
            prop_assert_eq!(summary.total, expected);
            prop_assert_eq!(summary.by_day.iter().map(|d| d.total).sum::<u64>(), expected);
            prop_assert!(summary.by_day.windows(2).all(|w| w[0].start > w[1].start));
        }
    }
}
