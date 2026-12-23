//! L'adaptateur Brocolis 🥦 : les formats que KeyForge partage avec les apps Brocolis.
//! Rien n'est réimplémenté : tout est délégué à `brocolis-proto`.
//!
//! - `[[BROCOLIS-CLE:v2:…]]` : une clé protégée par une phrase (Argon2id, AES-256-GCM) ;
//!   la v1 (PBKDF2) se lit encore ;
//! - `[[BROCOLIS:v4:…]]` à clé partagée : un texte scellé par une clé de 256 bits ; c'est
//!   l'ancien format du coffre et de la sauvegarde ;
//! - `[[BROCOLIS:v1:…]]` : les premières sauvegardes, en lecture seule.

use crate::{CryptoError, Result, SymmetricKey, system_random};
use brocolis_proto::cle_protegee::{self, Argon2Params};
use brocolis_proto::{Content, ReplayGuard, Session4, Token4, jeton_v4, jetons};
use zeroize::Zeroizing;

pub use brocolis_proto::cle_protegee::PHRASE_MIN;

/// Le coût d'une phrase secrète (Argon2id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cost {
    /// 64 Mio, 3 passes : le défaut de Brocolis.
    #[default]
    Standard,
    /// 256 Mio, 4 passes : pour une sauvegarde gardée longtemps.
    High,
    /// Le minimum accepté par Brocolis. Pour les tests.
    Minimum,
}

impl Cost {
    fn params(self) -> Argon2Params {
        match self {
            Cost::Standard => Argon2Params::DEFAULT,
            Cost::High => Argon2Params { m_kib: 256 * 1024, t: 4, p: 1 },
            Cost::Minimum => Argon2Params::MINIMUM,
        }
    }
}

/// Protège une clé par une phrase : `[[BROCOLIS-CLE:v2:…]]`.
pub fn protect_key(key: &SymmetricKey, phrase: &str, cost: Cost) -> Result<String> {
    let mut rng = system_random();
    let (salt, nonce) = (crate::random_bytes(&mut rng), crate::random_bytes(&mut rng));
    Ok(cle_protegee::protect_key_v2_with(key.expose(), phrase, cost.params(), &salt, &nonce)?)
}

/// Rouvre une clé protégée (v2, ou v1 en lecture).
pub fn unprotect_key(text: &str, phrase: &str) -> Result<SymmetricKey> {
    Ok(cle_protegee::unprotect_key(text, phrase)?.into())
}

/// Vrai si le texte contient une clé protégée.
pub fn has_protected_key(text: &str) -> bool {
    cle_protegee::has_protected_key(text)
}

/// La mémoire (Kio) et les passes d'une clé protégée v2, déjà vérifiées contre les bornes.
pub fn protected_key_cost(text: &str) -> Result<(u32, u32)> {
    let params = cle_protegee::v2_params(text)?;
    Ok((params.m_kib, params.t.into()))
}

/// Vrai si le texte contient un message v4.
pub fn has_v4_token(text: &str) -> bool {
    text.contains(jeton_v4::HEAD)
}

/// Scelle un texte par une clé partagée : le premier message d'une session v4
/// (`[[BROCOLIS:v4:…]]`). 200 Kio au plus.
pub fn seal_text(key: &SymmetricKey, text: &str) -> Result<String> {
    Ok(Session4::initiate_psk(key.expose(), &mut system_random())?.encrypt(text)?)
}

/// Ouvre un texte de [`seal_text`]. Pour des données au repos : le rejeu n'y a pas de sens
/// (relire son coffre deux fois est normal). Un message reçu passe par `keyforge-share`.
pub fn open_text(key: &SymmetricKey, text: &str) -> Result<Zeroizing<String>> {
    let token = Token4::decode(text)?;
    let keys = Zeroizing::new([*key.expose()]);
    let (_, content) =
        Session4::accept_psk(keys.as_slice(), &token, &mut ReplayGuard::default(), 0, &mut system_random())
            .map_err(|error| match CryptoError::from(error) {
            // Aucune session n'ouvre l'en-tête : la clé n'est pas la bonne.
            CryptoError::UnknownRecipient => CryptoError::Decryption,
            other => other,
        })?;
    match content {
        Content::Text(text) => Ok(Zeroizing::new(text)),
        Content::Distribution(_) => Err(CryptoError::Format),
    }
}

/// Ouvre un ancien jeton `[[BROCOLIS:v1:…]]`.
pub fn open_legacy_text(key: &SymmetricKey, text: &str) -> Result<Zeroizing<String>> {
    let start = text.find("[[BROCOLIS:v1:").ok_or(CryptoError::Format)?;
    let token = text.get(start..).ok_or(CryptoError::Format)?;
    let end = token.find("]]").ok_or(CryptoError::Format)?;
    let token = token.get(..end + 2).ok_or(CryptoError::Format)?;
    let keys = Zeroizing::new([*key.expose()]);
    let opened = jetons::open(token, keys.as_slice());
    if opened.opened == 0 {
        return Err(CryptoError::Decryption);
    }
    Ok(Zeroizing::new(opened.text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le vecteur v1 commun à toutes les implémentations de Brocolis.
    const CLE_V1: &str = "[[BROCOLIS-CLE:v1:ERERERERERERERERERERESIiIiIiIiIiIiIiIsq57j18BXkqq/4VdIw82nQqzrax9Cfn2mfUJjWH8l327NAf2rWaSYCJh3BfGH4eWA==]]";

    #[test]
    fn cle_protegee_v2() {
        let key = SymmetricKey::random();
        let text = protect_key(&key, "une phrase solide", Cost::Minimum).unwrap();
        assert!(text.starts_with("[[BROCOLIS-CLE:v2:"));
        assert_eq!(protected_key_cost(&text).unwrap(), (19_456, 2));
        assert_eq!(unprotect_key(&text, "une phrase solide").unwrap(), key);
        assert_eq!(unprotect_key(&text, "une autre phrase"), Err(CryptoError::Decryption));
        assert_eq!(protect_key(&key, "court", Cost::Minimum), Err(CryptoError::WeakPassphrase));
    }

    #[test]
    fn cle_protegee_v1_reconnue() {
        assert!(has_protected_key(CLE_V1));
        assert_eq!(unprotect_key(CLE_V1, "pas la bonne"), Err(CryptoError::Decryption));
    }

    #[test]
    fn texte_scelle_v4() {
        let key = SymmetricKey::random();
        let sealed = seal_text(&key, "Salut 🥦").unwrap();
        assert!(has_v4_token(&sealed));
        assert_eq!(open_text(&key, &sealed).unwrap().as_str(), "Salut 🥦");
        assert_eq!(open_text(&SymmetricKey::random(), &sealed), Err(CryptoError::Decryption));
        assert_eq!(open_text(&key, "[[BROCOLIS:v9:AAAA]]"), Err(CryptoError::Format));
        assert!(seal_text(&key, &"a".repeat(300 * 1024)).is_err());
    }

    #[test]
    fn jeton_v1_en_lecture() {
        let key = SymmetricKey::random();
        let sealed =
            brocolis_proto::kdf::aes_gcm_seal(key.expose(), &[3; 12], &[], "vieux".as_bytes()).unwrap();
        use base64::Engine;
        let body = base64::engine::general_purpose::STANDARD.encode([&[3u8; 12][..], &sealed].concat());
        let text = format!("avant [[BROCOLIS:v1:{body}]] après");
        assert_eq!(open_legacy_text(&key, &text).unwrap().as_str(), "vieux");
        assert_eq!(open_legacy_text(&SymmetricKey::random(), &text), Err(CryptoError::Decryption));
    }
}
