//! Une version d'un enregistrement : son contenu, ou sa trace de suppression, et sa date.

use crate::scope::Kind;
use crate::{Result, SyncError};
use keyforge_crypto::{Sha256Hasher, hex};
use keyforge_domain::{Id, Item, Millis, Project, Settings, Vault};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::{Map, Value};
use std::io;
use zeroize::Zeroize;

/// La dernière date acceptée, le 31 décembre 9999. Au-delà, ce n'est plus une horloge fausse.
pub(crate) const MAX_DATE: u64 = 253_402_300_799_999;

/// La dernière date qu'un enregistrement ou une horloge peut imposer, un siècle plus tôt : même
/// après une date absurde, il reste de quoi dater les changements suivants.
const LAST_CLOCK: u64 = MAX_DATE - 36_525 * Millis::DAY;

fn bounded(date: Millis) -> Millis {
    Millis(date.0.min(MAX_DATE))
}

/// La date que porte un enregistrement, ou l'horloge, ramenée à une date possible.
pub(crate) fn plausible(date: Millis) -> Millis {
    Millis(date.0.min(LAST_CLOCK))
}

/// Juste après `date`.
pub(crate) fn after(date: Millis) -> Millis {
    bounded(Millis(date.0.saturating_add(1)))
}

/// L'empreinte d'un contenu : 128 bits de SHA-256 de son écriture canonique. Elle dépend de
/// secrets : masquée par `Debug`, elle ne sort que dans l'état local, scellé par la base.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Print(pub(crate) [u8; 16]);

impl core::fmt::Debug for Print {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("[empreinte]")
    }
}

impl Serialize for Print {
    fn serialize<S: Serializer>(&self, serializer: S) -> core::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex(&self.0))
    }
}

impl<'de> Deserialize<'de> for Print {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> core::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let value = u128::from_str_radix(&text, 16).map_err(|_| D::Error::custom("empreinte invalide"))?;
        Ok(Print(value.to_be_bytes()))
    }
}

/// Ce qu'un élément contient. Son écriture est un format : elle ne change qu'avec
/// [`crate::element`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // Presque toujours une entrée : rien à gagner.
pub(crate) enum Body {
    Vault {
        vault: Vault,
        /// L'appareil qui avait ce coffre avant sa première synchronisation. Absent : le coffre
        /// a été créé ensuite, en connaissant les autres.
        #[serde(default)]
        birth: Option<Id>,
    },
    Item(Item),
    Project(Project),
    /// Les réglages partagés seulement.
    Settings(Map<String, Value>),
    Deleted(Grave),
}

/// La trace d'une suppression.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grave {
    pub(crate) id: Id,
    pub(crate) kind: Kind,
    /// Le coffre supprimé : de quoi le garder tant qu'une entrée y vit encore quelque part.
    #[serde(default)]
    pub(crate) vault: Option<Vault>,
    /// Le coffre qui l'a absorbé, quand deux coffres nés séparément se sont rejoints.
    #[serde(default)]
    pub(crate) into: Option<Id>,
}

impl Body {
    pub(crate) fn id(&self) -> Id {
        match self {
            Body::Vault { vault, .. } => vault.id,
            Body::Item(item) => item.id,
            Body::Project(project) => project.id,
            Body::Settings(_) => Settings::ID,
            Body::Deleted(grave) => grave.id,
        }
    }

    pub(crate) fn kind(&self) -> Kind {
        match self {
            Body::Vault { .. } => Kind::Vault,
            Body::Item(_) => Kind::Item,
            Body::Project(_) => Kind::Project,
            Body::Settings(_) => Kind::Settings,
            Body::Deleted(grave) => grave.kind,
        }
    }

