use super::*;
use crate::format::{SECTIONS, SectionDigest, VERSION};
use crate::read::{open_header, read_body};
use crate::{
    Manifest, RecoveryError, SCHEMA, Selection, is_backup, sweep_staging, verify_backup, write_backup_to_path,
};
use keyforge_crypto::stream::{open_all, seal_all};
use keyforge_crypto::{Context, SymmetricKey, hex, sha256};
use keyforge_domain::{CustomField, ItemKind, Limits, RecordKind};
use keyforge_files::FilesError;
use proptest::prelude::*;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

fn restore_dirs(dir: &Path) -> usize {
    let is_staging = |e: &fs::DirEntry| e.file_name().to_string_lossy().starts_with("restore-");
    fs::read_dir(dir).unwrap().filter(|e| is_staging(e.as_ref().unwrap())).count()
}

#[test]
fn aller_retour_complet() {
    // Un fichier joint de plusieurs blocs, un vide.
    let mut world = world(200_000);
    let empty = attach(&world.files, world.backup.vaults[0].id, b"");
    world.backup.files.push(empty);
    let (raw, record) = world.write(BackupMode::Archive);
    assert!(is_backup(&raw));
    assert_eq!(record.size, raw.len() as u64);
    assert_eq!(record.sha256, hex(&sha256(&raw)));
    assert_eq!((record.items, record.created_at, record.verified_at), (5, NOW, None));

    let read = read_backup(raw.as_slice(), PHRASE, world.dir.path()).unwrap();
    assert_eq!(without_file_keys(read.contents()), without_file_keys(&world.backup));
    let staged = read.staged_files().unwrap();
    for (new, old) in read.contents().files.iter().zip(&world.backup.files) {
        assert_ne!(new.key, old.key);
        assert_eq!(staged.read(new).unwrap(), world.files.read(old).unwrap());
    }
    assert_eq!(read.preview(), &verify_backup(raw.as_slice(), PHRASE).unwrap());

    assert_eq!(restore_dirs(world.dir.path()), 1);
    drop(read);
    assert_eq!(restore_dirs(world.dir.path()), 0);
}

/// Les bornes d'un enregistrement piégé laissent passer le plus chargé que les règles permettent.
#[test]
fn les_plus_gros_enregistrements_permis_passent() {
    let mut world = world(10);
    let key = PublicKey { algorithm: PublicKeyAlgorithm::X509, bytes: vec![255; Limits::SECRET] };
    world.backup.identities[0].public_keys = vec![key; 16];
    let item = &mut world.backup.items[0];
    item.tags = vec!["é".repeat(Limits::NAME / 2); Limits::LIST];
    let field = CustomField { label: "a".into(), value: "\"\\".repeat(8192).into(), hidden: true };
    item.fields = vec![field; Limits::LIST];
    world.backup.validate().unwrap();
    let read = world.reread(BackupMode::Archive);
    assert_eq!(without_file_keys(read.contents()), without_file_keys(&world.backup));
}

#[test]
fn apercu() {
    let world = world(1000);
    let read = world.reread(BackupMode::Archive);
    let preview = read.preview();
    assert_eq!(
        (preview.id, preview.mode, preview.created_at),
        (read.manifest().id, BackupMode::Archive, NOW)
    );
    let vaults: Vec<_> = preview.vaults.iter().map(|v| (v.name.as_str(), v.items)).collect();
    assert_eq!(vaults, [("Personnel", 2), ("Travail", 3)]);
    assert_eq!((preview.items, preview.trashed, preview.revisions), (5, 1, 1));
    assert_eq!(preview.items_by_kind[&ItemKind::Document], 1);
    assert_eq!(preview.items_by_kind.len(), 5);
    assert_eq!((preview.identities, preview.keys, preview.contacts, preview.projects), (1, 1, 1, 1));
    assert_eq!((preview.files, preview.files_size, preview.has_settings), (1, 1000, true));
    assert!(preview.dangling.is_empty());
    let shown = format!("{preview:?} {read:?}");
    for secret in ["hunter2", "ancien-secret", "sk_test_1", "Banque", "alice"] {
        assert!(!shown.contains(secret), "{secret}");
    }
}

