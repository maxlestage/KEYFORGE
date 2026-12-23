//! Reprise de KeyForge 1 : lire toutes les sources, fusionner, écrire en une transaction, relire.
//!
//! La reprise se rejoue autant de fois qu'il faut : après une coupure, et à chaque ouverture tant
//! que l'ancien coffre iCloud existe, car un autre appareil peut encore y écrire. Le coffre retient
//! donc chaque **version** déjà reprise ([`merge::Seen`]). Une version connue n'est plus jamais
//! reprise, même si son entrée a été effacée depuis ; une version nouvelle l'est toujours, dans
//! l'entrée ou dans son historique.
//!
//! La fusion d'iCloud lit le même ancien coffre ([`OldCloud`]) et partage cette mémoire. La reprise,
//! elle, consulte les suppressions connues de l'état : une entrée effacée, ici ou sur un autre
//! appareil, ne revient que si KeyForge 1 l'a modifiée depuis. Une suppression faite dans KeyForge 1
//! met à la corbeille, jamais plus.

mod check;
mod merge;
mod old_cloud;
#[cfg(test)]
mod tests;

use crate::change::Change;
use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_crypto::{CryptoError, SymmetricKey};
use keyforge_domain::{
    EventKind, Id, Identity, Item, KeyMaterial, Millis, Revision, SecretBytes, SecretString,
};
use keyforge_formats::{FormatError, ItemV1, Notice, Source, Target, VaultV1, decode_vault_v1};
use keyforge_identity::{NewIdentity, brocolis, legacy};
use keyforge_sync::adopt_keyforge_1;
use keyforge_vault::HISTORY_MAX;
use merge::{Fate, Seen};

pub(crate) use merge::take_memory;
pub(crate) use old_cloud::OldCloud;

/// Le nom de l'identité reprise.
const IDENTITY_NAME: &str = "KeyForge 1";

/// Ce que KeyForge 1 a laissé dans le trousseau. `None` : l'élément **n'existe pas** ; un élément
/// que le trousseau n'a pas pu lire doit arrêter l'appelant, pas devenir `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct V1Sources {
    /// Le coffre de l'appareil : scellé, ou en clair (premières versions).
    pub vault: Option<SecretBytes>,
    /// Sa clé, rendue par la Secure Enclave si elle y était.
    pub key: Option<SymmetricKey>,
    /// Le coffre du trousseau iCloud.
    pub cloud_vault: Option<SecretBytes>,
    /// La clé du trousseau iCloud. Elle ouvre aussi le coffre de l'appareil, si celui-ci rejoignait
    /// la synchronisation quand KeyForge 1 a été interrompu.
    pub cloud_key: Option<SymmetricKey>,
    /// L'identité post-quantique (le JSON d'un `BrocolisDevice`).
    pub identity: Option<SecretBytes>,
    /// Les réglages : un objet JSON, sous leurs noms de `UserDefaults`.
    pub settings: Option<String>,
}

/// Ce que [`Session::migrate_v1`] a fait. Sans secret ni titre : il peut s'afficher et se garder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationReport {
    /// Les entrées lues dans le coffre de l'appareil.
    pub read_local: usize,
    /// Les entrées lues dans le coffre iCloud.
    pub read_cloud: usize,
    /// Les entrées créées.
    pub created: usize,
    /// Les entrées déjà là, remplacées par une version plus récente de KeyForge 1.
    pub updated: usize,
    /// Les entrées mises à la corbeille, parce que KeyForge 1 les a supprimées sur un autre appareil.
    pub trashed: usize,
    /// Les entrées laissées telles quelles : déjà reprises, ou plus récentes ici.
    pub unchanged: usize,
    /// Les entrées reprises auparavant, puis effacées par l'utilisateur, ici ou sur un autre appareil :
    /// elles ne reviennent pas.
    pub erased: usize,
    /// Les entrées supprimées dans KeyForge 1, donc pas reprises.
    pub deleted: usize,
    /// Les versions plus anciennes, d'un des deux coffres, gardées dans l'historique.
    pub history: usize,
    /// Ce qui a changé de place ou de forme dans les entrées créées ou remplacées. Rien n'est
    /// perdu : la donnée d'origine est dans l'entrée.
    pub notices: Vec<Notice>,
    /// L'identité post-quantique dans KeyForge 2, reprise à l'instant ou auparavant.
    pub identity: Option<Id>,
    /// Vrai si les réglages viennent d'être repris.
    pub settings: bool,
    /// Vrai si, relus depuis le disque, l'ancien coffre et l'ancienne identité sont entièrement dans
    /// le nouveau. Sinon, ne rien effacer de KeyForge 1.
    pub verified: bool,
}

