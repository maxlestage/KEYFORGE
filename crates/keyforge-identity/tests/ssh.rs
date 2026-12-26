//! Les clés SSH, face à de vraies clés de `ssh-keygen` (OpenSSH 9.6, `fixtures/ssh`).
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use keyforge_domain::{IdentityType, KeyMaterial, SecretString};
use keyforge_identity::IdentityError;
use keyforge_identity::ssh::{self, SshAlgorithm, SshPrivateKey, SshPublicKey};
use keyforge_testkit::{NOW, deterministic};
use proptest::prelude::*;
use std::path::Path;
use std::process::Command;

const PHRASE: &str = "phrase de test";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssh").join(name))
        .unwrap()
}

fn import(name: &str, phrase: Option<&str>) -> Result<SshPrivateKey, IdentityError> {
    SshPrivateKey::import(&fixture(name).into(), phrase.map(SecretString::from).as_ref())
}

#[test]
fn cles_de_ssh_keygen() {
    let fingerprints = fixture("empreintes.txt");
    for (name, algorithm, comment, encrypted) in [
        ("ed25519", SshAlgorithm::Ed25519, "alice@example.org", false),
        ("p256", SshAlgorithm::P256, "poste élève", false),
        ("ed25519_ctr", SshAlgorithm::Ed25519, "chiffrée ctr", true),
        ("p256_gcm", SshAlgorithm::P256, "gcm", true),
        ("ed25519_chacha", SshAlgorithm::Ed25519, "chacha", true),
    ] {
        let key = import(name, Some(PHRASE)).unwrap_or_else(|e| panic!("{name} : {e}"));
        assert_eq!((key.algorithm(), key.comment()), (algorithm, comment), "{name}");
        assert!(fingerprints.contains(&key.fingerprint()), "{name}");
        let public = key.public().unwrap();
        assert_eq!(public.line, fixture(&format!("{name}.pub")).trim(), "{name}");
        assert_eq!(public, SshPublicKey::parse(&public.line).unwrap());
        if encrypted {
            assert_eq!(import(name, None).unwrap_err(), IdentityError::PassphraseRequired);
            assert_eq!(import(name, Some("")).unwrap_err(), IdentityError::PassphraseRequired);
            assert_eq!(import(name, Some("autre")).unwrap_err(), IdentityError::WrongPassphrase);
            // La moitié publique d'une clé chiffrée se lit sans la phrase.
            let seen = SshPublicKey::of_private(&fixture(name).into()).unwrap();
            assert_eq!(seen.fingerprint, public.fingerprint);
        }
    }
}

#[test]
fn cles_trop_faibles() {
    for (name, weak) in [
        ("dsa.pub", true),
        ("rsa1024.pub", true),
        ("rsa.pub", false),
        ("ed25519.pub", false),
        ("p256.pub", false),
        ("p384.pub", false),
    ] {
        assert_eq!(SshPublicKey::parse(&fixture(name)).unwrap().is_weak, weak, "{name}");
    }
}

#[test]
fn formats_et_algorithmes_refuses_clairement() {
    let refused = |name: &str| import(name, Some(PHRASE)).unwrap_err();
    for rsa in ["rsa", "rsa_ctr"] {
        assert!(refused(rsa).to_string().contains("RSA"));
        // Refusée comme clé privée, lue comme clé publique.
        let public = SshPublicKey::of_private(&fixture(rsa).into()).unwrap();
        let file = SshPublicKey::parse(&fixture(&format!("{rsa}.pub"))).unwrap();
        assert_eq!((public.algorithm.as_str(), &public.fingerprint), ("ssh-rsa", &file.fingerprint));
        assert!(fixture("empreintes.txt").contains(&file.fingerprint));
    }
    assert!(matches!(refused("p384"), IdentityError::UnsupportedAlgorithm(_)));
    assert!(matches!(refused("ed25519_3des"), IdentityError::UnsupportedFormat(_)));
    assert!(matches!(refused("p256_sec1"), IdentityError::UnsupportedFormat(_)));
    assert!(matches!(refused("ed25519.pub"), IdentityError::UnsupportedFormat(_)));
    let import = |text: &str| SshPrivateKey::import(&text.into(), None).unwrap_err();
    assert!(matches!(import("PuTTY-User-Key-File-3: ssh-ed25519\n"), IdentityError::UnsupportedFormat(_)));
    assert!(matches!(import("bonjour"), IdentityError::Malformed(_)));
    assert!(matches!(import(&fixture("ed25519").repeat(2)), IdentityError::Malformed(_)));
    assert_eq!(import(&"x".repeat(70_000)), IdentityError::TooLarge);
}

