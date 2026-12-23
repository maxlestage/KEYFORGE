use crate::project::check_environment;
use crate::{Dotenv, Result, secrets_in};
use keyforge_domain::{Item, Project, SecretString};
use std::collections::BTreeMap;

/// La différence entre deux environnements : des noms de variables, jamais de valeur ni
/// d'indice sur elle (longueur, début, empreinte).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentComparison {
    /// Présentes à gauche, manquantes à droite.
    pub missing_right: Vec<String>,
    /// Présentes à droite, manquantes à gauche.
    pub missing_left: Vec<String>,
    /// Présentes des deux côtés, avec des valeurs différentes.
    pub different: Vec<String>,
    /// Présentes des deux côtés avec la **même** valeur : suspect entre un environnement
    /// de test et la production.
    pub identical: Vec<String>,
}

impl EnvironmentComparison {
    /// Vrai si les deux côtés définissent les mêmes variables.
    pub fn same_keys(&self) -> bool {
        self.missing_left.is_empty() && self.missing_right.is_empty()
    }
}

type Variables<'a> = BTreeMap<&'a str, &'a SecretString>;

fn compare(left: &Variables<'_>, right: &Variables<'_>) -> EnvironmentComparison {
    let mut out = EnvironmentComparison::default();
    for (name, value) in left {
        let list = match right.get(name) {
            None => &mut out.missing_right,
            Some(other) if other == value => &mut out.identical,
            Some(_) => &mut out.different,
        };
        list.push((*name).to_owned());
    }
    out.missing_left =
        right.keys().filter(|name| !left.contains_key(*name)).map(|name| (*name).to_owned()).collect();
    out
}

/// Compare deux environnements d'un projet, par noms de variables.
pub fn compare_environments(
    project: &Project,
    items: &[Item],
    left: &str,
    right: &str,
) -> Result<EnvironmentComparison> {
    check_environment(project, left)?;
    check_environment(project, right)?;
    let variables = |environment| -> Variables<'_> {
        secrets_in(items, project.id, environment)
            .into_iter()
            .map(|(_, s)| (s.name.as_str(), &s.value))
            .collect()
    };
    Ok(compare(&variables(left), &variables(right)))
}

/// Compare deux fichiers `.env`, par noms de variables.
pub fn compare_dotenv(left: &Dotenv, right: &Dotenv) -> EnvironmentComparison {
    compare(&left.variables(), &right.variables())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::secret;
    use crate::{DeveloperError, new_project};
    use keyforge_testkit::NOW;

    #[test]
    fn differences() {
        let project = new_project("Boutique", NOW).unwrap();
        let items = [
            secret(&project, "test", "COMMUNE", "memevaleur"),
            secret(&project, "production", "COMMUNE", "memevaleur"),
            secret(&project, "test", "CLE", "aaaa"),
            secret(&project, "production", "CLE", "bbbb"),
            secret(&project, "test", "DEBUG", "1"),
            secret(&project, "production", "SENTRY", "cccc"),
        ];
        let comparison = compare_environments(&project, &items, "test", "production").unwrap();
        assert_eq!(comparison.missing_right, ["DEBUG"]);
        assert_eq!(comparison.missing_left, ["SENTRY"]);
        assert_eq!(comparison.different, ["CLE"]);
        assert_eq!(comparison.identical, ["COMMUNE"]);
        assert!(!comparison.same_keys());
        let shown = format!("{comparison:?}");
        assert!(["memevaleur", "aaaa", "bbbb", "cccc"].iter().all(|v| !shown.contains(v)));
        assert_eq!(
            compare_environments(&project, &items, "test", "ailleurs"),
            Err(DeveloperError::UnknownEnvironment)
        );
        assert!(compare_environments(&project, &items, "test", "test").unwrap().same_keys());
    }

    #[test]
    fn fichiers() {
        let left = Dotenv::parse("A=1\nB=2\n").unwrap();
        let right = Dotenv::parse("B=\"2\"\nC=3\n").unwrap();
        let comparison = compare_dotenv(&left, &right);
        assert_eq!(
            (&comparison.missing_right[..], &comparison.missing_left[..]),
            (&["A".into()][..], &["C".into()][..])
        );
        assert_eq!(comparison.identical, ["B"]);
    }
}
