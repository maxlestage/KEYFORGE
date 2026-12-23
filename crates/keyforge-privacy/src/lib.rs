//! Politique de confidentialité : verrouillage, presse-papiers, accès.
//!
//! [`Policy`] porte les réglages ; ses méthodes prennent les décisions, sans rien exécuter :
//! l'application verrouille, efface et demande Face ID quand elles le disent. L'heure est
//! toujours un argument.
//!
//! Deux règles valent partout :
//! - **le doute verrouille** : une horloge qui recule, un état incohérent, donnent la réponse
//!   la plus stricte ;
//! - **aucun réglage hors bornes n'est appliqué** : une politique relue est ramenée dans ses
//!   bornes, et un champ absent prend sa valeur sûre par défaut.

mod decision;
mod level;
mod policy;
mod setting;

pub use decision::{Action, LockReason, SessionTimes};
pub use level::Level;
pub use policy::{Policy, PrivacyError, Result};
pub use setting::{Setting, SettingInfo};
