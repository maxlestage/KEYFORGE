//! Une entrée ramenée aux six cases que tous les formats anciens connaissent : titre, site,
//! identifiant, mot de passe, notes, code de validation. Ce qui n'y entre pas est écrit
//! lisiblement à la suite des notes : une autre app le montrera, rien n'est perdu.

use crate::date::format_iso8601;
use crate::wipe::SecretWriter;
use keyforge_domain::{Item, Payload, SecretBytes, SecretString};

/// Une entrée à plat.
pub(crate) struct Flat<'a> {
    pub(crate) url: &'a str,
    pub(crate) username: &'a str,
    pub(crate) password: SecretString,
    pub(crate) otp: Option<&'a SecretString>,
    pub(crate) notes: SecretString,
    /// Vrai si des données ont dû passer dans les notes.
    pub(crate) flattened: bool,
}

/// Les notes, puis les données sans case, une par ligne.
struct Notes {
    out: SecretWriter,
    lines: usize,
}

impl Notes {
    fn paragraph(&mut self, text: &str) {
        if !text.is_empty() {
            if !self.out.is_empty() {
                self.out.push_str("\n\n");
            }
            self.out.push_str(text);
        }
    }

    fn line(&mut self, label: &str, value: &str) {
        if value.is_empty() {
            return;
        }
        if !self.out.is_empty() {
            self.out.push_str(if self.lines == 0 { "\n\n" } else { "\n" });
        }
        self.lines += 1;
        self.out.push_str(label);
        self.out.push_str(" : ");
        self.out.push_str(value);
    }

    fn hex(&mut self, label: &str, bytes: &SecretBytes) {
        let mut hex = SecretWriter::default();
        for byte in bytes.expose() {
            hex.push_str(&format!("{byte:02x}"));
        }
        self.line(label, hex.into_secret().expose());
    }
}

