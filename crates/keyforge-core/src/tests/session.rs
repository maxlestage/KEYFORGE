use crate::testing::*;
use crate::{ErrorCode, ItemQuery, Session, SessionKeys};
use keyforge_audit::MAX_EVENTS;
use keyforge_domain::*;
use keyforge_files::{BlobStore, NewFile};
use keyforge_storage::{Store, Table};
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::{ItemFilter, VaultEngine};
use std::fs;
use std::path::Path;

const DAY: u64 = Millis::DAY;

fn database(dir: &Path) -> std::path::PathBuf {
    dir.join("keyforge.redb")
}

/// Tous les octets de tous les fichiers du dossier.
fn disk_bytes(dir: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        all.extend(if path.is_dir() { disk_bytes(&path) } else { fs::read(&path).unwrap() });
    }
    all
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|window| window == text.as_bytes())
}

/// Importe un document, comme le fera le module des documents.
fn add_document(test: &mut TestSession, content: &[u8]) -> (Id, Id) {
    let home = test.home();
    let file = NewFile::new(home, "contrat.pdf", "application/pdf", NOW);
    let file = test.session.blobs().import(&mut &content[..], file).unwrap();
    let payload = Payload::Document(Document {
        file: file.id,
        file_name: file.file_name.clone(),
        mime: file.mime.clone(),
        size: file.size,
    });
    let item = Item::new(home, "Contrat", payload, NOW);
    let id = item.id;
    test.session
        .change(NOW, |change| {
            change.tx.put(&file)?;
            change.save_item(item)
        })
        .unwrap();
    (id, file.id)
}

#[test]
fn cycle_complet_sur_disque() {
    let mut test = session();
    let home = test.home();
    let bank = login(home, "Banque secrète", "ada@exemple.fr", "hunter2-hunter2", "https://banque.fr");
    let bank = test.save_at(bank, later(1));
    let before = test.session.item(bank).unwrap();
    let created = test.session.generation();
    let mut test = test.reopen(later(5));
    assert!(test.session.generation() > created);
    assert_eq!(test.session.item(bank).unwrap(), before);
    let kinds: Vec<_> = test.session.journal().iter().map(|event| event.kind).collect();
    use EventKind::*;
    assert_eq!(kinds, [Unlocked, ItemCreated, Locked, Unlocked]);

    let report = test.session.verify().unwrap();
    assert_eq!(report.vault.records[&RecordKind::Item], 1);
    assert!(report.missing_files.is_empty());
    let bytes = disk_bytes(test.dir.path());
    for secret in ["hunter2", "Banque", "banque.fr", "ada@"] {
        assert!(!contains(&bytes, secret), "{secret} en clair sur le disque");
    }
    let shown = format!("{:?} {:?}", test.session, test.keys);
    assert!(!shown.contains("Banque") && shown.contains("[secret]"));
}

