//! Reprendre un instantané resté dans le trousseau : l'app a été réinstallée, ou le coffre a été mis
//! de côté. C'est peut-être la dernière copie lisible des mots de passe, des codes et des passkeys.
//!
//! Rien de ce que le coffre contient n'est perdu, rien de ce que dit l'instantané non plus : ce qui
//! n'est pas dans l'entrée est dans son historique, et deux passkeys différentes sont deux entrées.

use super::host::Host;
use super::{Action, Deposit, Entry, Ingested, Snapshot, ingested, new_login, open, snapshot_context};
use crate::backup::known_ids;
use crate::change::Change;
use crate::codes::keep_consumed;
use crate::{CoreError, ErrorCode, Result, Saved, Session};
use keyforge_auth::{Otp, OtpKind};
use keyforge_crypto::{Sha256Hasher, SymmetricKey};
use keyforge_domain::{
    self as domain, EventKind, Id, Item, ItemKind, Login, Millis, Passkey, Payload, Revision, SecretString,
};
use keyforge_vault::{HISTORY_MAX, ItemFilter, fold};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// La taille d'un instantané, scellé : le trousseau n'en porterait pas un de cette taille.
const SNAPSHOT_MAX: usize = 64 * 1024 * 1024;

/// Le nombre d'entrées d'un instantané.
const ENTRIES_MAX: usize = 100_000;

/// Ce que [`Session::import_autofill`] a repris. Sans secret : des identifiants et des nombres.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutofillImport {
    /// Les entrées créées.
    pub created: Vec<Id>,
    /// Les entrées du coffre que l'instantané a complétées, mises à jour ou sorties de la corbeille.
    /// Leur ancien contenu est dans leur historique.
    pub updated: Vec<Id>,
    /// Les entrées dont la version de l'instantané n'est pas celle qui est en place, ou pas en entier :
    /// elle est dans leur historique. Une autre passkey, elle, est rangée à côté, prête à servir ; c'est
    /// cette nouvelle entrée qui est nommée.
    pub conflicts: Vec<Id>,
    /// Ce que le coffre avait déjà, dans une entrée ou dans son historique.
    pub unchanged: usize,
    /// Ce qui ne respecte pas les règles du coffre, ou répète une entrée plus de fois que son historique
    /// n'en garde, et n'est **pas** repris. S'il y en a, garder l'instantané.
    pub refused: usize,
    /// Les dépôts, comme les rend [`Session::ingest`].
    pub deposits: Ingested,
    /// Vrai si tout a été relu sur le disque, et que rien d'accepté n'y manque. Ne jamais effacer
    /// l'instantané sans cela.
    pub verified: bool,
}

/// Une entrée de l'instantané, telle que le coffre la rangerait.
struct Found {
    item: Item,
    /// Quand elle a changé, si l'instantané le dit.
    seen: Option<Millis>,
}

/// Le sort d'une entrée de l'instantané.
#[derive(Clone, Copy)]
enum Fate {
    Created(Id),
    Updated(Id),
    Conflict(Id),
    Unchanged(Id),
    Refused,
}

