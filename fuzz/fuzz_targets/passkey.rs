//! Ce qu'un site demande à KeyForge (créer une passkey, s'en servir), et une passkey venue
//! d'une sauvegarde.
#![no_main]

use keyforge_domain::{Passkey, SecretBytes};
use keyforge_fuzz::VAULT;
use keyforge_identity::passkey::{Flags, NewPasskey, assert, public_key, register};
use keyforge_testkit::deterministic;
use libfuzzer_sys::fuzz_target;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};

// `drapeaux (u8) ‖ site ‖ 0 ‖ nom ‖ 0 ‖ identifiant d'utilisateur ‖ 0 ‖ algorithmes (i8)`. Les
// mêmes champs servent de passkey déjà rangée, le dernier étant sa clé privée.
fuzz_target!(|data: &[u8]| {
    let Some((&bits, data)) = data.split_first() else { return };
    let flags = Flags { user_present: bits & 1 != 0, user_verified: bits & 2 != 0, backed_up: bits & 4 != 0 };
    let mut fields = data.splitn(4, |byte| *byte == 0);
    let mut next = || fields.next().unwrap_or_default();
    let (site, name, user_handle, last) = (next(), next(), next(), next());
    let (Ok(relying_party), Ok(username)) = (core::str::from_utf8(site), core::str::from_utf8(name)) else {
        return;
    };

    let algorithms: Vec<i64> = last.iter().map(|byte| i64::from(byte.cast_signed())).collect();
    let request = NewPasskey { relying_party, username, user_handle, algorithms: &algorithms };
    if let Ok(created) = register(&request, flags, &mut deterministic("passkey")) {
        let mut item = keyforge_testkit::note(VAULT, relying_party, "");
        item.payload = keyforge_domain::Payload::Passkey(created.passkey.clone());
        item.validate().unwrap();
        let data = &created.authenticator_data;
        assert!(created.attestation_object.windows(data.len()).any(|window| window == data));
        sign(&created.passkey, relying_party, flags).unwrap();
    }

    let stored = Passkey {
        relying_party: relying_party.into(),
        username: username.into(),
        user_handle: SecretBytes::from(user_handle),
        credential_id: user_handle.to_vec(),
        private_key: SecretBytes::from(last),
    };
    sign(&stored, relying_party, flags);
    assert!(assert(&stored, "autre.example", &[0; 32], flags).is_err() || relying_party == "autre.example");
});

/// La signature rendue au site se vérifie avec la clé publique qu'il a enregistrée.
fn sign(passkey: &Passkey, relying_party: &str, flags: Flags) -> Option<()> {
    let hash = [5; 32];
    let cose = public_key(passkey);
    let answer = assert(passkey, relying_party, &hash, flags).ok()?;
    let cose = cose.unwrap();
    // x et y sont les deux derniers éléments, chacun `étiquette (1) ‖ 0x58 0x20 ‖ 32 octets`.
    let (rest, y) = cose.split_last_chunk::<32>()?;
    let (_, x) = rest[..rest.len() - 3].split_last_chunk::<32>()?;
    let key = VerifyingKey::from_sec1_bytes(&[&[4], x.as_slice(), y].concat()).unwrap();
    let signed = [answer.authenticator_data.as_slice(), &hash].concat();
    key.verify(&signed, &Signature::from_der(&answer.signature).unwrap()).unwrap();
    Some(())
}
