//! La fusion : ce qu'il faut écrire ici, et ce qu'il faut publier.

use crate::element::{self, Element};
use crate::scope::{Kind, item_travels};
use crate::state::{Fate, GRAVE_LIFETIME, Known, SyncState};
use crate::version::{Body, Grave, Version, after, plausible};
use crate::{Result, SyncError, SyncKey};
use keyforge_domain::{ApiSecret, Id, Item, Millis, Payload, Project, Revision, Settings, Vault};
use std::collections::{BTreeMap, BTreeSet};

/// Le nombre maximal d'éléments lus dans le trousseau.
pub const MAX_ELEMENTS: usize = 200_000;

/// Ce que contient la base de cet appareil.
#[derive(Clone, Copy, Debug, Default)]
pub struct Local<'a> {
    /// Tous les coffres.
    pub vaults: &'a [Vault],
    /// **Toutes** les entrées, corbeille, archives et documents compris : le tri de ce qui
    /// voyage est fait ici, et un coffre qui ne contient qu'un document n'est pas vide.
    pub items: &'a [Item],
    /// Tous les projets.
    pub projects: &'a [Project],
    /// Les réglages, complets.
    pub settings: Option<&'a Settings>,
    /// Les noms des réglages partagés. Les autres ne quittent pas l'appareil.
    pub shared_settings: &'a [&'a str],
}

/// L'ancien élément iCloud de KeyForge 1, relu à chaque ouverture tant qu'il existe.
#[derive(Clone, Copy, Debug, Default)]
pub struct Legacy<'a> {
    /// Ses entrées, converties sous leurs identifiants d'origine, dans un coffre d'ici. Ce que
    /// KeyForge 1 ne connaissait pas (coffre, étiquettes, dossier, champs, archivage…) est repris
    /// de l'entrée d'ici ou d'iCloud, si elle existe.
    pub items: &'a [Item],
    /// Ses suppressions : elles mettent à la corbeille, jamais d'effacement.
    pub deleted: &'a [(Id, Millis)],
}

/// Un enregistrement à écrire tel quel.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // Presque toujours une entrée : rien à gagner.
pub enum Write {
    /// Un coffre.
    Vault(Vault),
    /// Un projet.
    Project(Project),
    /// Une entrée.
    Item(Item),
    /// Les réglages, complets : ceux de l'appareil y sont gardés.
    Settings(Settings),
}

/// Pourquoi un élément ou un enregistrement a été laissé de côté. Rien n'est jamais effacé ni
/// remplacé pour autant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    /// L'élément est abîmé, ou recopié sous un autre nom.
    Altered,
    /// L'élément a été scellé par une autre clé de synchronisation.
    OtherKey,
    /// L'élément vient d'une version plus récente de KeyForge.
    Newer,
    /// L'élément est authentique mais ne respecte pas les règles du domaine.
    Invalid,
    /// L'enregistrement est trop grand pour le trousseau : il reste sur l'appareil.
    TooLarge,
    /// L'entrée est arrivée avant son coffre : elle sera reprise à une prochaine fusion.
    VaultMissing,
    /// Le même identifiant désigne ici un enregistrement d'un autre type, ou une entrée qui ne
    /// voyage pas.
    Conflict,
    /// L'enregistrement ne se relit pas à l'identique une fois encodé : il n'est pas publié.
    Unfaithful,
}

/// Ce qui a été laissé de côté.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ignored {
    /// Le nom de l'élément.
    pub name: String,
    /// L'enregistrement, s'il est connu.
    pub id: Option<Id>,
    /// Pourquoi.
    pub reason: Reason,
}

/// Le résultat d'une fusion.
///
/// Dans une seule transaction, et dans cet ordre : [`Self::write`], [`Self::history`],
/// [`Self::remove`], [`Self::state`]. Ensuite seulement, [`Self::publish`] et
/// [`Self::unpublish`]. Une coupure entre les deux ne perd rien : la prochaine fusion compare ce
/// qui est convenu ici à ce qui est vraiment dans le trousseau, et publie le reste.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Les enregistrements à écrire tels quels, un coffre toujours avant ses entrées.
    pub write: Vec<Write>,
    /// Les contenus remplacés, à verser dans l'historique de leur entrée. Verser deux fois le
    /// même écrit le même enregistrement.
    pub history: Vec<Revision>,
    /// Les enregistrements à effacer, un coffre toujours après ses entrées. Un coffre effacé ici
    /// ne contient plus rien, et ce n'est jamais le dernier.
    pub remove: Vec<(Kind, Id)>,
    /// Le nouvel état.
    pub state: SyncState,
    /// Les éléments à écrire dans le trousseau, un coffre toujours avant ses entrées.
    pub publish: Vec<Element>,
    /// Les noms des éléments à effacer du trousseau : des traces qui ont fait leur temps.
    pub unpublish: Vec<String>,
    /// Ce qui a été laissé de côté, et pourquoi.
    pub ignored: Vec<Ignored>,
}

