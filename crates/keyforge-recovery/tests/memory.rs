//! La mémoire que prend la lecture d'une sauvegarde : **mesurée** (le plus haut niveau atteint par le
//! processus, `VmHWM`), chaque cas dans un processus à lui.
//!
//! Les fichiers piégés sont authentiques : quelqu'un qui connaît la phrase les a faits.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::PHRASE;
use keyforge_crypto::brocolis::{Cost, protect_key};
use keyforge_crypto::{Context, Sha256Hasher, SymmetricKey, hex, sha256};
use keyforge_domain::*;
use keyforge_files::stream::SealWriter;
use keyforge_files::{BlobStore, NewFile};
use keyforge_recovery::{Backup, BackupOptions, read_backup, write_backup};
use keyforge_testkit::{NOW, login};
use serde_json::json;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::process::Command;

const MIB: u64 = 1024 * 1024;

/// Le budget de `records.rs`, et ce que le reste a le droit de prendre : le programme, la phrase, les
/// blocs, les index et l'aperçu.
const CEILING: u64 = 512 * MIB + 160 * MIB;

const SECTIONS: [&str; 9] =
    ["vaults", "items", "revisions", "identities", "keys", "contacts", "projects", "settings", "files"];

/// Un fichier authentique dont la section `name` est `count` fois `element`, sans jamais l'avoir en
/// mémoire. `ID` y devient un identifiant propre à chacun, si `element` est court.
fn trapped(path: &Path, name: &str, count: u64, element: &str) {
    let unique = element.contains("ID");
    let each = |consume: &mut dyn FnMut(&[u8])| {
        let batch = (MIB / element.len() as u64).clamp(1, 1000);
        let line = format!(",{element}").repeat(batch as usize);
        consume(b"[");
        for rank in 0..if unique { count } else { 0 } {
            let line = line[..=element.len()]
                .replace("ID", &Id::from_bytes(u128::to_be_bytes(rank.into())).to_string());
            consume(&line.as_bytes()[usize::from(rank == 0)..]);
        }
        for start in (0..if unique { 0 } else { count }).step_by(batch as usize) {
            let lines = (count - start).min(batch) as usize * (element.len() + 1);
            let from = usize::from(start == 0);
            consume(&line.as_bytes()[from..lines.max(from)]);
        }
        consume(b"]");
    };
    let (mut hasher, mut len) = (Sha256Hasher::new(), 0u64);
    each(&mut |part| {
        hasher.update(part);
        len += part.len() as u64;
    });
    let empty = |name: &str| if name == "settings" { "{}" } else { "[]" };
    let digests: Vec<_> = SECTIONS
        .iter()
        .map(|section| {
            if *section == name {
                json!({"name": section, "count": count, "sha256": hex(&hasher.clone().finalize())})
            } else {
                json!({"name": section, "count": 0, "sha256": hex(&sha256(empty(section).as_bytes()))})
            }
        })
        .collect();
    let manifest = json!({
        "id": Id::random(), "created_at": NOW, "mode": "archive", "schema": 1, "sections": digests,
    });
    seal(path, |out| {
        section(out, "manifest", manifest.to_string().as_bytes());
        for other in SECTIONS {
            if other == name {
                header(out, name, len);
                each(&mut |part| out.write(part).unwrap());
            } else {
                section(out, other, empty(other).as_bytes());
            }
        }
        header(out, "end", 0);
    });
}

type Stream = SealWriter<BufWriter<File>>;

fn seal(path: &Path, body: impl FnOnce(&mut Stream)) {
    let key = SymmetricKey::random();
    let json = json!({"key": protect_key(&key, PHRASE, Cost::Minimum).unwrap()}).to_string();
    let head =
        [b"KEYFORGE-BACKUP\n".as_slice(), &[0, 1], &(json.len() as u32).to_be_bytes(), json.as_bytes()];
    let head = head.concat();
    let mut file = BufWriter::new(File::create(path).unwrap());
    file.write_all(&head).unwrap();
    let mut out = SealWriter::new(file, &key, &Context::new("backup").with(&sha256(&head))).unwrap();
    body(&mut out);
    out.finish().unwrap().flush().unwrap();
}

fn header(out: &mut Stream, name: &str, len: u64) {
    out.write(&[name.len() as u8]).unwrap();
    out.write(name.as_bytes()).unwrap();
    out.write(&len.to_be_bytes()).unwrap();
}

fn section(out: &mut Stream, name: &str, data: &[u8]) {
    header(out, name, data.len() as u64);
    out.write(data).unwrap();
}

/// Lit `path` dans un processus neuf ; rend le plus de mémoire qu'il ait occupée, et l'issue.
fn read_apart(path: &Path) -> (u64, String) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lecture_a_part", "--ignored", "--nocapture"])
        .env("KEYFORGE_MEMORY_FILE", path)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let line = text.lines().find_map(|line| line.split_once("MESURE ")).expect("aucune mesure").1;
    let (peak, outcome) = line.split_once(' ').unwrap();
    (peak.parse::<u64>().unwrap() * 1024, outcome.to_owned())
}