    /// Vrai si le contenu respecte les règles du domaine et a le droit de voyager.
    pub(crate) fn is_valid(&self) -> bool {
        match self {
            Body::Vault { vault, .. } => vault.validate().is_ok(),
            Body::Item(item) => crate::item_travels(item) && item.validate().is_ok(),
            Body::Project(project) => project.validate().is_ok(),
            Body::Settings(values) => {
                Settings { id: Settings::ID, values: values.clone() }.validate().is_ok()
            }
            Body::Deleted(grave) => match (&grave.vault, grave.kind) {
                (Some(vault), Kind::Vault) => {
                    vault.id == grave.id && grave.into != Some(grave.id) && vault.validate().is_ok()
                }
                (None, Kind::Item | Kind::Project) => grave.into.is_none(),
                _ => false,
            },
        }
    }
}

/// Un contenu daté.
///
/// L'ordre entre deux versions est total et ne dépend que d'elles : la plus récente ; à égalité
/// de date, une suppression ; puis l'empreinte. Fusionner, c'est garder la plus grande : dans
/// n'importe quel ordre, autant de fois qu'on veut, le résultat est le même.
#[derive(Clone, Debug)]
pub(crate) struct Version {
    pub(crate) at: Millis,
    pub(crate) body: Body,
    pub(crate) print: Print,
}

impl Version {
    pub(crate) fn new(at: Millis, body: Body) -> Result<Self> {
        Ok(Version { at: bounded(at), print: Tree::canonical(&body)?.print()?, body })
    }

    pub(crate) fn is_deleted(&self) -> bool {
        matches!(self.body, Body::Deleted(_))
    }

    pub(crate) fn rank(&self) -> (Millis, bool, Print) {
        (self.at, self.is_deleted(), self.print)
    }

    pub(crate) fn same(&self, other: &Version) -> bool {
        self.rank() == other.rank()
    }

    pub(crate) fn item(&self) -> Option<&Item> {
        match &self.body {
            Body::Item(item) => Some(item),
            _ => None,
        }
    }
}

/// Un arbre JSON qui contient des secrets : ses textes sont effacés à la destruction.
pub(crate) struct Tree(Value);

impl Tree {
    pub(crate) fn full(value: &impl Serialize) -> Result<Self> {
        serde_json::to_value(value).map(Tree).map_err(|_| SyncError::Encoding)
    }

    pub(crate) fn parse(json: &[u8]) -> Option<Self> {
        serde_json::from_slice(json).ok().map(Tree)
    }

    /// Décode l'arbre sans le copier.
    pub(crate) fn decode<'a, T: Deserialize<'a>>(&'a self) -> Result<T> {
        T::deserialize(&self.0).map_err(|_| SyncError::Encoding)
    }

    /// L'écriture canonique d'un contenu : clés triées, champs vides omis. Un champ ajouté au
    /// domaine avec une valeur par défaut vide ne change donc ni l'empreinte ni l'élément des
    /// enregistrements qui ne s'en servent pas : mettre un appareil à jour ne republie rien et ne
    /// rend rien illisible aux autres.
    pub(crate) fn canonical(body: &Body) -> Result<Self> {
        let mut tree = Self::full(body)?;
        // Les réglages gardent tout : une valeur fausse ou vide y a un sens.
        if !matches!(body, Body::Settings(_)) {
            omit_empty(&mut tree.0);
        }
        tree.0.sort_all_objects();
        Ok(tree)
    }

    /// Vrai si tout ce que contient `other` se retrouve ici : rien n'a été perdu à la lecture.
    pub(crate) fn covers(&self, other: &Tree) -> bool {
        covers(&self.0, &other.0)
    }

    fn print(&self) -> Result<Print> {
        let mut hasher = Sha256Hasher::new();
        serde_json::to_writer(Sink(|bytes: &[u8]| hasher.update(bytes)), &self.0)
            .map_err(|_| SyncError::Encoding)?;
        let digest = hasher.finalize();
        digest.first_chunk().copied().map(Print).ok_or(SyncError::Encoding)
    }

    /// La taille de l'écriture.
    pub(crate) fn len(&self) -> Result<usize> {
        let mut len = 0usize;
        serde_json::to_writer(Sink(|bytes: &[u8]| len = len.saturating_add(bytes.len())), &self.0)
            .map_err(|_| SyncError::Encoding)?;
        Ok(len)
    }

