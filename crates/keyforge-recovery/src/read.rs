use crate::backup::{Backup, FileEntry, count};
use crate::buffer::{Metered, SecretBuffer};
use crate::format::{
    CONTACTS, END, FILES, Header, IDENTITIES, ITEMS, KEYS, MAGIC, MANIFEST, MAX_HEADER, MAX_MANIFEST,
    MAX_NAME, MAX_SETTINGS, Manifest, PROJECTS, REVISIONS, SCHEMA, SETTINGS, SectionDigest, VAULTS, VERSION,
    file_section,
};
use crate::records::{Budget, Lists, read_array};
use crate::staging::Staging;
use crate::{Preview, RecoveryError, Result, Settings};
use keyforge_crypto::brocolis::{protected_key_cost, unprotect_key};
use keyforge_crypto::{Context, CryptoError, Sha256Hasher, SymmetricKey, constant_time_eq, hex, sha256};
use keyforge_domain::{BackupMode, FileRecord, Id, Item, Millis, SecretBytes, Vault};
use keyforge_files::stream::{OpenReader, read_full};
use keyforge_files::{BlobStore, NewFile};
use serde::de::DeserializeOwned;
use std::io::Read;
use std::path::Path;
use zeroize::Zeroizing;

/// La mémoire et les passes acceptées pour dériver la clé : le coût le plus élevé que
/// KeyForge écrit. Un fichier qui demande 1 Gio ferait tuer l'app par le système.
const MAX_MEMORY_KIB: u32 = 256 * 1024;
const MAX_PASSES: u32 = 8;

/// Une sauvegarde entièrement lue et vérifiée.
///
/// Ses fichiers attendent dans un dossier temporaire, chiffrés sous des clés neuves ; ils
/// disparaissent avec cette valeur.
pub struct VerifiedBackup {
    manifest: Manifest,
    backup: Backup,
    preview: Preview,
    staging: Option<Staging>,
}

impl VerifiedBackup {
    /// Une ancienne sauvegarde de KeyForge 1, dont `keyforge-formats` a déjà converti les
    /// entrées. Elles vont toutes dans `vault`. Elle se restaure comme les autres ; en mode
    /// « sélectif », car elle ne connaît que des entrées : remplacer le coffre par elle
    /// n'effacera rien de ce qu'elle ignore.
    pub fn from_legacy(vault: Vault, mut items: Vec<Item>, created_at: Millis) -> Result<Self> {
        items.iter_mut().for_each(|item| item.vault = vault.id);
        let backup = Backup { vaults: vec![vault], items, ..Backup::default() };
        backup.validate()?;
        let manifest = Manifest {
            id: Id::random(),
            created_at,
            mode: BackupMode::Selective,
            schema: SCHEMA,
            sections: Vec::new(),
        };
        let preview = Preview::new(&manifest, &backup, 0, String::new());
        Ok(VerifiedBackup { manifest, backup, preview, staging: None })
    }

    /// Ce qu'elle contient, sans secret.
    pub fn preview(&self) -> &Preview {
        &self.preview
    }

    /// Son manifeste. Vide de sections pour une ancienne sauvegarde.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Son contenu. La clé des fichiers est celle de leur exemplaire temporaire.
    pub fn contents(&self) -> &Backup {
        &self.backup
    }

    /// Le dossier temporaire des fichiers, s'il y en a.
    pub fn staged_files(&self) -> Option<&BlobStore> {
        self.staging.as_ref().map(Staging::store)
    }
}

impl core::fmt::Debug for VerifiedBackup {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VerifiedBackup").field("id", &self.manifest.id).finish_non_exhaustive()
    }
}

/// Lit et vérifie une sauvegarde entière. Les fichiers joints sont rangés, chiffrés, dans un
/// dossier neuf créé sous `staging_parent` (le dossier temporaire de l'app, sur le même
/// volume que le coffre) ; rien d'autre n'est écrit, et rien ne reste en cas d'erreur.
pub fn read_backup(mut reader: impl Read, phrase: &str, staging_parent: &Path) -> Result<VerifiedBackup> {
    let (key, digest, reader) = open_header(&mut reader, phrase)?;
    let staging = Staging::new(staging_parent)?;
    let (manifest, backup, preview) = read_body(reader, &key, &digest, Some(staging.store()))?;
    let staging = (!backup.files.is_empty()).then_some(staging);
    Ok(VerifiedBackup { manifest, backup, preview, staging })
}

