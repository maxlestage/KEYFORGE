//! Une entrée en construction : chaque donnée va à sa place si elle y tient, sinon dans un
//! champ libre. C'est ici, et nulle part ailleurs, que « rien n'est perdu » est tenu.

use crate::Result;
use crate::report::{Collector, NoticeKind, Target};
use crate::wipe::SecretWriter;
use keyforge_auth::Otp;
use keyforge_domain::{CustomField, Id, Item, Limits, Login, Millis, Payload, SecretString};

/// Le titre d'une entrée dont on ne sait rien.
const UNTITLED: &str = "Sans titre";

pub(crate) struct Draft {
    item: Item,
    notices: Vec<NoticeKind>,
}

impl Draft {
    pub(crate) fn new(target: &Target) -> Self {
        let item = Item::new(target.vault, "", Payload::Login(Login::default()), target.now);
        Draft { item, notices: Vec::new() }
    }

    pub(crate) fn notice(&mut self, kind: NoticeKind) {
        if !self.notices.contains(&kind) {
            self.notices.push(kind);
        }
    }

    /// Garde une valeur dans un champ libre, découpée si elle est trop longue.
    pub(crate) fn keep(&mut self, label: &str, value: SecretString, hidden: bool) {
        let label = label.trim();
        let label = if label.is_empty() { "Champ" } else { label };
        // La place de « (128/128) » est réservée dans les libellés les plus longs.
        let (short, cut) = truncate(label, Limits::NAME - 32);
        if !cut.is_empty() {
            // Le libellé entier reste lisible, dans un champ à lui.
            self.push_parts("Libellé d'origine", label, false);
        }
        if value.len() <= Limits::SECRET {
            self.item.fields.push(CustomField { label: short.to_owned(), value, hidden });
        } else {
            self.push_parts(short, value.expose(), hidden);
        }
    }

    fn push_parts(&mut self, label: &str, value: &str, hidden: bool) {
        let mut parts = Vec::new();
        let mut rest = value;
        while !rest.is_empty() {
            let (part, next) = truncate(rest, Limits::SECRET);
            parts.push(part);
            rest = next;
        }
        let total = parts.len();
        for (index, part) in parts.into_iter().enumerate() {
            let label =
                if total == 1 { label.to_owned() } else { format!("{label} ({}/{total})", index + 1) };
            self.item.fields.push(CustomField { label, value: part.into(), hidden });
        }
    }

    /// Garde une donnée sans équivalent, et le dit.
    pub(crate) fn keep_extra(&mut self, label: &str, value: SecretString, hidden: bool) {
        if !value.is_empty() {
            self.keep(label, value, hidden);
            self.notice(NoticeKind::ExtraKeptInField);
        }
    }

    /// `value` s'il tient dans `max` octets ; sinon rien, et la valeur va dans un champ
    /// libre. Un identifiant ou un mot de passe tronqué serait faux : tout ou rien.
    fn fit_secret(&mut self, label: &str, value: SecretString, max: usize) -> SecretString {
        if value.len() <= max {
            return value;
        }
        self.keep(label, value, true);
        self.notice(NoticeKind::TooLongKeptInField);
        SecretString::default()
    }

    /// Un nom (identifiant, titulaire…) : 1 Kio au plus.
    pub(crate) fn name(&mut self, label: &str, value: String) -> String {
        if value.len() <= Limits::NAME {
            return value;
        }
        self.keep(label, value.into(), false);
        self.notice(NoticeKind::TooLongKeptInField);
        String::new()
    }

    /// Un secret : 64 Kio au plus.
    pub(crate) fn secret(&mut self, label: &str, value: SecretString) -> SecretString {
        self.fit_secret(label, value, Limits::SECRET)
    }

    /// Un secret court (numéro de carte, cryptogramme) : 1 Kio au plus.
    pub(crate) fn short_secret(&mut self, label: &str, value: SecretString) -> SecretString {
        self.fit_secret(label, value, Limits::NAME)
    }

    /// Un site. Un site vide n'est pas ajouté.
    pub(crate) fn url(&mut self, urls: &mut Vec<String>, value: String) {
        if value.trim().is_empty() {
            return;
        }
        if value.len() > 8 * Limits::NAME || urls.len() >= Limits::LIST {
            self.keep("Site", value.into(), false);
            self.notice(NoticeKind::TooLongKeptInField);
        } else {
            urls.push(value);
        }
    }