/// Les sources, lues et prêtes à fusionner.
struct Loaded {
    local: VaultV1,
    cloud: VaultV1,
    identity: Option<NewIdentity>,
    settings: Option<serde_json::Map<String, serde_json::Value>>,
}

/// Ce qui a été écrit, à relire.
#[derive(Default)]
struct Written {
    /// Les entrées de KeyForge 1, avec leur entrée et, si elle est passée, sa version.
    items: Vec<(Id, Option<Id>, ItemV1)>,
    /// Les données qui n'étaient pas des entrées, gardées dans des notes.
    notes: Vec<(Id, SecretString)>,
}

impl Session {
    /// Reprend les données de KeyForge 1, en une transaction, puis les relit.
    ///
    /// - Les coffres de l'appareil et d'iCloud sont fusionnés comme le faisait KeyForge 1 : la
    ///   modification la plus récente l'emporte, suppressions comprises. L'autre version va dans
    ///   l'historique de l'entrée.
    /// - Identifiants, dates, favoris et codes de validation sont gardés.
    /// - Une source illisible arrête tout **avant la moindre écriture** ; le message la nomme. Pour
    ///   continuer sans elle, si l'utilisateur l'accepte, rappeler sans la donner.
    /// - Rejouer la reprise n'ajoute rien, n'écrase rien de plus récent et ne fait pas revenir ce
    ///   que l'utilisateur a effacé depuis, ici ou sur un appareil synchronisé.
    /// - Une entrée supprimée dans KeyForge 1 et encore ici va à la corbeille ; elle n'est jamais
    ///   effacée directement.
    ///
    /// Synchronisation active : la rappeler à chaque ouverture est inutile ; [`Session::sync`] relit
    /// lui-même l'ancien coffre iCloud. Le faire quand même ne change rien.
    ///
    /// Rien de KeyForge 1 n'est effacé ici. L'app ne le fait que si le rapport est
    /// [`MigrationReport::verified`] **et** que le nouveau coffre a été rouvert avec succès lors d'un
    /// autre lancement.
    pub fn migrate_v1(&mut self, sources: &V1Sources, now: Millis) -> Result<MigrationReport> {
        let Loaded { mut local, mut cloud, identity, settings } = load(sources, now)?;
        let unknown = [core::mem::take(&mut local.unknown), core::mem::take(&mut cloud.unknown)].concat();
        let mut report = MigrationReport {
            read_local: local.items.len(),
            read_cloud: cloud.items.len(),
            ..MigrationReport::default()
        };
        let seen = Seen::load(&self.settings()?, self.engine()?.database());
        let vaults = self.engine()?.vaults();
        let home = vaults.first().map(|vault| vault.id).ok_or_else(CoreError::not_found)?;
        let mut run = Run { seen, written: Written::default(), home, report: &mut report };
        let fates = merge::merge(&local, &cloud);

        let written = self.change(now, |change| {
            let mut trashed = Vec::new();
            for fate in &fates {
                run.item(change, fate, &mut trashed)?;
            }
            run.notes(change, unknown)?;
            if let Some(identity) = &identity {
                run.identity(change, identity)?;
            }
            if let Some(old) = &settings
                && change.adopt_v1_settings(old)?
            {
                run.report.settings = true;
                change.log(EventKind::SettingsChanged, None, None)?;
            }
            run.finish(change, &trashed)
        })?;
        // Ce qui est écrit l'est : une relecture impossible se dit, sans faire croire à un échec.
        report.verified = self.reread(&fates, &written, identity.as_ref()).unwrap_or(false);
        Ok(report)
    }

