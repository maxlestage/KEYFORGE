use crate::body::Lines;
use crate::{Result, ShareError};
use keyforge_crypto::stream::{CHUNK, HEADER, Opener, SEALED_CHUNK, Sealer};
use keyforge_crypto::{Context, Sha256Hasher, SymmetricKey, hex};
use keyforge_domain::{DomainError, Id, Limits, SecretBytes};
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use zeroize::Zeroizing;

/// La magie des fichiers chiffrés de KeyForge (contrat, section 5).
const MAGIC: &[u8; 4] = b"KFB1";

/// Ce qu'un message dit d'un fichier : de quoi l'ouvrir et le vérifier.
///
/// Le fichier chiffré voyage à part, par n'importe quel canal. Il est lié au message : seule
/// cette clé l'ouvre, avec cet identifiant, et le résultat doit avoir cette taille et cette
/// empreinte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFile {
    /// L'identifiant du fichier chiffré. Il est choisi par l'expéditeur : ne jamais s'en
    /// servir comme identifiant local, un fichier existant pourrait être visé.
    pub blob: Id,
    /// Sa clé, propre à cet envoi.
    pub key: SecretBytes,
    /// Le nom d'origine.
    pub file_name: String,
    /// Le type MIME.
    pub mime: String,
    /// La taille en clair, en octets.
    pub size: u64,
    /// L'empreinte SHA-256 du clair, en hexadécimal.
    pub sha256: String,
}

impl SharedFile {
    /// Vérifie les règles métier.
    pub fn validate(&self) -> Result<()> {
        if self.file_name.trim().is_empty() {
            return Err(DomainError::Missing("nom du fichier").into());
        }
        if self.file_name.len() > Limits::NAME {
            return Err(DomainError::TooLong("nom du fichier").into());
        }
        if self.mime.len() > Limits::NAME {
            return Err(DomainError::TooLong("type du fichier").into());
        }
        if self.key.len() != 32 {
            return Err(DomainError::Invalid("clé du fichier").into());
        }
        let hex_ok = self.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if self.sha256.len() != 64 || !hex_ok {
            return Err(DomainError::Invalid("empreinte du fichier").into());
        }
        Ok(())
    }

    /// Le nom proposé pour le fichier chiffré : il ne dit rien du contenu.
    pub fn blob_name(&self) -> String {
        format!("{}.kfb", self.blob)
    }

    pub(crate) fn received(mut self) -> Result<Self> {
        self.file_name = safe_name(&self.file_name);
        self.validate().map_err(|_| ShareError::InvalidContent)?;
        Ok(self)
    }

    pub(crate) fn readable(&self) -> Zeroizing<String> {
        let mut out = Lines::new();
        out.line("Fichier partagé depuis KeyForge", &self.file_name);
        out.line("Taille", &format!("{} octets", self.size));
        out.line("Pour l'ouvrir", "KeyForge et le fichier chiffré joint sont nécessaires.");
        out.text
    }
}

/// Un nom reçu ne doit ni sortir d'un dossier, ni tromper l'œil : séparateurs, caractères
/// de contrôle ou invisibles et inversions de sens d'écriture (« fdp.exe » affiché « exe.pdf ») sont
/// remplacés.
fn safe_name(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '_',
            '\u{061C}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}' => '_',
            '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if clean.bytes().all(|b| b == b'.') { clean.replace('.', "_") } else { clean }
}

