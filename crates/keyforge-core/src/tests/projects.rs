use super::documents::outside;
use crate::developer::{Dotenv, NewSecret, RotationState, SkipReason, TestFill, TestSecretKind};
use crate::testing::*;
use crate::{Environment, ErrorCode, ItemQuery, read_dotenv};
use keyforge_domain::*;
use keyforge_generator::Mode;
use keyforge_testkit::NOW;
use keyforge_vault::Saved;
use std::fs;

const PRODUCTION: &str = "production";

/// Un projet et un secret de production.
fn shop() -> (TestSession, Id, Id) {
    let mut t = session();
    let project = t.session.create_project(" Boutique ", "Le site", NOW).unwrap();
    let secret = add(&mut t, project, PRODUCTION, "STRIPE_KEY", "sk_1").unwrap();
    (t, project, secret)
}

fn add(t: &mut TestSession, project: Id, environment: &str, name: &str, value: &str) -> crate::Result<Id> {
    let new = NewSecret { vault: t.home(), environment, name, service: "Stripe", value: value.into() };
    t.session.add_secret(project, new, NOW)
}

fn value(t: &TestSession, id: Id) -> ApiSecret {
    match t.session.item(id).unwrap().payload {
        Payload::ApiSecret(secret) => secret,
        _ => panic!("pas une clé d'API"),
    }
}

fn names(t: &TestSession, project: Id, name: &str) -> Vec<String> {
    let secrets = t.session.environment_secrets(Environment { project, name }, 14, NOW).unwrap();
    secrets.into_iter().map(|secret| secret.name).collect()
}

#[test]
fn projets_et_environnements() {
    let (mut t, project, secret) = shop();
    let shown = t.session.projects().unwrap().remove(0);
    assert_eq!((shown.name.as_str(), shown.description.as_str()), ("Boutique", "Le site"));
    let counts: Vec<_> = shown.environments.iter().map(|e| (e.name.as_str(), e.secrets)).collect();
    assert_eq!(counts, [("développement", 0), ("test", 0), (PRODUCTION, 1)]);

    t.session.add_environment(project, "recette", NOW).unwrap();
    assert_eq!(code(t.session.add_environment(project, "Recette", NOW)), ErrorCode::AlreadyExists);
    t.session.rename_environment(project, PRODUCTION, "prod", later(1)).unwrap();
    assert_eq!(value(&t, secret).environment, "prod");
    assert_eq!(names(&t, project, "prod"), ["STRIPE_KEY"]);
    let gone = Environment { project, name: PRODUCTION };
    assert_eq!(code(t.session.environment_secrets(gone, 14, NOW)), ErrorCode::NotFound);
    assert_eq!(code(t.session.remove_environment(project, "prod", NOW)), ErrorCode::Refused);
    t.session.remove_environment(project, "test", NOW).unwrap();

    t.session.update_project(project, "Magasin", "", later(2)).unwrap();
    let generation = t.session.generation();
    t.session.update_project(project, "Magasin", "", later(3)).unwrap();
    assert_eq!(t.session.generation(), generation, "rien n'a changé");
    assert_eq!(code(t.session.update_project(project, " ", "", NOW)), ErrorCode::Invalid);

    // Supprimer le projet ne supprime aucun secret.
    assert_eq!(t.session.delete_project(project, later(4)).unwrap(), 1);
    let t = t.reopen(later(5));
    assert!(t.session.projects().unwrap().is_empty());
    let detached = value(&t, secret);
    assert_eq!((detached.project, detached.value.expose()), (None, "sk_1"));
    let kinds: Vec<_> = t.session.journal().iter().map(|event| event.kind).collect();
    for kind in [EventKind::ProjectCreated, EventKind::ProjectUpdated, EventKind::ProjectDeleted] {
        assert!(kinds.contains(&kind));
    }
}

#[test]
fn ajouter_un_secret() {
    let (mut t, project, _) = shop();
    assert_eq!(code(add(&mut t, project, PRODUCTION, "STRIPE_KEY", "x")), ErrorCode::AlreadyExists);
    assert_eq!(code(add(&mut t, project, PRODUCTION, "2 mots", "x")), ErrorCode::Invalid);
    assert_eq!(code(add(&mut t, project, "ailleurs", "A", "x")), ErrorCode::NotFound);
    assert_eq!(code(add(&mut t, Id::random(), PRODUCTION, "A", "x")), ErrorCode::NotFound);
}

