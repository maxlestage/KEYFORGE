//! La synchronisation par le trousseau iCloud (contrat, § 11) : appliquer une fusion à la base, et
//! ce que l'appareil en retient.
//!
//! La fusion elle-même est dans `keyforge-sync`. Ici :
//!
//! - son **état** ([`Memory`]) est rangé dans la base, scellé, en morceaux de quelques kilo-octets :
//!   effacer une entrée ne récrit que le sien, pas les 600 Kio d'un coffre de 5 000 entrées. Il est
//!   écrit dans la transaction de ce qu'il décrit, et n'est ni sauvegardé, ni exporté ;
//! - les **suppressions** y sont inscrites par [`Change::settle`], synchronisation active ou non ;
//! - [`Session::sync`] applique le plan en une transaction, et rend ce qui reste à écrire dans le
//!   trousseau.
//!
//! L'app et KeyForge 1 : [`Session::migrate_v1`] à la première ouverture, puis l'ancien coffre iCloud
//! est donné à chaque [`Session::sync`] tant qu'il existe. Les deux partagent la même mémoire : dans
//! n'importe quel ordre, autant de fois qu'on veut, le résultat est le même.

use crate::change::Change;
use crate::migration::OldCloud;
use crate::preferences::{SHARED, from_shared, to_shared};
use crate::{CoreError, ErrorCode, Result, Session, V1Sources};
use keyforge_domain::{EventKind, Id, Item, Millis, Project, SecretString, Settings, SyncPart, Vault};
use keyforge_sync::{Element, Ignored, Kind, Legacy, Local, Plan, SyncKey, SyncState, Write, plan};
use keyforge_vault::{ItemFilter, VaultTx};
use std::collections::BTreeMap;

/// Ce que [`Session::sync`] a fait ici, et ce qu'il reste à faire dans le trousseau.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Les éléments à écrire, dans cet ordre. Une coupure ne perd rien : la prochaine fusion les
    /// rend de nouveau.
    pub publish: Vec<Element>,
    /// Les éléments à effacer, ensuite : des traces qui ont fait leur temps.
    pub unpublish: Vec<String>,
    /// Ce qui a été laissé de côté, et pourquoi. Ne jamais effacer ces éléments.
    pub ignored: Vec<Ignored>,
    /// Les enregistrements créés ou modifiés ici par les autres appareils.
    pub received: usize,
    /// Les enregistrements effacés ici par les autres appareils.
    pub deleted: usize,
    /// Les changements d'ici qui partent vers les autres.
    pub sent: usize,
    /// Vrai si l'instantané du remplissage automatique est à refaire.
    pub autofill: bool,
    /// Vrai si les réglages ont changé : relire la politique et les préférences.
    pub settings: bool,
    /// Pourquoi l'ancien coffre iCloud de KeyForge 1 n'a pas pu être lu. Le reste est synchronisé,
    /// et rien n'en a été tenu pour supprimé.
    pub keyforge_1: Option<CoreError>,
}

impl Session {
    /// Fusionne la base et le trousseau iCloud. En **une** transaction : ce qui vient des autres
    /// appareils, l'historique de ce qui est remplacé, l'état et une seule ligne de journal.
    ///
    /// - `key` : la clé du trousseau iCloud ([`SyncKey::from_bytes`]) ; s'il n'en a pas,
    ///   [`SyncKey::propose`] dit laquelle y ranger, ou d'attendre.
    /// - `elements` : **tous** les éléments du trousseau. Une lecture en échec doit arrêter
    ///   l'appelant, pas devenir une liste vide.
    /// - `sources` : de KeyForge 1, seuls le coffre iCloud et les clés servent ici.
    ///
    /// Ensuite, dans cet ordre : ranger [`Session::generation`], écrire [`SyncReport::publish`],
    /// effacer [`SyncReport::unpublish`]. La refaire ne change rien.
    pub fn sync(
        &mut self,
        key: &SyncKey,
        elements: &[Element],
        sources: &V1Sources,
        now: Millis,
    ) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        let old = OldCloud::load(self, sources, now).unwrap_or_else(|error| {
            report.keyforge_1 = Some(error);
            None
        });
        let mut memory = self.memory()?;
        let was_active = memory.state.is_active();
        let engine = self.engine()?;
        let vaults: Vec<Vault> = engine.vaults().into_iter().cloned().collect();
        let items: Vec<Item> = engine.items(&ItemFilter::everything()).into_iter().cloned().collect();
        let projects = engine.all::<Project>()?;
        let settings = engine.get::<Settings>(Settings::ID)?;
        let settings = settings.map(|own| Settings { values: to_shared(own.values), ..own });
        let local = Local {
            vaults: &vaults,
            items: &items,
            projects: &projects,
            settings: settings.as_ref(),
            shared_settings: &SHARED,
        };
        let legacy = old.as_ref().map_or_else(Legacy::default, OldCloud::legacy);
        let plan = plan(key, &memory.state, &local, &legacy, elements, now)?;
        memory.state = plan.state.clone();