impl Plan {
    /// Vrai si la base ne change pas, état mis à part.
    pub fn is_local_noop(&self) -> bool {
        self.write.is_empty() && self.history.is_empty() && self.remove.is_empty()
    }

    /// Vrai s'il n'y a rien à écrire dans le trousseau.
    pub fn is_remote_noop(&self) -> bool {
        self.publish.is_empty() && self.unpublish.is_empty()
    }
}

/// Fusionne l'appareil et le trousseau. Ne modifie rien : c'est à l'appelant d'appliquer le
/// [`Plan`].
///
/// `remote` : tous les éléments lisibles en ce moment dans le trousseau. En manquer (iCloud n'a
/// pas tout livré) n'est jamais compris comme une suppression.
pub fn plan(
    key: &SyncKey,
    state: &SyncState,
    local: &Local<'_>,
    legacy: &Legacy<'_>,
    remote: &[Element],
    now: Millis,
) -> Result<Plan> {
    if remote.len() > MAX_ELEMENTS {
        return Err(SyncError::TooManyElements);
    }
    let mut merge = Merge::new(key, state, local, now);
    merge.read_remote(remote, legacy)?;
    merge.read_local()?;
    merge.join();
    merge.read_legacy(legacy)?;
    merge.join_vaults()?;
    merge.follow_vaults()?;
    merge.settle_projects()?;
    merge.finish(legacy)
}

struct Merge<'a> {
    key: &'a SyncKey,
    state: &'a SyncState,
    local: &'a Local<'a>,
    now: Millis,
    /// Vrai à la première fusion avec cette clé.
    first: bool,
    vaults: BTreeMap<Id, &'a Vault>,
    items: BTreeMap<Id, &'a Item>,
    projects: BTreeMap<Id, &'a Project>,
    remote: BTreeMap<Id, Version>,
    /// Les enregistrements dont l'élément ne doit être ni remplacé, ni effacé.
    blocked: BTreeSet<Id>,
    /// La version retenue de chaque enregistrement.
    current: BTreeMap<Id, Version>,
    /// Les suppressions de KeyForge 1, celles d'avant comprises.
    old_deleted: BTreeMap<Id, Millis>,
    ignored: Vec<Ignored>,
}

impl<'a> Merge<'a> {
    fn new(key: &'a SyncKey, state: &'a SyncState, local: &'a Local<'a>, now: Millis) -> Self {
        Merge {
            key,
            state,
            local,
            now,
            first: state.is_first(key),
            vaults: local.vaults.iter().map(|vault| (vault.id, vault)).collect(),
            items: local.items.iter().map(|item| (item.id, item)).collect(),
            projects: local.projects.iter().map(|project| (project.id, project)).collect(),
            remote: BTreeMap::new(),
            blocked: BTreeSet::new(),
            current: BTreeMap::new(),
            old_deleted: state.old_deleted.clone(),
            ignored: Vec::new(),
        }
    }

    fn ignore(&mut self, name: String, id: Option<Id>, reason: Reason) {
        self.ignored.push(Ignored { name, id, reason });
    }

    // --- Lire -------------------------------------------------------------------------------

