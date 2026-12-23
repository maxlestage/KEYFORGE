use crate::project::{build_secret, check_environment};
use crate::{DeveloperError, Dotenv, NewSecret, Result, is_valid_key, renew, secrets_in};
use keyforge_domain::{Id, Item, Millis, Project, SecretString};
use std::collections::BTreeMap;

/// Pourquoi une variable a été laissée de côté.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SkipReason {
    /// Sa valeur est vide : elle n'efface jamais un secret existant.
    #[error("valeur vide")]
    EmptyValue,
    /// Son nom ne peut pas être celui d'une variable d'environnement.
    #[error("nom de variable invalide")]
    InvalidKey,
    /// Sa valeur ne peut pas être celle d'une variable d'environnement.
    #[error("valeur contenant un caractère nul")]
    InvalidValue,
    /// Une entrée plus récente du même environnement porte le même nom.
    #[error("remplacée par une entrée plus récente du même nom")]
    Superseded,
}

/// Une variable laissée de côté. Sans sa valeur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    /// Son nom.
    pub name: String,
    /// Pourquoi.
    pub reason: SkipReason,
}

/// Ce que ferait l'import d'un fichier `.env` : à montrer, puis à enregistrer en une
/// transaction. Rien n'est supprimé.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportPlan {
    /// Les entrées à créer.
    pub created: Vec<Item>,
    /// Les entrées dont la valeur change (renouvelées à la date de l'import).
    pub updated: Vec<Item>,
    /// Les entrées dont le fichier contient déjà la valeur.
    pub unchanged: Vec<Id>,
    /// Les variables ignorées. Les lignes illisibles sont dans [`Dotenv::issues`].
    pub skipped: Vec<Skipped>,
}

/// Prépare l'import de `file` dans un environnement. Les nouvelles entrées vont dans
/// `vault` ; les existantes restent dans le leur.
pub fn plan_import(
    project: &Project,
    items: &[Item],
    environment: &str,
    vault: Id,
    file: &Dotenv,
    now: Millis,
) -> Result<ImportPlan> {
    check_environment(project, environment)?;
    // À nom égal, `secrets_in` place le plus récent en dernier : c'est lui qui reste.
    let existing: BTreeMap<&str, (&Item, &SecretString)> = secrets_in(items, project.id, environment)
        .into_iter()
        .map(|(item, secret)| (secret.name.as_str(), (item, &secret.value)))
        .collect();
    let mut plan = ImportPlan::default();
    for (name, value) in file.variables() {
        if value.is_empty() {
            plan.skipped.push(Skipped { name: name.to_owned(), reason: SkipReason::EmptyValue });
            continue;
        }
        match existing.get(name) {
            None => {
                let new = NewSecret { vault, environment, name, service: "", value: value.clone() };
                plan.created.push(build_secret(project.id, new, now)?);
            }
            Some((item, current)) if *current == value => plan.unchanged.push(item.id),
            Some((item, _)) => {
                // Une expiration encore à venir est gardée : rien ne dit qu'elle a changé.
                let expires_at = item.expires_at.filter(|at| *at > now);
                plan.updated.push(renew(item, value.clone(), expires_at, now)?);
            }
        }
    }
    Ok(plan)
}

/// Un environnement écrit en `.env`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotenvExport {
    /// Le texte du fichier : **des secrets en clair**.
    pub text: SecretString,
    /// Le nombre de variables écrites.
    pub count: usize,
    /// Celles qui n'ont pas pu l'être.
    pub skipped: Vec<Skipped>,
}