#[test]
fn trois_cles_distinctes() {
    let (a, b) = ([1u8; 32], [2u8; 32]);
    assert_eq!(code(SessionKeys::from_slices(&a, &b, &a)), ErrorCode::Invalid);
    assert_eq!(code(SessionKeys::from_slices(&a, &b, &[3; 31])), ErrorCode::Invalid);
    let keys = SessionKeys::from_slices(&a, &b, &[3; 32]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let same = SessionKeys { autofill: keys.vault.clone(), ..keys };
    assert_eq!(code(Session::create(dir.path(), &same, NOW)), ErrorCode::Invalid);
    assert!(!database(dir.path()).exists());
    let mut test = session();
    assert_eq!(code(test.session.rotate_keys(&same, NOW)), ErrorCode::Invalid);
}

#[test]
fn chaque_ouverture_refusee_a_sa_raison_et_n_efface_rien() {
    let open = |dir: &Path, keys: &SessionKeys, expected| Session::open(dir, keys, expected, NOW);
    let mut test = session();
    let (_, file) = add_document(&mut test, b"contenu");
    let (dir, keys, generation) = test.close();
    let dir = dir.path();
    let blob = dir.join("blobs").join(format!("{file}.kfb"));
    let good = fs::read(database(dir)).unwrap();

    // Déjà ouverte.
    let session = open(dir, &keys, Some(generation)).unwrap();
    assert_eq!(code(open(dir, &keys, None)), ErrorCode::AlreadyOpen);
    drop(session);
    fs::write(database(dir), &good).unwrap();

    // Mauvaise clé : du coffre, des identités.
    let other = SessionKeys::generate();
    assert_eq!(code(open(dir, &other, None)), ErrorCode::WrongKey);
    let identity = SessionKeys { identity: other.identity.clone(), ..keys.clone() };
    assert_eq!(code(open(dir, &identity, None)), ErrorCode::WrongKey);

    // Plus ancienne que prévu.
    assert_eq!(code(open(dir, &keys, Some(generation + 1))), ErrorCode::Rollback);

    // Une base existante n'est jamais recréée.
    assert_eq!(code(Session::create(dir, &keys, NOW)), ErrorCode::AlreadyExists);

    // Un enregistrement retiré, par quelqu'un qui n'a pas les clés.
    let mut store = Store::open(database(dir)).unwrap();
    store
        .write(|tx| {
            let mut first = None;
            tx.iter::<keyforge_storage::StorageError>(Table::Records, |key, _| {
                first.get_or_insert(key.to_vec());
                Ok(())
            })?;
            tx.delete(Table::Records, &first.unwrap())
        })
        .unwrap();
    drop(store);
    assert_eq!(code(open(dir, &keys, None)), ErrorCode::Corrupted);

    // Un fichier abîmé, vide, d'un autre format.
    for bad in [&good[..good.len() / 2], &[][..], &[7u8; 9000][..]] {
        fs::write(database(dir), bad).unwrap();
        assert_eq!(code(open(dir, &keys, None)), ErrorCode::Corrupted);
        assert_ne!(code(Session::create(dir, &keys, NOW)), ErrorCode::Missing);
        assert!(fs::read(database(dir)).unwrap() == bad, "laissé tel quel");
    }

    // D'une version plus récente.
    fs::write(database(dir), &good).unwrap();
    let mut store = Store::open(database(dir)).unwrap();
    store.write(|tx| tx.put(Table::Meta, b"schema", &99u32.to_be_bytes())).unwrap();
    drop(store);
    assert_eq!(code(open(dir, &keys, None)), ErrorCode::NewerVersion);

    // Disparue.
    fs::remove_file(database(dir)).unwrap();
    assert_eq!(code(open(dir, &keys, Some(generation))), ErrorCode::Missing);
    assert!(!database(dir).exists(), "rien n'est recréé");
    assert!(blob.exists(), "aucun refus n'a touché aux fichiers");

    // Et le bon fichier, remis en place, s'ouvre.
    fs::write(database(dir), &good).unwrap();
    open(dir, &keys, Some(generation)).unwrap();
    assert!(blob.exists());
}

/// Une copie en clair laissée par une app tuée n'attend pas que le coffre s'ouvre. Mais une base déjà
/// ouverte est celle d'une autre session, dont les copies servent encore.
#[test]
fn un_refus_efface_les_copies_en_clair() {
    let mut test = session();
    let (document, _) = add_document(&mut test, b"contenu");
    let copy = test.session.export_document(document, NOW).unwrap();
    let refused = Session::open(test.dir.path(), &test.keys, None, NOW);
    assert_eq!(code(refused), ErrorCode::AlreadyOpen);
    assert!(copy.exists());

    let (dir, keys, generation) = test.close();
    for (keys, expected) in [(&SessionKeys::generate(), ErrorCode::WrongKey), (&keys, ErrorCode::Rollback)] {
        fs::create_dir(copy.parent().unwrap()).unwrap();
        fs::write(&copy, b"contenu").unwrap();
        let refused = Session::open(dir.path(), keys, Some(generation + 1), NOW);
        assert_eq!(code(refused), expected);
        assert!(!copy.exists(), "{expected:?}");
    }
    let session = Session::open(dir.path(), &keys, Some(generation), NOW).unwrap();
    assert!(session.damaged_documents().unwrap().is_empty());
}

#[test]
fn creation_interrompue() {
    let dir = tempfile::tempdir().unwrap();
    let keys = SessionKeys::generate();
    // L'app a été tuée après la création du fichier, avant celle du coffre.
    drop(Store::create(database(dir.path())).unwrap());
    assert_eq!(code(Session::open(dir.path(), &keys, None, NOW)), ErrorCode::NotCreated);
    let session = Session::create(dir.path(), &keys, NOW).unwrap();
    assert_eq!(session.vaults().unwrap().len(), 1);
    drop(session);
    assert_eq!(code(Session::create(dir.path(), &keys, NOW)), ErrorCode::AlreadyExists);
}

#[test]
fn retour_en_arriere_refuse_puis_accepte() {
    let mut test = session();
    let home = test.home();
    let old = fs::read(database(test.dir.path())).unwrap();
    test.save(note(home, "Récente", "x"));
    let (dir, keys, generation) = test.close();
    fs::write(database(dir.path()), &old).unwrap();

    let refused = Session::open(dir.path(), &keys, Some(generation), NOW);
    assert_eq!(code(refused), ErrorCode::Rollback);
    let session = Session::open_accepting_older(dir.path(), &keys, generation, NOW).unwrap();
    assert!(session.items(&ItemQuery::default()).unwrap().is_empty());
    assert!(session.generation() > generation, "l'avertissement ne revient pas");
    assert!(session.journal().iter().any(|event| event.kind == EventKind::IntegrityAlert));
    let generation = session.close(NOW).unwrap();
    Session::open(dir.path(), &keys, Some(generation), NOW).unwrap();
}

#[test]
fn renouveler_les_cles() {
    let mut test = session();
    let home = test.home();
    let id = test.save(login(home, "Banque", "ada", "un", ""));
    let new = SessionKeys::generate();
    test.session.rotate_keys(&new, later(1)).unwrap();
    assert_eq!(test.session.keys(), &new);
    test.session.rotate_data_keys(later(2)).unwrap();
    let dates = test.session.key_dates().unwrap();
    assert_eq!((dates.master, dates.data), (later(1), later(2)));
    let rotated = test.session.journal().iter().filter(|event| event.kind == EventKind::KeysRotated);
    assert_eq!(rotated.count(), 2);
    test.session.compact().unwrap();
    test.session.verify().unwrap();

    let (dir, old, generation) = test.close();
    let refused = Session::open(dir.path(), &old, Some(generation), NOW);
    assert_eq!(code(refused), ErrorCode::WrongKey);
    let session = Session::open(dir.path(), &new, Some(generation), NOW).unwrap();
    assert_eq!(password(&session.item(id).unwrap()), "un");
}

#[test]
fn l_ouverture_fait_le_menage() {
    let mut test = session();
    let home = test.home();
    let kept = test.save(note(home, "Gardée", ""));
    let (document, file) = add_document(&mut test, b"contenu");
    test.session.trash(&[kept, document], NOW).unwrap();
    test.session.restore(&[kept], NOW).unwrap();
    // Un import interrompu, une restauration interrompue.
    let orphan = NewFile::new(home, "x", "", NOW);
    let orphan = test.session.blobs().import(&mut &b"orphelin"[..], orphan).unwrap();
    let staging = test.session.staging().to_owned();
    fs::create_dir(staging.join("restore")).unwrap();
    fs::write(staging.join("restore/export.csv"), "clair").unwrap();
    fs::write(staging.join("export.csv"), "clair").unwrap();

    let test = test.reopen(later(29 * DAY));
    assert!(test.session.blobs().contains(file) && !test.session.blobs().contains(orphan.id));
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
    assert!(test.session.item(document).is_ok());

    let test = test.reopen(later(30 * DAY));
    assert_eq!(code(test.session.item(document)), ErrorCode::NotFound);
    assert!(!test.session.blobs().contains(file));
    assert!(test.session.item(kept).is_ok());
    let purged = test.session.journal().iter().find(|event| event.kind == EventKind::ItemPurged);
    assert_eq!(purged.unwrap().subject, Some(document));
}

#[test]
fn verifier_signale_un_fichier_disparu() {
    let mut test = session();
    let (_, file) = add_document(&mut test, b"contenu");
    fs::remove_file(test.dir.path().join("blobs").join(format!("{file}.kfb"))).unwrap();
    assert_eq!(test.session.verify().unwrap().missing_files, [file]);
}

#[test]
fn journal_atomique() {
    let mut test = session();
    let home = test.home();
    let (generation, journal) = (test.session.generation(), test.session.journal().to_vec());
    let refused = test.session.change(NOW, |change| {
        change.save_item(note(home, "Perdue", ""))?;
        Err::<(), _>(crate::CoreError::invalid("refus"))
    });
    assert_eq!(code(refused), ErrorCode::Invalid);
    assert_eq!(test.session.generation(), generation);
    assert_eq!(test.session.journal(), journal);
    assert!(test.session.items(&ItemQuery::default()).unwrap().is_empty());
    // La session continue.
    test.save(note(home, "Gardée", ""));
    assert_eq!(test.session.generation(), generation + 1, "une seule transaction, journal compris");
}

#[test]
fn journal_borne() {
    let mut test = session();
    // Rempli d'un coup : une transaction par événement prendrait des minutes.
    test.session
        .change(NOW, |change| {
            (0..MAX_EVENTS + 10).try_for_each(|_| change.log(EventKind::Exported, None, Some(1)))
        })
        .unwrap();
    assert_eq!(test.session.journal().len(), MAX_EVENTS);
    let home = test.home();
    test.save(note(home, "Une de plus", ""));
    let journal = test.session.journal().to_vec();
    assert_eq!(journal.len(), MAX_EVENTS);
    assert_eq!(journal.last().unwrap().kind, EventKind::ItemCreated);
    let mut stored = test.session.engine().unwrap().all::<Event>().unwrap();
    assert_eq!(stored.len(), MAX_EVENTS);
    let mut journal = journal;
    stored.sort_by_key(|event| event.id);
    journal.sort_by_key(|event| event.id);
    assert_eq!(stored, journal, "la base et la mémoire disent la même chose");
    // Un an plus tard, il ne reste que l'ouverture.
    let test = test.reopen(later(366 * DAY));
    assert_eq!(test.session.journal().len(), 2);
}

#[test]
fn ouvertures_refusees_au_journal() {
    let mut test = session();
    let generation = test.session.generation();
    test.session.log_unlock_failures(0, NOW).unwrap();
    assert_eq!(test.session.generation(), generation);
    test.session.log_unlock_failures(3, NOW).unwrap();
    let last = test.session.journal().last().unwrap();
    assert_eq!((last.kind, last.count), (EventKind::UnlockFailed, Some(3)));
}

#[test]
fn reglages() {
    let mut test = session();
    assert!(test.session.settings().unwrap().is_empty());
    let mut values = serde_json::Map::new();
    values.insert("mode".into(), "strict".into());
    test.session
        .change(NOW, |change| {
            change.put_settings(values.clone())?;
            change.log(EventKind::SettingsChanged, None, None)
        })
        .unwrap();
    let test = test.reopen(NOW);
    assert_eq!(test.session.settings().unwrap(), values);
}

#[test]
fn un_changement_sans_effet_n_ecrit_rien() {
    let mut test = session();
    let generation = test.session.generation();
    test.session.change(NOW, |_| Ok(())).unwrap();
    assert_eq!(test.session.generation(), generation);
}

/// Le pont garde la session derrière un verrou, partagé entre fils.
#[test]
fn la_session_change_de_fil() {
    fn check<T: Send>() {}
    check::<Session>();
}

#[cfg(unix)]
#[test]
fn dossiers_prives_et_liens_refuses() {
    use std::os::unix::fs::PermissionsExt;
    let test = session();
    for name in ["blobs", "staging", "keyforge.redb"] {
        let mode = fs::metadata(test.dir.path().join(name)).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{name}");
    }
    let (dir, keys, _) = test.close();
    // Un dossier de travail remplacé par un lien : ne pas vider ce qu'il désigne.
    let target = tempfile::tempdir().unwrap();
    fs::write(target.path().join("photo.jpg"), "x").unwrap();
    fs::remove_dir(dir.path().join("staging")).unwrap();
    std::os::unix::fs::symlink(target.path(), dir.path().join("staging")).unwrap();
    assert_eq!(code(Session::open(dir.path(), &keys, None, NOW)), ErrorCode::Refused);
    assert!(target.path().join("photo.jpg").exists());
}

/// La base est la seule à dire quels fichiers existent encore : un moteur ouvert à côté voit la
/// même chose que la session.
#[test]
fn la_session_ne_garde_rien_que_la_base_ignore() {
    let mut test = session();
    let home = test.home();
    test.save(note(home, "Note", "x"));
    let (dir, keys, generation) = test.close();
    let masters = keyforge_vault::MasterKeys { vault: keys.vault, identity: keys.identity };
    let store = Store::open(database(dir.path())).unwrap();
    let engine = VaultEngine::open(store, &masters, Some(generation)).unwrap();
    assert_eq!(engine.count(&ItemFilter::default()), 1);
    assert_eq!(engine.generation(), generation);
    assert!(BlobStore::new(dir.path().join("blobs")).unwrap().dir().exists());
}

/// Les vecteurs figés, un enregistrement de chaque type, s'ouvrent par la porte de l'app.
#[test]
fn les_vecteurs_figes_s_ouvrent() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vectors/next");
    let dir = tempfile::tempdir().unwrap();
    fs::copy(vectors.join("keyforge.redb"), dir.path().join("keyforge.redb")).unwrap();
    fs::create_dir(dir.path().join("blobs")).unwrap();
    for blob in fs::read_dir(vectors.join("blobs")).unwrap() {
        let blob = blob.unwrap();
        fs::copy(blob.path(), dir.path().join("blobs").join(blob.file_name())).unwrap();
    }
    let keys = SessionKeys::from_slices(&[0x11; 32], &[0x22; 32], &[0x33; 32]).unwrap();
    let mut session = Session::open(dir.path(), &keys, None, NOW).unwrap();
    assert_eq!(session.waiting_messages().unwrap().len(), 3);
    assert_eq!(session.share_sessions().unwrap().len(), 1);
    assert!(session.damaged_documents().unwrap().is_empty());
    assert!(session.verify().unwrap().missing_files.is_empty());
    // L'état de la synchronisation se lit : effacer y laisse une trace.
    let items: Vec<Id> =
        session.items(&crate::ItemQuery::default()).unwrap().iter().map(|item| item.id).collect();
    assert_eq!(session.purge(&items, NOW).unwrap(), items.len());
}
