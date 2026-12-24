//! Remplissage automatique : l'instantané pour l'extension, ses dépôts versés dans le coffre.
//!
//! L'extension ne voit jamais la base. L'app lui laisse un **instantané** scellé
//! ([`Session::autofill_snapshot`]), qu'elle ouvre avec [`Autofill`]. Ce qu'elle enregistre part
//! dans des **dépôts** ([`Deposit`]), un par élément du trousseau, que l'app verse dans le coffre
//! ([`Session::ingest`]).
//!
//! Un dépôt versé peut réapparaître : l'app a pu être tuée avant de l'effacer. Le coffre retient
//! donc ceux qu'il a versés, et l'instantané les nomme pour que l'extension ne les compte pas
//! deux fois.

mod host;
mod import;
#[cfg(test)]
mod import_tests;
mod reader;
#[cfg(test)]
mod tests;

pub use import::AutofillImport;
pub use reader::{
    Autofill, AutofillCredential, AutofillEntry, AutofillList, CreatedPasskey, Destination, PasskeyChoice,
    PasskeyRequest, Pending, SavePlan, SaveRequest, Wanted,
};

use crate::backup::reserved_ids;
use crate::change::Change;
use crate::codes::keep_consumed;
use crate::{CoreError, ErrorCode, Result, Session};
use host::Host;
use keyforge_auth::Otp;
use keyforge_crypto::{Context, SymmetricKey};
use keyforge_domain::{
    EventKind, Id, Item, Login, Millis, Passkey, Payload, Revision, SecretBytes, SecretString, Settings,
};
use keyforge_vault::{ItemFilter, VaultError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use zeroize::Zeroizing;

/// La version de l'instantané et des dépôts.
const VERSION: u16 = 1;

/// Les dépôts déjà versés, parmi les réglages.
const INGESTED: &str = "autofill_ingested";

/// Combien le coffre en retient. L'app efface un dépôt aussitôt versé : il n'en reste que si elle
/// est tuée juste avant.
const INGESTED_MAX: usize = 1000;

/// Un dépôt de l'extension : un élément du trousseau partagé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deposit {
    /// Son nom dans le trousseau. Les octets y sont liés : renommé, un dépôt ne s'ouvre plus.
    pub id: Id,
    /// Ses octets, scellés par la clé de remplissage.
    pub data: Vec<u8>,
}

/// Ce que [`Session::ingest`] a fait des dépôts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ingested {
    /// Versés, maintenant ou auparavant : à effacer du trousseau, une fois le nouvel instantané
    /// écrit.
    pub done: Vec<Id>,
    /// Illisibles, ou d'une version plus récente. Rien n'en est dans le coffre : les garder, et le
    /// dire à l'utilisateur.
    pub refused: Vec<Id>,
}

/// Une suggestion à donner à iOS, pour la barre au-dessus du clavier. Sans secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutofillIdentity {
    /// L'entrée.
    pub item: Id,
    /// Le site : un nom d'hôte en ASCII.
    pub service: String,
    /// Le nom d'utilisateur ; à défaut, le titre.
    pub user: String,
    /// Ce que l'entrée remplit.
    pub kind: AutofillKind,
}

/// Ce qu'une suggestion remplit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutofillKind {
    /// Un mot de passe.
    Password,
    /// Un code de validation.
    Code,
    /// Une passkey.
    Passkey {
        /// L'identifiant de la passkey.
        credential_id: Vec<u8>,
        /// L'identifiant d'utilisateur du site.
        user_handle: SecretBytes,
    },
}

