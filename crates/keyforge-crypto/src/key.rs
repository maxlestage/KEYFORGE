use crate::{Context, CryptoError, Random, Result, random_bytes, system_random};
use core::fmt;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// Une clé symétrique de 256 bits : effacée à la destruction, masquée par `Debug`.
#[derive(Clone)]
pub struct SymmetricKey(Zeroizing<[u8; 32]>);

impl SymmetricKey {
    /// Une clé neuve, tirée du hasard du système.
    pub fn random() -> Self {
        Self::generate(&mut system_random())
    }

    /// Une clé neuve, tirée de `rng`.
    pub fn generate(rng: &mut (impl Random + ?Sized)) -> Self {
        SymmetricKey(Zeroizing::new(random_bytes(rng)))
    }

    /// Relit 32 octets.
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut key = Zeroizing::new([0u8; 32]);
        if bytes.len() != key.len() {
            return Err(CryptoError::InvalidKey);
        }
        key.copy_from_slice(bytes);
        Ok(SymmetricKey(key))
    }

    /// Les octets, à n'emprunter que le temps d'un usage.
    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }

    /// Une sous-clé pour un usage précis (HKDF-SHA-256, contexte en `info`).
    pub fn derive(&self, context: &Context) -> Result<Self> {
        let salt = [0u8; 32];
        let bytes =
            Zeroizing::new(brocolis_proto::kdf::hkdf_sha256(&salt, self.expose(), context.as_bytes(), 32)?);
        Self::from_slice(&bytes)
    }
}

impl From<Zeroizing<[u8; 32]>> for SymmetricKey {
    fn from(bytes: Zeroizing<[u8; 32]>) -> Self {
        SymmetricKey(bytes)
    }
}

impl PartialEq for SymmetricKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_slice().ct_eq(other.0.as_slice()).into()
    }
}

impl Eq for SymmetricKey {}

impl fmt::Debug for SymmetricKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SymmetricKey([secret])")
    }
}
