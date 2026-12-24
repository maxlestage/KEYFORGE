//! Le tableau de bord : constats de sécurité, état d'ensemble, fuites connues, journal.
//!
//! Rien ici ne rend de secret : le rapport ne contient que des identifiants, le journal aussi.

use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_audit::{Filter, Summary};
use keyforge_domain::{
    BackupMode, BackupRecord, Contact, ContactStatus, Event, EventKind, Identity, IdentityStatus, Item,
    ItemKind, Millis,
};
use keyforge_files::Step;
use keyforge_guard::{EXPIRING_WITHIN_DAYS, LeakCheck, MAX_LIST_BYTES, Report, Subject};
use keyforge_vault::ItemFilter;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Le nombre de lignes du journal montrées sur le tableau de bord.
const RECENT_EVENTS: usize = 5;

/// L'état d'ensemble. Le score et les constats sont à part ([`Session::security_report`]) : ils
/// demandent de relire chaque mot de passe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overview {
    /// Les coffres.
    pub vaults: usize,
    /// Les entrées en usage, par type ; un type sans entrée est absent.
    pub items: Vec<ItemCount>,
    /// Les entrées archivées.
    pub archived: usize,
    /// Les entrées à la corbeille.
    pub trashed: usize,
    /// Les identités en service.
    pub identities: usize,
    /// Les contacts non révoqués.
    pub contacts: usize,
    /// Parmi eux, ceux dont l'empreinte n'a jamais été comparée.
    pub unverified_contacts: usize,
    /// La dernière sauvegarde **complète** ; une sélection ne rendrait pas le coffre.
    pub last_backup: Option<BackupRecord>,
    /// Ce qui a expiré ou expire dans les 30 jours, le plus pressé d'abord.
    pub deadlines: Vec<Deadline>,
    /// Les dernières lignes du journal, la plus récente d'abord.
    pub recent: Vec<Event>,
}

/// Un nombre d'entrées en usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemCount {
    /// Leur type.
    pub kind: ItemKind,
    /// Combien.
    pub count: usize,
}

/// Une échéance passée ou proche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deadline {
    /// L'entrée ou l'identité.
    pub subject: Subject,
    /// Son titre ou son nom.
    pub title: String,
    /// Quand.
    pub at: Millis,
}

impl Session {
    /// L'audit du contenu réel : les constats et un score dont chaque point perdu est expliqué.
    /// La robustesse des mots de passe est celle de l'écran d'analyse du générateur.
    pub fn security_report(&self, now: Millis) -> Result<Report> {
        let engine = self.engine()?;
        let mut items = self.all_items()?;
        for item in &mut items {
            // Reprise d'ailleurs avec sa vieille date ([`Session::import_autofill`]), une entrée n'en est pas
            // moins nouvelle ici : une sauvegarde d'avant ne l'a pas.
            item.updated_at = item.updated_at.max(item.created_at);
        }
        Ok(keyforge_guard::audit(
            &items,
            &engine.all::<Identity>()?,
            &engine.all::<Contact>()?,
            &engine.all::<BackupRecord>()?,
            now,
            |password| keyforge_generator::analyze(password).bits,
        ))
    }

    /// L'état d'ensemble.
    pub fn overview(&self, now: Millis) -> Result<Overview> {
        let engine = self.engine()?;
        let items = engine.items(&ItemFilter::everything());
        let active: Vec<&Item> = items.iter().copied().filter(|item| item.is_active()).collect();
        let trashed = items.iter().filter(|item| item.trashed_at.is_some()).count();
        let mut kinds: BTreeMap<ItemKind, usize> = BTreeMap::new();
        for item in &active {
            let count = kinds.entry(item.kind()).or_default();
            *count = count.saturating_add(1);
        }
        let mut identities = engine.all::<Identity>()?;
        identities.retain(|identity| identity.status == IdentityStatus::Active);
        let mut contacts = engine.all::<Contact>()?;
        contacts.retain(|contact| contact.status != ContactStatus::Revoked);
        let complete =
            engine.all::<BackupRecord>()?.into_iter().filter(|backup| backup.mode != BackupMode::Selective);
        Ok(Overview {
            vaults: engine.vaults().len(),
            items: kinds.into_iter().map(|(kind, count)| ItemCount { kind, count }).collect(),
            archived: items.len().saturating_sub(active.len()).saturating_sub(trashed),
            trashed,
            identities: identities.iter().filter(|identity| identity.is_usable(now)).count(),
            contacts: contacts.len(),
            unverified_contacts: contacts.iter().filter(|c| c.status == ContactStatus::Unverified).count(),
            last_backup: complete.max_by_key(|backup| backup.created_at),
            deadlines: deadlines(&active, &identities, now),
            recent: self.events(&Filter { limit: Some(RECENT_EVENTS), ..Filter::default() })?,
        })
    }

