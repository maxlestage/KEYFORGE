//! Le lien `otpauth://type/Émetteur:compte?secret=…` (format « Key URI »).
//!
//! La lecture a les tolérances de KeyForge 1 : casse libre, paramètres inconnus ignorés,
//! dernière valeur gagnante, `+` littéral. L'écriture encode tout ce qui n'est pas neutre,
//! pour que l'étiquette n'ait qu'un seul deux-points en clair : le séparateur.

use crate::{Algorithm, AuthError, CodeFormat, Otp, OtpKind, Result, base32};
use keyforge_domain::SecretString;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::borrow::Cow;
use zeroize::Zeroizing;

/// Les caractères « non réservés » de la RFC 3986 restent en clair, tous les autres non.
const ENCODED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// Le reste de `text` après `scheme`, casse indifférente.
pub(crate) fn strip_scheme<'a>(text: &'a str, scheme: &str) -> Option<&'a str> {
    let head = text.get(..scheme.len())?;
    head.eq_ignore_ascii_case(scheme).then(|| text.get(scheme.len()..)).flatten()
}

pub(crate) fn has_scheme(text: &str, scheme: &str) -> bool {
    strip_scheme(text, scheme).is_some()
}

/// Un lien coupé en morceaux encore encodés : hôte, chemin, requête (sans le fragment).
pub(crate) fn split(rest: &str) -> (&str, &str, &str) {
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = path.split_once('/').unwrap_or((path, ""));
    (host, path, query)
}

/// La dernière valeur, encore encodée, du paramètre `name` (en minuscules).
pub(crate) fn parameter<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
        .filter(|(key, _)| percent_decode_str(key).decode_utf8_lossy().eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
        .next_back()
        .filter(|value| !value.is_empty())
}

fn decode<'a>(text: &'a str, field: &'static str) -> Result<Cow<'a, str>> {
    percent_decode_str(text).decode_utf8().map_err(|_| AuthError::InvalidParameter(field))
}

fn number<T: core::str::FromStr>(query: &str, name: &str, default: T, field: &'static str) -> Result<T> {
    match parameter(query, name) {
        Some(value) => decode(value, field)?.parse().map_err(|_| AuthError::InvalidParameter(field)),
        None => Ok(default),
    }
}

/// L'émetteur et le compte. `named` : l'émetteur donné par le paramètre `issuer`.
fn parse_label(path: &str, named: &str) -> Result<(String, String)> {
    let label = decode(path, "étiquette")?;
    // Un émetteur qui contient un deux-points ne se devine que grâce au paramètre `issuer`.
    if !named.is_empty()
        && let Some(account) = label.trim_start().strip_prefix(named).and_then(|r| r.strip_prefix(':'))
    {
        return Ok((named.to_owned(), account.trim().to_owned()));
    }
    // Un deux-points en clair sépare ; `%3A` aussi, mais seulement à défaut.
    let (issuer, account) = match path.split_once(':') {
        Some((issuer, account)) => (decode(issuer, "étiquette")?, decode(account, "étiquette")?),
        None => match label.split_once(':') {
            Some((issuer, account)) => (Cow::from(issuer), Cow::from(account)),
            None => (Cow::from(""), label),
        },
    };
    let issuer = if named.is_empty() { issuer.trim() } else { named };
    Ok((issuer.to_owned(), account.trim().to_owned()))
}

pub(crate) fn parse(text: &str) -> Result<Otp> {
    let (host, path, query) = split(strip_scheme(text, "otpauth://").ok_or(AuthError::Format)?);
    let is_totp = host.eq_ignore_ascii_case("totp");
    if !is_totp && !host.eq_ignore_ascii_case("hotp") {
        return Err(AuthError::Format);
    }

    let encoded = parameter(query, "secret").ok_or(AuthError::InvalidSecret)?;
    let secret = Zeroizing::new(decode(encoded, "secret")?.into_owned());
    let secret = base32::decode(&secret).ok_or(AuthError::InvalidSecret)?;

    let algorithm = match parameter(query, "algorithm") {
        Some(name) => {
            Algorithm::from_name(&decode(name, "algorithme")?).ok_or(AuthError::UnsupportedAlgorithm)?
        }
        None => Algorithm::default(),
    };
    let kind = if is_totp {
        OtpKind::Totp { period: number(query, "period", 30, "période")? }
    } else {
        // Le format rend `counter` obligatoire, mais des sites l'oublient : ils partent de 0.
        OtpKind::Hotp { counter: number(query, "counter", 0, "compteur")? }
    };
    // `encoder=steam` (KeePassXC) : la longueur est alors fixée, `digits` ne compte pas.
    let steam = parameter(query, "encoder").is_some_and(|name| name.eq_ignore_ascii_case("steam"));
    let format = if steam {
        CodeFormat::Steam
    } else {
        CodeFormat::Decimal { digits: number(query, "digits", 6, "nombre de chiffres")? }
    };

    let named = decode(parameter(query, "issuer").unwrap_or(""), "émetteur")?;
    let (issuer, account) = parse_label(path, named.trim())?;
    Otp::new(secret, algorithm, format, kind, &issuer, &account)
}

