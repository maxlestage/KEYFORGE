//! Ce que l'audit a besoin de savoir d'une adresse. Pas un analyseur d'URL complet : les
//! sites du coffre sont souvent écrits à la main (`banque.fr`).

use std::collections::HashSet;
use std::net::{Ipv4Addr, Ipv6Addr};

/// L'hôte en minuscules, sans schéma, utilisateur, `www.`, port, chemin ni point final
/// (mêmes règles que le remplissage automatique). Vide s'il n'y en a pas.
pub(crate) fn host(url: &str) -> String {
    let text = url.trim().to_lowercase();
    // Un schéma ne contient ni `/`, ni `?`, ni `#` : l'adresse d'un paramètre n'est pas le site.
    let text = text
        .split_once("://")
        .filter(|(scheme, _)| !scheme.contains(['/', '?', '#']))
        .map_or(text.as_str(), |(_, rest)| rest);
    let text = text.split(['/', '?', '#']).next().unwrap_or("");
    let text = text.rsplit_once('@').map_or(text, |(_, host)| host);
    let text = match text.strip_prefix('[') {
        // Une adresse IPv6 contient elle-même des deux-points.
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => text.rsplit_once(':').map_or(text, |(host, _)| host),
    };
    let text = text.trim_end_matches('.');
    text.strip_prefix("www.").unwrap_or(text).to_owned()
}

/// Un ensemble de sites, pour savoir si un hôte en fait partie sans les comparer un à un.
#[derive(Default)]
pub(crate) struct SiteSet {
    sites: HashSet<String>,
    parents: HashSet<String>,
}

impl SiteSet {
    /// La longueur maximale d'un nom de domaine ; au-delà, ce n'en est pas un.
    const MAX_HOST: usize = 253;

    pub(crate) fn insert(&mut self, url: &str) {
        let site = host(url);
        if !site.is_empty() && site.len() <= Self::MAX_HOST {
            self.parents.extend(parents(&site).map(str::to_owned));
            self.sites.insert(site);
        }
    }

    /// Vrai si le site est dans l'ensemble, ou un de ses parents, ou un de ses sous-domaines.
    pub(crate) fn contains(&self, url: &str) -> bool {
        let site = host(url);
        site.len() <= Self::MAX_HOST
            && (self.sites.contains(&site)
                || self.parents.contains(&site)
                || parents(&site).any(|parent| self.sites.contains(parent)))
    }
}

/// `a.b.fr` donne `b.fr` puis `fr`.
fn parents(host: &str) -> impl Iterator<Item = &str> {
    host.match_indices('.').filter_map(|(at, _)| host.get(at + 1..)).filter(|parent| !parent.is_empty())
}

/// Vrai si l'adresse envoie le mot de passe en clair sur un réseau public. Une box ou un
/// serveur de test n'a souvent pas de certificat : le signaler n'aiderait personne.
pub(crate) fn is_insecure(url: &str) -> bool {
    let is_http = url.trim().get(..7).is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"));
    is_http && !is_local(&host(url))
}

fn is_local(host: &str) -> bool {
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private() || ip.is_link_local();
    }
    if let Ok(ip) = host.parse::<Ipv6Addr>() {
        return ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local();
    }
    host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotes() {
        for (url, expected) in [
            ("https://www.Example.com:8443/a?b", "example.com"),
            (" banque.fr ", "banque.fr"),
            ("http://moi:x@site.fr./#a", "site.fr"),
            ("http://[::1]:80/", "::1"),
            ("", ""),
            ("://", ""),
            ("banque.fr/a?vers=https://autre.fr/", "banque.fr"),
        ] {
            assert_eq!(host(url), expected, "{url}");
        }
    }

    #[test]
    fn ensemble_de_sites() {
        let mut set = SiteSet::default();
        for site in ["a.fr", "login.b.fr", "", "."] {
            set.insert(site);
        }
        for url in ["a.fr", "https://compte.a.fr/x", "b.fr", "login.b.fr", "x.login.b.fr"] {
            assert!(set.contains(url), "{url}");
        }
        for url in ["faux-a.fr", "autre.b.fr", "c.fr", "", &".".repeat(9000), &"a.".repeat(500)] {
            assert!(!set.contains(url), "{url}");
        }
    }

    #[test]
    fn sites_en_clair() {
        for url in ["http://site.fr", "HTTP://site.fr/a", " http://8.8.8.8", "http://172.32.0.1"] {
            assert!(is_insecure(url), "{url}");
        }
        for url in [
            "https://site.fr",
            "site.fr",
            "http://localhost:3000",
            "http://192.168.1.1/",
            "http://box.local",
            "http://[fe80::1]/",
            "http://",
            "é",
        ] {
            assert!(!is_insecure(url), "{url}");
        }
    }
}
