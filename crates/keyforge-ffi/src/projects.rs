//! Les projets de développement, leurs environnements et leurs fichiers `.env`.

use crate::error::Result;
use crate::generator::SecretRecipe;
use crate::guard::contain;
use crate::items::{ItemSummary, SaveOutcome};
use crate::session::KeyForgeSession;
use crate::types::{Count, FilePath, Id, Millis, SecretString};
use keyforge_core::{Environment, developer};
use std::sync::Arc;

pub(crate) use keyforge_core::developer::{DueSecret, EnvironmentComparison, RotationState, TestSecretKind};
pub(crate) use keyforge_core::{EnvironmentSummary, ProjectSummary, SecretSummary};

pub(crate) type DotenvExport = keyforge_core::DotenvFile;
pub(crate) type DotenvIssue = developer::Issue;
pub(crate) type DotenvIssueKind = developer::IssueKind;
pub(crate) type SkippedVariable = developer::Skipped;
pub(crate) type VariableSkipReason = developer::SkipReason;

/// Un environnement.
#[uniffi::remote(Record)]
pub struct EnvironmentSummary {
    /// Son nom.
    pub name: String,
    /// Le nombre de secrets en usage.
    pub secrets: Count,
}

/// Un projet.
#[uniffi::remote(Record)]
pub struct ProjectSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le nom.
    pub name: String,
    /// La description.
    pub description: String,
    /// Les environnements, dans l'ordre choisi.
    pub environments: Vec<EnvironmentSummary>,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
}

/// Où en est le renouvellement d'un secret.
#[uniffi::remote(Enum)]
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

/// Un secret d'un environnement, sans sa valeur.
#[uniffi::remote(Record)]
pub struct SecretSummary {
    /// Son entrée.
    pub item: ItemSummary,
    /// Le nom de la variable.
    pub name: String,
    /// Le service qui l'a émis.
    pub service: String,
    /// Où en est son renouvellement.
    pub rotation: RotationState,
}

/// Un secret à renouveler.
#[uniffi::remote(Record)]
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

/// Un secret à créer dans un projet.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NewSecret {
    /// Le coffre qui le contiendra.
    pub vault: Id,
    /// L'environnement, qui doit exister dans le projet.
    pub environment: String,
    /// Le nom de la variable (`STRIPE_SECRET_KEY`).
    pub name: String,
    /// La valeur.
    pub value: SecretString,
    /// Le service qui l'a émis.
    #[uniffi(default)]
    pub service: String,
    /// L'échéance que le service a donnée à cette valeur ; `invalid` si elle est passée.
    #[uniffi(default)]
    pub expires_at: Option<Millis>,
    /// Tous les combien de jours le renouveler (de 1 à 3 650 ; `nil` : jamais).
    #[uniffi(default)]
    pub rotate_every_days: Option<u32>,
}

/// Le genre d'un secret de test.
#[uniffi::remote(Enum)]
pub enum TestSecretKind {
    /// Une clé d'API : `test_only_key_…`
    ApiKey,
    /// Un jeton : `test_only_token_…`
    Token,
    /// Un secret de webhook : `test_only_webhook_…`
    Webhook,
    /// Un mot de passe : `test_only_password_…`
    Password,
}

/// Deux environnements comparés, par noms de variables.
#[uniffi::remote(Record)]
pub struct EnvironmentComparison {
    /// Présentes à gauche, manquantes à droite.
    pub missing_right: Vec<String>,
    /// Présentes à droite, manquantes à gauche.
    pub missing_left: Vec<String>,
    /// Présentes des deux côtés, avec des valeurs différentes.
    pub different: Vec<String>,
    /// Présentes des deux côtés avec la **même** valeur : suspect entre un environnement de test et
    /// la production.
    pub identical: Vec<String>,
}

/// Le problème d'une ligne d'un `.env`.
#[uniffi::remote(Enum)]
pub enum DotenvIssueKind {
    /// Pas de `=`.
    MissingEquals,
    /// Un nom refusé.
    InvalidKey,
    /// Un guillemet ouvert et jamais refermé.
    UnterminatedQuote,
    /// Du texte entre le guillemet fermant et la fin de la ligne.
    TextAfterQuote,
    /// Une valeur trop longue, ou contenant un caractère nul.
    InvalidValue,
    /// Un nom déjà défini plus haut : c'est la dernière valeur qui compte.
    DuplicateKey {
        /// Le nom.
        key: String,
        /// La ligne de la première définition.
        first_line: Count,
    },
}

/// Une ligne fautive d'un `.env`.
#[uniffi::remote(Record)]
pub struct DotenvIssue {
    /// Le numéro de la ligne, à partir de 1.
    pub line: Count,
    /// Le problème.
    pub kind: DotenvIssueKind,
}