#[test]
fn importer_puis_exporter_un_env() {
    let (mut t, project, secret) = shop();
    let vault = t.vault("Travail");
    let text = "# commentaire\nSTRIPE_KEY='sk 2'\nexport DB_URL=\"a\\nb\"\nVIDE=\nligne sans égal\n";
    let file = read_dotenv(&outside(&t, ".env", text.as_bytes())).unwrap();
    let production = Environment { project, name: PRODUCTION };
    let preview = t.session.preview_dotenv(production, vault, &file, later(1)).unwrap();
    assert_eq!(
        (preview.created.as_slice(), preview.updated.as_slice()),
        (["DB_URL".to_owned()].as_slice(), ["STRIPE_KEY".to_owned()].as_slice())
    );
    assert_eq!((preview.skipped[0].reason, preview.issues[0].line), (SkipReason::EmptyValue, 5));
    assert_eq!(value(&t, secret).value.expose(), "sk_1", "un aperçu n'écrit rien");

    let events = t.session.journal().len();
    assert_eq!(t.session.import_dotenv(production, vault, &file, later(1)).unwrap(), preview);
    assert_eq!(t.session.journal().len(), events + 1, "une ligne pour le lot");
    let renewed = value(&t, secret);
    assert_eq!((renewed.value.expose(), renewed.rotated_at), ("sk 2", Some(later(1))));
    let old = t.session.revisions(secret).unwrap().remove(0);
    assert!(old.secret_replaced);
    let generation = t.session.generation();
    assert_eq!(t.session.import_dotenv(production, vault, &file, later(2)).unwrap().unchanged, 2);
    assert_eq!(t.session.generation(), generation);

    let export = t.session.export_dotenv(production, later(3)).unwrap();
    assert!(export.path.ends_with("production.env") && export.count == 2 && export.skipped.is_empty());
    let back = Dotenv::parse(&fs::read_to_string(&export.path).unwrap()).unwrap();
    assert_eq!(back.get("DB_URL").unwrap().expose(), "a\nb");
    assert_eq!(back.get("STRIPE_KEY").unwrap().expose(), "sk 2");
    assert_eq!(t.session.journal().last().unwrap().kind, EventKind::Exported);

    let unknown = Environment { project, name: "ailleurs" };
    assert_eq!(code(t.session.import_dotenv(unknown, vault, &file, NOW)), ErrorCode::NotFound);
    assert_eq!(code(t.session.import_dotenv(production, project, &file, NOW)), ErrorCode::NotFound);
    assert_eq!(code(read_dotenv(&outside(&t, "x", b"\xff"))), ErrorCode::Unsupported);
    assert_eq!(code(read_dotenv(&outside(&t, "x", &vec![b'a'; 2 << 20]))), ErrorCode::TooLarge);
}

#[test]
fn renouveler() {
    let (mut t, project, secret) = shop();
    assert_eq!(t.session.set_rotation(secret, Some(30), NOW).unwrap(), Saved::Updated);
    assert_eq!(code(t.session.set_rotation(secret, Some(0), NOW)), ErrorCode::Invalid);
    assert!(t.session.due_secrets(14, NOW.plus_days(10)).unwrap().is_empty());
    let due = t.session.due_secrets(14, NOW.plus_days(20)).unwrap();
    assert_eq!((due[0].item, due[0].due, due[0].overdue), (secret, NOW.plus_days(30), false));
    let late = NOW.plus_days(40);
    assert!(t.session.due_secrets(14, late).unwrap()[0].overdue);

    t.session.renew_secret(secret, "sk_2".into(), None, late).unwrap();
    assert_eq!(code(t.session.renew_secret(secret, "sk_2".into(), None, late)), ErrorCode::Invalid);
    assert!(t.session.due_secrets(14, late).unwrap().is_empty());
    let environment = Environment { project, name: PRODUCTION };
    let shown = t.session.environment_secrets(environment, 14, late).unwrap().remove(0);
    assert_eq!(shown.rotation, RotationState::UpToDate { due: late.plus_days(30) });
    assert!(!format!("{shown:?}").contains("sk_2"));

    let recipe = Mode::Token.default_recipe();
    t.session.renew_secret_with(secret, &recipe, Some(late.plus_days(9)), late.plus_days(1)).unwrap();
    let drawn = value(&t, secret);
    assert!(drawn.value.len() >= 16 && drawn.value.expose() != "sk_2");
    assert_eq!(drawn.rotated_at, Some(late.plus_days(1)));
    // Aucune des anciennes valeurs n'est perdue.
    let old: Vec<_> = t
        .session
        .revisions(secret)
        .unwrap()
        .iter()
        .map(|version| t.session.revision(version.id).unwrap())
        .map(|item| match item.payload {
            Payload::ApiSecret(secret) => secret.value.expose().to_owned(),
            _ => panic!(),
        })
        .collect();
    assert_eq!(old, ["sk_2", "sk_1", "sk_1"]);
}

#[test]
fn comparer_et_completer_un_environnement_de_test() {
    let (mut t, project, _) = shop();
    let compared = t.session.compare_environments(project, PRODUCTION, "test").unwrap();
    assert_eq!(compared.missing_right, ["STRIPE_KEY"]);
    let fill = TestFill { source: PRODUCTION, target: "test", vault: t.home(), kind: TestSecretKind::ApiKey };
    assert_eq!(t.session.fill_with_test_secrets(project, fill, NOW).unwrap(), 1);
    assert_eq!(t.session.fill_with_test_secrets(project, fill, NOW).unwrap(), 0);
    let compared = t.session.compare_environments(project, PRODUCTION, "test").unwrap();
    assert!(compared.same_keys() && compared.identical.is_empty());
    assert_eq!(t.session.items(&ItemQuery::default()).unwrap().len(), 2);
}

/// Revenir à l'ancienne valeur d'un secret ne le sort pas de son projet, même si l'environnement a
/// été renommé depuis, et ne le rattache pas à un projet supprimé.
#[test]
fn une_version_passee_reste_dans_son_projet() {
    let (mut t, project, secret) = shop();
    t.session.renew_secret(secret, "sk_2".into(), None, later(1)).unwrap();
    t.session.rename_environment(project, PRODUCTION, "prod", later(2)).unwrap();
    let version = t.session.revisions(secret).unwrap()[0].id;
    t.session.restore_revision(version, later(3)).unwrap();
    assert_eq!(value(&t, secret).value.expose(), "sk_1");
    assert_eq!(names(&t, project, "prod"), ["STRIPE_KEY"]);

    t.session.delete_project(project, later(4)).unwrap();
    let version = t.session.revisions(secret).unwrap()[0].id;
    t.session.restore_revision(version, later(5)).unwrap();
    assert_eq!((value(&t, secret).value.expose(), value(&t, secret).project), ("sk_2", None));
}
