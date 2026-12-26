use crate::{DeveloperError, Result, check_period, is_valid_key};
use keyforge_domain::{ApiSecret, Id, Item, Millis, Payload, Project, SecretString};

/// Les environnements d'un projet neuf.
pub const DEFAULT_ENVIRONMENTS: [&str; 3] = ["développement", "test", "production"];

/// Un projet neuf, avec les environnements habituels ([`DEFAULT_ENVIRONMENTS`]).
pub fn new_project(name: &str, now: Millis) -> Result<Project> {
    let project = Project {
        id: Id::random(),
        name: name.trim().to_owned(),
        description: String::new(),
        environments: DEFAULT_ENVIRONMENTS.map(str::to_owned).to_vec(),
        created_at: now,
        updated_at: now,
    };
    project.validate()?;
    Ok(project)
}

/// Deux noms d'environnement qui ne diffèrent que par la casse seraient confondus.
fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub(crate) fn check_environment(project: &Project, environment: &str) -> Result<()> {
    if project.environments.iter().any(|e| e == environment) {
        Ok(())
    } else {
        Err(DeveloperError::UnknownEnvironment)
    }
}

/// Remplace la liste des environnements, seulement si le projet reste valide.
fn apply(project: &mut Project, environments: Vec<String>, now: Millis) -> Result<()> {
    let changed = Project { environments, updated_at: now, ..project.clone() };
    changed.validate()?;
    *project = changed;
    Ok(())
}

/// Ajoute un environnement. Le nom est unique, sans tenir compte de la casse.
pub fn add_environment(project: &mut Project, name: &str, now: Millis) -> Result<()> {
    let name = name.trim();
    if project.environments.iter().any(|e| same_name(e, name)) {
        return Err(DeveloperError::DuplicateEnvironment);
    }
    let mut environments = project.environments.clone();
    environments.push(name.to_owned());
    apply(project, environments, now)
}

/// Renomme un environnement et rend les entrées à enregistrer avec le projet, dans la même
/// transaction : celles de la corbeille et des archives suivent aussi, pour que leur
/// restauration ne les laisse pas orphelines.
pub fn rename_environment(
    project: &mut Project,
    items: &[Item],
    from: &str,
    to: &str,
    now: Millis,
) -> Result<Vec<Item>> {
    check_environment(project, from)?;
    let to = to.trim();
    if project.environments.iter().any(|e| e != from && same_name(e, to)) {
        return Err(DeveloperError::DuplicateEnvironment);
    }
    let environments =
        project.environments.iter().map(|e| if e == from { to.to_owned() } else { e.clone() }).collect();
    apply(project, environments, now)?;
    let renamed = items.iter().filter(|item| belongs(item, project.id, from)).cloned().map(|mut item| {
        if let Payload::ApiSecret(secret) = &mut item.payload {
            secret.environment = to.to_owned();
        }
        item.updated_at = now;
        item
    });
    Ok(renamed.collect())
}

/// Retire un environnement vide (corbeille mise à part). Refusé s'il contient encore des
/// secrets.
pub fn remove_environment(project: &mut Project, items: &[Item], name: &str, now: Millis) -> Result<()> {
    check_environment(project, name)?;
    let left =
        items.iter().filter(|item| item.trashed_at.is_none() && belongs(item, project.id, name)).count();
    if left > 0 {
        return Err(DeveloperError::EnvironmentNotEmpty(left));
    }
    let environments = project.environments.iter().filter(|e| *e != name).cloned().collect();
    apply(project, environments, now)
}

/// Range les environnements dans l'ordre choisi. `order` cite chacun d'eux, une seule fois : une liste
/// qui en oublie un vient d'un écran périmé, et ne le supprime pas.
pub fn reorder_environments(project: &mut Project, order: &[String], now: Millis) -> Result<()> {
    let sorted = |names: &[String]| {
        let mut names = names.to_vec();
        names.sort_unstable();
        names
    };
    if sorted(order) != sorted(&project.environments) {
        return Err(DeveloperError::IncompleteOrder);
    }
    if order == project.environments {
        return Ok(());
    }
    apply(project, order.to_vec(), now)
}

