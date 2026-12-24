//! Ce que voit l'extension : l'instantané, avec ses propres dépôts pas encore versés.

use super::host::{Fit, Host, is_public_suffix};
use super::{
    Action, AutofillIdentity, Deposit, Entry, Note, Snapshot, VERSION, identities, new_login, open,
    snapshot_context,
};
use crate::codes::is_ahead;
use crate::{CoreError, ErrorCode, Result, ValidationCode, site};
use keyforge_auth::{Otp, OtpKind};
use keyforge_crypto::{SymmetricKey, system_random};
use keyforge_domain::{Id, Item, Millis, Passkey, Payload, SecretString};
use keyforge_identity::passkey::{self, Assertion, Flags, NewPasskey};
use keyforge_vault::fold;
use std::collections::BTreeMap;

/// Le lecteur de l'extension de remplissage automatique.
///
/// Les méthodes qui changent quelque chose rendent un [`Deposit`], à ranger dans le trousseau
/// partagé **avant** de se servir du résultat. Si le rangement échoue, abandonner la demande et
/// rouvrir le lecteur.
#[derive(Debug)]
pub struct Autofill {
    key: SymmetricKey,
    entries: Vec<Entry>,
    /// La date du dernier dépôt.
    last: Millis,
    unreadable: Vec<Id>,
    synced: bool,
}

/// Une entrée, telle que l'extension la montre. Sans secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutofillEntry {
    /// L'entrée.
    pub id: Id,
    /// Son titre.
    pub title: String,
    /// Le nom d'utilisateur.
    pub username: String,
    /// Le nom d'hôte de son premier site lisible, en ASCII : un nom qui en imite un autre se voit.
    pub site: Option<String>,
    /// Favorite.
    pub favorite: bool,
}

/// Ce que le champ attend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wanted {
    /// Un mot de passe.
    Password,
    /// Un code de validation.
    Code,
}

/// Les entrées à proposer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutofillList {
    /// Celles du site demandé, les plus sûres d'abord ; aussi sûres l'une que l'autre, les favorites
    /// d'abord.
    pub suggested: Vec<AutofillEntry>,
    /// Les autres, que l'utilisateur peut chercher, les favorites d'abord. Les remplir demande son
    /// accord ([`Destination::ChosenByUser`]).
    pub others: Vec<AutofillEntry>,
}

/// À qui un secret va être donné.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// Au site ou à l'app, par les identifiants de service qu'iOS a transmis. Refusé si l'entrée
    /// n'est pas la leur.
    Services(Vec<String>),
    /// À un autre site que celui de l'entrée, ou à un site inconnu. Seulement si l'utilisateur a
    /// lui-même choisi cette entrée parmi [`AutofillList::others`], averti que le site n'est pas
    /// le même.
    ChosenByUser,
}

/// De quoi remplir un formulaire de connexion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutofillCredential {
    /// Le nom d'utilisateur ; à défaut, le titre.
    pub user: String,
    /// Le mot de passe.
    pub password: SecretString,
}

/// Un résultat à n'utiliser qu'une fois son dépôt rangé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending<T> {
    /// Le dépôt, à ranger d'abord.
    pub deposit: Deposit,
    /// Le résultat.
    pub value: T,
}

/// Un identifiant qu'iOS demande d'enregistrer, après une inscription ou un changement de mot de
/// passe.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveRequest {
    /// L'identifiant de service : un domaine ou une adresse.
    pub service: String,
    /// Le nom d'utilisateur, parfois vide.
    pub username: String,
    /// Le mot de passe.
    pub password: SecretString,
    /// Le titre proposé, s'il y en a un.
    pub title: Option<String>,
}

/// Ce qu'un enregistrement changerait, à montrer avant de le confirmer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavePlan {
    /// Déjà dans KeyForge, avec ce mot de passe.
    Unchanged,
    /// Une nouvelle entrée.
    Add {
        /// Son titre.
        title: String,
    },
    /// Un nouveau mot de passe pour une entrée connue.
    Update {
        /// L'entrée.
        entry: AutofillEntry,
    },
}