/// Une entrée active, réduite à ce que le contrat (§7) laisse voir à l'extension.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    id: Id,
    title: String,
    sites: Vec<String>,
    username: String,
    password: SecretString,
    /// Quand le mot de passe a changé : un dépôt plus ancien, pas encore versé, ne le cache pas.
    changed: Option<Millis>,
    otp: Option<SecretString>,
    passkeys: Vec<Passkey>,
    /// Favorite : l'extension la montre en tête. Absent d'un instantané plus ancien, et ignoré d'un
    /// lecteur plus ancien, comme le champ suivant : le format n'a pas changé de version.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    favorite: bool,
    /// Quand l'entrée a changé : [`Session::import_autofill`] sait ainsi laquelle de deux versions est la
    /// plus récente.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated: Option<Millis>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Snapshot {
    version: u16,
    entries: Vec<Entry>,
    /// Les dépôts que ces entrées contiennent déjà.
    ingested: BTreeSet<Id>,
    /// Les passkeys sont dans le trousseau iCloud : l'extension l'annonce aux sites.
    synced: bool,
}

/// Le clair d'un dépôt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    version: u16,
    /// Quand. Toujours après les dépôts précédents et après le mot de passe remplacé, même si
    /// l'horloge recule.
    at: Millis,
    action: Action,
}

/// Ce que l'extension a fait. Chaque action dit tout ce qu'il faut pour recréer l'entrée, si elle a
/// été effacée du coffre entre-temps : un mot de passe déjà changé sur le site ne se perd pas.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Action {
    /// Un identifiant enregistré : nouveau, ou dont le mot de passe a changé.
    Login { item: Id, title: String, site: String, username: String, password: SecretString },
    /// Une passkey créée. `near` : l'identifiant du même compte, dont elle partage le coffre.
    Passkey { item: Id, title: String, near: Option<Id>, passkey: Passkey },
    /// Un code à compteur a servi : le générateur au compteur suivant.
    Counter { item: Id, otp: SecretString },
}

impl Session {
    /// L'instantané scellé pour l'extension : pour chaque entrée active, son titre, ses sites, son
    /// nom d'utilisateur, son mot de passe et sa date, son code de validation, ses passkeys, si elle est
    /// favorite, sa dernière modification, et rien d'autre.
    ///
    /// À refaire et à ranger dans le trousseau partagé après chaque changement d'une entrée, après
    /// [`Session::ingest`] et après un renouvellement des clés.
    pub fn autofill_snapshot(&self) -> Result<Vec<u8>> {
        let snapshot = Snapshot {
            version: VERSION,
            entries: self.autofill_entries()?,
            ingested: ingested(&self.settings()?).into_iter().collect(),
            // Un état illisible ne prive pas l'extension du reste. Dans le doute, ne pas promettre à un
            // site une copie qui n'existe peut-être pas.
            synced: self.is_syncing().unwrap_or(false),
        };
        seal(&self.keys().autofill, &snapshot_context(), &snapshot)
    }

    /// Les suggestions à donner à iOS (`ASCredentialIdentityStore`), sans secret.
    pub fn autofill_identities(&self) -> Result<Vec<AutofillIdentity>> {
        Ok(identities(&self.autofill_entries()?))
    }

    /// Verse dans le coffre les dépôts de l'extension, en une transaction. Reverser un dépôt ne
    /// change rien, dans quelque ordre qu'ils arrivent.
    ///
    /// Un mot de passe remplacé garde l'ancien dans l'historique. S'il a encore changé dans
    /// KeyForge depuis le dépôt, le plus récent reste, et c'est celui du dépôt qui va dans
    /// l'historique.
    ///
    /// `previous` : l'autre clé de remplissage, tant que le trousseau en a deux. Après un
    /// renouvellement coupé, l'extension a pu sceller des dépôts sous l'ancienne.
    ///
    /// Ensuite, dans cet ordre : ranger [`Session::generation`], écrire le nouvel instantané,
    /// effacer du trousseau les dépôts [`Ingested::done`].
    pub fn ingest(
        &mut self,
        deposits: &[Deposit],
        previous: Option<&SymmetricKey>,
        now: Millis,
    ) -> Result<Ingested> {
        let mut known = ingested(&self.settings()?);
        let mut result = Ingested::default();
        let mut notes = Vec::new();
        let unique: BTreeMap<Id, &Deposit> = deposits.iter().map(|deposit| (deposit.id, deposit)).collect();
        for deposit in unique.into_values() {
            if known.contains(&deposit.id) {
                result.done.push(deposit.id);
                continue;
            }
            let opened = deposit.open(&self.keys().autofill);
            let opened = opened.or_else(|error| previous.map_or(Err(error), |key| deposit.open(key)));
            match opened {
                Ok(note) => notes.push((note.at, deposit.id, note.action)),
                Err(_) => result.refused.push(deposit.id),
            }
        }
        if notes.is_empty() {
            return Ok(result);
        }
        notes.sort_by_key(|(at, id, _)| (*at, *id));
        let home = self.engine()?.vaults().first().map(|vault| vault.id).ok_or_else(CoreError::not_found)?;
        self.change(now, |change| {
            let stored = change.apply_all(notes, home, &mut known, &mut result)?;
            if stored > 0 {
                change.put_ingested(known)?;
                change.log(EventKind::AutoFilled, None, Some(stored))?;
            }
            result.done.sort_unstable();
            Ok(result)
        })
    }

