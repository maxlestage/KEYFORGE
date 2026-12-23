//! Ce que l'appareil retient d'une synchronisation à l'autre.

use crate::key::KeyId;
use crate::scope::{Kind, item_travels};
use crate::version::{Body, Grave, Print, Tree, Version, after, plausible};
use crate::{Result, SyncError, SyncKey};
use keyforge_domain::{Id, Item, Millis, Project, Vault};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

const FORMAT: u32 = 1;

/// La taille maximale d'un état (environ 150 octets par enregistrement).
const MAX_STATE: usize = 32 * 1024 * 1024;

/// Combien de temps une vieille trace peut encore arriver après une restauration, iCloud livrant à
/// son rythme. Compté de fusion en fusion comme l'âge des traces, et plus long que ce qu'une seule
/// peut faire vieillir : une horloge fausse un instant n'y met pas fin.
const RESTORED_LIFETIME: u64 = 2 * MAX_AGING;

/// Combien de temps vit une trace de suppression, à compter du jour où l'appareil l'a vue dans
/// iCloud : une trace pas encore publiée n'expire pas.
pub(crate) const GRAVE_LIFETIME: u64 = 365 * Millis::DAY;

/// Ce qu'une trace vieillit au plus d'une fusion à la suivante. Une horloge fausse un instant n'en
/// efface donc aucune ; un appareil rarement ouvert les garde plus longtemps.
const MAX_AGING: u64 = 30 * Millis::DAY;

/// L'état local de la synchronisation : pour chaque enregistrement, la dernière version dont cet
/// appareil a convenu, et les traces de suppression.
///
/// Il fait partie de la base : l'écrire **dans la même transaction** que les enregistrements,
/// scellé comme eux (il contient des noms de coffres et des empreintes de contenus). Le perdre
/// n'est pas dangereux, sauf pour les suppressions pas encore publiées, qui seraient oubliées.
/// Sans rien à fusionner, il change au plus une fois par jour : l'âge des traces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    format: u32,
    /// Cet appareil, pour reconnaître les coffres nés séparément. Un nombre au hasard.
    pub(crate) device: Id,
    /// La clé de la dernière synchronisation.
    pub(crate) key: Option<KeyId>,
    /// L'horloge de la dernière fusion, à un jour près : de quoi mesurer l'âge des traces sans
    /// récrire l'état à chaque fois.
    #[serde(default)]
    clock: Option<Millis>,
    /// Les suppressions apprises de KeyForge 1 dont l'entrée n'est pas encore arrivée ici.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) old_deleted: BTreeMap<Id, Millis>,
    /// Quand chaque enregistrement a été ramené par une sauvegarde, tant que la trace d'une
    /// suppression plus ancienne peut encore arriver.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) restored: BTreeMap<Id, Restored>,
    pub(crate) known: BTreeMap<Id, Known>,
}

/// Un enregistrement ramené par une sauvegarde.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Restored {
    /// Quand.
    pub(crate) at: Millis,
    /// Depuis combien de temps l'appareil synchronise, depuis.
    #[serde(default)]
    age: u64,
}

/// Un morceau de l'état.
#[derive(Serialize, Deserialize)]
struct Part {
    format: u32,
    /// Dans le premier seulement : tout ce qui n'est pas propre à un enregistrement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head: Option<SyncState>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    known: BTreeMap<Id, Known>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    restored: BTreeMap<Id, Restored>,
}

/// La dernière version convenue d'un enregistrement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Known {
    pub(crate) at: Millis,
    pub(crate) kind: Kind,
    pub(crate) fate: Fate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Fate {
    Live {
        print: Print,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        birth: Option<Id>,
    },
    Deleted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vault: Option<Vault>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        into: Option<Id>,
        /// Le coffre est supprimé, mais gardé ici tant qu'il sert.
        #[serde(default)]
        kept: bool,
        /// Depuis combien de temps cet appareil a vu la trace dans iCloud, sous la clé courante. Si
        /// elle n'y est plus, elle a fait son temps : la republier ferait un va-et-vient avec
        /// l'appareil qui l'efface.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shared: Option<u64>,
    },
}

impl Default for SyncState {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncState {
    /// Le numéro du dernier morceau ([`Self::to_parts`]). Il ne change plus : un enregistrement ne
    /// serait plus cherché là où il est.
    pub const LAST_PART: u8 = 64;

    /// L'état d'un appareil qui n'a jamais synchronisé.
    pub fn new() -> Self {
        SyncState {
            format: FORMAT,
            device: Id::random(),
            key: None,
            clock: None,
            old_deleted: BTreeMap::new(),
            restored: BTreeMap::new(),
            known: BTreeMap::new(),
        }
    }

    /// Les octets à ranger, scellés, dans la base, d'un seul tenant.
    pub fn to_bytes(&self) -> Result<Zeroizing<Vec<u8>>> {
        encode(self)
    }

