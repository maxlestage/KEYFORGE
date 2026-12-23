//! Les clés SSH collées ou lues d'un fichier : privées au format OpenSSH, publiques sur une
//! ligne.
#![no_main]

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use keyforge_domain::SecretString;
use keyforge_fuzz::{NOW, PHRASE, mode};
use keyforge_identity::ssh::{self, SshPrivateKey, SshPublicKey};
use keyforge_testkit::deterministic;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 2) else { return };
    if mode == 1 {
        // L'intérieur de l'enveloppe PEM.
        let body = STANDARD.encode(data);
        let lines: Vec<&str> = body.as_bytes().chunks(70).map(|l| core::str::from_utf8(l).unwrap()).collect();
        check(&format!(
            "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----\n",
            lines.join("\n")
        ));
    } else if let Ok(text) = core::str::from_utf8(data) {
        check(text);
        if let Ok(public) = SshPublicKey::parse(text) {
            assert_eq!(SshPublicKey::parse(&public.line).unwrap(), public);
        }
    }
});

fn check(pem: &str) {
    let (pem, phrase) = (SecretString::from(pem), SecretString::from(PHRASE));
    let _ = SshPublicKey::of_private(&pem);
    let _ = SshPrivateKey::import(&pem, None);
    let Ok(key) = SshPrivateKey::import(&pem, Some(&phrase)) else { return };
    // Une clé acceptée se réécrit, chiffrée ou non, et reste la même.
    let public = key.public().unwrap();
    assert_eq!(SshPublicKey::parse(&public.line).unwrap(), public);
    for phrase in [None, Some(&phrase)] {
        let pem = key.export(phrase, &mut deterministic("ssh")).unwrap();
        let again = SshPrivateKey::import(&pem, phrase).unwrap();
        assert_eq!(again.public().unwrap(), public);
    }
    if let Ok(new) = key.into_identity("Serveur", NOW) {
        ssh::open(&new.identity, &new.material).unwrap();
    }
}
