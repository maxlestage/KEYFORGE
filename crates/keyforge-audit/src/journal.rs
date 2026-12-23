use crate::is_repetitive;
use keyforge_domain::{Event, EventKind, Id, Millis};
use std::collections::HashSet;

/// Le nombre d'événements gardés.
pub const MAX_EVENTS: usize = 2_000;

/// L'âge maximal d'un événement, en jours.
pub const MAX_AGE_DAYS: u64 = 365;

/// Pendant combien de temps les répétitions d'un événement s'ajoutent au premier.
pub const GROUP_WINDOW_MS: u64 = 60_000;

/// Ce que l'appelant doit écrire, en une transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// L'événement à écrire : neuf, ou celui d'avant avec son compte augmenté (il garde
    /// alors son identifiant, et le remplace).
    pub written: Event,
    /// Les événements à effacer : trop vieux ou de trop.
    pub removed: Vec<Id>,
}

/// Ajoute un événement au journal, puis le borne.
///
/// Un événement répétitif ([`is_repetitive`]) sur le même sujet, dans la minute qui suit le
/// premier, ne crée pas de ligne : il augmente son `count`. La minute court depuis le
/// premier, pour qu'une suite ininterrompue ne devienne pas une seule ligne sans fin.
///
/// `count` : une quantité, si elle a un sens (entrées importées…) ; `None` sinon.
pub fn record(
    journal: &mut Vec<Event>,
    kind: EventKind,
    subject: Option<Id>,
    count: Option<u64>,
    now: Millis,
) -> Change {
    let written = match journal.iter_mut().rev().find(|e| groups_with(e, kind, subject, now)) {
        Some(event) => {
            event.count = Some(event.count.unwrap_or(1).saturating_add(count.unwrap_or(1)));
            event.clone()
        }
        None => {
            let event = Event { id: Id::random(), at: now, kind, subject, count };
            journal.push(event.clone());
            event
        }
    };
    let removed = bound(journal, now, Some(written.id));
    Change { written, removed }
}

fn groups_with(event: &Event, kind: EventKind, subject: Option<Id>, now: Millis) -> bool {
    is_repetitive(kind)
        && event.kind == kind
        && event.subject == subject
        && event.at <= now
        && now.since(event.at) < GROUP_WINDOW_MS
}

/// Retire les événements de plus de [`MAX_AGE_DAYS`] jours, puis ceux au-delà de
/// [`MAX_EVENTS`] : d'abord les lignes datées du futur (écrites pendant que l'horloge était en
/// avance, elles ne vieilliraient jamais et chasseraient les vraies), puis les plus anciennes.
/// Rend les identifiants à effacer de la base.
pub fn trim(journal: &mut Vec<Event>, now: Millis) -> Vec<Id> {
    bound(journal, now, None)
}