    fn read_remote(&mut self, elements: &[Element], legacy: &Legacy<'_>) -> Result<()> {
        let mut unreadable = Vec::new();
        for element in elements {
            match element::open(self.key, element) {
                Ok(version) if !self.is_understood(&version.body) => {
                    unreadable.push((element.name.clone(), Reason::Newer));
                }
                Ok(version) if self.conflicts(&version.body) => {
                    let id = version.body.id();
                    self.blocked.insert(id);
                    self.ignore(element.name.clone(), Some(id), Reason::Conflict);
                }
                Ok(version) => keep_newest(&mut self.remote, version),
                Err(reason) => unreadable.push((element.name.clone(), reason)),
            }
        }
        if unreadable.is_empty() {
            return Ok(());
        }
        // Retrouver de quels enregistrements ils tiennent la place.
        let mut ids: BTreeSet<Id> = self.state.known.keys().copied().collect();
        ids.extend(self.vaults.keys().chain(self.projects.keys()).chain(self.items.keys()));
        ids.extend(legacy.items.iter().map(|item| item.id));
        ids.insert(Settings::ID);
        let mut names = BTreeMap::new();
        for id in ids {
            names.insert(self.key.element_name(id)?, id);
        }
        for (name, reason) in unreadable {
            let id = names.get(&name).copied();
            self.blocked.extend(id);
            self.ignore(name, id, reason);
        }
        Ok(())
    }

    /// Un réglage partagé que cet appareil ne connaît pas vient d'une version plus récente.
    fn is_understood(&self, body: &Body) -> bool {
        match body {
            Body::Settings(values) => {
                values.keys().all(|name| self.local.shared_settings.contains(&name.as_str()))
            }
            _ => true,
        }
    }

    /// Vrai si l'élément désigne ici autre chose, ou une entrée qui ne voyage pas.
    fn conflicts(&self, body: &Body) -> bool {
        let (id, kind) = (body.id(), body.kind());
        (self.vaults.contains_key(&id) && kind != Kind::Vault)
            || (self.projects.contains_key(&id) && kind != Kind::Project)
            || (self.items.get(&id).is_some_and(|item| kind != Kind::Item || !item_travels(item)))
            || (id == Settings::ID) != (kind == Kind::Settings)
            || self.state.known.get(&id).is_some_and(|known| known.kind != kind)
    }

    fn read_local(&mut self) -> Result<()> {
        for version in self.state.graves() {
            let version = version?;
            self.current.insert(version.body.id(), version);
        }
        let spare = self.spare_vault();
        for vault in self.local.vaults {
            let id = vault.id;
            let birth = match self.state.known.get(&id).map(|known| &known.fate) {
                // Il n'est là que parce qu'il sert encore : ce n'est pas un coffre recréé.
                Some(Fate::Deleted { kept: true, vault: Some(content), .. })
                    if content == vault && !self.state.restored.contains_key(&id) =>
                {
                    continue;
                }
                Some(Fate::Deleted { .. }) => None,
                Some(Fate::Live { birth, .. }) => *birth,
                None if Some(id) == spare => continue,
                None => self.first.then_some(self.state.device),
            };
            self.hold(Body::Vault { vault: vault.clone(), birth }, vault.updated_at)?;
        }
        for project in self.local.projects {
            self.hold(Body::Project(project.clone()), project.updated_at)?;
        }
        for item in self.local.items.iter().filter(|item| item_travels(item)) {
            self.hold(Body::Item(item.clone()), item.updated_at)?;
        }
        self.read_settings()
    }

    /// Un enregistrement présent ici l'emporte sur sa propre trace : il a été recréé depuis.
    fn hold(&mut self, body: Body, date: Millis) -> Result<()> {
        let version = self.state.version(body, date)?;
        self.current.insert(version.body.id(), version);
        Ok(())
    }

    /// Les réglages n'ont pas de date : un changement prend celle de la fusion qui le remarque.
    fn read_settings(&mut self) -> Result<()> {
        let shared: serde_json::Map<_, _> = (self.local.settings.iter().flat_map(|own| &own.values))
            .filter(|(name, _)| self.local.shared_settings.contains(&name.as_str()))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let known = self.state.known.contains_key(&Settings::ID);
        // Un appareil qui arrive prend les réglages du compte, il n'impose pas les siens.
        let arriving = !known && self.first;
        if self.local.settings.is_none()
            || (!known && shared.is_empty())
            || (arriving && self.remote.contains_key(&Settings::ID))
        {
            return Ok(());
        }
        self.hold(Body::Settings(shared), if arriving { Millis(0) } else { self.now })
    }

    /// Le coffre créé d'office avec la base, si cet appareil rejoint un compte qui a déjà les
    /// siens : son seul coffre, vide, jamais synchronisé. Il ne sert à rien de le publier.
    fn spare_vault(&self) -> Option<Id> {
        let [vault] = self.local.vaults else { return None };
        let elsewhere = (self.remote.values())
            .any(|version| matches!(&version.body, Body::Vault { vault: other, .. } if other.id != vault.id));
        let unused = self.items.is_empty() && !self.remote.contains_key(&vault.id);
        (self.first && elsewhere && unused).then_some(vault.id)
    }

