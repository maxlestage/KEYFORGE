use crate::{Result, ShareError, SharedFile};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use keyforge_domain::{
    ApiSecret, CustomField, Id, Item, Login, Millis, Payload, RecoveryCode, RecoveryCodes, SecretString,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::Write;
use zeroize::Zeroizing;

/// Le texte le plus long d'un message (limite de Brocolis) : 200 Kio.
pub const MAX_TEXT: usize = brocolis_proto::session::MAX_PLAINTEXT;

/// Le résumé lisible qui précède une enveloppe : assez pour s'en servir sans KeyForge, pas
/// assez pour doubler la taille d'une longue note.
const READABLE_MAX: usize = 4 * 1024;

const HEAD: &str = "[[KEYFORGE:v";
const VERSION: &str = "1";
const END: &str = "]]";

/// Ce que porte un message.
///
/// Un texte voyage tel quel : c'est ce qu'échangent KeyForge 1, le site et les apps
/// Brocolis. Une entrée ou un fichier voyage en texte aussi : un résumé lisible par tous,
/// puis `[[KEYFORGE:v1:<base64 de JSON>]]` sur la dernière ligne, que KeyForge préfère au
/// résumé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// Un texte simple.
    Text(SecretString),
    /// Une entrée du coffre.
    Item(Box<SharedItem>),
    /// Un fichier : sa clé et sa description. Le fichier chiffré voyage à part.
    File(SharedFile),
}

impl Body {
    /// Un texte simple.
    pub fn text(text: impl Into<SecretString>) -> Self {
        Body::Text(text.into())
    }

    /// Une copie de l'entrée, sans ce qui n'appartient qu'à ce coffre.
    pub fn item(item: &Item) -> Result<Self> {
        SharedItem::from_item(item).map(|i| Body::Item(Box::new(i)))
    }

    /// Le texte à chiffrer.
    pub(crate) fn encode(&self) -> Result<Zeroizing<String>> {
        match self {
            Body::Text(text) if text.is_empty() => Err(ShareError::Empty),
            Body::Text(text) if text.len() > MAX_TEXT => Err(ShareError::TooLarge),
            // Le destinataire y chercherait une entrée et refuserait le message.
            Body::Text(text) if envelope(text.expose()).is_some() => Err(ShareError::ReservedText),
            Body::Text(text) => Ok(Zeroizing::new(text.expose().to_owned())),
            // Les champs sont publics : ce que le destinataire refuserait est refusé ici.
            Body::Item(item) => {
                let item = item.as_ref().clone().checked()?;
                wrap(&item.readable(), "item", &item)
            }
            Body::File(file) => {
                file.validate()?;
                wrap(&file.readable(), "file", file)
            }
        }
    }

    /// Lit un texte déchiffré ([`crate::Received::text`]). Tout ce qui vient d'une enveloppe est validé.
    pub fn decode(text: SecretString) -> Result<Self> {
        let Some((version, data)) = envelope(text.expose()) else {
            return Ok(Body::Text(text));
        };
        if version != VERSION {
            return Err(ShareError::NewerVersion);
        }
        let json = Zeroizing::new(STANDARD.decode(data).map_err(|_| ShareError::InvalidContent)?);
        let kind: Kind = parse(&json)?;
        match kind.kind.as_str() {
            "item" => {
                let item = parse::<Content<SharedItem>>(&json)?.data.received()?;
                Ok(Body::Item(Box::new(item)))
            }
            "file" => Ok(Body::File(parse::<Content<SharedFile>>(&json)?.data.received()?)),
            _ => Err(ShareError::NewerVersion),
        }
    }
}

#[derive(Serialize)]
struct Envelope<'a, T> {
    #[serde(rename = "type")]
    kind: &'a str,
    data: &'a T,
}

/// Le type est lu seul d'abord : un type inconnu dit « plus récent », pas « abîmé ».
#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Content<T> {
    data: T,
}

