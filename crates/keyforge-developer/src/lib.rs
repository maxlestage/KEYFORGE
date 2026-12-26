//! Secrets de développement : projets, environnements, .env, rotation.
//!
//! Un secret de développement est une entrée ([`keyforge_domain::Item`]) dont le contenu
//! est un [`keyforge_domain::ApiSecret`], rattachée à un [`keyforge_domain::Project`] et à
//! l'un de ses environnements. Cette crate reçoit des entrées et en rend : elle ne connaît
//! ni la base ni le coffre, et n'enregistre rien.
//!
//! - projets et environnements : [`new_project`], [`add_environment`], [`new_secret`]… ;
//! - fichiers `.env` : [`Dotenv`], [`plan_import`], [`export_dotenv`] ;
//! - renouvellement : [`due_secrets`], [`renew`], [`renew_with_recipe`] ;
//! - secrets de test, reconnaissables à leur préfixe : [`test_secret`] ;
//! - comparaison de deux environnements, par noms seulement : [`compare_environments`].

mod compare;
mod dotenv;
mod error;
mod project;
mod rotation;
mod test_secret;
mod transfer;

pub use compare::{EnvironmentComparison, compare_dotenv, compare_environments};
pub use dotenv::{Dotenv, Entry, Issue, IssueKind, is_valid_key};
pub use error::{DeveloperError, Result};
pub use project::{
    DEFAULT_ENVIRONMENTS, NewSecret, add_environment, assign_secret, new_project, new_secret,
    remove_environment, rename_environment, reorder_environments, secrets_in,
};
use rotation::check_period;
pub use rotation::{
    DueSecret, MAX_ROTATION_DAYS, RotationState, due_secrets, next_rotation, renew, renew_with_recipe,
    rotation_state, set_rotation,
};
pub use test_secret::{
    TEST_PREFIX, TestFill, TestSecretKind, fill_with_test_secrets, is_test_secret, test_secret,
};
pub use transfer::{DotenvExport, ImportPlan, SkipReason, Skipped, export_dotenv, plan_import};
