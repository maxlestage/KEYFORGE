//! Les entrées : lister, lire, enregistrer, historique, corbeille, actions en lot.

use crate::change::Change;
use crate::codes::keep_consumed;
use crate::{CoreError, ErrorCode, ItemSummary, Result, RevisionSummary, Session};
use keyforge_auth::Otp;
use keyforge_domain::{
    ApiSecret, EventKind, FileRecord, Id, Item, Login, Millis, Payload, Revision, SecretString,
};
use keyforge_vault::{ItemFilter, ItemState, Saved, VaultTx, fold, folder_names};
use std::collections::{BTreeSet, HashSet};

/// L'ordre d'une liste. À égalité, par titre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ItemSort {
    /// Les plus pertinentes d'abord pour une recherche ; par titre sinon.
    #[default]
    Relevance,
    /// Par titre.
    Title,
    /// Les dernières modifiées d'abord.
    Updated,
    /// Les dernières créées d'abord.
    Created,
    /// Les échéances les plus proches d'abord ; sans échéance, à la fin.
    Expiry,
}

/// Une liste d'entrées. Par défaut : les entrées actives de tous les coffres.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemQuery {
    /// Le coffre, les types, l'étiquette, le dossier, l'état.
    pub filter: ItemFilter,
    /// Un texte cherché dans ce que montrent les listes (titres, sites, identifiants, comptes,
    /// titulaires), les étiquettes et les dossiers, jamais dans les secrets. Vide : tout.
    pub text: String,
    /// Seulement celles qui portent un code de validation.
    pub with_otp: bool,
    /// L'ordre.
    pub sort: ItemSort,
}

impl Session {
    /// Les entrées demandées, sans leurs secrets.
    pub fn items(&self, query: &ItemQuery) -> Result<Vec<ItemSummary>> {
        let engine = self.engine()?;
        let found = match query.sort {
            ItemSort::Relevance => engine.search(&query.text, &query.filter),
            _ => {
                // Le classement par titre, puis un tri stable : le titre départage.
                let wanted: HashSet<Id> =
                    engine.search(&query.text, &query.filter).into_iter().map(|item| item.id).collect();
                let mut items = engine.items(&query.filter);
                items.retain(|item| wanted.contains(&item.id));
                items
            }
        };
        let mut found = self.summaries(found)?;
        found.retain(|item| !query.with_otp || item.has_otp);
        match query.sort {
            ItemSort::Relevance | ItemSort::Title => {}
            ItemSort::Updated => found.sort_by_key(|item| core::cmp::Reverse(item.updated_at)),
            ItemSort::Created => found.sort_by_key(|item| core::cmp::Reverse(item.created_at)),
            ItemSort::Expiry => found.sort_by_key(|item| item.expires_at.unwrap_or(Millis(u64::MAX))),
        }
        Ok(found)
    }

    /// Une entrée, sans ses secrets.
    pub fn summary(&self, id: Id) -> Result<ItemSummary> {
        let item = self.engine()?.item(id).ok_or_else(CoreError::not_found)?;
        self.summaries([item])?.pop().ok_or_else(CoreError::not_found)
    }

    /// Une entrée entière, **secrets compris**. Quand l'un d'eux est montré ou copié, le dire
    /// avec [`Session::log_secret_access`].
    pub fn item(&self, id: Id) -> Result<Item> {
        self.engine()?.item(id).cloned().ok_or_else(CoreError::not_found)
    }

    /// Inscrit au journal qu'un secret de cette entrée a été révélé ou copié. Répété dans la
    /// minute, il augmente la même ligne.
    pub fn log_secret_access(&mut self, id: Id, now: Millis) -> Result<()> {
        self.engine()?.item(id).ok_or_else(CoreError::not_found)?;
        self.change(now, |change| change.log(EventKind::SecretAccessed, Some(id), None))
    }

    /// Les étiquettes des entrées qui passent le filtre, triées, sans doublon.
    pub fn tags(&self, filter: &ItemFilter) -> Result<Vec<String>> {
        Ok(self.engine()?.tags(filter).into_iter().map(str::to_owned).collect())
    }

    /// Les dossiers des entrées qui passent le filtre, triés, sans doublon ni racine.
    pub fn folders(&self, filter: &ItemFilter) -> Result<Vec<String>> {
        Ok(self.engine()?.folders(filter).into_iter().map(str::to_owned).collect())
    }

