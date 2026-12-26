use super::documents::{add, blob, corrupt, outside};
use crate::developer::NewSecret;
use crate::session::Source;
use crate::testing::disk::{Fault, FaultyDisk};
use crate::testing::*;
use crate::{
    BackupFormat, BackupReport, BackupRequest, BackupScope, Cost, Environment, ErrorCode, ItemQuery, KeyCost,
    OpenBackup, Result, Session, SessionKeys, Tracker, inspect_backup,
};
use keyforge_domain::*;
use keyforge_recovery::{Selection, Strategy};
use keyforge_storage::Store;
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::{MasterKeys, TRASH_DAYS, VaultEngine};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const PHRASE: &str = "correct cheval pile agrafe";
const LIMIT: KeyCost = KeyCost::LIMIT;

pub(super) fn request(scope: BackupScope) -> BackupRequest {
    BackupRequest { scope, cost: Cost::Minimum, without_damaged_files: false }
}

fn file(t: &TestSession) -> PathBuf {
    t.dir.path().join("copie.keyforge")
}

/// Sauvegarde `t` dans son dossier ; rend le chemin.
fn back_up(t: &mut TestSession, scope: BackupScope) -> PathBuf {
    let path = file(t);
    let report = t.session.create_backup(&path, PHRASE, &request(scope), NOW).unwrap();
    assert!(report.omitted.is_empty() && report.recorded);
    path
}

fn open(session: &Session, path: &Path) -> OpenBackup {
    session.open_backup(path, PHRASE, LIMIT, NOW).unwrap()
}

fn restore(t: &mut TestSession, path: &Path, strategy: Strategy, now: Millis) -> crate::RestoreReport {
    let backup = open(&t.session, path);
    let preview = t.session.preview_restore(&backup, strategy, now).unwrap();
    let report = t.session.restore_backup(&backup, strategy, now).unwrap();
    assert!(report.verified);
    assert_eq!(preview.summary, report.changes.summary);
    assert!(t.session.damaged_documents().unwrap().is_empty());
    assert_eq!(t.session.sweep().unwrap().removed, 0, "un orphelin est resté");
    drop(backup);
    assert_eq!(fs::read_dir(t.session.staging()).unwrap().count(), 0, "copie de travail oubliée");
    report
}

fn titles(session: &Session) -> Vec<String> {
    session.items(&ItemQuery::default()).unwrap().into_iter().map(|item| item.title).collect()
}

fn read(session: &mut Session, document: Id) -> Vec<u8> {
    let bytes = fs::read(session.export_document(document, NOW).unwrap()).unwrap();
    session.clear_exports().unwrap();
    bytes
}

/// Un coffre avec un identifiant à deux versions et un document.
pub(super) fn filled() -> (TestSession, Id, Id) {
    let mut t = session();
    let bank = login(t.home(), "Banque", "ada", "un", "banque.fr");
    let id = t.save(bank.clone());
    t.save_at(with_password(bank, "deux"), later(1));
    let home = t.home();
    let document = add(&mut t, home, "contrat.pdf", b"contenu du contrat");
    (t, id, document)
}

#[test]
fn sauvegarder_verifier_restaurer_ailleurs() {
    let (mut old, bank, document) = filled();
    let path = back_up(&mut old, BackupScope::Complete);
    let info = inspect_backup(&path).unwrap();
    assert_eq!(info.format, BackupFormat::KeyForge);
    assert_eq!(info.cost, Some(KeyCost { memory_kib: 19_456, passes: 2 }));
    let bytes = fs::read(&path).unwrap();
    assert!(!bytes.windows(6).any(|window| window == b"Banque"));

    let trace = old.session.backups().unwrap().remove(0);
    assert_eq!((trace.items, trace.size, trace.verified_at), (2, bytes.len() as u64, None));
    let verified = old.session.verify_backup(&path, PHRASE, LIMIT, later(5)).unwrap();
    assert!(verified.known);
    assert_eq!((verified.preview.items, verified.preview.files), (2, 1));
    assert_eq!(old.session.backups().unwrap()[0].verified_at, Some(later(5)));
    assert_eq!(old.session.journal().last().unwrap().kind, EventKind::BackupVerified);

    let mut new = session();
    assert!(!new.session.verify_backup(&path, PHRASE, LIMIT, NOW).unwrap().known);
    let report = restore(&mut new, &path, Strategy::Replace, later(9));
    assert_eq!(report.changes.deleted.len(), 1, "le coffre vide du téléphone neuf");
    assert_eq!(new.home(), old.home());
    assert_eq!(password(&new.session.item(bank).unwrap()), "deux");
    assert!(new.session.revisions(bank).unwrap().is_empty(), "l'historique demande une archive");
    assert_eq!(read(&mut new.session, document), b"contenu du contrat");
    let event = new.session.journal().iter().rfind(|e| e.kind == EventKind::BackupRestored).unwrap();
    assert_eq!((event.subject, event.count), (Some(trace.id), Some(2)));

    // Tout tient après une réouverture, et recommencer ne change rien.
    let mut new = new.reopen(later(10));
    assert_eq!(titles(&new.session), ["Banque", "contrat.pdf"]);
    for strategy in [Strategy::Merge, Strategy::Replace] {
        let again = restore(&mut new, &path, strategy, later(11)).changes.summary;
        assert_eq!((again.created, again.replaced, again.deleted), (0, 0, 0), "{strategy:?}");
    }
    let copies = restore(&mut new, &path, Strategy::Copies, later(12)).changes.summary;
    assert!(copies.created >= 4 && copies.replaced == 0);
    assert_eq!(titles(&new.session).len(), 4);
}

