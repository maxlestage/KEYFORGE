//! La synchronisation par le trousseau iCloud. Le cœur ne voit que des noms et des octets : c'est
//! l'app qui lit et écrit le trousseau.

use crate::error::{Failure, Result};
use crate::guard::contain;
use crate::migration::KeyForge1Sources;
use crate::session::KeyForgeSession;
use crate::types::{Count, Id, SecretBytes};
use keyforge_core::{SymmetricKey, SyncKey};

pub(crate) use keyforge_core::{SyncElement, SyncIgnored, SyncReason};

/// Un élément synchronisable du trousseau.
#[uniffi::remote(Record)]
pub struct SyncElement {
    /// Son nom, à donner en `kSecAttrAccount`.
    pub name: String,
    /// Sa valeur scellée, à donner en `kSecValueData`.
    pub value: Vec<u8>,
}

/// Pourquoi un élément est laissé de côté.
#[uniffi::remote(Enum)]
pub enum SyncReason {
    /// L'élément est abîmé, ou recopié sous un autre nom.
    Altered,
    /// L'élément a été scellé par une autre clé de synchronisation.
    OtherKey,
    /// L'élément vient d'une version plus récente de KeyForge.
    Newer,
    /// L'élément est authentique mais ne respecte pas les règles de KeyForge.
    Invalid,
    /// L'enregistrement est trop grand pour le trousseau : il reste sur l'appareil.
    TooLarge,
    /// L'entrée est arrivée avant son coffre : elle sera reprise plus tard.
    VaultMissing,
    /// Le même identifiant désigne ici autre chose.
    Conflict,
    /// L'enregistrement ne se relit pas à l'identique une fois encodé : il n'est pas publié.
    Unfaithful,
}

/// Un élément laissé de côté.
#[uniffi::remote(Record)]
pub struct SyncIgnored {
    /// Le nom de l'élément.
    pub name: String,
    /// L'enregistrement, s'il est connu.
    pub id: Option<Id>,
    /// Pourquoi.
    pub reason: SyncReason,
}

/// Ce que `sync` a fait ici, et ce qu'il reste à faire dans le trousseau.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncReport {
    /// Les éléments à écrire, dans cet ordre.
    pub publish: Vec<SyncElement>,
    /// Les noms des éléments à effacer, ensuite.
    pub unpublish: Vec<String>,
    /// Ce qui a été laissé de côté, et pourquoi. Ne jamais effacer ces éléments.
    pub ignored: Vec<SyncIgnored>,
    /// Les enregistrements créés ou modifiés ici par les autres appareils.
    pub received: Count,
    /// Les enregistrements effacés ici par les autres appareils.
    pub deleted: Count,
    /// Les changements d'ici qui partent vers les autres.
    pub sent: Count,
    /// Vrai si l'instantané du remplissage automatique est à refaire.
    pub autofill: bool,
    /// Vrai si les réglages ont changé : relire `policy` et les préférences.
    pub settings: bool,
    /// Pourquoi l'ancien coffre iCloud de KeyForge 1 n'a pas pu être lu. Le reste est synchronisé.
    pub keyforge_1: Option<Failure>,
}

/// La clé à ranger dans le trousseau iCloud quand il n'en a pas : dérivée de `keyforge_1_cloud_key`
/// si elle existe, neuve sinon. `nil` : **attendre**, des éléments sont déjà là dont la clé n'est pas
/// encore arrivée.
#[uniffi::export]
pub fn propose_sync_key(
    keyforge_1_cloud_key: Option<SecretBytes>,
    elements: Vec<SyncElement>,
) -> Result<Option<SecretBytes>> {
    Ok(contain(|| {
        let old = keyforge_1_cloud_key.map(|key| SymmetricKey::from_slice(key.expose())).transpose()?;
        let key = SyncKey::propose(old.as_ref(), &elements)?;
        Ok(key.map(|key| SecretBytes::from(key.expose().as_slice())))
    })?)
}

/// La synchronisation.
#[uniffi::export]
impl KeyForgeSession {
    /// Fusionne la base et le trousseau iCloud. `elements` : **tous** les éléments du trousseau ; une
    /// lecture en échec doit arrêter l'app, pas devenir une liste vide. `sources` : seuls le coffre
    /// iCloud et les clés de KeyForge 1 servent ici.
    ///
    /// Ensuite, dans cet ordre : ranger `generation`, écrire `publish`, effacer `unpublish`. La
    /// refaire ne change rien.
    pub fn sync(
        &self,
        key: SecretBytes,
        elements: Vec<SyncElement>,
        sources: KeyForge1Sources,
    ) -> Result<SyncReport> {
        self.call(|session, now| {
            let key = SyncKey::from_bytes(key.expose())?;
            let report = session.sync(&key, &elements, &sources.read()?, now)?;
            Ok(SyncReport {
                publish: report.publish,
                unpublish: report.unpublish,
                ignored: report.ignored,
                received: report.received,
                deleted: report.deleted,
                sent: report.sent,
                autofill: report.autofill,
                settings: report.settings,
                keyforge_1: report.keyforge_1.map(Failure::from),
            })
        })
    }

    /// Vrai si cet appareil synchronise.
    pub fn is_syncing(&self) -> Result<bool> {
        self.call(|session, _| session.is_syncing())
    }

    /// La synchronisation est coupée, ici ou depuis un autre appareil : le trousseau n'a plus de clé.
    /// Le coffre reste entier. Ensuite, refaire l'instantané du remplissage automatique.
    pub fn leave_sync(&self) -> Result<()> {
        self.call(|session, now| session.leave_sync(now))
    }
}
