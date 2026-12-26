//! Les valeurs des clés d'API et des variables d'environnement.
//!
//! Un fichier `.env` importé range tout de la même façon : un port, un mode, une adresse, un mot de
//! passe. Seul ce qui s'annonce comme secret par son nom, et n'a pas l'air d'un réglage, est examiné :
//! une alerte fausse apprend à ne plus les lire. Rien ici ne sort de la fonction qui compare : ni valeur,
//! ni nom.

use crate::passwords::weakness;
use crate::{Finding, FindingKind, Severity, Subject};
use keyforge_domain::{ApiSecret, Id, Item, Payload};

/// Les mots qui annoncent un secret.
const ANNOUNCING: [&str; 17] = [
    "PASSWORD",
    "PASSWD",
    "PASSPHRASE",
    "PASS",
    "PWD",
    "SECRET",
    "SECRETS",
    "TOKEN",
    "KEY",
    "APIKEY",
    "CREDENTIAL",
    "CREDENTIALS",
    "MDP",
    "PASSE",
    "CLE",
    "CLÉ",
    "JETON",
];

/// Ceux qui, au bout d'un autre, l'annoncent encore : `DBPASSWORD`. Ni `KEY` ni `PASS` : `MONKEY`, `BYPASS`.
const ENDINGS: [&str; 5] = ["PASSWORD", "PASSWD", "SECRET", "TOKEN", "APIKEY"];

/// Ceux d'un mot de passe : « 123456 » en est un, le pire, là où il ne dirait rien d'un jeton.
const PASSWORDS: [&str; 7] = ["PASSWORD", "PASSWD", "PASSPHRASE", "PASS", "PWD", "MDP", "PASSE"];

/// Ceux qui, où qu'ils soient, disent que la valeur est faite pour être montrée.
const PUBLIC: [&str; 4] = ["PUBLIC", "PUBLISHABLE", "PUB", "PUBLIQUE"];

/// Ceux qui, après le mot du secret, disent que la valeur n'est pas lui, mais son nom, sa place, sa durée ou
/// sa forme : `ACCESS_KEY_ID`, `TOKEN_URL`, `PASSWORD_MIN_LENGTH`. Avant lui, ils n'ôtent rien :
/// `EMAIL_HOST_PASSWORD`.
const DESCRIBING: [&str; 40] = [
    "ID",
    "IDS",
    "NAME",
    "NOM",
    "USER",
    "USERNAME",
    "EMAIL",
    "ISSUER",
    "AUDIENCE",
    "URL",
    "URI",
    "ENDPOINT",
    "HOST",
    "PORT",
    "PATH",
    "FILE",
    "DIR",
    "VAULT",
    "TTL",
    "EXPIRY",
    "EXPIRES",
    "EXPIRATION",
    "LIFETIME",
    "AGE",
    "DURATION",
    "LENGTH",
    "SIZE",
    "COUNT",
    "LIMIT",
    "MIN",
    "MAX",
    "ROUNDS",
    "TYPE",
    "ALGORITHM",
    "ALG",
    "FORMAT",
    "VERSION",
    "HEADER",
    "PREFIX",
    "ENABLED",
];

/// Les mots qui ne sont pas des valeurs secrètes, mais un réglage ou son absence.
const SETTINGS: [&str; 12] =
    ["true", "false", "yes", "no", "on", "off", "oui", "non", "null", "nil", "none", "undefined"];

/// La valeur d'une clé d'API, si elle s'annonce comme un secret et en a l'air.
fn secret(item: &Item) -> Option<(&ApiSecret, &str)> {
    let Payload::ApiSecret(api) = &item.payload else { return None };
    let value = api.value.expose().trim();
    let digits = value.bytes().all(|b| b.is_ascii_digit()) && !value.is_empty();
    let is_a_secret = !is_setting(value) || (digits && names_a_password(&api.name));
    (announces_a_secret(&api.name) && is_a_secret).then_some((api, value))
}

