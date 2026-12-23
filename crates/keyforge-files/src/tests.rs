//! Le cycle de vie des fichiers chiffrés : aller-retour, altérations, interruptions.

use crate::{BlobStore, FilesError, NewFile, OnExisting, READ_MAX, Tracker};
use keyforge_crypto::hex;
use keyforge_domain::{FileRecord, Id, SecretBytes};
use keyforge_testkit::NOW;
use proptest::prelude::*;
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use tempfile::TempDir;

const CHUNK: usize = 64 * 1024;

fn store() -> (TempDir, BlobStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = BlobStore::new(dir.path().join("blobs")).unwrap();
    (dir, store)
}

fn new_file() -> NewFile {
    NewFile::new(Id::random(), "passeport.pdf", "application/pdf", NOW)
}

fn bytes(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn blob_path(store: &BlobStore, record: &FileRecord) -> PathBuf {
    store.dir().join(format!("{}.kfb", record.id))
}

fn names(store: &BlobStore) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(store.dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Un lecteur qui échoue après `good` octets.
struct Failing {
    good: usize,
}

impl Read for Failing {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.good == 0 {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        let n = buf.len().min(self.good).min(1000);
        buf[..n].fill(7);
        self.good -= n;
        Ok(n)
    }
}

#[test]
fn aller_retour_a_toutes_les_tailles_limites() {
    let (dir, store) = store();
    for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK, 3 * CHUNK + 5] {
        let data = bytes(size);
        let record = store.import(&mut data.as_slice(), new_file()).unwrap();
        record.validate().unwrap();
        assert_eq!(record.size, size as u64);
        assert_eq!(record.sha256, hex(&keyforge_crypto::sha256(&data)));
        assert_eq!(store.read(&record).unwrap().expose(), data);
        store.verify(&record).unwrap();
        let mut out = Vec::new();
        store.export(&record, &mut out).unwrap();
        assert_eq!(out, data);
        let path = dir.path().join("sortie.pdf");
        store.export_to_path(&record, &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), data);
        assert!(store.contains(record.id));
        assert!(store.delete(record.id).unwrap());
        assert!(!store.delete(record.id).unwrap());
        assert_eq!(store.read(&record), Err(FilesError::Missing));
    }
    assert!(names(&store).is_empty());
}

#[test]
fn le_disque_ne_montre_rien() {
    let (_dir, store) = store();
    let data = b"numero de passeport".repeat(50);
    let record = store.import(&mut data.as_slice(), new_file()).unwrap();
    assert_eq!(names(&store), [format!("{}.kfb", record.id)]);
    let raw = fs::read(blob_path(&store, &record)).unwrap();
    assert_eq!(&raw[..4], b"KFB1");
    assert!(!raw.windows(8).any(|w| w == b"passepor"));
}

#[cfg(unix)]
#[test]
fn acces_reserve_a_l_app() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, store) = store();
    let record = store.import(&mut &b"x"[..], new_file()).unwrap();
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(store.dir()), 0o700);
    assert_eq!(mode(&blob_path(&store, &record)), 0o600);
    let out = dir.path().join("x");
    store.export_to_path(&record, &out).unwrap();
    assert_eq!(mode(&out), 0o600);
}

#[test]
fn lecture_interrompue_sans_reste() {
    let (_dir, store) = store();
    for good in [0, 10, CHUNK, 3 * CHUNK + 1] {
        let result = store.import(&mut Failing { good }, new_file());
        assert_eq!(result, Err(FilesError::Io(io::ErrorKind::ConnectionReset)));
        assert!(names(&store).is_empty(), "{good}");
    }
    // Une écriture commencée puis abandonnée.
    let mut writer = store.create(new_file()).unwrap();
    writer.write(&bytes(2 * CHUNK)).unwrap();
    assert_eq!(names(&store).len(), 1);
    drop(writer);
    assert!(names(&store).is_empty());
}

