//! Le chiffrement de données volumineuses, bloc par bloc (construction STREAM) : chaque
//! bloc est authentifié, numéroté, et le dernier est marqué. Un bloc retiré, ajouté,
//! déplacé ou une fin tronquée se voient ; la mémoire utilisée ne dépend pas de la taille.
//!
//! En-tête : `0x01 ‖ préfixe de nonce (19)`. Nonce d'un bloc : `préfixe ‖ numéro (u32 BE) ‖
//! dernier (0 ou 1)`. Une clé ne sert qu'à un seul flux.

use crate::{Context, CryptoError, Result, SymmetricKey, random_bytes, system_random};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

const VERSION: u8 = 0x01;
const PREFIX: usize = 19;

/// La taille d'un bloc en clair (tous, sauf le dernier).
pub const CHUNK: usize = 64 * 1024;
/// La taille d'un bloc chiffré (tous, sauf le dernier).
pub const SEALED_CHUNK: usize = CHUNK + 16;
/// La taille de l'en-tête.
pub const HEADER: usize = 1 + PREFIX;

struct Blocks {
    cipher: XChaCha20Poly1305,
    prefix: [u8; PREFIX],
    aad: Vec<u8>,
    counter: u32,
    finished: bool,
}

impl Blocks {
    fn new(key: &SymmetricKey, context: &Context, prefix: [u8; PREFIX]) -> Self {
        Blocks {
            cipher: XChaCha20Poly1305::new(key.expose().into()),
            prefix,
            aad: context.as_bytes().to_vec(),
            counter: 0,
            finished: false,
        }
    }

    fn next_nonce(&mut self, last: bool) -> Result<XNonce> {
        if self.finished {
            return Err(CryptoError::Format);
        }
        let mut nonce = [0u8; 24];
        for (to, from) in nonce
            .iter_mut()
            .zip(self.prefix.iter().chain(self.counter.to_be_bytes().iter()).chain([u8::from(last)].iter()))
        {
            *to = *from;
        }
        self.counter = self.counter.checked_add(1).ok_or(CryptoError::TooLarge)?;
        self.finished = last;
        Ok(XNonce::from(nonce))
    }
}

/// Chiffre un flux.
pub struct Sealer(Blocks);

impl Sealer {
    /// Un flux neuf et son en-tête, à écrire en premier. `key` ne doit servir qu'à lui.
    pub fn new(key: &SymmetricKey, context: &Context) -> (Self, [u8; HEADER]) {
        let prefix: [u8; PREFIX] = random_bytes(&mut system_random());
        let mut header = [VERSION; HEADER];
        for (to, from) in header.iter_mut().skip(1).zip(prefix) {
            *to = from;
        }
        (Sealer(Blocks::new(key, context, prefix)), header)
    }

    /// Chiffre le bloc suivant : exactement [`CHUNK`] octets, sauf le dernier (`last`),
    /// qui peut être plus court ou vide.
    pub fn chunk(&mut self, plaintext: &[u8], last: bool) -> Result<Vec<u8>> {
        if plaintext.len() > CHUNK || (!last && plaintext.len() != CHUNK) {
            return Err(CryptoError::Format);
        }
        let nonce = self.0.next_nonce(last)?;
        self.0
            .cipher
            .encrypt(&nonce, Payload { msg: plaintext, aad: &self.0.aad })
            .map_err(|_| CryptoError::TooLarge)
    }
}

/// Déchiffre un flux.
pub struct Opener {
    blocks: Blocks,
    /// Le dernier bloc a été ouvert et authentifié.
    complete: bool,
}

impl Opener {
    /// Reprend un flux à partir de son en-tête.
    pub fn new(key: &SymmetricKey, context: &Context, header: &[u8]) -> Result<Self> {
        let (&version, prefix) = header.split_first().ok_or(CryptoError::Format)?;
        if version != VERSION {
            return Err(CryptoError::UnsupportedVersion);
        }
        let prefix = prefix.try_into().map_err(|_| CryptoError::Format)?;
        Ok(Opener { blocks: Blocks::new(key, context, prefix), complete: false })
    }