/// Ce qu'un site demande pour créer une passkey.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasskeyRequest {
    /// Le site (`rp.id`), tel que transmis par iOS.
    pub relying_party: String,
    /// Le nom d'utilisateur affiché.
    pub username: String,
    /// L'identifiant d'utilisateur choisi par le site.
    pub user_handle: Vec<u8>,
    /// Les algorithmes COSE acceptés. Vide : non précisé.
    pub algorithms: Vec<i64>,
    /// Les passkeys que le site connaît déjà (`excludeCredentials`).
    pub excluded: Vec<Vec<u8>>,
}

/// Une passkey créée : la réponse à rendre au site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedPasskey {
    /// L'identifiant de la passkey.
    pub credential_id: Vec<u8>,
    /// Les données d'authentificateur.
    pub authenticator_data: Vec<u8>,
    /// L'objet d'attestation.
    pub attestation_object: Vec<u8>,
}

/// Une passkey à proposer pour se connecter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyChoice {
    /// Son entrée.
    pub item: Id,
    /// Le titre de l'entrée.
    pub title: String,
    /// Le nom d'utilisateur.
    pub username: String,
    /// L'identifiant de la passkey, à donner à [`Autofill::sign_in`].
    pub credential_id: Vec<u8>,
}

impl Autofill {
    /// Ouvre l'instantané, et y ajoute les dépôts que l'app n'a pas encore versés. Un dépôt
    /// illisible n'empêche pas de remplir le reste : voir [`Autofill::unreadable`].
    pub fn open(key: &SymmetricKey, snapshot: &[u8], deposits: &[Deposit]) -> Result<Self> {
        let snapshot: Snapshot = open(key, &snapshot_context(), snapshot)?;
        let mut reader = Autofill {
            key: key.clone(),
            entries: snapshot.entries,
            last: Millis(0),
            unreadable: Vec::new(),
            synced: snapshot.synced,
        };
        let mut pending = BTreeMap::new();
        for deposit in deposits.iter().filter(|deposit| !snapshot.ingested.contains(&deposit.id)) {
            match deposit.open(key) {
                Ok(note) => drop(pending.insert((note.at, deposit.id), note.action)),
                Err(_) => reader.unreadable.push(deposit.id),
            }
        }
        for ((at, _), action) in pending {
            reader.last = at;
            reader.apply(action, at);
        }
        Ok(reader)
    }

    /// Les dépôts qui n'ont pas pu être lus. Ne pas les effacer.
    pub fn unreadable(&self) -> &[Id] {
        &self.unreadable
    }

