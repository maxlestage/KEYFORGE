use crate::{Result, ShareError};
use brocolis_proto::Session4;
use keyforge_domain::{Contact, Id, Millis, SecretString, ShareSession};
use std::collections::{HashMap, HashSet};

/// Combien de jours garder une session qui n'est plus la dernière du correspondant : il
/// peut encore s'en servir s'il n'a pas vu la suivante.
pub const SESSION_RETENTION_DAYS: u64 = 180;

/// Le nombre de sessions gardées par correspondant et par identité.
pub const SESSIONS_MAX: usize = 32;

/// Le ménage des sessions, à écrire en une transaction.
#[derive(Clone, Debug, Default)]
pub struct SessionPurge {
    /// Les sessions allégées de leurs clés de messages perdus (plus de 30 jours).
    pub updated: Vec<ShareSession>,
    /// Les sessions à effacer.
    pub removed: Vec<Id>,
}

/// Efface ce qui ne sert plus : les clés de messages perdus depuis plus de 30 jours, les
/// sessions remplacées et inutilisées depuis [`SESSION_RETENTION_DAYS`], celles au-delà de
/// [`SESSIONS_MAX`].
///
/// La dernière session d'un contact n'est jamais effacée, quel que soit son âge : lui seul
/// sait s'il va encore l'utiliser, et un message sans session est illisible. Une session
/// d'expéditeur inconnu, elle, expire. Une session illisible est laissée en place.
pub fn purge_sessions(sessions: &[ShareSession], contacts: &[Contact], now: Millis) -> SessionPurge {
    let known: HashSet<Id> = contacts.iter().map(|c| c.id).collect();
    // Une identité d'ici, la clé d'échange d'en face, et leurs sessions.
    type Loaded<'a> = Vec<(&'a ShareSession, Session4)>;
    let mut groups: HashMap<(Id, [u8; 32]), Loaded<'_>> = HashMap::new();
    for record in sessions {
        if let Some((state, peer)) = load(record).ok().and_then(|s| s.peer_identity().map(|p| (s, p))) {
            groups.entry((record.identity, peer)).or_default().push((record, state));
        }
    }
    let mut purge = SessionPurge::default();
    for mut group in groups.into_values() {
        group.sort_by_key(|(record, state)| core::cmp::Reverse(recency(record, state)));
        for (rank, (record, mut state)) in group.into_iter().enumerate() {
            let last_of_contact = rank == 0 && known.contains(&record.contact);
            let expired = now.since(record.last_used_at) > SESSION_RETENTION_DAYS * Millis::DAY;
            if rank >= SESSIONS_MAX || (expired && !last_of_contact) {
                purge.removed.push(record.id);
                continue;
            }
            let before = state.skipped_len();
            state.purge(now.seconds());
            if state.skipped_len() != before
                && let Ok(updated) =
                    store(record.id, record.contact, record.identity, &state, record.last_used_at)
            {
                purge.updated.push(updated);
            }
        }
    }
    purge
}

/// L'ordre de préférence : la dernière utilisée ; à égalité, celle où le correspondant a
/// déjà répondu ; puis l'identifiant, pour que le choix soit toujours le même.
pub(crate) fn recency(record: &ShareSession, state: &Session4) -> (Millis, bool, Id) {
    (record.last_used_at, state.is_confirmed(), record.id)
}

pub(crate) fn load(record: &ShareSession) -> Result<Session4> {
    Ok(Session4::from_json(record.state.expose())?)
}

/// La clé d'échange du correspondant d'une session (`None` : session illisible).
pub(crate) fn peer(record: &ShareSession) -> Option<[u8; 32]> {
    load(record).ok()?.peer_identity()
}

pub(crate) fn store(id: Id, contact: Id, identity: Id, state: &Session4, at: Millis) -> Result<ShareSession> {
    let json = SecretString::new(state.to_json().as_str().to_owned());
    if json.is_empty() {
        return Err(ShareError::State);
    }
    let record = ShareSession { id, contact, identity, state: json, last_used_at: at };
    record.validate()?;
    Ok(record)
}