fn parse<T: DeserializeOwned>(json: &[u8]) -> Result<T> {
    // L'erreur de serde peut citer une valeur : elle est jetée.
    serde_json::from_slice(json).map_err(|_| ShareError::InvalidContent)
}

fn wrap<T: Serialize>(readable: &str, kind: &str, data: &T) -> Result<Zeroizing<String>> {
    let mut json = Bounded(Zeroizing::new(Vec::with_capacity(MAX_TEXT)));
    serde_json::to_writer(&mut json, &Envelope { kind, data }).map_err(|_| ShareError::TooLarge)?;
    let mut out = Zeroizing::new(String::with_capacity(2 * MAX_TEXT));
    for part in [readable, "\n\n", HEAD, VERSION, ":"] {
        out.push_str(part);
    }
    STANDARD.encode_string(json.0.as_slice(), &mut out);
    out.push_str(END);
    if out.len() > MAX_TEXT { Err(ShareError::TooLarge) } else { Ok(out) }
}

/// Un tampon qui refuse de grandir : il n'est jamais déplacé, donc ne laisse pas de copie
/// du secret derrière lui.
struct Bounded(Zeroizing<Vec<u8>>);

impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > self.0.capacity().saturating_sub(self.0.len()) {
            return Err(std::io::ErrorKind::OutOfMemory.into());
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// La version et les données d'une enveloppe, si le texte finit par une ligne qui en a
/// exactement la forme. Un texte qui ne fait qu'en parler reste un texte.
fn envelope(text: &str) -> Option<(&str, &str)> {
    let inner = text.trim_end().strip_suffix(END)?;
    let (before, rest) = inner.rsplit_once(HEAD)?;
    if !before.is_empty() && !before.ends_with('\n') {
        return None;
    }
    let (version, data) = rest.split_once(':')?;
    let version_ok = (1..=5).contains(&version.len()) && version.bytes().all(|b| b.is_ascii_digit());
    let data_ok = !data.is_empty()
        && data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    (version_ok && data_ok).then_some((version, data))
}

/// Une entrée partagée : son contenu, sans rien de propre au coffre d'où elle vient (ni
/// coffre, ni dossier, ni étiquettes, ni favori, ni dates).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedItem {
    /// Le titre.
    pub title: String,
    /// Le contenu.
    pub payload: Payload,
    /// Les notes.
    #[serde(default)]
    pub notes: SecretString,
    /// Les champs libres.
    #[serde(default)]
    pub fields: Vec<CustomField>,
}

impl SharedItem {
    /// Prépare une entrée pour le partage. Une identité ou un document ne sont que des
    /// renvois vers des données locales : [`ShareError::NotShareable`].
    pub fn from_item(item: &Item) -> Result<Self> {
        item.validate()?;
        Ok(SharedItem {
            title: item.title.clone(),
            payload: portable(item.payload.clone())?,
            notes: item.notes.clone(),
            fields: item.fields.clone(),
        })
    }

    /// Range l'entrée reçue dans un coffre : identifiant et dates neufs, règles métier
    /// vérifiées.
    pub fn into_item(self, vault: Id, now: Millis) -> Result<Item> {
        let mut item = Item::new(vault, self.title, portable(self.payload)?, now);
        item.notes = self.notes;
        item.fields = self.fields;
        item.validate()?;
        Ok(item)
    }

    /// Valide une entrée venue d'un message, avant même de la montrer.
    fn received(self) -> Result<Self> {
        self.checked().map_err(|_| ShareError::InvalidContent)
    }

    /// La même entrée, si un coffre l'accepterait, sans ce qui n'a de sens que localement.
    fn checked(self) -> Result<Self> {
        let checked = self.into_item(Id::random(), Millis(0))?;
        Ok(SharedItem {
            title: checked.title,
            payload: checked.payload,
            notes: checked.notes,
            fields: checked.fields,
        })
    }

