//! Un certificat X.509 (DER ou PEM, seul ou en chaîne) et sa clé privée.
#![no_main]

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use keyforge_domain::{Limits, SecretString};
use keyforge_fuzz::{NOW, mode};
use keyforge_identity::x509::{CertificateInfo, into_identity, read, to_payload};
use libfuzzer_sys::fuzz_target;
use std::sync::LazyLock;

const CERTIFICATE: &[u8] = include_bytes!("../../crates/keyforge-identity/tests/fixtures/x509/p256.pem");
static KNOWN: LazyLock<CertificateInfo> = LazyLock::new(|| read(CERTIFICATE).unwrap().remove(0));

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 4) else { return };
    match mode {
        0 => {
            if let Ok(chain) = read(data) {
                chain.iter().for_each(check);
                let payload = to_payload(data, None).unwrap();
                // En PEM, un très gros certificat ne tient plus dans une entrée, qui le refuse.
                if payload.pem.len() <= Limits::NOTE {
                    assert_eq!(read(payload.pem.as_bytes()).unwrap(), chain);
                }
            }
        }
        // Un certificat DER court, que `read` prendrait pour du texte.
        1 => {
            if let Ok(certificate) = CertificateInfo::from_der(data) {
                check(&certificate);
            }
        }
        2 => {
            if let Ok(text) = core::str::from_utf8(data) {
                private_key(text);
            }
        }
        // L'intérieur des deux enveloppes de clé acceptées.
        _ => {
            for label in ["PRIVATE KEY", "EC PRIVATE KEY"] {
                let body = STANDARD.encode(data);
                private_key(&format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----\n"));
            }
        }
    }
});

fn check(certificate: &CertificateInfo) {
    assert_eq!(&CertificateInfo::from_der(certificate.der()).unwrap(), certificate);
    certificate.is_within_validity(NOW);
    let shown = [&certificate.subject, &certificate.issuer];
    assert!(shown.iter().all(|text| !text.chars().any(char::is_control)));
    let _ = into_identity(certificate, None, "Certificat", NOW);
}

fn private_key(pem: &str) {
    let key = SecretString::from(pem);
    let _ = KNOWN.match_private_key(&key);
    let _ = to_payload(CERTIFICATE, Some(&key));
}