#[test]
fn rien_de_lisible_sans_la_phrase() {
    let (raw, record) = world(100).write(BackupMode::Archive);
    for clear in ["Personnel", "Banque", "alice", "hunter2", "vaults", "passeport", &record.id.to_string()] {
        assert!(!raw.windows(clear.len()).any(|w| w == clear.as_bytes()), "{clear}");
    }
}

#[test]
fn l_historique_n_est_que_dans_l_archive() {
    let world = world(10);
    let read = world.reread(BackupMode::Complete);
    assert!(read.contents().revisions.is_empty());
    assert_eq!(read.contents().items, world.backup.items);
}

#[test]
fn sauvegarde_vide() {
    let dir = tempfile::tempdir().unwrap();
    let files = BlobStore::new(dir.path().join("blobs")).unwrap();
    let mut raw = Vec::new();
    write_backup(&Backup::default(), &files, PHRASE, options(BackupMode::Complete), &mut raw).unwrap();
    let read = read_backup(raw.as_slice(), PHRASE, dir.path()).unwrap();
    assert_eq!(read.contents(), &Backup::default());
    assert!(read.staged_files().is_none());
    assert_eq!(restore_dirs(dir.path()), 0);
}

#[test]
fn selection_autonome() {
    let world = world(10);
    let reference = &world.backup.items[3];
    let document = &world.backup.items[4];
    let selection = Selection { items: [reference.id, document.id].into(), ..Selection::default() };
    let chosen = world.backup.select(&selection);
    assert_eq!(chosen.items, [reference.clone(), document.clone()]);
    assert_eq!((chosen.vaults.len(), chosen.files.len()), (2, 1));
    assert_eq!((chosen.identities.len(), chosen.keys.len()), (1, 1));
    assert!(chosen.contacts.is_empty() && chosen.projects.is_empty() && chosen.settings.is_empty());
    assert!(chosen.dangling().is_empty());

    let work = world.backup.vaults[1].id;
    let selection = Selection { vaults: [work].into(), settings: true, ..Selection::default() };
    let chosen = world.backup.select(&selection);
    assert_eq!((chosen.vaults.len(), chosen.items.len(), chosen.projects.len()), (1, 3, 1));
    assert!(chosen.files.is_empty() && !chosen.settings.is_empty() && chosen.dangling().is_empty());
    assert_eq!(world.backup.select(&Selection::default()), Backup::default());
}

/// Un projet vient avec ses secrets, où qu'ils soient rangés ; un secret choisi seul n'amène pas les autres.
#[test]
fn un_projet_vient_avec_ses_secrets() {
    let mut world = world(10);
    let (home, api) = (world.backup.vaults[0].id, world.backup.items[2].clone());
    let copy = |change: &dyn Fn(&mut Item)| {
        let mut item = Item { id: Id::random(), ..api.clone() };
        change(&mut item);
        item
    };
    let elsewhere = copy(&|item| item.vault = home);
    let archived = copy(&|item| item.archived = true);
    let trashed = copy(&|item| item.trashed_at = Some(NOW));
    let detached = copy(&|item| match &mut item.payload {
        Payload::ApiSecret(secret) => secret.project = None,
        _ => panic!("pas une clé d'API"),
    });
    let old = Revision { id: Id::random(), item: api.clone(), replaced_at: NOW };
    world.backup.revisions.push(old.clone());
    world.backup.items.extend([elsewhere.clone(), archived.clone(), trashed.clone(), detached]);

    let project = world.backup.projects[0].id;
    let chosen = world.backup.select(&Selection { projects: [project].into(), ..Selection::default() });
    assert_eq!(chosen.items, [api.clone(), elsewhere, archived, trashed]);
    assert_eq!((chosen.projects.len(), chosen.vaults.len()), (1, 2), "et leurs coffres");
    assert_eq!(chosen.revisions, [old]);
    assert!(chosen.files.is_empty() && chosen.identities.is_empty() && chosen.contacts.is_empty());
    assert!(chosen.dangling().is_empty());
    chosen.validate().unwrap();

    let chosen = world.backup.select(&Selection { items: [api.id].into(), ..Selection::default() });
    assert_eq!((chosen.items, chosen.projects.len()), (vec![api], 1));
}