    /// Compare les mots de passe à une liste d'empreintes que l'utilisateur a téléchargée
    /// lui-même (« Have I Been Pwned », une ligne `SHA-1:nombre`). Rien n'est envoyé ni écrit.
    ///
    /// La liste entière peut faire des dizaines de gigaoctets : mettre `cancel` à vrai, depuis
    /// un autre fil, arrête la lecture ([`ErrorCode::Refused`]). C'est ce que doit faire l'app
    /// avant de verrouiller. [`Session::tracked`] la suit aussi, et l'arrête ([`ErrorCode::Cancelled`]).
    pub fn check_leaks(&self, list: &Path, cancel: &AtomicBool) -> Result<LeakCheck> {
        let items = self.all_items()?;
        let list = File::open(list)?;
        self.tracker().begin(Step::Reading, list.metadata()?.len())?;
        let list = Cancellable { inner: self.tracker().reader(list), cancel };
        let checked = keyforge_guard::check_leaks(&items, list, MAX_LIST_BYTES);
        self.tracker().check()?;
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::new(ErrorCode::Refused, "vérification interrompue"));
        }
        Ok(checked?)
    }

    /// Les lignes du journal qui répondent au filtre, de la plus récente à la plus ancienne. Le
    /// libellé d'un événement est donné par [`crate::audit::label`].
    pub fn events(&self, filter: &Filter) -> Result<Vec<Event>> {
        Ok(keyforge_audit::filter(self.journal(), filter)?.into_iter().cloned().collect())
    }

    /// Le journal filtré, résumé par type et par jour. `utc_offset_minutes` : le décalage de
    /// l'heure locale, pour que chaque jour soit celui de l'utilisateur.
    pub fn journal_summary(&self, filter: &Filter, utc_offset_minutes: i32) -> Result<Summary> {
        let events = keyforge_audit::filter(self.journal(), filter)?;
        Ok(keyforge_audit::summarize(events, utc_offset_minutes)?)
    }

    /// Efface le journal ; rend le nombre de lignes effacées. Il en reste une, qui dit que
    /// c'est arrivé : effacer ses traces en laisse une.
    pub fn clear_journal(&mut self, now: Millis) -> Result<u64> {
        self.change(now, |change| {
            let cleared = change.clear_journal()?;
            change.log(EventKind::JournalCleared, None, Some(cleared))?;
            Ok(cleared)
        })
    }

    /// Une copie de toutes les entrées, secrets compris, effacée de la mémoire après usage.
    fn all_items(&self) -> Result<Vec<Item>> {
        Ok(self.engine()?.items(&ItemFilter::everything()).into_iter().cloned().collect())
    }
}

/// Les échéances des entrées en usage et des identités en service.
fn deadlines(items: &[&Item], identities: &[Identity], now: Millis) -> Vec<Deadline> {
    let soon = now.plus_days(EXPIRING_WITHIN_DAYS);
    let of = |subject: Subject, title: &str, at: Option<Millis>| {
        let at = at.filter(|at| *at <= soon)?;
        Some(Deadline { subject, title: title.to_owned(), at })
    };
    let items =
        items.iter().filter_map(|item| of(Subject::Item(item.id), &item.title, item.effective_expiry()));
    let identities = identities.iter().filter_map(|i| of(Subject::Identity(i.id), &i.name, i.expires_at));
    let mut deadlines: Vec<Deadline> = items.chain(identities).collect();
    deadlines.sort_by(|a, b| (a.at, &a.title).cmp(&(b.at, &b.title)));
    deadlines
}

/// Un lecteur qui s'arrête quand on le lui demande.
struct Cancellable<'a, R> {
    inner: R,
    cancel: &'a AtomicBool,
}

impl<R: Read> Read for Cancellable<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Pas `Interrupted`, que les lecteurs de la bibliothèque standard réessaient.
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.inner.read(buffer)
    }
}
