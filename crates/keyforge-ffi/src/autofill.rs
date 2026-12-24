//! Le remplissage automatique : ce que l'app prépare, ce que l'extension lit et dépose.

use crate::error::Result;
use crate::guard::{Slot, contain};
use crate::items::ValidationCode;
use crate::session::KeyForgeSession;
use crate::types::{Count, Id, SecretBytes, SecretString, now};
use keyforge_core::{Autofill, CoreError, SymmetricKey};
use std::sync::Arc;

pub(crate) use keyforge_core::{
    AutofillCredential, AutofillEntry, AutofillIdentity, AutofillKind, AutofillList, CreatedPasskey, Deposit,
    PasskeyChoice, PasskeyFlags, PasskeyRequest, SavePlan, SaveRequest,
};

pub(crate) type AutofillWanted = keyforge_core::Wanted;
pub(crate) type AutofillDestination = keyforge_core::Destination;
pub(crate) type PasskeyAssertion = keyforge_core::Assertion;

/// Un dépôt de l'extension : un élément du trousseau partagé.
#[uniffi::remote(Record)]
pub struct Deposit {
    /// Son nom dans le trousseau. Les octets y sont liés : renommé, un dépôt ne s'ouvre plus.
    pub id: Id,
    /// Ses octets, scellés par la clé de remplissage.
    pub data: Vec<u8>,
}

/// Ce que `ingest` a fait des dépôts.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct IngestedDeposits {
    /// Versés, maintenant ou auparavant : à effacer du trousseau, une fois le nouvel instantané
    /// écrit.
    pub done: Vec<Id>,
    /// Illisibles, ou d'une version plus récente : les garder, et le dire à l'utilisateur.
    pub refused: Vec<Id>,
}

/// Ce que `importAutofill` a repris. Sans secret.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AutofillImport {
    /// Les entrées créées.
    pub created: Vec<Id>,
    /// Les entrées complétées, mises à jour ou sorties de la corbeille. L'ancien contenu est dans leur
    /// historique.
    pub updated: Vec<Id>,
    /// Les entrées dont la version de l'instantané n'est pas celle qui est en place : elle est dans leur
    /// historique. Pour une autre passkey, la nouvelle entrée, rangée à côté.
    pub conflicts: Vec<Id>,
    /// Ce que le coffre avait déjà.
    pub unchanged: Count,
    /// Ce qui n'est **pas** repris : contraire aux règles du coffre, ou la même entrée répétée sans fin. S'il
    /// y en a, garder l'instantané.
    pub refused: Count,
    /// Les dépôts, comme les rend `ingest`.
    pub deposits: IngestedDeposits,
    /// Vrai si tout a été relu sur le disque. Ne jamais effacer l'instantané sans cela.
    pub verified: bool,
}

/// Une suggestion pour `ASCredentialIdentityStore`. Sans secret.
#[uniffi::remote(Record)]
pub struct AutofillIdentity {
    /// L'entrée.
    pub item: Id,
    /// Le site : un nom d'hôte en ASCII. Pour une passkey, `rp.id`.
    pub service: String,
    /// Le nom d'utilisateur ; à défaut, le titre.
    pub user: String,
    /// Ce que l'entrée remplit.
    pub kind: AutofillKind,
}

/// Ce qu'une suggestion remplit.
#[uniffi::remote(Enum)]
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

/// Ce qu'iOS demande.
#[uniffi::remote(Enum)]
pub enum AutofillWanted {
    /// Un mot de passe.
    Password,
    /// Un code de validation.
    Code,
}

/// À qui le secret sera donné.
#[uniffi::remote(Enum)]
pub enum AutofillDestination {
    /// Au site ou à l'app, par les identifiants de service qu'iOS a transmis. Refusé si l'entrée
    /// n'est pas la leur.
    Services(Vec<String>),
    /// À un autre site que celui de l'entrée. Seulement si l'utilisateur a lui-même choisi cette
    /// entrée parmi `others`, averti que le site n'est pas le même.
    ChosenByUser,
}