    /// Enregistre une entrée, neuve (un identifiant que le coffre ne connaît pas) ou modifiée.
    ///
    /// - Les dates sont tenues ici : création, modification, corbeille et date du mot de passe
    ///   données par l'appelant sont ignorées. Une clé d'API dont la valeur change est datée,
    ///   sauf si l'appelant a lui-même changé `rotated_at`.
    /// - L'ancien contenu devient une version. Rien n'est écrit si rien n'a changé.
    /// - Un code de validation neuf est vérifié et mis sous la forme d'un lien complet.
    /// - Changer `vault` déplace l'entrée.
    pub fn save_item(&mut self, item: Item, now: Millis) -> Result<Saved> {
        self.change(now, |change| change.save_item(item))
    }

    /// [`Session::save_item`] pour plusieurs entrées, neuves ou modifiées : toutes, ou aucune si une seule
    /// est refusée. Rend le sort de chacune, dans l'ordre. Une entrée citée deux fois refuse le lot : rien
    /// ne dirait laquelle garder.
    pub fn save_items(&mut self, items: Vec<Item>, now: Millis) -> Result<Vec<Saved>> {
        self.change(now, |change| {
            let (mut created, mut updated) = (Vec::new(), Vec::new());
            let mut known = HashSet::new();
            let mut outcomes = Vec::with_capacity(items.len());
            for item in items {
                let id = item.id;
                if !known.insert(id) {
                    return Err(CoreError::invalid("la même entrée figure deux fois dans ce lot"));
                }
                let saved = change.store_item(item)?;
                match saved {
                    Saved::Created => created.push(id),
                    Saved::Updated => updated.push(id),
                    Saved::Unchanged => {}
                }
                outcomes.push(saved);
            }
            change.log_items(EventKind::ItemCreated, &created)?;
            change.log_items(EventKind::ItemUpdated, &updated)?;
            Ok(outcomes)
        })
    }

    /// Met des entrées à la corbeille, d'où elles seront effacées après
    /// [`crate::TRASH_DAYS`] jours.
    ///
    /// Comme toutes les actions en lot : tout ou rien (une entrée inconnue refuse le lot), une
    /// seule ligne de journal, et le nombre d'entrées vraiment changées en retour.
    pub fn trash(&mut self, ids: &[Id], now: Millis) -> Result<usize> {
        self.each(ids, EventKind::ItemTrashed, now, |tx, id| Ok(tx.trash(id, now)?))
    }

    /// Sort des entrées de la corbeille.
    pub fn restore(&mut self, ids: &[Id], now: Millis) -> Result<usize> {
        self.each(ids, EventKind::ItemRestored, now, |tx, id| Ok(tx.restore(id, now)?))
    }

    /// Efface pour de bon des entrées, leurs versions et leurs fichiers. À l'appelant de l'avoir
    /// fait confirmer.
    pub fn purge(&mut self, ids: &[Id], now: Millis) -> Result<usize> {
        let purged = self.each(ids, EventKind::ItemPurged, now, |tx, id| Ok(tx.purge(id)?))?;
        // Sans leur clé, effacée avec l'entrée, les fichiers restants sont illisibles.
        let _ = self.sweep();
        Ok(purged)
    }

    /// Vide la corbeille, d'un coffre ou de tous. À l'appelant de l'avoir fait confirmer.
    pub fn empty_trash(&mut self, vault: Option<Id>, now: Millis) -> Result<usize> {
        let filter = ItemFilter { vault, state: ItemState::Trashed, ..ItemFilter::default() };
        let ids: Vec<Id> = self.engine()?.items(&filter).into_iter().map(|item| item.id).collect();
        self.purge(&ids, now)
    }

    /// Archive des entrées, ou les sort des archives.
    pub fn set_archived(&mut self, ids: &[Id], archived: bool, now: Millis) -> Result<usize> {
        self.each(ids, EventKind::ItemUpdated, now, |tx, id| {
            Ok(if archived { tx.archive(id, now) } else { tx.unarchive(id, now) }?)
        })
    }

    /// Marque ou démarque des entrées comme favorites.
    pub fn set_favorite(&mut self, ids: &[Id], favorite: bool, now: Millis) -> Result<usize> {
        self.each(ids, EventKind::ItemUpdated, now, |tx, id| Ok(tx.set_favorite(id, favorite, now)?))
    }

    /// Déplace des entrées dans un autre coffre, avec leurs versions et leurs fichiers.
    pub fn move_items(&mut self, ids: &[Id], vault: Id, now: Millis) -> Result<usize> {
        self.each(ids, EventKind::ItemUpdated, now, |tx, id| Ok(tx.move_to(id, vault, now)?))
    }

    /// Range des entrées dans un dossier (vide : à la racine).
    pub fn set_folder(&mut self, ids: &[Id], folder: &str, now: Millis) -> Result<usize> {
        self.edit(ids, now, |item| item.folder = tidy_folder(folder))
    }

