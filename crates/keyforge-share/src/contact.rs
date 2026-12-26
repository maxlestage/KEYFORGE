use crate::{PublicBundle, Result, ShareError, session};
use keyforge_domain::{Contact, ContactStatus, Id, Millis, ShareSession};

/// Un contact ajouté, à écrire avec les sessions qui lui reviennent.
#[derive(Clone, Debug)]
pub struct AddedContact {
    /// Le contact, non vérifié.
    pub contact: Contact,
    /// Les sessions déjà ouvertes par cet expéditeur quand il était inconnu : rattachées au
    /// contact, elles gardent la conversation lisible.
    pub sessions: Vec<ShareSession>,
}

/// Que faire si un nouveau paquet porte une autre identité que l'ancien.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityChange {
    /// Refuser ([`ShareError::IdentityChanged`]) : la réponse par défaut. Un changement
    /// d'identité est un nouvel appareil… ou quelqu'un qui se fait passer pour le contact.
    Refuse,
    /// L'utilisateur, averti, accepte la nouvelle identité. Le contact redevient non vérifié.
    Accept,
}

/// Un contact dont le paquet a changé.
#[derive(Clone, Debug)]
pub struct UpdatedContact {
    /// Le contact, à écrire.
    pub contact: Contact,
    /// Vrai si son identité n'est plus la même.
    pub identity_changed: bool,
    /// Les sessions de l'ancienne identité, à effacer.
    pub removed_sessions: Vec<Id>,
}

/// Ajoute un contact depuis son paquet de clés. Il est « non vérifié » jusqu'à
/// [`verify_contact`].
///
/// Refuse une identité déjà connue : pour un paquet renouvelé, voir [`update_bundle`]. Une
/// identité révoquée ne revient pas par un simple ajout ([`ShareError::ContactRevoked`]).
pub fn add_contact(
    name: &str,
    bundle: &PublicBundle,
    contacts: &[Contact],
    sessions: &[ShareSession],
    now: Millis,
) -> Result<AddedContact> {
    if let Some(known) = find_by_identity(contacts, &bundle.identity_key()) {
        return Err(match known.status {
            ContactStatus::Revoked => ShareError::ContactRevoked(known.id),
            _ => ShareError::KnownContact(known.id),
        });
    }
    let contact = Contact {
        id: Id::random(),
        name: name.trim().to_owned(),
        bundle: bundle.to_bytes(),
        bundle_at: Some(now),
        fingerprint: bundle.fingerprint(),
        status: ContactStatus::Unverified,
        verified_at: None,
        signing_key: None,
        created_at: now,
        updated_at: now,
    };
    contact.validate()?;
    let sessions = sessions
        .iter()
        .filter(|s| session::peer(s) == Some(bundle.identity_key()))
        .map(|s| ShareSession { contact: contact.id, ..s.clone() })
        .collect();
    Ok(AddedContact { contact, sessions })
}

/// Marque un contact comme vérifié. `compared` est l'empreinte que l'utilisateur a
/// réellement comparée : si le paquet a changé entre l'affichage et la confirmation, la
/// vérification est refusée. La casse, les espaces et les tirets sont ignorés.
pub fn verify_contact(contact: &Contact, compared: &str, now: Millis) -> Result<Contact> {
    if contact.status == ContactStatus::Revoked {
        return Err(ShareError::ContactRevoked(contact.id));
    }
    // L'empreinte est recalculée sur le paquet : c'est lui qui servira à chiffrer.
    let fingerprint = PublicBundle::from_bytes(&contact.bundle)?.fingerprint();
    if !same_fingerprint(&fingerprint, compared) {
        return Err(ShareError::FingerprintMismatch);
    }
    Ok(Contact {
        fingerprint,
        status: ContactStatus::Verified,
        verified_at: Some(now),
        updated_at: now,
        ..contact.clone()
    })
}

/// Révoque un contact : plus rien ne lui est envoyé, ses messages sont refusés. Ses
/// sessions restent en place pour que ses messages soient reconnus, et refusés pour la
/// bonne raison.
pub fn revoke_contact(contact: &Contact, now: Millis) -> Contact {
    Contact { status: ContactStatus::Revoked, verified_at: None, updated_at: now, ..contact.clone() }
}

/// Lève une révocation. Le contact redevient « non vérifié » : l'empreinte est à comparer
/// de nouveau.
pub fn reinstate_contact(contact: &Contact, now: Millis) -> Contact {
    Contact {
        status: ContactStatus::Unverified,
        verified_at: None,
        // La raison de la révocation vaut aussi pour elle : elle se compare de nouveau.
        signing_key: None,
        updated_at: now,
        ..contact.clone()
    }
}

/// Remplace le paquet d'un contact.
///
/// Même identité, clés pré-signées neuves : le cas courant, la vérification est gardée.
/// Autre identité : refusée sauf [`IdentityChange::Accept`] ; le contact redevient alors
/// non vérifié et ses anciennes sessions sont à effacer.
pub fn update_bundle(
    contact: &Contact,
    bundle: &PublicBundle,
    change: IdentityChange,
    contacts: &[Contact],
    sessions: &[ShareSession],
    now: Millis,
) -> Result<UpdatedContact> {
    if contact.status == ContactStatus::Revoked {
        return Err(ShareError::ContactRevoked(contact.id));
    }
    if let Some(other) = find_by_identity(contacts, &bundle.identity_key()).filter(|c| c.id != contact.id) {
        return Err(match other.status {
            ContactStatus::Revoked => ShareError::ContactRevoked(other.id),
            _ => ShareError::KnownContact(other.id),
        });
    }
    // Un ancien paquet illisible ne prouve pas que l'identité est la même.
    let old = PublicBundle::from_bytes(&contact.bundle).ok();
    let identity_changed = !old.as_ref().is_some_and(|o| o.same_identity(bundle));
    if identity_changed && change == IdentityChange::Refuse {
        return Err(ShareError::IdentityChanged);
    }
    let mut updated = Contact {
        bundle: bundle.to_bytes(),
        bundle_at: Some(now),
        fingerprint: bundle.fingerprint(),
        updated_at: now,
        ..contact.clone()
    };
    let mut removed_sessions = Vec::new();
    if identity_changed {
        updated.status = ContactStatus::Unverified;
        updated.verified_at = None;
        updated.signing_key = None;
        let old_key = old.map(|o| o.identity_key());
        removed_sessions = sessions
            .iter()
            .filter(|s| s.contact == contact.id || (old_key.is_some() && session::peer(s) == old_key))
            .map(|s| s.id)
            .collect();
    }
    Ok(UpdatedContact { contact: updated, identity_changed, removed_sessions })
}

/// Le contact qui a cette clé d'échange. Un contact révoqué l'emporte sur un doublon : une
/// base incohérente ne doit pas rouvrir une porte fermée.
pub(crate) fn find_by_identity<'a>(contacts: &'a [Contact], key: &[u8; 32]) -> Option<&'a Contact> {
    let matching = || {
        contacts
            .iter()
            .filter(|c| PublicBundle::from_bytes(&c.bundle).is_ok_and(|b| b.identity_key() == *key))
    };
    matching().find(|c| c.status == ContactStatus::Revoked).or_else(|| matching().next())
}

/// Vrai si deux empreintes sont la même, à la casse, aux espaces et aux tirets près.
pub fn same_fingerprint(a: &str, b: &str) -> bool {
    normalize(a) == normalize(b)
}

fn normalize(fingerprint: &str) -> String {
    fingerprint
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '\u{2010}'..='\u{2015}'))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}