    /// Le résumé pour qui n'a pas KeyForge.
    fn readable(&self) -> Zeroizing<String> {
        let mut out = Lines::new();
        out.line("Partagé depuis KeyForge", &self.title);
        match &self.payload {
            Payload::Login(l) => {
                out.line("Identifiant", &l.username);
                out.line("Mot de passe", l.password.expose());
                l.urls.iter().for_each(|u| out.line("Site", u));
                out.line("Code de validation", l.otp.as_ref().map_or("", |o| o.expose()));
            }
            Payload::SecureNote(n) => out.line("Note", n.content.expose()),
            Payload::ApiSecret(a) => {
                out.line("Service", &a.service);
                out.line("Environnement", &a.environment);
                out.line("Nom", &a.name);
                out.line("Valeur", a.value.expose());
            }
            Payload::SshKey(k) => {
                out.line("Clé publique", &k.public_key);
                out.line("Phrase", k.passphrase.expose());
                out.line("Clé privée", k.private_key.expose());
            }
            Payload::Certificate(c) => {
                out.line("Sujet", &c.subject);
                out.line("Certificat", &c.pem);
                out.line("Clé privée", c.private_key.expose());
            }
            Payload::Otp(o) => out.line("Code de validation", o.uri.expose()),
            Payload::Recovery(r) => {
                out.line("Service", &r.service);
                r.codes.iter().for_each(|c| out.line("Code de secours", c.code.expose()));
            }
            Payload::Payment(p) => {
                out.line("Titulaire", &p.holder);
                out.line("Numéro", p.number.expose());
                if p.expiry_month != 0 {
                    out.line("Expiration", &format!("{:02}/{}", p.expiry_month, p.expiry_year));
                }
                out.line("Cryptogramme", p.security_code.expose());
                out.line("Code", p.pin.expose());
            }
            // Une passkey ne se recopie pas à la main.
            Payload::Passkey(p) => {
                out.line("Passkey", &p.relying_party);
                out.line("Identifiant", &p.username);
            }
            Payload::Identity(_) | Payload::Document(_) => {}
        }
        out.line("Notes", self.notes.expose());
        self.fields.iter().for_each(|f| out.line(&f.label, f.value.expose()));
        out.text
    }
}

/// Le contenu, sans les renvois et les dates qui n'ont de sens que sur cet appareil.
/// Appliqué à l'envoi et à la réception : l'expéditeur n'est pas cru sur parole.
fn portable(payload: Payload) -> Result<Payload> {
    Ok(match payload {
        Payload::Identity(_) | Payload::Document(_) => return Err(ShareError::NotShareable),
        Payload::Login(login) => Payload::Login(Login { password_changed_at: None, ..login }),
        Payload::ApiSecret(secret) => {
            Payload::ApiSecret(ApiSecret { project: None, rotated_at: None, ..secret })
        }
        // Un code déjà utilisé ne sert à personne.
        Payload::Recovery(RecoveryCodes { service, codes }) => Payload::Recovery(RecoveryCodes {
            service,
            codes: codes.into_iter().filter(|c: &RecoveryCode| c.used_at.is_none()).collect(),
        }),
        other => other,
    })
}

/// Des lignes « libellé : valeur », bornées à [`READABLE_MAX`].
pub(crate) struct Lines {
    pub(crate) text: Zeroizing<String>,
    full: bool,
}

impl Lines {
    pub(crate) fn new() -> Self {
        // La capacité couvre la dernière mention : le tampon n'est jamais déplacé.
        Lines { text: Zeroizing::new(String::with_capacity(READABLE_MAX + 128)), full: false }
    }

