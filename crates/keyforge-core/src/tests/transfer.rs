use super::documents::{add, outside};
use crate::formats::{ColumnMap, IgnoreReason, NoticeKind, Source};
use crate::testing::*;
use crate::{
    ErrorCode, ImportOptions, ImportStatus, ItemFilter, ItemQuery, KeyCost, PendingImport, PlaintextFormat,
    read_csv_columns,
};
use keyforge_domain::*;
use keyforge_testkit::{NOW, api_secret, login, note};
use std::fs;
use std::path::{Path, PathBuf};

const CSV: &str = "Title,URL,Username,Password,Notes,OTPAuth\n\
    Banque,https://banque.fr,ada,un,,\n\
    Banque,https://banque.fr,ada,un,,\n\
    Forum,https://forum.fr,ada,deux,privé,\n";

fn read(t: &TestSession, name: &str, content: &str) -> PendingImport {
    let path = outside(t, name, content.as_bytes());
    t.session.read_import(&path, &ImportOptions::default(), NOW).unwrap()
}

fn statuses(t: &TestSession, pending: &PendingImport, vault: Id) -> Vec<ImportStatus> {
    t.session.preview_import(pending, vault).unwrap().lines.iter().map(|line| line.status).collect()
}

#[test]
fn apercu_puis_import_dans_le_coffre_choisi() {
    use ImportStatus::{Duplicate, New};
    let mut t = session();
    let home = t.home();
    let work = t.vault("Travail");
    let generation = t.session.generation();
    let pending = read(&t, "export.csv", CSV);
    let preview = t.session.preview_import(&pending, work).unwrap();
    assert_eq!(preview.source, Source::ApplePasswords);
    assert_eq!(preview.lines.iter().map(|line| line.status).collect::<Vec<_>>(), [New, Duplicate, New]);
    assert_eq!(preview.lines[2].summary.site.as_deref(), Some("forum.fr"));
    assert_eq!(preview.lines[2].summary.vault, work);
    let shown = format!("{preview:?} {pending:?}");
    assert!(!shown.contains("deux") && !shown.contains("privé"), "{shown}");
    assert_eq!(t.session.generation(), generation, "un aperçu n'écrit rien");

    let outcome = t.session.import(&pending, work, false, NOW).unwrap();
    assert_eq!((outcome.created.len(), outcome.duplicates, outcome.incomplete), (2, 1, 0));
    let event = t.session.journal().last().unwrap().clone();
    assert_eq!((event.kind, event.count), (EventKind::Imported, Some(2)));
    let vaults = t.session.vaults().unwrap();
    assert_eq!(vaults.iter().find(|vault| vault.id == work).unwrap().active, 2);

    // Rejouer n'ajoute rien et n'écrit rien ; un autre coffre est un autre choix.
    let again = read(&t, "export.csv", CSV);
    assert_eq!(statuses(&t, &again, work), [Duplicate; 3]);
    let generation = t.session.generation();
    assert_eq!(t.session.import(&again, work, false, NOW).unwrap().created, []);
    assert_eq!(t.session.generation(), generation);
    assert_eq!(statuses(&t, &again, home), [New, Duplicate, New]);
    assert_eq!(t.session.import(&again, work, true, NOW).unwrap().created.len(), 3);

    // Une entrée jetée revient ; un mot de passe changé depuis n'est pas écrasé.
    let mut t = session();
    let home = t.home();
    let pending = read(&t, "export.csv", CSV);
    let created = t.session.import(&pending, home, false, NOW).unwrap().created;
    t.session.trash(&[created[1]], NOW).unwrap();
    let changed = with_password(t.session.item(created[0]).unwrap(), "neuf");
    t.save_at(changed, later(1));
    assert_eq!(statuses(&t, &pending, home), [New, Duplicate, New]);
    t.session.import(&pending, home, false, later(2)).unwrap();
    assert_eq!(password(&t.session.item(created[0]).unwrap()), "neuf");
    assert_eq!(t.session.items(&ItemQuery::default()).unwrap().len(), 3);
    assert_eq!(code(t.session.import(&pending, Id::random(), false, NOW)), ErrorCode::NotFound);
}

