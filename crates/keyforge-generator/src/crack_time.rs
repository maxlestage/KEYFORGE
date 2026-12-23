/// Les essais par seconde d'un attaquant hors ligne bien équipé (une ferme de cartes
/// graphiques contre une empreinte rapide).
pub const GUESSES_PER_SECOND: f64 = 1e11;

const MINUTE: f64 = 60.0;
const HOUR: f64 = 60.0 * MINUTE;
const DAY: f64 = 24.0 * HOUR;
const MONTH: f64 = 30.0 * DAY;
const YEAR: f64 = 365.0 * DAY;
const CENTURY: f64 = 100.0 * YEAR;

/// Le temps moyen, en secondes, pour trouver un secret de `bits` bits : la moitié de
/// l'espace. Infini à partir de 1000 bits.
pub fn crack_seconds(bits: f64) -> f64 {
    if bits.is_nan() || bits <= 0.0 {
        0.0
    } else if bits >= 1000.0 {
        f64::INFINITY
    } else {
        bits.exp2() / 2.0 / GUESSES_PER_SECOND
    }
}

/// Le temps de craquage d'un secret de `bits` bits, en français courant.
pub fn describe_bits(bits: f64) -> String {
    describe_seconds(crack_seconds(bits))
}

/// Une durée en français courant (« 3 heures », « 12 siècles »).
pub fn describe_seconds(seconds: f64) -> String {
    if !seconds.is_finite() || seconds / CENTURY >= 1e6 {
        return "plus d'un million de siècles".to_owned();
    }
    if seconds < 1.0 {
        "instantané".to_owned()
    } else if seconds < MINUTE {
        plural(seconds, "seconde", "secondes")
    } else if seconds < HOUR {
        plural(seconds / MINUTE, "minute", "minutes")
    } else if seconds < DAY {
        plural(seconds / HOUR, "heure", "heures")
    } else if seconds < MONTH {
        plural(seconds / DAY, "jour", "jours")
    } else if seconds < YEAR {
        plural(seconds / MONTH, "mois", "mois")
    } else if seconds < CENTURY {
        plural(seconds / YEAR, "an", "ans")
    } else {
        plural(seconds / CENTURY, "siècle", "siècles")
    }
}

fn plural(value: f64, one: &str, many: &str) -> String {
    // Toujours entre 1 et un million ici : la conversion ne perd rien.
    let n = (value.floor() as u64).max(1);
    format!("{} {}", grouped(n), if n == 1 { one } else { many })
}

/// `1234567` devient `1 234 567`, à la française, quelle que soit la langue de l'appareil.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions() {
        for (seconds, text) in [
            (0.2, "instantané"),
            (1.0, "1 seconde"),
            (42.0, "42 secondes"),
            (3.0 * 3600.0 + 5.0, "3 heures"),
            (2.0 * 86400.0, "2 jours"),
            (65.0 * 86400.0, "2 mois"),
            (365.0 * 86400.0, "1 an"),
            (12.0 * 100.0 * 365.0 * 86400.0, "12 siècles"),
            (1234.0 * 100.0 * 365.0 * 86400.0, "1 234 siècles"),
            (f64::INFINITY, "plus d'un million de siècles"),
        ] {
            assert_eq!(describe_seconds(seconds), text);
        }
    }

    #[test]
    fn milliers() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(1234), "1 234");
        assert_eq!(grouped(1_234_567), "1 234 567");
        assert_eq!(grouped(u64::MAX), "18 446 744 073 709 551 615");
    }

    #[test]
    fn secondes() {
        assert!(crack_seconds(40.0) < crack_seconds(41.0));
        assert_eq!(crack_seconds(0.0), 0.0);
        assert_eq!(crack_seconds(-5.0), 0.0);
        assert_eq!(crack_seconds(f64::NAN), 0.0);
        assert_eq!(crack_seconds(1000.0), f64::INFINITY);
        assert_eq!(describe_bits(128.0), "plus d'un million de siècles");
    }
}
