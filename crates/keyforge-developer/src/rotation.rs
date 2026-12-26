use crate::{DeveloperError, Result};
use keyforge_crypto::Random;
use keyforge_domain::{ApiSecret, Id, Item, Millis, Payload, SecretString};
use keyforge_generator::{Recipe, generate_with};

/// La plus longue période de renouvellement, en jours (dix ans).
pub const MAX_ROTATION_DAYS: u32 = 3_650;

/// Où en est le renouvellement d'un secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotationState {
    /// Aucune échéance.
    Unscheduled,
    /// À renouveler plus tard.
    UpToDate {
        /// L'échéance.
        due: Millis,
    },
    /// L'échéance approche.
    DueSoon {
        /// L'échéance.
        due: Millis,
    },
    /// L'échéance est passée.
    Overdue {
        /// L'échéance.
        due: Millis,
    },
}

fn api_secret(item: &Item) -> Option<&ApiSecret> {
    match &item.payload {
        Payload::ApiSecret(secret) => Some(secret),
        _ => None,
    }
}

/// L'échéance d'un secret de développement : la plus proche entre sa période de
/// renouvellement et la date d'expiration choisie. `None` si rien n'est prévu, ou si
/// l'entrée n'est pas un secret de développement.
pub fn next_rotation(item: &Item) -> Option<Millis> {
    match api_secret(item)?.rotate_every_days {
        // Une période nulle (données venues d'ailleurs) serait échue pour toujours.
        Some(0) => item.expires_at,
        _ => item.effective_expiry(),
    }
}

/// L'état du renouvellement à `now`. Bientôt : dans `soon_days` jours ou moins.
pub fn rotation_state(item: &Item, now: Millis, soon_days: u32) -> RotationState {
    match next_rotation(item) {
        None => RotationState::Unscheduled,
        Some(due) if due <= now => RotationState::Overdue { due },
        Some(due) if due <= now.plus_days(soon_days.into()) => RotationState::DueSoon { due },
        Some(due) => RotationState::UpToDate { due },
    }
}

/// Un secret à renouveler. Sans sa valeur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueSecret {
    /// L'entrée.
    pub item: Id,
    /// Le nom de la variable.
    pub name: String,
    /// Son projet.
    pub project: Option<Id>,
    /// Son environnement.
    pub environment: String,
    /// L'échéance.
    pub due: Millis,
    /// Vrai si l'échéance est passée ; faux si elle approche.
    pub overdue: bool,
}

/// Les secrets en usage échus ou qui le seront dans `soon_days` jours, le plus urgent
/// d'abord.
pub fn due_secrets(items: &[Item], now: Millis, soon_days: u32) -> Vec<DueSecret> {
    let mut due: Vec<DueSecret> = items
        .iter()
        .filter(|item| item.is_active())
        .filter_map(|item| {
            let secret = api_secret(item)?;
            let (due, overdue) = match rotation_state(item, now, soon_days) {
                RotationState::Overdue { due } => (due, true),
                RotationState::DueSoon { due } => (due, false),
                RotationState::UpToDate { .. } | RotationState::Unscheduled => return None,
            };
            Some(DueSecret {
                item: item.id,
                name: secret.name.clone(),
                project: secret.project,
                environment: secret.environment.clone(),
                due,
                overdue,
            })
        })
        .collect();
    due.sort_by(|a, b| a.due.cmp(&b.due).then_with(|| a.name.cmp(&b.name)));
    due
}

/// De un jour à [`MAX_ROTATION_DAYS`], ou jamais.
pub(crate) fn check_period(every_days: Option<u32>) -> Result<()> {
    if every_days.is_some_and(|days| !(1..=MAX_ROTATION_DAYS).contains(&days)) {
        return Err(DeveloperError::InvalidPeriod);
    }
    Ok(())
}

/// Choisit la période de renouvellement (`None` : jamais), et rend l'entrée modifiée.
pub fn set_rotation(item: &Item, every_days: Option<u32>, now: Millis) -> Result<Item> {
    check_period(every_days)?;
    let mut item = item.clone();
    let Payload::ApiSecret(secret) = &mut item.payload else { return Err(DeveloperError::NotAnApiSecret) };
    secret.rotate_every_days = every_days;
    item.updated_at = now;
    Ok(item)
}

/// Remplace la valeur d'un secret, et rend l'entrée à enregistrer. Date le renouvellement
/// (`rotated_at`) : la période repart de `now`. L'ancienne valeur reste dans l'historique
/// du coffre, qui garde la version remplacée.
///
/// `expires_at` est l'expiration de la **nouvelle** valeur : celle de l'ancienne n'a plus
/// de sens et n'est jamais reprise d'office.
pub fn renew(item: &Item, value: SecretString, expires_at: Option<Millis>, now: Millis) -> Result<Item> {
    let current = api_secret(item).ok_or(DeveloperError::NotAnApiSecret)?;
    if value.is_empty() {
        return Err(DeveloperError::EmptyValue);
    }
    if value == current.value {
        return Err(DeveloperError::SameValue);
    }
    if expires_at.is_some_and(|at| at <= now) {
        return Err(DeveloperError::PastExpiry);
    }
    let mut item = item.clone();
    if let Payload::ApiSecret(secret) = &mut item.payload {
        secret.value = value;
        secret.rotated_at = Some(now);
    }
    item.expires_at = expires_at;
    item.updated_at = now;
    item.validate()?;
    Ok(item)
}

