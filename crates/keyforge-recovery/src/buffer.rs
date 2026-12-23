use crate::{RecoveryError, Result};
use keyforge_crypto::Sha256Hasher;
use std::io::{self, Read, Write};
use zeroize::Zeroizing;

/// Un tampon de clair, borné. Quand il grandit, l'ancienne zone est effacée : une
/// réallocation ordinaire laisserait des secrets derrière elle.
pub(crate) struct SecretBuffer {
    bytes: Zeroizing<Vec<u8>>,
}

impl SecretBuffer {
    /// Réserve au plus 64 Kio d'avance : une longueur annoncée n'est pas une promesse.
    pub(crate) fn new(expected: usize) -> Self {
        SecretBuffer { bytes: Zeroizing::new(Vec::with_capacity(expected.min(64 * 1024))) }
    }

    pub(crate) fn extend(&mut self, data: &[u8]) -> Result<()> {
        let needed = self.bytes.len().checked_add(data.len()).ok_or(RecoveryError::TooLarge("section"))?;
        if needed > self.bytes.capacity() {
            let room = needed.max(self.bytes.capacity().saturating_mul(2));
            let mut grown = Zeroizing::new(Vec::with_capacity(room));
            grown.extend_from_slice(&self.bytes);
            self.bytes = grown;
        }
        self.bytes.extend_from_slice(data);
        Ok(())
    }

    pub(crate) fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    /// Le vide pour resservir. La zone sera effacée à la destruction.
    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
    }
}

/// Compte et résume ce qui passe vers (ou depuis) `inner`.
pub(crate) struct Metered<T> {
    pub(crate) inner: T,
    pub(crate) hasher: Sha256Hasher,
    pub(crate) len: u64,
}

impl<T> Metered<T> {
    pub(crate) fn new(inner: T) -> Self {
        Metered { inner, hasher: Sha256Hasher::new(), len: 0 }
    }

    fn count(&mut self, data: &[u8]) {
        self.hasher.update(data);
        self.len = self.len.saturating_add(u64::try_from(data.len()).unwrap_or(u64::MAX));
    }
}

impl<W: Write> Write for Metered<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(data)?.min(data.len());
        self.count(data.get(..written).unwrap_or_default());
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<R: Read> Read for Metered<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?.min(buffer.len());
        self.count(buffer.get(..read).unwrap_or_default());
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tampon_qui_grandit() {
        let mut buffer = SecretBuffer::new(usize::MAX);
        let part = [7u8; 1000];
        for _ in 0..200 {
            buffer.extend(&part).unwrap();
        }
        assert_eq!(buffer.as_slice(), vec![7u8; 200_000]);
    }

    #[test]
    fn compteur() {
        let mut out = Metered::new(Vec::new());
        out.write_all(b"abc").unwrap();
        assert_eq!((out.len, out.hasher.finalize()), (3, keyforge_crypto::sha256(b"abc")));
    }
}
