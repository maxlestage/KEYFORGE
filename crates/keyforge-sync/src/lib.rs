//! La synchronisation par le trousseau iCloud (contrat, section 11) : éléments scellés et fusion.
//!
//! Crate pure : ni base, ni trousseau, ni réseau. Elle reçoit ce que contient l'appareil et ce
//! que contient le trousseau, et rend un [`Plan`]. iOS transporte les éléments ; l'app les lit et
//! les écrit ; `keyforge-core` applique le plan à la base.
//!
//! # Une synchronisation
//!
//! 1. Lire **tous** les éléments du service dans le trousseau.
//! 2. [`plan`], avec le contenu de la base et le [`SyncState`] qu'elle garde.
//! 3. En **une** transaction : `write`, `history`, `remove`, puis `state`.
//! 4. Transaction validée : écrire `publish` (dans l'ordre) et effacer `unpublish`.
//!
//! La refaire ne change rien. À lancer à l'ouverture, quand l'app revient au premier plan, et
//! après un changement.
//!
//! ```
//! use keyforge_domain::{Item, Login, Millis, Payload, Vault};
//! use keyforge_sync::{Kind, Legacy, Local, SyncKey, SyncState, Write, plan};
//!
//! # fn main() -> Result<(), keyforge_sync::SyncError> {
//! let now = Millis(1_798_761_600_000);
//! let key = SyncKey::generate()?; // rangée dans le trousseau iCloud
//!
//! // L'iPhone active la synchronisation : tout est publié.
//! let vaults = [Vault::new("Personnel", now)];
//! let items = [Item::new(vaults[0].id, "Banque", Payload::Login(Login::default()), now)];
//! let iphone = Local { vaults: &vaults, items: &items, ..Local::default() };
//! let sent = plan(&key, &SyncState::new(), &iphone, &Legacy::default(), &[], now)?;
//! assert!(sent.is_local_noop());
//! let mut keychain = sent.publish;
//! assert_eq!(keychain.len(), 2);
//!
//! // L'iPad reçoit le coffre, puis son entrée.
//! let received = plan(&key, &SyncState::new(), &Local::default(), &Legacy::default(), &keychain, now)?;
//! assert_eq!(received.write, [Write::Vault(vaults[0].clone()), Write::Item(items[0].clone())]);
//! assert!(received.is_remote_noop());
//!
//! // Il efface l'entrée : la trace part de l'état, dans la transaction qui l'efface.
//! let mut state = received.state;
//! state.delete_item(&items[0], Millis(now.0 + 1));
//! let ipad = Local { vaults: &vaults, ..Local::default() };
//! let deletion = plan(&key, &state, &ipad, &Legacy::default(), &keychain, now)?.publish.remove(0);
//! keychain.retain(|element| element.name != deletion.name);
//! keychain.push(deletion);
//!
//! // L'iPhone l'apprend.
//! let learned = plan(&key, &sent.state, &iphone, &Legacy::default(), &keychain, now)?;
//! assert_eq!(learned.remove, [(Kind::Item, items[0].id)]);
//! # Ok(())
//! # }
//! ```
//!
//! # Ce que l'appelant doit faire
//!
//! - **Une suppression se dit** au moment où elle a lieu, dans la même transaction, que la
//!   synchronisation soit active ou non : [`SyncState::delete_vault`] et
//!   [`SyncState::delete_item`] pour chacune de ses entrées, [`SyncState::delete_project`],
//!   [`SyncState::expire_item`] quand la corbeille se vide seule. Un enregistrement qui manque
//!   sans trace n'est pas supprimé : il est réécrit ici s'il est dans le trousseau.
//! - **Une restauration se dit** aussi ([`SyncState::restored`]) : sinon une suppression plus
//!   ancienne, faite ailleurs et pas encore connue ici, reprendrait ce que l'utilisateur vient de
//!   ramener.
//! - Écrire les enregistrements **tels quels** (`put`), sans toucher à leurs dates.
//! - Donner toutes les entrées, documents compris : ils ne voyagent pas, mais un coffre qui en
//!   contient un n'est pas vide.
//! - Couper : effacer du trousseau tous les éléments et la clé ; garder l'état, après
//!   [`SyncState::leave`]. Au retour, tout est republié.
//! - Ranger l'état en morceaux ([`SyncState::to_parts`]) : une suppression, ou une entrée modifiée,
//!   n'en récrit qu'un.
//!
//! # La fusion
//!
//! Chaque enregistrement a une version : une date, et un contenu ou une trace de suppression. La
//! plus grande gagne : la plus récente ; à égalité, une suppression ; puis l'empreinte du
//! contenu. C'est un ordre total, le même partout : fusionner est commutatif, associatif et
//! idempotent, et les appareils convergent quel que soit l'ordre de livraison.
//!
//! - **Horloges.** La date d'une version est celle de l'enregistrement, sauf si le changement
//!   suit une version que cet appareil connaissait déjà : il est alors daté après elle, même
//!   si l'horloge retarde. Un appareil à l'heure de 2099 ne bloque donc personne, et une date
//!   absurde est ramenée à une date qui laisse la place de la suivante. Cette date vit dans l'état
//!   et dans l'élément ; `updated_at` n'est jamais réécrit.
//! - **Coffre supprimé ici, entrée ajoutée là.** La trace d'un coffre n'emporte aucune entrée. Tant
//!   qu'une entrée y vit, le coffre reste (ou revient) sur tous les appareils ; il part quand il est
//!   vide. S'il ne reste aucun coffre, tous gardent le même.
//! - **Coffres nés séparément.** Deux coffres du même nom, chacun sur son appareil avant sa
//!   première synchronisation, se joignent : le plus ancien absorbe l'autre et ses entrées,
//!   qui gardent leurs identifiants. Deux coffres du même nom créés ensuite restent distincts.
//! - **Livraison incomplète.** Une entrée arrivée avant son coffre attend
//!   ([`Reason::VaultMissing`]). Rien n'est publié à sa place.
//! - **Traces.** Chaque appareil oublie une trace un an après l'avoir vue dans le trousseau, et l'en
//!   efface. D'une fusion à la suivante elle vieillit de trente jours au plus : une horloge fausse
//!   un instant n'en efface aucune. Un appareil absent plus longtemps ramène donc ce qu'il avait
//!   gardé : mieux vaut une entrée à supprimer deux fois qu'une entrée perdue.
//! - **Sauvegarde restaurée.** Ce qu'elle ramène est un choix : il l'emporte sur toute suppression
//!   faite avant la restauration, même apprise ensuite, pendant soixante jours de synchronisation,
//!   comptés comme l'âge des traces. Contre un contenu vivant, les dates décident, comme toujours :
//!   une vieille sauvegarde n'écrase pas une entrée modifiée depuis.
//! - **KeyForge 1.** L'ancienne app ne voyait qu'une partie d'une entrée : la modifier là-bas ne
//!   touche ni son coffre, ni ses étiquettes, ni ses champs, ni ses autres sites
//!   ([`adopt_keyforge_1`]). L'y supprimer la met ici à la corbeille, sur tous les appareils. Si
//!   elle n'est pas encore arrivée, l'état s'en souvient.
//! - **Historique.** Le contenu remplacé d'une entrée est dans [`Plan::history`], comme celui qu'un
//!   autre appareil avait publié et qui va être recouvert sans avoir été vu ici.
//!
//! # Ce que voit un observateur du trousseau
//!
//! Le nombre d'éléments (coffres, projets, entrées, réglages et suppressions de l'année, sans les
//! distinguer), le moment où chacun change, donc ceux qui changent ensemble, et sa taille à la
//! puissance de deux supérieure, 1 Kio au moins : un identifiant, une passkey et une trace de
//! suppression se ressemblent, une longue note ou un certificat se remarquent. Le nom est le même
//! tant que vit la clé, et ne dit rien de l'identifiant ; le numéro de la clé, en clair, dit
//! seulement quels éléments en partagent une.
//!
//! Un élément recopié sous un autre nom ne s'ouvre pas. Un élément remis dans une version plus
//! ancienne s'ouvre, mais perd contre ce que les appareils ont déjà vu, et l'un d'eux le
//! recouvre ; seul un appareil neuf s'y tromperait, jusqu'à la synchronisation d'un autre.
//!
//! # Changer le domaine
//!
//! Un champ inconnu fait ignorer l'élément sur les appareils pas à jour, sans jamais l'abîmer.
//! Un champ neuf dont la valeur par défaut est vide (`None`, `false`, `""`, `[]`) n'est pas écrit
//! tant qu'il ne sert pas : lui donner une telle valeur évite de tout rendre illisible d'un coup.

mod element;
mod error;
mod key;
mod plan;
mod scope;
mod state;
mod version;

pub use element::{Element, MAX_ELEMENT};
pub use error::{Result, SyncError};
pub use key::SyncKey;
pub use plan::{Ignored, Legacy, Local, MAX_ELEMENTS, Plan, Reason, Write, adopt_keyforge_1, plan};
pub use scope::{Kind, item_travels};
pub use state::SyncState;