/// Relit une sauvegarde entière sans rien écrire : même contrôles que [`read_backup`]. Rend
/// son aperçu, dont l'identifiant et l'empreinte permettent de dater la vérification.
pub fn verify_backup(mut reader: impl Read, phrase: &str) -> Result<Preview> {
    let (key, digest, reader) = open_header(&mut reader, phrase)?;
    read_body(reader, &key, &digest, None).map(|(_, _, preview)| preview)
}

/// Lit ce qui précède le flux et en tire la clé. Rend aussi l'empreinte de ces octets, qui
/// entre dans le contexte du flux : l'en-tête est ainsi authentifié en entier.
pub(crate) fn open_header<R: Read>(reader: R, phrase: &str) -> Result<(SymmetricKey, [u8; 32], Metered<R>)> {
    let mut reader = Metered::new(reader);
    let magic: [u8; 16] = read_bytes(&mut reader)?.ok_or(RecoveryError::NotABackup)?;
    if &magic != MAGIC {
        return Err(RecoveryError::NotABackup);
    }
    let version = u16::from_be_bytes(read_bytes(&mut reader)?.ok_or(RecoveryError::Damaged)?);
    match version {
        VERSION => {}
        0 => return Err(RecoveryError::Malformed("version")),
        _ => return Err(RecoveryError::NewerVersion),
    }
    let len = u32::from_be_bytes(read_bytes(&mut reader)?.ok_or(RecoveryError::Damaged)?);
    // Vérifié avant toute allocation.
    let len = usize::try_from(len)
        .ok()
        .filter(|len| *len <= MAX_HEADER)
        .ok_or(RecoveryError::TooLarge("en-tête"))?;
    let mut json = vec![0u8; len];
    if read_full(&mut reader, &mut json)? != len {
        return Err(RecoveryError::Damaged);
    }
    let digest = reader.hasher.clone().finalize();
    let header: Header = serde_json::from_slice(&json).map_err(|_| RecoveryError::Malformed("en-tête"))?;
    Ok((unlock(&header.key, phrase)?, digest, reader))
}

fn unlock(protected: &str, phrase: &str) -> Result<SymmetricKey> {
    // Un jeton v2 et rien autour : la v1 (PBKDF2) n'a jamais été écrite dans ce format.
    let exact =
        protected.starts_with("[[BROCOLIS-CLE:v2:") && protected.find("]]") == protected.len().checked_sub(2);
    if !exact {
        return Err(RecoveryError::Malformed("clé protégée"));
    }
    let refused = |error| match error {
        CryptoError::Decryption => RecoveryError::WrongPassphrase,
        CryptoError::Parameters => RecoveryError::Parameters,
        _ => RecoveryError::Malformed("clé protégée"),
    };
    let (memory, passes) = protected_key_cost(protected).map_err(refused)?;
    if memory > MAX_MEMORY_KIB || passes > MAX_PASSES {
        return Err(RecoveryError::Parameters);
    }
    unprotect_key(protected, phrase).map_err(refused)
}

