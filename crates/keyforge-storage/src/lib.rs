//! Base locale transactionnelle (redb) : ne voit que des octets scellés.
//!
//! Cette crate ne connaît ni les clés, ni le contenu : elle range des octets dans trois
//! tables ([`Table`]) et garantit quatre choses.
//!
//! - **Tout ou rien** : [`Store::write`] valide tout ce que sa fermeture a écrit, ou rien.
//! - **Durable** : quand [`Store::write`] rend `Ok`, les octets sont sur le support
//!   (validation en deux temps, une synchronisation avant et une après).
//! - **Vérifiée** : [`Store::open`] contrôle la somme de chaque page avant de s'y fier. Un
//!   fichier vide, tronqué, abîmé ou d'un autre format donne une erreur typée.
//! - **Jamais de panique** : redb peut paniquer sur un fichier modifié hors de lui. Chaque
//!   appel est isolé (voir le module `fuse`) ; une panique devient
//!   [`StorageError::Corrupted`] et la base refuse tout jusqu'à sa réouverture.
//!
//! Les sommes de contrôle de redb détectent un accident, pas un adversaire :
//! l'authenticité vient des sceaux et du manifeste de `keyforge-vault`.

mod error;
mod fuse;
mod store;
mod table;
mod tx;

pub use error::{Result, StorageError};
/// Le support d'une base ([`Store::with_backend`]) et son erreur, tels que redb les définit.
pub use redb::{BackendError, StorageBackend};
pub use store::Store;
pub use table::{MAX_KEY, MAX_VALUE, RECORD_KEY, SCHEMA, SCHEMA_KEY, Table};
pub use tx::{ReadTx, WriteTx};