/// Une entrée à proposer. Sans secret.
#[uniffi::remote(Record)]
pub struct AutofillEntry {
    /// L'entrée.
    pub id: Id,
    /// Son titre.
    pub title: String,
    /// Le nom d'utilisateur.
    pub username: String,
    /// Le nom d'hôte de son premier site, en ASCII : un nom qui en imite un autre se voit.
    pub site: Option<String>,
    /// Favorite.
    #[uniffi(default)]
    pub favorite: bool,
}

/// Les entrées à proposer.
#[uniffi::remote(Record)]
pub struct AutofillList {
    /// Celles du site demandé, les plus sûres d'abord ; à égalité, les favorites.
    pub suggested: Vec<AutofillEntry>,
    /// Les autres, les favorites d'abord. Les remplir demande `chosenByUser`.
    pub others: Vec<AutofillEntry>,
}

/// Un identifiant à remplir.
#[uniffi::remote(Record)]
pub struct AutofillCredential {
    /// Le nom d'utilisateur ; à défaut, le titre.
    pub user: String,
    /// Le mot de passe.
    pub password: SecretString,
}

/// Un code à compteur, et le dépôt à ranger **avant** de le donner.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PendingCode {
    /// Le dépôt.
    pub deposit: Deposit,
    /// Le code.
    pub code: SecretString,
}

/// Une passkey créée, et le dépôt à ranger **avant** de répondre au site.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PendingPasskey {
    /// Le dépôt.
    pub deposit: Deposit,
    /// La réponse.
    pub passkey: CreatedPasskey,
}

/// Un identifiant qu'iOS propose d'enregistrer.
#[uniffi::remote(Record)]
pub struct SaveRequest {
    /// L'identifiant de service : un domaine ou une adresse.
    pub service: String,
    /// Le nom d'utilisateur, parfois vide.
    pub username: String,
    /// Le mot de passe.
    pub password: SecretString,
    /// Le titre proposé, s'il y en a un.
    #[uniffi(default)]
    pub title: Option<String>,
}

/// Ce qu'enregistrer un identifiant changerait.
#[uniffi::remote(Enum)]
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

/// Une demande de création de passkey.
#[uniffi::remote(Record)]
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
    #[uniffi(default)]
    pub excluded: Vec<Vec<u8>>,
}

/// Une passkey créée : la réponse à donner à iOS.
#[uniffi::remote(Record)]
pub struct CreatedPasskey {
    /// L'identifiant de la passkey.
    pub credential_id: Vec<u8>,
    /// Les données d'authentificateur.
    pub authenticator_data: Vec<u8>,
    /// L'objet d'attestation.
    pub attestation_object: Vec<u8>,
}

/// Une passkey à proposer.
#[uniffi::remote(Record)]
pub struct PasskeyChoice {
    /// Son entrée.
    pub item: Id,
    /// Le titre de l'entrée.
    pub title: String,
    /// Le nom d'utilisateur.
    pub username: String,
    /// L'identifiant de la passkey, à donner à `signIn`.
    pub credential_id: Vec<u8>,
}

/// Ce qui a eu lieu avant de répondre à un site, et rien de plus.
#[uniffi::remote(Record)]
pub struct PasskeyFlags {
    /// La personne était là (elle a fait un geste).
    pub user_present: bool,
    /// Elle a été vérifiée (Face ID, Touch ID, code).
    pub user_verified: bool,
    /// La passkey est dans une sauvegarde. Synchronisation active : le cœur l'annonce de lui-même.
    #[uniffi(default)]
    pub backed_up: bool,
}

/// La réponse à une demande de connexion.
#[uniffi::remote(Record)]
pub struct PasskeyAssertion {
    /// L'identifiant de la passkey.
    pub credential_id: Vec<u8>,
    /// L'identifiant d'utilisateur du site.
    pub user_handle: SecretBytes,
    /// Les données d'authentificateur.
    pub authenticator_data: Vec<u8>,
    /// La signature.
    pub signature: Vec<u8>,
}