/// Chiffre un fichier pour l'envoyer : une clé et un identifiant neufs, jamais ceux du
/// coffre. Rend la description à mettre dans un [`crate::Body::File`]. La mémoire utilisée
/// ne dépend pas de la taille.
pub fn seal_file(
    mut reader: impl Read,
    mut writer: impl Write,
    file_name: &str,
    mime: &str,
) -> Result<SharedFile> {
    let key = SymmetricKey::random();
    let mut file = SharedFile {
        blob: Id::random(),
        key: SecretBytes::from(key.expose().as_slice()),
        file_name: file_name.to_owned(),
        mime: mime.to_owned(),
        size: 0,
        sha256: "0".repeat(64),
    };
    // Avant de lire quoi que ce soit : un nom refusé ne doit pas coûter un chiffrement.
    file.validate()?;
    let (mut sealer, header) = Sealer::new(&key, &context(file.blob));
    writer.write_all(MAGIC)?;
    writer.write_all(&header)?;
    let mut hasher = Sha256Hasher::new();
    each_chunk(&mut reader, CHUNK, |chunk, last| {
        file.size = file.size.checked_add(chunk.len() as u64).ok_or(ShareError::TooLarge)?;
        hasher.update(chunk);
        Ok(writer.write_all(&sealer.chunk(chunk, last)?)?)
    })?;
    writer.flush()?;
    file.sha256 = hex(&hasher.finalize());
    Ok(file)
}

/// Déchiffre un fichier reçu et vérifie qu'il est bien celui du message.
///
/// `writer` reçoit le clair au fur et à mesure : en cas d'erreur, l'appelant **efface** ce
/// qui a été écrit. Rien n'est bon tant que cette fonction n'a pas rendu `Ok`.
pub fn open_file(file: &SharedFile, mut reader: impl Read, mut writer: impl Write) -> Result<()> {
    file.validate()?;
    let key = SymmetricKey::from_slice(file.key.expose())?;
    let mut magic = [0u8; MAGIC.len()];
    let mut header = [0u8; HEADER];
    read_exact(&mut reader, &mut magic)?;
    read_exact(&mut reader, &mut header)?;
    if &magic != MAGIC {
        return Err(ShareError::FileMismatch);
    }
    let mut opener = Opener::new(&key, &context(file.blob), &header)?;
    let mut hasher = Sha256Hasher::new();
    let mut remaining = file.size;
    each_chunk(&mut reader, SEALED_CHUNK, |chunk, last| {
        let clear = opener.chunk(chunk, last)?;
        remaining = remaining.checked_sub(clear.len() as u64).ok_or(ShareError::FileMismatch)?;
        hasher.update(&clear);
        Ok(writer.write_all(&clear)?)
    })?;
    writer.flush()?;
    if remaining != 0 || hex(&hasher.finalize()) != file.sha256 {
        return Err(ShareError::FileMismatch);
    }
    Ok(())
}

/// Le même contexte que les fichiers du coffre : un seul format de fichier chiffré.
fn context(blob: Id) -> Context {
    Context::new("file").with(blob.as_bytes())
}

/// Donne chaque bloc de `size` octets, en signalant le dernier. Il faut lire un bloc
/// d'avance pour le savoir.
fn each_chunk(
    reader: &mut impl Read,
    size: usize,
    mut each: impl FnMut(&[u8], bool) -> Result<()>,
) -> Result<()> {
    let mut current = Zeroizing::new(vec![0u8; size]);
    let mut next = Zeroizing::new(vec![0u8; size]);
    let mut filled = fill(reader, &mut current)?;
    loop {
        let following = if filled == size { fill(reader, &mut next)? } else { 0 };
        let last = following == 0;
        each(current.get(..filled).unwrap_or_default(), last)?;
        if last {
            return Ok(());
        }
        core::mem::swap(&mut current, &mut next);
        filled = following;
    }
}

