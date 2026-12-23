//! À quel site un identifiant peut être donné. Une erreur ici donnerait un mot de passe à un
//! autre site : dans le doute, la réponse est non.
//!
//! Les noms sont comparés sous leur forme ASCII, celle du DNS : deux noms qui se ressemblent à
//! l'écran (`аpple.com` en cyrillique) y sont différents, et un même nom accentué a la même forme
//! qu'il vienne du navigateur ou de l'utilisateur.

use crate::site;

/// Ce qu'un site demandé a de commun avec celui d'une entrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Fit {
    /// Rien : ne pas proposer.
    None,
    /// L'un est un sous-domaine de l'autre, ou seul le port change.
    Related,
    /// Le même.
    Same,
}

/// Un site : son nom d'hôte en ASCII, sans `www.`, et son port s'il n'est pas celui d'usage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Host {
    name: String,
    port: Option<u16>,
}

impl Host {
    /// Lit une adresse ou un nom d'hôte. `None` : illisible, ambigu, ou pas un site web.
    pub(super) fn parse(text: &str) -> Option<Self> {
        // Un navigateur lit « \ » comme « / » : `https://mal.fr\@banque.fr` mène à `mal.fr`.
        if text.contains('\\') {
            return None;
        }
        let (scheme, rest) = site::split_scheme(text.trim());
        // `android://…@com.banque.app` (export de Google) désigne une app, mais `com.banque.app` est
        // aussi un nom de domaine, que n'importe qui peut acheter.
        if scheme.is_some_and(|scheme| !["https", "http"].iter().any(|web| scheme.eq_ignore_ascii_case(web)))
        {
            return None;
        }
        let mut name = to_ascii(&site::host(text)?)?;
        let authority = rest.split(['/', '?', '#']).next()?;
        let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
        // `www.github.io` est la page de quelqu'un, pas celle de `github.io`.
        if is_public_suffix(&name) && authority.get(..4).is_some_and(|www| www.eq_ignore_ascii_case("www.")) {
            name.insert_str(0, "www.");
        }
        let after_address = authority.rsplit_once(']').map_or(authority, |(_, rest)| rest);
        let port = match after_address.split_once(':') {
            Some((_, port)) if !port.is_empty() => Some(port.parse::<u16>().ok()?),
            _ => None,
        };
        Some(Host { name, port: port.filter(|port| !matches!(port, 80 | 443)) })
    }

    /// Le nom d'hôte seul.
    pub(super) fn name(&self) -> &str {
        &self.name
    }

    /// Ce que ce site a de commun avec un autre. Ne dépend pas du sens.
    ///
    /// Un domaine sous lequel n'importe qui s'inscrit (`co.uk`, `github.io`) n'apparente pas ceux
    /// qui s'y trouvent, et une adresse IP n'a pas de sous-domaines.
    pub(super) fn fit(&self, other: &Host) -> Fit {
        // Un port absent ne dit rien ; deux ports différents, ce sont deux services.
        let same_port = self.port.is_none() || other.port.is_none() || self.port == other.port;
        if self.name == other.name {
            return if same_port { Fit::Same } else { Fit::Related };
        }
        let parent = if self.name.len() < other.name.len() { &self.name } else { &other.name };
        let nested = site::belongs_to(&self.name, &other.name) || site::belongs_to(&other.name, &self.name);
        if nested && same_port && !is_address(parent) && !is_public_suffix(parent) {
            Fit::Related
        } else {
            Fit::None
        }
    }
}

impl core::fmt::Display for Host {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.name.contains(':') { write!(f, "[{}]", self.name) } else { f.write_str(&self.name) }?;
        self.port.map_or(Ok(()), |port| write!(f, ":{port}"))
    }
}

/// Vrai si n'importe qui peut s'inscrire sous ce nom (liste des suffixes publics, embarquée). Un
/// domaine de premier niveau inconnu en est un.
pub(super) fn is_public_suffix(name: &str) -> bool {
    psl::suffix_str(name) == Some(name)
}

fn is_address(name: &str) -> bool {
    name.contains(':') || name.rsplit('.').next().is_some_and(|last| last.bytes().all(|b| b.is_ascii_digit()))
}

/// La forme ASCII d'un nom d'hôte en minuscules (`münchen.de` → `xn--mnchen-3ya.de`).
fn to_ascii(name: &str) -> Option<String> {
    let labels = name.split('.').map(|label| match label {
        "" => None,
        _ if label.is_ascii() => Some(label.to_owned()),
        _ => punycode(label).map(|encoded| format!("xn--{encoded}")),
    });
    Some(labels.collect::<Option<Vec<_>>>()?.join("."))
}