pub(crate) fn write(otp: &Otp) -> SecretString {
    // Tout tient dans la capacité de départ : aucune réallocation ne laisse derrière elle
    // une copie du secret.
    let names = 6 * otp.issuer.len() + 3 * otp.account.len();
    let mut out = String::with_capacity(160 + names + otp.secret.len().div_ceil(5) * 8);

    let (host, parameter, value) = match otp.kind {
        OtpKind::Totp { period } => ("totp", "period", u64::from(period)),
        OtpKind::Hotp { counter } => ("hotp", "counter", counter),
    };
    out.push_str("otpauth://");
    out.push_str(host);
    out.push('/');
    out.extend(utf8_percent_encode(&otp.issuer, ENCODED));
    // Le séparateur est écrit même sans compte (sinon l'émetteur se relirait comme un
    // compte), et même sans émetteur si le compte contient un deux-points.
    if !otp.issuer.is_empty() || otp.account.contains(':') {
        out.push(':');
    }
    out.extend(utf8_percent_encode(&otp.account, ENCODED));

    out.push_str("?secret=");
    base32::encode_append(otp.secret.expose(), &mut out);
    if !otp.issuer.is_empty() {
        out.push_str("&issuer=");
        out.extend(utf8_percent_encode(&otp.issuer, ENCODED));
    }
    out.push_str("&algorithm=");
    out.push_str(otp.algorithm.name());
    out.push_str("&digits=");
    out.push_str(&otp.format.length().to_string());
    out.push('&');
    out.push_str(parameter);
    out.push('=');
    out.push_str(&value.to_string());
    if otp.format == CodeFormat::Steam {
        out.push_str("&encoder=steam");
    }
    SecretString::new(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{Limits, SecretBytes};
    use proptest::prelude::*;

    fn otp(issuer: &str, account: &str) -> Otp {
        let (format, kind) = (CodeFormat::Decimal { digits: 6 }, OtpKind::Totp { period: 30 });
        Otp::new(SecretBytes::new(vec![7; 20]), Algorithm::Sha1, format, kind, issuer, account).unwrap()
    }

    #[test]
    fn lien_complet() {
        let link = "otpauth://totp/ACME%20Co:john.doe@email.com?secret=HXDMVJECJJWSRB3HWIZR4IFUGFTMXBOZ&issuer=ACME%20Co&algorithm=SHA256&digits=8&period=60";
        let otp = Otp::parse(link).unwrap();
        assert_eq!((otp.issuer(), otp.account()), ("ACME Co", "john.doe@email.com"));
        assert_eq!(otp.algorithm(), Algorithm::Sha256);
        assert_eq!(otp.format(), CodeFormat::Decimal { digits: 8 });
        assert_eq!(otp.kind(), OtpKind::Totp { period: 60 });
        assert_eq!(otp.secret().len(), 20);
        assert_eq!(
            otp.uri().expose(),
            "otpauth://totp/ACME%20Co:john.doe%40email.com?secret=HXDMVJECJJWSRB3HWIZR4IFUGFTMXBOZ&issuer=ACME%20Co&algorithm=SHA256&digits=8&period=60"
        );
        assert_eq!(Otp::parse(otp.uri().expose()).unwrap(), otp);
    }

    #[test]
    fn valeurs_par_defaut_et_casse() {
        let otp = Otp::parse("OTPAUTH://TOTP/moi@exemple.fr?SECRET=jbsw%20y3dp-ehpk3pxp&digits=&image=x#f")
            .unwrap();
        assert_eq!(otp.algorithm(), Algorithm::Sha1);
        assert_eq!(otp.format(), CodeFormat::Decimal { digits: 6 });
        assert_eq!(otp.kind(), OtpKind::Totp { period: 30 });
        assert_eq!((otp.issuer(), otp.account()), ("", "moi@exemple.fr"));
        assert_eq!(
            Otp::parse("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=sha-512").unwrap().algorithm(),
            Algorithm::Sha512
        );
    }

    #[test]
    fn compteur() {
        let link = "otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=18446744073709551615";
        let otp = Otp::parse(link).unwrap();
        assert_eq!(otp.kind(), OtpKind::Hotp { counter: u64::MAX });
        assert_eq!(Otp::parse(otp.uri().expose()).unwrap(), otp);
        let first = Otp::parse("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(first.kind(), OtpKind::Hotp { counter: 0 });
        assert!(Otp::parse("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=18446744073709551616").is_err());
        assert!(Otp::parse("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=-1").is_err());
    }

    #[test]
    fn etiquettes() {
        for (label, issuer, account) in [
            ("ACME:moi", "ACME", "moi"),
            ("ACME%3Amoi", "ACME", "moi"),
            ("ACME%3A%20moi", "ACME", "moi"),
            ("ACME:%20a:b", "ACME", "a:b"),
            ("ACME Co:moi", "ACME Co", "moi"),
            ("Caf%C3%A9:moi+x@y.fr", "Café", "moi+x@y.fr"),
            ("100%:moi", "100%", "moi"),
            ("", "", ""),
            (":moi", "", "moi"),
        ] {
            let otp = Otp::parse(&format!("otpauth://totp/{label}?secret=JBSWY3DP")).unwrap();
            assert_eq!((otp.issuer(), otp.account()), (issuer, account), "{label}");
        }
        for (label, named, issuer, account) in [
            ("Vieux:moi", "Neuf", "Neuf", "moi"),
            ("moi", "ACME", "ACME", "moi"),
            // Écrit par KeyForge 1 : deux-points de l'émetteur en clair.
            ("a:b:moi", "a%3Ab", "a:b", "moi"),
            ("a:b:moi", "a:b", "a:b", "moi"),
        ] {
            let link = format!("otpauth://totp/{label}?secret=JBSWY3DP&issuer={named}");
            let otp = Otp::parse(&link).unwrap();
            assert_eq!((otp.issuer(), otp.account()), (issuer, account), "{link}");
        }
    }

    #[test]
    fn aller_retour_des_noms_difficiles() {
        for (issuer, account) in [
            ("", ""),
            ("ACME", ""),
            ("", "moi"),
            ("", "a:b"),
            ("", ":x"),
            ("a:b", "c:d"),
            ("a", "a:b"),
            ("a:", ":b"),
            ("Société + Fils", "élise+test@exemple.fr"),
            ("100% sûr", "a/b?c#d&e=f"),
            ("🥦", "%41"),
            ("ACME", "ACME:x"),
        ] {
            let otp = otp(issuer, account);
            let uri = otp.uri();
            assert!(uri.expose().is_ascii());
            assert_eq!(Otp::parse(uri.expose()).unwrap(), otp, "{issuer} / {account}");
        }
    }

    #[test]
    fn liens_refuses() {
        for bad in [
            "otpauth:",
            "otpauth://",
            "otpauth:totp/x?secret=JBSWY3DP",
            "otpauth://yotp/x?secret=JBSWY3DPEHPK3PXP",
            "otpauth://totp/x",
            "otpauth://totp/x?secret=",
            "otpauth://totp/x?secret=1",
            "otpauth://totp/%FF?secret=JBSWY3DP",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=12",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=5",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=0",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=301",
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5",
        ] {
            assert!(Otp::parse(bad).is_err(), "{bad}");
        }
        let long = format!("otpauth://totp/{}?secret=JBSWY3DP", "x".repeat(Limits::NAME + 1));
        assert_eq!(Otp::parse(&long), Err(AuthError::TooLarge));
    }

    #[test]
    fn capacite_suffisante() {
        let (issuer, account) = ("é".repeat(512), ":".repeat(1024));
        let kind = OtpKind::Hotp { counter: u64::MAX };
        let secret = SecretBytes::new(vec![1; 4096]);
        let otp =
            Otp::new(secret, Algorithm::Sha512, CodeFormat::Decimal { digits: 8 }, kind, &issuer, &account)
                .unwrap();
        let limit = 160 + 6 * 1024 + 3 * 1024 + 820 * 8;
        assert!(otp.uri().len() <= limit);
        assert_eq!(Otp::parse(otp.uri().expose()).unwrap(), otp);
    }

    proptest! {
        #[test]
        fn aller_retour(
            issuer in "\\PC{0,40}",
            account in "\\PC{0,40}",
            secret in proptest::collection::vec(any::<u8>(), 1..70),
            digits in 6u8..=8,
            counter in any::<u64>(),
            period in 5u32..=300,
            hotp in any::<bool>(),
        ) {
            let kind = if hotp { OtpKind::Hotp { counter } } else { OtpKind::Totp { period } };
            let format = CodeFormat::Decimal { digits };
            let otp =
                Otp::new(SecretBytes::new(secret), Algorithm::Sha512, format, kind, &issuer, &account).unwrap();
            prop_assert_eq!(Otp::parse(otp.uri().expose()).unwrap(), otp);
        }

        #[test]
        fn lien_hostile_sans_panique(rest in "\\PC{0,200}") {
            let _ = Otp::parse(&format!("otpauth://totp/{rest}"));
            let _ = Otp::parse(&format!("otpauth://hotp/x?secret=JBSWY3DP&{rest}"));
        }
    }
}