#[test]
fn ecriture_refusee() {
    let mut world = world(100);
    let mode = BackupMode::Archive;
    let write = |world: &World, phrase: &str| {
        write_backup(&world.backup, &world.files, phrase, options(mode), &mut Vec::new())
    };
    assert_eq!(write(&world, "court"), Err(RecoveryError::WeakPassphrase));

    // Un fichier endommagé fait échouer la sauvegarde, et ne remplace pas l'ancienne.
    let file = world.backup.files[0].clone();
    let blob = world.files.dir().join(format!("{}.kfb", file.id));
    let good = fs::read(&blob).unwrap();
    let mut bad = good.clone();
    bad[60] ^= 1;
    fs::write(&blob, &bad).unwrap();
    let damaged = Err(RecoveryError::File { id: file.id, reason: FilesError::Damaged });
    assert_eq!(write(&world, PHRASE), damaged);
    let path = world.dir.path().join("coffre.keyforge");
    fs::write(&path, b"ancienne").unwrap();
    assert_eq!(write_backup_to_path(&world.backup, &world.files, PHRASE, options(mode), &path), damaged);
    assert_eq!(fs::read(&path).unwrap(), b"ancienne");
    fs::write(&blob, &good).unwrap();
    let record = write_backup_to_path(&world.backup, &world.files, PHRASE, options(mode), &path).unwrap();
    let preview = verify_backup(fs::File::open(&path).unwrap(), PHRASE).unwrap();
    assert_eq!((preview.id, preview.size, preview.sha256), (record.id, record.size, record.sha256));
    assert_eq!(fs::read_dir(world.dir.path()).unwrap().count(), 2);

    fs::remove_file(&blob).unwrap();
    assert_eq!(write(&world, PHRASE), Err(RecoveryError::File { id: file.id, reason: FilesError::Missing }));

    let twin = world.backup.vaults[0].id;
    world.backup.projects[0].id = twin;
    assert_eq!(write(&world, PHRASE), Err(RecoveryError::DuplicateId(twin)));
    world.backup.vaults[1].name.clear();
    assert!(matches!(write(&world, PHRASE), Err(RecoveryError::InvalidRecord { section: "vaults", .. })));
}

#[test]
fn ecrivain_ou_lecteur_en_echec() {
    struct Limited(usize);
    impl Write for Limited {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0 = self.0.checked_sub(data.len()).ok_or(io::ErrorKind::StorageFull)?;
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let world = world(200_000);
    for room in [0, 100, 300, 70_000, 150_000] {
        let result = write_backup(
            &world.backup,
            &world.files,
            PHRASE,
            options(BackupMode::Archive),
            &mut Limited(room),
        );
        assert_eq!(result, Err(RecoveryError::NoSpace), "{room}");
    }

    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::TimedOut.into())
        }
    }
    let (raw, _) = world.write(BackupMode::Archive);
    for good in [0, 20, 300, 100_000] {
        let result = read_backup(raw[..good].chain(Broken), PHRASE, world.dir.path());
        assert_eq!(result.err(), Some(RecoveryError::Io(io::ErrorKind::TimedOut)));
    }
    assert_eq!(restore_dirs(world.dir.path()), 0);
}

#[test]
fn phrase_fausse() {
    let world = world(10);
    let (raw, _) = world.write(BackupMode::Complete);
    let wrong = verify_backup(raw.as_slice(), "une autre phrase");
    assert_eq!(wrong, Err(RecoveryError::WrongPassphrase));
    assert_eq!(verify_backup(raw.as_slice(), ""), Err(RecoveryError::WrongPassphrase));
}

