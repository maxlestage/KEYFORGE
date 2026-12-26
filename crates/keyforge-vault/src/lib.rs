//! Coffres multiples : ouverture, entrées, historique, recherche, rotation des clés.
//!
//! [`VaultEngine`] est la seule porte vers les enregistrements : il détient les clés de
//! données, scelle et ouvre, et tient le **manifeste** qui rend visible tout enregistrement
//! retiré, ajouté ou remplacé par une ancienne version.
//!
//! Trois règles guident le code.
//!
//! - **Une écriture est entière ou nulle**, sur le disque comme en mémoire : chaque
//!   changement passe par une [`VaultTx`], qui tient un journal d'annulation et n'est
//!   confirmée qu'après la validation de la base.
//! - **Ce qui s'écrit a été relu** : un enregistrement est décodé et comparé avant d'être
//!   scellé.
//! - **Rien ne disparaît sans être demandé** : un type inconnu est refusé, une base plus
//!   ancienne est signalée, une clé de fichier vit tant qu'une entrée la cite.
//!
//! # Ce qui reste en mémoire, coffre ouvert
//!
//! Les clés, les entrées (pour la recherche) et les coffres. Les versions passées, les clés
//! privées, les sessions et le reste sont relus à la demande. [`VaultEngine`] ne se verrouille
//! pas : le détruire efface les clés et les secrets (types `Secret…` et `SymmetricKey`).
//! Les tampons JSON de cette crate sont effacés eux aussi. Une limite connue : `serde_json`
//! recopie dans un tampon interne, non effacé, les textes qui contiennent un caractère
//! échappé (`"`, `\`, saut de ligne) ; et les titres, sites et identifiants sont de simples
//! `String` du domaine.

mod codec;
mod engine;
mod error;
mod filter;
mod fold;
mod items;
mod keys;
mod manifest;
mod search;
mod state;
mod tx;
mod vaults;

pub use engine::{VaultEngine, VerifyReport};
pub use error::{IntegrityFault, Result, VaultError};
pub use filter::{ItemFilter, ItemState, folder_names};
pub use fold::fold;
pub use items::{HISTORY_MAX, Saved, TRASH_DAYS};
pub use keys::MasterKeys;
pub use manifest::KeyDates;
pub use tx::{Removed, VaultTx};
pub use vaults::DEFAULT_VAULT;