    // --- Fusionner --------------------------------------------------------------------------

    fn join(&mut self) {
        for (id, version) in &self.remote {
            match self.outlives(*id, version) {
                Some(at) => self.current.entry(*id).and_modify(|current| current.at = at),
                None => {
                    keep_newest(&mut self.current, version.clone());
                    continue;
                }
            };
        }
    }

    /// Un enregistrement qu'une sauvegarde a ramené ici après cette suppression reste : c'est un
    /// choix plus récent qu'elle. Rend sa nouvelle date.
    fn outlives(&self, id: Id, version: &Version) -> Option<Millis> {
        let Body::Deleted(Grave { into: None, .. }) = version.body else { return None };
        let restored = self.state.restored_at(id).filter(|at| version.at <= *at)?;
        let current = self.current.get(&id)?;
        (!current.is_deleted() && current.rank() < version.rank()).then(|| restored.max(after(version.at)))
    }

    /// L'ancien coffre iCloud n'apporte que ce qui est strictement plus récent : ses entrées sont
    /// reconverties à chaque ouverture, et la même date veut dire « déjà repris ».
    fn read_legacy(&mut self, legacy: &Legacy<'_>) -> Result<()> {
        for (id, at) in legacy.deleted {
            let last = self.old_deleted.entry(*id).or_insert(*at);
            *last = (*at).max(*last);
        }
        for item in legacy.items.iter().filter(|item| item_travels(item)) {
            let at = plausible(item.updated_at);
            let known = self.current.get(&item.id).and_then(Version::item);
            let gone = known.is_none() && self.old_deleted.get(&item.id).is_some_and(|gone| *gone >= at);
            if gone || !self.accepts(item.id, at) {
                continue;
            }
            let item = match known {
                Some(known) => adopt_keyforge_1(known, item),
                None => item.clone(),
            };
            if item.validate().is_err() {
                // La base la refuserait, et toute la transaction avec.
                let name = self.key.element_name(item.id)?;
                self.ignore(name, Some(item.id), Reason::Invalid);
                continue;
            }
            // Le coffre d'office écarté par `spare_vault` sert, finalement.
            if let Some(vault) = self.vaults.get(&item.vault).filter(|_| self.vault(item.vault).is_none()) {
                let birth = self.first.then_some(self.state.device);
                self.hold(Body::Vault { vault: (*vault).clone(), birth }, vault.updated_at)?;
            }
            self.current.insert(item.id, Version::new(at, Body::Item(item))?);
        }
        for (id, at) in &self.old_deleted {
            let at = plausible(*at);
            let Some(current) = self.current.get(id).filter(|current| current.at <= at) else { continue };
            let Some(item) = current.item().filter(|item| item.trashed_at.is_none()) else { continue };
            if let Some(restored) = self.state.restored_at(*id).filter(|restored| at <= *restored) {
                // Elle prend la date de la restauration : les autres appareils connaissent la
                // suppression, pas elle.
                let version = Version { at: restored.max(after(at)), ..current.clone() };
                self.current.insert(*id, version);
                continue;
            }
            // Trente jours à compter d'aujourd'hui, pour laisser le temps de s'en apercevoir. La
            // date, elle, est celle de la suppression : la même sur tous les appareils, et
            // dépassée par une restauration faite depuis.
            let trashed_at = Some(self.now);
            let item = Item { trashed_at, updated_at: item.updated_at.max(at), ..item.clone() };
            let version = Version::new(at.max(after(current.at)), Body::Item(item))?;
            self.current.insert(*id, version);
        }
        Ok(())
    }

    fn accepts(&self, id: Id, at: Millis) -> bool {
        let stays = self.items.get(&id).is_some_and(|item| !item_travels(item));
        let other = self.vaults.contains_key(&id) || self.projects.contains_key(&id);
        !stays
            && !other
            && (self.current.get(&id))
                .is_none_or(|current| current.body.kind() == Kind::Item && current.at < at)
    }