impl Session {
    /// Reprend dans le coffre ouvert un instantané du remplissage automatique ([`Session::autofill_snapshot`])
    /// et les dépôts que l'app n'avait pas versés, en **une** transaction : identifiants, codes de
    /// validation et passkeys. La refaire ne change rien.
    ///
    /// `key` : la clé qui a scellé l'instantané, celle d'avant si le coffre est neuf. Un dépôt peut aussi
    /// l'avoir été par celle de la session. Ce qui est nouveau va dans `vault`.
    ///
    /// Une entrée déjà là, sous son identifiant ou avec le même contenu, n'est pas doublée. Si les deux
    /// versions diffèrent, la plus récente est en place et l'autre dans l'historique. Un code qui manquait
    /// est ajouté ; un compteur ne recule jamais. Une entrée de la corbeille en sort : la reprendre, c'est
    /// la vouloir.
    ///
    /// Un instantané altéré, trop gros, d'un autre format ou d'une version plus récente est refusé sans
    /// que rien ne change. Synchroniser d'abord, comme avant de restaurer
    /// ([`Session::check_ready_to_restore`]).
    ///
    /// Ensuite, dans cet ordre : ranger [`Session::generation`], écrire le nouvel instantané, effacer les
    /// dépôts [`Ingested::done`]. L'ancien instantané ne s'efface qu'à la demande de l'utilisateur, si
    /// [`AutofillImport::verified`] est vrai et [`AutofillImport::refused`] nul.
    pub fn import_autofill(
        &mut self,
        key: &SymmetricKey,
        snapshot: &[u8],
        deposits: &[Deposit],
        vault: Id,
        now: Millis,
    ) -> Result<AutofillImport> {
        let engine = self.engine()?;
        engine.vault(vault).ok_or_else(CoreError::not_found)?;
        if snapshot.len() > SNAPSHOT_MAX {
            return Err(too_large());
        }
        let snapshot: Snapshot = open(key, &snapshot_context(), snapshot)?;
        if snapshot.entries.len() > ENTRIES_MAX {
            return Err(too_large());
        }
        let found: Vec<Found> =
            snapshot.entries.into_iter().flat_map(|entry| entry.into_items(vault, now)).collect();
        let mut taken = known_ids(engine);
        let claimed: HashSet<Id> = found.iter().map(|found| found.item.id).collect();
        let mut book = Book { claimed, ..Book::default() };
        engine.items(&ItemFilter::everything()).into_iter().for_each(|item| book.add(item));

        let mut known = ingested(&self.settings()?);
        let mut result = AutofillImport::default();
        let mut notes = Vec::new();
        let unique: BTreeMap<Id, &Deposit> = deposits.iter().map(|deposit| (deposit.id, deposit)).collect();
        for deposit in unique.into_values() {
            if known.contains(&deposit.id) {
                result.deposits.done.push(deposit.id);
                continue;
            }
            match deposit.open(key).or_else(|_| deposit.open(&self.keys().autofill)) {
                Ok(note) => notes.push((note.at, deposit.id, note.action)),
                Err(_) => result.deposits.refused.push(deposit.id),
            }
        }
        notes.sort_by_key(|(at, id, _)| (*at, *id));
        let waiting = notes.iter().filter(|(_, id, _)| !snapshot.ingested.contains(id));
        book.pending = waiting.filter_map(|(_, _, action)| action.item()).collect();

        let mut kept = Vec::with_capacity(found.len());
        let mut result = self.change(now, |change| {
            // Où est maintenant chaque entrée de l'instantané.
            let (mut held, mut already) = (HashMap::new(), Vec::new());
            for found in &found {
                let repeated = held.contains_key(&found.item.id);
                let (ids, id) = match change.adopt(found, repeated, &mut book, &mut taken)? {
                    Fate::Created(id) => (&mut result.created, id),
                    Fate::Updated(id) => (&mut result.updated, id),
                    Fate::Conflict(id) => (&mut result.conflicts, id),
                    Fate::Unchanged(id) => (&mut already, id),
                    Fate::Refused => {
                        result.refused += 1;
                        continue;
                    }
                };
                ids.push(id);
                held.entry(found.item.id).or_insert(id);
                kept.push(found);
            }
            result.unchanged = already.len();
            change.want(&result, &already)?;
            let changed = result.created.len() + result.updated.len() + result.conflicts.len();
            if changed > 0 {
                change.log(EventKind::Imported, Some(vault), Some(changed as u64))?;
            }

            // Un dépôt que l'instantané contient déjà a fait son effet, tant que son entrée y est ; un
            // identifiant neuf que le coffre a déjà ailleurs aussi.
            let (mut included, mut left) = (0, Vec::new());
            for (at, id, action) in notes {
                let there = action.item().is_none_or(|item| held.contains_key(&item));
                if snapshot.ingested.contains(&id) && there || change.has_double(&action, &book) {
                    result.deposits.done.push(id);
                    known.push(id);
                    included += 1;
                } else {
                    left.push((at, id, action.follow(&held)));
                }
            }
            let stored = change.apply_all(left, vault, &mut known, &mut result.deposits)?;
            if stored + included > 0 {
                change.put_ingested(known)?;
                change.log(EventKind::AutoFilled, None, Some(stored + included))?;
            }
            result.deposits.done.sort_unstable();
            Ok(result)
        })?;
        // La base entière relue, puis chaque entrée de l'instantané cherchée dans ce qu'elle contient.
        result.verified = self.verify().is_ok() && self.holds_found(&kept).unwrap_or(false);
        Ok(result)
    }