        self.change(now, |change| {
            change.unremarkable();
            change.apply_merge(&plan, memory)?;
            if let Some(old) = old {
                old.keep(change, &plan.ignored)?;
            }
            match plan.write.len() + plan.remove.len() {
                0 => Ok(()),
                changed => change.log(EventKind::Synced, None, Some(changed as u64)),
            }
        })?;
        if !plan.remove.is_empty() {
            // Sans leur clé, effacée avec l'entrée, les fichiers restants sont illisibles.
            let _ = self.sweep();
        }
        report.received = plan.write.len();
        report.deleted = plan.remove.len();
        report.sent = plan.publish.len();
        // Une passkey dit aux sites si elle est synchronisée : le premier passage compte aussi.
        report.autofill = !was_active
            || plan.write.iter().any(|write| matches!(write, Write::Item(_)))
            || plan.remove.iter().any(|(kind, _)| *kind == Kind::Item);
        report.settings = plan.write.iter().any(|write| matches!(write, Write::Settings(_)));
        (report.publish, report.unpublish, report.ignored) = (plan.publish, plan.unpublish, plan.ignored);
        Ok(report)
    }

    /// Vrai si cet appareil synchronise.
    pub fn is_syncing(&self) -> Result<bool> {
        Ok(self.sync_head()?.is_active())
    }

    /// La synchronisation est coupée, ici ou depuis un autre appareil : le trousseau n'a plus de
    /// clé. Le coffre reste entier, et ses suppressions sont gardées pour un éventuel retour.
    /// Ensuite, refaire l'instantané du remplissage automatique.
    pub fn leave_sync(&mut self, now: Millis) -> Result<()> {
        if !self.is_syncing()? {
            return Ok(());
        }
        self.change(now, |change| {
            change.sync_state()?.leave();
            change.unremarkable();
            Ok(())
        })
    }

    /// Refuse ([`ErrorCode::Refused`]) si cet appareil doit synchroniser avant de restaurer une
    /// sauvegarde. À appeler avant [`Session::preview_restore`], avec la clé du trousseau iCloud
    /// (`None` : la synchronisation est coupée).
    ///
    /// Sans cela, l'aperçu tairait ce que le compte contient déjà, et « Remplacer » ne remplacerait
    /// que ce qui est ici. Rien ne serait perdu pour autant : une entrée restaurée l'emporte sur
    /// les suppressions d'avant la restauration, et un contenu plus récent du compte l'emporte
    /// sur elle.
    pub fn check_ready_to_restore(&self, key: Option<&SyncKey>) -> Result<()> {
        match key {
            Some(key) if !self.sync_head()?.has_merged(key) => Err(CoreError::new(
                ErrorCode::Refused,
                "synchroniser d'abord cet appareil avec iCloud, puis restaurer la sauvegarde",
            )),
            _ => Ok(()),
        }
    }

    fn sync_head(&self) -> Result<SyncState> {
        Ok(Memory::load([0], |id| Ok(self.engine()?.get(id)?))?.state)
    }

    fn memory(&self) -> Result<Memory> {
        Memory::load(0..=SyncState::LAST_PART, |id| Ok(self.engine()?.get(id)?))
    }

    /// Les suppressions connues, pour les tests.
    #[cfg(test)]
    pub(crate) fn sync_state(&self) -> SyncState {
        self.memory().unwrap().state
    }
}

impl Change<'_, '_> {
    /// Écrit et efface ce que dit la fusion, dans le seul ordre que la base accepte : un coffre
    /// avant ses entrées, une entrée avant ses versions, et l'inverse pour effacer.
    fn apply_merge(&mut self, plan: &Plan, memory: Memory) -> Result<()> {
        for write in &plan.write {
            match write {
                Write::Vault(vault) => self.tx.put(vault)?,
                Write::Project(project) => self.tx.put(project)?,
                Write::Item(item) => self.tx.put(item)?,
                Write::Settings(settings) => self.put_settings(from_shared(settings.values.clone())?)?,
            }
        }
        for revision in &plan.history {
            self.tx.add_revision(revision.clone())?;
        }
        for (kind, id) in &plan.remove {
            match kind {
                Kind::Vault => self.tx.delete_vault(*id)?,
                Kind::Item => self.tx.purge(*id)?,
                Kind::Project => drop(self.tx.remove::<Project>(*id)?),
                // Une fusion ne les efface jamais.
                Kind::Settings => {}
            }
        }
        self.merged(memory);
        Ok(())
    }
}

/// L'état de la synchronisation, et ce que la base en contient déjà.
pub(crate) struct Memory {
    pub(crate) state: SyncState,
    /// L'état tel qu'il a été lu : inchangé, rien n'est écrit.
    read: SyncState,
    stored: BTreeMap<u8, SecretString>,
}

impl Memory {
    /// Lit ces morceaux de l'état. `get` rend un enregistrement de la base.
    pub(crate) fn load(
        parts: impl IntoIterator<Item = u8>,
        get: impl Fn(Id) -> Result<Option<SyncPart>>,
    ) -> Result<Self> {
        let mut stored = BTreeMap::new();
        for number in parts {
            if let Some(part) = get(SyncPart::id_of(number))? {
                stored.insert(number, part.state);
            }
        }
        let state = SyncState::from_parts(stored.values().map(|part| part.expose().as_bytes()))?;
        Ok(Memory { read: state.clone(), state, stored })
    }

    /// Écrit les morceaux qui ont changé.
    pub(crate) fn store(&self, tx: &mut VaultTx<'_>) -> Result<()> {
        if self.state == self.read {
            return Ok(());
        }
        let parts = self.state.to_parts()?;
        for (number, bytes) in &parts {
            let text = core::str::from_utf8(bytes).map_err(|_| keyforge_sync::SyncError::State)?;
            if self.stored.get(number).is_none_or(|stored| stored.expose() != text) {
                tx.put(&SyncPart { id: SyncPart::id_of(*number), state: text.into() })?;
            }
        }
        for number in self.stored.keys().filter(|number| !parts.contains_key(number)) {
            tx.remove::<SyncPart>(SyncPart::id_of(*number))?;
        }
        Ok(())
    }
}
