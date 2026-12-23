use crate::{Context, CryptoError, Result, SymmetricKey, random_bytes, system_random};
use brocolis_proto::remplissage::{pad, unpad};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

/// La version du sceau, premier octet de chaque chiffré.
const VERSION: u8 = 0x01;
const NONCE: usize = 24;
const TAG: usize = 16;

/// Ce qu'un sceau ajoute à un clair déjà rempli : version, nonce, étiquette.
pub const SEAL_OVERHEAD: usize = 1 + NONCE + TAG;

/// Chiffre et authentifie : `0x01 ‖ nonce (24) ‖ XChaCha20-Poly1305(rempli) ‖ étiquette`.
///
/// Le clair est rempli par blocs de 160 octets (comme Brocolis) : la taille d'un mot de
/// passe ne se lit pas dans la base. Le nonce de 192 bits est aléatoire : aucun compteur
/// à garder, aucune collision à craindre.
pub fn seal(key: &SymmetricKey, context: &Context, plaintext: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE] = random_bytes(&mut system_random());
    let padded = pad(plaintext);
    let sealed = cipher(key)
        .encrypt(&XNonce::from(nonce), Payload { msg: &padded, aad: context.as_bytes() })
        .map_err(|_| CryptoError::TooLarge)?;
    let mut out = Vec::with_capacity(1 + NONCE + sealed.len());
    out.push(VERSION);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Ouvre un chiffré de [`seal`], fait avec la même clé et le même contexte.
pub fn open(key: &SymmetricKey, context: &Context, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let (&version, rest) = sealed.split_first().ok_or(CryptoError::Format)?;
    if version != VERSION {
        return Err(CryptoError::UnsupportedVersion);
    }
    let (nonce, body) = rest.split_first_chunk::<NONCE>().ok_or(CryptoError::Format)?;
    let padded = Zeroizing::new(
        cipher(key)
            .decrypt(&XNonce::from(*nonce), Payload { msg: body, aad: context.as_bytes() })
            .map_err(|_| CryptoError::Decryption)?,
    );
    Ok(Zeroizing::new(unpad(&padded)?.to_vec()))
}

/// Enveloppe une clé par une autre.
pub fn wrap_key(wrapping: &SymmetricKey, context: &Context, key: &SymmetricKey) -> Result<Vec<u8>> {
    seal(wrapping, context, key.expose())
}

/// Rouvre une clé enveloppée par [`wrap_key`].
pub fn unwrap_key(wrapping: &SymmetricKey, context: &Context, wrapped: &[u8]) -> Result<SymmetricKey> {
    SymmetricKey::from_slice(&open(wrapping, context, wrapped)?)
}

fn cipher(key: &SymmetricKey) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.expose().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn context() -> Context {
        Context::new("record").with(b"id")
    }

    #[test]
    fn mauvaise_cle_contexte_ou_version() {
        let key = SymmetricKey::random();
        let sealed = seal(&key, &context(), b"secret").unwrap();
        assert_eq!(open(&key, &context(), &sealed).unwrap().as_slice(), b"secret");
        assert_eq!(open(&SymmetricKey::random(), &context(), &sealed), Err(CryptoError::Decryption));
        assert_eq!(open(&key, &Context::new("record").with(b"ID"), &sealed), Err(CryptoError::Decryption));
        let mut newer = sealed.clone();
        newer[0] = 2;
        assert_eq!(open(&key, &context(), &newer), Err(CryptoError::UnsupportedVersion));
    }

    #[test]
    fn chaque_octet_est_authentifie() {
        let key = SymmetricKey::random();
        let sealed = seal(&key, &context(), b"x").unwrap();
        for i in 0..sealed.len() {
            let mut altered = sealed.clone();
            altered[i] ^= 1;
            assert!(open(&key, &context(), &altered).is_err(), "octet {i}");
            assert!(open(&key, &context(), &sealed[..i]).is_err(), "tronqué à {i}");
        }
    }

    #[test]
    fn la_taille_ne_trahit_pas_un_mot_de_passe() {
        let key = SymmetricKey::random();
        let len = |n: usize| seal(&key, &context(), &vec![b'a'; n]).unwrap().len();
        assert_eq!(len(4), len(128));
    }

    #[test]
    fn contextes_sans_ambiguite() {
        assert_ne!(Context::new("a").with(b"bc"), Context::new("a").with(b"b").with(b"c"));
        assert_ne!(Context::new("ab"), Context::new("a").with(b"b"));
    }

    #[test]
    fn cle_enveloppee_et_derivee() {
        let (kek, key) = (SymmetricKey::random(), SymmetricKey::random());
        let wrapped = wrap_key(&kek, &context(), &key).unwrap();
        assert_eq!(unwrap_key(&kek, &context(), &wrapped).unwrap(), key);
        assert_ne!(key.derive(&Context::new("a")).unwrap(), key.derive(&Context::new("b")).unwrap());
    }

    proptest! {
        #[test]
        fn aller_retour(data in proptest::collection::vec(any::<u8>(), 0..2000)) {
            let key = SymmetricKey::random();
            let sealed = seal(&key, &context(), &data).unwrap();
            let opened = open(&key, &context(), &sealed).unwrap();
            prop_assert_eq!(opened.as_slice(), data.as_slice());
        }

        #[test]
        fn entree_hostile_sans_panique(data in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = open(&SymmetricKey::random(), &context(), &data);
        }
    }
}