    /// Le générateur de codes, s'il est lisible : un lien est gardé tel quel, un secret nu
    /// devient un lien complet au nom du compte. Illisible, il va dans un champ libre.
    pub(crate) fn otp(&mut self, value: SecretString, issuer: &str, account: &str) -> Option<SecretString> {
        let text = value.expose().trim();
        if text.is_empty() {
            return None;
        }
        match otp_link(text, issuer, account) {
            Some(link) => Some(link),
            None => {
                self.keep("Code de validation", value, true);
                self.notice(NoticeKind::UnreadableOtp);
                None
            }
        }
    }

    pub(crate) fn title(&mut self, title: String) {
        let (short, cut) = truncate(&title, Limits::NAME);
        if cut.is_empty() {
            self.item.title = title;
        } else {
            // Un titre raccourci reste un titre ; l'original est à côté.
            self.item.title = short.to_owned();
            self.keep("Titre complet", title.into(), false);
            self.notice(NoticeKind::TooLongKeptInField);
        }
    }

    /// Des notes ; au-delà de 1 Mio, la suite va dans des champs libres.
    pub(crate) fn notes(&mut self, notes: SecretString) {
        self.item.notes = self.long_text("Notes (suite)", notes);
    }

    pub(crate) fn long_text(&mut self, label: &str, text: SecretString) -> SecretString {
        let (head, tail) = truncate(text.expose(), Limits::NOTE);
        if tail.is_empty() {
            return text;
        }
        self.push_parts(label, tail, true);
        self.notice(NoticeKind::TooLongKeptInField);
        head.into()
    }

    pub(crate) fn folder(&mut self, folder: String) {
        self.item.folder = self.name("Dossier", folder);
    }

    pub(crate) fn tag(&mut self, tag: &str) {
        let tag = tag.trim();
        if tag.is_empty() || self.item.tags.iter().any(|known| known == tag) {
            return;
        }
        if tag.len() > Limits::NAME || self.item.tags.len() >= Limits::LIST {
            self.keep("Étiquette", tag.into(), false);
            self.notice(NoticeKind::TooLongKeptInField);
        } else {
            self.item.tags.push(tag.to_owned());
        }
    }

    pub(crate) fn favorite(&mut self, favorite: bool) {
        self.item.favorite = favorite;
    }

    pub(crate) fn archived(&mut self, archived: bool) {
        self.item.archived = archived;
    }

    pub(crate) fn trashed_at(&mut self, at: Option<Millis>) {
        self.item.trashed_at = at;
    }

    /// L'identifiant d'origine, ou un neuf s'il manque.
    pub(crate) fn id(&mut self, id: Option<Id>) {
        match id {
            Some(id) => self.item.id = id,
            None => self.notice(NoticeKind::NewIdentifier),
        }
    }

    /// Les dates d'origine. Une date absente prend l'autre, ou l'instant de l'import.
    pub(crate) fn dates(&mut self, created: Option<Millis>, updated: Option<Millis>) {
        let now = self.item.created_at;
        self.item.created_at = created.or(updated).unwrap_or(now);
        self.item.updated_at = updated.or(created).unwrap_or(now);
    }

    pub(crate) fn payload(&mut self, payload: Payload) {
        self.item.payload = payload;
    }

    /// Termine l'entrée et la confie au rapport.
    pub(crate) fn finish(mut self, position: usize, collector: &mut Collector) -> Result<()> {
        if self.item.title.trim().is_empty() {
            self.item.title = self.deduced_title();
            self.notice(NoticeKind::TitleDeduced);
        }
        if self.item.fields.len() > Limits::LIST {
            let overflow = self.item.fields.split_off(Limits::LIST);
            let mut notes = SecretWriter::default();
            notes.push_str(self.item.notes.expose());
            for field in &overflow {
                if !notes.is_empty() {
                    notes.push_str("\n");
                }
                notes.push_str(&field.label);
                notes.push_str(" : ");
                notes.push_str(field.value.expose());
            }
            self.item.notes = notes.into_secret();
            self.notice(NoticeKind::FieldsKeptInNotes);
        }
        collector.add(position, self.item, self.notices)
    }

    fn deduced_title(&self) -> String {
        let Payload::Login(login) = &self.item.payload else { return UNTITLED.to_owned() };
        let host = login.urls.first().map(|url| host(url)).unwrap_or_default();
        [host, login.username.as_str()]
            .into_iter()
            .map(str::trim)
            .find(|text| !text.is_empty())
            .map_or(UNTITLED, |text| truncate(text, Limits::NAME).0)
            .to_owned()
    }
}

/// Le site d'une adresse, pour l'affichage (`https://www.exemple.fr/a` → `exemple.fr`),
/// avec les règles de KeyForge 1.
fn host(url: &str) -> &str {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    match host.get(..4) {
        Some(www) if www.eq_ignore_ascii_case("www.") => host.get(4..).unwrap_or(host),
        _ => host,
    }
}