    /// Vrai si chaque entrée acceptée est dans une entrée du coffre, hors de la corbeille, ou dans son
    /// historique.
    fn holds_found(&self, kept: &[&Found]) -> Result<bool> {
        let engine = self.engine()?;
        let mut book = Book::default();
        engine.items(&ItemFilter::everything()).into_iter().for_each(|item| book.add(item));
        for Found { item: theirs, .. } in kept {
            let own = engine.item(theirs.id).filter(|own| own.trashed_at.is_none());
            let held = match own {
                Some(own) => {
                    let theirs = like(own, theirs);
                    covers(own, &theirs, true) || is_past(&engine.revisions(own.id)?, &theirs)
                }
                None => false,
            };
            if !held && book.twin(theirs, |id| engine.item(id)).is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Change<'_, '_> {
    /// Range une entrée de l'instantané, ou reconnaît qu'elle est déjà là. `repeated` : il l'a déjà nommée.
    fn adopt(
        &mut self,
        found: &Found,
        repeated: bool,
        book: &mut Book,
        taken: &mut HashSet<Id>,
    ) -> Result<Fate> {
        let own = self.tx.item(found.item.id).cloned();
        let theirs = own.as_ref().map_or(Cow::Borrowed(&found.item), |own| like(own, &found.item));
        if theirs.validate().is_err() {
            return Ok(Fate::Refused);
        }
        let own = own.filter(|own| own.kind() == theirs.kind());
        if let Some(own) = &own {
            let revisions = self.tx.revisions(own.id)?;
            let newer = found.seen.is_some_and(|seen| seen > own.updated_at);
            // Dans l'historique seulement, et pourtant plus récente : l'utilisateur y est revenu.
            let known = covers(own, &theirs, true) || (!newer && is_past(&revisions, &theirs));
            if known || same_entry(own, &theirs) {
                let fate = if known {
                    self.settle_known(own, &theirs)?
                } else if repeated && revisions.len() + 2 > HISTORY_MAX {
                    // Une entrée répétée sans fin chasserait les vraies versions.
                    return Ok(Fate::Refused);
                } else {
                    self.reconcile(own, &theirs, newer, &revisions)?
                };
                if let Some(item) = self.tx.item(own.id) {
                    book.add(item);
                }
                return Ok(fate);
            }
        }
        // Celle qu'un dépôt va changer a la sienne : l'autre n'aurait bientôt plus le même contenu.
        let twin = book.twin(&theirs, |id| self.tx.item(id));
        if let Some(twin) = twin.filter(|_| own.is_some() || !book.pending.contains(&theirs.id)) {
            return match self.tx.item(twin).cloned().filter(|_| own.is_none()) {
                Some(item) => self.settle_known(&item, &theirs),
                None => Ok(Fate::Unchanged(twin)),
            };
        }
        let mut item = theirs.into_owned();
        if !taken.insert(item.id) {
            let beside = match &item.payload {
                Payload::Passkey(passkey) => Some(beside(item.id, passkey)).filter(|id| taken.insert(*id)),
                _ => None,
            };
            item.id = beside.unwrap_or_else(Id::random);
        }
        self.tx.put(&item)?;
        book.add(&item);
        // Une passkey ne sert que si elle est une entrée : dans un historique, elle serait perdue.
        Ok(if own.is_some() { Fate::Conflict(item.id) } else { Fate::Created(item.id) })
    }

    /// Réunit deux versions d'une même entrée. `newer` : celle de l'instantané est la plus récente.
    fn reconcile(&mut self, own: &Item, theirs: &Item, newer: bool, revisions: &[Revision]) -> Result<Fate> {
        let had_code = revisions.iter().any(|revision| code(&revision.item).is_some());
        let mut item = merge(own, theirs, newer, had_code);
        keep_consumed(own, &mut item);
        keep_consumed(theirs, &mut item);
        if item.validate().is_err() {
            item = Item { trashed_at: None, ..own.clone() };
        }
        let saved = self.tx.save_item(item, self.now)?;
        let current = self.tx.item(own.id).ok_or_else(CoreError::not_found)?;
        if covers(current, theirs, true) {
            return Ok(Fate::Updated(own.id));
        }
        if is_past(revisions, theirs) {
            let unchanged = saved == Saved::Unchanged;
            return Ok(if unchanged { Fate::Unchanged(own.id) } else { Fate::Updated(own.id) });
        }
        // Le contenu de l'instantané, avec ce qu'il ne connaît pas de l'entrée : ses notes, ses champs…
        let item = Item {
            title: theirs.title.clone(),
            payload: theirs.payload.clone(),
            updated_at: theirs.updated_at,
            ..current.clone()
        };
        self.tx.add_revision(Revision { id: Id::random(), item, replaced_at: self.now })?;
        Ok(Fate::Conflict(own.id))
    }

    /// Vrai si le coffre a déjà, sous un autre identifiant, ce que ce dépôt créerait.
    fn has_double(&self, action: &Action, book: &Book) -> bool {
        let Action::Login { item, title, site, username, password } = action else { return false };
        if self.tx.item(*item).is_some() {
            return false;
        }
        let payload = new_login(site.clone(), username.clone(), password.clone(), None);
        let item = Item::new(Id::from_bytes([0; 16]), title.clone(), payload, self.now);
        book.twin(&item, |id| self.tx.item(id)).is_some()
    }

    /// Le contenu est déjà là : il ne reste qu'à avancer un compteur, ou à sortir l'entrée de la
    /// corbeille.
    fn settle_known(&mut self, own: &Item, theirs: &Item) -> Result<Fate> {
        let mut item = Item { trashed_at: None, ..own.clone() };
        keep_consumed(theirs, &mut item);
        if item == *own {
            return Ok(Fate::Unchanged(own.id));
        }
        item.updated_at = self.now;
        if item.validate().is_err() {
            return Ok(Fate::Refused);
        }
        self.tx.put(&item)?;
        Ok(Fate::Updated(own.id))
    }

    /// L'utilisateur veut ces entrées, celles qui étaient déjà là comprises : une suppression d'avant,
    /// apprise plus tard, ne les reprend pas.
    fn want(&mut self, result: &AutofillImport, already: &[Id]) -> Result<()> {
        let now = self.now;
        self.unremarkable();
        let state = self.sync_state()?;
        let changed = [&result.created, &result.updated, &result.conflicts].into_iter().flatten();
        // Le redire à chaque fois changerait la base pour rien.
        let already = already.iter().filter(|id| state.restored_at(**id).is_none());
        let ids: Vec<Id> = changed.chain(already).copied().collect();
        if !ids.is_empty() {
            state.restored(ids, now);
        }
        Ok(())
    }
}

impl Entry {
    /// Ce que cette entrée était dans le coffre : l'instantané ne distingue pas un identifiant qui n'a
    /// qu'un code d'un générateur de codes seul.
    fn into_items(self, vault: Id, now: Millis) -> Vec<Found> {
        let seen = self.updated.or(self.changed).map(|at| at.min(now));
        // Avant la date de modification, un instantané ne donnait que celle du mot de passe. Faute de date,
        // la plus ancienne : le reste de l'entrée, qui peut revenir d'ailleurs, l'emporte. Sauf sur un
        // compteur, qui ne doit pas reculer.
        let counter = self.code().is_some_and(|code| matches!(code.kind(), OtpKind::Hotp { .. }));
        let dated = if self.updated.is_none() && counter { now } else { seen.unwrap_or(Millis(0)) };
        let title = match self.title.trim() {
            "" => self.hosts().next().map_or_else(|| "Sans titre".to_owned(), |host| host.to_string()),
            _ => self.title.clone(),
        };
        let account = self.code().map(|code| code.account().to_owned()).unwrap_or_default();
        let Entry { id, sites, username, password, changed, otp, passkeys, favorite, .. } = self;
        let mut payloads = Vec::new();
        if passkeys.is_empty() || !password.is_empty() || otp.is_some() {
            payloads.push(match otp {
                Some(uri) if sites.is_empty() && password.is_empty() && username == account => {
                    Payload::Otp(domain::Otp { uri })
                }
                otp => Payload::Login(Login {
                    username,
                    password,
                    urls: sites,
                    otp,
                    password_changed_at: changed.map(|at| at.min(now)),
                }),
            });
        }
        payloads.extend(passkeys.into_iter().map(Payload::Passkey));
        let found = payloads.into_iter().enumerate().map(|(rank, payload)| {
            let id = match &payload {
                Payload::Passkey(passkey) if rank > 0 => beside(id, passkey),
                _ => id,
            };
            let item = Item {
                id,
                favorite,
                // Juste avant sa vraie date : si iCloud ou une sauvegarde ramène ensuite l'entrée
                // entière, avec ses notes et son dossier, c'est elle qui l'emporte.
                updated_at: Millis(dated.0.saturating_sub(1)),
                ..Item::new(vault, title.clone(), payload, now)
            };
            Found { item, seen }
        });
        found.collect()
    }
}

impl Action {
    /// L'entrée qu'un dépôt crée ou remplace. Un compteur, lui, ne crée rien.
    fn item(&self) -> Option<Id> {
        match self {
            Action::Login { item, .. } | Action::Passkey { item, .. } => Some(*item),
            Action::Counter { .. } => None,
        }
    }

    /// Un compteur avance là où est maintenant son générateur : `held` dit où l'instantané a été rangé.
    fn follow(self, held: &HashMap<Id, Id>) -> Self {
        match self {
            Action::Counter { item, otp } => {
                Action::Counter { item: held.get(&item).copied().unwrap_or(item), otp }
            }
            action => action,
        }
    }
}

/// L'entrée d'une passkey rangée à côté d'une autre. Tirée des deux, et non au hasard : deux appareils qui
/// reprennent le même instantané n'en font qu'une.
fn beside(id: Id, passkey: &Passkey) -> Id {
    let mut hasher = Sha256Hasher::new();
    hasher.update(b"keyforge/autofill/beside");
    hasher.update(id.as_bytes());
    hasher.update(&passkey.credential_id);
    let digest = hasher.finalize();
    digest.first_chunk().map_or_else(Id::random, |bytes| Id::from_bytes(*bytes))
}

/// `theirs` sous la forme de `own` : l'instantané ne distingue pas un identifiant qui n'a qu'un code d'un
/// générateur seul.
fn like<'i>(own: &Item, theirs: &'i Item) -> Cow<'i, Item> {
    match (&own.payload, &theirs.payload) {
        (Payload::Login(_), Payload::Otp(otp)) => {
            let username = Otp::parse(otp.uri.expose()).map(|otp| otp.account().to_owned());
            let login = Login {
                username: username.unwrap_or_default(),
                otp: Some(otp.uri.clone()),
                ..Login::default()
            };
            Cow::Owned(Item { payload: Payload::Login(login), ..theirs.clone() })
        }
        _ => Cow::Borrowed(theirs),
    }
}

/// Vrai si deux versions sous un même identifiant se réunissent en une entrée. Deux passkeys différentes,
/// non.
fn same_entry(own: &Item, theirs: &Item) -> bool {
    match (&own.payload, &theirs.payload) {
        (Payload::Passkey(own), Payload::Passkey(new)) => same_passkey(own, new),
        _ => true,
    }
}

/// La même passkey, quel que soit le nom d'utilisateur affiché.
fn same_passkey(a: &Passkey, b: &Passkey) -> bool {
    (&a.credential_id, &a.private_key, &a.relying_party, &a.user_handle)
        == (&b.credential_id, &b.private_key, &b.relying_party, &b.user_handle)
}

/// Ce que devient l'entrée du coffre. `newer` : `theirs` est la version la plus récente. `had_code` :
/// l'entrée a eu un code de validation, donc son absence est voulue.
fn merge(own: &Item, theirs: &Item, newer: bool, had_code: bool) -> Item {
    let mut item = Item { trashed_at: None, ..own.clone() };
    match (&mut item.payload, &theirs.payload) {
        (Payload::Login(own), Payload::Login(new)) => {
            let recent = own.password != new.password && new.password_changed_at > own.password_changed_at;
            // Un champ vide ne remplace rien.
            if (newer || recent) && !new.password.is_empty() && own.password != new.password {
                own.password = new.password.clone();
                own.password_changed_at = new.password_changed_at;
                // Un mot de passe va avec son nom d'utilisateur.
                if !new.username.is_empty() {
                    own.username.clone_from(&new.username);
                }
            }
            if newer && !new.username.is_empty() {
                own.username.clone_from(&new.username);
            }
            if newer && !new.urls.is_empty() {
                own.urls.clone_from(&new.urls);
            }
            match (&own.otp, &new.otp) {
                (None, Some(_)) if newer || !had_code => own.otp.clone_from(&new.otp),
                (Some(old), Some(code)) if newer && !same_code(old, code) => own.otp.clone_from(&new.otp),
                _ => {}
            }
        }
        (Payload::Otp(own), Payload::Otp(new)) if newer => own.uri = new.uri.clone(),
        (Payload::Passkey(own), Payload::Passkey(new)) if newer && !new.username.is_empty() => {
            own.username.clone_from(&new.username);
        }
        _ => {}
    }
    if newer {
        item.title.clone_from(&theirs.title);
        item.favorite |= theirs.favorite;
    }
    item
}

/// Vrai si une version passée dit déjà tout ce que dit `theirs`.
fn is_past(revisions: &[Revision], theirs: &Item) -> bool {
    revisions.iter().any(|revision| covers(&revision.item, theirs, true))
}

/// Vrai si `own` contient tout ce que dit `theirs`, compteur et dates mis à part.
///
/// `same` : les deux portent le même identifiant, et le moindre écart compte. Sinon, le même compte
/// d'un même site, au même mot de passe, est la même entrée quel que soit son titre.
fn covers(own: &Item, theirs: &Item, same: bool) -> bool {
    let titled = own.title == theirs.title;
    match (&own.payload, &theirs.payload) {
        (Payload::Login(own), Payload::Login(new)) => {
            let empty = |text: &str| text.trim().is_empty();
            let user = if same {
                own.username == new.username || empty(&new.username)
            } else {
                user(&own.username) == user(&new.username)
            };
            let identified = !empty(&new.username) && !new.password.is_empty() && !new.urls.is_empty();
            let site = |site: &String| own.urls.contains(site) || (!same && has_host(&own.urls, site));
            let code = |new: &SecretString| own.otp.as_ref().is_some_and(|own| same_code(own, new));
            (titled || (!same && identified))
                && user
                && (own.password == new.password || (same && new.password.is_empty()))
                && new.urls.iter().all(site)
                && new.otp.as_ref().is_none_or(code)
        }
        (Payload::Otp(own), Payload::Otp(new)) => (titled || !same) && same_code(&own.uri, &new.uri),
        // Le secret d'un générateur est tiré au hasard : le retrouver, c'est retrouver le compte.
        (Payload::Login(own), Payload::Otp(new)) if !same => {
            own.otp.as_ref().is_some_and(|own| same_code(own, &new.uri))
        }
        // Le titre d'une passkey n'est que celui de son site.
        (Payload::Passkey(own), Payload::Passkey(new)) => {
            same_passkey(own, new) && (!same || new.username.is_empty() || own.username == new.username)
        }
        _ => false,
    }
}

/// Le même générateur, où qu'en soit son compteur et quel que soit son libellé.
fn same_code(a: &SecretString, b: &SecretString) -> bool {
    let kind = |otp: &Otp| match otp.kind() {
        OtpKind::Totp { period } => Some(period),
        OtpKind::Hotp { .. } => None,
    };
    a == b
        || match (Otp::parse(a.expose()), Otp::parse(b.expose())) {
            (Ok(a), Ok(b)) => {
                (a.secret(), a.algorithm(), a.format(), kind(&a))
                    == (b.secret(), b.algorithm(), b.format(), kind(&b))
            }
            _ => false,
        }
}

fn code(item: &Item) -> Option<&SecretString> {
    match &item.payload {
        Payload::Login(login) => login.otp.as_ref(),
        Payload::Otp(otp) => Some(&otp.uri),
        _ => None,
    }
}

fn user(name: &str) -> String {
    name.trim().to_lowercase()
}

fn has_host(sites: &[String], site: &str) -> bool {
    Host::parse(site).is_some_and(|host| sites.iter().any(|own| Host::parse(own).as_ref() == Some(&host)))
}

/// Les entrées du coffre, par ce qui permet d'en reconnaître une sous un autre identifiant. Les clés sont
/// tirées de secrets : elles ne quittent pas la mémoire.
#[derive(Default)]
struct Book {
    known: HashMap<[u8; 32], Vec<Id>>,
    /// Les entrées que l'instantané nomme : chacune peut encore changer pour devenir la sienne, donc aucune
    /// ne tient lieu d'une autre.
    claimed: HashSet<Id>,
    /// Celles qu'un dépôt pas encore versé va changer. De même.
    pending: HashSet<Id>,
}

impl Book {
    fn add(&mut self, item: &Item) {
        // Une passkey, elle, n'est jamais remplacée par une autre.
        if item.kind() != ItemKind::Passkey && self.claimed.contains(&item.id) {
            return;
        }
        for key in Self::keys(item) {
            let ids = self.known.entry(key).or_default();
            if ids.last() != Some(&item.id) {
                ids.push(item.id);
            }
        }
    }

