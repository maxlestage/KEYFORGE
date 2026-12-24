//! Codes de validation et codes de secours d'une entrée.
//!
//! Un code qui ne sert qu'une fois est marqué comme tel dans la base **avant** d'être rendu :
//! perdu, il s'en demande un autre ; resservi, le site refuserait l'accès. Cet usage s'écrit sans
//! créer de version, qui chasserait d'anciens mots de passe de l'historique.

use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_auth::{Otp, OtpKind};
use keyforge_domain::{EventKind, Id, Item, Millis, Payload, RecoveryCode, SecretString};

/// Le code de validation d'une entrée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationCode {
    /// Il dépend de l'heure (TOTP, Steam).
    Timed {
        /// Le code.
        code: SecretString,
        /// Les secondes avant le suivant.
        seconds_remaining: u32,
        /// La durée d'un code, en secondes.
        period: u32,
    },
    /// Il dépend d'un compteur (HOTP) : le demander avec [`Session::next_code`].
    OnDemand,
}

impl Session {
    /// Le code de validation d'une entrée à `now`. Ne change rien, même pour un code à compteur.
    pub fn code(&self, id: Id, now: Millis) -> Result<ValidationCode> {
        let otp = otp_of(self.engine()?.item(id).ok_or_else(CoreError::not_found)?)?;
        match otp.kind() {
            OtpKind::Totp { period } => Ok(ValidationCode::Timed {
                code: otp.code_at(now)?,
                seconds_remaining: otp.seconds_remaining(now).unwrap_or(period),
                period,
            }),
            OtpKind::Hotp { .. } => Ok(ValidationCode::OnDemand),
        }
    }

    /// Le code à compteur suivant. Le compteur est avancé et enregistré avant que le code ne
    /// soit rendu.
    pub fn next_code(&mut self, id: Id, now: Millis) -> Result<SecretString> {
        self.change(now, |change| {
            let mut item = change.tx.item(id).ok_or_else(CoreError::not_found)?.clone();
            let (code, next) = otp_of(&item)?.next_hotp()?;
            set_otp(&mut item, &next);
            item.updated_at = now;
            change.tx.put(&item)?;
            change.log(EventKind::SecretAccessed, Some(id), None)?;
            Ok(code)
        })
    }

    /// Consomme un code de secours et le rend : celui de rang `index`, ou le premier encore
    /// valable. Il est marqué comme utilisé avant d'être rendu.
    pub fn use_recovery_code(&mut self, id: Id, index: Option<usize>, now: Millis) -> Result<SecretString> {
        self.change(now, |change| {
            let mut item = change.tx.item(id).ok_or_else(CoreError::not_found)?.clone();
            let Payload::Recovery(codes) = &mut item.payload else {
                return Err(no_recovery_codes());
            };
            let index = index.or_else(|| keyforge_auth::next_unused(codes)).ok_or_else(|| {
                CoreError::new(ErrorCode::NotUsable, "tous les codes de secours ont déjà servi")
            })?;
            keyforge_auth::consume(codes, index, now)?;
            let code =
                codes.codes.get(index).map(|used| used.code.clone()).ok_or_else(CoreError::not_found)?;
            item.updated_at = now;
            change.tx.put(&item)?;
            change.log(EventKind::SecretAccessed, Some(id), None)?;
            Ok(code)
        })
    }

    /// Rend de nouveau valable le code de secours de rang `index`, coché par erreur. Comme l'avoir
    /// coché, cela ne crée pas de version ; s'il était valable, rien n'est écrit.
    pub fn release_recovery_code(&mut self, id: Id, index: usize, now: Millis) -> Result<()> {
        self.change(now, |change| {
            let mut item = change.tx.item(id).ok_or_else(CoreError::not_found)?.clone();
            let Payload::Recovery(codes) = &mut item.payload else {
                return Err(no_recovery_codes());
            };
            if keyforge_auth::release(codes, index)? {
                item.updated_at = now;
                change.tx.put(&item)?;
                change.log(EventKind::ItemUpdated, Some(id), None)?;
            }
            Ok(())
        })
    }
}

fn no_recovery_codes() -> CoreError {
    CoreError::new(ErrorCode::Refused, "cette entrée n'a pas de codes de secours")
}

fn otp_of(item: &Item) -> Result<Otp> {
    let text = match &item.payload {
        Payload::Login(login) => login.otp.as_ref(),
        Payload::Otp(otp) => Some(&otp.uri),
        _ => None,
    };
    let text = text
        .filter(|text| !text.is_empty())
        .ok_or_else(|| CoreError::new(ErrorCode::Refused, "cette entrée n'a pas de code de validation"))?;
    Ok(Otp::parse(text.expose())?)
}

fn set_otp(item: &mut Item, otp: &Otp) {
    match &mut item.payload {
        Payload::Login(login) => login.otp = Some(otp.uri()),
        Payload::Otp(slot) => slot.uri = otp.uri(),
        _ => {}
    }
}

/// Reporte sur `item`, ramenée à une version passée, ce que `current` a déjà consommé : le
/// compteur n'est pas remis en arrière, un code de secours utilisé ne redevient pas valable.
/// Rend vrai si quelque chose a été reporté.
pub(crate) fn keep_consumed(current: &Item, item: &mut Item) -> bool {
    if let (Payload::Recovery(current), Payload::Recovery(restored)) = (&current.payload, &mut item.payload) {
        let used = |code: &RecoveryCode| {
            current.codes.iter().find(|known| known.code == code.code).and_then(|known| known.used_at)
        };
        let mut kept = false;
        for code in restored.codes.iter_mut().filter(|code| code.used_at.is_none()) {
            code.used_at = used(code);
            kept |= code.used_at.is_some();
        }
        return kept;
    }
    let (Some(current), Some(restored)) = (Otp::of_item(current), Otp::of_item(item)) else {
        return false;
    };
    let ahead = is_ahead(&current, &restored);
    if ahead {
        set_otp(item, &current);
    }
    ahead
}

/// Vrai si `current` est le même générateur à compteur que `known`, plus avancé.
pub(crate) fn is_ahead(current: &Otp, known: &Otp) -> bool {
    match (current.kind(), known.kind()) {
        (OtpKind::Hotp { counter: last }, OtpKind::Hotp { counter }) => {
            last > counter && current.secret() == known.secret()
        }
        _ => false,
    }
}