#[test]
fn mise_en_page_toleree() {
    let messy = format!("\n  Ma clé :\r\n{}", fixture("ed25519").replace('\n', "\r\n"));
    let key = SshPrivateKey::import(&messy.trim_end().into(), None).unwrap();
    assert_eq!(key.fingerprint(), import("ed25519", None).unwrap().fingerprint());
}

#[test]
fn creation_et_export() {
    let rng = &mut deterministic("ssh");
    for algorithm in [SshAlgorithm::Ed25519, SshAlgorithm::P256] {
        let key = SshPrivateKey::generate(algorithm, "moi@ici", rng).unwrap();
        assert!(key.public().unwrap().line.starts_with(algorithm.name()));
        assert!(key.public().unwrap().line.ends_with(" moi@ici"));

        let clear = key.export(None, rng).unwrap();
        assert_eq!(SshPrivateKey::import(&clear, None).unwrap().fingerprint(), key.fingerprint());

        let phrase = SecretString::from("une phrase 🥦");
        let payload = key.to_payload(Some(&phrase), rng).unwrap();
        assert_eq!(
            SshPrivateKey::import(&payload.private_key, None).unwrap_err(),
            IdentityError::PassphraseRequired
        );
        let back = SshPrivateKey::from_payload(&payload).unwrap();
        assert_eq!((back.fingerprint(), back.comment()), (payload.fingerprint.clone(), "moi@ici"));
        assert_eq!(payload.algorithm, algorithm.name());
        assert_eq!(key.export(Some(&"".into()), rng), Err(IdentityError::EmptyPassphrase));

        let renamed = back.with_comment("autre").unwrap();
        assert_eq!((renamed.fingerprint(), renamed.comment()), (payload.fingerprint, "autre"));
        assert!(!format!("{key:?}").contains("moi"));
    }
}

/// Un commentaire hostile n'ajoute pas de ligne à `authorized_keys`.
#[test]
fn commentaire_sur_une_seule_ligne() {
    let key =
        SshPrivateKey::generate(SshAlgorithm::Ed25519, "a\nssh-ed25519 AAAA intrus", &mut deterministic("c"))
            .unwrap();
    assert_eq!(key.public().unwrap().line.lines().count(), 1);
    assert!(SshPublicKey::parse("ssh-ed25519 AAAA\nssh-ed25519 AAAA").is_err());
}

#[test]
fn identite_ssh() {
    let new = ssh::create("serveur", SshAlgorithm::P256, NOW, &mut deterministic("i")).unwrap();
    assert_eq!(new.identity.identity_type, IdentityType::Ssh);
    let key = ssh::open(&new.identity, &new.material).unwrap();
    assert_eq!(key.fingerprint(), new.identity.fingerprint);
    let other = ssh::create("serveur", SshAlgorithm::P256, NOW, &mut deterministic("j")).unwrap();
    assert!(ssh::open(&new.identity, &other.material).is_err());
    let swapped = KeyMaterial { secret: other.material.secret, ..new.material };
    assert_eq!(ssh::open(&new.identity, &swapped).unwrap_err(), IdentityError::KeyMismatch);
}

fn encode(bytes: &[u8]) -> SecretString {
    use base64::Engine;
    let body = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{body}\n-----END OPENSSH PRIVATE KEY-----").into()
}

fn bytes(name: &str) -> Vec<u8> {
    use base64::Engine;
    let text = fixture(name);
    let body: String = text.lines().filter(|l| !l.starts_with("--")).collect();
    base64::engine::general_purpose::STANDARD.decode(body).unwrap()
}