/// Pourquoi une variable est laissée de côté.
#[uniffi::remote(Enum)]
pub enum VariableSkipReason {
    /// Sa valeur est vide : elle n'efface jamais un secret existant.
    EmptyValue,
    /// Son nom ne peut pas être celui d'une variable d'environnement.
    InvalidKey,
    /// Sa valeur ne peut pas être celle d'une variable d'environnement.
    InvalidValue,
    /// Une entrée plus récente du même environnement porte le même nom.
    Superseded,
}

/// Une variable laissée de côté.
#[uniffi::remote(Record)]
pub struct SkippedVariable {
    /// Son nom.
    pub name: String,
    /// Pourquoi.
    pub reason: VariableSkipReason,
}

/// Ce que l'import d'un `.env` change, par noms de variables.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DotenvChanges {
    /// Les secrets créés.
    pub created: Vec<String>,
    /// Les secrets renouvelés ; l'ancienne valeur va dans l'historique.
    pub updated: Vec<String>,
    /// Le nombre de secrets qui ont déjà cette valeur.
    pub unchanged: Count,
    /// Les variables laissées de côté.
    pub skipped: Vec<SkippedVariable>,
}

impl From<keyforge_core::DotenvChanges> for DotenvChanges {
    /// Les lignes fautives sont celles de [`Dotenv::issues`].
    fn from(changes: keyforge_core::DotenvChanges) -> Self {
        let keyforge_core::DotenvChanges { created, updated, unchanged, skipped, issues: _ } = changes;
        DotenvChanges { created, updated, unchanged, skipped }
    }
}

/// Un fichier `.env` écrit **en clair** dans le dossier de travail.
#[uniffi::remote(Record)]
pub struct DotenvExport {
    /// Le fichier. À effacer avec `clearExports` dès qu'il a servi.
    pub path: FilePath,
    /// Le nombre de variables écrites.
    pub count: Count,
    /// Celles qui n'ont pas pu l'être.
    pub skipped: Vec<SkippedVariable>,
}

/// Un `.env` lu. Contient des secrets : le lâcher dès l'import fait.
#[derive(uniffi::Object)]
pub struct Dotenv(developer::Dotenv);

#[uniffi::export]
impl Dotenv {
    /// Lit un fichier. Une ligne invalide n'arrête pas la lecture : voir `issues`.
    #[uniffi::constructor]
    pub fn read(file: FilePath) -> Result<Arc<Self>> {
        Ok(Arc::new(Dotenv(contain(|| keyforge_core::read_dotenv(&file))?)))
    }

    /// Lit un texte collé.
    #[uniffi::constructor]
    pub fn parse(text: SecretString) -> Result<Arc<Self>> {
        Ok(Arc::new(Dotenv(contain(|| Ok(developer::Dotenv::parse(text.expose())?))?)))
    }

    /// Les noms des variables, triés.
    pub fn names(&self) -> Vec<String> {
        self.0.variables().into_keys().map(str::to_owned).collect()
    }

    /// Les lignes fautives, dans l'ordre.
    pub fn issues(&self) -> Vec<DotenvIssue> {
        self.0.issues().to_vec()
    }
}

/// Les projets. Un environnement se désigne par son projet et son nom.
#[uniffi::export]
impl KeyForgeSession {
    /// Les projets, par nom.
    pub fn projects(&self) -> Result<Vec<ProjectSummary>> {
        self.call(|session, _| session.projects())
    }

    /// Crée un projet, avec les environnements habituels ; rend son identifiant.
    #[uniffi::method(default(description = ""))]
    pub fn create_project(&self, name: String, description: String) -> Result<Id> {
        self.call(|session, now| session.create_project(&name, &description, now))
    }

    /// Change le nom et la description d'un projet.
    pub fn update_project(&self, id: Id, name: String, description: String) -> Result<()> {
        self.call(|session, now| session.update_project(id, &name, &description, now))
    }

    /// Supprime un projet. Ses secrets **restent** dans leurs coffres, détachés ; rend leur nombre.
    pub fn delete_project(&self, id: Id) -> Result<Count> {
        self.call(|session, now| session.delete_project(id, now))
    }

    /// Ajoute un environnement à un projet.
    pub fn add_environment(&self, project: Id, name: String) -> Result<()> {
        self.call(|session, now| session.add_environment(project, &name, now))
    }

    /// Renomme un environnement ; ses secrets suivent.
    pub fn rename_environment(&self, project: Id, name: String, new_name: String) -> Result<()> {
        self.call(|session, now| session.rename_environment(project, &name, &new_name, now))
    }

    /// Retire un environnement, refusé tant qu'il contient des secrets.
    pub fn remove_environment(&self, project: Id, name: String) -> Result<()> {
        self.call(|session, now| session.remove_environment(project, &name, now))
    }

    /// Range les environnements d'un projet dans l'ordre choisi. `order` les cite tous, une seule fois ;
    /// sinon, `invalid`.
    pub fn reorder_environments(&self, project: Id, order: Vec<String>) -> Result<()> {
        self.call(|session, now| session.reorder_environments(project, &order, now))
    }