    /// Les mêmes en morceaux, par numéro : le premier (0) toujours là, les autres s'ils ont un
    /// contenu. Un enregistrement est toujours dans le même ([`Self::part_of`]), et un morceau dont
    /// le contenu n'a pas changé garde ses octets : seuls ceux qui changent sont à récrire.
    pub fn to_parts(&self) -> Result<BTreeMap<u8, Zeroizing<Vec<u8>>>> {
        let part = |head| Part { format: FORMAT, head, known: BTreeMap::new(), restored: BTreeMap::new() };
        let head = SyncState { known: BTreeMap::new(), restored: BTreeMap::new(), ..self.clone() };
        let mut parts = BTreeMap::from([(0, part(Some(head)))]);
        for (id, known) in &self.known {
            let at = parts.entry(Self::part_of(*id)).or_insert_with(|| part(None));
            at.known.insert(*id, known.clone());
        }
        for (id, restored) in &self.restored {
            let at = parts.entry(Self::part_of(*id)).or_insert_with(|| part(None));
            at.restored.insert(*id, *restored);
        }
        parts.into_iter().map(|(number, part)| Ok((number, encode(&part)?))).collect()
    }

    /// Relit des morceaux de [`Self::to_parts`]. Sans aucun : un état neuf. Avec le premier et ceux
    /// de quelques enregistrements seulement : de quoi dire leur suppression, pas de quoi fusionner.
    pub fn from_parts<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> Result<Self> {
        let mut state = SyncState::new();
        let (mut known, mut restored) = (BTreeMap::new(), BTreeMap::new());
        for bytes in parts {
            let part: Part = decode(bytes)?;
            state = part.head.unwrap_or(state);
            known.extend(part.known);
            restored.extend(part.restored);
        }
        Ok(SyncState { known, restored, ..state })
    }

    /// Le numéro du morceau d'un enregistrement.
    pub fn part_of(id: Id) -> u8 {
        let [.., last] = id.as_bytes();
        1 + last % Self::LAST_PART
    }

    /// Relit les octets de [`Self::to_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        decode(bytes)
    }

    /// Vrai si l'appareil synchronise : il a fusionné, et n'a pas quitté le compte depuis.
    pub fn is_active(&self) -> bool {
        self.key.is_some()
    }

    /// Vrai si l'appareil a déjà fusionné avec cette clé, et n'a pas quitté le compte depuis.
    pub fn has_merged(&self, key: &SyncKey) -> bool {
        !self.is_first(key)
    }

    /// La synchronisation est coupée. Le reste est gardé : au retour, tout sera republié,
    /// suppressions comprises.
    pub fn leave(&mut self) {
        self.key = None;
    }

    /// Quand un enregistrement a été supprimé, si cet appareil le sait.
    pub fn deleted_at(&self, id: Id) -> Option<Millis> {
        self.known.get(&id).filter(|known| matches!(known.fate, Fate::Deleted { .. })).map(|known| known.at)
    }

    /// La date convenue du contenu d'un enregistrement, s'il a déjà été synchronisé.
    pub fn agreed_at(&self, id: Id) -> Option<Millis> {
        self.known.get(&id).filter(|known| matches!(known.fate, Fate::Live { .. })).map(|known| known.at)
    }

    /// Quand une sauvegarde a ramené un enregistrement, si c'est récent.
    pub fn restored_at(&self, id: Id) -> Option<Millis> {
        self.restored.get(&id).map(|restored| restored.at)
    }

    /// Une sauvegarde ou un import vient de ramener ces enregistrements, parce que l'utilisateur l'a
    /// voulu : une suppression antérieure, même apprise plus tard, ne les reprend pas.
    pub fn restored(&mut self, ids: impl IntoIterator<Item = Id>, now: Millis) {
        // Sur un appareil qui ne synchronise jamais, rien d'autre n'en ferait le ménage.
        self.restored.retain(|_, restored| now.since(restored.at) < GRAVE_LIFETIME);
        let restored = Restored { at: plausible(now), age: 0 };
        self.restored.extend(ids.into_iter().map(|id| (id, restored)));
    }

    /// KeyForge 1 avait supprimé cette entrée, que la base ne contient pas. Un autre appareil l'a
    /// peut-être encore : quand elle arrivera, elle ira à la corbeille.
    pub fn deleted_in_keyforge_1(&mut self, id: Id, at: Millis) {
        if self.deleted_at(id).is_none_or(|known| known < at) {
            let last = self.old_deleted.entry(id).or_insert(at);
            *last = at.max(*last);
        }
    }

    /// L'utilisateur efface une entrée pour de bon. À appeler dans la transaction qui l'efface.
    pub fn delete_item(&mut self, item: &Item, now: Millis) {
        let at = self.next_date(item.id, now.max(item.updated_at));
        self.bury_item(item, at);
    }

    /// La corbeille échue est vidée toute seule. La trace ne vaut que pour la version effacée :
    /// si un autre appareil a ressorti l'entrée de la corbeille entre-temps, elle revient.
    pub fn expire_item(&mut self, item: &Item) -> Result<()> {
        let version = self.version(Body::Item(item.clone()), item.updated_at)?;
        self.bury_item(item, version.at);
        Ok(())
    }

