//! Les sites d'une entrée. Souvent écrits à la main (`banque.fr`) : ce n'est pas un analyseur
//! d'URL, et ce qui ne ressemble pas à un site n'en est pas un.

/// La longueur maximale d'un nom de domaine.
const HOST_MAX: usize = 253;

/// Le nom d'hôte d'une adresse, en minuscules, sans `www.` ni point final. `None` si le texte ne
/// contient pas un nom d'hôte plausible : il pourrait alors contenir autre chose, même un secret.
pub(crate) fn host(url: &str) -> Option<String> {
    let (_, text) = split_scheme(url.trim());
    let text = text.split(['/', '?', '#']).next()?;
    let text = text.rsplit_once('@').map_or(text, |(_, host)| host);
    if let Some(rest) = text.strip_prefix('[') {
        let address: std::net::Ipv6Addr = rest.split(']').next()?.parse().ok()?;
        return Some(address.to_string());
    }
    let host = match text.split_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        Some(_) => return None,
        None => text,
    };
    let host = host.trim_end_matches('.').to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let plausible = !host.is_empty()
        && host.len() <= HOST_MAX
        && host.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'));
    plausible.then(|| host.to_owned())
}

/// Sépare le schéma d'une adresse du reste. `banque.fr/?retour=https://ailleurs.fr` n'en a pas : son
/// site est `banque.fr`.
pub(crate) fn split_scheme(url: &str) -> (Option<&str>, &str) {
    match url.split_once("://") {
        Some((scheme, rest)) if !scheme.contains(['/', '?', '#']) => (Some(scheme), rest),
        _ => (None, url),
    }
}

/// Vrai si `host` est `site` ou un de ses sous-domaines.
pub(crate) fn belongs_to(host: &str, site: &str) -> bool {
    match host.strip_suffix(site) {
        Some("") => true,
        Some(rest) => !site.is_empty() && rest.ends_with('.'),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotes() {
        for (url, expected) in [
            ("https://www.Example.com:8443/a?b", Some("example.com")),
            (" banque.fr ", Some("banque.fr")),
            ("http://moi:x@site.fr./#a", Some("site.fr")),
            ("http://[::1]:80/", Some("::1")),
            ("localhost", Some("localhost")),
            ("müller.de", Some("müller.de")),
            ("banque.fr/?retour=https://ailleurs.fr/", Some("banque.fr")),
            ("https://banque.fr?retour=https://ailleurs.fr/", Some("banque.fr")),
            ("", None),
            ("://", None),
            ("mon mot de passe", None),
            // Une adresse mal formée, coupée au milieu de son mot de passe.
            ("https://ada:s3/cret@site.fr", None),
            ("https://[pas une adresse]/", None),
        ] {
            assert_eq!(host(url).as_deref(), expected, "{url}");
        }
        assert_eq!(host(&"a".repeat(300)), None);
    }

    #[test]
    fn sous_domaines() {
        assert!(belongs_to("banque.fr", "banque.fr"));
        assert!(belongs_to("login.banque.fr", "banque.fr"));
        assert!(!belongs_to("fausse-banque.fr", "banque.fr"));
        assert!(!belongs_to("banque.fr", "login.banque.fr"));
        assert!(!belongs_to("banque.fr.", ""));
    }
}
