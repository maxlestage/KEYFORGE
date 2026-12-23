//! La reprise de KeyForge 1.

use crate::error::Result;
use crate::session::KeyForgeSession;
use crate::types::{Count, Id, SecretBytes};
use keyforge_core::{SymmetricKey, V1Sources};

/// Ce que KeyForge 1 a laissé dans le trousseau. `nil` : l'élément **n'existe pas** ; un élément que
/// le trousseau n'a pas pu lire doit arrêter l'app, pas devenir `nil`.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct KeyForge1Sources {
    /// Le coffre de l'appareil.
    #[uniffi(default)]
    pub vault: Option<SecretBytes>,
    /// Sa clé, rendue par la Secure Enclave si elle y était.
    #[uniffi(default)]
    pub key: Option<SecretBytes>,
    /// Le coffre du trousseau iCloud.
    #[uniffi(default)]
    pub cloud_vault: Option<SecretBytes>,
    /// La clé du trousseau iCloud.
    #[uniffi(default)]
    pub cloud_key: Option<SecretBytes>,
    /// L'identité post-quantique.
    #[uniffi(default)]
    pub identity: Option<SecretBytes>,
    /// Les réglages : un objet JSON, sous leurs noms de `UserDefaults`.
    #[uniffi(default)]
    pub settings: Option<String>,
}

impl KeyForge1Sources {
    pub(crate) fn read(self) -> keyforge_core::Result<V1Sources> {
        let key = |bytes: Option<SecretBytes>| {
            bytes.map(|bytes| SymmetricKey::from_slice(bytes.expose())).transpose()
        };
        Ok(V1Sources {
            vault: self.vault,
            key: key(self.key)?,
            cloud_vault: self.cloud_vault,
            cloud_key: key(self.cloud_key)?,
            identity: self.identity,
            settings: self.settings,
        })
    }
}

/// Une remarque sur une entrée.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ItemNotice {
    /// L'entrée.
    pub item: Id,
    /// La remarque, à montrer telle quelle.
    pub message: String,
}

/// Ce que `migrateKeyforge1` a fait. Sans secret ni titre.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MigrationReport {
    /// Les entrées lues dans le coffre de l'appareil.
    pub read_local: Count,
    /// Les entrées lues dans le coffre iCloud.
    pub read_cloud: Count,
    /// Les entrées créées.
    pub created: Count,
    /// Les entrées déjà là, remplacées par une version plus récente de KeyForge 1.
    pub updated: Count,
    /// Les entrées mises à la corbeille, parce que KeyForge 1 les a supprimées.
    pub trashed: Count,
    /// Les entrées laissées telles quelles.
    pub unchanged: Count,
    /// Les entrées reprises auparavant, puis effacées par l'utilisateur : elles ne reviennent pas.
    pub erased: Count,
    /// Les entrées supprimées dans KeyForge 1, donc pas reprises.
    pub deleted: Count,
    /// Les versions plus anciennes, gardées dans l'historique.
    pub history: Count,
    /// Ce qui a changé de place ou de forme. Rien n'est perdu.
    pub notices: Vec<ItemNotice>,
    /// L'identité post-quantique, reprise à l'instant ou auparavant.
    pub identity: Option<Id>,
    /// Vrai si les réglages viennent d'être repris.
    pub settings: bool,
    /// Vrai si, relus depuis le disque, l'ancien coffre et l'ancienne identité sont entièrement dans
    /// le nouveau. Sinon, ne rien effacer de KeyForge 1.
    pub verified: bool,
}

impl From<keyforge_core::MigrationReport> for MigrationReport {
    fn from(report: keyforge_core::MigrationReport) -> Self {
        let notices = report.notices.into_iter();
        MigrationReport {
            read_local: report.read_local,
            read_cloud: report.read_cloud,
            created: report.created,
            updated: report.updated,
            trashed: report.trashed,
            unchanged: report.unchanged,
            erased: report.erased,
            deleted: report.deleted,
            history: report.history,
            notices: notices
                .map(|notice| ItemNotice { item: notice.item, message: notice.kind.to_string() })
                .collect(),
            identity: report.identity,
            settings: report.settings,
            verified: report.verified,
        }
    }
}

/// La reprise de KeyForge 1.
#[uniffi::export]
impl KeyForgeSession {
    /// Reprend les données de KeyForge 1, puis les relit. Une source illisible arrête tout **avant
    /// la moindre écriture**, et le message la nomme. Rejouer la reprise n'ajoute rien.
    ///
    /// Rien de KeyForge 1 n'est effacé ici. L'app ne le fait que si le rapport est `verified` **et**
    /// que le nouveau coffre a été rouvert avec succès lors d'un autre lancement.
    pub fn migrate_keyforge_1(&self, sources: KeyForge1Sources) -> Result<MigrationReport> {
        self.call(|session, now| Ok(session.migrate_v1(&sources.read()?, now)?.into()))
    }
}