    /// Relit le coffre depuis le disque et le compare à KeyForge 1.
    fn reread(
        &mut self,
        fates: &[Fate<'_>],
        written: &Written,
        identity: Option<&NewIdentity>,
    ) -> Result<bool> {
        self.verify()?;
        let engine = self.engine()?;
        for (id, revision, source) in &written.items {
            let item = match revision {
                Some(revision) => match engine.get::<Revision>(*revision)? {
                    Some(revision) => Some(revision.item),
                    // Au-delà de la borne, les plus anciennes versions s'en vont, comme toujours.
                    None if engine.revisions(*id)?.len() >= HISTORY_MAX => continue,
                    None => None,
                },
                None => engine.get::<Item>(*id)?.filter(|item| check::same_state(item, source)),
            };
            if !item.is_some_and(|item| check::carries(&item, source)) {
                return Ok(false);
            }
        }
        for (id, json) in &written.notes {
            if !engine.get::<Item>(*id)?.is_some_and(|item| check::is_note_of(&item, json.expose())) {
                return Ok(false);
            }
        }
        // Les entrées reprises auparavant, et que personne n'a touchées depuis.
        for fate in fates.iter().filter(|fate| fate.deleted.is_none()) {
            let Some(item) = fate.id.map(|id| engine.get::<Item>(id)).transpose()?.flatten() else {
                continue;
            };
            let same_date: Vec<_> =
                fate.versions.iter().filter(|version| version.updated_at == Some(item.updated_at)).collect();
            let kept = |item: &Item| same_date.iter().any(|version| check::carries(item, version));
            if same_date.is_empty() || kept(&item) {
                continue;
            }
            // À la même date, la synchronisation a pu retenir la version d'un autre appareil : la
            // nôtre est alors dans l'historique.
            let revisions = engine.revisions(item.id)?;
            if revisions.len() < HISTORY_MAX && !revisions.iter().any(|revision| kept(&revision.item)) {
                return Ok(false);
            }
        }
        let Some(source) = identity else { return Ok(true) };
        let Some(found) = same_identity(engine.all::<Identity>()?, source) else {
            // Effacée depuis par l'utilisateur.
            return Ok(true);
        };
        let key =
            found.private_keys.first().map(|key| engine.get::<KeyMaterial>(*key)).transpose()?.flatten();
        Ok(key.is_some_and(|key| brocolis::open(&found, &key).is_ok()))
    }
}

/// Une reprise en cours.
struct Run<'r> {
    seen: Seen,
    written: Written,
    home: Id,
    report: &'r mut MigrationReport,
}

