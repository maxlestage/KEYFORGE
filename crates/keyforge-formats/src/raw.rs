//! La lecture tolérante d'un objet JSON : chaque valeur est lue avec le type attendu, et ce
//! qui n'est pas compris reste disponible, tel qu'il était écrit.

use crate::wipe::SecretWriter;
use core::fmt;
use core::marker::PhantomData;
use keyforge_domain::SecretString;
use serde::de::{Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

/// Le nombre de clés d'un objet : aucun format n'en a autant, sauf la liste des
/// suppressions de KeyForge 1, qui passe par [`Object::parse_large`].
const KEYS: usize = 1024;

/// Vrai si tout le texte est une valeur JSON.
pub(crate) fn is_json(text: &str) -> bool {
    serde_json::from_str::<&RawValue>(text).is_ok()
}

/// Un objet JSON dont les valeurs ne sont pas encore interprétées.
pub(crate) struct Object<'a>(Vec<(String, &'a RawValue)>);

/// Ce qu'on trouve sous une clé.
pub(crate) enum Taken<'a, T> {
    /// Rien, ou `null`.
    Missing,
    /// Une valeur du type attendu.
    Found(T),
    /// Une autre valeur, telle qu'écrite.
    Unexpected(&'a str),
}

impl<'a> Object<'a> {
    pub(crate) fn parse(json: &'a str) -> Option<Self> {
        Self::parse_large(json, KEYS)
    }

    pub(crate) fn parse_large(json: &'a str, max: usize) -> Option<Self> {
        let object: Object<'a> = serde_json::from_str(json).ok()?;
        (object.0.len() <= max).then_some(object)
    }

    /// Retire la valeur de `key`. D'une clé répétée, la première compte ; les autres restent
    /// dans [`Object::rest`].
    pub(crate) fn take<T: Deserialize<'a>>(&mut self, key: &str) -> Taken<'a, T> {
        let Some(position) = self.0.iter().position(|(known, _)| known == key) else {
            return Taken::Missing;
        };
        let raw = self.0.remove(position).1.get();
        if raw == "null" {
            return Taken::Missing;
        }
        serde_json::from_str(raw).map_or(Taken::Unexpected(raw), Taken::Found)
    }

    /// La valeur de `key` si elle est du type attendu ; sinon elle reste dans l'objet.
    pub(crate) fn get<T: Deserialize<'a>>(&mut self, key: &str) -> Option<T> {
        self.get_map(key, Some)
    }

    /// Comme [`Object::get`], si `read` comprend la valeur.
    pub(crate) fn get_map<T: Deserialize<'a>, U>(
        &mut self,
        key: &str,
        read: impl FnOnce(T) -> Option<U>,
    ) -> Option<U> {
        let position = self.0.iter().position(|(known, _)| known == key)?;
        let value = read(serde_json::from_str(self.0.get(position)?.1.get()).ok()?)?;
        self.0.remove(position);
        Some(value)
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.0.iter().any(|(known, _)| known == key)
    }

    /// Oublie une clé dont la valeur est sans intérêt.
    pub(crate) fn discard(&mut self, key: &str) {
        self.0.retain(|(known, _)| known != key);
    }

    pub(crate) fn into_entries(self) -> Vec<(String, &'a RawValue)> {
        self.0
    }

    /// Ce qui n'a pas été pris, en un objet JSON. Rien si tout ce qui reste est vide.
    pub(crate) fn rest(self) -> Option<SecretString> {
        let mut out = SecretWriter::default();
        for (key, raw) in self.0 {
            if matches!(raw.get(), "null" | "\"\"" | "[]" | "{}") {
                continue;
            }
            out.push_str(if out.is_empty() { "{" } else { "," });
            // Une clé est une chaîne : l'écrire n'échoue pas.
            let _ = serde_json::to_writer(&mut out, &key);
            out.push_str(":");
            out.push_str(raw.get());
        }
        if out.is_empty() {
            return None;
        }
        out.push_str("}");
        Some(out.into_secret())
    }
}

impl<'de> Deserialize<'de> for Object<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<'a>(PhantomData<&'a ()>);
        impl<'de> Visitor<'de> for Entries<'de> {
            type Value = Object<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("un objet")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if entries.len() >= List::MAX {
                        return Err(A::Error::custom("objet trop grand"));
                    }
                    entries.push((key, map.next_value::<&'de RawValue>()?));
                }
                Ok(Object(entries))
            }
        }
        deserializer.deserialize_map(Entries(PhantomData))
    }
}

/// Une liste JSON dont les éléments ne sont pas encore interprétés. Au-delà de
/// [`List::MAX`], elle cesse de grandir et le dit : la mémoire reste bornée.
pub(crate) struct List<'a> {
    pub(crate) values: Vec<&'a RawValue>,
    pub(crate) too_long: bool,
}

impl List<'_> {
    pub(crate) const MAX: usize = crate::ImportLimits::RECORDS;
}

impl<'de> Deserialize<'de> for List<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Values<'a>(PhantomData<&'a ()>);
        impl<'de> Visitor<'de> for Values<'de> {
            type Value = List<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("une liste")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let (mut values, mut too_long) = (Vec::new(), false);
                while let Some(value) = seq.next_element::<&'de RawValue>()? {
                    if values.len() < List::MAX {
                        values.push(value);
                    } else {
                        too_long = true;
                    }
                }
                Ok(List { values, too_long })
            }
        }
        deserializer.deserialize_seq(Values(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valeurs_typees_et_reste() {
        let json = r#"{"a":"x","b":3,"a":"deux","n":null,"vide":"","c":{"d":[1, 2]},"é\"":true}"#;
        let mut object = Object::parse(json).unwrap();
        assert!(matches!(object.take::<String>("a"), Taken::Found(v) if v == "x"));
        assert!(matches!(object.take::<String>("b"), Taken::Unexpected("3")));
        assert!(matches!(object.take::<String>("n"), Taken::Missing));
        assert!(matches!(object.take::<String>("z"), Taken::Missing));
        assert!(object.get::<u32>("c").is_none() && object.contains("c"));
        assert_eq!(object.rest().unwrap().expose(), r#"{"a":"deux","c":{"d":[1, 2]},"é\"":true}"#);
        assert!(Object::parse(r#"{"a":null}"#).unwrap().rest().is_none());
        assert!(Object::parse("[1]").is_none());
        assert!(Object::parse_large(r#"{"a":1,"b":2}"#, 1).is_none());
    }

    #[test]
    fn listes_bornees() {
        let json = format!("[{}0]", "0,".repeat(List::MAX));
        let list: List = serde_json::from_str(&json).unwrap();
        assert!(list.too_long && list.values.len() == List::MAX);
        assert!(!serde_json::from_str::<List>("[1,{}]").unwrap().too_long);
    }
}
