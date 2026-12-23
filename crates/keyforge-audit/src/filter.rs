use crate::{AuditError, Category, Result, Severity, category, severity};
use keyforge_domain::{Event, EventKind, Id, Millis};
use serde::{Deserialize, Serialize};

/// Ce que l'on cherche dans le journal. Vide, il laisse tout passer ; les critères
/// s'ajoutent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Seulement ces types (vide : tous).
    pub kinds: Vec<EventKind>,
    /// Seulement cette famille.
    pub category: Option<Category>,
    /// Seulement à partir de cette gravité.
    pub min_severity: Option<Severity>,
    /// Seulement cet enregistrement.
    pub subject: Option<Id>,
    /// À partir de cet instant, compris.
    pub from: Option<Millis>,
    /// Jusqu'à cet instant, non compris.
    pub until: Option<Millis>,
    /// Au plus ce nombre d'événements, les plus récents.
    pub limit: Option<usize>,
}

impl Filter {
    /// Vrai si l'événement répond à tous les critères (sauf `limit`).
    pub fn matches(&self, event: &Event) -> bool {
        (self.kinds.is_empty() || self.kinds.contains(&event.kind))
            && self.category.is_none_or(|c| category(event.kind) == c)
            && self.min_severity.is_none_or(|s| severity(event.kind) >= s)
            && self.subject.is_none_or(|s| event.subject == Some(s))
            && self.from.is_none_or(|f| event.at >= f)
            && self.until.is_none_or(|u| event.at < u)
    }
}

/// Les événements qui répondent au filtre, du plus récent au plus ancien.
pub fn filter<'a>(journal: &'a [Event], filter: &Filter) -> Result<Vec<&'a Event>> {
    if let (Some(from), Some(until)) = (filter.from, filter.until)
        && until < from
    {
        return Err(AuditError::InvalidPeriod);
    }
    let mut found: Vec<&Event> = journal.iter().filter(|e| filter.matches(e)).collect();
    // À instant égal, le dernier ajouté d'abord : le tri est stable.
    found.reverse();
    found.sort_by_key(|e| core::cmp::Reverse(e.at));
    found.truncate(filter.limit.unwrap_or(usize::MAX));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record;

    #[test]
    fn criteres_et_ordre() {
        let subject = Some(Id::random());
        let mut journal = Vec::new();
        record(&mut journal, EventKind::Unlocked, None, None, Millis(10));
        record(&mut journal, EventKind::ItemCreated, subject, None, Millis(20));
        record(&mut journal, EventKind::ItemUpdated, subject, None, Millis(20));
        record(&mut journal, EventKind::UnlockFailed, None, None, Millis(5));
        let kinds = |f: Filter| filter(&journal, &f).unwrap().iter().map(|e| e.kind).collect::<Vec<_>>();
        use EventKind::*;
        assert_eq!(kinds(Filter::default()), [ItemUpdated, ItemCreated, Unlocked, UnlockFailed]);
        assert_eq!(kinds(Filter { limit: Some(1), ..Filter::default() }), [ItemUpdated]);
        assert_eq!(kinds(Filter { limit: Some(0), ..Filter::default() }), []);
        assert_eq!(kinds(Filter { subject, ..Filter::default() }), [ItemUpdated, ItemCreated]);
        assert_eq!(kinds(Filter { kinds: vec![Unlocked], ..Filter::default() }), [Unlocked]);
        assert_eq!(
            kinds(Filter { category: Some(Category::Access), ..Filter::default() }),
            [Unlocked, UnlockFailed]
        );
        assert_eq!(
            kinds(Filter { min_severity: Some(Severity::Warning), ..Filter::default() }),
            [UnlockFailed]
        );
        let period = |from, until| Filter { from: Some(from), until: Some(until), ..Filter::default() };
        assert_eq!(kinds(period(Millis(10), Millis(20))), [Unlocked]);
        assert_eq!(kinds(period(Millis(10), Millis(10))), []);
        assert_eq!(filter(&journal, &period(Millis(2), Millis(1))), Err(AuditError::InvalidPeriod));
    }

    #[test]
    fn filtre_serialisable_et_tolerant() {
        let filter: Filter = serde_json::from_str(r#"{"category":"share"}"#).unwrap();
        assert_eq!(filter, Filter { category: Some(Category::Share), ..Filter::default() });
        let json = serde_json::to_string(&filter).unwrap();
        assert_eq!(serde_json::from_str::<Filter>(&json).unwrap(), filter);
    }
}
