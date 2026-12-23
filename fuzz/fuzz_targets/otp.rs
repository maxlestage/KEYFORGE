//! Un QR code ou un texte collé : lien `otpauth://`, export de Google Authenticator, codes de
//! secours.
#![no_main]

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use keyforge_auth::{Otp, OtpKind, is_migration, parse_list, parse_migration};
use keyforge_fuzz::{NOW, mode};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 2) else { return };
    if mode == 1 {
        // Le message protobuf lui-même.
        migration(&format!("otpauth-migration://offline?data={}", URL_SAFE_NO_PAD.encode(data)));
    } else if let Ok(text) = core::str::from_utf8(data) {
        if let Ok(otp) = Otp::parse(text) {
            check(&otp);
        }
        migration(text);
        let _ = parse_list(text);
    }
});

fn migration(link: &str) {
    if let Ok(migration) = parse_migration(link) {
        assert!(is_migration(link));
        migration.entries.iter().for_each(check);
    }
}

/// Le lien réécrit redonne le même générateur, et le code calculé est reconnu.
fn check(otp: &Otp) {
    assert_eq!(&Otp::parse(otp.uri().expose()).unwrap(), otp);
    match otp.kind() {
        OtpKind::Totp { period } => {
            let code = otp.code_at(NOW).unwrap();
            assert!(otp.verify_at(code.expose(), NOW, 1).unwrap().is_some());
            assert!((1..=period).contains(&otp.seconds_remaining(NOW).unwrap()));
        }
        OtpKind::Hotp { counter } => match otp.next_hotp() {
            Ok((code, next)) => {
                assert_eq!(otp.verify_counter(code.expose(), 0).unwrap(), Some(next));
            }
            Err(_) => assert_eq!(counter, u64::MAX),
        },
    }
}
