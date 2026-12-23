//! Un élément du trousseau : `version (1) ‖ numéro de clé (8) ‖ sceau`.
//!
//! Le clair du sceau est `longueur (u32 BE) ‖ JSON ‖ zéros`, jusqu'à une puissance de deux d'au
//! moins 1 Kio. Le contexte du sceau porte la version du format et le nom de l'élément.

use crate::key::{KEY_ID, KeyId};
use crate::version::{Body, MAX_DATE, Tree, Version};
use crate::{Reason, Result, SyncKey};
use keyforge_crypto::{Context, CryptoError, SEAL_OVERHEAD};
use keyforge_domain::Millis;
use serde::Deserialize;
use zeroize::Zeroizing;

const FORMAT: u8 = 1;
const LENGTH: usize = 4;

/// La plus petite taille d'un clair : un identifiant de connexion ordinaire, une passkey et une
/// trace de suppression y tiennent, donc se ressemblent.
const MIN_PLAINTEXT: usize = 1024;

/// La plus grande taille d'un clair. Au-delà, l'enregistrement reste sur l'appareil : iCloud
/// transporte chaque élément dans un enregistrement de 1 Mo au plus.
const MAX_PLAINTEXT: usize = 512 * 1024;

/// La taille maximale d'un élément reçu.
pub const MAX_ELEMENT: usize = MAX_PLAINTEXT + 1024;

/// Un élément synchronisable du trousseau : un nom opaque et des octets scellés.
#[derive(Clone, PartialEq, Eq)]
pub struct Element {
    /// Son nom (64 caractères hexadécimaux), à donner en `kSecAttrAccount`.
    pub name: String,
    /// Sa valeur, à donner en `kSecValueData`.
    pub value: Vec<u8>,
}

impl core::fmt::Debug for Element {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Element({}, {} octets)", self.name, self.value.len())
    }
}

#[derive(Deserialize)]
struct Envelope {
    at: Millis,
    body: Body,
}

/// Scelle une version sous son nom. L'erreur interne dit pourquoi elle ne peut pas voyager.
pub(crate) fn seal(key: &SyncKey, version: &Version) -> Result<core::result::Result<Element, Reason>> {
    if !version.body.is_valid() {
        return Ok(Err(Reason::Invalid));
    }
    let tree = Tree::canonical(&version.body)?.envelope(version.at);
    let len = tree.len()?;
    let size = len.saturating_add(LENGTH).max(MIN_PLAINTEXT).next_power_of_two();
    let Some(length) = u32::try_from(len).ok().filter(|_| size <= MAX_PLAINTEXT) else {
        return Ok(Err(Reason::TooLarge));
    };
    let mut plaintext = Zeroizing::new(Vec::with_capacity(size));
    plaintext.extend_from_slice(&length.to_be_bytes());
    tree.write(&mut plaintext)?;
    plaintext.resize(size, 0);
    // Relu avant d'être publié : ce que les autres appareils liront est bien ce qui est ici.
    match read(&plaintext) {
        Ok(read) if read.same(version) => {}
        _ => return Ok(Err(Reason::Unfaithful)),
    }
    let name = key.element_name(version.body.id())?;
    let sealed = keyforge_crypto::seal(&key.seals, &context(&name), &plaintext)?;
    let value = [&[FORMAT][..], &key.id.0, &sealed].concat();
    Ok(Ok(Element { name, value }))
}

/// Ouvre un élément. Il ne s'ouvre que sous le nom pour lequel il a été scellé.
pub(crate) fn open(key: &SyncKey, element: &Element) -> core::result::Result<Version, Reason> {
    let (&format, rest) = element.value.split_first().ok_or(Reason::Altered)?;
    if element.value.len() > MAX_ELEMENT {
        return Err(if format > FORMAT { Reason::Newer } else { Reason::TooLarge });
    }
    match format {
        FORMAT => {}
        0 => return Err(Reason::Altered),
        _ => return Err(Reason::Newer),
    }
    let (id, sealed) = rest.split_first_chunk::<KEY_ID>().ok_or(Reason::Altered)?;
    if *id != key.id.0 {
        return Err(Reason::OtherKey);
    }
    if sealed.len() < SEAL_OVERHEAD {
        return Err(Reason::Altered);
    }
    let plaintext =
        keyforge_crypto::open(&key.seals, &context(&element.name), sealed).map_err(|error| match error {
            CryptoError::UnsupportedVersion => Reason::Newer,
            _ => Reason::Altered,
        })?;
    let version = read(&plaintext)?;
    // Authentique, mais rangé sous un nom qui n'est pas celui de son identifiant.
    match key.element_name(version.body.id()) {
        Ok(name) if name == element.name => Ok(version),
        _ => Err(Reason::Invalid),
    }
}

/// Le numéro de la clé qui a scellé un élément, tel qu'il est écrit en clair.
pub(crate) fn key_id(element: &Element) -> Option<KeyId> {
    let (_, rest) = element.value.split_first()?;
    rest.first_chunk().copied().map(KeyId)
}

