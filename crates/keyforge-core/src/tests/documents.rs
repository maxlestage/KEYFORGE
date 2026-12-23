use crate::documents::DamagedFile;
use crate::testing::*;
use crate::{ErrorCode, NewDocument, Session};
use keyforge_domain::{Document, EventKind, FileRecord, Id, Item, Payload};
use keyforge_testkit::{NOW, login};
use keyforge_vault::Saved;
use std::fs;
use std::path::PathBuf;

/// Écrit un fichier de l'utilisateur, hors du coffre.
pub(super) fn outside(t: &TestSession, name: &str, data: &[u8]) -> PathBuf {
    let dir = t.dir.path().join("dehors");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), data).unwrap();
    dir.join(name)
}

/// Ajoute un document à un coffre.
pub(super) fn add(t: &mut TestSession, vault: Id, name: &str, data: &[u8]) -> Id {
    let path = outside(t, name, data);
    let new = NewDocument { vault, title: String::new(), file_name: String::new(), mime: "x/y".into() };
    t.session.add_document(&path, &new, NOW).unwrap()
}

/// Le chiffré d'un document sur le disque.
pub(super) fn blob(t: &TestSession, id: Id) -> PathBuf {
    let file = t.session.document(id).unwrap().file;
    t.dir.path().join(format!("blobs/{file}.kfb"))
}

/// Abîme un octet au milieu d'un fichier.
pub(super) fn corrupt(path: &PathBuf) {
    let mut bytes = fs::read(path).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(path, bytes).unwrap();
}

fn blobs(t: &TestSession) -> usize {
    fs::read_dir(t.dir.path().join("blobs")).unwrap().count()
}

fn exported(session: &mut Session, id: Id) -> Vec<u8> {
    fs::read(session.export_document(id, NOW).unwrap()).unwrap()
}

#[test]
fn ajouter_exporter_effacer() {
    let mut t = session();
    let data: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
    let home = t.home();
    let id = add(&mut t, home, "Relevé 2026.pdf", &data);
    let details = t.session.document(id).unwrap();
    assert_eq!((details.file_name.as_str(), details.size), ("Relevé 2026.pdf", 200_000));
    assert_eq!(t.session.summary(id).unwrap().title, "Relevé 2026.pdf");
    t.session.verify_document(id).unwrap();
    // Ni le nom ni le contenu ne sont lisibles sur le disque.
    let sealed = fs::read(blob(&t, id)).unwrap();
    assert!(!sealed.windows(32).any(|window| window == &data[..32]));

    let path = t.session.export_document(id, NOW).unwrap();
    assert!(path.starts_with(t.dir.path().join("staging")) && path.ends_with("Relevé 2026.pdf"));
    assert_eq!(fs::read(&path).unwrap(), data);
    let last = t.session.journal().last().unwrap();
    assert_eq!((last.kind, last.subject), (EventKind::Exported, Some(id)));
    t.session.clear_exports().unwrap();
    assert!(!path.exists() && t.dir.path().join("staging").is_dir());

    // Une copie oubliée disparaît au verrouillage ; le document reste.
    let forgotten = t.session.export_document(id, NOW).unwrap();
    let (dir, keys, generation) = t.close();
    assert!(!forgotten.exists());
    // App tuée : à l'ouverture suivante.
    fs::create_dir(forgotten.parent().unwrap()).unwrap();
    fs::write(&forgotten, b"clair").unwrap();
    let session = Session::open(dir.path(), &keys, Some(generation), later(1)).unwrap();
    assert!(!forgotten.exists());
    let mut t = TestSession { session, keys, dir };
    assert_eq!(exported(&mut t.session, id), data);
    t.session.trash(&[id], NOW).unwrap();
    t.session.purge(&[id], NOW).unwrap();
    assert_eq!(blobs(&t), 0);
}

/// Une copie qui refuse de s'effacer n'épargne pas les autres.
#[test]
fn effacer_toutes_les_copies_possibles() {
    let mut t = session();
    let home = t.home();
    let id = add(&mut t, home, "a", b"clair");
    let staging = t.dir.path().join("staging");
    // Un simple fichier : l'effacer comme un dossier échoue.
    for n in 0..8 {
        fs::write(staging.join(format!("export-{n}")), b"x").unwrap();
    }
    let copies: Vec<_> = (0..8).map(|_| t.session.export_document(id, NOW).unwrap()).collect();
    let _ = t.session.clear_exports();
    assert!(copies.iter().all(|copy| !copy.exists()), "une copie en clair est restée");
}

