//! Fichiers confidentiels : chiffrement par blocs, intégrité, écriture atomique.
//!
//! Un fichier est rangé dans `blobs/<uuid>.kfb` : la magie `KFB1`, puis un flux
//! [`keyforge_crypto::stream`] sous une clé qui ne sert qu'à lui. Sa clé, son nom, sa
//! taille et l'empreinte de son clair vivent dans son [`keyforge_domain::FileRecord`],
//! lui-même chiffré dans la base : le disque ne montre qu'un identifiant aléatoire et une
//! taille approchée.
//!
//! La mémoire utilisée ne dépend jamais de la taille d'un fichier (deux blocs de 64 Kio),
//! sauf dans [`BlobStore::read`], qui est borné.

mod error;
mod name;
mod store;
pub mod stream;
mod temp;
#[cfg(test)]
mod tests;
mod track;

pub use error::{FilesError, Result};
pub use name::safe_file_name;
pub use store::{BlobReader, BlobStore, BlobWriter, DEFAULT_MAX_SIZE, NewFile, OnExisting, READ_MAX, Sweep};
pub use temp::{parent, sweep_temporaries, temporary, write_atomically};
pub use track::{Progress, Step, Tracked, Tracker};