    /// Une entrée hors de la corbeille qui contient déjà `theirs`.
    fn twin<'i>(&self, theirs: &Item, item: impl Fn(Id) -> Option<&'i Item>) -> Option<Id> {
        let ids = Self::keys(theirs).into_iter().filter_map(|key| self.known.get(&key)).flatten();
        let fixed = ids.filter(|id| !self.pending.contains(id));
        let mut own = fixed.filter_map(|id| item(*id)).filter(|own| own.trashed_at.is_none());
        own.find(|own| covers(own, theirs, false)).map(|own| own.id)
    }

    fn keys(item: &Item) -> Vec<[u8; 32]> {
        let key = |parts: &[&[u8]]| {
            let mut hasher = Sha256Hasher::new();
            for part in parts {
                hasher.update(&(part.len() as u64).to_be_bytes());
                hasher.update(part);
            }
            hasher.finalize()
        };
        let mut keys = Vec::new();
        if let Payload::Passkey(passkey) = &item.payload {
            keys.push(key(&[b"passkey", &passkey.credential_id, passkey.private_key.expose()]));
        }
        if let Payload::Login(login) = &item.payload {
            let (user, password) = (user(&login.username), login.password.expose().as_bytes());
            keys.push(key(&[b"login", user.as_bytes(), password, fold(&item.title).as_bytes()]));
            keys.extend(
                login
                    .urls
                    .iter()
                    .filter_map(|site| Host::parse(site))
                    .map(|host| key(&[b"site", user.as_bytes(), password, host.name().as_bytes()])),
            );
        }
        if let Some(text) = code(item) {
            let secret = Otp::parse(text.expose()).map(|otp| otp.secret().clone());
            keys.push(match &secret {
                Ok(secret) => key(&[b"code", secret.expose()]),
                Err(_) => key(&[b"text", text.expose().as_bytes()]),
            });
        }
        keys
    }
}

fn too_large() -> CoreError {
    CoreError::new(ErrorCode::TooLarge, "cet instantané du remplissage automatique est trop gros")
}