    /// Les entrées à proposer pour les identifiants de service `services`. `text` les filtre,
    /// comme la recherche de KeyForge.
    pub fn list(&self, wanted: Wanted, services: &[String], text: &str) -> AutofillList {
        let asked = hosts(services);
        let text = fold(text.trim());
        let mut found: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| match wanted {
                Wanted::Password => !entry.password.is_empty(),
                Wanted::Code => entry.code().is_some(),
            })
            .filter(|entry| {
                [&entry.title, &entry.username]
                    .into_iter()
                    .chain(&entry.sites)
                    .any(|t| fold(t).contains(&text))
            })
            .map(|entry| ((fit(entry, &asked), entry.favorite), fold(&entry.title), entry))
            .collect();
        // Le site d'abord : une favorite d'un autre sous-domaine ne passe pas devant la bonne entrée.
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| (&a.1, a.2.id).cmp(&(&b.1, b.2.id))));
        let mut list = AutofillList::default();
        for ((fit, _), _, entry) in found {
            let section = if fit == Fit::None { &mut list.others } else { &mut list.suggested };
            section.push(entry.into());
        }
        list
    }

    /// Les suggestions à donner à iOS, sans secret.
    pub fn identities(&self) -> Vec<AutofillIdentity> {
        identities(&self.entries)
    }

    /// Le mot de passe d'une entrée.
    pub fn credential(&self, id: Id, destination: &Destination) -> Result<AutofillCredential> {
        let entry = self.entry(id, destination)?;
        if entry.password.is_empty() {
            return Err(CoreError::new(ErrorCode::Refused, "cette entrée n'a pas de mot de passe"));
        }
        Ok(AutofillCredential { user: entry.user().to_owned(), password: entry.password.clone() })
    }

    /// Le code de validation d'une entrée. Un code à compteur se demande avec
    /// [`Autofill::next_code`].
    pub fn code(&self, id: Id, destination: &Destination, now: Millis) -> Result<ValidationCode> {
        let otp = self.entry(id, destination)?.code().ok_or_else(no_code)?;
        match otp.kind() {
            OtpKind::Totp { period } => Ok(ValidationCode::Timed {
                code: otp.code_at(now)?,
                seconds_remaining: otp.seconds_remaining(now).unwrap_or(period),
                period,
            }),
            OtpKind::Hotp { .. } => Ok(ValidationCode::OnDemand),
        }
    }

    /// Le code à compteur suivant.
    pub fn next_code(
        &mut self,
        id: Id,
        destination: &Destination,
        now: Millis,
    ) -> Result<Pending<SecretString>> {
        let (value, next) = self.entry(id, destination)?.code().ok_or_else(no_code)?.next_hotp()?;
        let deposit = self.deposit(Action::Counter { item: id, otp: next.uri() }, now)?;
        Ok(Pending { deposit, value })
    }

    /// Ce que [`Autofill::save`] changerait.
    ///
    /// L'entrée mise à jour est celle du **même** site et du même nom d'utilisateur. Sans nom
    /// d'utilisateur, c'est l'unique entrée du site ; s'il y en a plusieurs, une nouvelle entrée
    /// plutôt qu'un choix au hasard. Un sous-domaine n'est pas le même site : jamais
    /// d'écrasement par ressemblance.
    pub fn save_plan(&self, request: &SaveRequest) -> SavePlan {
        if request.password.is_empty() {
            return SavePlan::Unchanged;
        }
        match self.saved(request) {
            Some(entry) if entry.password == request.password => SavePlan::Unchanged,
            Some(entry) => SavePlan::Update { entry: entry.into() },
            None => {
                let given = request.title.as_deref().unwrap_or_default().trim();
                let title = match Host::parse(&request.service) {
                    _ if !given.is_empty() => given.to_owned(),
                    Some(host) => host.to_string(),
                    None => "Sans titre".to_owned(),
                };
                SavePlan::Add { title }
            }
        }
    }

    /// Enregistre un identifiant, une fois que l'utilisateur l'a confirmé. `None` : rien à faire.
    pub fn save(&mut self, request: &SaveRequest, now: Millis) -> Result<Option<Deposit>> {
        let given = request.username.trim().to_owned();
        let (item, title, username) = match self.save_plan(request) {
            SavePlan::Unchanged => return Ok(None),
            SavePlan::Add { title } => (Id::random(), title, given),
            SavePlan::Update { entry } => (entry.id, entry.title, entry.username),
        };
        let site = Host::parse(&request.service).map(|host| host.to_string()).unwrap_or_default();
        let action = Action::Login { item, title, site, username, password: request.password.clone() };
        self.deposit(action, now).map(Some)
    }

    /// Les passkeys de ce site, parmi celles qu'il accepte (`allowCredentials` ; vide : toutes).
    /// `relying_party` doit être exactement leur site.
    pub fn passkeys(&self, relying_party: &str, allowed: &[Vec<u8>]) -> Vec<PasskeyChoice> {
        let mut choices: Vec<_> = self
            .site_passkeys(relying_party)
            .filter(|(_, passkey)| allowed.is_empty() || allowed.contains(&passkey.credential_id))
            .map(|(entry, passkey)| PasskeyChoice {
                item: entry.id,
                title: entry.title.clone(),
                username: passkey.username.clone(),
                credential_id: passkey.credential_id.clone(),
            })
            .collect();
        choices.sort_by_cached_key(|choice| (fold(&choice.username), choice.credential_id.clone()));
        choices
    }

    /// Répond à une demande de connexion avec la passkey `credential_id`, prise dans
    /// [`Autofill::passkeys`] avec les mêmes arguments.
    ///
    /// `flags` : ce qui a eu lieu, et rien de plus ([`Flags`]). Si la synchronisation est active, BS
    /// est annoncé de lui-même.
    pub fn sign_in(
        &self,
        credential_id: &[u8],
        relying_party: &str,
        allowed: &[Vec<u8>],
        client_data_hash: &[u8; 32],
        flags: Flags,
    ) -> Result<Assertion> {
        let (_, passkey) = self
            .site_passkeys(relying_party)
            .filter(|(_, passkey)| allowed.is_empty() || allowed.contains(&passkey.credential_id))
            .find(|(_, passkey)| passkey.credential_id == credential_id)
            .ok_or_else(CoreError::not_found)?;
        Ok(passkey::assert(passkey, relying_party, client_data_hash, self.announced(flags))?)
    }

    /// Crée une passkey. [`ErrorCode::AlreadyExists`] si KeyForge en a déjà une que le site
    /// exclut : le dire à iOS, qui l'explique au site.
    ///
    /// Une passkey du même compte sur le même site est remplacée, comme le veut WebAuthn ;
    /// l'ancienne reste dans l'historique de son entrée.
    pub fn create_passkey(
        &mut self,
        request: &PasskeyRequest,
        flags: Flags,
        now: Millis,
    ) -> Result<Pending<CreatedPasskey>> {
        let site = request.relying_party.as_str();
        if is_public_suffix(&site.to_ascii_lowercase()) {
            return Err(CoreError::invalid("ce nom de domaine n'est pas celui d'un site"));
        }
        if self.site_passkeys(site).any(|(_, passkey)| request.excluded.contains(&passkey.credential_id)) {
            return Err(CoreError::new(
                ErrorCode::AlreadyExists,
                "KeyForge a déjà une passkey pour ce compte",
            ));
        }
        let wanted = NewPasskey {
            relying_party: site,
            username: &request.username,
            user_handle: &request.user_handle,
            algorithms: &request.algorithms,
        };
        let created = passkey::register(&wanted, self.announced(flags), &mut system_random())?;
        let same_account = self
            .site_passkeys(site)
            .find(|(_, known)| known.user_handle == created.passkey.user_handle)
            .map(|(entry, _)| (entry.id, entry.title.clone()));
        let login = self.login_beside(&created.passkey);
        let near = login.map(|login| login.id);
        let title = login.map_or_else(|| site.to_owned(), |login| login.title.clone());
        let (item, title) = same_account.unwrap_or_else(|| (Id::random(), title));
        let value = CreatedPasskey {
            credential_id: created.passkey.credential_id.clone(),
            authenticator_data: created.authenticator_data,
            attestation_object: created.attestation_object,
        };
        let deposit = self.deposit(Action::Passkey { item, title, near, passkey: created.passkey }, now)?;
        Ok(Pending { deposit, value })
    }

    /// Une passkey synchronisée est sauvegardée, que l'appelant le sache ou non.
    fn announced(&self, flags: Flags) -> Flags {
        Flags { backed_up: flags.backed_up || self.synced, ..flags }
    }

    /// L'identifiant du même compte qu'une passkey neuve.
    fn login_beside(&self, passkey: &Passkey) -> Option<&Entry> {
        let user = passkey.username.trim().to_lowercase();
        self.entries.iter().find(|entry| {
            entry.passkeys.is_empty()
                && !user.is_empty()
                && entry.username.trim().to_lowercase() == user
                && entry.hosts().any(|host| site::belongs_to(host.name(), &passkey.relying_party))
        })
    }

    fn site_passkeys(&self, relying_party: &str) -> impl Iterator<Item = (&Entry, &Passkey)> {
        self.entries
            .iter()
            .flat_map(|entry| entry.passkeys.iter().map(move |passkey| (entry, passkey)))
            .filter(move |(_, passkey)| passkey.relying_party == relying_party)
    }

    /// L'entrée qu'un enregistrement mettrait à jour.
    fn saved(&self, request: &SaveRequest) -> Option<&Entry> {
        let asked = [Host::parse(&request.service)?];
        let name = request.username.trim().to_lowercase();
        let same_account = |entry: &&Entry| name.is_empty() || entry.username.trim().to_lowercase() == name;
        let same_site =
            self.entries.iter().filter(|entry| entry.passkeys.is_empty() && fit(entry, &asked) == Fit::Same);
        let known: Vec<&Entry> = same_site.filter(same_account).collect();
        // Des doublons, ou un formulaire sans nom d'utilisateur : ce mot de passe est peut-être déjà là.
        let exact = known.iter().find(|entry| entry.password == request.password);
        let first = known.first().filter(|_| !name.is_empty() || known.len() == 1);
        exact.or(first).copied()
    }

    /// L'entrée, si elle peut aller à cette destination.
    fn entry(&self, id: Id, destination: &Destination) -> Result<&Entry> {
        let entry = self.entries.iter().find(|entry| entry.id == id).ok_or_else(CoreError::not_found)?;
        match destination {
            Destination::Services(services) if fit(entry, &hosts(services)) == Fit::None => {
                Err(CoreError::new(ErrorCode::Refused, "cette entrée n'est pas celle de ce site"))
            }
            _ => Ok(entry),
        }
    }

    /// Scelle une action et la prend en compte ici.
    fn deposit(&mut self, action: Action, now: Millis) -> Result<Deposit> {
        check(&action)?;
        let replaced = match &action {
            Action::Login { item, .. } => {
                self.entries.iter().find(|entry| entry.id == *item).and_then(|entry| entry.changed)
            }
            _ => None,
        };
        let at = now.max(Millis(self.last.0.saturating_add(1))).max(replaced.unwrap_or_default());
        let note = Note { version: VERSION, at, action };
        let deposit = Deposit::seal(&self.key, &note)?;
        self.last = at;
        self.apply(note.action, at);
        Ok(deposit)
    }

    /// Reporte une action sur les entrées, comme le fera le coffre.
    fn apply(&mut self, action: Action, at: Millis) {
        match action {
            Action::Login { item, title, site, username, password } => {
                if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == item) {
                    // Encore changé dans KeyForge depuis : le coffre gardera le plus récent.
                    if entry.changed.is_none_or(|changed| changed <= at) {
                        (entry.password, entry.changed) = (password, Some(at));
                    }
                    return;
                }
                self.add(item, title, new_login(site, username, password, Some(at)));
            }
            Action::Passkey { item, title, passkey, .. } => {
                let favorite = self.entries.iter().any(|entry| entry.id == item && entry.favorite);
                self.entries.retain(|entry| entry.id != item);
                self.add(item, title, Payload::Passkey(passkey));
                self.entries.iter_mut().filter(|e| e.id == item).for_each(|entry| entry.favorite = favorite);
            }
            Action::Counter { item, otp } => {
                if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == item)
                    && let (Some(known), Ok(used)) = (entry.code(), Otp::parse(otp.expose()))
                    && is_ahead(&used, &known)
                {
                    entry.otp = Some(otp);
                }
            }
        }
    }

    fn add(&mut self, id: Id, title: String, payload: Payload) {
        let item = Item { id, ..Item::new(id, title, payload, Millis(0)) };
        self.entries.extend(Entry::of(&item));
    }
}