/// La taille de tout ce qui précède le flux.
fn header_len(raw: &[u8]) -> usize {
    22 + u32::from_be_bytes(raw[18..22].try_into().unwrap()) as usize
}

#[test]
fn chaque_octet_de_l_en_tete_compte() {
    let (raw, _) = world(10).write(BackupMode::Complete);
    let end = header_len(&raw);
    for i in 0..end {
        let mut bad = raw.clone();
        bad[i] ^= 1;
        assert!(verify_backup(bad.as_slice(), PHRASE).is_err(), "octet {i}");
    }
    for len in 0..end {
        let error = verify_backup(&raw[..len], PHRASE).unwrap_err();
        let expected = if len < 16 { RecoveryError::NotABackup } else { RecoveryError::Damaged };
        assert_eq!(error, expected, "tronqué à {len}");
    }
}

#[test]
fn en_tetes_hostiles() {
    let (raw, _) = world(10).write(BackupMode::Complete);
    let end = header_len(&raw);
    let with = |version: u16, len: u32, json: &[u8]| {
        let bytes = [&raw[..16], &version.to_be_bytes(), &len.to_be_bytes(), json, &raw[end..]].concat();
        verify_backup(bytes.as_slice(), PHRASE).unwrap_err()
    };
    let json = &raw[22..end];
    let len = json.len() as u32;
    assert_eq!(with(VERSION + 1, len, json), RecoveryError::NewerVersion);
    assert_eq!(with(u16::MAX, len, json), RecoveryError::NewerVersion);
    assert_eq!(with(0, len, json), RecoveryError::Malformed("version"));
    assert_eq!(with(VERSION, 64 * 1024 + 1, json), RecoveryError::TooLarge("en-tête"));
    assert_eq!(with(VERSION, u32::MAX, json), RecoveryError::TooLarge("en-tête"));
    // Une espace en plus dans le JSON : même clé, mais l'en-tête n'est plus celui authentifié.
    let spaced = [json, b" "].concat();
    assert_eq!(with(VERSION, len + 1, &spaced), RecoveryError::Damaged);

    let text = String::from_utf8(json.to_vec()).unwrap();
    let token = text.trim_start_matches("{\"key\":\"").trim_end_matches("\"}");
    for bad in [
        String::new(),
        "{}".into(),
        "[]".into(),
        "{\"key\":\"\"}".into(),
        "{\"key\":\"[[BROCOLIS-CLE:v2:]]\"}".into(),
        "{\"key\":\"[[BROCOLIS-CLE:v1:AAAA]]\"}".into(),
        format!("{{\"key\":\"x{token}\"}}"),
        format!("{{\"key\":\"{token}{token}\"}}"),
        format!("{{\"key\":\"{token}\",\"autre\":1}}"),
    ] {
        let error = with(VERSION, bad.len() as u32, bad.as_bytes());
        assert!(matches!(error, RecoveryError::Malformed(_)), "{bad} : {error}");
    }

    // 1 Gio de mémoire demandé : accepté par Brocolis, refusé ici avant tout calcul. Les
    // paramètres suivent la version (1 octet) dans le jeton en base64.
    let payload = &token["[[BROCOLIS-CLE:v2:".len()..];
    let greedy = format!("{{\"key\":\"[[BROCOLIS-CLE:v2:AgAQAAAC{}\"}}", &payload[8..]);
    assert_eq!(with(VERSION, greedy.len() as u32, greedy.as_bytes()), RecoveryError::Parameters);
}

/// Le flux seul, relu avec sa clé : évite Argon2id à chaque essai.
struct Stream {
    key: SymmetricKey,
    digest: [u8; 32],
    sealed: Vec<u8>,
}