    /// Écrit dans un tampon déjà assez grand.
    pub(crate) fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        serde_json::to_writer(out, &self.0).map_err(|_| SyncError::Encoding)
    }

    /// Emballe un contenu : `{"at": …, "body": …}`.
    pub(crate) fn envelope(mut self, at: Millis) -> Self {
        let body = core::mem::take(&mut self.0);
        Tree(Value::Object(Map::from_iter([("at".to_owned(), at.0.into()), ("body".to_owned(), body)])))
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(values) => values.iter_mut().for_each(wipe),
        Value::Object(map) => map.values_mut().for_each(wipe),
        _ => {}
    }
}

fn omit_empty(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(omit_empty),
        Value::Object(map) => {
            map.retain(|_, value| match value {
                Value::Null | Value::Bool(false) => false,
                Value::String(text) => !text.is_empty(),
                Value::Array(values) => !values.is_empty(),
                _ => true,
            });
            map.values_mut().for_each(omit_empty);
        }
        _ => {}
    }
}

fn covers(own: &Value, other: &Value) -> bool {
    match (own, other) {
        (Value::Object(own), Value::Object(other)) => {
            other.iter().all(|(name, value)| own.get(name).is_some_and(|own| covers(own, value)))
        }
        (Value::Array(own), Value::Array(other)) => {
            own.len() == other.len() && own.iter().zip(other).all(|(own, other)| covers(own, other))
        }
        _ => own == other,
    }
}

/// Une écriture qui ne garde rien : pour mesurer ou hacher un secret sans en faire de copie.
struct Sink<F>(F);

impl<F: FnMut(&[u8])> io::Write for Sink<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (self.0)(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{Login, Payload};
    use proptest::prelude::*;

    fn item(title: &str) -> Item {
        Item {
            id: Id::from_bytes([1; 16]),
            ..Item::new(Id::from_bytes([2; 16]), title, Payload::Login(Login::default()), Millis(1))
        }
    }

    fn version((at, choice): (u64, u8)) -> Version {
        let body = match choice {
            0 => Body::Deleted(Grave {
                id: Id::from_bytes([1; 16]),
                kind: Kind::Item,
                vault: None,
                into: None,
            }),
            n => Body::Item(item(&format!("titre {n}"))),
        };
        Version::new(Millis(at), body).unwrap()
    }

    fn join(a: &Version, b: &Version) -> Version {
        if a.rank() < b.rank() { b.clone() } else { a.clone() }
    }

    #[test]
    fn un_champ_vide_ne_compte_pas() {
        let tree = Tree::canonical(&Body::Item(item("x"))).unwrap();
        let mut json = Vec::new();
        tree.write(&mut json).unwrap();
        let json = String::from_utf8(json).unwrap();
        assert_eq!(tree.len().unwrap(), json.len());
        assert!(!json.contains("null") && !json.contains("false") && !json.contains("[]"), "{json}");
        assert_eq!(tree.decode::<Body>().unwrap(), Body::Item(item("x")));
        // Les réglages, eux, gardent leurs valeurs fausses.
        let settings = Body::Settings(Map::from_iter([("a".to_owned(), Value::Bool(false))]));
        assert_eq!(Tree::canonical(&settings).unwrap().decode::<Body>().unwrap(), settings);
    }

    #[test]
    fn dates_bornees() {
        assert_eq!(after(Millis(u64::MAX)), Millis(MAX_DATE));
        assert_eq!(after(Millis(5)), Millis(6));
        let last = plausible(Millis(u64::MAX));
        assert!(last < after(last) && after(last) < Millis(MAX_DATE));
    }

    proptest! {
        #[test]
        fn l_ordre_fait_une_fusion(a in (0u64..3, 0u8..4), b in (0u64..3, 0u8..4), c in (0u64..3, 0u8..4)) {
            let (a, b, c) = (version(a), version(b), version(c));
            prop_assert!(join(&a, &a).same(&a));
            prop_assert!(join(&a, &b).same(&join(&b, &a)));
            prop_assert!(join(&join(&a, &b), &c).same(&join(&a, &join(&b, &c))));
            prop_assert_eq!(a.same(&b), a.at == b.at && a.body == b.body);
        }
    }
}
