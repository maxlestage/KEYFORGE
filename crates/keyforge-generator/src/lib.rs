//! Générateur universel de secrets, sans biais, à entropie calculée.
//!
//! Les modes de KeyForge 1 (mot de passe, phrase, PIN, charabia) suivent les mêmes
//! règles que `Generator.swift` : mêmes jeux de caractères, mêmes plages, longueurs
//! hors plage ramenées à la borne. S'y ajoutent les clés d'API, les jetons, les codes de
//! secours, les UUID, les octets bruts et les modèles personnalisés.
//!
//! - Le hasard vient de [`keyforge_crypto::system_random`], tiré par rejet
//!   ([`keyforge_crypto::uniform`]) : jamais de modulo.
//! - L'entropie annoncée est celle du **procédé de tirage**, supposé connu de
//!   l'attaquant ; ce n'est pas une estimation faite sur le résultat.
//! - Rien n'est mémorisé : un secret généré n'existe que dans la valeur rendue.
//!
//! [`analyze`] estime, à l'inverse, la solidité d'un mot de passe choisi par quelqu'un.
//!
//! ```
//! use keyforge_domain::Millis;
//! use keyforge_generator::{Profile, StrengthLevel, generate};
//!
//! let secret = generate(&Profile::Website.recipe(), Millis(0))?;
//! assert_eq!(secret.value.expose().chars().count(), 20);
//! assert_eq!(secret.strength(), StrengthLevel::Excellent);
//! # Ok::<(), keyforge_generator::GeneratorError>(())
//! ```

mod analyzer;
mod api_key;
mod charset;
mod crack_time;
mod draw;
mod entropy;
mod error;
mod gibberish;
mod passphrase;
mod password;
mod pin;
mod profile;
mod recipe;
mod recovery;
mod secret;
mod template;
mod token;
mod uuid;
mod wordlist;

pub use analyzer::{Criterion, PasswordAnalysis, analyze};
pub use api_key::{ApiKeyOptions, KeyAlphabet, api_key};
pub use charset::CharacterClass;
pub use crack_time::{GUESSES_PER_SECOND, crack_seconds, describe_bits, describe_seconds};
pub use entropy::{StrengthLevel, entropy_bits, strength_progress};
pub use error::{GeneratorError, Result, TemplateProblem};
pub use gibberish::{GibberishOptions, gibberish};
pub use passphrase::{PassphraseOptions, PassphraseSeparator, passphrase};
pub use password::{PasswordOptions, password};
pub use pin::{PinOptions, pin};
pub use profile::Profile;
pub use recipe::{Mode, Recipe, generate, generate_with};
pub use recovery::{CodeAlphabet, RecoveryCodeSet, RecoveryOptions, recovery_codes};
pub use secret::{GeneratedBytes, GeneratedSecret};
pub use template::{Template, TemplateOptions, template};
pub use token::{TokenEncoding, TokenOptions, random_secret_bytes, token};
pub use uuid::{UuidOptions, UuidVersion, uuid};
pub use wordlist::WordList;