#[test]
fn une_archive_porte_l_historique() {
    let (mut old, bank, document) = filled();
    let other = outside(&old, "contrat.pdf", b"avenant");
    old.session.replace_document(document, &other, "", "x/y", later(3)).unwrap();
    // Un fichier que seul l'historique cite n'est pas dans une sauvegarde complète.
    let path = back_up(&mut old, BackupScope::Complete);
    assert_eq!(open(&old.session, &path).preview().files, 1);
    let path = back_up(&mut old, BackupScope::Archive);
    let mut new = session();
    restore(&mut new, &path, Strategy::Replace, later(9));
    let versions = new.session.revisions(bank).unwrap();
    assert_eq!(password(&new.session.revision(versions[0].id).unwrap()), "un");
    let version = new.session.revisions(document).unwrap()[0].id;
    let old_file = new.session.export_document_version(version, NOW).unwrap();
    assert_eq!(fs::read(old_file).unwrap(), b"contenu du contrat");
}

#[test]
fn fusionner_garde_le_plus_recent() {
    let (mut t, bank, _) = filled();
    let path = back_up(&mut t, BackupScope::Complete);
    let mut item = t.session.item(bank).unwrap();
    item = with_password(item, "trois");
    t.save_at(item, later(100));
    let home = t.home();
    let added = add(&mut t, home, "ajouté depuis", b"x");
    restore(&mut t, &path, Strategy::Merge, later(200));
    assert_eq!(password(&t.session.item(bank).unwrap()), "trois");
    t.session.item(added).unwrap();

    let report = restore(&mut t, &path, Strategy::Replace, later(300));
    assert_eq!(password(&t.session.item(bank).unwrap()), "deux");
    assert!(report.changes.deleted.contains(&(RecordKind::Item, added)));
    assert_eq!(code(t.session.item(added)), ErrorCode::NotFound);
}

#[test]
fn selection() {
    let (mut t, bank, document) = filled();
    let work = t.vault("Travail");
    let inside = t.save(note(work, "Réunion", "x"));
    let selected = |selection| BackupScope::Selective(Box::new(selection));
    let mut try_with = |selection| {
        let path = file(&t);
        t.session.create_backup(&path, PHRASE, &request(selected(selection)), NOW)
    };
    assert_eq!(code(try_with(Selection::default())), ErrorCode::Invalid);
    let unknown = Selection { items: [bank, Id::random()].into(), ..Selection::default() };
    assert_eq!(code(try_with(unknown)), ErrorCode::NotFound);

    let selection = Selection { vaults: [work].into(), items: [document].into(), ..Selection::default() };
    let path = back_up(&mut t, selected(selection));
    let mut new = session();
    let kept = new.save(note(new.home(), "Déjà là", "x"));
    // Remplacer par une sauvegarde partielle n'efface rien.
    let report = restore(&mut new, &path, Strategy::Replace, later(9));
    assert!(report.changes.deleted.is_empty());
    new.session.item(kept).unwrap();
    new.session.item(inside).unwrap();
    assert_eq!(read(&mut new.session, document), b"contenu du contrat");
    assert_eq!(code(new.session.item(bank)), ErrorCode::NotFound);
}