/// Lit le flux jusqu'à son dernier bloc. Sans `staging`, les fichiers joints sont vérifiés
/// mais pas gardés.
pub(crate) fn read_body<R: Read>(
    reader: Metered<R>,
    key: &SymmetricKey,
    header_digest: &[u8; 32],
    staging: Option<&BlobStore>,
) -> Result<(Manifest, Backup, Preview)> {
    let context = Context::new("backup").with(header_digest);
    let mut body = Body {
        stream: OpenReader::new(reader, key, &context)?,
        chunk: Zeroizing::new(Vec::new()),
        position: 0,
    };
    let manifest: Manifest = {
        let len = body.section(MANIFEST, MAX_MANIFEST)?;
        let json = body.collect(len)?;
        serde_json::from_slice(json.as_slice()).map_err(|_| RecoveryError::Malformed("manifeste"))?
    };
    manifest.check()?;

    let budget = &mut Budget::new();
    budget.manifest(&manifest)?;
    let mut digests = manifest.sections.iter();
    let mut backup = Backup {
        vaults: body.records(digests.next(), VAULTS, budget)?,
        items: body.records(digests.next(), ITEMS, budget)?,
        revisions: body.records(digests.next(), REVISIONS, budget)?,
        identities: body.records(digests.next(), IDENTITIES, budget)?,
        keys: body.records(digests.next(), KEYS, budget)?,
        contacts: body.records(digests.next(), CONTACTS, budget)?,
        projects: body.records(digests.next(), PROJECTS, budget)?,
        settings: body.settings(digests.next())?,
        files: Vec::new(),
    };
    let entries: Vec<FileEntry> = body.records(digests.next(), FILES, budget)?;
    if manifest.mode != BackupMode::Archive && !backup.revisions.is_empty() {
        return Err(RecoveryError::Malformed("historique inattendu"));
    }
    backup.files = entries
        .into_iter()
        .map(|entry| entry.into_record(SecretBytes::from(SymmetricKey::random().expose().as_slice())))
        .collect();
    // Tout est vérifié avant d'écrire le premier fichier.
    backup.validate()?;
    let expected = backup.files.iter().map(|file| (file_section(file.id), 1, file.sha256.as_str()));
    if !manifest.files().iter().map(|s| (s.name.clone(), s.count, s.sha256.as_str())).eq(expected) {
        return Err(RecoveryError::Malformed("fichiers du manifeste"));
    }
    for file in &mut backup.files {
        body.file(file, staging)?;
    }
    body.section(END, 0)?;
    let reader = body.finish()?;
    let preview = Preview::new(&manifest, &backup, reader.len, hex(&reader.hasher.finalize()));
    Ok((manifest, backup, preview))
}

fn read_bytes<const N: usize>(reader: &mut impl Read) -> Result<Option<[u8; N]>> {
    let mut out = [0u8; N];
    Ok((read_full(reader, &mut out)? == N).then_some(out))
}

/// Le clair du flux, découpé en sections.
pub(crate) struct Body<R: Read> {
    stream: OpenReader<R>,
    chunk: Zeroizing<Vec<u8>>,
    position: usize,
}

impl<R: Read> Body<R> {
    /// Les octets suivants, sans avancer : au moins un, au plus `max`. `None` : fin du flux, ou `max` nul.
    pub(crate) fn peek(&mut self, max: u64) -> Result<Option<&[u8]>> {
        while self.position >= self.chunk.len() && max > 0 {
            let Some(chunk) = self.stream.next_chunk()? else { return Ok(None) };
            self.chunk = chunk;
            self.position = 0;
        }
        let part = self.chunk.get(self.position..).unwrap_or_default();
        let len = usize::try_from(max).unwrap_or(usize::MAX).min(part.len());
        Ok(part.get(..len).filter(|part| !part.is_empty()))
    }

    /// Avance de `len` octets déjà vus par [`Body::peek`], et les ajoute à l'empreinte.
    pub(crate) fn consume(&mut self, len: usize, hasher: &mut Sha256Hasher) {
        let end = self.position.saturating_add(len);
        hasher.update(self.chunk.get(self.position..end).unwrap_or_default());
        self.position = end;
    }

    /// Les octets suivants : au moins un, au plus `max`. `None` : fin du flux.
    fn next(&mut self, max: u64) -> Result<Option<&[u8]>> {
        let Some(len) = self.peek(max)?.map(<[u8]>::len) else { return Ok(None) };
        let start = self.position;
        self.position = start.saturating_add(len);
        Ok(self.chunk.get(start..self.position))
    }

    /// Donne à `consume` exactement `len` octets, par morceaux.
    fn take(&mut self, len: u64, mut consume: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let mut left = len;
        while left > 0 {
            let part = self.next(left)?.ok_or(RecoveryError::Malformed("section incomplète"))?;
            left = left.saturating_sub(count(part.len()));
            consume(part)?;
        }
        Ok(())
    }

    /// `len` octets en mémoire. `len` a déjà été comparé à une limite ; la place n'est prise
    /// qu'à mesure que les octets existent.
    fn collect(&mut self, len: u64) -> Result<SecretBuffer> {
        let mut out = SecretBuffer::new(usize::try_from(len).unwrap_or(usize::MAX));
        self.take(len, |part| out.extend(part))?;
        Ok(out)
    }

