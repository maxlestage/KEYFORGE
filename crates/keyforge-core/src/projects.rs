//! Les secrets de développement : projets, environnements, fichiers `.env`, renouvellement.
//!
//! Un secret de développement est une entrée comme une autre (une clé d'API), rattachée à un
//! projet et à l'un de ses environnements. Les règles sont dans `keyforge-developer`.

use crate::documents::{read_regular, write_text};
use crate::{CoreError, ItemSummary, Result, Session};
use keyforge_crypto::system_random;
use keyforge_developer::{
    DeveloperError, Dotenv, DueSecret, EnvironmentComparison, ImportPlan, Issue, NewSecret, RotationState,
    Skipped, TestFill, add_environment, assign_secret, compare_environments, due_secrets, export_dotenv,
    fill_with_test_secrets, new_project, new_secret, plan_import, remove_environment, rename_environment,
    renew, renew_with_recipe, reorder_environments, rotation_state, secrets_in, set_rotation,
};
use keyforge_domain::{EventKind, Id, Item, ItemKind, Millis, Payload, Project, SecretString};
use keyforge_generator::Recipe;
use keyforge_vault::{ItemFilter, Saved};
use std::path::{Path, PathBuf};

/// Un environnement d'un projet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentSummary {
    /// Son nom.
    pub name: String,
    /// Le nombre de secrets en usage.
    pub secrets: usize,
}

/// Un projet et ce qu'il contient.
#[derive(Clone, Debug, PartialEq, Eq)]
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

/// Un secret d'un environnement, sans sa valeur.
#[derive(Clone, Debug, PartialEq, Eq)]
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

/// Où importer ou créer des secrets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Environment<'a> {
    /// Le projet.
    pub project: Id,
    /// Un de ses environnements.
    pub name: &'a str,
}

/// Ce que fait l'import d'un `.env` : des noms de variables, jamais une valeur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotenvChanges {
    /// Les secrets créés.
    pub created: Vec<String>,
    /// Les secrets renouvelés ; l'ancienne valeur va dans l'historique.
    pub updated: Vec<String>,
    /// Le nombre de secrets qui ont déjà cette valeur.
    pub unchanged: usize,
    /// Les variables laissées de côté.
    pub skipped: Vec<Skipped>,
    /// Les lignes fautives, par leur numéro.
    pub issues: Vec<Issue>,
}

/// Un environnement écrit dans un fichier `.env`, **en clair**.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotenvFile {
    /// Le fichier, dans le dossier de travail. À effacer dès qu'il a servi :
    /// [`Session::clear_exports`].
    pub path: PathBuf,
    /// Le nombre de variables écrites.
    pub count: usize,
    /// Celles qui n'ont pas pu l'être.
    pub skipped: Vec<Skipped>,
}

/// Lit un fichier `.env`. Pour un texte collé : [`Dotenv::parse`].
pub fn read_dotenv(path: &Path) -> Result<Dotenv> {
    Ok(Dotenv::from_bytes(&read_regular(path, Dotenv::MAX_LEN)?)?)
}

impl Session {
    /// Les projets, par nom.
    pub fn projects(&self) -> Result<Vec<ProjectSummary>> {
        let secrets = self.secrets()?;
        let mut projects = self.engine()?.all::<Project>()?;
        projects.sort_by_cached_key(|project| (keyforge_vault::fold(&project.name), project.id));
        let summary = |project: Project| ProjectSummary {
            environments: project
                .environments
                .into_iter()
                .map(|name| EnvironmentSummary {
                    secrets: secrets_in(&secrets, project.id, &name).len(),
                    name,
                })
                .collect(),
            id: project.id,
            name: project.name,
            description: project.description,
            created_at: project.created_at,
            updated_at: project.updated_at,
        };
        Ok(projects.into_iter().map(summary).collect())
    }