    /// L'utilisateur supprime un coffre. Appeler aussi [`Self::delete_item`] pour **chacune** de
    /// ses entrées : la trace d'un coffre n'efface aucune entrée, pour ne jamais emporter
    /// celle qu'un autre appareil vient d'y ajouter.
    pub fn delete_vault(&mut self, vault: &Vault, now: Millis) {
        let at = self.next_date(vault.id, now.max(vault.updated_at));
        self.bury(vault.id, Kind::Vault, Some(vault.clone()), at);
    }

    /// L'utilisateur supprime un projet.
    pub fn delete_project(&mut self, project: &Project, now: Millis) {
        let at = self.next_date(project.id, now.max(project.updated_at));
        self.bury(project.id, Kind::Project, None, at);
    }

    fn bury_item(&mut self, item: &Item, at: Millis) {
        // Une entrée qui n'a jamais voyagé ne laisse pas de trace.
        if item_travels(item) || self.known.contains_key(&item.id) {
            self.bury(item.id, Kind::Item, None, at);
        }
    }

    fn bury(&mut self, id: Id, kind: Kind, vault: Option<Vault>, at: Millis) {
        self.restored.remove(&id);
        let fate = Fate::Deleted { vault, into: None, kept: false, shared: None };
        self.known.insert(id, Known { at, kind, fate });
    }

    /// La date d'un changement fait ici : `date`, ou juste après la dernière version connue si
    /// l'horloge de cet appareil retarde sur celle qui l'a datée.
    fn next_date(&self, id: Id, date: Millis) -> Millis {
        let date = plausible(date);
        self.known.get(&id).map_or(date, |known| date.max(after(known.at)))
    }

    /// Date un contenu présent ici : la date convenue s'il n'a pas changé depuis, sinon celle
    /// d'un changement fait ici.
    pub(crate) fn version(&self, body: Body, date: Millis) -> Result<Version> {
        let id = body.id();
        let mut version = Version::new(date, body)?;
        version.at = match self.known.get(&id) {
            Some(Known { at, fate: Fate::Live { print, .. }, .. }) if *print == version.print => *at,
            _ => self.next_date(id, date),
        };
        Ok(version)
    }

    /// Les traces connues, comme des versions.
    pub(crate) fn graves(&self) -> impl Iterator<Item = Result<Version>> {
        self.known.iter().filter_map(|(id, known)| match &known.fate {
            Fate::Live { .. } => None,
            Fate::Deleted { vault, into, .. } => {
                let grave = Grave { id: *id, kind: known.kind, vault: vault.clone(), into: *into };
                Some(Version::new(known.at, Body::Deleted(grave)))
            }
        })
    }

    /// L'état suivant, sans encore aucun enregistrement.
    pub(crate) fn next(&self, key: &SyncKey, now: Millis) -> Self {
        let clock = self.clock.filter(|last| last.0.abs_diff(now.0) < Millis::DAY).or(Some(now));
        SyncState { device: self.device, key: Some(key.id), clock, ..Self::new() }
    }

    /// Les restaurations à garder en mémoire : celles de `alive`, tant qu'une vieille trace peut
    /// encore arriver.
    pub(crate) fn still_restored(
        &self,
        alive: &BTreeSet<Id>,
        first: bool,
        aging: u64,
    ) -> BTreeMap<Id, Restored> {
        let restored = self.restored.iter().filter(|(id, _)| alive.contains(id)).map(|(id, restored)| {
            let age = if first { 0 } else { restored.age.saturating_add(aging) };
            (*id, Restored { age, ..*restored })
        });
        restored.filter(|(_, restored)| restored.age < RESTORED_LIFETIME).collect()
    }

    /// Le temps passé depuis la dernière fusion, compté dans `next` et borné : une horloge qui
    /// saute ne fait pas vieillir les traces d'un coup, une horloge qui recule ne les fige pas.
    pub(crate) fn aging(&self, next: &SyncState) -> u64 {
        match (self.clock, next.clock) {
            (Some(last), Some(now)) => now.since(last).min(MAX_AGING),
            _ => 0,
        }
    }

    /// Vrai si l'appareil n'a encore jamais synchronisé avec cette clé.
    pub(crate) fn is_first(&self, key: &SyncKey) -> bool {
        self.key != Some(key.id)
    }
}

fn encode(value: &impl Serialize) -> Result<Zeroizing<Vec<u8>>> {
    let tree = Tree::full(value)?;
    let mut out = Zeroizing::new(Vec::with_capacity(tree.len()?));
    tree.write(&mut out)?;
    Ok(out)
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    #[derive(Deserialize)]
    struct Header {
        format: u32,
    }
    if bytes.len() > MAX_STATE {
        return Err(SyncError::State);
    }
    let header: Header = serde_json::from_slice(bytes).map_err(|_| SyncError::State)?;
    if header.format > FORMAT {
        return Err(SyncError::NewerState);
    }
    serde_json::from_slice(bytes).map_err(|_| SyncError::State)
}
