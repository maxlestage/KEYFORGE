//! Codes de validation (TOTP, RFC 6238 ; HOTP, RFC 4226 ; Steam), liens `otpauth://`,
//! exports de Google Authenticator et codes de secours.
//!
//! Tout se calcule sur l'appareil, à partir du secret et de l'heure que donne l'appelant.
//! Le lien rendu par [`Otp::uri`] est ce que le coffre garde ; il se relit à l'identique.
//!
//! HMAC est appelé ici directement (exception nommée du contrat) : c'est l'algorithme
//! imposé par les sites, pas une protection du coffre.

mod base32;
mod code;
mod error;
mod migration;
mod otp;
mod protobuf;
mod recovery;
mod uri;

pub use code::{Algorithm, grouped};
pub use error::{AuthError, Result};
pub use migration::{Migration, SkippedEntry, is_migration, parse_migration};
pub use otp::{CodeFormat, MAX_LOOK_AHEAD, MAX_WINDOW, Otp, OtpKind};
pub use recovery::{consume, consume_matching, next_unused, parse_list, release, remaining};