#[test]
fn remplacer_garde_l_ancien_dans_l_historique() {
    let mut t = session();
    let home = t.home();
    let id = add(&mut t, home, "a.txt", b"un");
    let path = outside(&t, "a.txt", b"un");
    let replace =
        |t: &mut TestSession, path: &PathBuf| t.session.replace_document(id, path, "", "x/y", later(5));
    assert_eq!(replace(&mut t, &path).unwrap(), Saved::Unchanged);
    assert_eq!(blobs(&t), 1);

    fs::write(&path, b"deux").unwrap();
    assert_eq!(replace(&mut t, &path).unwrap(), Saved::Updated);
    assert_eq!(exported(&mut t.session, id), b"deux");
    let version = t.session.revisions(id).unwrap()[0].id;
    let old = t.session.export_document_version(version, NOW).unwrap();
    assert_eq!(fs::read(old).unwrap(), b"un");

    // Redonner le même fichier répare celui qui est endommagé.
    corrupt(&blob(&t, id));
    assert_eq!(code(t.session.verify_document(id)), ErrorCode::Damaged);
    assert_eq!(replace(&mut t, &path).unwrap(), Saved::Updated);
    assert_eq!(exported(&mut t.session, id), b"deux");
}

#[test]
fn refus_sans_trace() {
    let mut t = session();
    let home = t.home();
    let generation = t.session.generation();
    let new = |vault, name: &str| NewDocument {
        vault,
        title: String::new(),
        file_name: name.into(),
        mime: String::new(),
    };
    let path = outside(&t, "a.txt", b"x");
    let dir = t.dir.path().to_owned();
    assert_eq!(code(t.session.add_document(&dir, &new(home, ""), NOW)), ErrorCode::Refused);
    assert_eq!(code(t.session.add_document(&dir.join("rien"), &new(home, ""), NOW)), ErrorCode::NotFound);
    assert_eq!(code(t.session.add_document(&path, &new(Id::random(), ""), NOW)), ErrorCode::NotFound);
    let long = new(home, &"a".repeat(2_000));
    assert_eq!(code(t.session.add_document(&path, &long, NOW)), ErrorCode::Invalid);

    let bank = t.save(login(home, "Banque", "ada", "x", ""));
    assert_eq!(code(t.session.replace_document(bank, &path, "", "", NOW)), ErrorCode::Invalid);
    assert_eq!(code(t.session.export_document(bank, NOW)), ErrorCode::Invalid);
    assert_eq!((t.session.generation(), blobs(&t)), (generation + 1, 0));
    // Un nom hostile ne sort pas du dossier de travail.
    let id = t.session.add_document(&path, &new(home, "../../évasion.txt"), NOW).unwrap();
    let copy = t.session.export_document(id, NOW).unwrap();
    assert!(copy.starts_with(dir.join("staging")) && copy.ends_with("évasion.txt"));
}

/// Le chiffré est écrit, puis l'entrée est refusée : il ne reste pas orphelin.
#[test]
fn un_echec_apres_le_fichier_ne_laisse_rien() {
    let mut t = session();
    let path = outside(&t, "a.txt", b"x");
    let title = "t".repeat(2_000);
    let new = NewDocument { vault: t.home(), title, file_name: String::new(), mime: String::new() };
    assert_eq!(code(t.session.add_document(&path, &new, NOW)), ErrorCode::Invalid);
    assert_eq!(blobs(&t), 0);
}

#[test]
fn les_fichiers_perdus_ou_alteres_sont_listes() {
    let mut t = session();
    let home = t.home();
    let [good, altered, missing] = ["a", "b", "c"].map(|name| add(&mut t, home, name, name.as_bytes()));
    assert!(t.session.damaged_documents().unwrap().is_empty());
    let [altered_file, missing_file] = [altered, missing].map(|id| t.session.document(id).unwrap().file);
    corrupt(&blob(&t, altered));
    fs::remove_file(blob(&t, missing)).unwrap();
    let mut found = t.session.damaged_documents().unwrap();
    found.sort_by_key(|damaged| damaged.missing);
    assert_eq!(
        found,
        [
            DamagedFile { file: altered_file, items: vec![altered], missing: false },
            DamagedFile { file: missing_file, items: vec![missing], missing: true },
        ]
    );
    // Rien n'est exporté d'un fichier altéré, pas même son début.
    assert_eq!(code(t.session.export_document(altered, NOW)), ErrorCode::Damaged);
    assert_eq!(fs::read_dir(t.dir.path().join("staging")).unwrap().count(), 0);
    t.session.verify_document(good).unwrap();
}

/// Un document venu d'une sauvegarde faite sans son fichier.
#[test]
fn document_sans_fichier() {
    let mut t = session();
    let document = Document { file: Id::random(), file_name: "a".into(), mime: String::new(), size: 1 };
    let item = Item::new(t.home(), "Perdu", Payload::Document(document.clone()), NOW);
    t.session
        .change(NOW, |change| {
            change.tx.put(&item)?;
            change.log(EventKind::BackupRestored, None, None)
        })
        .unwrap();
    assert_eq!(code(t.session.document(item.id)), ErrorCode::Damaged);
    assert_eq!(t.session.damaged_documents().unwrap()[0].file, document.file);
    // Lui redonner un fichier le répare.
    let path = outside(&t, "a", b"retrouve");
    t.session.replace_document(item.id, &path, "", "", later(1)).unwrap();
    assert_eq!(exported(&mut t.session, item.id), b"retrouve");
    assert_eq!(t.session.engine().unwrap().ids::<FileRecord>().len(), 1);
}