impl From<&Entry> for AutofillEntry {
    fn from(entry: &Entry) -> Self {
        AutofillEntry {
            id: entry.id,
            title: entry.title.clone(),
            username: entry.username.clone(),
            site: entry.hosts().next().map(|host| host.to_string()),
            favorite: entry.favorite,
        }
    }
}

/// Le site qui convient le mieux parmi ceux d'une entrée.
fn fit(entry: &Entry, asked: &[Host]) -> Fit {
    let fits =
        entry.hosts().flat_map(|own| asked.iter().map(move |asked| own.fit(asked)).collect::<Vec<_>>());
    fits.max().unwrap_or(Fit::None)
}

fn hosts(services: &[String]) -> Vec<Host> {
    services.iter().filter_map(|service| Host::parse(service)).collect()
}

/// Refuse ici, pendant que l'utilisateur est là, ce que le coffre refuserait plus tard.
fn check(action: &Action) -> Result<()> {
    let (title, payload) = match action.clone() {
        Action::Login { title, site, username, password, .. } => {
            (title, new_login(site, username, password, None))
        }
        Action::Passkey { title, passkey, .. } => (title, Payload::Passkey(passkey)),
        Action::Counter { .. } => return Ok(()),
    };
    Ok(Item::new(Id::random(), title, payload, Millis(0)).validate()?)
}

fn no_code() -> CoreError {
    CoreError::new(ErrorCode::Refused, "cette entrée n'a pas de code de validation")
}
