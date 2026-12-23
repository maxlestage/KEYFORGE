//! La reprise de KeyForge 1.

use crate::error::{Failure, Result};
use crate::guard::contain;
use crate::session::KeyForgeSession;
use crate::types::{Count, Id, SecretBytes, now};
use keyforge_core::{SymmetricKey, UnreadableV1Source, V1Sources, unreadable_v1_sources};

pub(crate) type KeyForge1Source = keyforge_core::V1Source;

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
        let (sources, unreadable) = self.read_each();
        unreadable.into_iter().next().map_or(Ok(sources), |unreadable| Err(unreadable.error))
    }

    /// Les sources, sans les clés mal formées, rendues à part.
    fn read_each(self) -> (V1Sources, Vec<UnreadableV1Source>) {
        let mut unreadable = Vec::new();
        let mut key = |source: KeyForge1Source, bytes: Option<SecretBytes>| {
            let key = SymmetricKey::from_slice(bytes?.expose());
            key.map_err(|error| {
                unreadable.push(UnreadableV1Source { source, error: source.blame(error.into()) });
            })
            .ok()
        };
        let sources = V1Sources {
            key: key(KeyForge1Source::Key, self.key),
            cloud_key: key(KeyForge1Source::CloudKey, self.cloud_key),
            vault: self.vault,
            cloud_vault: self.cloud_vault,
            identity: self.identity,
            settings: self.settings,
        };
        (sources, unreadable)
    }
}

/// Une donnée laissée par KeyForge 1.
#[uniffi::remote(Enum)]
pub enum KeyForge1Source {
    /// Le coffre de l'appareil.
    Vault,
    /// Sa clé.
    Key,
    /// Le coffre du trousseau iCloud.
    CloudVault,
    /// La clé du trousseau iCloud.
    CloudKey,
    /// L'identité post-quantique.
    Identity,
    /// Les réglages.
    Settings,
}

/// Une source de KeyForge 1 qui ne se lit pas.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct UnreadableKeyForge1Source {
    /// Laquelle. Une clé absente ou qui n'ouvre pas son coffre est nommée elle-même ; un coffre au chiffré
    /// altéré ne s'en distingue pas.
    pub source: KeyForge1Source,
    /// Pourquoi ; le message nomme aussi la source.
    pub failure: Failure,
}

/// **Toutes** les sources de KeyForge 1 qui ne se lisent pas, sans rien écrire : ce qui fait échouer
/// `migrateKeyforge1`, qui ne nomme que la première, dans son message. Vide : elles se lisent toutes.
#[uniffi::export]
pub fn unreadable_keyforge_1_sources(sources: KeyForge1Sources) -> Result<Vec<UnreadableKeyForge1Source>> {
    Ok(contain(|| {
        let (sources, mut unreadable) = sources.read_each();
        // Une clé mal formée est absente de `sources` : son coffre la nommerait une seconde fois.
        for found in unreadable_v1_sources(&sources, now()) {
            if unreadable.iter().all(|known| known.source != found.source) {
                unreadable.push(found);
            }
        }
        let each = unreadable.into_iter();
        Ok(each
            .map(|UnreadableV1Source { source, error }| UnreadableKeyForge1Source {
                source,
                failure: error.into(),
            })
            .collect())
    })?)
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
    /// la moindre écriture**, et le message la nomme ; `unreadableKeyforge1Sources` les dit toutes.
    /// Rejouer la reprise n'ajoute rien.
    ///
    /// Rien de KeyForge 1 n'est effacé ici. L'app ne le fait que si le rapport est `verified` **et**
    /// que le nouveau coffre a été rouvert avec succès lors d'un autre lancement.
    pub fn migrate_keyforge_1(&self, sources: KeyForge1Sources) -> Result<MigrationReport> {
        self.call(|session, now| Ok(session.migrate_v1(&sources.read()?, now)?.into()))
    }
}