fn names_a_password(name: &str) -> bool {
    let is_one = |word: &String| {
        PASSWORDS.contains(&word.as_str()) || word.ends_with("PASSWORD") || word.ends_with("PASSWD")
    };
    words(name).iter().any(is_one)
}

/// Vrai si le nom annonce un secret. Il se lit mot à mot, séparés ou en `casseMêlée`.
fn announces_a_secret(name: &str) -> bool {
    let words = words(name);
    let is = |list: &[&str], word: &String| list.contains(&word.as_str());
    let announcing = |word: &String| is(&ANNOUNCING, word) || ENDINGS.iter().any(|end| word.ends_with(end));
    let Some(at) = words.iter().rposition(announcing) else { return false };
    let (before, after) = words.split_at(at);
    // La clé « du site » d'un captcha est dans chaque page ; celle d'un cache n'est qu'un nom.
    let named = after.first().is_some_and(|word| word == "KEY")
        && before.last().is_some_and(|word| is(&["SITE", "CACHE"], word));
    !named && !words.iter().any(|word| is(&PUBLIC, word)) && !after.iter().any(|word| is(&DESCRIBING, word))
}

fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_lowercase = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || (after_lowercase && c.is_uppercase()) {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c.is_alphanumeric()) {
            word.extend(c.to_uppercase());
        }
        after_lowercase = c.is_lowercase();
    }
    words
}

/// Vrai pour ce qui n'a pas l'air d'un secret : rien, un nombre, un oui ou un non, le renvoi à
/// une autre variable, une adresse sans mot de passe, un chemin, une clé publique.
fn is_setting(value: &str) -> bool {
    let reference = || {
        let name = value.strip_prefix('$')?;
        let name = name.strip_prefix('{').and_then(|name| name.strip_suffix('}')).unwrap_or(name);
        let plain = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_';
        Some(!name.is_empty() && name.bytes().all(plain))
    };
    // Du base64 peut commencer par « / », mais n'a pas de point.
    let path = || {
        ["./", "../", "~/"].iter().any(|start| value.starts_with(start))
            || (value.starts_with('/') && value.contains('.') && !value.contains(char::is_whitespace))
    };
    let public = || {
        ["-----BEGIN PUBLIC KEY", "-----BEGIN CERTIFICATE", "ssh-", "ecdsa-", "pk_live_", "pk_test_"]
            .iter()
            .any(|start| value.starts_with(start))
    };
    value.is_empty()
        || value.parse::<f64>().is_ok()
        || SETTINGS.iter().any(|setting| value.eq_ignore_ascii_case(setting))
        || reference().unwrap_or(false)
        || (value.contains("://") && password_of(value).is_none())
        || path()
        || public()
}

/// Le mot de passe d'une adresse (`postgres://ada:…@base/clients`).
fn password_of(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (credentials, _) = authority.rsplit_once('@')?;
    let (_, password) = credentials.split_once(':')?;
    (!password.is_empty()).then_some(password)
}

/// Les secrets faciles à deviner. D'une adresse, c'est le mot de passe qui se mesure.
pub(crate) fn weak(items: &[&Item], strength: impl Fn(&str) -> f64, out: &mut Vec<Finding>) {
    for item in items {
        let Some((_, value)) = secret(item) else { continue };
        let Some(severity) = weakness(strength(password_of(value).unwrap_or(value))) else { continue };
        out.push(Finding { kind: FindingKind::WeakSecret, severity, subjects: vec![Subject::Item(item.id)] });
    }
}

