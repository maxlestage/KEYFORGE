//! Les sections d'enregistrements : un tableau JSON, écrit et lu élément par élément, sous un seul
//! budget de mémoire pour toute la sauvegarde.
//!
//! Quelqu'un qui connaît la phrase peut écrire un fichier **authentique** et piégé : des millions
//! d'éléments vides, trois octets de texte chacun et vingt fois plus en mémoire. La lecture ne décode
//! donc jamais une section d'un bloc, et compte ce qu'elle garde ([`Budget`]) avant de le garder.

use crate::backup::{FileEntry, count};
use crate::buffer::{Metered, SecretBuffer};
use crate::format::{Manifest, SectionDigest};
use crate::read::Body;
use crate::{RecoveryError, Result};
use keyforge_crypto::{Sha256Hasher, hex};
use keyforge_domain::{
    Contact, CustomField, FileRecord, Identity, Item, KeyMaterial, Limits, Payload, Project, PublicKey,
    RecoveryCode, Revision, Vault,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io::{self, Read, Write};

/// La mémoire que peuvent occuper les enregistrements d'une sauvegarde ouverte.
///
/// Elle vaut à l'écriture comme à la lecture : on n'écrit pas ce qu'on ne saurait pas relire. Mesuré
/// (`tests/memory.rs`) : 50 000 entrées, avec trois versions passées de chacune, en prennent la moitié ; le
/// pire fichier piégé fait monter le processus à 515 Mio, et à 950 si on calcule ensuite sa restauration.
pub(crate) const MEMORY: u64 = 512 * 1024 * 1024;

/// Le plus grand enregistrement : la base (`keyforge-storage`) n'en garde pas de plus grand.
const MAX_RECORD: u64 = 64 * 1024 * 1024;

/// Les textes, listes et objets d'un seul enregistrement. Ses règles métier en permettent dix fois
/// moins ; au-delà, il est refusé avant d'être décodé.
const MAX_VALUES: usize = 64 * 1024;

/// Les virgules d'un seul enregistrement, donc ses nombres. Le plus grand permis, une identité aux seize clés
/// de 64 Kio, écrit un nombre par octet et tient dessous. Un nombre fait deux octets de texte, et trente en
/// mémoire quand `serde` le garde de côté en attendant de connaître le type.
const MAX_SEPARATORS: usize = 17 * Limits::SECRET;

/// Ce que coûte un enregistrement en plus de lui-même : sa place dans les index de la vérification.
const INDEX: usize = 96;

/// Un petit texte sur le tas, arrondi par l'allocateur.
const SMALL_TEXT: usize = 32;

/// Ce qu'il reste de mémoire à prendre.
pub(crate) struct Budget {
    left: u64,
}

impl Budget {
    pub(crate) fn new() -> Self {
        Budget { left: MEMORY }
    }

    /// Compte `bytes`, ou refuse si le total dépasserait [`MEMORY`].
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.left = self.left.checked_sub(count(bytes)).ok_or(RecoveryError::TooLarge("contenu"))?;
        Ok(())
    }

    /// La place de `count` enregistrements, prise d'avance.
    fn reserve<T>(&mut self, count: usize) -> Result<()> {
        self.charge(size_of::<T>().saturating_add(INDEX).saturating_mul(count))
    }

    /// Le contenu d'un enregistrement dont le JSON fait `len` octets : ses textes, que le JSON majore, et
    /// ses listes.
    fn record(&mut self, len: u64, record: &impl Lists) -> Result<()> {
        self.charge(usize::try_from(len).unwrap_or(usize::MAX).saturating_add(record.lists()))
    }

    /// La taille du plus grand JSON encore acceptable : son texte et sa valeur coexistent un instant.
    fn largest(&self) -> usize {
        usize::try_from(MAX_RECORD.min(self.left / 2)).unwrap_or(usize::MAX)
    }

    /// Le manifeste, gardé avec la sauvegarde.
    pub(crate) fn manifest(&mut self, manifest: &Manifest) -> Result<()> {
        let digest = size_of::<SectionDigest>().saturating_add(4 * SMALL_TEXT);
        self.charge(slots(manifest.sections.len()).saturating_mul(digest))
    }
}

/// Les places qu'une liste lue une par une finit par occuper.
fn slots(len: usize) -> usize {
    if len == 0 { 0 } else { len.max(4).checked_next_power_of_two().unwrap_or(usize::MAX) }
}

/// Une liste d'éléments qui portent chacun `texts` petits textes.
fn list<T>(items: &[T], texts: usize) -> usize {
    let texts = items.len().saturating_mul(texts).saturating_mul(SMALL_TEXT);
    slots(items.len()).saturating_mul(size_of::<T>()).saturating_add(texts)
}