    /// Joint les coffres nés séparément : du même nom, chacun sur son appareil avant sa première
    /// synchronisation. Le plus ancien absorbe les autres. Tous les appareils font le même
    /// choix, avec la même date : peu importe lequel le fait le premier.
    fn join_vaults(&mut self) -> Result<()> {
        let mut twins: BTreeMap<String, Vec<(Millis, Id, Id)>> = BTreeMap::new();
        for (id, version) in &self.current {
            if let Body::Vault { vault, birth: Some(birth) } = &version.body
                && !self.blocked.contains(id)
            {
                let name = vault.name.trim().to_lowercase();
                twins.entry(name).or_default().push((vault.created_at, *id, *birth));
            }
        }
        for mut twins in twins.into_values() {
            twins.sort_unstable();
            let Some((&(_, oldest, home), rest)) = twins.split_first() else { continue };
            // Deux coffres du même nom sur un même appareil sont voulus.
            for (_, id, _) in rest.iter().filter(|(_, _, birth)| *birth != home) {
                let Some(version) = self.current.get(id) else { continue };
                if let Body::Vault { vault, .. } = &version.body {
                    let grave =
                        Grave { id: *id, kind: Kind::Vault, vault: Some(vault.clone()), into: Some(oldest) };
                    let grave = Version::new(after(version.at), Body::Deleted(grave))?;
                    keep_newest(&mut self.current, grave);
                }
            }
        }
        Ok(())
    }

    /// Les entrées d'un coffre absorbé suivent dans celui qui l'a absorbé.
    fn follow_vaults(&mut self) -> Result<()> {
        let mut moved = Vec::new();
        for (id, version) in &self.current {
            if let Some(item) = version.item()
                && !self.blocked.contains(id)
            {
                let vault = self.destination(item.vault);
                if vault != item.vault {
                    let item = Item { vault, ..item.clone() };
                    moved.push(Version::new(after(version.at), Body::Item(item))?);
                }
            }
        }
        moved.into_iter().for_each(|version| keep_newest(&mut self.current, version));
        Ok(())
    }

    /// Remet d'accord les projets et leurs secrets, changés chacun de son côté : un environnement renommé
    /// ou retiré ici, où un autre appareil venait de ranger un secret, laisserait ce secret introuvable.
    ///
    /// Un projet a toujours les environnements que citent ses secrets hors de la corbeille : ceux qui
    /// manquent reviennent à la fin de sa liste. Un secret d'un projet supprimé en est détaché, comme le
    /// fait la suppression. Tous les appareils font le même calcul sur la même fusion, donc la même
    /// correction, à la même date.
    fn settle_projects(&mut self) -> Result<()> {
        fn secret(version: &Version) -> Option<(&Item, &ApiSecret, Id)> {
            let item = version.item()?;
            let Payload::ApiSecret(secret) = &item.payload else { return None };
            Some((item, secret, secret.project?))
        }
        // Comme `keyforge-developer` : deux noms qui ne diffèrent que par la casse seraient confondus.
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let mut cited: BTreeMap<Id, BTreeSet<&str>> = BTreeMap::new();
        for (item, secret, project) in self.current.values().filter_map(secret) {
            if item.trashed_at.is_none() && !secret.environment.trim().is_empty() {
                cited.entry(project).or_default().insert(&secret.environment);
            }
        }
        let mut settled = Vec::new();
        let mut environments: BTreeMap<Id, Vec<String>> = BTreeMap::new();
        for (id, names) in cited {
            let Some(version) = self.current.get(&id) else { continue };
            let Body::Project(project) = &version.body else { continue };
            let mut complete = project.clone();
            for name in names {
                if !complete.environments.iter().any(|known| same(known, name)) {
                    complete.environments.push(name.to_owned());
                }
            }
            if complete != *project {
                if self.blocked.contains(&id) || complete.validate().is_err() {
                    continue;
                }
                settled.push(Version::new(after(version.at), Body::Project(complete.clone()))?);
            }
            environments.insert(id, complete.environments);
        }
        for (id, version) in &self.current {
            let Some((item, secret, project)) = secret(version) else { continue };
            if self.blocked.contains(id) {
                continue;
            }
            let mut fixed = secret.clone();
            // Un projet dont l'élément est illisible ici vit peut-être encore : dans le doute, rien.
            if self.current.get(&project).is_some_and(Version::is_deleted) && !self.blocked.contains(&project)
            {
                fixed.project = None;
            } else if let Some(known) = environments.get(&project)
                && !known.contains(&secret.environment)
                && let Some(name) = known.iter().find(|name| same(name, &secret.environment))
            {
                fixed.environment.clone_from(name);
            }
            if fixed != *secret {
                let item = Item { payload: Payload::ApiSecret(fixed), ..item.clone() };
                settled.push(Version::new(after(version.at), Body::Item(item))?);
            }
        }
        settled.into_iter().for_each(|version| keep_newest(&mut self.current, version));
        Ok(())
    }

