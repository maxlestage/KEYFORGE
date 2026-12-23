use crate::version::Print;
use crate::{Result, SyncError};
use keyforge_crypto::{Context, SymmetricKey, hex};
use keyforge_domain::Id;
use serde::{Deserialize, Serialize};

/// Le numéro d'une clé, écrit en clair en tête de chaque élément : il distingue « scellé par une
/// autre clé » de « altéré ». Dérivé, il ne dit rien de la clé.
pub(crate) const KEY_ID: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KeyId(pub(crate) [u8; KEY_ID]);

/// La clé de synchronisation : 256 bits, rangée dans le trousseau iCloud et propre à cet usage.
/// Ce n'est jamais la clé maîtresse du coffre.
///
/// Les noms, les sceaux et les versions d'historique ont chacun leur clé dérivée. Masquée par
/// `Debug`, effacée à la destruction.
#[derive(Clone)]
pub struct SyncKey {
    master: SymmetricKey,
    names: SymmetricKey,
    pub(crate) seals: SymmetricKey,
    revisions: SymmetricKey,
    pub(crate) id: KeyId,
}

impl SyncKey {
    /// Une clé neuve, tirée du hasard du système. L'appelant la range dans le trousseau iCloud
    /// avant de publier quoi que ce soit.
    pub fn generate() -> Result<Self> {
        Self::derive(SymmetricKey::random())
    }

    /// Relit les octets rendus par [`Self::expose`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        Self::derive(SymmetricKey::from_slice(bytes)?)
    }

    /// Les 32 octets de la clé, à ne donner qu'au trousseau iCloud.
    pub fn expose(&self) -> &[u8; 32] {
        self.master.expose()
    }

    fn derive(master: SymmetricKey) -> Result<Self> {
        let part = |usage: &str| master.derive(&Context::new("sync").with(usage.as_bytes()));
        let public = part("key-id")?;
        let id = public.expose().first_chunk().copied().map(KeyId).ok_or(SyncError::InvalidKey)?;
        Ok(SyncKey { names: part("name")?, seals: part("seal")?, revisions: part("revision")?, id, master })
    }

    /// Le nom de l'élément qui porte un enregistrement : HKDF-SHA-256 (donc HMAC) de
    /// l'identifiant sous une clé dérivée, en hexadécimal. Le même sur tous les appareils, et
    /// sans rapport visible avec l'identifiant.
    pub fn element_name(&self, id: Id) -> Result<String> {
        Ok(hex(self.names.derive(&Context::new("sync-name").with(id.as_bytes()))?.expose()))
    }

    /// L'identifiant d'une version versée dans l'historique : le même pour le même contenu, donc
    /// la verser deux fois n'en fait qu'une. Tiré sous une clé, car il est en clair dans la base et
    /// une empreinte nue y permettrait d'essayer des mots de passe.
    pub(crate) fn revision_id(&self, item: Id, content: Print) -> Result<Id> {
        let context = Context::new("sync-revision").with(item.as_bytes()).with(&content.0);
        let bytes = self.revisions.derive(&context)?;
        bytes.expose().first_chunk().copied().map(Id::from_bytes).ok_or(SyncError::Encoding)
    }
}

impl PartialEq for SyncKey {
    fn eq(&self, other: &Self) -> bool {
        self.master == other.master
    }
}

impl Eq for SyncKey {}

impl core::fmt::Debug for SyncKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SyncKey([secret])")
    }
}