    fn autofill_entries(&self) -> Result<Vec<Entry>> {
        Ok(self.engine()?.items(&ItemFilter::default()).into_iter().filter_map(Entry::of).collect())
    }
}

impl Change<'_, '_> {
    /// Applique des dépôts, du plus ancien au plus récent ; rend le nombre de ceux qui sont versés.
    fn apply_all(
        &mut self,
        notes: Vec<(Millis, Id, Action)>,
        home: Id,
        known: &mut Vec<Id>,
        result: &mut Ingested,
    ) -> Result<u64> {
        let mut stored = 0;
        for (at, id, action) in notes {
            if self.apply(action, at, home)? {
                result.done.push(id);
                known.push(id);
                stored += 1;
            } else {
                result.refused.push(id);
            }
        }
        Ok(stored)
    }

    /// Retient les dépôts versés, les derniers seulement.
    fn put_ingested(&mut self, mut known: Vec<Id>) -> Result<()> {
        known.drain(..known.len().saturating_sub(INGESTED_MAX));
        let settings = self.tx.get::<Settings>(Settings::ID)?;
        let mut values = settings.map(|settings| settings.values).unwrap_or_default();
        values.insert(INGESTED.to_owned(), serde_json::to_value(&known).map_err(|_| unwritable())?);
        self.put_settings(values)
    }

    /// Applique une action de l'extension. Faux si elle ne respecte pas les règles du coffre : rien
    /// n'a alors changé.
    fn apply(&mut self, action: Action, at: Millis, home: Id) -> Result<bool> {
        // Une horloge en avance au moment du dépôt ne date pas une entrée dans le futur.
        let dated = at.min(self.now);
        match action {
            Action::Login { item: id, title, site, username, password } => {
                let old = self.tx.item(id).cloned();
                if let Some(Item { payload: Payload::Login(login), .. }) = &old
                    && login.password_changed_at.is_some_and(|changed| changed > at)
                {
                    return self.keep_older_password(id, password, dated);
                }
                let known = match old {
                    Some(mut item) if matches!(item.payload, Payload::Login(_)) => {
                        if let Payload::Login(login) = &mut item.payload
                            && login.password != password
                        {
                            (login.password, login.password_changed_at) = (password.clone(), Some(dated));
                        }
                        Some(item)
                    }
                    _ => None,
                };
                self.store(id, known, || {
                    Item::new(home, title, new_login(site, username, password, Some(dated)), dated)
                })
            }
            Action::Passkey { item: id, title, near, passkey } => {
                let known = self.tx.item(id).filter(|item| matches!(item.payload, Payload::Passkey(_)));
                let known =
                    known.map(|item| Item { payload: Payload::Passkey(passkey.clone()), ..item.clone() });
                let vault = near.and_then(|near| self.tx.item(near)).map_or(home, |login| login.vault);
                self.store(id, known, || Item::new(vault, title, Payload::Passkey(passkey), dated))
            }
            Action::Counter { item: id, otp } => {
                let Some(old) = self.tx.item(id).cloned() else { return Ok(true) };
                let (mut used, mut item) = (old.clone(), old);
                match &mut used.payload {
                    Payload::Login(login) => login.otp = Some(otp),
                    Payload::Otp(slot) => slot.uri = otp,
                    _ => return Ok(true),
                }
                // Jamais en arrière, et seulement si le générateur est toujours le même.
                if keep_consumed(&used, &mut item) {
                    item.updated_at = self.now;
                    self.tx.put(&item)?;
                }
                Ok(true)
            }
        }
    }

