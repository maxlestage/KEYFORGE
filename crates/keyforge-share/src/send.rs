use crate::{Body, PublicBundle, Result, ShareError, keys, session};
use brocolis_proto::Session4;
use brocolis_proto::paquet::{PREKEY_GRACE, PREKEY_ROTATION};
use keyforge_crypto::system_random;
use keyforge_domain::{Contact, ContactStatus, Id, KeyMaterial, Millis, ShareSession};

/// Comment envoyer un message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Delivery {
    /// Reprend la conversation, ou en ouvre une : chaque message renouvelle les clés. Pour
    /// KeyForge 2 et les apps Brocolis.
    #[default]
    Conversation,
    /// Un message autonome, dans une session neuve. Le seul que KeyForge 1 et le site
    /// ouvrent ; c'est aussi la façon de recommencer quand le correspondant a perdu la
    /// conversation (appareil réinitialisé, sauvegarde restaurée).
    Standalone,
}

/// Un message chiffré, prêt à partir par n'importe quel canal.
#[derive(Clone, Debug)]
pub struct Sent {
    /// Le message (`[[BROCOLIS:v4:…]]`).
    pub token: String,
    /// La session, à écrire **avant** de donner le message : la perdre ferait réutiliser
    /// une clé. `None` seulement pour un message à soi-même.
    pub session: Option<ShareSession>,
    /// Vrai si l'empreinte du destinataire n'a jamais été comparée.
    pub recipient_unverified: bool,
    /// Vrai si le message ouvre une conversation avec un paquet reçu il y a plus de 37
    /// jours : le destinataire a pu effacer ces clés, et ne plus pouvoir lire.
    ///
    /// `false` n'est pas une promesse : le paquet pouvait déjà être ancien à sa réception.
    pub bundle_may_be_expired: bool,
}

/// Chiffre `body` pour un contact, au nom de l'identité de `key`.
///
/// `sessions` : toutes les sessions connues ; seules celles de ce contact et de cette
/// identité sont considérées.
pub fn send(
    key: &KeyMaterial,
    contact: &Contact,
    sessions: &[ShareSession],
    body: &Body,
    delivery: Delivery,
    now: Millis,
) -> Result<Sent> {
    if contact.status == ContactStatus::Revoked {
        return Err(ShareError::ContactRevoked(contact.id));
    }
    let text = body.encode()?;
    let device = keys::load(key)?;
    let bundle = PublicBundle::from_bytes(&contact.bundle)?;
    let peer = bundle.identity_key();
    let to_self = peer == device.identity().dh;

    let resumed = match delivery {
        Delivery::Conversation if !to_self => resumable(key.identity, contact, &peer, sessions),
        _ => None,
    };
    let (id, mut state) = match resumed {
        Some(found) => found,
        None => (Id::random(), device.initiate4(bundle.inner(), &mut system_random())?),
    };
    let token = state.encrypt(&text)?;
    let prekey_life = (PREKEY_ROTATION + PREKEY_GRACE).saturating_mul(1000);
    Ok(Sent {
        token,
        // À soi-même, garder la session n'a pas de sens : les deux bouts seraient confondus.
        session: if to_self {
            None
        } else {
            Some(session::store(id, contact.id, key.identity, &state, now)?)
        },
        recipient_unverified: contact.status != ContactStatus::Verified && !to_self,
        bundle_may_be_expired: !state.is_confirmed() && now.since(contact.bundle_date()) > prekey_life,
    })
}

/// La session à reprendre. Une session sans réponse, ouverte avant son dernier paquet,
/// a pu viser des clés remplacées depuis : mieux vaut en ouvrir une neuve. Une
/// session illisible est ignorée : une neuve la remplace sans risque.
fn resumable(
    identity: Id,
    contact: &Contact,
    peer: &[u8; 32],
    sessions: &[ShareSession],
) -> Option<(Id, Session4)> {
    let (record, state) = sessions
        .iter()
        .filter(|s| s.identity == identity)
        .filter_map(|s| session::load(s).ok().map(|state| (s, state)))
        .filter(|(_, state)| state.peer_identity().as_ref() == Some(peer))
        .max_by_key(|(record, state)| session::recency(record, state))?;
    (state.is_confirmed() || record.last_used_at >= contact.bundle_date()).then_some((record.id, state))
}