    /// Ajoute une étiquette à des entrées.
    pub fn add_tag(&mut self, ids: &[Id], tag: &str, now: Millis) -> Result<usize> {
        self.edit(ids, now, |item| {
            item.tags.push(tag.to_owned());
            tidy_tags(&mut item.tags);
        })
    }

    /// Retire une étiquette de certaines entrées (casse et accents indifférents).
    pub fn remove_tag(&mut self, ids: &[Id], tag: &str, now: Millis) -> Result<usize> {
        let tag = fold(tag.trim());
        self.edit(ids, now, |item| item.tags.retain(|known| fold(known) != tag))
    }

    /// Copie une entrée, sans son historique ; rend l'identifiant de la copie. Celle d'un secret de
    /// développement est hors du projet : deux fois le même nom dans un environnement, et l'export
    /// `.env` ne garderait que l'une des deux valeurs.
    pub fn duplicate(&mut self, id: Id, now: Millis) -> Result<Id> {
        self.change(now, |change| {
            let copy = change.tx.duplicate(id, now)?;
            if let Some(mut item) = change.tx.item(copy).cloned()
                && let Payload::ApiSecret(secret) = &mut item.payload
                && secret.project.take().is_some()
            {
                change.tx.put(&item)?;
            }
            change.log(EventKind::ItemCreated, Some(copy), None)?;
            Ok(copy)
        })
    }

    /// Les versions passées d'une entrée, de la plus récente à la plus ancienne, sans secret.
    pub fn revisions(&self, id: Id) -> Result<Vec<RevisionSummary>> {
        let engine = self.engine()?;
        let mut next = engine.item(id).ok_or_else(CoreError::not_found)?.clone();
        let mut summaries = Vec::new();
        for revision in engine.revisions(id)? {
            summaries.push(RevisionSummary::of(&revision, &next));
            next = revision.item;
        }
        Ok(summaries)
    }

    /// L'entrée telle qu'elle était dans une version passée, **secrets compris**.
    pub fn revision(&self, revision: Id) -> Result<Item> {
        let revision = self.engine()?.get::<Revision>(revision)?.ok_or_else(CoreError::not_found)?;
        Ok(revision.item)
    }

    /// Ramène une entrée au contenu d'une version passée, et la sort de la corbeille. Le contenu
    /// actuel devient lui-même une version. Ce qui a déjà servi reste consommé : compteur d'un
    /// code de validation, codes de secours. Un secret de développement reste dans son projet et
    /// son environnement d'aujourd'hui.
    pub fn restore_revision(&mut self, revision: Id, now: Millis) -> Result<Saved> {
        self.change(now, |change| {
            let id = change.tx.get::<Revision>(revision)?.ok_or_else(CoreError::not_found)?.item.id;
            let current = change.tx.item(id).ok_or_else(CoreError::not_found)?.clone();
            let saved = change.tx.restore_revision(revision, now)?;
            if saved == Saved::Unchanged {
                return Ok(saved);
            }
            if let Some(mut item) = change.tx.item(id).cloned()
                && (keep_consumed(&current, &mut item) | keep_environment(&current, &mut item))
            {
                change.tx.put(&item)?;
            }
            let trashed = current.trashed_at.is_some();
            let kind = if trashed { EventKind::ItemRestored } else { EventKind::ItemUpdated };
            change.log(kind, Some(id), None)?;
            Ok(saved)
        })
    }

    /// Modifie le contenu d'entrées, chacune gardant sa version d'avant.
    fn edit(&mut self, ids: &[Id], now: Millis, edit: impl Fn(&mut Item)) -> Result<usize> {
        self.each(ids, EventKind::ItemUpdated, now, |tx, id| {
            let mut item = tx.item(id).ok_or_else(CoreError::not_found)?.clone();
            edit(&mut item);
            tx.save_item(item, now)?;
            Ok(())
        })
    }

    /// Fait la même chose à chaque entrée, en une transaction et une ligne de journal. Rend le
    /// nombre d'entrées changées.
    pub(crate) fn each(
        &mut self,
        ids: &[Id],
        kind: EventKind,
        now: Millis,
        action: impl Fn(&mut VaultTx<'_>, Id) -> Result<()>,
    ) -> Result<usize> {
        self.change(now, |change| {
            let mut changed = Vec::new();
            for id in ids.iter().copied().collect::<BTreeSet<Id>>() {
                let before = change.tx.item(id).ok_or_else(CoreError::not_found)?.clone();
                action(change.tx, id)?;
                if change.tx.item(id) != Some(&before) {
                    changed.push(id);
                }
            }
            change.log_items(kind, &changed)?;
            Ok(changed.len())
        })
    }
}

impl Change<'_, '_> {
    /// [`Session::save_item`], dans un changement plus large. Inscrit la ligne de journal. Un
    /// import ou une restauration, qui garde les dates d'origine, passe par `tx.put`.
    pub(crate) fn save_item(&mut self, item: Item) -> Result<Saved> {
        let id = item.id;
        let saved = self.store_item(item)?;
        match saved {
            Saved::Created => self.log(EventKind::ItemCreated, Some(id), None)?,
            Saved::Updated => self.log(EventKind::ItemUpdated, Some(id), None)?,
            Saved::Unchanged => {}
        }
        Ok(saved)
    }