    /// Enregistre une entrée connue, l'ancien contenu passant dans l'historique, ou celle que
    /// `create` fabrique.
    fn store(&mut self, id: Id, known: Option<Item>, create: impl FnOnce() -> Item) -> Result<bool> {
        let Some(item) = known else {
            // La date du dépôt est celle de la création ; le coffre, lui, ne change que maintenant.
            let mut item = Item { updated_at: self.now, ..create() };
            // L'identifiant choisi par l'extension, sauf s'il désigne maintenant autre chose, ou est réservé.
            if self.tx.item(id).is_none() && !reserved_ids().any(|reserved| reserved == id) {
                item.id = id;
            }
            if item.validate().is_err() {
                return Ok(false);
            }
            match self.tx.put(&item) {
                // Ni entrée, ni libre : un coffre, un projet, les réglages…
                Err(VaultError::KindConflict) => {
                    item.id = Id::random();
                    self.tx.put(&item)?;
                }
                done => done?,
            }
            self.log(EventKind::ItemCreated, Some(item.id), None)?;
            return Ok(true);
        };
        if self.tx.item(id) == Some(&item) {
            return Ok(true);
        }
        if item.validate().is_err() {
            return Ok(false);
        }
        // À la corbeille, ce qui vient de servir disparaîtrait dans trente jours.
        self.tx.save_item(Item { trashed_at: None, ..item }, self.now)?;
        self.log(EventKind::ItemUpdated, Some(id), None)?;
        Ok(true)
    }

    /// Le mot de passe a encore changé dans KeyForge : celui du dépôt devient une version passée.
    fn keep_older_password(&mut self, id: Id, password: SecretString, at: Millis) -> Result<bool> {
        let mut item = self.tx.item(id).ok_or_else(CoreError::not_found)?.clone();
        if let Payload::Login(login) = &mut item.payload {
            if login.password == password {
                return Ok(true);
            }
            (login.password, login.password_changed_at) = (password, Some(at));
        }
        if item.validate().is_err() {
            return Ok(false);
        }
        self.tx.put(&Revision { id: Id::random(), item, replaced_at: at })?;
        Ok(true)
    }
}

impl Entry {
    /// `None` : une entrée qui ne remplit rien, dont l'extension n'a pas à connaître l'existence.
    fn of(item: &Item) -> Option<Self> {
        let mut entry = Entry {
            id: item.id,
            title: item.title.clone(),
            sites: Vec::new(),
            username: String::new(),
            password: SecretString::default(),
            changed: None,
            otp: None,
            passkeys: Vec::new(),
            favorite: item.favorite,
            updated: Some(item.updated_at),
        };
        match &item.payload {
            Payload::Login(login) => {
                entry.sites.clone_from(&login.urls);
                entry.username.clone_from(&login.username);
                entry.password = login.password.clone();
                entry.changed = login.password_changed_at;
                entry.otp = login.otp.clone();
            }
            Payload::Otp(otp) => {
                entry.username = Otp::of_item(item).map(|otp| otp.account().to_owned()).unwrap_or_default();
                entry.otp = Some(otp.uri.clone());
            }
            Payload::Passkey(passkey) => {
                entry.sites.push(passkey.relying_party.clone());
                entry.username.clone_from(&passkey.username);
                entry.passkeys.push(passkey.clone());
            }
            _ => return None,
        }
        Some(entry)
    }

    fn hosts(&self) -> impl Iterator<Item = Host> {
        self.sites.iter().filter_map(|site| Host::parse(site))
    }