/// Un enregistrement de sauvegarde, et ce que ses listes prennent en mémoire : la seule part que la
/// longueur de son JSON ne majore pas.
pub(crate) trait Lists {
    fn lists(&self) -> usize;
}

impl Lists for Item {
    fn lists(&self) -> usize {
        let payload = match &self.payload {
            Payload::Login(login) => list(&login.urls, 1),
            Payload::Recovery(recovery) => list::<RecoveryCode>(&recovery.codes, 1),
            _ => 0,
        };
        list(&self.tags, 1).saturating_add(list::<CustomField>(&self.fields, 2)).saturating_add(payload)
    }
}

impl Lists for Revision {
    fn lists(&self) -> usize {
        self.item.lists()
    }
}

impl Lists for Identity {
    fn lists(&self) -> usize {
        list::<PublicKey>(&self.public_keys, 1).saturating_add(list(&self.private_keys, 0))
    }
}

impl Lists for Project {
    fn lists(&self) -> usize {
        list(&self.environments, 1)
    }
}

impl Lists for FileEntry {
    /// La lecture en tire un [`FileRecord`], qui a une clé en plus.
    fn lists(&self) -> usize {
        size_of::<FileRecord>().saturating_add(2 * SMALL_TEXT)
    }
}

macro_rules! no_lists {
    ($($type:ty),*) => {$(
        impl Lists for $type {
            fn lists(&self) -> usize {
                0
            }
        }
    )*};
}

no_lists!(Vault, KeyMaterial, Contact);

/// Écrit `records` comme `serde_json` écrirait le tableau entier ; `written` reçoit la destination après
/// chaque enregistrement.
pub(crate) fn write_array<W: Write, T: Serialize>(
    out: &mut W,
    records: &[T],
    mut written: impl FnMut(&W, &T) -> Result<()>,
) -> Result<()> {
    out.write_all(b"[")?;
    for (rank, record) in records.iter().enumerate() {
        if rank > 0 {
            out.write_all(b",")?;
        }
        write_json(out, record)?;
        written(out, record)?;
    }
    Ok(out.write_all(b"]")?)
}

/// Écrit une valeur. Le message de `serde_json` peut en citer un morceau : il n'est pas transmis.
pub(crate) fn write_json<W: Write>(out: &mut W, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer(out, value).map_err(|error| {
        if error.is_io() { io::Error::from(error).into() } else { RecoveryError::Malformed("enregistrement") }
    })
}

/// La longueur et l'empreinte d'une section d'enregistrements, sans la garder en mémoire : elle est
/// écrite une seconde fois, directement chiffrée. L'écriture de `serde_json` est déterministe.
pub(crate) fn measure<T: Serialize + Lists>(
    name: &'static str,
    records: &[T],
    budget: &mut Budget,
) -> Result<(u64, SectionDigest)> {
    budget.reserve::<T>(records.len()).map_err(|_| RecoveryError::TooLarge(name))?;
    let mut sink = Metered::new(io::sink());
    let mut last = 0u64;
    write_array(&mut sink, records, |sink, record| {
        let len = sink.len.saturating_sub(core::mem::replace(&mut last, sink.len));
        if usize::try_from(len).is_ok_and(|len| len <= budget.largest()) {
            budget.record(len, record).map_err(|_| RecoveryError::TooLarge(name))
        } else {
            Err(RecoveryError::TooLarge(name))
        }
    })?;
    let sha256 = hex(&sink.hasher.finalize());
    Ok((sink.len, SectionDigest { name: name.to_owned(), count: count(records.len()), sha256 }))
}

/// Lit une section de `len` octets : un tableau, dont chaque élément est décodé et compté seul. Rend
/// aussi l'empreinte de ses octets.
pub(crate) fn read_array<R: Read, T: DeserializeOwned + Lists>(
    body: &mut Body<R>,
    len: u64,
    announced: u64,
    budget: &mut Budget,
) -> Result<(Vec<T>, [u8; 32])> {
    let wrong_count = RecoveryError::Malformed("nombre d'enregistrements");
    // Un élément tient au moins un octet : un nombre absurde n'atteint pas le budget.
    let announced = usize::try_from(announced.min(len)).map_err(|_| wrong_count.clone())?;
    budget.reserve::<T>(announced)?;
    let mut elements = Elements::open(body, len)?;
    let mut records = Vec::with_capacity(announced);
    while let Some(json) = elements.next(budget.largest())? {
        if records.len() == announced {
            return Err(wrong_count);
        }
        let record: T =
            serde_json::from_slice(json).map_err(|_| RecoveryError::Malformed("enregistrement"))?;
        budget.record(count(json.len()), &record)?;
        records.push(record);
    }
    if records.len() != announced {
        return Err(wrong_count);
    }
    Ok((records, elements.finish()?))
}