#[test]
#[ignore = "le processus que lancent les autres tests"]
fn lecture_a_part() {
    let path = std::env::var("KEYFORGE_MEMORY_FILE").unwrap();
    let dir = tempfile::tempdir_in(Path::new(&path).parent().unwrap()).unwrap();
    let result = read_backup(File::open(&path).unwrap(), PHRASE, dir.path());
    let outcome = match &result {
        Ok(backup) => format!("{} entrées, {} versions", backup.preview().items, backup.preview().revisions),
        Err(error) => error.to_string(),
    };
    let mut status = String::new();
    File::open("/proc/self/status").unwrap().read_to_string(&mut status).unwrap();
    let peak = status.lines().find_map(|line| line.strip_prefix("VmHWM:")).unwrap();
    println!("\nMESURE {} {outcome}", peak.trim().trim_end_matches(" kB"));
}

#[test]
fn fichiers_pieges() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("piege.keyforge");
    let id = Id::random();
    let item = |payload: &str, rest: &str| {
        format!(
            r#"{{"id":"{id}","vault":"{id}","title":"a","payload":{payload},"created_at":0,"updated_at":0{rest}}}"#
        )
    };
    let note = r#"{"type":"secure_note","data":{}}"#;
    let many = |element: &str, count: usize| vec![element; count].join(",");
    let codes = format!(r#"{{"type":"recovery","data":{{"codes":[{}]}}}}"#, many("{}", 1025));
    let urls = format!(r#"{{"type":"login","data":{{"urls":[{}]}}}}"#, many(r#""a""#, 1025));
    let revision = format!(r#"{{"id":"{id}","replaced_at":0,"item":{}}}"#, item(note, ""));
    let key = r#"{"algorithm":"p256","bytes":[1]}"#;
    let identity = format!(
        r#"{{"id":"{id}","name":"a","identity_type":"ssh","public_keys":[{}],"private_keys":[],"fingerprint":"a","created_at":0,"protocol_version":1}}"#,
        many(key, 1025)
    );
    let project = format!(
        r#"{{"id":"{id}","name":"a","environments":[{}],"created_at":0,"updated_at":0}}"#,
        many(r#""a""#, 1025)
    );
    // Le type après le contenu, ou un état : `serde` garde alors chaque valeur dans un tampon à elle, trente
    // octets pour un chiffre et sa virgule.
    let numbers = many("1", 31 << 20);
    let late = item(&format!(r#"{{"data":{{"futur":[{numbers}]}},"type":"secure_note"}}"#), "");
    let state = format!(
        r#"{{"id":"{id}","name":"a","identity_type":"ssh","public_keys":[{key}],"private_keys":[],"fingerprint":"a","created_at":0,"protocol_version":1,"status":{{"futur":[{numbers}],"state":"active"}}}}"#
    );
    let entry =
        format!(r#"{{"id":"{id}","vault":"{id}","file_name":"a","size":0,"sha256":"a","created_at":0}}"#);
    let cases = [
        ("des entrées vides", "items", item(note, "")),
        ("des champs vides", "items", item(note, &format!(r#","fields":[{}]"#, many("{}", 1025)))),
        ("des étiquettes", "items", item(note, &format!(r#","tags":[{}]"#, many(r#""a""#, 1025)))),
        ("des codes", "items", item(&codes, "")),
        ("des sites", "items", item(&urls, "")),
        ("des versions", "revisions", revision),
        ("des clés publiques", "identities", identity),
        ("des environnements", "projects", project),
        ("des fichiers", "files", entry),
        ("des nombres avant le type", "items", late),
        ("des nombres dans un état", "identities", state),
        ("trop de listes", "items", item(note, &format!(r#","fields":[{}]"#, many("{}", 10_000_000)))),
        ("une note énorme", "items", item(note, &format!(r#","notes":"{}""#, "a".repeat(300 << 20)))),
    ];
    for (name, section, element) in cases {
        // Un quart de Gio de texte au moins : sans budget, jusqu'à vingt fois plus en mémoire.
        let count = (256 * MIB).div_ceil(element.len() as u64);
        trapped(&path, section, count, &element);
        let (peak, outcome) = read_apart(&path);
        println!("{name} : {} Mio, {outcome}", peak / MIB);
        assert!(outcome.starts_with("sauvegarde trop volumineuse"), "{name} : {outcome}");
        assert!(peak < CEILING, "{name} : {} Mio", peak / MIB);
    }
    // Ce qui ne coûte rien se lit : une version future peut ajouter des champs.
    let known = item(note, &format!(r#","futur":[{}]"#, many("[]", 60_000)));
    trapped(&path, "items", 1000, &known);
    let (peak, outcome) = read_apart(&path);
    assert!(outcome.starts_with("identifiant en double"), "{outcome}");
    assert!(peak < 40 * MIB, "{} Mio", peak / MIB);
}

/// Le plus qu'un fichier puisse faire accepter, pour chaque forme qui coûte cher après la lecture : index de
/// la vérification, aperçu, références manquantes. La mémoire reste dans ses bornes.
#[test]
fn au_ras_du_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plein.keyforge");
    let absent = vec![format!(r#""{}""#, Id::random()); 1000].join(",");
    let identity =
        r#"{"id":"ID","name":"a","identity_type":"ssh","public_keys":[{"algorithm":"p256","bytes":[1]}],"private_keys":[KEYS],"fingerprint":"a","created_at":0,"protocol_version":1}"#.replace("KEYS", &absent);
    let cases = [
        ("entrées minuscules", "items", r#"{"id":"ID","vault":"ID","title":"a","payload":{"type":"secure_note","data":{}},"created_at":0,"updated_at":0}"#.to_owned()),
        ("coffres", "vaults", r#"{"id":"ID","name":"a","created_at":0,"updated_at":0}"#.to_owned()),
        ("identités aux mille clés absentes", "identities", identity),
    ];
    for (name, section, element) in cases {
        // La plus grande quantité acceptée, à un vingtième près.
        let (mut accepted, mut refused) = (0, 600 * MIB / element.len() as u64);
        let mut highest = 0;
        while refused - accepted > refused / 20 {
            let count = (accepted + refused).div_ceil(2);
            trapped(&path, section, count, &element);
            let (peak, outcome) = read_apart(&path);
            highest = highest.max(peak);
            if outcome.starts_with("sauvegarde trop volumineuse") {
                refused = count;
            } else {
                assert!(outcome.ends_with("0 versions"), "{name} : {outcome}");
                accepted = count;
            }
        }
        println!("{accepted} {name} : {} Mio", highest / MIB);
        assert!(accepted > 0 && highest < CEILING, "{name} : {} Mio", highest / MIB);
    }
}

/// Un vrai gros coffre : `count` identifiants comme on en a, chacun avec `versions` versions passées.
fn large(count: usize, versions: usize) -> Backup {
    let vault = Vault::new("Personnel", NOW);
    let mut backup = Backup::default();
    for rank in 0..count {
        let mut item = login(
            vault.id,
            &format!("Compte numéro {rank}"),
            &format!("prenom.nom{rank}@courriel.example"),
            &format!("x7!Kq{rank}-mZ4vR9"),
            &format!("https://www.site-{rank}.example/connexion"),
        );
        item.tags = vec!["personnel".into()];
        if rank.is_multiple_of(10) {
            item.notes = "Question secrète : la première école, puis le nom du chien. ".repeat(4).into();
            item.fields = vec![CustomField { label: "Client".into(), value: "00412".into(), hidden: true }];
        }
        for version in 0..versions {
            let mut old = item.clone();
            if let Payload::Login(login) = &mut old.payload {
                login.password = format!("ancien-{version}-{rank}").into();
            }
            backup.revisions.push(Revision { id: Id::random(), item: old, replaced_at: NOW });
        }
        backup.items.push(item);
    }
    backup.vaults.push(vault);
    backup
}

fn written(path: &Path, backup: &Backup, files: &BlobStore) {
    let options = BackupOptions { mode: BackupMode::Archive, cost: Cost::Minimum, now: NOW };
    let mut out = BufWriter::new(File::create(path).unwrap());
    write_backup(backup, files, PHRASE, options, &mut out).unwrap();
    out.flush().unwrap();
}

#[test]
fn un_gros_coffre_se_lit() {
    let dir = tempfile::tempdir().unwrap();
    let files = BlobStore::new(dir.path().join("blobs")).unwrap();
    let path = dir.path().join("gros.keyforge");
    written(&path, &large(50_000, 3), &files);
    let size = fs::metadata(&path).unwrap().len() / MIB;
    let (peak, outcome) = read_apart(&path);
    println!("50 000 entrées et 150 000 versions ({size} Mio) : {} Mio, {outcome}", peak / MIB);
    assert_eq!(outcome, "50000 entrées, 150000 versions");
    assert!(peak < CEILING, "{} Mio", peak / MIB);
}

fn document(size: u64) {
    let dir = tempfile::tempdir().unwrap();
    let files = BlobStore::new(dir.path().join("blobs")).unwrap();
    let mut backup = large(10, 0);
    let vault = backup.vaults[0].id;
    let new = NewFile::new(vault, "film.mov", "video/quicktime", NOW);
    let file = files.import(&mut std::io::repeat(7).take(size), new).unwrap();
    let document =
        Document { file: file.id, file_name: file.file_name.clone(), mime: file.mime.clone(), size };
    backup.items.push(Item::new(vault, "Film", Payload::Document(document), NOW));
    backup.files.push(file);
    let path = dir.path().join("document.keyforge");
    written(&path, &backup, &files);
    let (peak, outcome) = read_apart(&path);
    println!("un document de {} Mio : {} Mio, {outcome}", size / MIB, peak / MIB);
    assert_eq!(outcome, "11 entrées, 0 versions");
    assert!(peak < 40 * MIB, "{} Mio", peak / MIB);
}

#[test]
fn un_document_ne_passe_pas_par_la_memoire() {
    document(80 * MIB);
}

#[test]
#[ignore = "1,5 Gio de disque : à lancer après un changement de la lecture"]
fn un_document_de_500_mio() {
    document(500 * MIB);
}