/// L'écriture Punycode d'un texte (RFC 3492, §6.3).
fn punycode(text: &str) -> Option<String> {
    const BASE: u32 = 36;
    const T_MIN: u32 = 1;
    const T_MAX: u32 = 26;
    // a à z, puis 0 à 9.
    let digit = |value: u32| char::from_digit(if value < 26 { value + 10 } else { value - 26 }, BASE);

    let mut out: String = text.chars().filter(char::is_ascii).collect();
    let basic = u32::try_from(out.len()).ok()?;
    if basic > 0 {
        out.push('-');
    }
    let (mut code, mut delta, mut bias, mut handled) = (128u32, 0u32, 72u32, basic);
    let total = u32::try_from(text.chars().count()).ok()?;
    while handled < total {
        let next = text.chars().map(u32::from).filter(|c| *c >= code).min()?;
        delta = delta.checked_add((next - code).checked_mul(handled + 1)?)?;
        code = next;
        for c in text.chars().map(u32::from) {
            if c < code {
                delta = delta.checked_add(1)?;
            }
            if c != code {
                continue;
            }
            let (mut rest, mut position) = (delta, BASE);
            loop {
                let threshold = position.saturating_sub(bias).clamp(T_MIN, T_MAX);
                if rest < threshold {
                    break;
                }
                let span = BASE - threshold;
                out.push(digit(threshold + (rest - threshold) % span)?);
                rest = (rest - threshold) / span;
                position += BASE;
            }
            out.push(digit(rest)?);
            // Adaptation du biais (§6.1).
            let mut scaled = if handled == basic { delta / 700 } else { delta / 2 };
            scaled += scaled / (handled + 1);
            let mut steps = 0;
            while scaled > (BASE - T_MIN) * T_MAX / 2 {
                scaled /= BASE - T_MIN;
                steps += BASE;
            }
            bias = steps + (BASE - T_MIN + 1) * scaled / (scaled + 38);
            (delta, handled) = (0, handled + 1);
        }
        (delta, code) = (delta.checked_add(1)?, code.checked_add(1)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn host(text: &str) -> Host {
        Host::parse(text).unwrap_or_else(|| panic!("illisible : {text}"))
    }

    fn fit(own: &str, asked: &str) -> Fit {
        let fit = host(own).fit(&host(asked));
        assert_eq!(host(asked).fit(&host(own)), fit, "{own} et {asked}");
        fit
    }

    /// Les exemples de la RFC 3492 (§7.1), et des noms courants.
    #[test]
    fn punycode_de_la_rfc() {
        for (text, expected) in [
            ("ليهمابتكلموشعربي؟", "egbpdaj6bu4bxfgehfvwxn"),
            ("他们为什么不说中文", "ihqwcrb4cv8a8dqg056pqjye"),
            ("pročprostěnemluvíčesky", "proprostnemluvesky-uyb24dma41a"),
            ("なぜみんな日本語を話してくれないのか", "n8jok5ay5dzabd5bym9f0cm5685rrjetr6pdxa"),
            ("почемужеонинеговорятпорусски", "b1abfaaepdrnnbgefbadotcwatmq2g4l"),
            ("3年b組金八先生", "3b-ww4c5e180e575a65lsy2b"),
            ("安室奈美恵-with-super-monkeys", "-with-super-monkeys-pc58ag80a8qai00g7n9n"),
            ("münchen", "mnchen-3ya"),
            ("bücher", "bcher-kva"),
            ("😀", "e28h"),
        ] {
            assert_eq!(punycode(text).as_deref(), Some(expected), "{text}");
        }
        assert_eq!(host("https://Müller.de/").name(), "xn--mller-kva.de");
        assert_eq!(host("例え.テスト").name(), "xn--r8jz45g.xn--zckzah");
    }

    #[test]
    fn lecture() {
        for (text, expected) in [
            ("https://www.Example.com:8443/a?b#c", "example.com:8443"),
            ("accounts.google.com", "accounts.google.com"),
            ("http://user@site.fr/", "site.fr"),
            ("example.com.", "example.com"),
            ("https://site.fr:443/", "site.fr"),
            ("http://site.fr:443/", "site.fr"),
            ("site.fr:80", "site.fr"),
            ("https://[::1]:8080/x", "[::1]:8080"),
            ("https://www.alice.github.io", "alice.github.io"),
            ("www.github.io", "www.github.io"),
            ("HTTP://site.fr/?a=https://autre.fr", "site.fr"),
            ("site.fr/?a=https://autre.fr", "site.fr"),
        ] {
            assert_eq!(host(text).to_string(), expected, "{text}");
            assert_eq!(host(&host(text).to_string()), host(text), "{text} relu");
        }
        for text in [
            "",
            "  ",
            "un mot de passe",
            "a..b",
            "https://site.fr:99999/",
            "https://site.fr:port/",
            // Ce qu'un navigateur lirait autrement.
            "https://mal.example\\@banque.fr/",
            "https://banque.fr%2emal.example/",
            "https://banque.fr\u{200b}.mal.example/",
            "https://banque.fr。mal.example/",
            // Une app, un serveur : pas un site.
            "android://b64==@com.banque.app/",
            "ssh://banque.fr",
            "://banque.fr",
        ] {
            assert_eq!(Host::parse(text), None, "{text}");
        }
        // L'hôte est ce qui suit la dernière arobase.
        assert_eq!(fit("banque.fr", "https://banque.fr@mal.example/"), Fit::None);
        assert_eq!(fit("banque.fr", "https://mal.example/banque.fr"), Fit::None);
        assert_eq!(fit("banque.fr", "https://mal.example?@banque.fr"), Fit::None);
    }

    #[test]
    fn meme_site_et_sous_domaines() {
        assert_eq!(fit("https://google.com/a", "GOOGLE.com"), Fit::Same);
        assert_eq!(fit("www.banque.fr", "banque.fr"), Fit::Same);
        assert_eq!(fit("accounts.google.com", "google.com"), Fit::Related);
        assert_eq!(fit("login.banque.co.uk", "banque.co.uk"), Fit::Related);
        // Deux sous-domaines d'un même site ne se connaissent pas.
        assert_eq!(fit("a.exemple.fr", "b.exemple.fr"), Fit::None);
        for (own, asked) in [
            ("notgoogle.com", "google.com"),
            ("google.com.mal.example", "google.com"),
            ("google.com", "google.co"),
            ("google.com", "googlè.com"),
        ] {
            assert_eq!(fit(own, asked), Fit::None, "{own} et {asked}");
        }
    }

    /// Sous ces noms, chacun a son site.
    #[test]
    fn domaines_publics() {
        for (own, asked) in [
            ("a.co.uk", "b.co.uk"),
            ("co.uk", "banque.co.uk"),
            ("com", "banque.com"),
            ("alice.github.io", "bob.github.io"),
            ("github.io", "bob.github.io"),
            ("https://www.github.io", "https://bob.github.io"),
            ("vercel.app", "mal.vercel.app"),
            ("xn--p1ai", "сайт.рф"),
            ("intranet", "mal.intranet"),
            ("localhost", "mal.localhost"),
        ] {
            assert_eq!(fit(own, asked), Fit::None, "{own} et {asked}");
        }
        assert_eq!(fit("github.io", "github.io"), Fit::Same);
        assert_eq!(fit("www.github.io", "github.io"), Fit::None);
        assert_eq!(fit("alice.github.io", "blog.alice.github.io"), Fit::Related);
    }

    #[test]
    fn noms_internationaux() {
        assert_eq!(fit("müller.de", "https://xn--mller-kva.de/"), Fit::Same);
        assert_eq!(fit("MÜLLER.de", "login.xn--mller-kva.de"), Fit::Related);
        // Un « а » cyrillique, une minuscule de pleine chasse.
        assert_eq!(fit("apple.com", "аpple.com"), Fit::None);
        assert_eq!(fit("apple.com", "ａpple.com"), Fit::None);
    }

    #[test]
    fn ports_et_adresses() {
        assert_eq!(fit("localhost:3000", "http://localhost:3000/"), Fit::Same);
        assert_eq!(fit("localhost:3000", "http://localhost:8080/"), Fit::Related);
        assert_eq!(fit("nas.exemple.fr:5000", "https://nas.exemple.fr"), Fit::Same);
        assert_eq!(fit("exemple.fr:5000", "a.exemple.fr:6000"), Fit::None);
        assert_eq!(fit("192.168.1.1", "https://192.168.1.1/"), Fit::Same);
        assert_eq!(fit("1.1", "192.168.1.1"), Fit::None);
        assert_eq!(fit("[::1]", "http://[::1]:80/"), Fit::Same);
        assert_eq!(fit("[::1]", "http://[::2]/"), Fit::None);
    }

    proptest! {
        #[test]
        fn texte_quelconque(a in ".{0,40}", b in "[a-zé.:/@\\\\]{0,30}") {
            if let (Some(a), Some(b)) = (Host::parse(&a), Host::parse(&b)) {
                prop_assert_eq!(a.fit(&b), b.fit(&a));
                prop_assert_eq!(Host::parse(&a.to_string()), Some(a));
            }
        }

        /// Deux noms différents ne sont jamais « le même site ».
        #[test]
        fn encodage_sans_collision(a in "[a-c\u{e9}\u{e8}\u{4e2d}]{1,6}", b in "[a-c\u{e9}\u{e8}\u{4e2d}]{1,6}") {
            prop_assert_eq!(to_ascii(&a) == to_ascii(&b), a == b);
        }
    }
}