/// Ne choisir qu'un projet sauvegarde ses secrets, et les rend sur un coffre neuf.
#[test]
fn un_projet_seul_se_sauvegarde_et_se_restaure() {
    let (mut t, bank, _) = filled();
    let project = t.session.create_project("Boutique", "Le site", NOW).unwrap();
    let (home, work) = (t.home(), t.vault("Travail"));
    let mut add = |vault, environment, name| {
        let new = NewSecret::new(vault, environment, name, "sk_1".into());
        t.session.add_secret(project, new, NOW).unwrap()
    };
    let (key, url, old) =
        (add(work, "production", "CLE"), add(home, "test", "URL"), add(work, "test", "VIEUX"));
    t.session.trash(&[old], NOW).unwrap();

    let selection = Selection { projects: [project].into(), ..Selection::default() };
    let path = back_up(&mut t, BackupScope::Selective(Box::new(selection)));
    let mut new = session();
    let report = restore(&mut new, &path, Strategy::Merge, later(9));
    assert!(report.verified && report.changes.dangling.is_empty());
    let shown = new.session.projects().unwrap().remove(0);
    assert_eq!((shown.id, shown.name.as_str(), shown.description.as_str()), (project, "Boutique", "Le site"));
    for (id, name, variable) in [(key, "production", "CLE"), (url, "test", "URL")] {
        let environment = Environment { project, name };
        let secrets = new.session.environment_secrets(environment, 14, NOW).unwrap();
        assert_eq!(
            secrets.iter().map(|s| (s.item.id, s.name.as_str())).collect::<Vec<_>>(),
            [(id, variable)]
        );
        let Payload::ApiSecret(secret) = new.session.item(id).unwrap().payload else { panic!("type") };
        assert_eq!(secret.value.expose(), "sk_1");
    }
    assert!(new.session.item(old).unwrap().trashed_at.is_some());
    assert_eq!(code(new.session.item(bank)), ErrorCode::NotFound);
}

#[test]
fn un_fichier_endommage_n_empeche_pas_de_sauvegarder_le_reste() {
    let (mut t, bank, document) = filled();
    let home = t.home();
    let good = add(&mut t, home, "bon.txt", b"bon");
    let path = back_up(&mut t, BackupScope::Complete);
    let before = fs::read(&path).unwrap();
    let damaged = t.session.document(document).unwrap().file;
    corrupt(&blob(&t, document));

    let mut request = request(BackupScope::Complete);
    let error = t.session.create_backup(&path, PHRASE, &request, NOW).unwrap_err();
    assert_eq!(error.code, ErrorCode::Damaged);
    assert_eq!(fs::read(&path).unwrap(), before, "la bonne sauvegarde reste");
    assert_eq!(t.session.backups().unwrap().len(), 1);

    request.without_damaged_files = true;
    let partial = t.dir.path().join("partielle.keyforge");
    let BackupReport { omitted, .. } = t.session.create_backup(&partial, PHRASE, &request, NOW).unwrap();
    assert_eq!(
        omitted.iter().map(|f| (f.file, f.items.as_slice())).collect::<Vec<_>>(),
        [(damaged, [document].as_slice())]
    );
    let mut new = session();
    let backup = open(&new.session, &partial);
    let report = new.session.restore_backup(&backup, Strategy::Replace, NOW).unwrap();
    assert!(report.verified && report.changes.dangling.len() == 1);
    assert_eq!(read(&mut new.session, good), b"bon");
    new.session.item(bank).unwrap();
    assert_eq!(code(new.session.document(document)), ErrorCode::Damaged);

    // La première sauvegarde, faite avant le dommage, répare le fichier.
    restore(&mut t, &path, Strategy::Merge, later(5));
    assert_eq!(read(&mut t.session, document), b"contenu du contrat");
    assert_eq!(read(&mut new.session, good), b"bon");
}

#[test]
fn une_sauvegarde_refusee_ne_laisse_rien() {
    let (mut t, ..) = filled();
    let path = back_up(&mut t, BackupScope::Complete);
    let before = fs::read(&path).unwrap();
    let files = |t: &TestSession| fs::read_dir(t.dir.path()).unwrap().count();
    let count = files(&t);
    let complete = request(BackupScope::Complete);
    assert_eq!(code(t.session.create_backup(&path, "court", &complete, NOW)), ErrorCode::WeakPassphrase);
    let absent = t.dir.path().join("absent/x.keyforge");
    assert_eq!(code(t.session.create_backup(&absent, PHRASE, &complete, NOW)), ErrorCode::NotFound);
    let directory = t.dir.path().join("dehors");
    t.session.create_backup(&directory, PHRASE, &complete, NOW).unwrap_err();
    t.session.create_backup(Path::new("/"), PHRASE, &complete, NOW).unwrap_err();
    assert_eq!((fs::read(&path).unwrap(), files(&t)), (before, count));
}

#[test]
fn une_sauvegarde_ne_remplace_jamais_la_base() {
    let (mut t, ..) = filled();
    let base = t.dir.path().join("keyforge.redb");
    let complete = request(BackupScope::Complete);
    assert_eq!(code(t.session.create_backup(&base, PHRASE, &complete, NOW)), ErrorCode::Refused);
    let detour = t.dir.path().join("blobs/../keyforge.redb");
    assert_eq!(code(t.session.create_backup(&detour, PHRASE, &complete, NOW)), ErrorCode::Refused);
    let items = t.session.vaults().unwrap();
    assert_eq!(t.reopen(NOW).session.vaults().unwrap(), items);
}