/// Un fichier qui demande des millions de tours de bcrypt est refusé sans les faire.
#[test]
fn derivation_hors_bornes() {
    let mut key = bytes("ed25519_ctr");
    // magie (15) ‖ "aes256-ctr" (4 + 10) ‖ "bcrypt" (4 + 6) ‖ options (4) ‖ sel (4 + 16) ‖ tours.
    let rounds = 15 + 14 + 10 + 4 + 20;
    assert_eq!(key[rounds..rounds + 4], 24u32.to_be_bytes());
    let phrase = Some(SecretString::from(PHRASE));
    key[rounds..rounds + 4].copy_from_slice(&1025u32.to_be_bytes());
    assert_eq!(
        SshPrivateKey::import(&encode(&key), phrase.as_ref()).unwrap_err(),
        IdentityError::KdfTooExpensive
    );
    key[rounds..rounds + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(SshPrivateKey::import(&encode(&key), phrase.as_ref()).is_err());
}

/// Une clé privée P-256 rangée sous la clé publique d'une autre.
#[test]
fn paire_p256_depareillee() {
    let mut key = bytes("p256");
    let public = import("p256", None).unwrap().public().unwrap();
    let line = SshPublicKey::parse(&public.line).unwrap();
    // Le dernier octet du scalaire privé : juste avant le commentaire (longueur, texte, bourrage).
    let comment = key.windows(line.comment.len()).rposition(|w| w == line.comment.as_bytes()).unwrap();
    key[comment - 5] ^= 1;
    assert_eq!(SshPrivateKey::import(&encode(&key), None).unwrap_err(), IdentityError::KeyMismatch);
}

#[test]
fn cles_tronquees() {
    for name in ["ed25519", "p256"] {
        let key = bytes(name);
        for end in 0..key.len() {
            assert!(SshPrivateKey::import(&encode(&key[..end]), None).is_err(), "{name} {end}");
        }
    }
}

proptest! {
    #[test]
    fn octets_hostiles(position in 0usize..400, value in any::<u8>()) {
        let mut key = bytes("p256");
        let position = position % key.len();
        key[position] = value;
        let _ = SshPrivateKey::import(&encode(&key), None);
        let _ = SshPublicKey::of_private(&encode(&key));
    }

    #[test]
    fn ligne_publique_hostile(line in "(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp256)? ?[A-Za-z0-9+/=]{0,80}.{0,20}") {
        let _ = SshPublicKey::parse(&line);
    }
}

/// L'inverse de `cles_de_ssh_keygen` : `ssh-keygen` lit ce que KeyForge écrit. Sauté quand
/// l'outil n'est pas installé.
#[test]
fn ssh_keygen_relit_nos_cles() {
    if Command::new("ssh-keygen").arg("-?").output().is_err() {
        eprintln!("ssh-keygen absent : test sauté");
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let rng = &mut deterministic("interop");
    for (i, algorithm) in [SshAlgorithm::Ed25519, SshAlgorithm::P256].into_iter().enumerate() {
        for phrase in ["", PHRASE] {
            let key = SshPrivateKey::generate(algorithm, "keyforge", rng).unwrap();
            let secret = Some(SecretString::from(phrase)).filter(|p| !p.is_empty());
            let path = folder.path().join(format!("cle{i}{}", phrase.len()));
            std::fs::write(&path, key.export(secret.as_ref(), rng).unwrap().expose()).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
            let run =
                |args: &[&str]| Command::new("ssh-keygen").args(args).arg("-f").arg(&path).output().unwrap();
            let output = run(&["-y", "-P", phrase]);
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), key.public().unwrap().line);
            if !phrase.is_empty() {
                assert!(!run(&["-y", "-P", "autre phrase"]).status.success());
            }
            std::fs::write(path.with_extension("pub"), key.public().unwrap().line).unwrap();
            let listed =
                Command::new("ssh-keygen").arg("-lf").arg(path.with_extension("pub")).output().unwrap();
            assert!(String::from_utf8(listed.stdout).unwrap().contains(&key.fingerprint()));
        }
    }
}
