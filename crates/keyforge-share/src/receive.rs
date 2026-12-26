use crate::{Body, Result, ShareError, contact, keys, session};
use brocolis_proto::jeton_v4::{HEAD, MAX_TOKEN_BYTES};
use brocolis_proto::{Content, Erreur, Token4};
use keyforge_crypto::{fingerprint, system_random};
use keyforge_domain::{Contact, ContactStatus, Id, KeyMaterial, Millis, SecretString, ShareSession};

const END: &str = "]]";
/// Le début commun aux messages de toutes les versions ; suivent son numéro et « : ».
const FAMILY: &str = "[[BROCOLIS:v";

/// Ce que l'on sait de l'expéditeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// Un contact dont l'empreinte a été comparée.
    Verified(Id),
    /// Un contact dont l'empreinte n'a jamais été comparée : à signaler.
    Unverified(Id),
    /// Personne de connu : à signaler, avec son empreinte.
    Unknown,
    /// Cette identité elle-même (un essai, ou une note à soi).
    Myself,
}

/// L'expéditeur d'un message, authentifié par le protocole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender {
    /// Sa clé d'échange X25519 : tout ce que le message révèle de son identité.
    pub identity_key: [u8; 32],
    /// L'empreinte de cette clé, la même que [`crate::PublicBundle::exchange_fingerprint`].
    pub exchange_fingerprint: String,
    /// Ce que l'on sait de lui.
    pub trust: Trust,
}

/// Un message ouvert, avec l'état à écrire en une transaction avant de l'afficher.
#[derive(Clone, Debug)]
pub struct Received {
    /// Ce qu'il contient.
    pub body: Body,
    /// Son texte déchiffré, à garder jusqu'à ce que l'utilisateur le range : [`Body::decode`] le relit.
    pub text: SecretString,
    /// Qui l'a écrit.
    pub sender: Sender,
    /// L'identité à qui il était destiné.
    pub identity: Id,
    /// La session, à écrire. Pour un expéditeur inconnu, son champ `contact` est
    /// provisoire : [`crate::add_contact`] rattachera la session. `None` seulement pour un
    /// message à soi-même.
    pub session: Option<ShareSession>,
    /// La clé de l'appareil, à écrire si elle est là : elle retient les premiers messages
    /// déjà lus. L'oublier permettrait un rejeu.
    pub key: Option<KeyMaterial>,
}

/// Vrai si le texte contient un message v4.
pub fn has_message(text: &str) -> bool {
    text.contains(HEAD)
}

/// Les messages v4 d'un texte collé, dans l'ordre, sans les ouvrir.
pub fn find_messages(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((token, after)) = next_message(rest) {
        found.push(token);
        rest = after;
    }
    found
}

fn next_message(text: &str) -> Option<(&str, &str)> {
    let start = text.get(text.find(HEAD)?..)?;
    let end = start.find(END)?.checked_add(END.len())?;
    start.split_at_checked(end)
}

/// Pourquoi un texte collé n'a aucun message v4 complet : il en contient un d'un autre format, ou rien.
/// Un message v4 coupé reste [`ShareError::NoMessage`].
pub fn no_message(text: &str) -> ShareError {
    let versions = text.split(FAMILY).skip(1).filter_map(|after| {
        let (version, _) = after.split_once(':')?;
        // `parse` accepterait un signe.
        version.bytes().all(|b| b.is_ascii_digit()).then(|| version.parse::<u8>().ok()).flatten()
    });
    versions
        .filter_map(|version| match version {
            1..=3 => Some(ShareError::OlderFormat),
            5.. => Some(ShareError::NewerFormat),
            _ => None,
        })
        .next()
        .unwrap_or(ShareError::NoMessage)
}

/// Le premier message d'un texte collé. Les espaces et retours à la ligne ajoutés par une
/// messagerie sont retirés ; le reste du décodage est strict.
fn decode_first(text: &str) -> Result<Token4> {
    let (token, _) = next_message(text).ok_or_else(|| no_message(text))?;
    if token.len() > 4 * MAX_TOKEN_BYTES {
        return Err(ShareError::TooLarge);
    }
    let compact: String = token.split_whitespace().collect();
    Ok(Token4::decode(&compact)?)
}

