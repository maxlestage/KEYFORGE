use crate::{Result, ShareError};
use brocolis_proto::KeyBundle;
use brocolis_proto::paquet::BUNDLE_LEN_PQ;
use core::fmt;

/// Un paquet de clés publiques Brocolis, dont toutes les signatures ont été vérifiées et
/// qui propose ML-KEM : KeyForge ne chiffre qu'en post-quantique.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicBundle(KeyBundle);

impl PublicBundle {
    /// Lit le texte collé ou scanné (base64). Les espaces et retours à la ligne, ajoutés
    /// par beaucoup de messageries, sont tolérés ; le texte autour aussi (le nom et
    /// l'empreinte qui accompagnent un paquet partagé), si le paquet y tient d'un seul bloc.
    /// Deux paquets dans le même texte sont refusés : rien ne dit lequel est le bon.
    pub fn parse(text: &str) -> Result<Self> {
        // Un paquet tient en 1 892 caractères : au-delà de quelques Kio, inutile de lire.
        if text.len() > 8 * BUNDLE_LEN_PQ {
            return Err(ShareError::InvalidBundle);
        }
        let mut whole = text.split_whitespace().filter(|word| word.len() == BUNDLE_LEN_PQ.div_ceil(3) * 4);
        let found = match (whole.next(), whole.next()) {
            (Some(word), None) => word.to_owned(),
            _ => text.split_whitespace().collect(),
        };
        KeyBundle::from_base64(&found).map_err(|_| ShareError::InvalidBundle).and_then(Self::new)
    }

    /// Relit les octets gardés dans un [`keyforge_domain::Contact`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        KeyBundle::from_bytes(bytes).map_err(|_| ShareError::InvalidBundle).and_then(Self::new)
    }

    pub(crate) fn new(bundle: KeyBundle) -> Result<Self> {
        if bundle.pq.is_none() { Err(ShareError::NotPostQuantum) } else { Ok(PublicBundle(bundle)) }
    }

    /// Les octets du paquet.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.to_bytes()
    }

    /// Le texte à partager (base64 ; tient dans un QR code).
    pub fn to_text(&self) -> String {
        self.0.to_base64()
    }

    /// L'empreinte de l'identité complète, à comparer de vive voix.
    pub fn fingerprint(&self) -> String {
        self.0.identity.fingerprint()
    }

    /// L'empreinte de la seule clé d'échange : la seule chose qu'un message révèle de son
    /// expéditeur (voir [`crate::Sender::exchange_fingerprint`]).
    pub fn exchange_fingerprint(&self) -> String {
        keyforge_crypto::fingerprint(&self.0.identity.dh)
    }

    /// La clé d'échange X25519 de l'identité.
    pub fn identity_key(&self) -> [u8; 32] {
        self.0.identity.dh
    }

    pub(crate) fn same_identity(&self, other: &PublicBundle) -> bool {
        self.0.identity == other.0.identity
    }

    pub(crate) fn inner(&self) -> &KeyBundle {
        &self.0
    }
}

impl fmt::Debug for PublicBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicBundle({})", self.fingerprint())
    }
}
