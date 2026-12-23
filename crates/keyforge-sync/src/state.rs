//! Ce que l'appareil retient d'une synchronisation à l'autre.

use crate::key::KeyId;
use crate::scope::{Kind, item_travels};
use crate::version::{Body, Grave, Print, Tree, Version, after, plausible};
use crate::{Result, SyncError, SyncKey};
use keyforge_domain::{Id, Item, Millis, Project, Vault};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const FORMAT: u32 = 1;

/// La taille maximale d'un état (environ 150 octets par enregistrement).
const MAX_STATE: usize = 32 * 1024 * 1024;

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
    pub(crate) known: BTreeMap<Id, Known>,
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
    /// L'état d'un appareil qui n'a jamais synchronisé.
    pub fn new() -> Self {
        SyncState { format: FORMAT, device: Id::random(), key: None, clock: None, known: BTreeMap::new() }
    }

    /// Les octets à ranger, scellés, dans la base.
    pub fn to_bytes(&self) -> Result<Zeroizing<Vec<u8>>> {
        let tree = Tree::full(self)?;
        let mut out = Zeroizing::new(Vec::with_capacity(tree.len()?));
        tree.write(&mut out)?;
        Ok(out)
    }

    /// Relit les octets de [`Self::to_bytes`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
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
        SyncState { format: FORMAT, device: self.device, key: Some(key.id), clock, known: BTreeMap::new() }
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