    /// Crée un projet, avec les environnements habituels ; rend son identifiant.
    pub fn create_project(&mut self, name: &str, description: &str, now: Millis) -> Result<Id> {
        let project = Project { description: description.trim().to_owned(), ..new_project(name, now)? };
        self.change(now, |change| {
            change.tx.put(&project)?;
            change.log(EventKind::ProjectCreated, Some(project.id), None)?;
            Ok(project.id)
        })
    }

    /// Change le nom et la description d'un projet.
    pub fn update_project(&mut self, id: Id, name: &str, description: &str, now: Millis) -> Result<()> {
        self.edit_project(id, now, |project, _| {
            project.name = name.trim().to_owned();
            project.description = description.trim().to_owned();
            Ok(Vec::new())
        })
    }

    /// Supprime un projet. Ses secrets **restent** dans leurs coffres, détachés ; rend leur
    /// nombre.
    pub fn delete_project(&mut self, id: Id, now: Millis) -> Result<usize> {
        self.project(id)?;
        let mut secrets = self.secrets()?;
        secrets.retain(|item| matches!(&item.payload, Payload::ApiSecret(s) if s.project == Some(id)));
        self.change(now, |change| {
            for item in &mut secrets {
                if let Payload::ApiSecret(secret) = &mut item.payload {
                    secret.project = None;
                }
                item.updated_at = now;
                // Sans version : aucun contenu n'est perdu, et l'historique est borné.
                change.tx.put(item)?;
            }
            change.tx.remove::<Project>(id)?;
            change.log(EventKind::ProjectDeleted, Some(id), Some(secrets.len() as u64))?;
            Ok(secrets.len())
        })
    }

    /// Ajoute un environnement à un projet.
    pub fn add_environment(&mut self, project: Id, name: &str, now: Millis) -> Result<()> {
        self.edit_project(project, now, |project, _| {
            add_environment(project, name, now)?;
            Ok(Vec::new())
        })
    }

    /// Renomme un environnement ; ses secrets suivent, corbeille et archives comprises.
    pub fn rename_environment(&mut self, project: Id, from: &str, to: &str, now: Millis) -> Result<()> {
        self.edit_project(project, now, |project, secrets| {
            Ok(rename_environment(project, secrets, from, to, now)?)
        })
    }

    /// Retire un environnement, refusé tant qu'il contient des secrets.
    pub fn remove_environment(&mut self, project: Id, name: &str, now: Millis) -> Result<()> {
        self.edit_project(project, now, |project, secrets| {
            remove_environment(project, secrets, name, now)?;
            Ok(Vec::new())
        })
    }

    /// Range les environnements d'un projet dans l'ordre choisi. `order` les cite tous, une seule fois :
    /// une liste périmée est refusée ([`crate::ErrorCode::Invalid`]) et ne supprime rien.
    pub fn reorder_environments(&mut self, project: Id, order: &[String], now: Millis) -> Result<()> {
        self.edit_project(project, now, |project, _| {
            reorder_environments(project, order, now)?;
            Ok(Vec::new())
        })
    }

    /// Rattache une clé d'API à un environnement d'un projet, ou l'en détache (`None`), où qu'elle soit
    /// maintenant. Sa valeur, ses dates et son historique ne changent pas. Refusée si son nom n'est pas
    /// celui d'une variable, ou s'il est déjà pris dans cet environnement.
    pub fn assign_secret(
        &mut self,
        id: Id,
        environment: Option<Environment<'_>>,
        now: Millis,
    ) -> Result<Saved> {
        let item = self.item(id)?;
        let project = environment.map(|to| self.project(to.project)).transpose()?;
        let destination = project.as_ref().zip(environment.map(|to| to.name));
        let assigned = assign_secret(destination, &self.secrets()?, &item, now)?;
        if assigned == item {
            return Ok(Saved::Unchanged);
        }
        self.change(now, |change| {
            // Sans version : aucun contenu n'est perdu, et l'historique est borné.
            change.tx.put(&assigned)?;
            change.log(EventKind::ItemUpdated, Some(id), None)
        })?;
        Ok(Saved::Updated)
    }

