//! Les dates d'un certificat (RFC 5280, §4.1.2.5) : `UTCTime` de 1950 à 2049,
//! `GeneralizedTime` au-delà, toujours en UTC et à la seconde.

use crate::{IdentityError, Result};
use der::asn1::AnyRef;
use der::{Tag, Tagged};
use keyforge_domain::Millis;

/// Une date en secondes depuis 1970, négative avant.
pub(super) fn unix_seconds(value: AnyRef<'_>) -> Result<i64> {
    const MALFORMED: IdentityError = IdentityError::Malformed("date du certificat");
    let text = value.value();
    let (year, rest) = match value.tag() {
        Tag::UtcTime => {
            let (year, rest) = digits(text, 2).ok_or(MALFORMED)?;
            (if year < 50 { 2000 + year } else { 1900 + year }, rest)
        }
        Tag::GeneralizedTime => digits(text, 4).ok_or(MALFORMED)?,
        _ => return Err(MALFORMED),
    };
    let (month, rest) = digits(rest, 2).ok_or(MALFORMED)?;
    let (day, rest) = digits(rest, 2).ok_or(MALFORMED)?;
    let (hour, rest) = digits(rest, 2).ok_or(MALFORMED)?;
    let (minute, rest) = digits(rest, 2).ok_or(MALFORMED)?;
    let (second, rest) = digits(rest, 2).ok_or(MALFORMED)?;
    if rest != b"Z" || hour > 23 || minute > 59 || second > 59 || !valid_day(year, month, day) {
        return Err(MALFORMED);
    }
    Ok(days_since_1970(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// La même date pour le domaine, qui ne connaît rien avant 1970.
pub(super) fn clamped_millis(seconds: i64) -> Millis {
    Millis(u64::try_from(seconds).unwrap_or(0).saturating_mul(1000))
}

/// Les `count` premiers chiffres d'un texte, et le reste.
fn digits(text: &[u8], count: usize) -> Option<(i64, &[u8])> {
    let (head, rest) = text.split_at_checked(count)?;
    let value = head
        .iter()
        .try_fold(0i64, |value, byte| byte.is_ascii_digit().then(|| value * 10 + i64::from(byte - b'0')))?;
    Some((value, rest))
}

fn valid_day(year: i64, month: i64, day: i64) -> bool {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1..=last).contains(&day)
}

/// Jours depuis 1970 (algorithme civil de Howard Hinnant). `year` a quatre chiffres au
/// plus : aucun débordement possible.
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn utc(text: &str) -> Result<i64> {
        unix_seconds(AnyRef::new(Tag::UtcTime, text.as_bytes()).unwrap())
    }

    fn general(text: &str) -> Result<i64> {
        unix_seconds(AnyRef::new(Tag::GeneralizedTime, text.as_bytes()).unwrap())
    }

    /// Valeurs calculées par `date -u -d … +%s`.
    #[test]
    fn dates_connues() {
        assert_eq!(utc("700101000000Z"), Ok(0));
        assert_eq!(utc("691231235959Z"), Ok(-1));
        assert_eq!(utc("500101000000Z"), Ok(-631_152_000));
        assert_eq!(utc("491231235959Z"), Ok(2_524_607_999));
        assert_eq!(utc("000229120000Z"), Ok(951_825_600));
        assert_eq!(general("20500101000000Z"), Ok(2_524_608_000));
        assert_eq!(general("99991231235959Z"), Ok(253_402_300_799));
        assert_eq!(general("19000301000000Z"), Ok(-2_203_891_200));
        assert_eq!(general("00000101000000Z"), Ok(-62_167_219_200));
    }

    #[test]
    fn dates_refusees() {
        for bad in [
            "",
            "7001010000Z",
            "700101000000",
            "700101000000+0100",
            "700229000000Z",
            "701301000000Z",
            "700001000000Z",
            "700100000000Z",
            "700101240000Z",
            "700101006000Z",
            "700101000060Z",
            "70010100000aZ",
        ] {
            assert!(utc(bad).is_err(), "{bad}");
        }
        assert!(general("21000229000000Z").is_err()); // 2100 n'est pas bissextile
        assert!(general("20500101000000.5Z").is_err());
        assert!(unix_seconds(AnyRef::new(Tag::Utf8String, b"700101000000Z").unwrap()).is_err());
    }

    #[test]
    fn bornes_du_domaine() {
        assert_eq!(clamped_millis(-1), Millis(0));
        assert_eq!(clamped_millis(253_402_300_799), Millis(253_402_300_799_000));
    }

    proptest! {
        #[test]
        fn jours_consecutifs(year in 0i64..9999, month in 1i64..=12, day in 1i64..=31) {
            prop_assume!(valid_day(year, month, day));
            let next = if valid_day(year, month, day + 1) { (year, month, day + 1) }
                else if month < 12 { (year, month + 1, 1) } else { (year + 1, 1, 1) };
            prop_assert_eq!(
                days_since_1970(next.0, next.1, next.2),
                days_since_1970(year, month, day) + 1
            );
        }

        #[test]
        fn jamais_de_panique(text in proptest::collection::vec(any::<u8>(), 0..20)) {
            for tag in [Tag::UtcTime, Tag::GeneralizedTime] {
                let _ = unix_seconds(AnyRef::new(tag, &text).unwrap());
            }
        }
    }
}