pub(crate) fn flatten(item: &Item) -> Flat<'_> {
    let mut notes = Notes { out: SecretWriter::default(), lines: 0 };
    let mut flat = Flat {
        url: "",
        username: "",
        password: SecretString::default(),
        otp: None,
        notes: SecretString::default(),
        flattened: false,
    };
    if let Payload::SecureNote(note) = &item.payload {
        notes.paragraph(note.content.expose());
    }
    notes.paragraph(item.notes.expose());

    match &item.payload {
        Payload::Login(login) => {
            flat.username = &login.username;
            flat.password = login.password.clone();
            flat.otp = login.otp.as_ref();
            flat.url = login.urls.first().map_or("", String::as_str);
            for url in login.urls.iter().skip(1) {
                notes.line("Site", url);
            }
        }
        Payload::SecureNote(_) => {}
        Payload::ApiSecret(api) => {
            flat.username = &api.name;
            flat.password = api.value.clone();
            notes.line("Service", &api.service);
            notes.line("Environnement", &api.environment);
            if let Some(days) = api.rotate_every_days {
                notes.line("À renouveler tous les (jours)", &days.to_string());
            }
            if let Some(at) = api.rotated_at {
                notes.line("Dernier renouvellement", &format_iso8601(at));
            }
            if let Some(project) = api.project {
                notes.line("Projet KeyForge", &project.to_string());
            }
        }
        Payload::SshKey(key) => {
            flat.password = key.passphrase.clone();
            notes.line("Algorithme", &key.algorithm);
            notes.line("Empreinte", &key.fingerprint);
            notes.line("Clé publique", &key.public_key);
            notes.line("Clé privée", key.private_key.expose());
        }
        Payload::Certificate(certificate) => {
            notes.line("Sujet", &certificate.subject);
            notes.line("Émetteur", &certificate.issuer);
            notes.line("Empreinte", &certificate.fingerprint);
            notes.line("Certificat", &certificate.pem);
            notes.line("Clé privée", certificate.private_key.expose());
        }
        Payload::Otp(otp) => flat.otp = Some(&otp.uri),
        Payload::Recovery(recovery) => {
            notes.line("Service", &recovery.service);
            for code in &recovery.codes {
                let label =
                    if code.used_at.is_some() { "Code de secours (utilisé)" } else { "Code de secours" };
                notes.line(label, code.code.expose());
            }
        }
        Payload::Identity(identity) => notes.line("Identité KeyForge", &identity.identity.to_string()),
        Payload::Document(document) => {
            // Les octets du fichier ne sont pas dans l'entrée : seule sa trace peut suivre.
            notes.line("Document (non inclus)", &document.file_name);
        }
        Payload::Payment(payment) => {
            flat.username = &payment.holder;
            notes.line("Numéro de carte", payment.number.expose());
            if payment.expiry_month != 0 || payment.expiry_year != 0 {
                notes.line("Expiration", &format!("{:02}/{:04}", payment.expiry_month, payment.expiry_year));
            }
            notes.line("Cryptogramme", payment.security_code.expose());
            notes.line("Code de la carte", payment.pin.expose());
        }
        Payload::Passkey(passkey) => {
            flat.url = &passkey.relying_party;
            flat.username = &passkey.username;
            notes.hex("Passkey, utilisateur", &passkey.user_handle);
            notes.line("Passkey, identifiant", &keyforge_crypto::hex(&passkey.credential_id));
            notes.hex("Passkey, clé privée", &passkey.private_key);
        }
    }

    for field in &item.fields {
        notes.line(&field.label, field.value.expose());
    }
    notes.line("Dossier", &item.folder);
    notes.line("Étiquettes", &item.tags.join(", "));
    if let Some(at) = item.expires_at {
        notes.line("Échéance", &format_iso8601(at));
    }
    flat.flattened = notes.lines > 0;
    flat.notes = notes.out.into_secret();
    flat
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{ApiSecret, CustomField, Id, Millis, Passkey, Payment, SecureNote, SshKey};
    use keyforge_testkit::login;

    #[test]
    fn identifiant_simple_sans_changement() {
        let mut item = login(Id::random(), "A", "moi", "p", "a.fr");
        item.notes = "note".into();
        let flat = flatten(&item);
        assert_eq!((flat.url, flat.username, flat.password.expose()), ("a.fr", "moi", "p"));
        assert_eq!(flat.notes.expose(), "note");
        assert!(!flat.flattened);
    }

    #[test]
    fn rien_ne_manque() {
        let mut item = login(Id::random(), "A", "moi", "p", "a.fr");
        if let Payload::Login(login) = &mut item.payload {
            login.urls.push("b.fr".into());
        }
        item.notes = "note".into();
        item.fields = vec![CustomField { label: "PIN".into(), value: "1234".into(), hidden: true }];
        item.tags = vec!["x".into(), "y".into()];
        item.folder = "Travail".into();
        item.expires_at = Some(Millis(0));
        let flat = flatten(&item);
        assert!(flat.flattened);
        assert_eq!(
            flat.notes.expose(),
            "note\n\nSite : b.fr\nPIN : 1234\nDossier : Travail\nÉtiquettes : x, y\nÉchéance : 1970-01-01T00:00:00Z"
        );
    }

    #[test]
    fn autres_types() {
        let notes = |payload: Payload| {
            let mut item = Item::new(Id::random(), "x", payload, Millis(0));
            item.notes = "n".into();
            flatten(&item).notes.expose().to_owned()
        };
        assert_eq!(notes(Payload::SecureNote(SecureNote { content: "c".into() })), "c\n\nn");
        let card =
            Payment { number: "4242".into(), expiry_month: 3, expiry_year: 2030, ..Payment::default() };
        assert_eq!(notes(Payload::Payment(card)), "n\n\nNuméro de carte : 4242\nExpiration : 03/2030");
        let key = SshKey { private_key: "-----BEGIN".into(), ..SshKey::default() };
        assert_eq!(notes(Payload::SshKey(key)), "n\n\nClé privée : -----BEGIN");
        let project = Id::random();
        let api = ApiSecret { project: Some(project), rotated_at: Some(Millis(0)), ..ApiSecret::default() };
        assert_eq!(
            notes(Payload::ApiSecret(api)),
            format!("n\n\nDernier renouvellement : 1970-01-01T00:00:00Z\nProjet KeyForge : {project}")
        );
        let passkey = Passkey { private_key: SecretBytes::new(vec![0xab; 2]), ..Passkey::default() };
        assert_eq!(notes(Payload::Passkey(passkey)), "n\n\nPasskey, clé privée : abab");
    }
}