/// Les groupes de secrets d'un même projet qui ont la même valeur dans des environnements différents : qui lit
/// celui de test ouvre la production. Deux noms pour une valeur, dans un seul environnement, n'en sont pas.
pub(crate) fn shared(items: &[&Item], out: &mut Vec<Finding>) {
    let place = |api: &ApiSecret| api.environment.trim().to_lowercase();
    let mut sorted: Vec<(Option<Id>, &str, String, &Item)> = items
        .iter()
        .filter_map(|item| {
            let (api, value) = secret(item)?;
            Some((api.project, value, place(api), *item)).filter(|(_, _, place, _)| !place.is_empty())
        })
        .collect();
    // Le tri est stable : dans un groupe, les entrées gardent leur ordre.
    sorted.sort_by_key(|(project, value, _, _)| (*project, *value));
    for group in sorted.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let Some((_, _, first, _)) = group.first() else { continue };
        if group.iter().any(|(_, _, place, _)| place != first) {
            out.push(Finding {
                kind: FindingKind::SharedSecret,
                severity: Severity::Medium,
                subjects: group.iter().map(|(_, _, _, item)| Subject::Item(item.id)).collect(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_testkit::NOW;
    use proptest::prelude::*;

    fn api(name: &str, value: &str, environment: &str, project: Option<Id>) -> Item {
        let api = ApiSecret {
            name: name.into(),
            value: value.into(),
            environment: environment.into(),
            project,
            ..ApiSecret::default()
        };
        Item::new(Id::random(), "x", Payload::ApiSecret(api), NOW)
    }

    /// 4 bits par caractère, comme les tests de l'audit.
    fn bits(value: &str) -> f64 {
        value.chars().count() as f64 * 4.0
    }

    fn weak_severity(name: &str, value: &str) -> Option<Severity> {
        let item = api(name, value, "production", None);
        let mut out = Vec::new();
        weak(&[&item], bits, &mut out);
        out.first().map(|finding| {
            assert_eq!(
                (finding.kind, &finding.subjects),
                (FindingKind::WeakSecret, &vec![Subject::Item(item.id)])
            );
            finding.severity
        })
    }

    #[test]
    fn secrets_faibles() {
        for name in [
            "DB_PASSWORD",
            "db.password",
            "dbPassword",
            "DBPASSWORD",
            "SMTP_PASS",
            "MYSQL_PWD",
            "JWT_SECRET",
            "clientSecret",
            "API_TOKEN",
            "STRIPE_KEY",
            "secret-key",
            "APIKEY",
            "MDP",
            "EMAIL_HOST_PASSWORD",
            "DB_USER_PASSWORD",
            "CACHE_PASSWORD",
            "SITE_SECRET_KEY",
            "DB_PASSWORD_PROD",
            "MOT_DE_PASSE",
            "Clé API",
        ] {
            assert_eq!(weak_severity(name, "admin"), Some(Severity::Critical), "{name}");
            assert_eq!(weak_severity(name, "changeme"), Some(Severity::High), "{name}");
            assert_eq!(weak_severity(name, "un secret assez long"), None, "{name}");
        }
        // D'une adresse, seul le mot de passe compte.
        let url = |password: &str| format!("postgres://ada:{password}@base.example:5432/clients?ssl=1");
        assert_eq!(weak_severity("DB_SECRET", &url("admin")), Some(Severity::Critical));
        assert_eq!(weak_severity("DB_SECRET", &url("p@ss:avec/")), Some(Severity::Critical));
        assert_eq!(weak_severity("DB_SECRET", &url("un-secret-assez-long")), None);
    }

    #[test]
    fn un_reglage_n_est_pas_un_secret() {
        for name in [
            "PORT",
            "DEBUG",
            "NODE_ENV",
            "PUBLIC_KEY",
            "STRIPE_PUBLISHABLE_KEY",
            "NEXT_PUBLIC_API_KEY",
            "RECAPTCHA_SITE_KEY",
            "AWS_ACCESS_KEY_ID",
            "TOKEN_URL",
            "SECRET_NAME",
            "PRIVATE_KEY_PATH",
            "JWT_TOKEN_EXPIRES_IN",
            "PASSWORD_MIN_LENGTH",
            "TOKEN_TYPE",
            "CACHE_KEY",
            "CLE_PUBLIQUE",
            "MONKEY",
            "BYPASS",
            "COMPASS_MODE",
            "KEYBOARD",
            "PASSPORT",
            "TOKENIZER",
            "KEYCLOAK_REALM",
            "",
            "_",
            "é",
        ] {
            assert_eq!(weak_severity(name, "admin"), None, "{name}");
        }
        for value in [
            "",
            " ",
            "3600",
            "-1",
            "0.5",
            "true",
            "False",
            "OFF",
            "null",
            "${DB}",
            "$DB_PASS",
            "https://a.fr",
            "redis://h:6379",
            "redis://h/a@b",
            "http://ada@h",
            "./k.pem",
            "~/k",
            "/k/a.pem",
            "ssh-rsa AAAA",
            "pk_test_1",
            "-----BEGIN PUBLIC KEY-----",
        ] {
            assert_eq!(weak_severity("API_KEY", value), None, "{value}");
        }
        // Des chiffres seuls : un mot de passe, si le nom le dit.
        for name in ["DB_PASSWORD", "DBPASSWORD", "SMTP_PASS", "MDP"] {
            assert_eq!(weak_severity(name, "123456"), Some(Severity::Critical), "{name}");
            assert_eq!(weak_severity(name, "true"), None, "{name}");
            assert_eq!(weak_severity(name, "-1"), None, "{name}");
        }
        assert_eq!(weak_severity("PASSWORD_MIN_LENGTH", "12"), None);
        // Ceux-là restent des secrets.
        for value in ["$ecret", "${}", "/ab+cd=", "true1", "://a:b@c"] {
            assert!(weak_severity("API_KEY", value).is_some(), "{value}");
        }
        // Une entrée d'un autre type ne s'examine pas ici.
        let mut out = Vec::new();
        weak(&[&keyforge_testkit::login(Id::random(), "API_KEY", "", "admin", "")], bits, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn meme_secret_dans_plusieurs_environnements() {
        let (shop, blog) = (Some(Id::random()), Some(Id::random()));
        let groups = |items: &[Item]| {
            let mut out = Vec::new();
            shared(&items.iter().collect::<Vec<_>>(), &mut out);
            assert!(
                out.iter().all(|f| (f.kind, f.severity) == (FindingKind::SharedSecret, Severity::Medium))
            );
            let rank = |s: &Subject| items.iter().position(|i| Subject::Item(i.id) == *s).unwrap();
            let mut groups: Vec<Vec<usize>> =
                out.iter().map(|f| f.subjects.iter().map(rank).collect()).collect();
            groups.sort();
            groups
        };
        assert_eq!(
            groups(&[
                api("DB_PASSWORD", "même valeur", "production", shop),
                api("DB_PASSWORD", "même valeur", "test", shop),
                api("DB_PASSWORD", "autre valeur", "recette", shop),
                api("ADMIN_PASSWORD", " même valeur ", "production", shop),
                // Un autre projet, un environnement seul, ou aucun.
                api("DB_PASSWORD", "même valeur", "test", blog),
                api("DB_PASSWORD", "même valeur", "", blog),
            ]),
            [vec![0, 1, 3]]
        );
        for (name, value, other) in [
            // Le même environnement, écrit autrement ; deux noms dans un même environnement.
            ("DB_PASSWORD", "même valeur", " Test "),
            // Ce qui est le même partout, à raison.
            ("PORT", "5432", "production"),
            ("DEBUG", "false", "production"),
            ("PUBLIC_KEY", "une clé publique", "production"),
            ("SECRET_KEY", "true", "production"),
            ("TOKEN_KEY", "https://a.fr", "production"),
        ] {
            let same = [api(name, value, "test", shop), api(name, value, other, shop)];
            assert!(groups(&same).is_empty(), "{name}");
        }
    }

    proptest! {
        #[test]
        fn ni_panique_ni_alerte_sur_un_secret_tire_au_hasard(name in ".{0,40}", value in ".{0,60}", key in "[A-Za-z0-9_-]{20,64}") {
            let _ = weak_severity(&name, &value);
            prop_assert_eq!(weak_severity("API_KEY", &key), None);
        }
    }
}