    /// Les secrets en usage d'un environnement, par nom de variable. `soon_days` : à partir de
    /// quand une échéance est proche.
    pub fn environment_secrets(
        &self,
        environment: Environment<'_>,
        soon_days: u32,
        now: Millis,
    ) -> Result<Vec<SecretSummary>> {
        if !self.project(environment.project)?.environments.iter().any(|name| name == environment.name) {
            return Err(DeveloperError::UnknownEnvironment.into());
        }
        let secrets = self.secrets()?;
        let found = secrets_in(&secrets, environment.project, environment.name);
        let summaries = self.summaries(found.iter().map(|(item, _)| *item))?;
        let secret =
            |(summary, (item, secret)): (ItemSummary, (&Item, &keyforge_domain::ApiSecret))| SecretSummary {
                item: summary,
                name: secret.name.clone(),
                service: secret.service.clone(),
                rotation: rotation_state(item, now, soon_days),
            };
        Ok(summaries.into_iter().zip(found).map(secret).collect())
    }

    /// Crée un secret dans un projet ; rend l'identifiant de son entrée. Un nom déjà pris dans
    /// l'environnement est refusé.
    pub fn add_secret(&mut self, project: Id, new: NewSecret<'_>, now: Millis) -> Result<Id> {
        let item = new_secret(&self.project(project)?, &self.secrets()?, new, now)?;
        let id = item.id;
        self.save_item(item, now)?;
        Ok(id)
    }

    /// Ce qu'importer `file` dans un environnement ferait. N'écrit rien.
    pub fn preview_dotenv(
        &self,
        environment: Environment<'_>,
        vault: Id,
        file: &Dotenv,
        now: Millis,
    ) -> Result<DotenvChanges> {
        Ok(changes_of(self.plan_dotenv(environment, vault, file, now)?, file))
    }

    /// Importe un `.env` : crée les secrets absents, dans `vault`, et renouvelle ceux dont la
    /// valeur a changé. Rien n'est supprimé.
    pub fn import_dotenv(
        &mut self,
        environment: Environment<'_>,
        vault: Id,
        file: &Dotenv,
        now: Millis,
    ) -> Result<DotenvChanges> {
        let plan = self.plan_dotenv(environment, vault, file, now)?;
        self.change(now, |change| {
            for item in plan.created.iter().chain(&plan.updated) {
                change.tx.save_item(item.clone(), now)?;
            }
            let count = (plan.created.len() + plan.updated.len()) as u64;
            if count > 0 {
                change.log(EventKind::Imported, Some(environment.project), Some(count))?;
            }
            Ok(())
        })?;
        Ok(changes_of(plan, file))
    }

    /// Écrit un environnement dans un fichier `.env`, **en clair**.
    pub fn export_dotenv(&mut self, environment: Environment<'_>, now: Millis) -> Result<DotenvFile> {
        let Environment { project, name } = environment;
        let export = export_dotenv(&self.project(project)?, &self.secrets()?, name)?;
        let count = export.count;
        let path =
            self.export_copy(&format!("{name}.env"), Some(project), Some(count as u64), now, |_, path| {
                write_text(path, export.text.expose())
            })?;
        Ok(DotenvFile { path, count, skipped: export.skipped })
    }

    /// Compare deux environnements d'un projet, par noms de variables.
    pub fn compare_environments(
        &self,
        project: Id,
        left: &str,
        right: &str,
    ) -> Result<EnvironmentComparison> {
        Ok(compare_environments(&self.project(project)?, &self.secrets()?, left, right)?)
    }

    /// Complète un environnement de test : un secret de test neuf pour chaque variable de
    /// `fill.source` qui lui manque, sans en copier la valeur. Rend le nombre de secrets créés.
    pub fn fill_with_test_secrets(&mut self, project: Id, fill: TestFill<'_>, now: Millis) -> Result<usize> {
        let (project, secrets) = (self.project(project)?, self.secrets()?);
        let created = fill_with_test_secrets(&project, &secrets, fill, now, &mut system_random())?;
        self.change(now, |change| {
            created.iter().try_for_each(|item| change.tx.save_item(item.clone(), now).map(drop))?;
            let ids: Vec<Id> = created.iter().map(|item| item.id).collect();
            change.log_items(EventKind::ItemCreated, &ids)
        })?;
        Ok(created.len())
    }

