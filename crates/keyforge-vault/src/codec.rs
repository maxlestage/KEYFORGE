//! La forme des enregistrements : compartiments, contextes, `type ‖ JSON`.

use crate::state::{Revised, View};
use crate::{IntegrityFault, Result, VaultError};
use keyforge_crypto::{Context, SymmetricKey};
use keyforge_domain::{
    BackupRecord, Compartment, Contact, Event, FileRecord, Id, Identity, Item, KeyMaterial, Message, Project,
    Record, RecordKind, Revision, Settings, ShareSession, SyncPart, Vault,
};
use keyforge_storage::MAX_VALUE;
use std::io;
use zeroize::{Zeroize, Zeroizing};

/// La taille maximale d'un clair : ce que la base accepte, moins le compartiment, le sceau
/// et le remplissage.
const MAX_PLAINTEXT: usize = MAX_VALUE - 1024;

const SYSTEM: u8 = 0;
const IDENTITY: u8 = 1;
const VAULT: u8 = 2;

/// `00` system, `01` identity, `02 ‖ UUID` coffre.
pub(crate) fn compartment_bytes(compartment: Compartment) -> Vec<u8> {
    match compartment {
        Compartment::System => vec![SYSTEM],
        Compartment::Identity => vec![IDENTITY],
        Compartment::Vault(id) => [&[VAULT][..], id.as_bytes()].concat(),
    }
}

/// Lit un compartiment en tête de `bytes` ; rend aussi la suite.
pub(crate) fn split_compartment(bytes: &[u8]) -> Option<(Compartment, &[u8])> {
    let (tag, rest) = bytes.split_first()?;
    match *tag {
        SYSTEM => Some((Compartment::System, rest)),
        IDENTITY => Some((Compartment::Identity, rest)),
        VAULT => {
            let (id, rest) = rest.split_first_chunk::<16>()?;
            Some((Compartment::Vault(Id::from_bytes(*id)), rest))
        }
        _ => None,
    }
}

/// Relit un compartiment seul (une clé de la table `keys`).
pub(crate) fn parse_compartment(bytes: &[u8]) -> Option<Compartment> {
    split_compartment(bytes).and_then(|(compartment, rest)| rest.is_empty().then_some(compartment))
}

fn record_context(database: Id, compartment: &[u8], id: Id) -> Context {
    Context::new("record").with(database.as_bytes()).with(compartment).with(id.as_bytes())
}

/// Scelle un clair : `compartiment ‖ sceau`.
pub(crate) fn seal(
    key: &SymmetricKey,
    database: Id,
    compartment: Compartment,
    id: Id,
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let mut value = compartment_bytes(compartment);
    let sealed = keyforge_crypto::seal(key, &record_context(database, &value, id), plaintext)?;
    value.extend_from_slice(&sealed);
    Ok(value)
}

/// Ouvre une valeur de `records`. `key` rend la clé de données d'un compartiment.
pub(crate) fn open<'k>(
    key: impl FnOnce(Compartment) -> Option<&'k SymmetricKey>,
    database: Id,
    id: Id,
    value: &[u8],
) -> Result<(Compartment, Zeroizing<Vec<u8>>)> {
    let fault = IntegrityFault::Record(id);
    let (compartment, sealed) = split_compartment(value).ok_or(fault)?;
    let key = key(compartment).ok_or(fault)?;
    let context = record_context(database, &compartment_bytes(compartment), id);
    let plaintext = keyforge_crypto::open(key, &context, sealed).map_err(|_| fault)?;
    Ok((compartment, plaintext))
}

/// Un tampon qui s'efface aussi quand il grandit : un `Vec` ordinaire laisserait derrière
/// lui, à chaque réallocation, une copie du secret.
struct Buffer(Zeroizing<Vec<u8>>);