/// Ouvre le premier message d'un texte collé (voir [`find_messages`] s'il y en a plusieurs).
///
/// `keys` : les clés des identités Brocolis en service ; une identité dont la clé n'est pas
/// donnée ne reçoit plus rien, même par une session ouverte. `sessions` et `contacts` :
/// tout ce qui est connu.
///
/// Un message d'un contact révoqué, déjà lu, altéré ou au contenu invalide est refusé, et
/// comme aucun état n'est rendu, rien ne change.
pub fn receive(
    text: &str,
    keys: &[KeyMaterial],
    sessions: &[ShareSession],
    contacts: &[Contact],
    now: Millis,
) -> Result<Received> {
    let token = decode_first(text)?;
    let mut rng = system_random();
    // Un état illisible n'empêche pas d'essayer les autres ; il n'est signalé que si rien
    // n'ouvre le message.
    let mut unreadable = false;
    // Les identités qui ont déjà vu passer ce message. On n'en reste pas là : quand deux
    // identités de cet appareil s'écrivent, celle qui a envoyé le reconnaît d'abord. Mais
    // aucune ne l'ouvre deux fois : ses autres sessions et sa clé ne sont plus essayées.
    let mut replayed: Vec<Id> = Vec::new();

    for record in sessions {
        if !keys.iter().any(|k| k.identity == record.identity) || replayed.contains(&record.identity) {
            continue;
        }
        let Ok(mut state) = session::load(record) else {
            unreadable = true;
            continue;
        };
        let content = match state.decrypt(&token, now.seconds(), &mut rng) {
            Ok(content) => content,
            Err(Erreur::SessionInconnue) => continue,
            Err(Erreur::Rejoue) => {
                replayed.push(record.identity);
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let peer = state.peer_identity().ok_or(ShareError::State)?;
        let sender = identify(peer, contacts)?;
        // Le contact est retrouvé par la clé, jamais par l'identifiant rangé avec la
        // session : c'est la clé qui est authentifiée.
        let contact = match sender.trust {
            Trust::Verified(id) | Trust::Unverified(id) => id,
            _ if contacts.iter().any(|c| c.id == record.contact) => Id::random(),
            _ => record.contact,
        };
        let (body, text) = open(content)?;
        return Ok(Received {
            body,
            text,
            sender,
            identity: record.identity,
            session: Some(session::store(record.id, contact, record.identity, &state, now)?),
            key: None,
        });
    }

    if matches!(token, Token4::Initial(..)) {
        for key in keys.iter().filter(|k| !replayed.contains(&k.identity)) {
            // Les clés expirées partent d'abord : elles ne doivent plus rien ouvrir. Les
            // traces des messages que les autres ouvrent encore, elles, restent.
            let refreshed = keys::refresh(key, now);
            let Ok(mut device) = refreshed else {
                unreadable = true;
                continue;
            };
            let (state, content) = match device.accept4(&token, now.seconds(), &mut rng) {
                Ok(opened) => opened,
                Err(Erreur::CleInconnue) => continue,
                Err(error) => return Err(error.into()),
            };
            let peer = state.peer_identity().ok_or(ShareError::State)?;
            let (sender, session) = if peer == device.identity().dh {
                (sender(peer, Trust::Myself), None)
            } else {
                let sender = identify(peer, contacts)?;
                let contact = match sender.trust {
                    Trust::Verified(id) | Trust::Unverified(id) => id,
                    _ => Id::random(),
                };
                (sender, Some(session::store(Id::random(), contact, key.identity, &state, now)?))
            };
            let (body, text) = open(content)?;
            return Ok(Received {
                body,
                text,
                sender,
                identity: key.identity,
                session,
                key: Some(keys::store(key, &device)?),
            });
        }
    }
    Err(match (replayed.is_empty(), unreadable) {
        (false, _) => ShareError::Replay,
        (true, true) => ShareError::State,
        (true, false) => ShareError::NotForMe,
    })
}

fn open(content: Content) -> Result<(Body, SecretString)> {
    match content {
        Content::Text(text) => {
            let text = SecretString::new(text);
            Ok((Body::decode(text.clone())?, text))
        }
        Content::Distribution(_) => Err(ShareError::UnsupportedContent),
    }
}

/// L'expéditeur d'un message gardé, d'après les contacts **d'aujourd'hui**. Un contact révoqué depuis est
/// rendu non vérifié : c'est à son état de dire le reste.
pub fn recognize(identity_key: [u8; 32], contacts: &[Contact]) -> Sender {
    identify(identity_key, contacts).unwrap_or_else(|_| {
        let known = contact::find_by_identity(contacts, &identity_key);
        sender(identity_key, known.map_or(Trust::Unknown, |contact| Trust::Unverified(contact.id)))
    })
}

fn identify(peer: [u8; 32], contacts: &[Contact]) -> Result<Sender> {
    let trust = match contact::find_by_identity(contacts, &peer) {
        None => Trust::Unknown,
        Some(c) => match c.status {
            ContactStatus::Verified => Trust::Verified(c.id),
            ContactStatus::Unverified => Trust::Unverified(c.id),
            ContactStatus::Revoked => return Err(ShareError::ContactRevoked(c.id)),
        },
    };
    Ok(sender(peer, trust))
}

fn sender(identity_key: [u8; 32], trust: Trust) -> Sender {
    Sender { identity_key, exchange_fingerprint: fingerprint(&identity_key), trust }
}