/// Écrit un environnement au format `.env`, variables triées par nom.
pub fn export_dotenv(project: &Project, items: &[Item], environment: &str) -> Result<DotenvExport> {
    check_environment(project, environment)?;
    let mut file = Dotenv::new();
    file.push_comment(&format!("{} ({environment})", project.name))?;
    file.push_comment("Secrets en clair : ne pas partager, ne pas ajouter à un dépôt de code.")?;
    let mut count = 0;
    let mut skipped = Vec::new();
    let mut secrets = secrets_in(items, project.id, environment).into_iter().peekable();
    while let Some((_, secret)) = secrets.next() {
        let reason = if secrets.peek().is_some_and(|(_, next)| next.name == secret.name) {
            SkipReason::Superseded
        } else if !is_valid_key(&secret.name) {
            SkipReason::InvalidKey
        } else if secret.value.expose().contains('\0') {
            SkipReason::InvalidValue
        } else {
            file.set(&secret.name, secret.value.clone())?;
            count += 1;
            continue;
        };
        skipped.push(Skipped { name: secret.name.clone(), reason });
    }
    let text = file.render();
    // Ne jamais écrire un fichier que KeyForge refuserait de relire.
    if text.len() > Dotenv::MAX_LEN {
        return Err(DeveloperError::TooLarge);
    }
    Ok(DotenvExport { text, count, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_project;
    use crate::project::tests::secret;
    use keyforge_domain::{Limits, Payload};
    use keyforge_testkit::NOW;

    #[test]
    fn import() {
        let project = new_project("Boutique", NOW).unwrap();
        let later = NOW.plus_days(3);
        let mut old = secret(&project, "test", "CHANGE", "avant");
        old.expires_at = Some(NOW.plus_days(1));
        let items = [
            old,
            secret(&project, "test", "MEME", "pareil"),
            secret(&project, "test", "GARDE", "reste"),
            secret(&project, "production", "NEUVE", "ailleurs"),
        ];
        let file = Dotenv::parse("MEME=pareil\nCHANGE='0'\nCHANGE='après'\nNEUVE=1\nGARDE=\n??\n").unwrap();
        let vault = Id::random();
        let plan = plan_import(&project, &items, "test", vault, &file, later).unwrap();

        assert_eq!(plan.unchanged, [items[1].id]);
        assert_eq!(plan.skipped, [Skipped { name: "GARDE".into(), reason: SkipReason::EmptyValue }]);
        assert_eq!((plan.updated.len(), plan.created.len()), (1, 1));
        let Payload::ApiSecret(updated) = &plan.updated[0].payload else { panic!() };
        assert_eq!((plan.updated[0].id, updated.value.expose()), (items[0].id, "après"));
        assert_eq!((updated.rotated_at, plan.updated[0].expires_at), (Some(later), None));
        let Payload::ApiSecret(created) = &plan.created[0].payload else { panic!() };
        assert_eq!((created.name.as_str(), created.environment.as_str()), ("NEUVE", "test"));
        assert_eq!(plan.created[0].vault, vault);
        assert!(!format!("{plan:?}").contains("après"));

        assert_eq!(
            plan_import(&project, &items, "absent", vault, &file, later),
            Err(DeveloperError::UnknownEnvironment)
        );
    }

    #[test]
    fn export_puis_import() {
        let mut project = new_project("Bou\ntique=1", NOW).unwrap();
        project.environments.push("a\nX=1".into());
        let value = "l'un\nl'autre \"$x\" \\ `y` # z";
        let mut newer = secret(&project, "test", "CLE", value);
        newer.updated_at = NOW.plus_days(1);
        let mut unnamed = secret(&project, "test", "X", "1");
        let Payload::ApiSecret(inner) = &mut unnamed.payload else { panic!() };
        inner.name = "Clé du service".into();
        let items = [
            newer,
            secret(&project, "test", "CLE", "vieille"),
            unnamed,
            secret(&project, "test", "NUL", "a\0"),
            secret(&project, "test", "A", "1"),
        ];
        let export = export_dotenv(&project, &items, "test").unwrap();
        assert_eq!(export.count, 2);
        let skipped = |name: &str, reason| Skipped { name: name.into(), reason };
        assert_eq!(
            export.skipped,
            [
                skipped("CLE", SkipReason::Superseded),
                skipped("Clé du service", SkipReason::InvalidKey),
                skipped("NUL", SkipReason::InvalidValue),
            ]
        );
        assert!(!format!("{export:?}").contains("vieille"));

        let file = Dotenv::parse(export.text.expose()).unwrap();
        assert!(file.issues().is_empty());
        assert_eq!(file.variables().keys().copied().collect::<Vec<_>>(), ["A", "CLE"]);
        let plan = plan_import(&project, &items, "test", Id::random(), &file, NOW).unwrap();
        assert_eq!(plan.unchanged, [items[4].id, items[0].id]);
        assert!(plan.created.is_empty() && plan.updated.is_empty());

        let big: Vec<Item> = (0..17)
            .map(|i| secret(&project, "test", &format!("V{i}"), &"x".repeat(Limits::SECRET)))
            .collect();
        assert_eq!(export_dotenv(&project, &big, "test"), Err(DeveloperError::TooLarge));

        // Un nom de projet ou d'environnement ne peut pas glisser de variable.
        let export = export_dotenv(&project, &[], "a\nX=1").unwrap();
        assert!(Dotenv::parse(export.text.expose()).unwrap().variables().is_empty());
    }
}
