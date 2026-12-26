//! Les dossiers et les étiquettes, vus d'un coup : combien d'entrées, renommer, supprimer.
//!
//! Tout vaut pour tous les coffres, archives et corbeille comprises, sans tenir compte de la casse
//! ni des accents : comme le filtre d'une liste.

use crate::items::tidy_tags;
use crate::{CoreError, Result, Session};
use keyforge_domain::{EventKind, Id, Item, Millis};
use keyforge_vault::{ItemFilter, fold, folder_names};
use std::collections::BTreeMap;

/// Un dossier ou une étiquette, et les entrées qui y sont.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabelSummary {
    /// L'étiquette, ou le chemin du dossier (`Travail/Clients`), dans sa forme la plus courante.
    pub name: String,
    /// Les entrées en usage.
    pub active: usize,
    /// Les entrées archivées.
    pub archived: usize,
    /// Les entrées à la corbeille.
    pub trashed: usize,
}

/// Les noms pliés d'un chemin, un par un : un dossier précède toujours ses sous-dossiers.
type Key = Vec<String>;

/// Ce que les entrées disent d'un même nom.
#[derive(Default)]
struct Tally {
    summary: LabelSummary,
    /// Ses écritures, et combien d'entrées emploient chacune.
    spellings: BTreeMap<String, usize>,
}

impl Session {
    /// Les dossiers, chacun suivi de ses sous-dossiers, qu'il contienne des entrées ou seulement des
    /// sous-dossiers. Les nombres comptent aussi les entrées des sous-dossiers.
    pub fn folder_summaries(&self) -> Result<Vec<LabelSummary>> {
        self.label_summaries(|item| {
            let names: Vec<&str> = folder_names(&item.folder).collect();
            let paths = (1..=names.len()).filter_map(|depth| names.get(..depth));
            paths.map(|path| (path.iter().map(|name| fold(name)).collect(), path.join("/"))).collect()
        })
    }

    /// Les étiquettes, par ordre alphabétique.
    pub fn tag_summaries(&self) -> Result<Vec<LabelSummary>> {
        self.label_summaries(|item| item.tags.iter().map(|tag| (vec![fold(tag)], tag.clone())).collect())
    }

    /// `labels` : les noms que porte une entrée, avec leur clé.
    fn label_summaries(&self, labels: impl Fn(&Item) -> BTreeMap<Key, String>) -> Result<Vec<LabelSummary>> {
        let mut tallies: BTreeMap<Key, Tally> = BTreeMap::new();
        for item in self.engine()?.items(&ItemFilter::everything()) {
            for (key, label) in labels(item) {
                let tally = tallies.entry(key).or_default();
                *tally.spellings.entry(label).or_default() += 1;
                let summary = &mut tally.summary;
                let count = match item {
                    Item { trashed_at: Some(_), .. } => &mut summary.trashed,
                    Item { archived: true, .. } => &mut summary.archived,
                    _ => &mut summary.active,
                };
                *count += 1;
            }
        }
        let named = |tally: Tally| {
            let usual = tally.spellings.into_iter().rev().max_by_key(|(_, count)| *count);
            LabelSummary { name: usual.map(|(name, _)| name).unwrap_or_default(), ..tally.summary }
        };
        Ok(tallies.into_values().map(named).collect())
    }

    /// Renomme un dossier : ses entrées et ses sous-dossiers suivent, corbeille et archives comprises.
    /// `to` est un chemin entier ; vide, tout remonte à la racine. S'il existe déjà, les deux sont
    /// réunis. Rend le nombre d'entrées changées, 0 si le dossier n'existe pas.
    ///
    /// Sans version : aucun contenu n'est perdu, et l'historique est borné. Une version passée garde
    /// donc le nom d'alors. Les entrées gardent leur date : un vrai changement, fait sur un autre appareil
    /// pas encore synchronisé, l'emporte sur un simple nom de dossier.
    pub fn rename_folder(&mut self, from: &str, to: &str, now: Millis) -> Result<usize> {
        let (filter, depth) = inside(from)?;
        self.relabel(&filter, now, |item| {
            let names = folder_names(to).chain(folder_names(&item.folder).skip(depth));
            item.folder = names.collect::<Vec<_>>().join("/");
        })
    }

    /// Supprime un dossier, pas ce qu'il contient : ses entrées et ses sous-dossiers remontent dans
    /// celui d'au-dessus. Sinon comme [`Session::rename_folder`].
    pub fn delete_folder(&mut self, folder: &str, now: Millis) -> Result<usize> {
        let (filter, depth) = inside(folder)?;
        self.relabel(&filter, now, |item| {
            let (above, below) = (folder_names(&item.folder).take(depth - 1), folder_names(&item.folder));
            item.folder = above.chain(below.skip(depth)).collect::<Vec<_>>().join("/");
        })
    }

    /// Renomme une étiquette partout, corbeille et archives comprises. Si `to` existe déjà, les deux
    /// sont réunies ; vide, il est refusé : voir [`Session::delete_tag`]. Rend le nombre d'entrées
    /// changées. Sans version, comme [`Session::rename_folder`].
    pub fn rename_tag(&mut self, from: &str, to: &str, now: Millis) -> Result<usize> {
        let (from, to) = (from.trim(), to.trim());
        if to.is_empty() {
            return Err(CoreError::invalid("une étiquette a besoin d'un nom"));
        }
        let old = fold(from);
        self.relabel(&tagged(from), now, |item| {
            item.tags.iter_mut().filter(|tag| fold(tag) == old).for_each(|tag| *tag = to.to_owned());
            tidy_tags(&mut item.tags);
        })
    }

    /// Retire une étiquette de toutes les entrées, corbeille et archives comprises. Sans version, comme
    /// [`Session::rename_folder`] : dans un historique plein, elle chasserait un ancien mot de passe.
    pub fn delete_tag(&mut self, tag: &str, now: Millis) -> Result<usize> {
        let old = fold(tag.trim());
        self.relabel(&tagged(tag.trim()), now, |item| item.tags.retain(|tag| fold(tag) != old))
    }

    /// Change le rangement des entrées qui passent le filtre, sans version ni nouvelle date : iCloud voit
    /// le changement, et le date juste après ce qu'il connaît.
    fn relabel(&mut self, filter: &ItemFilter, now: Millis, edit: impl Fn(&mut Item)) -> Result<usize> {
        let ids = self.ids(filter)?;
        self.each(&ids, EventKind::ItemUpdated, now, |tx, id| {
            let old = tx.item(id).ok_or_else(CoreError::not_found)?;
            let mut item = old.clone();
            edit(&mut item);
            if item != *old {
                tx.put(&item)?;
            }
            Ok(())
        })
    }

    fn ids(&self, filter: &ItemFilter) -> Result<Vec<Id>> {
        Ok(self.engine()?.items(filter).into_iter().map(|item| item.id).collect())
    }
}

/// Les entrées d'un dossier et de ses sous-dossiers, et sa profondeur, au moins un.
fn inside(folder: &str) -> Result<(ItemFilter, usize)> {
    match folder_names(folder).count() {
        0 => Err(CoreError::invalid("la racine n'est pas un dossier")),
        depth => Ok((ItemFilter { folder: Some(folder.to_owned()), ..ItemFilter::everything() }, depth)),
    }
}

fn tagged(tag: &str) -> ItemFilter {
    ItemFilter { tag: Some(tag.to_owned()), ..ItemFilter::everything() }
}
