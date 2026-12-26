//! Le pont Swift de KeyForge : l'API de `keyforge-core`, par UniFFI.
//!
//! Aucune règle métier ici : chaque appel convertit ses arguments, prend un verrou, lit l'heure du
//! système et la passe au cœur.
//!
//! - **Types du cœur** : décrits par `#[uniffi::remote]`, qui n'en crée pas de copie. Un champ
//!   ajouté dans le cœur et oublié ici empêche de compiler. Ceux qui ne passent pas tels quels
//!   (emprunts, champs privés, tables) ont un équivalent dans le module qui les rend.
//! - **Secrets** : dans des champs `SecretString` ou `SecretBytes`, et nulle part ailleurs. Les
//!   copies faites en passant la frontière sont effacées quand elles sont libérées ([`ALLOCATOR`]).
//!   Celles que Swift garde ne peuvent pas l'être.
//! - **Paniques** : arrêtées à chaque appel ([`guard`]), sans leur message, qui pourrait citer un
//!   texte de l'utilisateur.
//! - Tout appel est synchrone : l'app les fait hors du fil principal.

mod autofill;
mod backup;
mod codes;
mod dashboard;
mod documents;
mod error;
mod generator;
mod guard;
mod identities;
mod items;
mod migration;
mod privacy;
mod projects;
mod session;
mod sharing;
mod sync;
#[cfg(test)]
mod tests;
mod tracking;
mod transfer;
mod types;

uniffi::setup_scaffolding!();

// Sous l'allocateur : le système. Dans les tests, un témoin qui regarde ce qui lui est rendu.
#[cfg(test)]
use keyforge_memwatch::Watcher as Base;
#[cfg(not(test))]
use std::alloc::System as Base;

/// Efface toute mémoire rendue. UniFFI passe les textes par des tampons qu'il libère sans les
/// effacer : sans ceci, chaque mot de passe lu par Swift resterait dans la mémoire de l'app.
///
/// Une seule déclaration, celle de l'app : c'est elle que les tests observent.
#[global_allocator]
static ALLOCATOR: zeroizing_alloc::ZeroAlloc<Base> = zeroizing_alloc::ZeroAlloc(Base);