/// La même entrée, rattachée à un environnement d'un projet, ou détachée (`None`) : elle garde alors le
/// nom de son environnement, comme après la suppression d'un projet. Sa valeur et ses dates de
/// renouvellement ne changent pas.
///
/// Son nom doit être celui d'une variable, et libre dans cet environnement : comme pour
/// [`new_secret`], un `.env` ne saurait pas porter les deux.
pub fn assign_secret(
    destination: Option<(&Project, &str)>,
    items: &[Item],
    item: &Item,
    now: Millis,
) -> Result<Item> {
    let mut assigned = item.clone();
    let Payload::ApiSecret(secret) = &mut assigned.payload else {
        return Err(DeveloperError::NotAnApiSecret);
    };
    let (project, environment) = match destination {
        Some((project, environment)) => {
            check_environment(project, environment)?;
            if !is_valid_key(&secret.name) {
                return Err(DeveloperError::InvalidKey);
            }
            let mut others = secrets_in(items, project.id, environment).into_iter();
            if item.is_active() && others.any(|(other, s)| other.id != item.id && s.name == secret.name) {
                return Err(DeveloperError::DuplicateSecret);
            }
            (Some(project.id), environment.to_owned())
        }
        None => (None, secret.environment.clone()),
    };
    if (secret.project, &secret.environment) != (project, &environment) {
        (secret.project, secret.environment) = (project, environment);
        assigned.updated_at = now;
    }
    Ok(assigned)
}

fn belongs(item: &Item, project: Id, environment: &str) -> bool {
    matches!(&item.payload,
        Payload::ApiSecret(s) if s.project == Some(project) && s.environment == environment)
}

/// Les secrets en usage d'un environnement, triés par nom, avec leur entrée.
pub fn secrets_in<'a>(items: &'a [Item], project: Id, environment: &str) -> Vec<(&'a Item, &'a ApiSecret)> {
    let mut found: Vec<_> = items
        .iter()
        .filter(|item| item.is_active() && belongs(item, project, environment))
        .filter_map(|item| match &item.payload {
            Payload::ApiSecret(secret) => Some((item, secret)),
            _ => None,
        })
        .collect();
    // À nom égal, le plus récent en dernier : c'est lui qui compte, comme dans un .env.
    found.sort_by(|(a, x), (b, y)| {
        x.name.cmp(&y.name).then(a.updated_at.cmp(&b.updated_at)).then(a.id.cmp(&b.id))
    });
    found
}

/// Ce qu'il faut pour créer un secret de développement.
#[derive(Clone, Debug)]
pub struct NewSecret<'a> {
    /// Le coffre qui le contiendra.
    pub vault: Id,
    /// L'environnement, qui doit exister dans le projet.
    pub environment: &'a str,
    /// Le nom de la variable (`STRIPE_SECRET_KEY`).
    pub name: &'a str,
    /// Le service qui l'a émis (peut être vide).
    pub service: &'a str,
    /// La valeur.
    pub value: SecretString,
    /// L'échéance que le service a donnée à cette valeur.
    pub expires_at: Option<Millis>,
    /// Tous les combien de jours le renouveler.
    pub rotate_every_days: Option<u32>,
}

impl<'a> NewSecret<'a> {
    /// Un secret sans service, ni échéance, ni rythme.
    pub fn new(vault: Id, environment: &'a str, name: &'a str, value: SecretString) -> Self {
        NewSecret { vault, environment, name, service: "", value, expires_at: None, rotate_every_days: None }
    }
}

/// Une entrée neuve pour ce projet. `items` sert à refuser un nom déjà pris dans
/// l'environnement. Une échéance passée ou une période hors bornes est refusée, comme au
/// renouvellement.
pub fn new_secret(project: &Project, items: &[Item], new: NewSecret<'_>, now: Millis) -> Result<Item> {
    check_environment(project, new.environment)?;
    if secrets_in(items, project.id, new.environment).iter().any(|(_, s)| s.name == new.name) {
        return Err(DeveloperError::DuplicateSecret);
    }
    build_secret(project.id, new, now)
}