#[test]
fn une_sauvegarde_abimee_ou_etrangere_ne_change_rien() {
    let (mut t, ..) = filled();
    let path = back_up(&mut t, BackupScope::Complete);
    let generation = t.session.generation();
    let wrong = t.session.open_backup(&path, "une autre phrase", LIMIT, NOW);
    assert_eq!(code(wrong), ErrorCode::WrongPassphrase);
    let bytes = fs::read(&path).unwrap();
    let mut flipped = bytes.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    let mut newer = bytes.clone();
    newer[17] = 9;
    for (content, expected) in [
        (&flipped[..], ErrorCode::Damaged),
        (&bytes[..bytes.len() - 100], ErrorCode::Damaged),
        (&bytes[..20], ErrorCode::Damaged),
        (&newer[..], ErrorCode::NewerVersion),
        (&b"\xff\xfe"[..], ErrorCode::Unsupported),
        (&b""[..], ErrorCode::Unsupported),
    ] {
        fs::write(&path, content).unwrap();
        assert_eq!(code(t.session.open_backup(&path, PHRASE, LIMIT, NOW)), expected);
        assert_eq!(code(t.session.verify_backup(&path, PHRASE, LIMIT, NOW)), expected);
    }
    assert_eq!(t.session.generation(), generation);
    assert_eq!(fs::read_dir(t.session.staging()).unwrap().count(), 0);
}

/// Une corbeille ancienne, restaurée telle quelle, serait effacée à l'ouverture suivante.
#[test]
fn la_corbeille_restauree_survit_a_la_reouverture() {
    let (mut old, bank, _) = filled();
    old.session.trash(&[bank], NOW).unwrap();
    let path = back_up(&mut old, BackupScope::Complete);
    let much_later = NOW.plus_days(TRASH_DAYS + 5);
    let mut new = session();
    restore(&mut new, &path, Strategy::Replace, much_later);
    let new = new.reopen(much_later.plus_days(1));
    assert_eq!(new.session.item(bank).unwrap().trashed_at, Some(much_later));
}

fn contact() -> Contact {
    Contact {
        id: Id::random(),
        name: "Bob".into(),
        bundle: vec![1; 100],
        fingerprint: "AAAA".into(),
        bundle_at: None,
        status: ContactStatus::Verified,
        verified_at: None,
        signing_key: Some(vec![7; 32]),
        created_at: NOW,
        updated_at: NOW,
    }
}

fn identity() -> Identity {
    Identity {
        id: Id::random(),
        name: "iPhone".into(),
        identity_type: IdentityType::Brocolis,
        public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::BrocolisBundle, bytes: vec![1; 32] }],
        private_keys: Vec::new(),
        fingerprint: "BBBB".into(),
        created_at: NOW,
        expires_at: None,
        status: IdentityStatus::Active,
        protocol_version: 4,
    }
}