/// Les éléments d'un tableau JSON, un à la fois. Le découpage ne suit que les guillemets et les
/// crochets : il est exact pour un tableau valide, et un tableau qui ne l'est pas donne au moins un
/// élément que `serde_json` refuse.
struct Elements<'b, R: Read> {
    body: &'b mut Body<R>,
    left: u64,
    hasher: Sha256Hasher,
    element: SecretBuffer,
    rank: usize,
    closed: bool,
}

impl<'b, R: Read> Elements<'b, R> {
    fn open(body: &'b mut Body<R>, len: u64) -> Result<Self> {
        let mut elements = Elements {
            body,
            left: len,
            hasher: Sha256Hasher::new(),
            element: SecretBuffer::new(0),
            rank: 0,
            closed: false,
        };
        // Rien avant le premier crochet : KeyForge n'y écrit jamais de blanc.
        let opened = elements.part()?.first() == Some(&b'[');
        if !opened {
            return Err(RecoveryError::Malformed("enregistrement"));
        }
        elements.consume(1);
        Ok(elements)
    }

    /// Les octets suivants de la section, au moins un.
    fn part(&mut self) -> Result<&[u8]> {
        self.body.peek(self.left)?.ok_or(RecoveryError::Malformed("section incomplète"))
    }

    fn consume(&mut self, len: usize) {
        self.body.consume(len, &mut self.hasher);
        self.left = self.left.saturating_sub(count(len));
    }

    /// Le JSON de l'élément suivant, de `max` octets au plus ; `None` à la fin du tableau.
    fn next(&mut self, max: usize) -> Result<Option<&[u8]>> {
        if self.closed {
            return Ok(None);
        }
        self.element.clear();
        let mut scan = Scan::default();
        loop {
            let part = self.body.peek(self.left)?.ok_or(RecoveryError::Malformed("section incomplète"))?;
            let end = scan.run(part);
            let inside = part.get(..end.unwrap_or(part.len())).unwrap_or_default();
            if self.element.as_slice().len().saturating_add(inside.len()) > max || scan.is_excessive() {
                return Err(RecoveryError::TooLarge("enregistrement"));
            }
            self.element.extend(inside)?;
            let (len, delimiter) = (inside.len(), end.and_then(|end| part.get(end)).copied());
            let Some(delimiter) = delimiter else {
                self.consume(len);
                continue;
            };
            self.consume(len.saturating_add(1));
            self.closed = delimiter == b']';
            self.rank = self.rank.saturating_add(1);
            let empty = self.element.as_slice().iter().all(u8::is_ascii_whitespace);
            // `[]` : aucun élément. Ailleurs, un élément vide sera refusé par le décodage.
            let nothing = empty && self.closed && self.rank == 1;
            return Ok((!nothing).then(|| self.element.as_slice()));
        }
    }

    /// L'empreinte de toute la section, dont il ne doit rien rester.
    fn finish(self) -> Result<[u8; 32]> {
        if self.left != 0 {
            return Err(RecoveryError::Malformed("enregistrement"));
        }
        Ok(self.hasher.finalize())
    }
}

/// Où l'on en est dans un élément.
#[derive(Default)]
struct Scan {
    depth: usize,
    in_text: bool,
    escaped: bool,
    values: usize,
    separators: usize,
}

impl Scan {
    fn is_excessive(&self) -> bool {
        self.values > MAX_VALUES || self.separators > MAX_SEPARATORS
    }

    /// Avance dans `part` ; rend la place de la virgule ou du crochet qui termine l'élément.
    fn run(&mut self, part: &[u8]) -> Option<usize> {
        for (at, byte) in part.iter().enumerate() {
            if self.in_text {
                match byte {
                    _ if self.escaped => self.escaped = false,
                    b'\\' => self.escaped = true,
                    b'"' => self.in_text = false,
                    _ => {}
                }
                continue;
            }
            match byte {
                b',' | b']' if self.depth == 0 => return Some(at),
                b',' => self.separators = self.separators.saturating_add(1),
                b'"' => {
                    self.in_text = true;
                    self.values = self.values.saturating_add(1);
                }
                b'{' | b'[' => {
                    self.depth = self.depth.saturating_add(1);
                    self.values = self.values.saturating_add(1);
                }
                b'}' | b']' => self.depth = self.depth.saturating_sub(1),
                _ => {}
            }
        }
        None
    }
}
