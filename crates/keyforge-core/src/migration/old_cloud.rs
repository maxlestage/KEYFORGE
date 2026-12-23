//! L'ancien coffre iCloud, relu à chaque synchronisation tant qu'il existe : un autre appareil peut
//! être resté sous KeyForge 1, et continuer d'y écrire.

use super::merge::{self, Seen};
use super::{MigrationReport, Run, V1Sources, Written, check, load_vault, named};
use crate::change::Change;
use crate::{CoreError, Result, Session};
use keyforge_domain::{Id, Item, Millis};
use keyforge_formats::{ItemV1, VaultV1};
use keyforge_sync::{Ignored, Legacy};
use std::collections::HashSet;

/// L'ancien coffre iCloud, prêt pour une fusion.
///
/// Ce qui n'a pas d'identifiant lisible reste à [`Session::migrate_v1`] : chaque appareil lui en
/// donnerait un différent.
pub(crate) struct OldCloud {
    seen: Seen,
    home: Id,
    items: Vec<Item>,
    deleted: Vec<(Id, Millis)>,
    /// Les versions que cette base n'a pas encore reprises, la plus récente de chaque entrée
    /// d'abord.
    unseen: Vec<(Id, ItemV1)>,
}

impl OldCloud {
    /// Lit l'ancien coffre iCloud. `None` : il n'existe pas.
    pub(crate) fn load(session: &Session, sources: &V1Sources, now: Millis) -> Result<Option<Self>> {
        if sources.cloud_vault.is_none() {
            return Ok(None);
        }
        let keys = [sources.cloud_key.as_ref(), sources.key.as_ref()];
        let cloud = load_vault(sources.cloud_vault.as_ref(), &keys)
            .map_err(|error| named("le coffre iCloud de KeyForge 1", error))?;
        let engine = session.engine()?;
        let home = engine.vaults().first().map(|vault| vault.id).ok_or_else(CoreError::not_found)?;
        let mut report = MigrationReport::default();
        let seen = Seen::load(&session.settings()?, engine.database());
        let mut run = Run { seen, written: Written::default(), home, report: &mut report };
        let nothing =
            VaultV1 { items: Vec::new(), deleted: Vec::new(), unknown: Vec::new(), ..cloud.clone() };
        let (mut items, mut deleted, mut unseen) = (Vec::new(), Vec::new(), Vec::new());
        for fate in merge::merge(&nothing, &cloud) {
            let Some(id) = fate.id else { continue };
            if let Some(at) = fate.deleted
                && !run.seen.contains(merge::deletion_token(id, at))
            {
                deleted.push((id, at));
            }
            let is_new = |version: &ItemV1| !run.seen.contains(merge::version_token(version));
            unseen.extend(fate.versions.iter().filter(|v| is_new(v)).map(|v| (id, (*v).clone())));
            if let Some(newest) = fate.versions.first() {
                items.push(run.convert(newest, now, false)?);
            }
        }
        Ok(Some(OldCloud { seen: run.seen, home, items, deleted, unseen }))
    }

    /// Ce que la fusion en reçoit.
    pub(crate) fn legacy(&self) -> Legacy<'_> {
        Legacy { items: &self.items, deleted: &self.deleted }
    }

    /// Après la fusion : verse à l'historique ce qu'elle a écarté parce que plus ancien, et retient
    /// ce qui est désormais repris, pour [`Session::migrate_v1`] comme pour la prochaine fois.
    pub(crate) fn keep(self, change: &mut Change<'_, '_>, ignored: &[Ignored]) -> Result<()> {
        let ignored: HashSet<Id> = ignored.iter().filter_map(|ignored| ignored.id).collect();
        let mut report = MigrationReport::default();
        let mut run =
            Run { seen: self.seen, written: Written::default(), home: self.home, report: &mut report };
        for (id, version) in self.unseen.iter().filter(|(id, _)| !ignored.contains(id)) {
            let current = change.tx.item(*id);
            // La même date, et tout y est : c'est elle que la fusion vient de retenir.
            let kept =
                |item: &Item| version.updated_at == Some(item.updated_at) && check::carries(item, version);
            if current.is_some_and(|item| !kept(item)) {
                run.older(change, *id, version)?;
            }
            run.seen.insert(merge::version_token(version));
        }
        for (id, at) in self.deleted.iter().filter(|(id, _)| !ignored.contains(id)) {
            if change.tx.item(*id).is_some() {
                run.seen.insert(merge::deletion_token(*id, *at));
            }
        }
        if run.seen.changed() {
            run.seen.store(change)?;
        }
        Ok(())
    }
}