/// Écrit des enregistrements sans passer par leur module.
fn put(session: &mut Session, write: impl FnOnce(&mut keyforge_vault::VaultTx<'_>)) {
    session
        .change(NOW, |change| {
            write(change.tx);
            change.log(EventKind::SettingsChanged, None, None)
        })
        .unwrap();
}

#[test]
fn les_sessions_de_partage_orphelines_sont_retirees() {
    let (mut t, ..) = filled();
    let (kept, lost, me) = (contact(), Contact { fingerprint: "CCCC".into(), ..contact() }, identity());
    let link = |contact: &Contact| ShareSession {
        id: Id::random(),
        contact: contact.id,
        identity: me.id,
        state: "{}".into(),
        last_used_at: NOW,
    };
    let (alive, orphan) = (link(&kept), link(&lost));
    put(&mut t.session, |tx| {
        tx.put(&kept).unwrap();
        tx.put(&me).unwrap();
        tx.put(&alive).unwrap();
    });
    let path = back_up(&mut t, BackupScope::Complete);
    put(&mut t.session, |tx| {
        tx.put(&lost).unwrap();
        tx.put(&orphan).unwrap();
    });
    let events = t.session.journal().len();
    let report = restore(&mut t, &path, Strategy::Replace, later(9));
    assert_eq!(report.sessions_removed, 1);
    let engine = t.session.engine().unwrap();
    assert_eq!(engine.ids::<ShareSession>(), [alive.id]);
    // Le journal et la trace de la sauvegarde ne sont pas du ressort d'une restauration.
    assert_eq!(engine.ids::<Event>().len(), events + 1);
    assert_eq!(t.session.backups().unwrap()[0].verified_at, Some(later(9)));
}

#[test]
fn les_reglages_restaures_sont_controles() {
    let (mut old, ..) = filled();
    let values = serde_json::json!({ "privacy": { "inactivity_lock": 9_999_999 }, "theme": "sombre" });
    let settings = Settings { id: Settings::ID, values: values.as_object().unwrap().clone() };
    put(&mut old.session, |tx| tx.put(&settings).unwrap());
    let path = back_up(&mut old, BackupScope::Complete);
    let mut new = session();
    let report = restore(&mut new, &path, Strategy::Merge, later(9));
    let returned: serde_json::Value = serde_json::from_str(&report.changes.settings.unwrap()).unwrap();
    assert_eq!(returned["theme"], "sombre");
    assert_eq!(returned["privacy"]["inactivity_lock"], 3_600);
    assert_eq!(returned["privacy"]["mask_secrets"], true);
    assert_eq!(serde_json::Value::Object(new.session.settings().unwrap()), returned);
    // Réglages en place : une fusion n'y touche pas, et un remplacement identique non plus.
    assert_eq!(restore(&mut new, &path, Strategy::Merge, later(10)).changes.settings, None);
    assert_eq!(restore(&mut new, &path, Strategy::Replace, later(11)).changes.settings, None);
}

/// L'identifiant d'un élément hostile est celui d'un enregistrement que la sauvegarde ignore.
#[test]
fn un_identifiant_deja_pris_est_change() {
    let mut old = session();
    let mut item = note(old.home(), "Piège", "x");
    item.id = Settings::ID;
    put(&mut old.session, |tx| tx.put(&item).unwrap());
    let path = back_up(&mut old, BackupScope::Complete);
    let mut new = session();
    let path = {
        let copy = new.dir.path().join("x");
        fs::copy(path, &copy).unwrap();
        copy
    };
    restore(&mut new, &path, Strategy::Merge, NOW);
    assert_eq!(titles(&new.session), ["Piège"]);
    assert_eq!(code(new.session.item(Settings::ID)), ErrorCode::NotFound);
    new.session.set_policy(&crate::Level::Maximal.policy(), NOW).unwrap();
}

fn vector(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vectors/legacy").join(name)
}

fn v1_phrase() -> String {
    let secrets = fs::read(vector("secrets.json")).unwrap();
    let secrets: serde_json::Value = serde_json::from_slice(&secrets).unwrap();
    secrets["phrase"].as_str().unwrap().to_owned()
}

#[test]
fn restaurer_une_sauvegarde_de_keyforge_1() {
    let phrase = v1_phrase();
    let mut t = session();
    let kept = t.save(note(t.home(), "Déjà là", "x"));
    for name in ["backup-v4.txt", "backup-v1.txt", "backup-array.txt"] {
        let info = inspect_backup(&vector(name)).unwrap();
        assert_eq!(info.format, BackupFormat::KeyForge1);
        assert_eq!(info.cost.is_none(), name == "backup-v1.txt", "{name}");
        let backup = t.session.open_backup(&vector(name), &phrase, LIMIT, NOW).unwrap();
        assert!(backup.preview().items > 0);
        // La vérifier la lit autant que l'ouvrir, sans rien changer au contenu du coffre.
        let before = titles(&t.session);
        let verified = t.session.verify_backup(&vector(name), &phrase, LIMIT, NOW).unwrap();
        assert!(!verified.known, "aucune trace d'elle ici");
        assert_eq!(
            (verified.preview.items, &verified.preview.items_by_kind),
            (backup.preview().items, &backup.preview().items_by_kind)
        );
        assert_eq!(titles(&t.session), before);
        let last = t.session.journal().last().unwrap();
        assert_eq!((last.kind, last.subject), (EventKind::BackupVerified, None));
        let report = t.session.restore_backup(&backup, Strategy::Replace, later(1)).unwrap();
        assert!(report.verified && report.changes.deleted.is_empty());
    }
    // Abîmée, ou sous une autre phrase, elle ne passe pas pour bonne.
    let generation = t.session.generation();
    let wrong = t.session.verify_backup(&vector("backup-v4.txt"), "pas la bonne", LIMIT, NOW);
    assert_eq!(code(wrong), ErrorCode::WrongPassphrase);
    let text = fs::read_to_string(vector("backup-v4.txt")).unwrap();
    let cut = outside(&t, "coupée.txt", &text.as_bytes()[..text.len() * 3 / 4]);
    assert!(t.session.verify_backup(&cut, &phrase, LIMIT, NOW).is_err());
    let low = KeyCost { memory_kib: 1, passes: 1 };
    assert_eq!(
        code(t.session.verify_backup(&vector("backup-v4.txt"), &phrase, low, NOW)),
        ErrorCode::Refused
    );
    assert_eq!(t.session.generation(), generation);
    t.session.item(kept).unwrap();
    let wrong = t.session.open_backup(&vector("backup-v4.txt"), "pas la bonne", LIMIT, NOW);
    assert_eq!(code(wrong), ErrorCode::WrongPassphrase);
}

/// Une clé hostile demande 1 Gio : refusée avant tout calcul, sauf si l'appelant l'accepte.
#[test]
fn le_cout_de_la_phrase_est_borne() {
    let (mut t, ..) = filled();
    let mut key = vec![2u8];
    key.extend(1_048_576u32.to_be_bytes());
    key.extend([16, 1]);
    key.resize(83, 7);
    let text = format!("[[BROCOLIS-CLE:v2:{}]]\n[[BROCOLIS:v4:AAAA]]", data(&key));
    let path = outside(&t, "vieille.txt", text.as_bytes());
    let cost = KeyCost { memory_kib: 1_048_576, passes: 16 };
    assert_eq!(inspect_backup(&path).unwrap().cost, Some(cost));
    let error = t.session.open_backup(&path, PHRASE, LIMIT, NOW).unwrap_err();
    assert_eq!(error.code, ErrorCode::Refused);
    assert!(error.message.contains("1024 Mio de mémoire en 16 passes"), "{}", error.message);

    let path = back_up(&mut t, BackupScope::Complete);
    let low = KeyCost { memory_kib: 19_455, passes: 2 };
    assert_eq!(code(t.session.open_backup(&path, PHRASE, low, NOW)), ErrorCode::Refused);
    assert_eq!(code(t.session.verify_backup(&path, PHRASE, low, NOW)), ErrorCode::Refused);
    let exact = KeyCost { memory_kib: 19_456, passes: 2 };
    t.session.open_backup(&path, PHRASE, exact, NOW).unwrap();

    // La même clé, écrite autrement dans l'en-tête, coûte autant.
    let bytes = fs::read(&path).unwrap();
    let len = u32::from_be_bytes(bytes[18..22].try_into().unwrap()) as usize;
    let header = String::from_utf8(bytes[22..22 + len].to_vec()).unwrap().replace("[[", "\\u005b[");
    let disguised = [&bytes[..18], &(header.len() as u32).to_be_bytes(), header.as_bytes()].concat();
    fs::write(&path, [&disguised, &bytes[22 + len..]].concat()).unwrap();
    assert_eq!(code(t.session.open_backup(&path, PHRASE, low, NOW)), ErrorCode::Refused);
}

/// Base64, sans dépendance de plus.
fn data(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let bits =
            chunk.iter().fold(0u32, |bits, byte| bits << 8 | u32::from(*byte)) << (8 * (3 - chunk.len()));
        for index in 0..4 {
            let digit = ALPHABET[(bits >> (18 - 6 * index)) as usize & 63] as char;
            out.push(if index <= chunk.len() { digit } else { '=' });
        }
    }
    out
}