    /// Déchiffre le bloc suivant. `last` : c'est la fin du fichier ; un flux tronqué
    /// échoue ici. Rien ne doit être tenu pour bon avant que le dernier bloc ait été ouvert.
    pub fn chunk(&mut self, sealed: &[u8], last: bool) -> Result<Zeroizing<Vec<u8>>> {
        if sealed.len() > SEALED_CHUNK || (!last && sealed.len() != SEALED_CHUNK) {
            return Err(CryptoError::Format);
        }
        let nonce = self.blocks.next_nonce(last)?;
        let opened = self
            .blocks
            .cipher
            .decrypt(&nonce, Payload { msg: sealed, aad: &self.blocks.aad })
            .map(Zeroizing::new)
            .map_err(|_| CryptoError::Decryption)?;
        self.complete = last;
        Ok(opened)
    }

    /// Vrai une fois le dernier bloc ouvert et authentifié.
    pub fn is_finished(&self) -> bool {
        self.complete
    }
}

/// Chiffre des données déjà en mémoire : en-tête puis blocs.
pub fn seal_all(key: &SymmetricKey, context: &Context, data: &[u8]) -> Result<Vec<u8>> {
    let (mut sealer, header) = Sealer::new(key, context);
    let mut out = Vec::with_capacity(HEADER + data.len() + 16 * (data.len() / CHUNK + 1));
    out.extend_from_slice(&header);
    let mut rest = data;
    while rest.len() > CHUNK {
        let (head, tail) = rest.split_at(CHUNK);
        out.extend_from_slice(&sealer.chunk(head, false)?);
        rest = tail;
    }
    out.extend_from_slice(&sealer.chunk(rest, true)?);
    Ok(out)
}

/// Déchiffre des données de [`seal_all`].
pub fn open_all(key: &SymmetricKey, context: &Context, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let (header, mut rest) = sealed.split_at_checked(HEADER).ok_or(CryptoError::Format)?;
    let mut opener = Opener::new(key, context, header)?;
    let mut out = Zeroizing::new(Vec::with_capacity(rest.len()));
    while rest.len() > SEALED_CHUNK {
        let (head, tail) = rest.split_at(SEALED_CHUNK);
        out.extend_from_slice(&opener.chunk(head, false)?);
        rest = tail;
    }
    out.extend_from_slice(&opener.chunk(rest, true)?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context::new("file")
    }

    #[test]
    fn toutes_les_tailles_limites() {
        let key = SymmetricKey::random();
        for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 2 * CHUNK + 7] {
            let data: Vec<u8> = (0..size).map(|i| i as u8).collect();
            let sealed = seal_all(&key, &context(), &data).unwrap();
            assert_eq!(open_all(&key, &context(), &sealed).unwrap().as_slice(), data, "{size}");
        }
    }

    #[test]
    fn un_dernier_bloc_refuse_ne_finit_pas_le_flux() {
        let key = SymmetricKey::random();
        let sealed = seal_all(&key, &context(), b"fin").unwrap();
        let (header, block) = sealed.split_at(HEADER);
        let mut altered = block.to_vec();
        altered[0] ^= 1;
        let mut opener = Opener::new(&key, &context(), header).unwrap();
        assert!(opener.chunk(&altered, true).is_err());
        assert!(!opener.is_finished());
        let mut opener = Opener::new(&key, &context(), header).unwrap();
        opener.chunk(block, true).unwrap();
        assert!(opener.is_finished());
    }

    #[test]
    fn troncature_permutation_et_ajout_refuses() {
        let key = SymmetricKey::random();
        let sealed = seal_all(&key, &context(), &vec![7u8; 3 * CHUNK]).unwrap();
        let bad = |data: &[u8]| assert!(open_all(&key, &context(), data).is_err());
        bad(&sealed[..HEADER + SEALED_CHUNK]); // fin retirée à une frontière de bloc
        bad(&sealed[..sealed.len() - 1]);
        bad(&sealed[..HEADER]);
        let mut swapped = sealed.clone();
        let (first, second) = swapped[HEADER..].split_at_mut(SEALED_CHUNK);
        first.swap_with_slice(&mut second[..SEALED_CHUNK]);
        bad(&swapped);
        bad(&[sealed.as_slice(), &sealed[HEADER..]].concat());
        assert!(open_all(&key, &Context::new("autre"), &sealed).is_err());
    }

    #[test]
    fn blocs_mal_utilises() {
        let (mut sealer, _) = Sealer::new(&SymmetricKey::random(), &context());
        assert!(sealer.chunk(b"court", false).is_err());
        sealer.chunk(b"fin", true).unwrap();
        assert!(sealer.chunk(b"trop tard", true).is_err());
    }
}