/// Lit un clair authentifié. Ce qui n'y est pas compris vient d'une version plus récente : le
/// réécrire le perdrait.
fn read(plaintext: &[u8]) -> core::result::Result<Version, Reason> {
    let (length, rest) = plaintext.split_first_chunk::<LENGTH>().ok_or(Reason::Altered)?;
    let length = usize::try_from(u32::from_be_bytes(*length)).map_err(|_| Reason::Altered)?;
    let json = rest.get(..length).ok_or(Reason::Altered)?;
    let received = Tree::parse(json).ok_or(Reason::Newer)?;
    let Envelope { at, body } = received.decode().map_err(|_| Reason::Newer)?;
    let understood = Tree::full(&body).map_err(|_| Reason::Invalid)?.envelope(at);
    if !understood.covers(&received) {
        return Err(Reason::Newer);
    }
    if at.0 > MAX_DATE || !body.is_valid() {
        return Err(Reason::Invalid);
    }
    Version::new(at, body).map_err(|_| Reason::Invalid)
}

fn context(name: &str) -> Context {
    Context::new("sync-element").with(&[FORMAT]).with(name.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{Id, Item, Passkey, Payload, SecretBytes};
    use proptest::prelude::*;
    use serde_json::{Value, json};

    fn passkey() -> Version {
        let payload = Payload::Passkey(Passkey {
            relying_party: "banque.example".into(),
            username: "moi@exemple.fr".into(),
            user_handle: SecretBytes::new(vec![1; 32]),
            credential_id: vec![255; 32],
            private_key: SecretBytes::new(vec![2; 32]),
        });
        Version::new(Millis(5), Body::Item(Item::new(Id::random(), "Banque", payload, Millis(1)))).unwrap()
    }

    fn plaintext(json: &Value) -> Vec<u8> {
        let json = serde_json::to_vec(json).unwrap();
        [&u32::try_from(json.len()).unwrap().to_be_bytes()[..], &json, &[0; 9]].concat()
    }

    #[test]
    fn aller_retour_et_taille() {
        let (key, version) = (SyncKey::generate().unwrap(), passkey());
        let element = seal(&key, &version).unwrap().unwrap();
        let opened = open(&key, &element).unwrap();
        assert!(opened.same(&version));
        assert_eq!(opened.body, version.body);
        assert_eq!(element.value.len(), 1 + KEY_ID + SEAL_OVERHEAD + (MIN_PLAINTEXT / 160 + 1) * 160);
        let renamed = Element { name: key.element_name(Id::random()).unwrap(), ..element.clone() };
        assert_eq!(open(&key, &renamed).unwrap_err(), Reason::Altered);
        assert!(format!("{element:?}").len() < 100);
    }

    #[test]
    fn ce_qui_est_inconnu_est_plus_recent() {
        let mut json = json!({"at": 5, "body": serde_json::to_value(passkey().body).unwrap()});
        assert!(read(&plaintext(&json)).unwrap().same(&{
            let body = Tree::parse(&serde_json::to_vec(&json["body"]).unwrap()).unwrap();
            Version::new(Millis(5), body.decode().unwrap()).unwrap()
        }));
        let check = |path: &str, field: &str, value: Value, reason: Reason| {
            let mut altered = json.clone();
            altered.pointer_mut(path).unwrap()[field] = value;
            assert_eq!(read(&plaintext(&altered)).unwrap_err(), reason, "{path}/{field}");
        };
        check("", "origin", json!(1), Reason::Newer);
        check("/body/item", "color", json!("rouge"), Reason::Newer);
        check("/body/item/payload/data", "counter", json!(0), Reason::Newer);
        check("/body/item/payload", "type", json!("hologram"), Reason::Newer);
        check("/body/item", "title", json!(""), Reason::Invalid);
        check("", "at", json!(MAX_DATE + 1), Reason::Invalid);
        // Un champ absent vient d'une version plus ancienne : il prend sa valeur par défaut.
        json["body"]["item"].as_object_mut().unwrap().remove("tags").unwrap();
        assert!(read(&plaintext(&json)).is_ok());
    }

    #[test]
    fn ce_qui_ne_voyage_pas_est_refuse() {
        let id = Id::random();
        let refused = [
            json!({"deleted": {"id": id, "kind": "settings"}}),
            json!({"deleted": {"id": id, "kind": "vault"}}),
            json!({"deleted": {"id": id, "kind": "item", "into": id}}),
            json!({"item": {"id": id, "vault": id, "title": "x", "created_at": 1, "updated_at": 1,
                "payload": {"type": "identity", "data": {"identity": id}}}}),
        ];
        for body in refused {
            assert_eq!(read(&plaintext(&json!({"at": 1, "body": body}))).unwrap_err(), Reason::Invalid);
        }
    }

    proptest! {
        #[test]
        fn entree_hostile_sans_panique(bytes in prop::collection::vec(any::<u8>(), 0..200), good in any::<bool>()) {
            let key = SyncKey::generate().unwrap();
            let name = key.element_name(Id::random()).unwrap();
            let raw = Element { name: name.clone(), value: bytes.clone() };
            prop_assert!(open(&key, &raw).is_err());
            let sealed = keyforge_crypto::seal(&key.seals, &context(&name), &bytes).unwrap();
            let format = if good { FORMAT } else { 0 };
            let value = [&[format][..], &key.id.0, &sealed].concat();
            let sealed = Element { name, value };
            prop_assert!(open(&key, &sealed).is_err());
        }
    }
}