#[test]
fn taille_maximale() {
    let (_dir, store) = store();
    let store = store.with_max_size(100_000);
    assert!(store.import(&mut bytes(100_000).as_slice(), new_file()).is_ok());
    assert_eq!(store.import(&mut bytes(100_001).as_slice(), new_file()), Err(FilesError::TooLarge));
    // Un lecteur sans fin est arrêté.
    assert_eq!(store.import(&mut io::repeat(0), new_file()), Err(FilesError::TooLarge));
    assert_eq!(names(&store).len(), 1);
}

#[test]
fn un_morceau_refuse_ne_donne_pas_un_fichier_plus_court() {
    let (_dir, store) = store();
    let store = store.with_max_size(10);
    let mut writer = store.create(new_file()).unwrap();
    writer.write(b"debut").unwrap();
    assert_eq!(writer.write(&[0; 100]), Err(FilesError::TooLarge));
    // L'appelant a ignoré l'erreur : ni la suite, ni la fin ne passent.
    assert!(writer.write(b"fin").is_err());
    assert!(writer.finish().is_err());
    assert!(names(&store).is_empty());
}

#[test]
fn enregistrement_invalide_refuse_avant_d_ecrire() {
    let (_dir, store) = store();
    let file = NewFile::new(Id::random(), "x".repeat(2000), "", NOW);
    assert!(matches!(store.import(&mut &b""[..], file), Err(FilesError::Invalid(_))));
    assert!(names(&store).is_empty());
    let file = NewFile::new(Id::random(), "../../secret.txt", "text/plain", NOW);
    assert_eq!(store.import(&mut &b""[..], file).unwrap().file_name, "secret.txt");
}

#[test]
fn identifiant_deja_pris() {
    let (_dir, store) = store();
    let file = new_file();
    let record = store.import(&mut &b"premier"[..], file.clone()).unwrap();
    assert_eq!(store.import(&mut &b"second"[..], file), Err(FilesError::AlreadyExists));
    assert_eq!(store.read(&record).unwrap().expose(), b"premier");
    assert_eq!(names(&store).len(), 1);
}

#[test]
fn chaque_octet_est_verifie() {
    let (_dir, store) = store();
    let record = store.import(&mut bytes(50).as_slice(), new_file()).unwrap();
    let path = blob_path(&store, &record);
    let good = fs::read(&path).unwrap();
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 0x40;
        fs::write(&path, &bad).unwrap();
        assert_eq!(store.verify(&record), Err(FilesError::Damaged), "octet {i}");
        fs::write(&path, &good[..i]).unwrap();
        assert_eq!(store.verify(&record), Err(FilesError::Damaged), "tronqué à {i}");
    }
    fs::write(&path, [good.as_slice(), b"x"].concat()).unwrap();
    assert_eq!(store.verify(&record), Err(FilesError::Damaged));
    fs::write(&path, &good).unwrap();
    store.verify(&record).unwrap();
}

#[test]
fn troncature_a_une_frontiere_de_bloc() {
    let (_dir, store) = store();
    let mut record = store.import(&mut bytes(3 * CHUNK).as_slice(), new_file()).unwrap();
    let path = blob_path(&store, &record);
    let good = fs::read(&path).unwrap();
    fs::write(&path, &good[..4 + 20 + 2 * (CHUNK + 16)]).unwrap();
    assert_eq!(store.verify(&record), Err(FilesError::Damaged));
    // Même si l'enregistrement annonce la taille tronquée.
    record.size = 2 * CHUNK as u64;
    assert_eq!(store.verify(&record), Err(FilesError::Damaged));
}