/// [`trim`], sans jamais retirer `keep` : la ligne qui vient d'être écrite.
fn bound(journal: &mut Vec<Event>, now: Millis, keep: Option<Id>) -> Vec<Id> {
    let mut removed = Vec::new();
    let mut drop_if = |journal: &mut Vec<Event>, old: &dyn Fn(&Event) -> bool| {
        journal.retain(|e| {
            let drop = keep != Some(e.id) && old(e);
            if drop {
                removed.push(e.id);
            }
            !drop
        });
    };
    drop_if(journal, &|e| now.since(e.at) > MAX_AGE_DAYS * Millis::DAY);
    if let Some(extra) = journal.len().checked_sub(MAX_EVENTS).filter(|n| *n > 0) {
        let mut order: Vec<(bool, u64, Id)> = journal
            .iter()
            .filter(|e| keep != Some(e.id))
            .map(|e| if e.at > now { (false, u64::MAX - e.at.0, e.id) } else { (true, e.at.0, e.id) })
            .collect();
        order.sort_unstable();
        let extra: HashSet<Id> = order.into_iter().take(extra).map(|(_, _, id)| id).collect();
        drop_if(journal, &|e| extra.contains(&e.id));
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn regroupe_dans_la_minute() {
        let mut journal = Vec::new();
        let (a, b) = (Some(Id::random()), Some(Id::random()));
        let first = record(&mut journal, EventKind::SecretAccessed, a, None, Millis(1_000));
        assert_eq!(first.written.count, None);
        record(&mut journal, EventKind::SecretAccessed, b, None, Millis(2_000));
        let again = record(&mut journal, EventKind::SecretAccessed, a, None, Millis(60_999));
        // La même ligne, réécrite.
        assert_eq!((again.written.id, again.written.count), (first.written.id, Some(2)));
        assert_eq!(again.written.at, Millis(1_000));
        assert_eq!(journal.len(), 2);
        // Une minute après le premier : une ligne neuve.
        record(&mut journal, EventKind::SecretAccessed, a, None, Millis(61_000));
        assert_eq!(journal.len(), 3);
        // Une horloge qui recule ne regroupe pas avec le futur.
        record(&mut journal, EventKind::SecretAccessed, a, None, Millis(500));
        assert_eq!(journal.len(), 4);
    }

    #[test]
    fn les_autres_evenements_restent_distincts() {
        let mut journal = Vec::new();
        for _ in 0..2 {
            record(&mut journal, EventKind::Imported, None, Some(12), Millis(1));
            record(&mut journal, EventKind::Unlocked, None, None, Millis(1));
        }
        assert_eq!(journal.len(), 4);
        assert_eq!(journal[0].count, Some(12));
    }

    #[test]
    fn une_rafale_d_echecs_ne_chasse_pas_le_reste() {
        let mut journal = Vec::new();
        record(&mut journal, EventKind::IntegrityAlert, None, None, Millis(0));
        for i in 0..10_000 {
            record(&mut journal, EventKind::UnlockFailed, None, None, Millis(i * 100));
        }
        assert_eq!(journal.len(), 1 + 17);
        assert_eq!(journal[0].kind, EventKind::IntegrityAlert);
        let failures: u64 = journal.iter().skip(1).map(|e| e.count.unwrap_or(1)).sum();
        assert_eq!(failures, 10_000);
    }

    #[test]
    fn compte_sans_debordement() {
        let mut journal = Vec::new();
        record(&mut journal, EventKind::AutoFilled, None, Some(u64::MAX), Millis(1));
        let change = record(&mut journal, EventKind::AutoFilled, None, None, Millis(1));
        assert_eq!(change.written.count, Some(u64::MAX));
    }

    #[test]
    fn borne_en_nombre_et_en_age() {
        let mut journal = Vec::new();
        for i in 0..MAX_EVENTS as u64 {
            assert!(record(&mut journal, EventKind::ItemUpdated, None, None, Millis(i)).removed.is_empty());
        }
        let oldest = journal[0].id;
        let change = record(&mut journal, EventKind::Locked, None, None, Millis(5_000));
        assert_eq!(change.removed, vec![oldest]);
        assert_eq!(journal.len(), MAX_EVENTS);
        // Un an plus tard, à la milliseconde.
        let year = MAX_AGE_DAYS * Millis::DAY;
        assert!(trim(&mut journal, Millis(year + 1)).is_empty());
        assert_eq!(trim(&mut journal, Millis(year + 2)).len(), 1);
        assert_eq!(trim(&mut journal, Millis(u64::MAX)).len(), MAX_EVENTS - 1);
        assert!(journal.is_empty());
    }

    #[test]
    fn horloge_reculee_journal_plein() {
        let mut journal = Vec::new();
        for i in 0..MAX_EVENTS as u64 {
            record(&mut journal, EventKind::ItemUpdated, None, None, Millis(1_000_000 + i));
        }
        let change = record(&mut journal, EventKind::IntegrityAlert, None, None, Millis(5));
        assert!(!change.removed.contains(&change.written.id));
        assert_eq!((change.removed.len(), journal.len()), (1, MAX_EVENTS));
        assert!(journal.contains(&change.written));
    }

    /// Un journal plein écrit pendant que l'horloge était en avance, puis l'heure juste : les
    /// lignes datées du futur, qui ne vieilliront jamais, ne chassent pas les vraies.
    #[test]
    fn les_lignes_du_futur_partent_d_abord() {
        let mut journal = Vec::new();
        for i in 0..MAX_EVENTS as u64 {
            record(&mut journal, EventKind::ItemUpdated, None, None, Millis(1_000_000_000 + i));
        }
        for i in 0..50 {
            record(&mut journal, EventKind::ItemCreated, None, None, Millis(1_000 + i));
        }
        assert_eq!(journal.len(), MAX_EVENTS);
        assert_eq!(journal.iter().filter(|e| e.kind == EventKind::ItemCreated).count(), 50);
    }

    proptest! {
        /// La base, tenue à jour par les seuls `Change`, reste identique au journal.
        #[test]
        fn la_base_suit_le_journal(steps in proptest::collection::vec((0u8..4, 0u64..200_000), 0..80)) {
            let mut journal = Vec::new();
            let mut base = std::collections::HashMap::new();
            for (kind, at) in steps {
                let kind = [EventKind::SecretAccessed, EventKind::UnlockFailed, EventKind::Locked, EventKind::Imported]
                    [usize::from(kind)];
                // Un pas sur quatre se place un an plus tard, pour faire expirer.
                let now = if at % 4 == 0 { Millis(at).plus_days(400) } else { Millis(at) };
                let change = record(&mut journal, kind, None, None, now);
                base.insert(change.written.id, change.written);
                for id in change.removed {
                    prop_assert!(base.remove(&id).is_some());
                }
            }
            prop_assert_eq!(base.len(), journal.len());
            prop_assert!(journal.iter().all(|e| base.get(&e.id) == Some(e)));
        }
    }
}