    /// Le coffre où vont les entrées de `vault`. S'il a été absorbé par un coffre qui n'est pas
    /// encore arrivé, elles restent où elles sont.
    fn destination(&self, mut vault: Id) -> Id {
        // Borné : une boucle, impossible entre coffres honnêtes, s'arrête aussi.
        for _ in 0..self.current.len() {
            match self.current.get(&vault).map(|version| &version.body) {
                Some(Body::Deleted(Grave { into: Some(into), .. })) if self.vault(*into).is_some() => {
                    vault = *into;
                }
                _ => break,
            }
        }
        vault
    }

    /// Le contenu d'un coffre, vivant ou supprimé.
    fn vault(&self, id: Id) -> Option<&Vault> {
        match &self.current.get(&id)?.body {
            Body::Vault { vault, .. } => Some(vault),
            Body::Deleted(grave) => grave.vault.as_ref(),
            _ => None,
        }
    }

    // --- Conclure ---------------------------------------------------------------------------

    fn finish(mut self, legacy: &Legacy<'_>) -> Result<Plan> {
        let waiting: BTreeSet<Id> = (self.current.iter())
            .filter(|(_, version)| version.item().is_some_and(|item| self.vault(item.vault).is_none()))
            .map(|(id, _)| *id)
            .collect();
        for id in &waiting {
            let name = self.key.element_name(*id)?;
            self.ignore(name, Some(*id), Reason::VaultMissing);
        }

        // Les documents et les renvois suivent leur coffre, sans rien publier.
        let mut staying = Vec::new();
        for item in self.local.items.iter().filter(|item| !item_travels(item)) {
            staying.push(Item { vault: self.destination(item.vault), ..item.clone() });
        }
        // Un coffre supprimé reste tant qu'il contient quelque chose : pour tous si c'est une
        // entrée qui voyage, ici seulement sinon.
        let inhabited: BTreeSet<Id> = (self.current.iter())
            .filter(|(id, _)| !waiting.contains(id))
            .filter_map(|(_, version)| version.item().map(|item| item.vault))
            .collect();
        let mut kept = inhabited.clone();
        kept.extend(staying.iter().map(|item| item.vault));
        kept.extend(waiting.iter().filter_map(|id| self.items.get(id)).map(|item| item.vault));
        if kept.is_empty() && !self.current.values().any(|version| matches!(version.body, Body::Vault { .. }))
        {
            // Le dernier coffre, supprimé de part et d'autre : tous gardent le même.
            let last = (self.current.values())
                .filter(|version| self.vault(version.body.id()).is_some())
                .max_by_key(|version| (version.at, version.body.id()));
            kept.extend(last.map(|version| version.body.id()));
        }

        let mut out = Plan {
            write: Vec::new(),
            history: Vec::new(),
            remove: Vec::new(),
            state: self.state.next(self.key, self.now),
            publish: Vec::new(),
            unpublish: Vec::new(),
            ignored: Vec::new(),
        };
        for item in staying {
            if self.items.get(&item.id).is_some_and(|own| **own != item) {
                out.write.push(Write::Item(item));
            }
        }
        // Ce qui attend, ou reste ici, garde son état d'avant.
        for (id, known) in &self.state.known {
            let stays = self.items.get(id).is_some_and(|item| !item_travels(item));
            if waiting.contains(id) || stays {
                out.state.known.insert(*id, known.clone());
            }
        }
        for vault in self.local.vaults {
            if !self.current.contains_key(&vault.id) {
                out.remove.push((Kind::Vault, vault.id));
            }
        }
        let revived: BTreeSet<Id> = legacy.items.iter().map(|item| item.id).collect();
        let aging = self.state.aging(&out.state);
        let mut publish = Vec::new();
        for (id, version) in &self.current {
            if waiting.contains(id) || out.state.known.contains_key(id) {
                continue;
            }
            self.apply(version, kept.contains(id), &mut out)?;
            let remote = self.remote.get(id);
            let is_there = remote.is_some_and(|remote| remote.same(version));
            let known = self.remember(version, kept.contains(id), remote, aging);
            let useful = kept.contains(id) || revived.contains(id);
            if let Fate::Deleted { shared: Some(age), .. } = known.fate
                && age >= GRAVE_LIFETIME
                && !useful
            {
                if is_there && !self.blocked.contains(id) {
                    out.unpublish.push(self.key.element_name(*id)?);
                }
                continue;
            }
            let wanted = match (&known.fate, remote) {
                (_, Some(remote)) => remote.rank() < version.rank(),
                (Fate::Live { .. }, None) => true,
                (Fate::Deleted { shared, .. }, None) => shared.is_none() || inhabited.contains(id),
            };
            if wanted && !self.blocked.contains(id) {
                publish.push(version);
            }
            out.state.known.insert(*id, known);
        }
        let alive = |version: &&Version| !version.is_deleted();
        let alive = self.current.values().filter(alive).map(|version| version.body.id()).collect();
        out.state.restored = self.state.still_restored(&alive, self.first, aging);
        // Une suppression de KeyForge 1 sert tant que son entrée n'est pas arrivée.
        out.state.old_deleted = core::mem::take(&mut self.old_deleted);
        out.state.old_deleted.retain(|id, _| {
            waiting.contains(id) || !(self.current.contains_key(id) || self.items.contains_key(id))
        });
        publish.sort_by_key(|version| version.body.kind());
        for version in publish {
            match element::seal(self.key, version)? {
                Ok(element) => out.publish.push(element),
                Err(reason) => {
                    let id = version.body.id();
                    self.ignored.push(Ignored { name: self.key.element_name(id)?, id: Some(id), reason });
                }
            }
        }
        out.write.sort_by_key(|write| match write {
            Write::Vault(_) => Kind::Vault,
            Write::Project(_) => Kind::Project,
            Write::Item(_) => Kind::Item,
            Write::Settings(_) => Kind::Settings,
        });
        out.remove.sort_by_key(|(kind, id)| (core::cmp::Reverse(*kind), *id));
        out.ignored = self.ignored;
        Ok(out)
    }