    pub(crate) fn line(&mut self, label: &str, value: &str) {
        if self.full || value.is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        for c in label.chars().chain(" : ".chars()).chain(value.chars()) {
            if self.text.len() + c.len_utf8() > READABLE_MAX {
                self.full = true;
                self.text.push_str("\n[…] La suite se lit dans KeyForge.");
                return;
            }
            self.text.push(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{Document, IdentityRef, Limits, Passkey, SecretBytes};
    use keyforge_testkit::{NOW, login, note};
    use proptest::prelude::*;

    fn round_trip(body: &Body) -> Body {
        Body::decode(SecretString::new(body.encode().unwrap().to_string())).unwrap()
    }

    #[test]
    fn texte_tel_quel() {
        let body = Body::text("Salut 🥦\nligne 2");
        assert_eq!(body.encode().unwrap().as_str(), "Salut 🥦\nligne 2");
        assert_eq!(round_trip(&body), body);
        assert_eq!(Body::text("").encode(), Err(ShareError::Empty));
        assert!(Body::text("a".repeat(MAX_TEXT)).encode().is_ok());
        assert_eq!(Body::text("a".repeat(MAX_TEXT + 1)).encode(), Err(ShareError::TooLarge));
    }

    #[test]
    fn entree_sans_metadonnees_locales() {
        let mut item = login(Id::random(), "Banque", "moi", "hunter2", "https://banque.example");
        item.tags = vec!["perso-tag".into()];
        item.folder = "Dossier privé".into();
        item.favorite = true;
        item.expires_at = Some(Millis(1_234_567));
        item.notes = "ma note".into();
        if let Payload::Login(l) = &mut item.payload {
            l.password_changed_at = Some(Millis(7_654_321));
        }
        let body = Body::item(&item).unwrap();
        let text = body.encode().unwrap();
        // Lisible sans KeyForge.
        for visible in ["Banque", "Identifiant : moi", "Mot de passe : hunter2", "ma note"] {
            assert!(text.contains(visible), "{visible}");
        }
        let (_, data) = envelope(&text).unwrap();
        let json = String::from_utf8(STANDARD.decode(data).unwrap()).unwrap();
        for hidden in [
            item.id.to_string(),
            item.vault.to_string(),
            "perso-tag".into(),
            "Dossier".into(),
            "1234567".into(),
            "7654321".into(),
            item.created_at.0.to_string(),
        ] {
            assert!(!json.contains(&hidden) && !text.contains(&hidden), "{hidden}");
        }
        let Body::Item(shared) = round_trip(&body) else { panic!() };
        let vault = Id::random();
        let received = shared.into_item(vault, NOW).unwrap();
        assert_ne!(received.id, item.id);
        assert_eq!((received.vault, received.created_at), (vault, NOW));
        assert_eq!(received.title, "Banque");
        assert_eq!(received.notes.expose(), "ma note");
        assert!(received.tags.is_empty() && received.folder.is_empty() && !received.favorite);
        assert!(!format!("{body:?}").contains("hunter2"));
    }

    #[test]
    fn contenus_locaux() {
        let vault = Id::random();
        let refs = [
            Payload::Identity(IdentityRef { identity: vault }),
            Payload::Document(Document { file: vault, file_name: "a".into(), mime: "".into(), size: 1 }),
        ];
        for payload in refs {
            assert_eq!(Body::item(&Item::new(vault, "x", payload, NOW)), Err(ShareError::NotShareable));
        }
        let api = ApiSecret { project: Some(vault), rotated_at: Some(NOW), ..ApiSecret::default() };
        let codes = RecoveryCodes {
            service: "s".into(),
            codes: vec![
                RecoveryCode { code: "utilise".into(), used_at: Some(NOW) },
                RecoveryCode { code: "neuf".into(), used_at: None },
            ],
        };
        let shared = SharedItem::from_item(&Item::new(vault, "x", Payload::ApiSecret(api), NOW)).unwrap();
        assert_eq!(shared.payload, Payload::ApiSecret(ApiSecret::default()));
        let shared = SharedItem::from_item(&Item::new(vault, "x", Payload::Recovery(codes), NOW)).unwrap();
        let Payload::Recovery(r) = &shared.payload else { panic!() };
        assert_eq!(r.codes.len(), 1);
        assert!(!shared.readable().contains("utilise"));
    }

    #[test]
    fn enveloppe_hostile() {
        let wrapped = |json: &str| {
            Body::decode(SecretString::new(format!("repli\n\n[[KEYFORGE:v1:{}]]", STANDARD.encode(json))))
        };
        for (json, error) in [
            ("{", ShareError::InvalidContent),
            (r#"{"type":"item"}"#, ShareError::InvalidContent),
            (
                r#"{"type":"item","data":{"title":"","payload":{"type":"login","data":{}}}}"#,
                ShareError::InvalidContent,
            ),
            (r#"{"type":"poeme","data":{}}"#, ShareError::NewerVersion),
        ] {
            assert_eq!(wrapped(json), Err(error), "{json}");
        }
        // Un renvoi local, une clé de passkey trop courte : refusés aussi à la réception.
        let id = Id::random();
        let passkey = Passkey {
            relying_party: "x".into(),
            credential_id: vec![1],
            private_key: SecretBytes::new(vec![1; 5]),
            ..Passkey::default()
        };
        for payload in [Payload::Identity(IdentityRef { identity: id }), Payload::Passkey(passkey)] {
            let bad = SharedItem { title: "x".into(), payload, notes: "".into(), fields: vec![] };
            let text = wrap("repli", "item", &bad).unwrap().to_string();
            assert_eq!(Body::decode(text.into()), Err(ShareError::InvalidContent));
        }
        // Une imbrication profonde ne fait pas déborder la pile.
        assert_eq!(wrapped(&"[".repeat(100_000)), Err(ShareError::InvalidContent));
        assert_eq!(Body::decode("[[KEYFORGE:v2:AAAA]]".into()), Err(ShareError::NewerVersion));
        assert_eq!(Body::text("[[KEYFORGE:v1:AAAA]]").encode(), Err(ShareError::ReservedText));
    }

    #[test]
    fn un_texte_qui_parle_d_une_enveloppe_reste_un_texte() {
        for text in [
            "[[KEYFORGE:v1:…]]",
            "voir [[KEYFORGE:v1:AAAA]]",
            "[[KEYFORGE:v1:AAAA]] !",
            "[[KEYFORGE:v]]",
            "]]",
        ] {
            assert_eq!(Body::decode(text.into()).unwrap(), Body::text(text), "{text}");
        }
        // Un titre qui imite l'en-tête ne trompe pas la lecture.
        let item = login(Id::random(), "[[KEYFORGE:v9:AAAA]]", "u", "\n[[KEYFORGE:v9:AAAA]]", "");
        assert_eq!(round_trip(&Body::item(&item).unwrap()), Body::item(&item).unwrap());
    }

    #[test]
    fn grandes_notes() {
        let vault = Id::random();
        let item = note(vault, "longue", &"é".repeat(50_000));
        let body = Body::item(&item).unwrap();
        let text = body.encode().unwrap();
        assert!(text.contains("La suite se lit dans KeyForge."));
        assert_eq!(round_trip(&body), body);
        let huge = note(vault, "énorme", &"a".repeat(Limits::NOTE));
        assert_eq!(Body::item(&huge).unwrap().encode(), Err(ShareError::TooLarge));
        let limit = note(vault, "limite", &"a".repeat(170_000));
        assert_eq!(Body::item(&limit).unwrap().encode(), Err(ShareError::TooLarge));
    }

    proptest! {
        #[test]
        fn texte_quelconque(text in ".{0,300}") {
            let _ = Body::decode(text.as_str().into());
            if let Ok(encoded) = Body::text(text.as_str()).encode() {
                prop_assert_eq!(Body::decode(encoded.to_string().into()).unwrap(), Body::text(text));
            }
        }

        #[test]
        fn entree_quelconque(title in "[^\\s].{0,40}", user in ".{0,40}", password in ".{0,80}") {
            let item = login(Id::random(), &title, &user, &password, "");
            let body = Body::item(&item).unwrap();
            prop_assert_eq!(round_trip(&body), body);
        }
    }
}