/// Le remplissage automatique, côté app.
#[uniffi::export]
impl KeyForgeSession {
    /// L'instantané scellé à ranger dans le trousseau partagé. À refaire après chaque changement
    /// d'une entrée, après `ingest` et après `rotateKeys`.
    pub fn autofill_snapshot(&self) -> Result<Vec<u8>> {
        self.call(|session, _| session.autofill_snapshot())
    }

    /// Les suggestions à donner à `ASCredentialIdentityStore`, sans secret.
    pub fn autofill_identities(&self) -> Result<Vec<AutofillIdentity>> {
        self.call(|session, _| session.autofill_identities())
    }

    /// Verse dans le coffre les dépôts de l'extension. Reverser un dépôt ne change rien.
    /// `previous_key` : l'autre clé de remplissage, tant que le trousseau en a deux.
    ///
    /// Ensuite, dans cet ordre : ranger `generation`, écrire le nouvel instantané, effacer les
    /// dépôts `done`.
    pub fn ingest(
        &self,
        deposits: Vec<Deposit>,
        previous_key: Option<SecretBytes>,
    ) -> Result<IngestedDeposits> {
        self.call(|session, now| {
            let previous = previous_key.map(|key| SymmetricKey::from_slice(key.expose())).transpose()?;
            let keyforge_core::Ingested { done, refused } =
                session.ingest(&deposits, previous.as_ref(), now)?;
            Ok(IngestedDeposits { done, refused })
        })
    }

    /// Reprend dans le coffre ouvert un instantané resté dans le trousseau (app réinstallée, coffre mis de
    /// côté) et les dépôts qui l'accompagnent : identifiants, codes de validation et passkeys, sans doublon,
    /// en une fois. `key` est la clé de remplissage qui a scellé l'instantané ; ce qui est nouveau va dans
    /// `vault`. Un instantané altéré ou d'un autre format est refusé, et rien ne change. La refaire non plus.
    ///
    /// Avant : la première fusion iCloud, comme pour une restauration (`checkReadyToRestore`). Ensuite, dans
    /// cet ordre : ranger `generation`, écrire le nouvel instantané, effacer les dépôts `done`. L'ancien
    /// instantané ne s'efface qu'à la demande de l'utilisateur, si `verified` est vrai et `refused` nul.
    pub fn import_autofill(
        &self,
        key: SecretBytes,
        snapshot: Vec<u8>,
        deposits: Vec<Deposit>,
        vault: Id,
    ) -> Result<AutofillImport> {
        self.call(|session, now| {
            let key = SymmetricKey::from_slice(key.expose())?;
            let report = session.import_autofill(&key, &snapshot, &deposits, vault, now)?;
            let keyforge_core::Ingested { done, refused } = report.deposits;
            Ok(AutofillImport {
                created: report.created,
                updated: report.updated,
                conflicts: report.conflicts,
                unchanged: report.unchanged,
                refused: report.refused,
                deposits: IngestedDeposits { done, refused },
                verified: report.verified,
            })
        })
    }
}

/// Le remplissage automatique, côté extension : l'instantané ouvert, sans jamais voir la base. Le
/// lâcher dès la réponse donnée.
#[derive(uniffi::Object)]
pub struct AutofillReader(Slot<Autofill>);

#[uniffi::export]
impl AutofillReader {
    /// Ouvre l'instantané, et y ajoute les dépôts que l'app n'a pas encore versés. `key` est la clé
    /// `autofill` de `SessionKeys`.
    #[uniffi::constructor]
    pub fn open(key: SecretBytes, snapshot: Vec<u8>, deposits: Vec<Deposit>) -> Result<Arc<Self>> {
        let reader =
            contain(|| Autofill::open(&SymmetricKey::from_slice(key.expose())?, &snapshot, &deposits))?;
        Ok(Arc::new(AutofillReader(Slot::new(reader))))
    }