    /// Ce que la base doit devenir pour un enregistrement.
    fn apply(&self, version: &Version, kept: bool, out: &mut Plan) -> Result<()> {
        let id = version.body.id();
        match &version.body {
            Body::Vault { vault, .. } => self.write_vault(vault, out),
            Body::Deleted(Grave { vault: Some(vault), .. }) if kept => self.write_vault(vault, out),
            Body::Item(item) => {
                let own = self.items.get(&id).copied();
                if own != Some(item) {
                    out.write.push(Write::Item(item.clone()));
                }
                let mut lost: BTreeMap<Id, Revision> = BTreeMap::new();
                let overwritten = self.overwritten(version);
                for old in own.into_iter().chain(overwritten).filter(|old| !same_content(old, item)) {
                    let old = Item { vault: item.vault, ..old.clone() };
                    let print = Version::new(Millis(0), Body::Item(old.clone()))?.print;
                    let revision = self.key.revision_id(id, print)?;
                    lost.insert(revision, Revision { id: revision, item: old, replaced_at: self.now });
                }
                out.history.extend(lost.into_values());
            }
            Body::Project(project) => {
                if self.projects.get(&id).is_none_or(|own| *own != project) {
                    out.write.push(Write::Project(project.clone()));
                }
            }
            Body::Settings(shared) => {
                let own = self.local.settings.map(|own| own.values.clone()).unwrap_or_default();
                let mut values = own.clone();
                values.retain(|name, _| !self.local.shared_settings.contains(&name.as_str()));
                values.extend(shared.iter().map(|(name, value)| (name.clone(), value.clone())));
                if values != own {
                    out.write.push(Write::Settings(Settings { id: Settings::ID, values }));
                }
            }
            Body::Deleted(grave) => {
                let present = match grave.kind {
                    Kind::Vault => self.vaults.contains_key(&id),
                    Kind::Item => self.items.contains_key(&id),
                    Kind::Project => self.projects.contains_key(&id),
                    Kind::Settings => false,
                };
                if present {
                    out.remove.push((grave.kind, id));
                }
            }
        }
        Ok(())
    }