impl Run<'_> {
    /// Applique à une entrée le résultat de la fusion.
    fn item(&mut self, change: &mut Change<'_, '_>, fate: &Fate<'_>, trashed: &mut Vec<Id>) -> Result<()> {
        let current = fate.id.and_then(|id| change.tx.item(id)).cloned();
        // La date convenue entre les appareils peut dépasser celle de l'entrée : une restauration, ou
        // une horloge en retard.
        let dated = match &current {
            Some(item) => item.updated_at.max(change.sync_state()?.agreed_at(item.id).unwrap_or_default()),
            None => Millis(0),
        };
        if let (Some(id), Some(at)) = (fate.id, fate.deleted) {
            match current {
                Some(item) => {
                    let restored = change.sync_state()?.restored_at(id).is_some_and(|back| back >= at);
                    // Une suppression ne compte qu'une fois : l'utilisateur a pu la défaire. Même
                    // sans effet, parce que l'entrée est déjà à la corbeille, elle a compté.
                    let new = self.seen.insert(merge::deletion_token(id, at));
                    if new && !restored && dated <= at && item.trashed_at.is_none() {
                        // Trente jours à compter d'aujourd'hui, mais la date de la suppression :
                        // celle qu'aura tout autre appareil, et qu'une restauration dépasse.
                        change.tx.put(&Item { trashed_at: Some(change.now), updated_at: at, ..item })?;
                        trashed.push(id);
                        self.report.trashed += 1;
                    } else {
                        self.report.unchanged += 1;
                    }
                }
                None => {
                    self.report.deleted += usize::from(!fate.versions.is_empty());
                    // Un autre appareil l'a peut-être encore, et l'enverra.
                    change.sync_state()?.deleted_in_keyforge_1(id, at);
                }
            }
            for version in &fate.versions {
                self.seen.insert(merge::version_token(version));
            }
            return Ok(());
        }
        let Some((winner, older)) = fate.versions.split_first() else { return Ok(()) };
        let new = self.seen.insert(merge::version_token(winner));
        let erased = match (&current, fate.id, winner.updated_at) {
            (None, Some(id), Some(at)) => change.sync_state()?.deleted_at(id).is_some_and(|gone| gone >= at),
            _ => false,
        };
        let id = match current {
            // Reprise auparavant. Absente, elle a été effacée depuis, ici ou sur un autre appareil ;
            // sans identifiant, elle est sous un autre.
            None if !new || erased => {
                let count =
                    if fate.id.is_some() { &mut self.report.erased } else { &mut self.report.unchanged };
                *count += 1;
                return Ok(());
            }
            None => {
                let item = self.convert(winner, change.now, true)?;
                change.tx.put(&item)?;
                self.report.created += 1;
                self.written.items.push((item.id, None, (*winner).clone()));
                item.id
            }
            Some(item) if new && winner.updated_at.is_some_and(|at| at > dated) => {
                let updated = adopt_keyforge_1(&item, &self.convert(winner, change.now, true)?);
                // L'ancien contenu passe dans l'historique ; puis la date d'origine est remise.
                change.tx.save_item(updated.clone(), change.now)?;
                change.tx.put(&updated)?;
                self.report.updated += 1;
                self.written.items.push((item.id, None, (*winner).clone()));
                item.id
            }
            Some(item) => {
                if new {
                    self.older(change, item.id, winner)?;
                }
                self.report.unchanged += 1;
                item.id
            }
        };
        for version in older {
            if self.seen.insert(merge::version_token(version)) {
                self.older(change, id, version)?;
            }
        }
        Ok(())
    }

    /// Garde une version plus ancienne dans l'historique, si l'entrée ne dit pas déjà la même chose.
    fn older(&mut self, change: &mut Change<'_, '_>, id: Id, version: &ItemV1) -> Result<()> {
        let current = change.tx.item(id).ok_or_else(CoreError::not_found)?;
        if check::same(current, version) {
            return Ok(());
        }
        let vault = current.vault;
        let item = Item { id, vault, ..self.convert(version, change.now, false)? };
        let revision = Revision { id: Id::random(), replaced_at: item.updated_at, item };
        change.tx.put(&revision)?;
        self.report.history += 1;
        self.written.items.push((id, Some(revision.id), version.clone()));
        Ok(())
    }

    /// Garde dans des notes ce qui n'était pas une entrée.
    fn notes(&mut self, change: &mut Change<'_, '_>, unknown: Vec<SecretString>) -> Result<()> {
        for json in unknown {
            if !self.seen.insert(merge::text_token(json.expose())) {
                continue;
            }
            let item = self.import(Vec::new(), vec![json.clone()], change.now, true)?;
            change.tx.put(&item)?;
            self.report.created += 1;
            self.written.notes.push((item.id, json));
        }
        Ok(())
    }

    fn identity(&mut self, change: &mut Change<'_, '_>, new: &NewIdentity) -> Result<()> {
        let known = same_identity(change.tx.all::<Identity>()?, new).map(|identity| identity.id);
        let unseen = self.seen.insert(merge::text_token(&new.identity.fingerprint));
        self.report.identity = known;
        if known.is_none() && unseen {
            change.tx.put(&new.identity)?;
            change.tx.put(&new.material)?;
            change.log(EventKind::IdentityCreated, Some(new.identity.id), None)?;
            self.report.identity = Some(new.identity.id);
        }
        Ok(())
    }

    /// Range la mémoire des versions reprises, et journalise.
    fn finish(self, change: &mut Change<'_, '_>, trashed: &[Id]) -> Result<Written> {
        change.log_items(EventKind::ItemTrashed, trashed)?;
        if self.seen.changed() {
            self.seen.store(change)?;
            let count = self.report.created + self.report.updated + self.report.history;
            if count > 0 || !change.logged() {
                change.log(EventKind::Imported, None, Some(count as u64))?;
            }
        }
        // Sinon, au plus des suppressions apprises, sans effet ici.
        change.unremarkable();
        Ok(self.written)
    }

    fn convert(&mut self, version: &ItemV1, now: Millis, notify: bool) -> Result<Item> {
        let mut item = self.import(vec![version.clone()], Vec::new(), now, notify)?;
        if version.updated_at.or(version.created_at).is_none() {
            // Datée d'aujourd'hui, elle l'emporterait sur ce qu'un autre appareil en a fait depuis.
            item.updated_at = Millis(0);
        }
        Ok(item)
    }

    /// Convertit une seule donnée de KeyForge 1. Ce qui n'a pas de place va dans un champ libre.
    fn import(
        &mut self,
        items: Vec<ItemV1>,
        unknown: Vec<SecretString>,
        now: Millis,
        notify: bool,
    ) -> Result<Item> {
        let vault = VaultV1 {
            source: Source::KeyForge1Vault,
            items,
            deleted: Vec::new(),
            exported_at: None,
            unknown,
        };
        let mut import = vault.into_import(&Target { vault: self.home, now })?;
        if notify {
            self.report.notices.append(&mut import.report.notices);
        }
        import.items.pop().ok_or_else(|| {
            CoreError::new(ErrorCode::Internal, "une entrée de KeyForge 1 n'a pas pu être convertie")
        })
    }
}

