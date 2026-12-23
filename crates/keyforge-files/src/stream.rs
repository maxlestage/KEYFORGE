//! Écrire et lire un flux [`keyforge_crypto::stream`] sans se soucier des blocs. Sert aux
//! fichiers confidentiels et aux sauvegardes.

use crate::{FilesError, Result};
use keyforge_crypto::stream::{CHUNK, HEADER, Opener, SEALED_CHUNK, Sealer};
use keyforge_crypto::{Context, CryptoError, SymmetricKey};
use std::io::{ErrorKind, Read, Write};
use zeroize::Zeroizing;

/// Lit jusqu'à remplir `buffer` ou atteindre la fin ; rend le nombre d'octets lus.
pub fn read_full(reader: &mut (impl Read + ?Sized), buffer: &mut [u8]) -> Result<usize> {
    let mut filled = 0usize;
    while let Some(rest) = buffer.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        let room = rest.len();
        match reader.read(rest) {
            Ok(0) => break,
            // Un lecteur fautif qui annonce plus que la place donnée ne fait pas déborder.
            Ok(read) => filled = filled.saturating_add(read.min(room)),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(filled)
}

/// Chiffre ce qu'on lui donne, au fil de l'eau, vers un [`Write`].
pub struct SealWriter<W: Write> {
    inner: W,
    sealer: Sealer,
    /// Le bloc en cours ; sa place est réservée une fois pour toutes, pour ne pas laisser
    /// de copie du clair derrière une réallocation.
    pending: Zeroizing<Vec<u8>>,
    /// Une écriture a échoué : la destination a un trou, le flux ne se termine plus.
    failed: bool,
}

impl<W: Write> SealWriter<W> {
    /// Commence un flux et écrit son en-tête. `key` ne doit servir qu'à lui.
    pub fn new(mut inner: W, key: &SymmetricKey, context: &Context) -> Result<Self> {
        let (sealer, header) = Sealer::new(key, context);
        inner.write_all(&header)?;
        Ok(SealWriter { inner, sealer, pending: Zeroizing::new(Vec::with_capacity(CHUNK)), failed: false })
    }

    /// Ajoute des octets. Une erreur est définitive : ni [`SealWriter::write`] ni
    /// [`SealWriter::finish`] ne réussiront ensuite, même si l'appelant l'a ignorée.
    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        self.refuse_after_failure()?;
        self.append(data).inspect_err(|_| self.failed = true)
    }

    fn refuse_after_failure(&self) -> Result<()> {
        if self.failed { Err(FilesError::Io(ErrorKind::BrokenPipe)) } else { Ok(()) }
    }

    fn append(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            // Un bloc plein n'est chiffré que lorsqu'on sait qu'il n'est pas le dernier.
            if self.pending.len() == CHUNK {
                let sealed = self.sealer.chunk(&self.pending, false)?;
                self.inner.write_all(&sealed)?;
                self.pending.clear();
            }
            let room = CHUNK.saturating_sub(self.pending.len()).min(data.len());
            let (head, tail) = data.split_at(room);
            self.pending.extend_from_slice(head);
            data = tail;
        }
        Ok(())
    }

    /// Écrit le dernier bloc et rend la destination. Sans cet appel, le flux est tronqué et
    /// ne s'ouvrira pas.
    pub fn finish(mut self) -> Result<W> {
        self.refuse_after_failure()?;
        let sealed = self.sealer.chunk(&self.pending, true)?;
        self.inner.write_all(&sealed)?;
        self.inner.flush()?;
        Ok(self.inner)
    }
}

/// Déchiffre un flux venu d'un [`Read`], bloc par bloc.
///
/// Chaque bloc rendu est authentique, mais le flux n'est complet que lorsque
/// [`OpenReader::next_chunk`] a rendu `None` : d'ici là, rien n'est sûr.
pub struct OpenReader<R: Read> {
    inner: R,
    opener: Opener,
    current: Vec<u8>,
    following: Vec<u8>,
    state: State,
}

impl<R: Read> OpenReader<R> {
    /// Lit l'en-tête du flux et son premier bloc, sans encore rien déchiffrer.
    pub fn new(mut inner: R, key: &SymmetricKey, context: &Context) -> Result<Self> {
        let mut header = [0u8; HEADER];
        if read_full(&mut inner, &mut header)? != HEADER {
            return Err(CryptoError::Format.into());
        }
        let opener = Opener::new(key, context, &header)?;
        let mut current = Vec::new();
        read_block(&mut inner, &mut current)?;
        Ok(OpenReader { inner, opener, current, following: Vec::new(), state: State::Reading })
    }