    fn write_vault(&self, vault: &Vault, out: &mut Plan) {
        if self.vaults.get(&vault.id).is_none_or(|own| *own != vault) {
            out.write.push(Write::Vault(vault.clone()));
        }
    }

    /// La version d'iCloud que `version` va remplacer, si cet appareil ne l'avait jamais vue :
    /// l'autre appareil n'est peut-être plus là pour la garder dans son propre historique.
    fn overwritten(&self, version: &Version) -> Option<&Item> {
        let remote = self.remote.get(&version.body.id())?;
        let unseen = match self.state.known.get(&version.body.id()) {
            // Deux changements à la même date : après une horloge en avance, c'est courant.
            Some(Known { at, fate: Fate::Live { print, .. }, .. }) if *at == remote.at => {
                *print != remote.print
            }
            known => known.is_none_or(|known| known.at < remote.at),
        };
        remote.item().filter(|_| unseen && remote.rank() < version.rank())
    }

    /// Ce que l'état retient de la version convenue.
    fn remember(&self, version: &Version, kept: bool, remote: Option<&Version>, aging: u64) -> Known {
        let old = self.state.known.get(&version.body.id());
        let fate = match &version.body {
            Body::Deleted(grave) => {
                let age = match old {
                    Some(Known { at, fate: Fate::Deleted { shared, .. }, .. })
                        if *at == version.at && !self.first =>
                    {
                        shared.map(|age| age.saturating_add(aging))
                    }
                    _ => None,
                };
                let shared = match remote {
                    Some(remote) if remote.same(version) => Some(age.unwrap_or(0)),
                    // L'enregistrement est revenu : la trace repart, pour un an de plus.
                    Some(_) => None,
                    None => age,
                };
                Fate::Deleted { vault: grave.vault.clone(), into: grave.into, kept, shared }
            }
            Body::Vault { birth, .. } => Fate::Live { print: version.print, birth: *birth },
            _ => Fate::Live { print: version.print, birth: None },
        };
        Known { at: version.at, kind: version.body.kind(), fate }
    }
}

/// Une entrée telle que KeyForge 1 vient de la modifier, avec ce qu'il n'en connaissait pas : son
/// coffre, son archivage, ses étiquettes, son dossier, ses champs, ses autres sites.
///
/// Deux appareils qui connaissent la même version de l'entrée obtiennent la même.
pub fn adopt_keyforge_1(known: &Item, new: &Item) -> Item {
    let mut item = Item {
        vault: known.vault,
        archived: known.archived,
        expires_at: known.expires_at,
        created_at: known.created_at.min(new.created_at),
        tags: known.tags.clone(),
        folder: known.folder.clone(),
        fields: known.fields.clone(),
        ..new.clone()
    };
    item.fields.extend(new.fields.iter().filter(|field| !known.fields.contains(field)).cloned());
    if let (Payload::Login(login), Payload::Login(old)) = (&mut item.payload, &known.payload) {
        let same = login.password == old.password;
        login.password_changed_at = if same { old.password_changed_at } else { Some(new.updated_at) };
        if login.otp.is_none() {
            login.otp.clone_from(&old.otp);
        }
        // Il ne montrait que le premier site : vide, il ne dit pas de l'effacer.
        for url in old.urls.iter().skip(usize::from(!login.urls.is_empty())) {
            if !login.urls.contains(url) {
                login.urls.push(url.clone());
            }
        }
    }
    // Trop de champs une fois réunis : la version de KeyForge 1 seule. L'autre va dans l'historique.
    if item.validate().is_ok() { item } else { Item { vault: known.vault, ..new.clone() } }
}

fn keep_newest(versions: &mut BTreeMap<Id, Version>, version: Version) {
    let id = version.body.id();
    if versions.get(&id).is_none_or(|known| known.rank() < version.rank()) {
        versions.insert(id, version);
    }
}

/// Vrai si seuls l'état (favori, archive, corbeille), le coffre et les dates diffèrent : pas de
/// quoi user une place de l'historique.
fn same_content(old: &Item, new: &Item) -> bool {
    let old = Item {
        vault: new.vault,
        favorite: new.favorite,
        archived: new.archived,
        trashed_at: new.trashed_at,
        created_at: new.created_at,
        updated_at: new.updated_at,
        ..old.clone()
    };
    old == *new
}