pub(crate) fn build_secret(project: Id, new: NewSecret<'_>, now: Millis) -> Result<Item> {
    if !is_valid_key(new.name) {
        return Err(DeveloperError::InvalidKey);
    }
    check_period(new.rotate_every_days)?;
    if new.expires_at.is_some_and(|at| at <= now) {
        return Err(DeveloperError::PastExpiry);
    }
    let secret = ApiSecret {
        name: new.name.to_owned(),
        value: new.value,
        service: new.service.to_owned(),
        project: Some(project),
        environment: new.environment.to_owned(),
        rotated_at: None,
        rotate_every_days: new.rotate_every_days,
    };
    let mut item = Item::new(new.vault, new.name, Payload::ApiSecret(secret), now);
    item.expires_at = new.expires_at;
    item.validate()?;
    Ok(item)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{MAX_ROTATION_DAYS, next_rotation};
    use keyforge_domain::DomainError;
    use keyforge_testkit::{NOW, note};

    pub(crate) fn secret(project: &Project, environment: &str, name: &str, value: &str) -> Item {
        let new = NewSecret::new(Id::from_bytes([1; 16]), environment, name, value.into());
        build_secret(project.id, new, NOW).unwrap()
    }

    #[test]
    fn projet_neuf() {
        let project = new_project("  Boutique ", NOW).unwrap();
        assert_eq!(project.name, "Boutique");
        assert_eq!(project.environments, DEFAULT_ENVIRONMENTS);
        assert_eq!(new_project(" ", NOW), Err(DomainError::Missing("nom du projet").into()));
    }

    #[test]
    fn environnements() {
        let later = NOW.plus_days(1);
        let mut project = new_project("Boutique", NOW).unwrap();
        add_environment(&mut project, " recette ", later).unwrap();
        assert_eq!(project.environments.last().unwrap(), "recette");
        assert_eq!(project.updated_at, later);
        let before = project.clone();
        assert_eq!(add_environment(&mut project, "RECETTE", NOW), Err(DeveloperError::DuplicateEnvironment));
        assert!(matches!(add_environment(&mut project, "  ", NOW), Err(DeveloperError::Domain(_))));
        // Un refus ne change rien.
        assert_eq!(project, before);

        let other = new_project("Autre", NOW).unwrap();
        let mut trashed = secret(&project, "test", "VIEUX", "v");
        trashed.trashed_at = Some(NOW);
        let items = [
            secret(&project, "test", "A", "1"),
            secret(&other, "test", "A", "2"),
            note(other.id, "n", "x"),
            trashed,
        ];
        assert_eq!(
            remove_environment(&mut project, &items, "test", NOW),
            Err(DeveloperError::EnvironmentNotEmpty(1))
        );
        assert_eq!(
            rename_environment(&mut project, &items, "test", "Production", NOW),
            Err(DeveloperError::DuplicateEnvironment)
        );
        let changed = rename_environment(&mut project, &items, "test", "Test", later).unwrap();
        assert_eq!(changed.iter().map(|i| i.id).collect::<Vec<_>>(), [items[0].id, items[3].id]);
        assert!(changed.iter().all(|i| belongs(i, project.id, "Test") && i.updated_at == later));
        assert_eq!(
            remove_environment(&mut project, &items, "test", NOW),
            Err(DeveloperError::UnknownEnvironment)
        );
        remove_environment(&mut project, &[], "Test", NOW).unwrap();
        assert_eq!(project.environments, ["développement", "production", "recette"]);
    }

    #[test]
    fn secret_neuf() {
        let project = new_project("Boutique", NOW).unwrap();
        let items = [secret(&project, "test", "API_KEY", "x")];
        let new = |environment, name| NewSecret {
            service: "Stripe",
            ..NewSecret::new(Id::random(), environment, name, "valeur".into())
        };
        let item = new_secret(&project, &items, new("production", "API_KEY"), NOW).unwrap();
        assert_eq!(item.title, "API_KEY");
        assert!(!format!("{item:?}").contains("valeur"));
        for (new, error) in [
            (new("test", "API_KEY"), DeveloperError::DuplicateSecret),
            (new("absent", "API_KEY"), DeveloperError::UnknownEnvironment),
            (new("test", "clé"), DeveloperError::InvalidKey),
        ] {
            assert_eq!(new_secret(&project, &items, new, NOW), Err(error));
        }
    }

    #[test]
    fn echeance_et_rythme_des_l_ajout() {
        let project = new_project("Boutique", NOW).unwrap();
        let add = |expires_at, rotate_every_days| {
            let new = NewSecret::new(Id::random(), "test", "JETON", "valeur".into());
            let new = NewSecret { expires_at, rotate_every_days, ..new };
            new_secret(&project, &[], new, NOW)
        };
        let (soon, late) = (NOW.plus_days(20), NOW.plus_days(90));
        assert_eq!(next_rotation(&add(None, None).unwrap()), None);
        assert_eq!(next_rotation(&add(Some(soon), None).unwrap()), Some(soon));
        assert_eq!(next_rotation(&add(None, Some(90)).unwrap()), Some(late));
        assert_eq!(next_rotation(&add(Some(soon), Some(90)).unwrap()), Some(soon), "la plus proche");
        assert_eq!(add(Some(NOW), None), Err(DeveloperError::PastExpiry));
        for days in [0, MAX_ROTATION_DAYS + 1] {
            assert_eq!(add(None, Some(days)), Err(DeveloperError::InvalidPeriod));
        }
    }

    #[test]
    fn ordre_des_environnements() {
        let mut project = new_project("Boutique", NOW).unwrap();
        let order = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        let later = NOW.plus_days(1);
        for bad in [
            &["test", "production"][..],
            &["test", "production", "test"],
            &["test", "production", "développement", "test"],
            &["test", "production", "Développement"],
            &[],
        ] {
            let refused = reorder_environments(&mut project, &order(bad), later);
            assert_eq!(refused, Err(DeveloperError::IncompleteOrder), "{bad:?}");
        }
        reorder_environments(&mut project, &order(&DEFAULT_ENVIRONMENTS), later).unwrap();
        assert_eq!(project.updated_at, NOW, "le même ordre ne change rien");
        reorder_environments(&mut project, &order(&["production", "test", "développement"]), later).unwrap();
        assert_eq!(project.environments, ["production", "test", "développement"]);
        assert_eq!(project.updated_at, later);
    }

    #[test]
    fn affecter_un_secret() {
        let (project, other) = (new_project("Boutique", NOW).unwrap(), new_project("Autre", NOW).unwrap());
        let later = NOW.plus_days(1);
        let taken = secret(&project, "production", "A", "1");
        let item = secret(&other, "test", "A", "2");
        let items = [taken, item.clone()];
        let to = |environment| assign_secret(Some((&project, environment)), &items, &item, later);
        assert_eq!(to("production"), Err(DeveloperError::DuplicateSecret));
        assert_eq!(to("ailleurs"), Err(DeveloperError::UnknownEnvironment));
        let assigned = to("test").unwrap();
        assert!(belongs(&assigned, project.id, "test") && assigned.updated_at == later);
        // Archivée, elle ne gêne personne.
        let archived = Item { archived: true, ..item.clone() };
        assert!(assign_secret(Some((&project, "production")), &items, &archived, later).is_ok());
        // Au même endroit, rien ne change ; détachée, elle garde sa valeur.
        assert_eq!(assign_secret(Some((&other, "test")), &items, &item, later).unwrap(), item);
        let detached = assign_secret(None, &items, &item, later).unwrap();
        let Payload::ApiSecret(kept) = &detached.payload else { panic!() };
        assert_eq!((kept.project, kept.environment.as_str(), kept.value.expose()), (None, "test", "2"));

        let mut nameless = item.clone();
        if let Payload::ApiSecret(secret) = &mut nameless.payload {
            secret.name = "Clé Stripe".into();
        }
        let refused = assign_secret(Some((&project, "test")), &items, &nameless, later);
        assert_eq!(refused, Err(DeveloperError::InvalidKey));
        let note = note(project.id, "n", "x");
        assert_eq!(assign_secret(None, &items, &note, later), Err(DeveloperError::NotAnApiSecret));
    }

    #[test]
    fn liste_triee_sans_les_entrees_retirees() {
        let project = new_project("Boutique", NOW).unwrap();
        let mut archived = secret(&project, "test", "AAA", "1");
        archived.archived = true;
        let items = [secret(&project, "test", "B", "1"), archived, secret(&project, "test", "A", "2")];
        let names: Vec<_> =
            secrets_in(&items, project.id, "test").iter().map(|(_, s)| s.name.as_str()).collect();
        assert_eq!(names, ["A", "B"]);
    }
}