impl io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let needed = self.0.len().saturating_add(bytes.len());
        if needed > MAX_PLAINTEXT {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if needed > self.0.capacity() {
            let mut larger = Vec::with_capacity(needed.max(self.0.capacity().saturating_mul(2)));
            larger.extend_from_slice(&self.0);
            self.0.zeroize();
            self.0 = Zeroizing::new(larger);
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `type (u8) ‖ JSON`.
pub(crate) fn encode<T: Record>(record: &T) -> Result<Zeroizing<Vec<u8>>> {
    let mut buffer = Buffer(Zeroizing::new(Vec::with_capacity(1024)));
    buffer.0.push(T::KIND as u8);
    serde_json::to_writer(&mut buffer, record)
        .map_err(|error| if error.is_io() { VaultError::TooLarge } else { VaultError::Encoding })?;
    Ok(buffer.0)
}

/// Le type annoncé par un clair, et son JSON.
fn split_kind(plaintext: &[u8], id: Id) -> Result<(RecordKind, &[u8])> {
    let (kind, json) = plaintext.split_first().ok_or(IntegrityFault::Record(id))?;
    // Authentique mais inconnu : écrit par une version plus récente. Refusé, jamais effacé.
    let kind = RecordKind::from_u8(*kind).ok_or(VaultError::UnsupportedRecord)?;
    Ok((kind, json))
}

/// Relit un clair comme un `T`, et vérifie qu'il est bien l'enregistrement `id`, dans ce
/// compartiment.
pub(crate) fn decode<T: Record>(plaintext: &[u8], id: Id, compartment: Compartment) -> Result<T> {
    let fault = IntegrityFault::Record(id);
    let (kind, json) = split_kind(plaintext, id)?;
    // L'erreur de serde_json est abandonnée : elle peut citer un morceau du contenu.
    let record: T = serde_json::from_slice(json).map_err(|_| fault)?;
    if kind != T::KIND || record.id() != id || record.compartment() != compartment {
        return Err(fault.into());
    }
    Ok(record)
}

/// Ce que la mémoire garde d'un enregistrement. Le clair est entièrement décodé, même quand
/// presque rien n'en est gardé. `faithful` exige en plus qu'il se réencode à l'identique :
/// c'est la relecture faite avant toute écriture.
pub(crate) fn view(
    plaintext: &[u8],
    id: Id,
    compartment: Compartment,
    faithful: bool,
) -> Result<(RecordKind, View)> {
    fn read<T: Record>(plaintext: &[u8], id: Id, compartment: Compartment, faithful: bool) -> Result<T> {
        let record: T = decode(plaintext, id, compartment)?;
        if faithful && encode(&record)?.as_slice() != plaintext {
            return Err(VaultError::Encoding);
        }
        Ok(record)
    }
    let (kind, _) = split_kind(plaintext, id)?;
    macro_rules! read {
        ($type:ty) => {
            read::<$type>(plaintext, id, compartment, faithful)?
        };
    }
    let view = match kind {
        RecordKind::Vault => View::Vault(read!(Vault)),
        RecordKind::Item => View::item(read!(Item)),
        RecordKind::Revision => View::Revision(Revised::of(&read!(Revision))),
        RecordKind::Identity => View::none(read!(Identity)),
        RecordKind::KeyMaterial => View::none(read!(KeyMaterial)),
        RecordKind::Contact => View::none(read!(Contact)),
        RecordKind::ShareSession => View::none(read!(ShareSession)),
        RecordKind::Event => View::none(read!(Event)),
        RecordKind::Backup => View::none(read!(BackupRecord)),
        RecordKind::File => View::none(read!(FileRecord)),
        RecordKind::Project => View::none(read!(Project)),
        RecordKind::Settings => View::none(read!(Settings)),
        RecordKind::Sync => View::none(read!(SyncPart)),
        RecordKind::Message => View::none(read!(Message)),
    };
    Ok((kind, view))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::{NOW, login, note};
    use proptest::prelude::*;
    use std::io::Write;

    #[test]
    fn compartiments() {
        let id = Id::random();
        for compartment in [Compartment::System, Compartment::Identity, Compartment::Vault(id)] {
            let bytes = compartment_bytes(compartment);
            assert_eq!(parse_compartment(&bytes), Some(compartment));
            let longer = [&bytes[..], b"suite"].concat();
            assert_eq!(split_compartment(&longer), Some((compartment, &b"suite"[..])));
            assert_eq!(parse_compartment(&longer), None);
        }
        assert_eq!(split_compartment(b""), None);
        assert_eq!(split_compartment(&[3]), None);
        assert_eq!(split_compartment(&[2; 16]), None);
    }

    #[test]
    fn un_sceau_est_lie_a_sa_place() {
        let (key, database, id, vault) =
            (SymmetricKey::random(), Id::random(), Id::random(), Compartment::Vault(Id::random()));
        let value = seal(&key, database, vault, id, b"clair").unwrap();
        let open = |database, id, value: &[u8]| open(|_| Some(&key), database, id, value).is_ok();
        assert!(open(database, id, &value));
        assert!(!open(Id::random(), id, &value), "autre base");
        assert!(!open(database, Id::random(), &value), "autre enregistrement");
        let moved = [&compartment_bytes(Compartment::Vault(Id::random()))[..], &value[17..]].concat();
        assert!(!open(database, id, &moved), "autre compartiment");
        for length in 0..value.len() {
            assert!(!open(database, id, &value[..length]), "tronqué à {length}");
        }
    }

    #[test]
    fn le_tampon_borne_sa_taille() {
        let mut buffer = Buffer(Zeroizing::new(Vec::new()));
        for _ in 0..100 {
            buffer.write_all(&[7; 999]).unwrap();
        }
        assert_eq!(buffer.0.as_slice(), &[7; 99_900]);
        assert!(buffer.write_all(&vec![0; MAX_PLAINTEXT]).is_err());
    }

    #[test]
    fn decode_verifie_le_type_l_identifiant_et_le_compartiment() {
        let item = login(Id::random(), "Banque", "ada", "s3cret", "");
        let plain = encode(&item).unwrap();
        let home = item.compartment();
        assert_eq!(decode::<Item>(&plain, item.id, home).unwrap(), item);
        assert!(decode::<Item>(&plain, Id::random(), home).is_err());
        assert!(decode::<Item>(&plain, item.id, Compartment::System).is_err());
        assert!(decode::<Vault>(&plain, item.id, home).is_err());
        let mut unknown = plain.to_vec();
        unknown[0] = 200;
        assert!(matches!(view(&unknown, item.id, home, false), Err(VaultError::UnsupportedRecord)));
        assert!(view(b"", item.id, home, false).is_err());
    }

    proptest! {
        #[test]
        fn tout_texte_survit(title in "\\PC{1,40}", content in any::<String>()) {
            let mut item = note(Id::random(), &title, &content);
            item.updated_at = NOW;
            let plain = encode(&item).unwrap();
            prop_assert_eq!(decode::<Item>(&plain, item.id, item.compartment()).unwrap(), item.clone());
            prop_assert!(view(&plain, item.id, item.compartment(), true).is_ok());
        }

        #[test]
        fn un_clair_quelconque_ne_panique_pas(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = view(&bytes, Id::random(), Compartment::System, true);
            let _ = split_compartment(&bytes);
        }
    }
}
