use crate::project::build_secret;
use crate::{NewSecret, Result, compare_environments, is_valid_key};
use keyforge_crypto::Random;
use keyforge_domain::{Id, Item, Millis, Project};
use keyforge_generator::{ApiKeyOptions, GeneratedSecret, KeyAlphabet, api_key};
use serde::{Deserialize, Serialize};

/// Le début de tout secret de test. Il dit clairement ce que c'est à qui le lit dans un
/// journal ou un dépôt, et n'imite le format d'aucun service réel (sans quoi il
/// déclencherait les détecteurs de fuites, ou passerait pour une vraie clé).
pub const TEST_PREFIX: &str = "test_only_";

/// Le genre d'un secret de test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestSecretKind {
    /// Une clé d'API : `test_only_key_…`
    #[default]
    ApiKey,
    /// Un jeton : `test_only_token_…`
    Token,
    /// Un secret de webhook : `test_only_webhook_…`
    Webhook,
    /// Un mot de passe : `test_only_password_…`
    Password,
}

impl TestSecretKind {
    /// Tous les genres.
    pub const ALL: [TestSecretKind; 4] =
        [TestSecretKind::ApiKey, TestSecretKind::Token, TestSecretKind::Webhook, TestSecretKind::Password];

    /// Le nom affiché.
    pub fn title(self) -> &'static str {
        match self {
            TestSecretKind::ApiKey => "Clé d'API de test",
            TestSecretKind::Token => "Jeton de test",
            TestSecretKind::Webhook => "Secret de webhook de test",
            TestSecretKind::Password => "Mot de passe de test",
        }
    }

    fn label(self) -> &'static str {
        match self {
            TestSecretKind::ApiKey => "key",
            TestSecretKind::Token => "token",
            TestSecretKind::Webhook => "webhook",
            TestSecretKind::Password => "password",
        }
    }
}

/// Un secret de test : [`TEST_PREFIX`], son genre, puis 32 lettres et chiffres. La partie
/// aléatoire a la force d'un vrai secret : un environnement de test exposé reste protégé.
pub fn test_secret(kind: TestSecretKind, rng: &mut (impl Random + ?Sized)) -> Result<GeneratedSecret> {
    let options = ApiKeyOptions {
        prefix: format!("{TEST_PREFIX}{}_", kind.label()),
        alphabet: KeyAlphabet::Alphanumeric,
        length: 32,
    };
    Ok(api_key(&options, rng)?)
}

/// Vrai si cette valeur est un secret de test de KeyForge. En trouver un en production est
/// une erreur de configuration.
pub fn is_test_secret(value: &str) -> bool {
    value.starts_with(TEST_PREFIX)
}

/// L'environnement de test à compléter, et comment.
#[derive(Clone, Copy, Debug)]
pub struct TestFill<'a> {
    /// L'environnement dont on reprend les noms de variables.
    pub source: &'a str,
    /// L'environnement à compléter.
    pub target: &'a str,
    /// Le coffre des entrées créées.
    pub vault: Id,
    /// Le genre des secrets créés.
    pub kind: TestSecretKind,
}

/// Complète un environnement de test : un secret de test neuf pour chaque variable que la
/// source définit et qui manque dans la cible. Aucune valeur n'est copiée. Une entrée dont
/// le nom n'est pas celui d'une variable ([`is_valid_key`]) est laissée de côté.
pub fn fill_with_test_secrets(
    project: &Project,
    items: &[Item],
    fill: TestFill<'_>,
    now: Millis,
    rng: &mut (impl Random + ?Sized),
) -> Result<Vec<Item>> {
    compare_environments(project, items, fill.source, fill.target)?
        .missing_right
        .iter()
        .filter(|name| is_valid_key(name))
        .map(|name| {
            let value = test_secret(fill.kind, rng)?.value;
            let new = NewSecret { vault: fill.vault, environment: fill.target, name, service: "", value };
            build_secret(project.id, new, now)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::secret;
    use crate::{DeveloperError, new_project};
    use keyforge_domain::Payload;
    use keyforge_generator::StrengthLevel;
    use keyforge_testkit::{NOW, deterministic};

    #[test]
    fn prefixe_explicite() {
        let mut rng = deterministic("test");
        for kind in TestSecretKind::ALL {
            let secret = test_secret(kind, &mut rng).unwrap();
            let value = secret.value.expose();
            assert!(is_test_secret(value));
            assert!(value.starts_with(&format!("test_only_{}_", kind.label())));
            assert_eq!(value.rsplit('_').next().unwrap().len(), 32);
            assert_eq!(secret.strength(), StrengthLevel::Excellent);
        }
        assert!(!is_test_secret("sk_test_123"));
    }

    #[test]
    fn environnement_complete() {
        let project = new_project("Boutique", NOW).unwrap();
        let mut unnamed = secret(&project, "production", "C", "x");
        let Payload::ApiSecret(inner) = &mut unnamed.payload else { panic!() };
        inner.name = "Clé du service".into();
        let items = [
            unnamed,
            secret(&project, "production", "A", "vraie valeur"),
            secret(&project, "production", "B", "autre valeur"),
            secret(&project, "test", "B", "déjà là"),
        ];
        let mut rng = deterministic("remplir");
        let mut fill = |target| {
            let fill = TestFill {
                source: "production",
                target,
                vault: items[0].vault,
                kind: TestSecretKind::ApiKey,
            };
            fill_with_test_secrets(&project, &items, fill, NOW, &mut rng)
        };
        let created = fill("test").unwrap();
        assert_eq!(created.len(), 1);
        let Payload::ApiSecret(new) = &created[0].payload else { panic!() };
        assert_eq!((new.name.as_str(), new.environment.as_str()), ("A", "test"));
        assert!(is_test_secret(new.value.expose()));
        assert_eq!(fill("absent"), Err(DeveloperError::UnknownEnvironment));
    }
}