    /// Les dépôts qui n'ont pas pu être lus. Ne pas les effacer.
    pub fn unreadable(&self) -> Result<Vec<Id>> {
        self.call(|reader| Ok(reader.unreadable().to_vec()))
    }

    /// Les entrées à proposer pour les identifiants de service `services`. `text` les filtre.
    #[uniffi::method(default(text = ""))]
    pub fn list(&self, wanted: AutofillWanted, services: Vec<String>, text: String) -> Result<AutofillList> {
        self.call(|reader| Ok(reader.list(wanted, &services, &text)))
    }

    /// Les suggestions à donner à `ASCredentialIdentityStore`, sans secret.
    pub fn identities(&self) -> Result<Vec<AutofillIdentity>> {
        self.call(|reader| Ok(reader.identities()))
    }

    /// Le mot de passe d'une entrée.
    pub fn credential(&self, id: Id, destination: AutofillDestination) -> Result<AutofillCredential> {
        self.call(|reader| reader.credential(id, &destination))
    }

    /// Le code de validation d'une entrée.
    pub fn code(&self, id: Id, destination: AutofillDestination) -> Result<ValidationCode> {
        self.call(|reader| reader.code(id, &destination, now()))
    }

    /// Le code à compteur suivant.
    pub fn next_code(&self, id: Id, destination: AutofillDestination) -> Result<PendingCode> {
        self.call(|reader| {
            let pending = reader.next_code(id, &destination, now())?;
            Ok(PendingCode { deposit: pending.deposit, code: pending.value })
        })
    }

    /// Ce que `save` changerait, à faire confirmer.
    pub fn save_plan(&self, request: SaveRequest) -> Result<SavePlan> {
        self.call(|reader| Ok(reader.save_plan(&request)))
    }

    /// Enregistre un identifiant : rend le dépôt à ranger. `nil` : rien à faire.
    pub fn save(&self, request: SaveRequest) -> Result<Option<Deposit>> {
        self.call(|reader| reader.save(&request, now()))
    }

    /// Les passkeys de ce site, parmi celles qu'il accepte (`allowed` vide : toutes).
    pub fn passkeys(&self, relying_party: String, allowed: Vec<Vec<u8>>) -> Result<Vec<PasskeyChoice>> {
        self.call(|reader| Ok(reader.passkeys(&relying_party, &allowed)))
    }

    /// Répond à une demande de connexion avec la passkey `credential_id`, prise dans `passkeys` avec
    /// les mêmes arguments. `client_data_hash` fait 32 octets.
    pub fn sign_in(
        &self,
        credential_id: Vec<u8>,
        relying_party: String,
        allowed: Vec<Vec<u8>>,
        client_data_hash: Vec<u8>,
        flags: PasskeyFlags,
    ) -> Result<PasskeyAssertion> {
        self.call(|reader| {
            let hash = client_data_hash.as_slice().try_into().map_err(|_| {
                CoreError::new(keyforge_core::ErrorCode::Invalid, "l'empreinte de la demande est invalide")
            })?;
            reader.sign_in(&credential_id, &relying_party, &allowed, hash, flags)
        })
    }

    /// Crée une passkey. `alreadyExists` si KeyForge en a déjà une que le site exclut
    /// (`matchedExcludedCredential`).
    pub fn create_passkey(&self, request: PasskeyRequest, flags: PasskeyFlags) -> Result<PendingPasskey> {
        self.call(|reader| {
            let pending = reader.create_passkey(&request, flags, now())?;
            Ok(PendingPasskey { deposit: pending.deposit, passkey: pending.value })
        })
    }
}

impl AutofillReader {
    fn call<T>(&self, body: impl FnOnce(&mut Autofill) -> keyforge_core::Result<T>) -> Result<T> {
        Ok(self.0.with(body)?)
    }
}