impl Stream {
    fn of(raw: &[u8]) -> Self {
        let (key, digest, _) = open_header(raw, PHRASE).unwrap();
        Stream { key, digest, sealed: raw[header_len(raw)..].to_vec() }
    }

    fn context(&self) -> Context {
        Context::new("backup").with(&self.digest)
    }

    fn clear(&self) -> Vec<u8> {
        open_all(&self.key, &self.context(), &self.sealed).unwrap().to_vec()
    }

    fn read(&self, sealed: &[u8]) -> crate::Result<Backup> {
        let reader = crate::buffer::Metered::new(sealed);
        read_body(reader, &self.key, &self.digest, None).map(|(_, backup, _)| backup)
    }

    /// Relit un clair modifié mais correctement chiffré : ce que ferait quelqu'un qui connaît
    /// la phrase, ou une version fautive.
    fn read_clear(&self, clear: &[u8]) -> crate::Result<Backup> {
        self.read(&seal_all(&self.key, &self.context(), clear).unwrap())
    }
}

/// Un coffre, deux entrées, une version passée, un fichier : assez peu pour essayer chaque
/// octet.
fn small() -> World {
    let mut world = world(10);
    let vaults = [world.backup.vaults[0].id].into();
    world.backup = world.backup.select(&Selection { vaults, ..Selection::default() });
    world
}

#[test]
fn chaque_troncature_du_flux_est_refusee() {
    let stream = Stream::of(&small().write(BackupMode::Archive).0);
    assert!(stream.read(&stream.sealed).is_ok());
    for len in 0..stream.sealed.len() {
        assert_eq!(stream.read(&stream.sealed[..len]), Err(RecoveryError::Damaged), "tronqué à {len}");
    }
    let longer = [stream.sealed.as_slice(), b"x"].concat();
    assert_eq!(stream.read(&longer), Err(RecoveryError::Damaged));
}

#[test]
fn alterations_du_flux() {
    // Plusieurs blocs : le défaut peut être loin derrière des sections déjà lues.
    let world = world(200_000);
    let (raw, _) = world.write(BackupMode::Archive);
    let stream = Stream::of(&raw);
    for i in (0..stream.sealed.len()).step_by(997).chain([stream.sealed.len() - 1]) {
        let mut bad = stream.sealed.clone();
        bad[i] ^= 0x10;
        assert!(stream.read(&bad).is_err(), "octet {i}");
    }
    // Avec rangement des fichiers : rien ne reste.
    let mut bad = raw.clone();
    *bad.last_mut().unwrap() ^= 1;
    let result = read_backup(bad.as_slice(), PHRASE, world.dir.path());
    assert_eq!(result.err(), Some(RecoveryError::Damaged));
    assert_eq!(restore_dirs(world.dir.path()), 0);
}

type Sections = Vec<(String, Vec<u8>)>;

fn split(mut clear: &[u8]) -> Sections {
    let mut out = Vec::new();
    while !clear.is_empty() {
        let name_len = clear[0] as usize;
        let name = String::from_utf8(clear[1..=name_len].to_vec()).unwrap();
        let at = 1 + name_len;
        let len = u64::from_be_bytes(clear[at..at + 8].try_into().unwrap()) as usize;
        out.push((name, clear[at + 8..at + 8 + len].to_vec()));
        clear = &clear[at + 8 + len..];
    }
    out
}

fn join(sections: &Sections) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, bytes) in sections {
        out.push(name.len() as u8);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// Change une section, et le manifeste en conséquence.
fn edit(sections: &Sections, name: &str, change: impl Fn(&mut serde_json::Value)) -> Sections {
    let mut out = sections.clone();
    let section = out.iter_mut().find(|(n, _)| n == name).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&section.1).unwrap();
    change(&mut value);
    section.1 = serde_json::to_vec(&value).unwrap();
    if name != "manifest" {
        let count = value.as_array().map_or_else(|| value.as_object().unwrap().len(), Vec::len);
        let digest = SectionDigest {
            name: name.into(),
            count: count as u64,
            sha256: hex(&sha256(&out.iter().find(|(n, _)| n == name).unwrap().1)),
        };
        let mut manifest: Manifest = serde_json::from_slice(&out[0].1).unwrap();
        *manifest.sections.iter_mut().find(|s| s.name == name).unwrap() = digest;
        out[0].1 = serde_json::to_vec(&manifest).unwrap();
    }
    out
}

