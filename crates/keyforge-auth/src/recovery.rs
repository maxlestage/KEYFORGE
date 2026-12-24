//! Les codes de secours : chacun ne sert qu'une fois. Un code utilisé reste visible, daté,
//! pour que l'utilisateur sache ce qu'il a déjà donné.

use crate::{AuthError, Result};
use keyforge_domain::{Limits, Millis, RecoveryCode, RecoveryCodes, SecretString};
use subtle::{Choice, ConstantTimeEq};
use zeroize::Zeroizing;

/// Le nombre de codes encore valables.
pub fn remaining(codes: &RecoveryCodes) -> usize {
    codes.codes.iter().filter(|c| c.used_at.is_none()).count()
}

/// Le rang du premier code encore valable.
pub fn next_unused(codes: &RecoveryCodes) -> Option<usize> {
    codes.codes.iter().position(|c| c.used_at.is_none())
}

/// Marque le code de rang `index` comme utilisé. Un code déjà utilisé garde sa date.
pub fn consume(codes: &mut RecoveryCodes, index: usize, now: Millis) -> Result<()> {
    let code = codes.codes.get_mut(index).ok_or(AuthError::UnknownRecoveryCode)?;
    if code.used_at.is_some() {
        return Err(AuthError::UsedRecoveryCode);
    }
    code.used_at = Some(now);
    Ok(())
}

/// Rend de nouveau valable le code de rang `index`, coché par erreur. Faux s'il l'était déjà.
pub fn release(codes: &mut RecoveryCodes, index: usize) -> Result<bool> {
    let code = codes.codes.get_mut(index).ok_or(AuthError::UnknownRecoveryCode)?;
    Ok(code.used_at.take().is_some())
}

/// Marque comme utilisé le code recopié par l'utilisateur (casse, espaces et tirets
/// indifférents) et rend son rang. Si le code figure deux fois, le premier valable sert.
pub fn consume_matching(codes: &mut RecoveryCodes, typed: &str, now: Millis) -> Result<usize> {
    let typed = normalize(typed);
    let (mut used, mut available) = (false, None);
    for (index, code) in codes.codes.iter().enumerate() {
        // Tous les codes sont comparés : la durée ne dit pas lequel ressemble au texte.
        let equal: Choice = normalize(code.code.expose()).as_bytes().ct_eq(typed.as_bytes());
        if bool::from(equal) && !typed.is_empty() {
            match code.used_at {
                Some(_) => used = true,
                None => available = available.or(Some(index)),
            }
        }
    }
    match available {
        Some(index) => consume(codes, index, now).map(|()| index),
        None if used => Err(AuthError::UsedRecoveryCode),
        None => Err(AuthError::UnknownRecoveryCode),
    }
}

/// Lit une liste collée depuis un site : un code par ligne, puce éventuelle en tête. Les
/// lignes vides et les doublons sont écartés.
pub fn parse_list(text: &str) -> Result<Vec<RecoveryCode>> {
    let mut codes: Vec<RecoveryCode> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let line =
            ["- ", "* ", "• "].iter().find_map(|bullet| line.strip_prefix(bullet)).unwrap_or(line).trim();
        if line.is_empty() {
            continue;
        }
        if line.len() > Limits::NAME {
            return Err(AuthError::TooLarge);
        }
        let code = SecretString::from(line);
        if codes.iter().any(|known| known.code == code) {
            continue;
        }
        // La borne tient aussi le nombre de comparaisons ci-dessus.
        if codes.len() >= Limits::LIST {
            return Err(AuthError::TooLarge);
        }
        codes.push(RecoveryCode { code, used_at: None });
    }
    Ok(codes)
}

fn normalize(text: &str) -> Zeroizing<String> {
    // La minuscule d'un caractère peut être plus longue que lui, d'où la marge.
    let mut out = Zeroizing::new(String::with_capacity(text.len() * 2));
    out.extend(text.chars().filter(|c| !c.is_whitespace() && *c != '-').flat_map(char::to_lowercase));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(list: &str) -> RecoveryCodes {
        RecoveryCodes { service: "GitHub".into(), codes: parse_list(list).unwrap() }
    }

    #[test]
    fn liste_collee() {
        let codes = codes("  abcd-1234\r\n\n- EFGH-5678\n• 1111 2222\nabcd-1234\n-tiret");
        let texts: Vec<_> = codes.codes.iter().map(|c| c.code.expose()).collect();
        assert_eq!(texts, ["abcd-1234", "EFGH-5678", "1111 2222", "-tiret"]);
        assert!(parse_list(&"x".repeat(Limits::NAME + 1)).is_err());
        let many: String = (0..=Limits::LIST).map(|i| format!("{i}\n")).collect();
        assert_eq!(parse_list(&many), Err(AuthError::TooLarge));
        assert!(parse_list("").unwrap().is_empty());
    }

    #[test]
    fn consommer_et_compter() {
        let mut codes = codes("aaaa\nbbbb\ncccc");
        assert_eq!((remaining(&codes), next_unused(&codes)), (3, Some(0)));
        consume(&mut codes, 0, Millis(5)).unwrap();
        assert_eq!((remaining(&codes), next_unused(&codes)), (2, Some(1)));
        assert_eq!(consume(&mut codes, 0, Millis(9)), Err(AuthError::UsedRecoveryCode));
        assert_eq!(codes.codes[0].used_at, Some(Millis(5)));
        assert_eq!(consume(&mut codes, 3, Millis(9)), Err(AuthError::UnknownRecoveryCode));
        consume(&mut codes, 1, Millis(6)).unwrap();
        consume(&mut codes, 2, Millis(7)).unwrap();
        assert_eq!((remaining(&codes), next_unused(&codes)), (0, None));
    }

    #[test]
    fn rendre_un_code_coche_par_erreur() {
        let mut codes = codes("aaaa\nbbbb");
        consume(&mut codes, 1, Millis(5)).unwrap();
        assert_eq!(release(&mut codes, 1), Ok(true));
        assert_eq!((remaining(&codes), release(&mut codes, 1)), (2, Ok(false)));
        assert_eq!(release(&mut codes, 2), Err(AuthError::UnknownRecoveryCode));
        consume(&mut codes, 1, Millis(9)).unwrap();
        assert_eq!(codes.codes[1].used_at, Some(Millis(9)));
    }

    #[test]
    fn consommer_le_code_recopie() {
        let mut codes = codes("ABCD-1234\nefgh 5678");
        assert_eq!(consume_matching(&mut codes, "abcd1234", Millis(1)), Ok(0));
        assert_eq!(consume_matching(&mut codes, "ABCD 1234", Millis(2)), Err(AuthError::UsedRecoveryCode));
        assert_eq!(consume_matching(&mut codes, "EFGH-5678", Millis(3)), Ok(1));
        assert_eq!(consume_matching(&mut codes, "autre", Millis(4)), Err(AuthError::UnknownRecoveryCode));
        assert_eq!(consume_matching(&mut codes, " - ", Millis(4)), Err(AuthError::UnknownRecoveryCode));
    }
}