    /// Le nom d'utilisateur, ou le titre s'il manque.
    fn user(&self) -> &str {
        let name = self.username.trim();
        if name.is_empty() { &self.title } else { name }
    }

    fn code(&self) -> Option<Otp> {
        Otp::parse(self.otp.as_ref()?.expose()).ok()
    }
}

/// Un identifiant enregistré par l'extension.
fn new_login(site: String, username: String, password: SecretString, changed: Option<Millis>) -> Payload {
    let urls = if site.is_empty() { Vec::new() } else { vec![site] };
    Payload::Login(Login { username, password, urls, otp: None, password_changed_at: changed })
}

fn identities(entries: &[Entry]) -> Vec<AutofillIdentity> {
    let mut found = Vec::new();
    for entry in entries {
        let user = entry.user().to_owned();
        let mut add = |service: &str, kind| {
            found.push(AutofillIdentity {
                item: entry.id,
                service: service.into(),
                user: user.clone(),
                kind,
            });
        };
        for passkey in &entry.passkeys {
            let (credential_id, user_handle) = (passkey.credential_id.clone(), passkey.user_handle.clone());
            add(&passkey.relying_party, AutofillKind::Passkey { credential_id, user_handle });
        }
        if !entry.passkeys.is_empty() {
            continue;
        }
        let has_code = entry.code().is_some();
        for service in entry.hosts().map(|host| host.name().to_owned()).collect::<BTreeSet<_>>() {
            if !entry.password.is_empty() {
                add(&service, AutofillKind::Password);
            }
            if has_code {
                add(&service, AutofillKind::Code);
            }
        }
    }
    found
}

/// Les dépôts déjà versés, du plus ancien au plus récent.
fn ingested(settings: &serde_json::Map<String, serde_json::Value>) -> Vec<Id> {
    settings.get(INGESTED).and_then(|ids| serde_json::from_value(ids.clone()).ok()).unwrap_or_default()
}

impl Deposit {
    fn seal(key: &SymmetricKey, note: &Note) -> Result<Self> {
        let id = Id::random();
        Ok(Deposit { id, data: seal(key, &deposit_context(id), note)? })
    }

    fn open(&self, key: &SymmetricKey) -> Result<Note> {
        open(key, &deposit_context(self.id), &self.data)
    }
}

fn snapshot_context() -> Context {
    Context::new("autofill-snapshot")
}

fn deposit_context(id: Id) -> Context {
    Context::new("autofill-deposit").with(id.as_bytes())
}

fn seal(key: &SymmetricKey, context: &Context, value: &impl Serialize) -> Result<Vec<u8>> {
    /// Compte les octets : la mémoire réservée d'un coup n'est jamais recopiée ailleurs, donc
    /// aucun secret n'y reste.
    struct Size(usize);
    impl io::Write for Size {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut size = Size(0);
    serde_json::to_writer(&mut size, value).map_err(|_| unwritable())?;
    let mut json = Zeroizing::new(Vec::with_capacity(size.0));
    serde_json::to_writer(&mut *json, value).map_err(|_| unwritable())?;
    Ok(keyforge_crypto::seal(key, context, &json)?)
}

fn open<T: DeserializeOwned>(key: &SymmetricKey, context: &Context, sealed: &[u8]) -> Result<T> {
    #[derive(Deserialize)]
    struct Versioned {
        version: u16,
    }
    let damaged = |_| CoreError::new(ErrorCode::Damaged, "données du remplissage automatique illisibles");
    let json = keyforge_crypto::open(key, context, sealed)?;
    // La version d'abord : le reste a pu changer de forme.
    if serde_json::from_slice::<Versioned>(&json).map_err(damaged)?.version != VERSION {
        return Err(CoreError::new(
            ErrorCode::NewerVersion,
            "données du remplissage automatique d'une version plus récente",
        ));
    }
    serde_json::from_slice(&json).map_err(damaged)
}

fn unwritable() -> CoreError {
    CoreError::new(ErrorCode::Internal, "écriture des données du remplissage automatique impossible")
}