/// Remplit le tampon autant que possible ; rend le nombre d'octets lus.
fn fill(reader: &mut impl Read, buffer: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while let Some(rest) = buffer.get_mut(filled..).filter(|r| !r.is_empty()) {
        match reader.read(rest) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(filled)
}

fn read_exact(reader: &mut impl Read, buffer: &mut [u8]) -> Result<()> {
    if fill(reader, buffer)? == buffer.len() { Ok(()) } else { Err(ShareError::FileMismatch) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_crypto::stream::open_all;

    fn seal(data: &[u8]) -> (SharedFile, Vec<u8>) {
        let mut blob = Vec::new();
        let file = seal_file(data, &mut blob, "plan.pdf", "application/pdf").unwrap();
        (file, blob)
    }

    fn open(file: &SharedFile, blob: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        open_file(file, blob, &mut out).map(|()| out)
    }

    /// Un lecteur qui rend ses octets un par un, comme un flux lent.
    struct Slow<'a>(&'a [u8]);

    impl Read for Slow<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let end = buffer.len().min(1);
            self.0.read(&mut buffer[..end])
        }
    }

    #[test]
    fn tailles_limites() {
        for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK] {
            let data: Vec<u8> = (0..size).map(|i| i as u8).collect();
            let (file, blob) = seal(&data);
            assert_eq!(file.size, size as u64);
            assert_eq!(open(&file, &blob).unwrap(), data, "{size}");
            // Le format est celui de la section 5 du contrat.
            let key = SymmetricKey::from_slice(file.key.expose()).unwrap();
            let clear = open_all(&key, &context(file.blob), blob.strip_prefix(b"KFB1").unwrap()).unwrap();
            assert_eq!(clear.as_slice(), data);
        }
    }

    #[test]
    fn lecture_par_petits_morceaux() {
        let data = vec![5u8; CHUNK + 3];
        let mut blob = Vec::new();
        let file = seal_file(Slow(&data), &mut blob, "a", "").unwrap();
        let mut out = Vec::new();
        open_file(&file, Slow(&blob), &mut out).unwrap();
        assert_eq!(out, data);
    }

    #[test]
    fn autre_fichier_tronque_ou_altere() {
        let (file, blob) = seal(b"bonjour");
        let (other, _) = seal(b"bonjour");
        assert_eq!(open(&other, &blob), Err(ShareError::FileMismatch));
        for i in 0..blob.len() {
            assert_eq!(open(&file, &blob[..i]), Err(ShareError::FileMismatch), "tronqué à {i}");
            let mut bad = blob.clone();
            bad[i] ^= 1;
            assert_eq!(open(&file, &bad), Err(ShareError::FileMismatch), "octet {i}");
        }
        // Une description qui ment sur la taille, l'empreinte ou l'identifiant.
        for bad in [
            SharedFile { size: 3, ..file.clone() },
            SharedFile { size: 700, ..file.clone() },
            SharedFile { sha256: "0".repeat(64), ..file.clone() },
            SharedFile { blob: Id::random(), ..file.clone() },
        ] {
            assert_eq!(open(&bad, &blob), Err(ShareError::FileMismatch));
        }
    }

    #[test]
    fn descriptions_refusees() {
        let (file, _) = seal(b"x");
        assert!(file.validate().is_ok());
        for bad in [
            SharedFile { file_name: " ".into(), ..file.clone() },
            SharedFile { file_name: "a".repeat(Limits::NAME + 1), ..file.clone() },
            SharedFile { mime: "a".repeat(Limits::NAME + 1), ..file.clone() },
            SharedFile { key: SecretBytes::new(vec![0; 31]), ..file.clone() },
            SharedFile { sha256: "A".repeat(64), ..file.clone() },
            SharedFile { sha256: "é".repeat(32), ..file.clone() },
        ] {
            assert!(bad.validate().is_err());
            assert_eq!(bad.received(), Err(ShareError::InvalidContent));
        }
        assert!(seal_file(&b"x"[..], &mut Vec::new(), "", "").is_err());
    }

    #[test]
    fn noms_hostiles() {
        for (name, expected) in [
            ("../../etc/passwd", ".._.._etc_passwd"),
            ("..", "__"),
            ("photo\u{202E}gpj.exe", "photo_gpj.exe"),
            ("a\0b\nc", "a_b_c"),
            ("a\u{061C}b\u{2028}c\u{200B}d", "a_b_c_d"),
            ("Été 2027.pdf", "Été 2027.pdf"),
        ] {
            assert_eq!(safe_name(name), expected);
        }
    }

    #[test]
    fn erreurs_d_entree_sortie() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(ErrorKind::PermissionDenied.into())
            }
        }
        let result = seal_file(Broken, &mut Vec::new(), "a", "");
        assert_eq!(result, Err(ShareError::Io(ErrorKind::PermissionDenied)));
    }
}