#[test]
fn les_traces_sont_bornees() {
    let mut t = session();
    put(&mut t.session, |tx| {
        for i in 0..150 {
            let trace = BackupRecord {
                id: Id::random(),
                created_at: Millis(i),
                mode: BackupMode::Complete,
                items: 0,
                size: 1,
                sha256: "aa".into(),
                verified_at: None,
            };
            tx.put(&trace).unwrap();
        }
    });
    back_up(&mut t, BackupScope::Complete);
    let traces = t.session.backups().unwrap();
    assert_eq!((traces.len(), traces[0].created_at, traces[99].created_at), (100, NOW, Millis(51)));
}

/// Une base sur un disque qui tombe en panne, et ses fichiers dans un vrai dossier.
struct Fragile {
    dir: tempfile::TempDir,
    disk: FaultyDisk,
    keys: SessionKeys,
}

impl Fragile {
    fn open(&self, expected: Option<u64>) -> Result<Session> {
        let disk = Source::Disk(FaultyDisk::new(self.disk.current()));
        Session::open_source(self.dir.path(), disk, &self.keys, expected, NOW)
    }
}

/// Coupures à chaque écriture de la base pendant une restauration. L'app, tuée, est relancée :
/// le coffre d'avant ou celui de la sauvegarde, entier, et chaque document lisible.
#[test]
fn restauration_coupee_a_chaque_ecriture() {
    let (mut source, ..) = filled();
    let path = back_up(&mut source, BackupScope::Archive);
    let restored = titles(&source.session);
    let (mut kept, mut late, mut needs_reopen) = (0, 0, 0);
    for step in 0.. {
        assert!(step < 3_000);
        let dir = tempfile::tempdir().unwrap();
        let keys = SessionKeys::generate();
        let masters = MasterKeys { vault: keys.vault.clone(), identity: keys.identity.clone() };
        let disk = FaultyDisk::new(Vec::new());
        VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW)
            .unwrap()
            .close()
            .unwrap();
        let fragile = Fragile { dir, disk: disk.clone(), keys };
        let source = Source::Disk(disk.clone());
        let mut session = Session::open_source(fragile.dir.path(), source, &fragile.keys, None, NOW).unwrap();
        let home = session.vaults().unwrap()[0].id;
        let original = fragile.dir.path().join("ancien.txt");
        fs::write(&original, b"ancien").unwrap();
        let new = crate::NewDocument {
            vault: home,
            title: String::new(),
            file_name: String::new(),
            mime: String::new(),
        };
        session.add_document(&original, &new, NOW).unwrap();
        let backup = open(&session, &path);

        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        let lasting = step % 3 == 0;
        if !lasting {
            disk.heal_on_failure();
        }
        let done = session.restore_backup(&backup, Strategy::Replace, later(9));
        let faulty = disk.heal() > step;
        match &done {
            // La session dit vrai sans être rouverte.
            Ok(report) => {
                assert!(report.verified || faulty);
                if session.engine().is_ok() {
                    assert_eq!(titles(&session), restored);
                }
                late += usize::from(faulty);
            }
            Err(_) if session.engine().is_ok() => {
                assert_eq!(titles(&session), ["ancien.txt"]);
                assert!(session.damaged_documents().unwrap().is_empty());
                kept += 1;
            }
            Err(_) => needs_reopen += 1,
        }
        let expected = session.generation();
        drop((session, backup));
        let session = fragile.open(Some(expected)).unwrap();
        let after = titles(&session);
        assert!(after == restored || (done.is_err() && after == ["ancien.txt"]), "{after:?}");
        assert!(session.damaged_documents().unwrap().is_empty());
        let blobs = fs::read_dir(fragile.dir.path().join("blobs")).unwrap().count();
        assert_eq!(blobs, 1, "un orphelin est resté");
        if !faulty {
            break;
        }
    }
    assert!(kept > 4 && late > 0 && needs_reopen > 0, "{kept} {late} {needs_reopen}");
}