    /// Rattache une clé d'API à un environnement d'un projet, où qu'elle soit maintenant. `project` absent :
    /// l'en détache, et `environment` ne sert pas. Ne crée pas de version.
    #[uniffi::method(default(environment = ""))]
    pub fn assign_secret(&self, id: Id, project: Option<Id>, environment: String) -> Result<SaveOutcome> {
        let destination = project.map(|project| Environment { project, name: &environment });
        self.call(|session, now| session.assign_secret(id, destination, now))
    }

    /// Les secrets en usage d'un environnement, par nom. `soon_days` : à partir de quand une
    /// échéance est proche.
    #[uniffi::method(default(soon_days = 30))]
    pub fn environment_secrets(
        &self,
        project: Id,
        environment: String,
        soon_days: u32,
    ) -> Result<Vec<SecretSummary>> {
        let environment = Environment { project, name: &environment };
        self.call(|session, now| session.environment_secrets(environment, soon_days, now))
    }

    /// Crée un secret dans un projet ; rend l'identifiant de son entrée.
    pub fn add_secret(&self, project: Id, secret: NewSecret) -> Result<Id> {
        self.call(|session, now| {
            let new = developer::NewSecret {
                vault: secret.vault,
                environment: &secret.environment,
                name: &secret.name,
                service: &secret.service,
                value: secret.value.clone(),
                expires_at: secret.expires_at,
                rotate_every_days: secret.rotate_every_days,
            };
            session.add_secret(project, new, now)
        })
    }

    /// Ce qu'importer un `.env` ferait. N'écrit rien.
    pub fn preview_dotenv(
        &self,
        project: Id,
        environment: String,
        vault: Id,
        file: Arc<Dotenv>,
    ) -> Result<DotenvChanges> {
        let environment = Environment { project, name: &environment };
        self.call(|session, now| Ok(session.preview_dotenv(environment, vault, &file.0, now)?.into()))
    }

    /// Importe un `.env` : crée les secrets absents, dans `vault`, et renouvelle ceux dont la valeur
    /// a changé. Rien n'est supprimé.
    pub fn import_dotenv(
        &self,
        project: Id,
        environment: String,
        vault: Id,
        file: Arc<Dotenv>,
    ) -> Result<DotenvChanges> {
        let environment = Environment { project, name: &environment };
        self.call(|session, now| Ok(session.import_dotenv(environment, vault, &file.0, now)?.into()))
    }

    /// Écrit un environnement dans un fichier `.env`, **en clair**.
    pub fn export_dotenv(&self, project: Id, environment: String) -> Result<DotenvExport> {
        let environment = Environment { project, name: &environment };
        self.call(|session, now| session.export_dotenv(environment, now))
    }

    /// Compare deux environnements d'un projet.
    pub fn compare_environments(
        &self,
        project: Id,
        left: String,
        right: String,
    ) -> Result<EnvironmentComparison> {
        self.call(|session, _| session.compare_environments(project, &left, &right))
    }

    /// Complète un environnement de test : un secret de test neuf pour chaque variable de `source`
    /// qui manque dans `target`. Aucune valeur n'est copiée. Rend le nombre de secrets créés.
    pub fn fill_with_test_secrets(
        &self,
        project: Id,
        source: String,
        target: String,
        vault: Id,
        kind: TestSecretKind,
    ) -> Result<Count> {
        let fill = developer::TestFill { source: &source, target: &target, vault, kind };
        self.call(|session, now| session.fill_with_test_secrets(project, fill, now))
    }

    /// Remplace un secret par celui que le service vient d'émettre. `expires_at` est l'échéance du
    /// nouveau.
    pub fn renew_secret(
        &self,
        id: Id,
        value: SecretString,
        expires_at: Option<Millis>,
    ) -> Result<SaveOutcome> {
        self.call(|session, now| session.renew_secret(id, value, expires_at, now))
    }

    /// Remplace un secret que l'on choisit soi-même par une valeur neuve, tirée selon `recipe`.
    pub fn renew_secret_with(
        &self,
        id: Id,
        recipe: SecretRecipe,
        expires_at: Option<Millis>,
    ) -> Result<SaveOutcome> {
        self.call(|session, now| session.renew_secret_with(id, &recipe, expires_at, now))
    }

    /// Choisit tous les combien de jours renouveler un secret (`nil` : jamais).
    pub fn set_rotation(&self, id: Id, every_days: Option<u32>) -> Result<SaveOutcome> {
        self.call(|session, now| session.set_rotation(id, every_days, now))
    }

    /// Les secrets échus ou qui le seront dans `soon_days` jours, le plus urgent d'abord.
    #[uniffi::method(default(soon_days = 30))]
    pub fn due_secrets(&self, soon_days: u32) -> Result<Vec<DueSecret>> {
        self.call(|session, now| session.due_secrets(soon_days, now))
    }
}
