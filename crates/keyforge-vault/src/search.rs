//! La recherche, en mémoire, coffre ouvert. Jamais dans les secrets.

use crate::VaultEngine;
use crate::filter::ItemFilter;
use crate::fold::fold;
use crate::state::IndexedItem;
use keyforge_auth::Otp;
use keyforge_domain::{Item, Limits, Payload};
use std::collections::BTreeSet;

/// Le nombre de mots d'une recherche.
const WORDS_MAX: usize = 32;

/// Les textes cherchables d'une entrée, pliés une seule fois.
#[derive(Debug)]
pub(crate) struct SearchText {
    title: String,
    /// Les autres champs, un par ligne.
    rest: String,
}

/// La qualité d'une correspondance, de la meilleure à la moins bonne.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    ExactTitle,
    TitlePrefix,
    TitleWords,
    InTitle,
    Words,
    Anywhere,
}

impl SearchText {
    /// Titre, sites, identifiant, noms techniques, étiquettes et dossier : au moins tout ce que
    /// les listes montrent. Ni mot de passe, ni clé, ni numéro de carte, ni note, ni champ libre
    /// (même visible : l'utilisateur y met ce qu'il veut).
    pub(crate) fn of(item: &Item) -> Self {
        // Le lien d'un code contient sa clé : seuls le service et le compte en sortent.
        let otp = matches!(item.payload, Payload::Otp(_)).then(|| Otp::of_item(item)).flatten();
        let mut rest: Vec<&str> = Vec::new();
        match &item.payload {
            Payload::Login(login) => {
                rest.push(&login.username);
                rest.extend(login.urls.iter().map(|url| public_part(url)));
            }
            Payload::Passkey(passkey) => rest.extend([&*passkey.username, &*passkey.relying_party]),
            Payload::ApiSecret(api) => rest.extend([&*api.name, &*api.service, &*api.environment]),
            Payload::Recovery(codes) => rest.push(&codes.service),
            Payload::Certificate(certificate) => rest.extend([&*certificate.subject, &*certificate.issuer]),
            Payload::SshKey(key) => rest.extend([&*key.algorithm, &*key.fingerprint]),
            Payload::Otp(_) => rest.extend(otp.iter().flat_map(|otp| [otp.issuer(), otp.account()])),
            Payload::Payment(payment) => rest.push(&payment.holder),
            Payload::Document(document) => rest.push(&document.file_name),
            Payload::SecureNote(_) | Payload::Identity(_) => {}
        }
        rest.extend(item.tags.iter().map(String::as_str));
        rest.push(&item.folder);
        SearchText { title: normalize(&item.title), rest: fold(&rest.join("\n")) }
    }

    fn rank(&self, query: &Query) -> Option<Rank> {
        if self.title == query.whole {
            return Some(Rank::ExactTitle);
        }
        if self.title.starts_with(&query.whole) {
            return Some(Rank::TitlePrefix);
        }
        let all = |test: &dyn Fn(&str) -> bool| query.words.iter().all(|word| test(word));
        if !all(&|word| self.title.contains(word) || self.rest.contains(word)) {
            None
        } else if all(&|word| starts_a_word(&self.title, word)) {
            Some(Rank::TitleWords)
        } else if all(&|word| self.title.contains(word)) {
            Some(Rank::InTitle)
        } else if all(&|word| starts_a_word(&self.title, word) || starts_a_word(&self.rest, word)) {
            Some(Rank::Words)
        } else {
            Some(Rank::Anywhere)
        }
    }
}

/// Une adresse sans ce qui peut porter un secret : le compte (`user:motdepasse@`), les
/// paramètres et le fragment.
fn public_part(url: &str) -> &str {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let authority_start = url.find("://").map_or(0, |at| at.saturating_add(3));
    let rest = url.get(authority_start..).unwrap_or_default();
    let authority_end = rest.find('/').unwrap_or(rest.len());
    match rest.get(..authority_end).and_then(|authority| authority.rfind('@')) {
        Some(at) => rest.get(at.saturating_add(1)..).unwrap_or_default(),
        None => url,
    }
}

/// Plié, espaces de trop retirés.
fn normalize(text: &str) -> String {
    fold(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn starts_a_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        text.get(..at).and_then(|t| t.chars().next_back()).is_none_or(|c| !c.is_alphanumeric())
    })
}

