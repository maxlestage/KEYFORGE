//! Identités, clés SSH, certificats, clés de signature, passkeys.
//!
//! | Module | Ce qu'il fait |
//! |---|---|
//! | [`ssh`] | clés SSH Ed25519 et P-256 : créer, importer, exporter, empreinte |
//! | [`x509`] | lire un certificat (sans jamais valider sa chaîne) et sa clé |
//! | [`signing`] | signer et vérifier un texte ou un fichier (Ed25519) |
//! | [`brocolis`] | l'identité post-quantique Brocolis v4 et ses clés pré-signées |
//! | [`legacy`] | reprendre l'identité Brocolis de KeyForge 1 |
//! | [`lifecycle`] | remplacer une identité, la révoquer |
//! | [`export`] | le texte public à partager |
//! | [`passkey`] | créer une passkey et répondre à un site (WebAuthn) |
//!
//! Une identité a deux moitiés : [`keyforge_domain::Identity`], publique, et
//! [`keyforge_domain::KeyMaterial`], secrète, rangée sous une autre clé. Le format de
//! `KeyMaterial::secret` dépend du type :
//!
//! | Type | `secret` |
//! |---|---|
//! | `Brocolis` | l'état JSON du `Device` de `brocolis-proto`, en UTF-8 |
//! | `Signing` | la graine Ed25519 (32 octets) |
//! | `Ssh` | la clé privée OpenSSH (PEM), sans phrase : la base la chiffre déjà |
//! | `Certificate` | la clé privée en PEM, telle que fournie |
//!
//! Les fonctions qui changent une identité rendent un nouvel état ou n'écrivent dans leurs
//! arguments qu'après avoir réussi : une erreur ne laisse jamais une moitié à jour.

mod armor;
pub mod brocolis;
mod cbor;
mod error;
pub mod export;
pub mod legacy;
pub mod lifecycle;
mod pair;
pub mod passkey;
pub mod signing;
pub mod ssh;
pub mod x509;

pub use error::{IdentityError, Result};
pub use pair::NewIdentity;