#[test]
fn fichiers_echanges_et_cle_fausse() {
    let (_dir, store) = store();
    let first = store.import(&mut &b"aaaa"[..], new_file()).unwrap();
    let second = store.import(&mut &b"bbbb"[..], new_file()).unwrap();
    fs::copy(blob_path(&store, &second), blob_path(&store, &first)).unwrap();
    assert_eq!(store.read(&first), Err(FilesError::Damaged));
    // Même avec la clé de l'autre : l'identifiant est authentifié.
    let forged = FileRecord { key: second.key.clone(), sha256: second.sha256.clone(), ..first.clone() };
    assert_eq!(store.read(&forged), Err(FilesError::Damaged));

    let wrong = FileRecord { key: SecretBytes::new(vec![0; 32]), ..second.clone() };
    assert_eq!(store.read(&wrong), Err(FilesError::Damaged));
    let short = FileRecord { key: SecretBytes::new(vec![0; 31]), ..second.clone() };
    assert!(matches!(store.read(&short), Err(FilesError::Crypto(_))));
    let other = FileRecord { sha256: first.sha256.clone(), ..second.clone() };
    assert_eq!(store.read(&other), Err(FilesError::Damaged));
    store.verify(&second).unwrap();
}

#[test]
fn export_rate_sans_reste_ni_ecrasement() {
    let (dir, store) = store();
    let record = store.import(&mut bytes(3 * CHUNK).as_slice(), new_file()).unwrap();
    let path = blob_path(&store, &record);
    let mut raw = fs::read(&path).unwrap();
    // Le défaut est dans le dernier bloc : les premiers ont déjà été écrits.
    *raw.last_mut().unwrap() ^= 1;
    fs::write(&path, raw).unwrap();
    let out = dir.path().join("sortie.pdf");
    fs::write(&out, b"important").unwrap();
    assert_eq!(store.export_to_path(&record, &out), Err(FilesError::Damaged));
    assert_eq!(fs::read(&out).unwrap(), b"important");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(store.export_to_path(&record, dir.path()), Err(FilesError::NotRegular));
}

#[test]
fn ecrivain_en_echec() {
    struct Full;
    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::StorageFull.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (_dir, store) = store();
    let record = store.import(&mut &b"x"[..], new_file()).unwrap();
    assert_eq!(store.export(&record, &mut Full), Err(FilesError::NoSpace));
}

#[test]
fn lecture_en_memoire_bornee() {
    let (_dir, store) = store();
    let mut record = store.import(&mut &b"x"[..], new_file()).unwrap();
    record.size = READ_MAX + 1;
    assert_eq!(store.read(&record), Err(FilesError::TooLarge));
    record.size = READ_MAX;
    assert_eq!(store.read(&record), Err(FilesError::Damaged));
    record.size = u64::MAX;
    assert_eq!(store.verify(&record), Err(FilesError::Damaged));
}

#[test]
fn balayage_prudent() {
    let (_dir, store) = store();
    let kept = store.import(&mut &b"garde"[..], new_file()).unwrap();
    let orphan = store.import(&mut &b"orphelin"[..], new_file()).unwrap();
    let write = |name: &str| fs::write(store.dir().join(name), b"1234").unwrap();
    write(&format!("{}.tmp", Id::random()));
    write("notes.txt");
    write("abc.kfb");
    write(&format!("{}.KFB", Id::random()));
    let folder = format!("{}.kfb", Id::random());
    fs::create_dir(store.dir().join(&folder)).unwrap();
    let before = names(&store).len();
    let sweep = store.sweep(&HashSet::from([kept.id])).unwrap();
    assert_eq!((sweep.removed, sweep.failed), (2, 0));
    assert_eq!(names(&store).len(), before - 2);
    assert!(!store.contains(orphan.id));
    store.verify(&kept).unwrap();
    assert_eq!(store.sweep(&HashSet::from([kept.id])).unwrap().removed, 0);
}

