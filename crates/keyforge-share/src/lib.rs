//! Partage par Brocolis v4 : contacts, sessions, messages, fichiers.
//!
//! Le protocole est celui de `brocolis-proto` (X25519 + ML-KEM-768 à chaque tour,
//! en-têtes chiffrés) : cette crate ne fait que l'appeler, choisir la bonne session, dire
//! qui a écrit, et donner un sens au texte transporté.
//!
//! # Rien n'est écrit ici
//!
//! Chaque fonction prend l'état (clé de l'appareil, sessions, contacts) et rend le résultat
//! **avec les enregistrements à écrire**. L'appelant les écrit en une seule transaction,
//! puis seulement montre le résultat :
//! - à l'envoi, écrire [`Sent::session`] **avant** de donner le jeton. Un état perdu après
//!   coup ferait chiffrer deux messages différents par la même clé ;
//! - à la réception, écrire [`Received::key`] (la mémoire des premiers messages déjà lus)
//!   et [`Received::session`] ensemble.
//!
//! En cas d'erreur, aucun état n'est rendu : il n'y a rien à écrire.
//!
//! # Ce que le protocole impose
//!
//! - Tant que le correspondant n'a pas répondu, chaque message d'une session répète son
//!   préambule (type 0x01) : plusieurs « premiers messages » d'une même session sont
//!   normaux, et vont à la session déjà ouverte.
//! - Deux personnes qui s'écrivent en même temps ouvrent deux sessions. Les deux restent
//!   lisibles ; l'envoi reprend la dernière utilisée, donc les deux côtés convergent.
//! - KeyForge 1 et le site n'ouvrent que des messages autonomes, un par session : leur
//!   écrire avec [`Delivery::Standalone`].

mod body;
mod bundle;
mod contact;
mod error;
mod file;
mod keys;
mod receive;
mod send;
mod session;
#[cfg(test)]
mod tests;

pub use body::{Body, MAX_TEXT, SharedItem};
pub use bundle::PublicBundle;
pub use contact::{
    AddedContact, IdentityChange, UpdatedContact, add_contact, reinstate_contact, revoke_contact,
    same_fingerprint, update_bundle, verify_contact,
};
pub use error::{Result, ShareError};
pub use file::{SharedFile, open_file, seal_file};
pub use keys::{Rotation, needs_rotation, own_bundle, purge_key, rotate};
pub use receive::{Received, Sender, Trust, find_messages, has_message, no_message, receive, recognize};
pub use send::{Delivery, Sent, send};
pub use session::{SESSION_RETENTION_DAYS, SESSIONS_MAX, SessionPurge, purge_sessions};
