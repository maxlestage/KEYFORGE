//! Modèles métier, règles de validation et types de secrets de KeyForge.
//!
//! Cette crate ne chiffre rien et n'écrit rien : elle définit ce que les autres
//! manipulent. Règles suivies partout :
//! - un secret est un [`SecretString`] ou un [`SecretBytes`] : effacé de la mémoire à la
//!   destruction, masqué par `Debug`, comparé en temps constant ;
//! - aucune erreur ne contient de secret ;
//! - l'heure ([`Millis`]) est fournie par l'appelant.

mod error;
mod id;
mod item;
mod record;
mod secret;

pub use error::{DomainError, Result};
pub use id::{Id, Millis};
pub use item::{
    ApiSecret, Certificate, CustomField, Document, IdentityRef, Item, ItemKind, Limits, Login, Otp, Passkey,
    Payload, Payment, RecoveryCode, RecoveryCodes, SecureNote, SshKey,
};
pub use record::{
    BackupMode, BackupRecord, Compartment, Contact, ContactStatus, Event, EventKind, FileRecord, Identity,
    IdentityStatus, IdentityType, KeyMaterial, Message, Project, PublicKey, PublicKeyAlgorithm, Record,
    RecordKind, Revision, Settings, ShareSession, SyncPart, Vault,
};
pub use secret::{SecretBytes, SecretString};