#[test]
fn sections_mal_formees() {
    let world = small();
    let stream = Stream::of(&world.write(BackupMode::Archive).0);
    let clear = stream.clear();
    let good = split(&clear);
    assert_eq!(join(&good), clear);
    let names: Vec<&str> = good.iter().map(|(name, _)| name.as_str()).collect();
    let file = format!("file/{}", world.backup.files[0].id);
    assert_eq!(names, [&["manifest"], SECTIONS.as_slice(), &[file.as_str(), "end"]].concat());

    // Chaque troncature, correctement chiffrée.
    for len in 0..clear.len() {
        assert!(stream.read_clear(&clear[..len]).is_err(), "tronqué à {len}");
    }
    assert_eq!(
        stream.read_clear(&[clear.as_slice(), b"x"].concat()),
        Err(RecoveryError::Malformed("données après la fin"))
    );
    for i in 0..good.len() {
        let mut missing = good.clone();
        missing.remove(i);
        assert!(stream.read_clear(&join(&missing)).is_err(), "sans {}", names[i]);
        let mut double = good.clone();
        double.insert(i, good[i].clone());
        assert!(stream.read_clear(&join(&double)).is_err(), "deux fois {}", names[i]);
        if i > 0 {
            let mut swapped = good.clone();
            swapped.swap(i - 1, i);
            assert!(stream.read_clear(&join(&swapped)).is_err(), "échange avant {}", names[i]);
        }
        if i > 0 && !good[i].1.is_empty() {
            let mut altered = good.clone();
            altered[i].1[0] ^= 1;
            assert!(stream.read_clear(&join(&altered)).is_err(), "contenu de {}", names[i]);
        }
    }
    // Des longueurs absurdes ne réservent rien.
    for len in [u64::MAX, u64::MAX / 2, 1 << 40] {
        let mut huge = clear.clone();
        huge[9..17].copy_from_slice(&len.to_be_bytes());
        assert_eq!(stream.read_clear(&huge), Err(RecoveryError::TooLarge("section")));
    }
}

#[test]
fn contenus_refuses_malgre_une_empreinte_juste() {
    let world = world(300);
    let stream = Stream::of(&world.write(BackupMode::Archive).0);
    let good = split(&stream.clear());
    let read = |sections: Sections| stream.read_clear(&join(&sections));
    assert!(read(edit(&good, "items", |_| {})).is_ok());

    let future = |v: &mut serde_json::Value| v["schema"] = (SCHEMA + 1).into();
    assert_eq!(read(edit(&good, "manifest", future)), Err(RecoveryError::NewerVersion));
    let zero = |v: &mut serde_json::Value| v["schema"] = 0.into();
    assert_eq!(read(edit(&good, "manifest", zero)), Err(RecoveryError::Malformed("schéma")));
    let miscounted = |v: &mut serde_json::Value| v["sections"][1]["count"] = 4.into();
    assert_eq!(
        read(edit(&good, "manifest", miscounted)),
        Err(RecoveryError::Malformed("nombre d'enregistrements"))
    );
    let complete = |v: &mut serde_json::Value| v["mode"] = "complete".into();
    assert_eq!(
        read(edit(&good, "manifest", complete)),
        Err(RecoveryError::Malformed("historique inattendu"))
    );
    let no_file = |v: &mut serde_json::Value| drop(v["sections"].as_array_mut().unwrap().pop());
    assert_eq!(
        read(edit(&good, "manifest", no_file)),
        Err(RecoveryError::Malformed("fichiers du manifeste"))
    );

    let untitled = |v: &mut serde_json::Value| v[0]["title"] = "".into();
    let error = read(edit(&good, "items", untitled)).unwrap_err();
    assert!(matches!(error, RecoveryError::InvalidRecord { section: "items", .. }));
    let alien = |v: &mut serde_json::Value| v[0]["payload"]["type"] = "télépathie".into();
    assert_eq!(read(edit(&good, "items", alien)), Err(RecoveryError::Malformed("enregistrement")));
    let twice = |v: &mut serde_json::Value| {
        let first = v[0].clone();
        v.as_array_mut().unwrap().push(first);
    };
    assert!(matches!(read(edit(&good, "vaults", twice)), Err(RecoveryError::DuplicateId(_))));
    // Le même identifiant pour deux types.
    let id = world.backup.items[0].id.to_string();
    let borrowed = |v: &mut serde_json::Value| v[0]["id"] = id.as_str().into();
    assert!(matches!(read(edit(&good, "projects", borrowed)), Err(RecoveryError::DuplicateId(_))));

    let resized = |v: &mut serde_json::Value| v[0]["size"] = u64::MAX.into();
    assert_eq!(read(edit(&good, "files", resized)), Err(RecoveryError::Malformed("taille de fichier")));
    let path = |v: &mut serde_json::Value| v[0]["file_name"] = "../../Library/x.pdf".into();
    assert_eq!(read(edit(&good, "files", path)).unwrap().files[0].file_name, "x.pdf");
}

