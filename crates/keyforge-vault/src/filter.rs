use crate::fold::fold;
use keyforge_domain::{Id, Item, ItemKind};

/// L'état des entrées à montrer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ItemState {
    /// En usage : ni archivées, ni à la corbeille.
    #[default]
    Active,
    /// Archivées, hors de la corbeille.
    Archived,
    /// À la corbeille, archivées ou non.
    Trashed,
    /// Toutes.
    All,
}

/// Les entrées à montrer. Chaque critère absent laisse tout passer ; par défaut, les entrées
/// actives de tous les coffres.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemFilter {
    /// Un seul coffre.
    pub vault: Option<Id>,
    /// Ces types seulement (vide : tous).
    pub kinds: Vec<ItemKind>,
    /// Portant cette étiquette (casse et accents indifférents).
    pub tag: Option<String>,
    /// Dans ce dossier ou un de ses sous-dossiers (`Travail` contient `Travail/Clients`).
    /// Vide : à la racine seulement.
    pub folder: Option<String>,
    /// Les favorites seulement.
    pub favorites: bool,
    /// Leur état.
    pub state: ItemState,
}

impl ItemFilter {
    /// Toutes les entrées, archives et corbeille comprises.
    pub fn everything() -> Self {
        ItemFilter { state: ItemState::All, ..ItemFilter::default() }
    }

    /// Le filtre prêt à servir : ses textes pliés une seule fois.
    pub(crate) fn prepare(&self) -> Prepared<'_> {
        Prepared {
            filter: self,
            tag: self.tag.as_deref().map(fold),
            folder: self.folder.as_deref().map(|folder| fold(folder.trim_matches('/'))),
        }
    }
}

pub(crate) struct Prepared<'a> {
    filter: &'a ItemFilter,
    tag: Option<String>,
    folder: Option<String>,
}

impl Prepared<'_> {
    pub(crate) fn accepts(&self, item: &Item) -> bool {
        let ItemFilter { vault, kinds, favorites, state, .. } = self.filter;
        let in_state = match state {
            ItemState::Active => item.is_active(),
            ItemState::Archived => item.archived && item.trashed_at.is_none(),
            ItemState::Trashed => item.trashed_at.is_some(),
            ItemState::All => true,
        };
        in_state
            && vault.is_none_or(|vault| vault == item.vault)
            && (kinds.is_empty() || kinds.contains(&item.kind()))
            && (!favorites || item.favorite)
            && self.tag.as_ref().is_none_or(|tag| item.tags.iter().any(|t| fold(t) == *tag))
            && self.folder.as_ref().is_none_or(|folder| in_folder(&item.folder, folder))
    }
}

fn in_folder(item: &str, folder: &str) -> bool {
    let item = fold(item.trim_matches('/'));
    match item.strip_prefix(folder) {
        Some("") => true,
        Some(rest) => !folder.is_empty() && rest.starts_with('/'),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dossiers() {
        assert!(in_folder("Travail/Clients", "travail"));
        assert!(in_folder("/Travail/", "travail"));
        assert!(!in_folder("Travaux", "trav"));
        assert!(!in_folder("Travail", "travail/clients"));
        assert!(in_folder("", ""));
        assert!(!in_folder("Travail", ""));
    }
}