/// Renouvelle un secret que l'on choisit soi-même, avec une valeur tirée de `rng` selon
/// `recipe`. Une clé émise par un service se renouvelle chez lui : [`renew`].
pub fn renew_with_recipe(
    item: &Item,
    recipe: &Recipe,
    expires_at: Option<Millis>,
    now: Millis,
    rng: &mut (impl Random + ?Sized),
) -> Result<Item> {
    renew(item, generate_with(recipe, now, rng)?.value, expires_at, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_project;
    use crate::project::tests::secret;
    use keyforge_domain::Limits;
    use keyforge_generator::Profile;
    use keyforge_testkit::{NOW, deterministic, note};

    fn scheduled(name: &str, every_days: Option<u32>) -> Item {
        let project = new_project("Boutique", NOW).unwrap();
        set_rotation(&secret(&project, "production", name, "ancienne"), every_days, NOW).unwrap()
    }

    #[test]
    fn etats() {
        let item = scheduled("CLE", Some(30));
        let due = NOW.plus_days(30);
        for (days, expected) in [
            (0, RotationState::UpToDate { due }),
            (22, RotationState::UpToDate { due }),
            (23, RotationState::DueSoon { due }),
            (29, RotationState::DueSoon { due }),
            (30, RotationState::Overdue { due }),
            (99, RotationState::Overdue { due }),
        ] {
            assert_eq!(rotation_state(&item, NOW.plus_days(days), 7), expected, "{days}");
        }
        assert_eq!(rotation_state(&scheduled("CLE", None), NOW, 7), RotationState::Unscheduled);
        assert_eq!(rotation_state(&note(item.vault, "n", "x"), NOW, 7), RotationState::Unscheduled);
        // Une période nulle venue d'un import n'est pas une échéance.
        let mut zero = item.clone();
        let Payload::ApiSecret(s) = &mut zero.payload else { panic!() };
        s.rotate_every_days = Some(0);
        assert_eq!(rotation_state(&zero, NOW, 7), RotationState::Unscheduled);
        // Aucun débordement aux bornes.
        assert_eq!(rotation_state(&item, Millis(u64::MAX), u32::MAX), RotationState::Overdue { due });
    }

    #[test]
    fn liste_du_plus_urgent_au_moins_urgent() {
        let mut expiring = scheduled("JETON", None);
        expiring.expires_at = Some(NOW.plus_days(1));
        let mut trashed = scheduled("JETE", Some(1));
        trashed.trashed_at = Some(NOW);
        let items = [
            scheduled("BIENTOT", Some(5)),
            scheduled("ECHUE", Some(2)),
            expiring,
            trashed,
            scheduled("TARD", Some(90)),
        ];
        let due = due_secrets(&items, NOW.plus_days(2), 7);
        let shown: Vec<_> = due.iter().map(|d| (d.name.as_str(), d.overdue)).collect();
        assert_eq!(shown, [("JETON", true), ("ECHUE", true), ("BIENTOT", false)]);
        assert!(!format!("{due:?}").contains("ancienne"));
    }

    #[test]
    fn renouvellement() {
        let later = NOW.plus_days(40);
        let mut item = scheduled("CLE", Some(30));
        item.expires_at = Some(NOW.plus_days(35));
        let renewed = renew(&item, "nouvelle".into(), None, later).unwrap();
        let Payload::ApiSecret(secret) = &renewed.payload else { panic!() };
        assert_eq!(secret.value, "nouvelle".into());
        assert_eq!((secret.rotated_at, secret.rotate_every_days), (Some(later), Some(30)));
        assert_eq!((renewed.id, renewed.updated_at, renewed.expires_at), (item.id, later, None));
        assert_eq!(next_rotation(&renewed), Some(later.plus_days(30)));

        for (value, expires_at, error) in [
            ("", None, DeveloperError::EmptyValue),
            ("ancienne", None, DeveloperError::SameValue),
            ("nouvelle", Some(later), DeveloperError::PastExpiry),
        ] {
            assert_eq!(renew(&item, value.into(), expires_at, later), Err(error));
        }
        let long = "x".repeat(Limits::SECRET + 1).into();
        assert!(matches!(renew(&item, long, None, later), Err(DeveloperError::Domain(_))));
        let note = note(item.vault, "n", "x");
        assert_eq!(renew(&note, "y".into(), None, later), Err(DeveloperError::NotAnApiSecret));
        assert_eq!(set_rotation(&note, None, later), Err(DeveloperError::NotAnApiSecret));
        for days in [0, MAX_ROTATION_DAYS + 1] {
            assert_eq!(set_rotation(&item, Some(days), later), Err(DeveloperError::InvalidPeriod));
        }
    }

    #[test]
    fn renouvellement_par_recette() {
        let item = scheduled("CLE", None);
        let recipe = Profile::Developer.recipe();
        let mut rng = deterministic("renouveler");
        let renewed = renew_with_recipe(&item, &recipe, None, NOW, &mut rng).unwrap();
        let Payload::ApiSecret(secret) = &renewed.payload else { panic!() };
        assert_eq!(secret.value.len(), 32);
        assert_eq!(secret.rotated_at, Some(NOW));
    }
}