fn otp_link(text: &str, issuer: &str, account: &str) -> Option<SecretString> {
    let otp = Otp::parse(text).ok()?;
    if text.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("otpauth:")) {
        return Some(text.into());
    }
    let (secret, algorithm) = (otp.secret().clone(), otp.algorithm());
    let named = Otp::new(secret, algorithm, otp.format(), otp.kind(), issuer, account);
    // Un nom trop long pour un lien ne doit pas coûter le code.
    Some(named.as_ref().unwrap_or(&otp).uri())
}

/// Coupe un texte après `max` octets au plus, sans couper un caractère.
pub(crate) fn truncate(text: &str, max: usize) -> (&str, &str) {
    if text.len() <= max {
        return (text, "");
    }
    // Un caractère fait quatre octets au plus : la recherche s'arrête aussitôt.
    let end = (0..=max).rev().find(|&end| text.is_char_boundary(end)).unwrap_or(0);
    text.split_at(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Import, Source};
    use keyforge_testkit::NOW;

    fn build(fill: impl FnOnce(&mut Draft)) -> Import {
        let mut draft = Draft::new(&Target { vault: Id::random(), now: NOW });
        fill(&mut draft);
        let mut collector = Collector::new(Source::GenericCsv);
        let position = collector.next().unwrap();
        draft.finish(position, &mut collector).unwrap();
        collector.finish()
    }

    #[test]
    fn titre_deduit() {
        for (url, username, title) in [
            ("https://www.Banque.example/a?b", "moi", "Banque.example"),
            ("banque.example", "", "banque.example"),
            ("https://", "moi", "moi"),
            ("", " ", UNTITLED),
        ] {
            let import = build(|draft| {
                let login = Login { urls: vec![url.into()], username: username.into(), ..Login::default() };
                draft.payload(Payload::Login(login));
            });
            assert_eq!(import.items[0].title, title);
            assert_eq!(import.report.notices[0].kind, NoticeKind::TitleDeduced);
        }
    }

    #[test]
    fn valeurs_trop_longues_gardees_entieres() {
        let long = "é".repeat(Limits::SECRET);
        let import = build(|draft| {
            draft.title(format!("T{long}"));
            assert!(draft.name("Identifiant", long.clone()).is_empty());
            assert!(draft.secret("Mot de passe", long.clone().into()).is_empty());
            draft.keep(&"l".repeat(2000), "valeur".into(), false);
        });
        let item = &import.items[0];
        assert!(item.title.starts_with('T') && item.title.len() <= Limits::NAME);
        let whole = |label: &str| -> String {
            item.fields.iter().filter(|f| f.label.starts_with(label)).map(|f| f.value.expose()).collect()
        };
        assert_eq!(whole("Titre complet"), format!("T{long}"));
        assert_eq!(whole("Identifiant ("), long);
        assert_eq!(whole("Mot de passe (1/2)").len() + whole("Mot de passe (2/2)").len(), long.len());
        assert_eq!(whole("Libellé d'origine"), "l".repeat(2000));
    }

    #[test]
    fn notes_et_champs_debordants() {
        let notes = "é".repeat(Limits::NOTE);
        let import = build(|draft| draft.notes(notes.clone().into()));
        let item = &import.items[0];
        let tail: String = item.fields.iter().map(|f| f.value.expose()).collect();
        assert_eq!(format!("{}{tail}", item.notes.expose()), notes);

        let import = build(|draft| {
            for n in 0..300 {
                draft.keep(&format!("c{n}"), format!("v{n}").into(), false);
            }
        });
        let item = &import.items[0];
        assert_eq!(item.fields.len(), Limits::LIST);
        assert!(item.notes.expose().starts_with("c256 : v256\n"));
        assert!(item.notes.expose().ends_with("\nc299 : v299"));
    }

    #[test]
    fn codes_de_validation() {
        let otp = |text: &str| {
            let mut link = None;
            let import = build(|draft| link = draft.otp(text.into(), "A:b", "moi"));
            (link.map(|l| l.expose().to_owned()), import.items[0].fields.len())
        };
        let link = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&inconnu=garde";
        assert_eq!(otp(&format!(" {link}\n")), (Some(link.into()), 0));
        let (bare, kept) = otp("jbsw y3dp ehpk 3pxp");
        assert_eq!(kept, 0);
        let parsed = Otp::parse(&bare.unwrap()).unwrap();
        assert_eq!((parsed.issuer(), parsed.account()), ("A:b", "moi"));
        assert_eq!(otp("  "), (None, 0));
        assert_eq!(otp("bonjour"), (None, 1));
        assert_eq!(otp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=12"), (None, 1));
        assert_eq!(otp("otpauth-migration://offline?data=AA"), (None, 1));
    }
}