    /// Le bloc suivant en clair, ou `None` quand le dernier a été ouvert.
    pub fn next_chunk(&mut self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match self.state {
            State::Finished => return Ok(None),
            // Après un échec, un nouvel appel ne doit ni reprendre au bloc suivant, ni faire
            // passer un dernier bloc refusé pour une fin normale.
            State::Failed => return Err(CryptoError::Decryption.into()),
            State::Reading => self.state = State::Failed,
        }
        read_block(&mut self.inner, &mut self.following)?;
        let last = self.following.is_empty();
        let plain = self.opener.chunk(&self.current, last)?;
        core::mem::swap(&mut self.current, &mut self.following);
        self.state = if last { State::Finished } else { State::Reading };
        Ok(Some(plain))
    }

    /// Vrai une fois le dernier bloc ouvert : le flux est entier et authentique.
    pub fn is_finished(&self) -> bool {
        self.state == State::Finished
    }

    /// La source, lue jusqu'au bout si le flux est fini.
    pub fn into_inner(self) -> R {
        self.inner
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Reading,
    Finished,
    Failed,
}

fn read_block(reader: &mut impl Read, block: &mut Vec<u8>) -> Result<()> {
    block.resize(SEALED_CHUNK, 0);
    let read = read_full(reader, block)?;
    block.truncate(read);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_crypto::stream::{open_all, seal_all};

    fn context() -> Context {
        Context::new("test")
    }

    fn read_all(key: &SymmetricKey, sealed: &[u8]) -> Result<Vec<u8>> {
        let mut reader = OpenReader::new(sealed, key, &context())?;
        let mut out = Vec::new();
        while let Some(chunk) = reader.next_chunk()? {
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    #[test]
    fn meme_format_que_la_version_en_memoire() {
        let key = SymmetricKey::random();
        for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 2 * CHUNK + 9] {
            let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            let mut writer = SealWriter::new(Vec::new(), &key, &context()).unwrap();
            for part in data.chunks(10_007) {
                writer.write(part).unwrap();
            }
            let sealed = writer.finish().unwrap();
            assert_eq!(open_all(&key, &context(), &sealed).unwrap().as_slice(), data);
            assert_eq!(read_all(&key, &seal_all(&key, &context(), &data).unwrap()).unwrap(), data);
        }
    }

    #[test]
    fn un_echec_est_definitif() {
        let key = SymmetricKey::random();
        // Un premier bloc altéré, puis un dernier (et unique) bloc altéré.
        for size in [3 * CHUNK, 10] {
            let mut sealed = seal_all(&key, &context(), &vec![1; size]).unwrap();
            sealed[HEADER + 5] ^= 1;
            let mut reader = OpenReader::new(sealed.as_slice(), &key, &context()).unwrap();
            for _ in 0..3 {
                assert!(reader.next_chunk().is_err());
            }
            assert!(!reader.is_finished());
        }
    }

    /// Une écriture refusée puis acceptée (la place revient) : ignorer la première erreur ne
    /// doit pas donner un flux illisible déclaré réussi.
    #[test]
    fn une_ecriture_refusee_ne_se_termine_pas() {
        struct Full(u8);
        impl Write for Full {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.0 += 1;
                if self.0 == 2 { Err(ErrorKind::StorageFull.into()) } else { Ok(data.len()) }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut writer = SealWriter::new(Full(0), &SymmetricKey::random(), &context()).unwrap();
        assert!(writer.write(&vec![1; 2 * CHUNK]).is_err());
        assert!(writer.write(b"suite").is_err());
        assert!(writer.finish().is_err());
    }

    #[test]
    fn lecteur_interrompu_puis_menteur() {
        struct Odd(u8);
        impl Read for Odd {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => Err(ErrorKind::Interrupted.into()),
                    2 => Ok(buf.len() + 100),
                    _ => Ok(0),
                }
            }
        }
        assert_eq!(read_full(&mut Odd(0), &mut [0; 8]).unwrap(), 8);
    }
}
