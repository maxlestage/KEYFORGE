//! Ce que les listes montrent : jamais un secret, ni rien qui en soit tiré.

use crate::{Result, Session, site};
use keyforge_domain::{Id, Item, ItemKind, Login, Millis, Passkey, Payload, Revision};
use keyforge_files::safe_file_name;
use keyforge_vault::{ItemFilter, VaultEngine};
use std::collections::HashMap;

/// Une entrée, telle que les listes la montrent. Aucun secret : ni valeur, ni note, ni champ
/// libre, ni numéro de carte, même tronqué.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemSummary {
    /// L'identifiant.
    pub id: Id,
    /// Le coffre.
    pub vault: Id,
    /// Le type.
    pub kind: ItemKind,
    /// Le titre.
    pub title: String,
    /// De quoi la reconnaître, selon son type : identifiant, service, algorithme… Peut être vide.
    pub subtitle: String,
    /// Le nom d'hôte du premier site lisible.
    pub site: Option<String>,
    /// Les étiquettes.
    pub tags: Vec<String>,
    /// Le dossier (vide : à la racine).
    pub folder: String,
    /// Favorite.
    pub favorite: bool,
    /// Archivée.
    pub archived: bool,
    /// À la corbeille depuis cette date.
    pub trashed_at: Option<Millis>,
    /// Création.
    pub created_at: Millis,
    /// Dernière modification.
    pub updated_at: Millis,
    /// L'échéance la plus proche : choisie, de la carte, du certificat ou du renouvellement.
    pub expires_at: Option<Millis>,
    /// Porte un générateur de codes de validation.
    pub has_otp: bool,
    /// Est une passkey, ou un identifiant dont le site a une passkey active dans KeyForge.
    pub has_passkey: bool,
}

/// Une version passée d'une entrée, sans secret. Son contenu : [`Session::revision`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevisionSummary {
    /// L'identifiant de la version.
    pub id: Id,
    /// Quand elle a été remplacée.
    pub replaced_at: Millis,
    /// Son titre d'alors.
    pub title: String,
    /// Son sous-titre d'alors.
    pub subtitle: String,
    /// Vrai si son mot de passe, ou la valeur de sa clé d'API, a changé depuis : dans la version
    /// suivante, ou dans l'entrée actuelle.
    pub secret_replaced: bool,
}

impl ItemSummary {
    fn of(item: &Item, passkeys: &Passkeys<'_>) -> Self {
        let (site, has_otp, has_passkey) = match &item.payload {
            Payload::Login(login) => (
                login.urls.iter().find_map(|url| site::host(url)),
                login.otp.as_ref().is_some_and(|otp| !otp.is_empty()),
                passkeys.serve(login),
            ),
            Payload::Passkey(passkey) => (site::host(&passkey.relying_party), false, true),
            payload => (None, matches!(payload, Payload::Otp(_)), false),
        };
        ItemSummary {
            id: item.id,
            vault: item.vault,
            kind: item.kind(),
            title: item.title.clone(),
            subtitle: subtitle(item),
            site,
            tags: item.tags.clone(),
            folder: item.folder.clone(),
            favorite: item.favorite,
            archived: item.archived,
            trashed_at: item.trashed_at,
            created_at: item.created_at,
            updated_at: item.updated_at,
            expires_at: item.effective_expiry(),
            has_otp,
            has_passkey,
        }
    }
}

impl RevisionSummary {
    /// `next` : ce qui a remplacé cette version.
    pub(crate) fn of(revision: &Revision, next: &Item) -> Self {
        RevisionSummary {
            id: revision.id,
            replaced_at: revision.replaced_at,
            title: revision.item.title.clone(),
            subtitle: subtitle(&revision.item),
            secret_replaced: match (&revision.item.payload, &next.payload) {
                (Payload::Login(old), Payload::Login(new)) => old.password != new.password,
                (Payload::ApiSecret(old), Payload::ApiSecret(new)) => old.value != new.value,
                (old, new) => old.kind() != new.kind(),
            },
        }
    }
}

fn subtitle(item: &Item) -> String {
    match &item.payload {
        Payload::Login(login) => login.username.clone(),
        Payload::ApiSecret(api) => {
            let parts = [api.service.as_str(), api.environment.as_str()];
            parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
        }
        Payload::SshKey(key) => key.algorithm.clone(),
        Payload::Certificate(certificate) => certificate.subject.clone(),
        // Le lien contient le secret : seul le compte, relu par `keyforge-auth`, en sort.
        Payload::Otp(_) => {
            keyforge_auth::Otp::of_item(item).map(|otp| otp.account().to_owned()).unwrap_or_default()
        }
        Payload::Recovery(recovery) => {
            let left = recovery.codes.iter().filter(|code| code.used_at.is_none()).count();
            let left = match left {
                _ if recovery.codes.is_empty() => String::new(),
                0 => "tous utilisés".to_owned(),
                1 => "1 encore valable".to_owned(),
                left => format!("{left} encore valables"),
            };
            let parts = [recovery.service.as_str(), left.as_str()];
            parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
        }
        Payload::Document(document) => safe_file_name(&document.file_name),
        Payload::Payment(payment) => payment.holder.clone(),
        Payload::Passkey(passkey) => passkey.username.clone(),
        Payload::SecureNote(_) | Payload::Identity(_) => String::new(),
    }
}

/// Les passkeys actives, par site : une entrée à part de l'identifiant, que l'utilisateur
/// considère comme le même compte.
struct Passkeys<'a>(HashMap<&'a str, Vec<&'a Passkey>>);

impl<'a> Passkeys<'a> {
    fn of(engine: &'a VaultEngine) -> Self {
        let filter = ItemFilter { kinds: vec![ItemKind::Passkey], ..ItemFilter::default() };
        let mut sites: HashMap<&str, Vec<&Passkey>> = HashMap::new();
        for item in engine.items(&filter) {
            if let Payload::Passkey(passkey) = &item.payload {
                sites.entry(&passkey.relying_party).or_default().push(passkey);
            }
        }
        Passkeys(sites)
    }

    fn serve(&self, login: &Login) -> bool {
        !self.0.is_empty()
            && login.urls.iter().filter_map(|url| site::host(url)).any(|host| {
                self.0.iter().any(|(site, passkeys)| {
                    site::belongs_to(&host, site)
                        && passkeys.iter().any(|passkey| same_user(&login.username, &passkey.username))
                })
            })
    }
}

/// Un nom absent ne distingue personne.
fn same_user(a: &str, b: &str) -> bool {
    a.is_empty() || b.is_empty() || a.to_lowercase() == b.to_lowercase()
}

impl Session {
    /// Des entrées, en résumés.
    pub(crate) fn summaries<'a>(
        &self,
        items: impl IntoIterator<Item = &'a Item>,
    ) -> Result<Vec<ItemSummary>> {
        let passkeys = Passkeys::of(self.engine()?);
        Ok(items.into_iter().map(|item| ItemSummary::of(item, &passkeys)).collect())
    }
}
