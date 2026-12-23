use crate::{DeveloperError, Result, is_valid_key};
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
}

/// Une entrée neuve pour ce projet. `items` sert à refuser un nom déjà pris dans
/// l'environnement.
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
    let secret = ApiSecret {
        name: new.name.to_owned(),
        value: new.value,
        service: new.service.to_owned(),
        project: Some(project),
        environment: new.environment.to_owned(),
        rotated_at: None,
        rotate_every_days: None,
    };
    let item = Item::new(new.vault, new.name, Payload::ApiSecret(secret), now);
    item.validate()?;
    Ok(item)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use keyforge_domain::DomainError;
    use keyforge_testkit::{NOW, note};

    pub(crate) fn secret(project: &Project, environment: &str, name: &str, value: &str) -> Item {
        let new =
            NewSecret { vault: Id::from_bytes([1; 16]), environment, name, service: "", value: value.into() };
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
            vault: Id::random(),
            environment,
            name,
            service: "Stripe",
            value: "valeur".into(),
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