struct Query {
    whole: String,
    words: Vec<String>,
}

impl Query {
    /// `None` si la recherche est trop longue pour correspondre à quoi que ce soit.
    fn parse(text: &str) -> Option<Self> {
        if text.len() > Limits::NAME {
            return None;
        }
        let whole = normalize(text);
        let words: Vec<String> = whole.split(' ').filter(|w| !w.is_empty()).map(str::to_owned).collect();
        (words.len() <= WORDS_MAX).then_some(Query { whole, words })
    }
}

impl VaultEngine {
    /// Les entrées qui passent le filtre, par titre.
    pub fn items(&self, filter: &ItemFilter) -> Vec<&Item> {
        sorted(self.filtered(filter).map(|indexed| ((), indexed)))
    }

    /// Cherche dans les titres, sites, identifiants, noms techniques, titulaires, comptes des
    /// codes de validation, étiquettes et dossiers, sans casse ni accents ; **jamais** dans les secrets. Tous les mots doivent être
    /// présents, dans n'importe quel ordre et n'importe quel champ.
    ///
    /// Classement : titre exact, début du titre, mots du titre, morceaux du titre, mots des
    /// autres champs, le reste ; puis par titre. Une recherche vide rend [`Self::items`] ; une
    /// recherche de plus de 1 Kio ou de 32 mots ne rend rien.
    pub fn search(&self, query: &str, filter: &ItemFilter) -> Vec<&Item> {
        let Some(query) = Query::parse(query) else {
            return Vec::new();
        };
        if query.words.is_empty() {
            return self.items(filter);
        }
        sorted(self.filtered(filter).filter_map(|i| i.text.rank(&query).map(|rank| (rank, i))))
    }

    /// Les étiquettes des entrées qui passent le filtre, triées, sans doublon.
    pub fn tags(&self, filter: &ItemFilter) -> Vec<&str> {
        let tags: BTreeSet<&str> =
            self.filtered(filter).flat_map(|i| i.item.tags.iter().map(String::as_str)).collect();
        tags.into_iter().collect()
    }

    /// Les dossiers des entrées qui passent le filtre, triés, sans doublon ni racine.
    pub fn folders(&self, filter: &ItemFilter) -> Vec<&str> {
        let folders: BTreeSet<&str> = self.filtered(filter).map(|i| i.item.folder.as_str()).collect();
        folders.into_iter().filter(|folder| !folder.is_empty()).collect()
    }

    /// Le nombre d'entrées qui passent le filtre.
    pub fn count(&self, filter: &ItemFilter) -> usize {
        self.filtered(filter).count()
    }

    fn filtered<'a>(&'a self, filter: &ItemFilter) -> impl Iterator<Item = &'a IndexedItem> {
        let prepared = filter.prepare();
        self.state.indexed_items().filter(move |indexed| prepared.accepts(&indexed.item))
    }
}

fn sorted<'a, R: Ord>(items: impl Iterator<Item = (R, &'a IndexedItem)>) -> Vec<&'a Item> {
    let mut items: Vec<_> = items.collect();
    items.sort_unstable_by(|(ra, a), (rb, b)| {
        ra.cmp(rb).then_with(|| a.text.title.cmp(&b.text.title)).then_with(|| a.item.id.cmp(&b.item.id))
    });
    items.into_iter().map(|(_, indexed)| &indexed.item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresse_sans_secret() {
        for (url, public) in [
            ("https://exemple.fr/chemin?jeton=abc#x", "https://exemple.fr/chemin"),
            ("https://ada:s3cret@exemple.fr/a@b", "exemple.fr/a@b"),
            ("ada:s3cret@exemple.fr", "exemple.fr"),
            ("exemple.fr", "exemple.fr"),
            ("https://", "https://"),
            ("", ""),
            ("@", ""),
        ] {
            assert_eq!(public_part(url), public, "{url}");
        }
    }

    #[test]
    fn debut_de_mot() {
        assert!(starts_a_word("ma banque", "banque"));
        assert!(starts_a_word("www.banque.fr", "banque"));
        assert!(!starts_a_word("telebanque", "banque"));
        assert!(starts_a_word("telebanque banque", "banque"));
    }
}