/// L'app est tuée entre les fichiers et la base : l'ouverture suivante balaie, et la
/// restauration se refait.
#[test]
fn restauration_coupee_apres_les_fichiers() {
    let (mut source, _, document) = filled();
    let path = back_up(&mut source, BackupScope::Complete);
    let t = session();
    let backup = open(&t.session, &path);
    let existing = keyforge_recovery::Existing::default();
    let staged = keyforge_recovery::read_backup(fs::File::open(&path).unwrap(), PHRASE, t.session.staging());
    let staged = staged.unwrap();
    let plan = staged.plan_restore(&existing, Strategy::Merge, NOW);
    plan.install_files(&staged, t.session.blobs(), &Tracker::new()).unwrap();
    // Tuée : ni balayage, ni effacement des copies de travail.
    core::mem::forget((staged, backup));
    let mut t = t.reopen(later(1));
    assert_eq!(fs::read_dir(t.dir.path().join("blobs")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(t.session.staging()).unwrap().count(), 0);
    restore(&mut t, &path, Strategy::Merge, later(2));
    assert_eq!(read(&mut t.session, document), b"contenu du contrat");
}

/// La sauvegarde est écrite ailleurs : une base qui ne peut plus rien noter ne la perd pas.
#[test]
fn sauvegarde_faite_sans_pouvoir_la_noter() {
    let dir = tempfile::tempdir().unwrap();
    let keys = SessionKeys::generate();
    let masters = MasterKeys { vault: keys.vault.clone(), identity: keys.identity.clone() };
    let disk = FaultyDisk::new(Vec::new());
    VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW).unwrap().close().unwrap();
    let mut session = Session::open_source(dir.path(), Source::Disk(disk.clone()), &keys, None, NOW).unwrap();
    disk.fail_after(0, Fault::DiskFull);
    let path = dir.path().join("x.keyforge");
    let report = session.create_backup(&path, PHRASE, &request(BackupScope::Complete), NOW).unwrap();
    assert!(!report.recorded);
    let t = crate::testing::session();
    assert_eq!(open(&t.session, &path).preview().sha256, report.record.sha256);
}

/// Un fichier de sauvegarde ou un export ouverts ne montrent rien dans les journaux.
#[test]
fn debug_sans_secret() {
    let (mut t, ..) = filled();
    let path = back_up(&mut t, BackupScope::Complete);
    let shown = format!("{:?}", open(&t.session, &path));
    assert!(!shown.contains("Banque") && !shown.contains("deux"), "{shown}");
}

