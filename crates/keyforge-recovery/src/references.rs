use keyforge_domain::{
    Contact, FileRecord, Id, Identity, IdentityStatus, Item, KeyMaterial, Payload, Project, Record,
    RecordKind, Revision, Vault,
};
use std::collections::HashMap;

/// Une référence vers un enregistrement absent. Ce n'est pas une erreur : c'est signalé.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Dangling {
    /// Le type de l'enregistrement qui fait référence.
    pub from_kind: RecordKind,
    /// L'enregistrement qui fait référence.
    pub from: Id,
    /// Le type de l'enregistrement absent.
    pub to_kind: RecordKind,
    /// L'enregistrement absent.
    pub to: Id,
}

/// Les identifiants à changer : ancien, nouveau.
pub(crate) type IdMap = HashMap<Id, Id>;

/// Un enregistrement et ce qu'il désigne : le seul endroit qui connaît les liens entre les
/// types, pour les suivre comme pour les réécrire.
pub(crate) trait Linked: Record {
    /// Ce qu'il désigne.
    fn references(&self) -> Vec<(RecordKind, Id)>;
    /// Remplace son identifiant et ceux qu'il désigne, quand ils sont dans `map`.
    fn remap(&mut self, map: &IdMap);
}

fn replace(id: &mut Id, map: &IdMap) {
    if let Some(new) = map.get(id) {
        *id = *new;
    }
}

macro_rules! without_references {
    ($($type:ty),*) => {$(
        impl Linked for $type {
            fn references(&self) -> Vec<(RecordKind, Id)> {
                Vec::new()
            }
            fn remap(&mut self, map: &IdMap) {
                replace(&mut self.id, map);
            }
        }
    )*};
}

without_references!(Vault, Contact, Project);

/// Le fichier d'une entrée « document ».
pub(crate) fn document_file(item: &Item) -> Option<Id> {
    match &item.payload {
        Payload::Document(document) => Some(document.file),
        _ => None,
    }
}

/// Le projet d'un secret de développement.
pub(crate) fn project(item: &Item) -> Option<Id> {
    match &item.payload {
        Payload::ApiSecret(secret) => secret.project,
        _ => None,
    }
}

impl Linked for Item {
    fn references(&self) -> Vec<(RecordKind, Id)> {
        let mut out = vec![(RecordKind::Vault, self.vault)];
        out.extend(match &self.payload {
            Payload::Document(document) => Some((RecordKind::File, document.file)),
            Payload::Identity(reference) => Some((RecordKind::Identity, reference.identity)),
            _ => project(self).map(|project| (RecordKind::Project, project)),
        });
        out
    }

    fn remap(&mut self, map: &IdMap) {
        replace(&mut self.id, map);
        replace(&mut self.vault, map);
        match &mut self.payload {
            Payload::Document(document) => replace(&mut document.file, map),
            Payload::Identity(reference) => replace(&mut reference.identity, map),
            Payload::ApiSecret(secret) => {
                if let Some(project) = &mut secret.project {
                    replace(project, map);
                }
            }
            _ => {}
        }
    }
}

impl Linked for Revision {
    /// L'entrée seulement : une version passée peut légitimement désigner un fichier ou un
    /// projet effacé depuis.
    fn references(&self) -> Vec<(RecordKind, Id)> {
        vec![(RecordKind::Item, self.item.id)]
    }

    fn remap(&mut self, map: &IdMap) {
        replace(&mut self.id, map);
        self.item.remap(map);
    }
}

impl Linked for Identity {
    fn references(&self) -> Vec<(RecordKind, Id)> {
        let mut out: Vec<_> = self.private_keys.iter().map(|key| (RecordKind::KeyMaterial, *key)).collect();
        if let IdentityStatus::Rotated { by, .. } = &self.status {
            out.push((RecordKind::Identity, *by));
        }
        out
    }

    fn remap(&mut self, map: &IdMap) {
        replace(&mut self.id, map);
        self.private_keys.iter_mut().for_each(|key| replace(key, map));
        if let IdentityStatus::Rotated { by, .. } = &mut self.status {
            replace(by, map);
        }
    }
}

impl Linked for KeyMaterial {
    fn references(&self) -> Vec<(RecordKind, Id)> {
        vec![(RecordKind::Identity, self.identity)]
    }

    fn remap(&mut self, map: &IdMap) {
        replace(&mut self.id, map);
        replace(&mut self.identity, map);
    }
}

impl Linked for FileRecord {
    fn references(&self) -> Vec<(RecordKind, Id)> {
        vec![(RecordKind::Vault, self.vault)]
    }

    fn remap(&mut self, map: &IdMap) {
        replace(&mut self.id, map);
        replace(&mut self.vault, map);
    }
}

/// Ajoute à `out` les références de `records` que `resolves` ne trouve pas.
pub(crate) fn find_dangling<'a, T: Linked + 'a>(
    records: impl IntoIterator<Item = &'a T>,
    resolves: &impl Fn(RecordKind, Id) -> bool,
    out: &mut Vec<Dangling>,
) {
    for record in records {
        for (to_kind, to) in record.references() {
            if !resolves(to_kind, to) {
                out.push(Dangling { from_kind: T::KIND, from: record.id(), to_kind, to });
            }
        }
    }
}