#[test]
fn csv_inconnu_en_designant_ses_colonnes() {
    let mut t = session();
    let path = outside(&t, "a.csv", "nom du site;compte;sésame\nBanque;ada;un\n".as_bytes());
    let error = t.session.read_import(&path, &ImportOptions::default(), NOW);
    assert_eq!(code(error), ErrorCode::Unsupported);
    let (headers, _) = read_csv_columns(&path).unwrap();
    assert_eq!(headers, ["nom du site", "compte", "sésame"]);
    let columns = ColumnMap {
        has_header: true,
        title: Some(0),
        username: Some(1),
        password: Some(2),
        ..ColumnMap::guess(&[])
    };
    let options = ImportOptions { columns: Some(&columns), ..ImportOptions::default() };
    let pending = t.session.read_import(&path, &options, NOW).unwrap();
    let home = t.home();
    let id = t.session.import(&pending, home, false, NOW).unwrap().created[0];
    assert_eq!(password(&t.session.item(id).unwrap()), "un");
}

#[test]
fn bitwarden_json() {
    let mut t = session();
    let json = r#"{"encrypted":false,"folders":[{"id":"f","name":"Perso"}],"items":[
        {"id":"x","type":1,"name":"Banque","folderId":"f","login":{"username":"ada","password":"un",
         "uris":[{"uri":"https://banque.fr"}]}},
        7]}"#;
    let pending = read(&t, "bw.json", json);
    let preview = t.session.preview_import(&pending, t.home()).unwrap();
    assert_eq!((preview.source, preview.lines.len()), (Source::BitwardenJson, 1));
    assert_eq!(preview.ignored[0].reason, IgnoreReason::Unreadable);
    let home = t.home();
    let id = t.session.import(&pending, home, false, NOW).unwrap().created[0];
    assert_eq!(t.session.item(id).unwrap().folder, "Perso");
}

fn vector(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vectors/legacy").join(name)
}

#[test]
fn sauvegarde_de_keyforge_1() {
    let secrets = fs::read(vector("secrets.json")).unwrap();
    let secrets: serde_json::Value = serde_json::from_slice(&secrets).unwrap();
    let mut t = session();
    let path = vector("backup-v4.txt");
    let open = |phrase, limit| {
        t.session.read_import(&path, &ImportOptions { phrase, limit, columns: None }, NOW).map(|_| ())
    };
    assert_eq!(code(open(None, KeyCost::LIMIT)), ErrorCode::PassphraseRequired);
    assert_eq!(code(open(Some("pas la bonne"), KeyCost::LIMIT)), ErrorCode::WrongPassphrase);
    let phrase = secrets["phrase"].as_str();
    assert_eq!(code(open(phrase, KeyCost { memory_kib: 1024, passes: 9 })), ErrorCode::Refused);
    let pending =
        t.session.read_import(&path, &ImportOptions { phrase, ..ImportOptions::default() }, NOW).unwrap();
    let home = t.home();
    let outcome = t.session.import(&pending, home, true, NOW).unwrap();
    assert!(!outcome.created.is_empty());
    // Importées sous leurs identifiants : une seconde fois, de nouveaux, sans rien écraser.
    let again = t.session.import(&pending, home, true, NOW).unwrap();
    assert!(again.created.iter().all(|id| !outcome.created.contains(id)));
    let mut t = t.reopen(later(1));
    t.session.verify().unwrap();
}

/// Tout ce qu'un export JSON contient revient, sauf ce qui n'y est pas.
#[test]
fn export_json_en_clair_et_retour() {
    let mut old = session();
    // Le premier coffre, avant qu'un second du même instant ne rende l'ordre incertain.
    let first = old.home();
    let work = old.vault("Travail");
    let mut bank = login(first, "Banque", "ada", "s3cr3t", "banque.fr");
    bank.tags = vec!["argent".into()];
    let bank = old.save(bank);
    old.save(note(work, "Réunion", "ordre du jour"));
    let project = old.session.create_project("Boutique", "", NOW).unwrap();
    let mut key = api_secret(first, "STRIPE", "sk_1");
    let Payload::ApiSecret(secret) = &mut key.payload else { panic!() };
    secret.project = Some(project);
    old.save(key);
    let trashed = old.save(note(work, "Jetée", "x"));
    old.session.trash(&[trashed], NOW).unwrap();
    let document = add(&mut old, first, "contrat.pdf", b"x");

    let everything = ItemFilter::everything();
    let export = old.session.export_plaintext(PlaintextFormat::Json, &everything, NOW).unwrap();
    assert_eq!((export.count, export.documents.as_slice()), (5, [document].as_slice()));
    let text = fs::read_to_string(&export.path).unwrap();
    assert!(text.contains("s3cr3t") && export.path.ends_with("KeyForge en clair.json"));
    let event = old.session.journal().last().unwrap();
    assert_eq!((event.kind, event.count), (EventKind::Exported, Some(5)));

    let mut new = session();
    let home = new.home();
    let much_later = NOW.plus_days(100);
    let pending = read(&new, "x.json", &text);
    let outcome = new.session.import(&pending, home, false, much_later).unwrap();
    assert_eq!((outcome.created.len(), outcome.incomplete), (4, 1));
    let mut new = new.reopen(much_later.plus_days(1));
    let back = new.session.item(bank).unwrap();
    assert_eq!((back.created_at, back.vault, back.tags.len()), (NOW, home, 1));
    assert_eq!(new.session.item(trashed).unwrap().trashed_at, Some(much_later), "pas effacée");
    let filter = ItemFilter { kinds: vec![ItemKind::ApiSecret], ..ItemFilter::default() };
    let key = new.session.items(&ItemQuery { filter, ..ItemQuery::default() }).unwrap().remove(0);
    let Payload::ApiSecret(secret) = new.session.item(key.id).unwrap().payload else { panic!() };
    assert_eq!(secret.project, None, "le projet n'est pas dans l'export");
    new.session.verify().unwrap();

    // Dans la base d'origine, tout est déjà là, document compris.
    let pending = read(&old, "x.json", &text);
    let home_statuses = statuses(&old, &pending, first);
    assert_eq!(home_statuses.iter().filter(|s| **s == ImportStatus::Duplicate).count(), 3);
}

