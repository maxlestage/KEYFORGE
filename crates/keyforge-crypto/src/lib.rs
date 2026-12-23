//! La façade cryptographique de KeyForge : le seul endroit du cœur qui appelle des
//! algorithmes. Aucun n'est écrit ici ; ils viennent de RustCrypto et de Brocolis 🥦
//! (`brocolis-proto`), qui garde ses propres formats et protocoles.
//!
//! | Besoin | Construction |
//! |---|---|
//! | Enregistrement, clé enveloppée | XChaCha20-Poly1305, nonce aléatoire de 192 bits ([`seal`]) |
//! | Fichier | XChaCha20-Poly1305 par blocs, construction STREAM ([`stream`]) |
//! | Dérivation | HKDF-SHA-256 ([`SymmetricKey::derive`]) |
//! | Phrase secrète, messages, identités | Brocolis ([`brocolis`]) |
//!
//! Chaque chiffrement est lié à son usage par un [`Context`] : un chiffré déplacé (autre
//! enregistrement, autre coffre, autre version) ne s'ouvre pas.

pub mod brocolis;
mod context;
mod error;
mod hash;
mod key;
mod random;
pub mod replay;
mod seal;
pub mod stream;

pub use context::Context;
pub use error::{CryptoError, Result};
pub use hash::{Sha256Hasher, constant_time_eq, fingerprint, hex, sha256};
pub use key::SymmetricKey;
pub use random::{Random, random_bytes, system_random, uniform};
pub use seal::{SEAL_OVERHEAD, open, seal, unwrap_key, wrap_key};
