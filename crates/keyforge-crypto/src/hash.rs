use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// SHA-256.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// SHA-256 au fil de l'eau.
#[derive(Clone, Default)]
pub struct Sha256Hasher(Sha256);

impl Sha256Hasher {
    /// Un calcul neuf.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute des octets.
    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    /// L'empreinte.
    pub fn finalize(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

/// Des octets en hexadécimal minuscule. Pour des empreintes : pas en temps constant.
pub fn hex(data: &[u8]) -> String {
    use core::fmt::Write;
    data.iter().fold(String::with_capacity(data.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// L'empreinte courte de Brocolis (`XXXX-XXXX-XXXX-XXXX`), à comparer de vive voix.
pub fn fingerprint(data: &[u8]) -> String {
    brocolis_proto::kdf::fingerprint(data)
}

/// Compare deux suites d'octets en temps constant (à longueur égale).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}