fn same_identity(known: Vec<Identity>, new: &NewIdentity) -> Option<Identity> {
    known.into_iter().find(|identity| {
        identity.identity_type == new.identity.identity_type
            && identity.fingerprint == new.identity.fingerprint
    })
}

/// Une donnée laissée par KeyForge 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum V1Source {
    /// Le coffre de l'appareil.
    Vault,
    /// Sa clé.
    Key,
    /// Le coffre du trousseau iCloud.
    CloudVault,
    /// Sa clé.
    CloudKey,
    /// L'identité post-quantique.
    Identity,
    /// Les réglages.
    Settings,
}

impl V1Source {
    /// La même erreur, qui dit de quoi elle parle.
    pub fn blame(self, error: CoreError) -> CoreError {
        let fact = match self {
            V1Source::Vault => "le coffre de KeyForge 1 sur cet appareil ne se lit pas",
            V1Source::Key => "la clé du coffre de KeyForge 1 sur cet appareil ne l'ouvre pas",
            V1Source::CloudVault => "le coffre iCloud de KeyForge 1 ne se lit pas",
            V1Source::CloudKey => "la clé iCloud de KeyForge 1 n'ouvre pas son coffre iCloud",
            V1Source::Identity => "l'identité de KeyForge 1 ne se lit pas",
            V1Source::Settings => "les réglages de KeyForge 1 ne se lisent pas",
        };
        CoreError::new(error.code, format!("{fact} : {}", error.message))
    }
}

/// Une source de KeyForge 1 qui ne se lit pas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableV1Source {
    /// Laquelle. Quand un coffre est intact mais que sa clé ne l'ouvre pas, c'est la clé, présente ou non,
    /// qui est nommée : un coffre dont le chiffré est altéré ne s'en distingue pas.
    pub source: V1Source,
    /// Pourquoi ; le message nomme aussi la source.
    pub error: CoreError,
}

