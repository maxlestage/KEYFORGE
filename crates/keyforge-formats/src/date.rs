//! Les dates des formats lus : secondes depuis 2001 (Foundation) et ISO 8601.

use core::fmt::Write;
use keyforge_domain::Millis;

/// Le 1er janvier 2001 à minuit UTC, en secondes Unix : l'origine des dates de Foundation.
const REFERENCE: f64 = 978_307_200.0;
/// Le 31 décembre 9999 à 23:59:59,999 UTC : au-delà, une date n'a plus d'écriture ISO.
const MAX: i64 = 253_402_300_799_999;
const DAY: i64 = 86_400_000;

/// Un instant lu, et s'il a fallu le ramener dans les bornes (1970 à 9999).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounded {
    pub(crate) at: Millis,
    pub(crate) adjusted: bool,
}

fn bounded(millis: i64) -> Bounded {
    let kept = millis.clamp(0, MAX);
    // `kept` est positif : la conversion ne perd rien.
    Bounded { at: Millis(kept.unsigned_abs()), adjusted: kept != millis }
}

/// Une date de Foundation : des secondes depuis 2001, à la milliseconde près.
pub(crate) fn from_reference(seconds: f64) -> Bounded {
    // `as` sature : une date absurde devient une borne, jamais une valeur quelconque.
    bounded(((seconds + REFERENCE) * 1000.0).round() as i64)
}

/// Une date Unix en millisecondes, telle que Firefox les écrit.
pub(crate) fn from_unix_millis(text: &str) -> Option<Bounded> {
    text.trim().parse().ok().map(bounded)
}

/// Une date `2026-07-20T10:00:00Z`, avec ou sans fraction, avec ou sans décalage horaire.
pub(crate) fn parse_iso8601(text: &str) -> Option<Bounded> {
    let bytes = text.trim().as_bytes();
    let number = |from: usize, to: usize| -> Option<i64> {
        bytes
            .get(from..to)?
            .iter()
            .try_fold(0i64, |n, b| b.is_ascii_digit().then(|| n * 10 + i64::from(b - b'0')))
    };
    let separator = |at: usize, allowed: &[u8]| bytes.get(at).is_some_and(|b| allowed.contains(b));
    if !(separator(4, b"-") && separator(7, b"-") && separator(10, b"Tt ")) {
        return None;
    }
    if !(separator(13, b":") && separator(16, b":")) {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let valid = (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second <= 60;
    if !valid {
        return None;
    }

    let mut rest = bytes.get(19..)?;
    let mut fraction = 0i64;
    if let Some(digits) = rest.strip_prefix(b".") {
        let count = digits.iter().take_while(|b| b.is_ascii_digit()).count();
        if count == 0 {
            return None;
        }
        // Les millisecondes ; le reste est tronqué.
        for position in 0..3 {
            let digit = digits.get(position).filter(|_| position < count).map_or(0, |b| i64::from(b - b'0'));
            fraction = fraction * 10 + digit;
        }
        rest = digits.get(count..)?;
    }
    let offset = match rest {
        b"Z" | b"z" => 0,
        [sign @ (b'+' | b'-'), h1, h2, tail @ ..] => {
            let two = |a: u8, b: u8| -> Option<i64> {
                (a.is_ascii_digit() && b.is_ascii_digit())
                    .then(|| i64::from(a - b'0') * 10 + i64::from(b - b'0'))
            };
            let hours = two(*h1, *h2)?;
            let minutes = match tail {
                [] => 0,
                [b':', m1, m2] | [m1, m2] => two(*m1, *m2)?,
                _ => return None,
            };
            if hours > 23 || minutes > 59 {
                return None;
            }
            let total = hours * 60 + minutes;
            if *sign == b'-' { -total } else { total }
        }
        _ => return None,
    };
    let seconds =
        days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset * 60;
    Some(bounded(seconds * 1000 + fraction))
}

/// L'écriture ISO 8601 à la seconde, celle de `JSONEncoder` en Swift (`.iso8601`).
pub(crate) fn format_iso8601(at: Millis) -> String {
    let millis = i64::try_from(at.0).unwrap_or(MAX).min(MAX);
    let (days, rest) = (millis / DAY, millis % DAY / 1000);
    let (year, month, day) = civil_from_days(days);
    let mut out = String::with_capacity(20);
    // Écrire dans un `String` n'échoue pas.
    let _ = write!(
        out,
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    );
    out
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Les jours depuis 1970 (algorithme civil de Howard Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// L'inverse de [`days_from_civil`].
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn iso(text: &str) -> Option<u64> {
        parse_iso8601(text).map(|b| b.at.0)
    }

    #[test]
    fn dates_iso() {
        assert_eq!(iso("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso("2027-01-01T00:00:00Z"), Some(1_798_761_600_000));
        assert_eq!(iso("2027-01-01T00:00:00.5Z"), Some(1_798_761_600_500));
        assert_eq!(iso("2027-01-01T00:00:00.1239999Z"), Some(1_798_761_600_123));
        assert_eq!(iso("2027-01-01T02:00:00+02:00"), Some(1_798_761_600_000));
        assert_eq!(iso("2026-12-31T19:30:00-0430"), Some(1_798_761_600_000));
        assert_eq!(iso("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        for faux in [
            "",
            "2027",
            "2027-13-01T00:00:00Z",
            "2023-02-29T00:00:00Z",
            "2027-01-01T24:00:00Z",
            "2027-01-01T00:00:00",
            "2027-01-01T00:00:00.Z",
            "2027-01-01T00:00:00+2",
            "+027-01-01T00:00:00Z",
            "2027-01-01T00:00:00Zé",
            "２027-01-01T00:00:00Z",
        ] {
            assert_eq!(iso(faux), None, "{faux}");
        }
    }

    #[test]
    fn dates_absurdes_bornees() {
        assert_eq!(parse_iso8601("0001-01-01T00:00:00Z"), Some(Bounded { at: Millis(0), adjusted: true }));
        for (seconds, at) in [(f64::MAX, MAX as u64), (f64::MIN, 0), (-1e12, 0), (f64::INFINITY, MAX as u64)]
        {
            assert_eq!(from_reference(seconds), Bounded { at: Millis(at), adjusted: true });
        }
        assert_eq!(from_reference(0.0), Bounded { at: Millis(978_307_200_000), adjusted: false });
        assert_eq!(from_reference(-978_307_200.0), Bounded { at: Millis(0), adjusted: false });
        assert_eq!(from_reference(800_000_000.123).at, Millis(1_778_307_200_123));
        assert_eq!(format_iso8601(Millis(u64::MAX)), "9999-12-31T23:59:59Z");
        assert_eq!(from_unix_millis("-5").unwrap(), Bounded { at: Millis(0), adjusted: true });
        assert!(from_unix_millis("hier").is_none());
    }

    proptest! {
        #[test]
        fn aller_retour(seconds in 0..=(MAX as u64 / 1000)) {
            let at = Millis(seconds * 1000);
            prop_assert_eq!(parse_iso8601(&format_iso8601(at)), Some(Bounded { at, adjusted: false }));
        }

        #[test]
        fn sans_panique(text in "\\PC{0,40}", number in any::<f64>()) {
            let _ = parse_iso8601(&text);
            let _ = from_reference(number);
        }
    }
}