#[test]
fn reference_pendante_signalee() {
    let mut world = world(10);
    world.backup.files.clear();
    let file = world.reread(BackupMode::Complete);
    let dangling = &file.preview().dangling;
    assert_eq!(dangling.len(), 1);
    assert_eq!((dangling[0].from_kind, dangling[0].to_kind), (RecordKind::Item, RecordKind::File));
}

#[test]
fn ancienne_sauvegarde() {
    let vault = Vault::new("KeyForge 1", NOW);
    let items = vec![login(Id::random(), "Site", "bob", "secret-1", ""), note(Id::random(), "Note", "x")];
    let read = VerifiedBackup::from_legacy(vault.clone(), items.clone(), NOW).unwrap();
    assert_eq!((read.preview().items, read.preview().mode), (2, BackupMode::Selective));
    assert!(read.contents().items.iter().all(|item| item.vault == vault.id));
    assert!(read.preview().dangling.is_empty());
    let twice = [items.clone(), items].concat();
    assert!(matches!(VerifiedBackup::from_legacy(vault, twice, NOW), Err(RecoveryError::DuplicateId(_))));
}

#[test]
fn dossiers_temporaires_oublies() {
    let dir = tempfile::tempdir().unwrap();
    let lost = dir.path().join(format!("restore-{}", Id::random()));
    fs::create_dir(&lost).unwrap();
    fs::write(lost.join("x.kfb"), b"x").unwrap();
    fs::create_dir(dir.path().join("restore-moi")).unwrap();
    fs::write(dir.path().join(format!("restore-{}", Id::random())), b"fichier").unwrap();
    assert_eq!(sweep_staging(dir.path()), Ok(1));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(sweep_staging(&dir.path().join("absent")), Ok(0));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn clair_hostile_sans_panique(at in 0usize..4000, bytes in proptest::collection::vec(any::<u8>(), 0..40)) {
        thread_local! {
            static STREAM: (Stream, Vec<u8>) = {
                let stream = Stream::of(&world(300).write(BackupMode::Archive).0);
                let clear = stream.clear();
                (stream, clear)
            };
        }
        STREAM.with(|(stream, clear)| {
            let mut bad = clear.clone();
            let at = at % bad.len();
            bad.splice(at..(at + bytes.len() / 2).min(clear.len()), bytes.iter().copied());
            let _ = stream.read_clear(&bad);
            let _ = stream.read(&bytes);
        });
        let _ = verify_backup(bytes.as_slice(), PHRASE);
    }
}