#[cfg(unix)]
#[test]
fn liens_symboliques_jamais_suivis() {
    use std::os::unix::fs::symlink;
    let (dir, store) = store();
    let record = store.import(&mut &b"secret"[..], new_file()).unwrap();
    let path = blob_path(&store, &record);
    let away = dir.path().join("ailleurs");
    fs::rename(&path, &away).unwrap();
    symlink(&away, &path).unwrap();
    assert_eq!(store.read(&record), Err(FilesError::NotRegular));
    assert_eq!(store.sweep(&HashSet::new()).unwrap().removed, 0);
    assert!(away.exists() && path.symlink_metadata().is_ok());

    let link = dir.path().join("lien");
    symlink(store.dir(), &link).unwrap();
    assert_eq!(BlobStore::new(&link).err(), Some(FilesError::NotRegular));

    // À l'export, un lien est remplacé, sa cible n'est pas touchée.
    let other = store.import(&mut &b"autre"[..], new_file()).unwrap();
    let out = dir.path().join("sortie");
    symlink(&away, &out).unwrap();
    let before = fs::read(&away).unwrap();
    store.export_to_path(&other, &out).unwrap();
    assert_eq!(fs::read(&away).unwrap(), before);
    assert_eq!(fs::read(&out).unwrap(), b"autre");
}

#[test]
fn copie_et_installation() {
    let (dir, store) = store();
    let live = BlobStore::new(dir.path().join("autre")).unwrap();
    let data = bytes(2 * CHUNK + 3);
    let source = store.import(&mut data.as_slice(), new_file()).unwrap();

    let copy = store.duplicate(&source, Id::random(), NOW).unwrap();
    assert!(copy.id != source.id && copy.key != source.key);
    assert_eq!(store.read(&copy).unwrap().expose(), data);

    // Même identifiant et même clé, puis même identifiant sous une autre clé.
    live.install(&store, &source, &source, OnExisting::Refuse, &Tracker::new()).unwrap();
    assert_eq!(live.read(&source).unwrap().expose(), data);
    let again = live.install(&store, &source, &source, OnExisting::Refuse, &Tracker::new());
    assert_eq!(again, Err(FilesError::AlreadyExists));
    let rekeyed = FileRecord { key: copy.key.clone(), ..source.clone() };
    live.install(&store, &source, &rekeyed, OnExisting::Replace, &Tracker::new()).unwrap();
    live.verify(&rekeyed).unwrap();
    assert_eq!(live.verify(&source), Err(FilesError::Damaged));

    // Une source endommagée n'écrase rien.
    let path = blob_path(&store, &source);
    let mut raw = fs::read(&path).unwrap();
    raw[CHUNK * 2] ^= 1;
    fs::write(path, raw).unwrap();
    let other = FileRecord { key: SecretBytes::new(vec![9; 32]), ..source.clone() };
    assert_eq!(
        live.install(&store, &source, &other, OnExisting::Replace, &Tracker::new()),
        Err(FilesError::Damaged)
    );
    live.verify(&rekeyed).unwrap();
    assert_eq!(names(&live).len(), 1);
    let lying = FileRecord { size: 1, ..other };
    assert_eq!(
        live.install(&store, &source, &lying, OnExisting::Replace, &Tracker::new()),
        Err(FilesError::Damaged)
    );
}

#[test]
fn les_erreurs_et_debug_ne_disent_rien() {
    let (_dir, store) = store();
    let record = store.import(&mut &b"x"[..], new_file()).unwrap();
    let mut wrong = record.clone();
    wrong.id = Id::random();
    let error = store.read(&wrong).unwrap_err();
    assert!(!format!("{error} {error:?}").contains(".kfb"));
    assert!(!format!("{record:?}").contains(&hex(record.key.expose())));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn aller_retour(data in proptest::collection::vec(any::<u8>(), 0..150_000)) {
        let (_dir, store) = store();
        let record = store.import(&mut data.as_slice(), new_file()).unwrap();
        let read = store.read(&record).unwrap();
        prop_assert_eq!(read.expose(), data.as_slice());
    }

    #[test]
    fn contenu_hostile_sans_panique(data in proptest::collection::vec(any::<u8>(), 0..400), size in 0u64..400) {
        let (_dir, store) = store();
        let mut record = store.import(&mut &b"x"[..], new_file()).unwrap();
        fs::write(blob_path(&store, &record), &data).unwrap();
        record.size = size;
        prop_assert!(store.read(&record).is_err());
    }
}