/// **Toutes** les sources qui ne se lisent pas, sans rien écrire : ce qui ferait échouer
/// [`Session::migrate_v1`], qui ne nomme que la première. Vide : la reprise peut se faire.
pub fn unreadable_v1_sources(sources: &V1Sources, now: Millis) -> Vec<UnreadableV1Source> {
    [
        load_local(sources).err(),
        load_cloud(sources).err(),
        load_identity(sources, now).err(),
        load_settings(sources).err(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

type Read<T> = core::result::Result<T, UnreadableV1Source>;

fn unreadable(source: V1Source) -> impl Fn(CoreError) -> UnreadableV1Source {
    move |error| UnreadableV1Source { source, error: source.blame(error) }
}

/// Lit toutes les sources. La première illisible arrête tout, et l'erreur la nomme.
fn load(sources: &V1Sources, now: Millis) -> Result<Loaded> {
    let load = || {
        Ok::<_, UnreadableV1Source>(Loaded {
            local: load_local(sources)?,
            cloud: load_cloud(sources)?,
            identity: load_identity(sources, now)?,
            settings: load_settings(sources)?,
        })
    };
    load().map_err(|unreadable| unreadable.error)
}

fn load_local(sources: &V1Sources) -> Read<VaultV1> {
    let keys = [sources.key.as_ref(), sources.cloud_key.as_ref()];
    load_vault(sources.vault.as_ref(), &keys).map_err(|error| in_vault(V1Source::Vault, V1Source::Key, error))
}

fn load_cloud(sources: &V1Sources) -> Read<VaultV1> {
    // La clé commune est aussi gardée sur l'appareil.
    let keys = [sources.cloud_key.as_ref(), sources.key.as_ref()];
    load_vault(sources.cloud_vault.as_ref(), &keys)
        .map_err(|error| in_vault(V1Source::CloudVault, V1Source::CloudKey, error))
}

fn in_vault(vault: V1Source, key: V1Source, error: CoreError) -> UnreadableV1Source {
    unreadable(if error.code == ErrorCode::WrongKey { key } else { vault })(error)
}

fn load_identity(sources: &V1Sources, now: Millis) -> Read<Option<NewIdentity>> {
    let Some(json) = &sources.identity else { return Ok(None) };
    let import = legacy::import_device(json, IDENTITY_NAME, now);
    import.map(|import| Some(import.new)).map_err(|error| unreadable(V1Source::Identity)(error.into()))
}

fn load_settings(sources: &V1Sources) -> Read<Option<serde_json::Map<String, serde_json::Value>>> {
    let Some(json) = &sources.settings else { return Ok(None) };
    let damaged = |_| CoreError::new(ErrorCode::Damaged, "ce n'est pas un objet JSON");
    serde_json::from_str(json).map(Some).map_err(damaged).map_err(unreadable(V1Source::Settings))
}

/// Lit un coffre avec la première clé qui l'ouvre.
fn load_vault(data: Option<&SecretBytes>, keys: &[Option<&SymmetricKey>]) -> Result<VaultV1> {
    let Some(data) = data else {
        return Ok(VaultV1 {
            source: Source::KeyForge1Vault,
            items: Vec::new(),
            deleted: Vec::new(),
            exported_at: None,
            unknown: Vec::new(),
        });
    };
    // Sans clé d'abord : un coffre en clair se lit ainsi, et un coffre scellé dit qu'il en faut une.
    let mut result = decode_vault_v1(data.expose(), None);
    for key in keys.iter().flatten() {
        if let Err(FormatError::KeyRequired | FormatError::Crypto(_)) = result {
            result = decode_vault_v1(data.expose(), Some(key));
        }
    }
    result.map_err(|error| match error {
        // C'est une clé, pas une phrase.
        FormatError::Crypto(CryptoError::Decryption) => CryptoError::Decryption.into(),
        other => other.into(),
    })
}