    /// Remplace la valeur d'un secret par celle que le service vient d'émettre. L'ancienne reste
    /// dans l'historique. `expires_at` est l'échéance de la nouvelle.
    pub fn renew_secret(
        &mut self,
        id: Id,
        value: SecretString,
        expires_at: Option<Millis>,
        now: Millis,
    ) -> Result<Saved> {
        let item = renew(&self.item(id)?, value, expires_at, now)?;
        self.save_item(item, now)
    }

    /// Remplace un secret que l'on choisit soi-même par une valeur neuve, tirée selon `recipe`.
    pub fn renew_secret_with(
        &mut self,
        id: Id,
        recipe: &Recipe,
        expires_at: Option<Millis>,
        now: Millis,
    ) -> Result<Saved> {
        let item = renew_with_recipe(&self.item(id)?, recipe, expires_at, now, &mut system_random())?;
        self.save_item(item, now)
    }

    /// Choisit tous les combien de jours renouveler un secret (`None` : jamais).
    pub fn set_rotation(&mut self, id: Id, every_days: Option<u32>, now: Millis) -> Result<Saved> {
        let item = set_rotation(&self.item(id)?, every_days, now)?;
        self.save_item(item, now)
    }

    /// Les secrets échus ou qui le seront dans `soon_days` jours, le plus urgent d'abord.
    pub fn due_secrets(&self, soon_days: u32, now: Millis) -> Result<Vec<DueSecret>> {
        Ok(due_secrets(&self.secrets()?, now, soon_days))
    }

    fn project(&self, id: Id) -> Result<Project> {
        self.engine()?.get(id)?.ok_or_else(CoreError::not_found)
    }

    /// Toutes les clés d'API, corbeille et archives comprises.
    fn secrets(&self) -> Result<Vec<Item>> {
        let filter = ItemFilter { kinds: vec![ItemKind::ApiSecret], ..ItemFilter::everything() };
        Ok(self.engine()?.items(&filter).into_iter().cloned().collect())
    }

    /// Modifie un projet et les entrées que `edit` rend, en une transaction. Rien n'est écrit si
    /// rien n'a changé.
    fn edit_project(
        &mut self,
        id: Id,
        now: Millis,
        edit: impl FnOnce(&mut Project, &[Item]) -> Result<Vec<Item>>,
    ) -> Result<()> {
        let old = self.project(id)?;
        let mut project = old.clone();
        let items = edit(&mut project, &self.secrets()?)?;
        if (Project { updated_at: old.updated_at, ..project.clone() }) == old {
            return Ok(());
        }
        project.updated_at = now;
        self.change(now, |change| {
            change.tx.put(&project)?;
            items.iter().try_for_each(|item| change.tx.put(item))?;
            change.log(EventKind::ProjectUpdated, Some(id), None)
        })
    }

    fn plan_dotenv(
        &self,
        environment: Environment<'_>,
        vault: Id,
        file: &Dotenv,
        now: Millis,
    ) -> Result<ImportPlan> {
        self.engine()?.vault(vault).ok_or_else(CoreError::not_found)?;
        let project = self.project(environment.project)?;
        Ok(plan_import(&project, &self.secrets()?, environment.name, vault, file, now)?)
    }
}

fn changes_of(plan: ImportPlan, file: &Dotenv) -> DotenvChanges {
    let names = |items: &[Item]| {
        let name = |item: &Item| match &item.payload {
            Payload::ApiSecret(secret) => secret.name.clone(),
            _ => item.title.clone(),
        };
        items.iter().map(name).collect()
    };
    DotenvChanges {
        created: names(&plan.created),
        updated: names(&plan.updated),
        unchanged: plan.unchanged.len(),
        skipped: plan.skipped,
        issues: file.issues().to_vec(),
    }
}