/// Deux téléphones partis du même coffre changent chacun un mot de passe : réunir garde le plus
/// récent, et l'autre dans l'historique, dans les deux sens.
#[test]
fn fusionner_ne_perd_aucune_version() {
    let (mut old, bank, document) = filled();
    let path = back_up(&mut old, BackupScope::Complete);
    let mut new = session();
    restore(&mut new, &path, Strategy::Replace, later(2));
    // La date d'une version n'y change rien : la même, ou une autre.
    for (theirs, mine) in [(10, 20), (30, 30)] {
        let text = format!("ancien {theirs}");
        let item = with_password(old.session.item(bank).unwrap(), &text);
        old.save_at(item, later(theirs));
        let path = back_up(&mut old, BackupScope::Complete);
        let item = with_password(new.session.item(bank).unwrap(), &format!("neuf {mine}"));
        new.save_at(item, later(mine));
        restore(&mut new, &path, Strategy::Merge, later(40));
        assert_eq!(password(&new.session.item(bank).unwrap()), format!("neuf {mine}"));
        let versions = |t: &TestSession| -> Vec<String> {
            let past = t.session.revisions(bank).unwrap();
            past.iter().map(|r| password(&t.session.revision(r.id).unwrap()).to_owned()).collect()
        };
        assert!(versions(&new).contains(&text), "{:?}", versions(&new));
        // La refaire n'ajoute rien.
        let again = restore(&mut new, &path, Strategy::Merge, later(41)).changes.summary;
        assert_eq!((again.created, again.replaced), (0, 0));
    }
    assert_eq!(read(&mut new.session, document), b"contenu du contrat");
}

/// Ce que cette base a repris de KeyForge 1 ne regarde qu'elle : ni une sauvegarde, ni une
/// restauration n'y touche, et rien n'en sort.
#[test]
fn la_memoire_de_la_reprise_ne_voyage_pas() {
    let device = SecretBytes::new(fs::read(vector("device.json")).unwrap());
    let sources = crate::V1Sources { identity: Some(device), ..crate::V1Sources::default() };
    let (mut t, ..) = filled();
    let path = back_up(&mut t, BackupScope::Complete);
    let id = t.session.migrate_v1(&sources, later(1)).unwrap().identity.unwrap();
    t.session.delete_identity(id, later(2)).unwrap();
    // Dans la sauvegarde, d'autres réglages.
    let mut old = session();
    old.session.set_policy(&crate::Level::Maximal.policy(), NOW).unwrap();
    old.session.migrate_v1(&sources, NOW).unwrap();
    let other = back_up(
        &mut old,
        BackupScope::Selective(Box::new(Selection { settings: true, ..Selection::default() })),
    );

    // Elle ne compte pas parmi les réglages en place : une fusion reprend ceux de la sauvegarde.
    let report = restore(&mut t, &other, Strategy::Merge, later(3));
    assert_eq!(t.session.policy().unwrap(), crate::Level::Maximal.policy());
    assert!(!report.changes.settings.unwrap().contains("v1_seen"));
    for path in [&other, &path] {
        restore(&mut t, path, Strategy::Replace, later(4));
        let report = t.session.migrate_v1(&sources, later(5)).unwrap();
        assert_eq!(report.identity, None, "effacée, elle ne revient pas");
    }
}

/// Vingt-huit longues notes, vingt versions passées de chacune : l'historique ne tient pas dans une
/// sauvegarde. Le refus dit laquelle choisir, et celle-là se fait.
#[test]
#[ignore = "une minute et demie : à lancer après un changement du budget de lecture"]
fn un_historique_trop_gros_se_dit() {
    let mut t = session();
    let home = t.home();
    let mut notes: Vec<Item> = (0..28).map(|rank| note(home, &format!("Note {rank}"), "")).collect();
    for version in 0..=20u8 {
        for item in &mut notes {
            item.notes = String::from_utf8(vec![b'a' + version; 1024 * 1024]).unwrap().into();
            t.save_at(item.clone(), later(version.into()));
        }
    }
    let out = tempfile::tempdir().unwrap();
    let path = out.path().join("copie.keyforge");
    let refused = t.session.create_backup(&path, PHRASE, &request(BackupScope::Archive), NOW).unwrap_err();
    assert_eq!(refused.code, ErrorCode::TooLarge);
    assert!(refused.message.contains("sauvegarde complète"), "{}", refused.message);
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    let report = t.session.create_backup(&path, PHRASE, &request(BackupScope::Complete), NOW).unwrap();
    assert_eq!(report.record.items, 28);
}