    /// Lit l'en-tête de la section suivante, qui doit être `name`, et rend sa longueur.
    fn section(&mut self, name: &str, max: usize) -> Result<u64> {
        let len = self.section_header(name)?;
        if len > count(max) {
            return Err(RecoveryError::TooLarge("section"));
        }
        Ok(len)
    }

    fn section_header(&mut self, name: &str) -> Result<u64> {
        let name_len = self.collect(1)?.as_slice().first().copied().unwrap_or(0);
        if usize::from(name_len) > MAX_NAME {
            return Err(RecoveryError::Malformed("nom de section"));
        }
        if self.collect(name_len.into())?.as_slice() != name.as_bytes() {
            return Err(RecoveryError::Malformed("section absente, en double ou déplacée"));
        }
        let len = self.collect(8)?;
        let len = len.as_slice().try_into().map_err(|_| RecoveryError::Malformed("section incomplète"))?;
        Ok(u64::from_be_bytes(len))
    }

    /// Les réglages, conformes à ce que le manifeste annonce. Assez petits pour être lus d'un bloc.
    fn settings(&mut self, digest: Option<&SectionDigest>) -> Result<Settings> {
        let digest = digest.ok_or(RecoveryError::Malformed("manifeste"))?;
        let len = self.section(SETTINGS, MAX_SETTINGS)?;
        let bytes = self.collect(len)?;
        same_digest(&sha256(bytes.as_slice()), digest)?;
        let value: Settings = serde_json::from_slice(bytes.as_slice())
            .map_err(|_| RecoveryError::Malformed("enregistrement"))?;
        if count(value.len()) != digest.count {
            return Err(RecoveryError::Malformed("nombre d'enregistrements"));
        }
        Ok(value)
    }

    /// Une section d'enregistrements, conforme à ce que le manifeste annonce.
    fn records<T: DeserializeOwned + Lists>(
        &mut self,
        digest: Option<&SectionDigest>,
        name: &'static str,
        budget: &mut Budget,
    ) -> Result<Vec<T>> {
        let digest = digest.ok_or(RecoveryError::Malformed("manifeste"))?;
        let len = self.section_header(name)?;
        let (records, actual) = read_array(self, len, digest.count, budget)?;
        same_digest(&actual, digest)?;
        Ok(records)
    }

    /// Un fichier joint : vérifié, et rangé dans `staging` s'il est donné.
    fn file(&mut self, file: &mut FileRecord, staging: Option<&BlobStore>) -> Result<()> {
        if self.section_header(&file_section(file.id))? != file.size {
            return Err(RecoveryError::Malformed("taille de fichier"));
        }
        let id = file.id;
        let failed = |reason| RecoveryError::File { id, reason };
        let Some(store) = staging else {
            let mut hasher = Sha256Hasher::new();
            self.take(file.size, |part| {
                hasher.update(part);
                Ok(())
            })?;
            return if is_digest(&hasher.finalize(), &file.sha256) {
                Ok(())
            } else {
                Err(RecoveryError::Malformed("empreinte de fichier"))
            };
        };
        let mut writer = store
            .create(NewFile {
                id,
                vault: file.vault,
                file_name: file.file_name.clone(),
                mime: file.mime.clone(),
                created_at: file.created_at,
            })
            .map_err(failed)?;
        self.take(file.size, |part| writer.write(part).map_err(failed))?;
        let staged = writer.finish().map_err(failed)?;
        if !constant_time_eq(staged.sha256.as_bytes(), file.sha256.as_bytes()) {
            return Err(RecoveryError::Malformed("empreinte de fichier"));
        }
        *file = staged;
        Ok(())
    }

    /// Vérifie qu'il ne reste rien, et que le flux se termine bien là.
    fn finish(mut self) -> Result<R> {
        if self.next(1)?.is_some() {
            return Err(RecoveryError::Malformed("données après la fin"));
        }
        Ok(self.stream.into_inner())
    }
}

fn same_digest(actual: &[u8; 32], expected: &SectionDigest) -> Result<()> {
    if is_digest(actual, &expected.sha256) {
        Ok(())
    } else {
        Err(RecoveryError::Malformed("empreinte de section"))
    }
}

fn is_digest(actual: &[u8; 32], expected: &str) -> bool {
    constant_time_eq(hex(actual).as_bytes(), expected.as_bytes())
}