/// Un fichier hostile : identifiants déjà pris par autre chose, dates du futur.
#[test]
fn json_hostile() {
    let mut t = session();
    let home = t.home();
    let mut taken = note(home, "Coffre", "x");
    taken.id = home;
    let mut settings = note(home, "Réglages", "x");
    settings.id = Settings::ID;
    let mut future = note(home, "Futur", "x");
    (future.created_at, future.updated_at) = (Millis(u64::MAX), Millis(u64::MAX));
    future.trashed_at = Some(Millis(0));
    let mut state = note(home, "État", "x");
    state.id = SyncPart::id_of(1);
    let items = [taken, settings, future, state];
    let json = crate::formats::export_plaintext_json(&[], &items, NOW).unwrap();
    let pending = read(&t, "x.json", json.expose());
    let preview = t.session.preview_import(&pending, home).unwrap();
    assert_eq!(preview.lines[0].notices, [NoticeKind::VaultReplaced]);
    let created = t.session.import(&pending, home, false, NOW).unwrap().created;
    assert!(!created.contains(&home) && !created.contains(&Settings::ID));
    assert!(!created.contains(&SyncPart::id_of(1)));
    let future = t.session.item(created[2]).unwrap();
    assert_eq!((future.created_at, future.updated_at, future.trashed_at), (NOW, NOW, Some(NOW)));
    let mut t = t.reopen(later(1));
    t.session.verify().unwrap();
    t.session.items(&ItemQuery::default()).unwrap();
}

#[test]
fn export_csv_en_clair() {
    let mut t = session();
    assert_eq!(
        code(t.session.export_plaintext(PlaintextFormat::Csv, &ItemFilter::default(), NOW)),
        ErrorCode::Refused
    );
    let formula = t.save(login(t.home(), "Banque", "ada", "=1+1", "banque.fr"));
    let archived = t.save(note(t.home(), "Vieille", "x"));
    t.session.set_archived(&[archived], true, NOW).unwrap();
    let export = t.session.export_plaintext(PlaintextFormat::Csv, &ItemFilter::default(), NOW).unwrap();
    assert_eq!((export.count, export.formula_like), (1, vec![formula]));
    assert!(fs::read_to_string(&export.path).unwrap().contains("=1+1"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&export.path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    t.session.clear_exports().unwrap();
    assert!(!export.path.exists());
}

#[test]
fn fichiers_refuses() {
    let mut t = session();
    let backup = t.dir.path().join("x.keyforge");
    let request = crate::BackupRequest {
        scope: crate::BackupScope::Complete,
        cost: crate::Cost::Minimum,
        without_damaged_files: false,
    };
    t.session.create_backup(&backup, "correct cheval pile", &request, NOW).unwrap();
    let read = |path: &Path| code(t.session.read_import(path, &ImportOptions::default(), NOW));
    assert_eq!(read(&backup), ErrorCode::Refused);
    assert_eq!(read(t.dir.path()), ErrorCode::Refused);
    assert_eq!(read(&outside(&t, "a", b"")), ErrorCode::Unsupported);
    assert_eq!(read(&outside(&t, "a", b"\xff\xfe\x00")), ErrorCode::Unsupported);
    assert_eq!(read(&vector("vault-v2.sealed.txt")), ErrorCode::WrongKey);
    let big = outside(&t, "gros", b"");
    fs::File::options().write(true).open(&big).unwrap().set_len(33 << 20).unwrap();
    assert_eq!(read(&big), ErrorCode::TooLarge);
}