    /// [`Self::save_item`], sans la ligne de journal : à l'appelant de l'inscrire.
    fn store_item(&mut self, mut item: Item) -> Result<Saved> {
        let (id, now) = (item.id, self.now);
        let old = self.tx.item(id).cloned();
        match &old {
            Some(old) => item.trashed_at = old.trashed_at,
            None => (item.created_at, item.trashed_at) = (now, None),
        }
        let old = old.map(|old| old.payload);
        date_secret(old.as_ref(), &mut item.payload, now);
        check_otp(old.as_ref(), &mut item.payload)?;
        self.check_file(old.as_ref(), &item)?;
        tidy_tags(&mut item.tags);
        item.folder = tidy_folder(&item.folder);
        Ok(self.tx.save_item(item, now)?)
    }

    /// Un document qui cite un fichier inconnu, ou d'un autre coffre, ne s'ouvrirait jamais.
    fn check_file(&self, old: Option<&Payload>, item: &Item) -> Result<()> {
        let Payload::Document(document) = &item.payload else { return Ok(()) };
        if let Some(Payload::Document(old)) = old
            && old.file == document.file
        {
            return Ok(());
        }
        match self.tx.get::<FileRecord>(document.file)? {
            Some(file) if file.vault == item.vault => Ok(()),
            _ => Err(CoreError::new(ErrorCode::NotFound, "fichier du document introuvable dans ce coffre")),
        }
    }
}

/// Laisse un secret de développement où il est : le projet ou l'environnement d'une version passée a
/// pu être renommé ou supprimé depuis. Rend vrai si `item` a changé.
fn keep_environment(current: &Item, item: &mut Item) -> bool {
    let (Payload::ApiSecret(current), Payload::ApiSecret(restored)) = (&current.payload, &mut item.payload)
    else {
        return false;
    };
    if (restored.project, &restored.environment) == (current.project, &current.environment) {
        return false;
    }
    restored.project = current.project;
    restored.environment.clone_from(&current.environment);
    true
}

/// Date le mot de passe ou la clé d'API d'après sa valeur, pas d'après ce que dit l'appelant.
fn date_secret(old: Option<&Payload>, new: &mut Payload, now: Millis) {
    match new {
        Payload::Login(new) => {
            let none = Login::default();
            let old = if let Some(Payload::Login(old)) = old { old } else { &none };
            let same = old.password == new.password;
            new.password_changed_at = if same { old.password_changed_at } else { Some(now) };
        }
        Payload::ApiSecret(new) => {
            let none = ApiSecret::default();
            let old = if let Some(Payload::ApiSecret(old)) = old { old } else { &none };
            if old.value != new.value && old.rotated_at == new.rotated_at {
                new.rotated_at = Some(now);
            }
        }
        _ => {}
    }
}

/// Un code de validation saisi doit fonctionner avant de remplacer le précédent : un lien
/// illisible ne se découvrirait qu'au moment de se connecter. Celui qui était déjà là, venu d'un
/// import, est laissé tel quel.
fn check_otp(old: Option<&Payload>, new: &mut Payload) -> Result<()> {
    let known = match old {
        Some(Payload::Login(old)) => old.otp.as_ref(),
        Some(Payload::Otp(old)) => Some(&old.uri),
        _ => None,
    };
    let complete = |text: &SecretString| -> Result<SecretString> {
        if known == Some(text) { Ok(text.clone()) } else { Ok(Otp::parse(text.expose())?.uri()) }
    };
    match new {
        Payload::Login(new) => {
            new.otp = match &new.otp {
                Some(text) if !text.expose().trim().is_empty() => Some(complete(text)?),
                _ => None,
            };
        }
        Payload::Otp(new) => new.uri = complete(&new.uri)?,
        _ => {}
    }
    Ok(())
}

/// Sans espaces autour, sans vide ni doublon (casse et accents indifférents).
pub(crate) fn tidy_tags(tags: &mut Vec<String>) {
    let mut known = HashSet::new();
    tags.retain_mut(|tag| {
        *tag = tag.trim().to_owned();
        !tag.is_empty() && known.insert(fold(tag))
    });
}

fn tidy_folder(folder: &str) -> String {
    folder_names(folder).collect::<Vec<_>>().join("/")
}
