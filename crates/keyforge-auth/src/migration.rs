//! Les exports de Google Authenticator : `otpauth-migration://offline?data=…`, un message
//! protobuf en base64. Un export de plus de dix comptes est réparti sur plusieurs QR codes,
//! chacun lisible seul.

use crate::protobuf::Fields;
use crate::uri::{has_scheme, parameter, split, strip_scheme};
use crate::{Algorithm, AuthError, CodeFormat, Otp, OtpKind, Result};
use data_encoding::BASE64_NOPAD;
use keyforge_domain::{Limits, SecretBytes};
use percent_encoding::percent_decode_str;
use zeroize::Zeroizing;

const SCHEME: &str = "otpauth-migration://";
/// Un QR code porte moins de 3 Kio, soit une dizaine de comptes : cette borne est large.
const MAX_ENTRIES: usize = 256;

/// Le contenu d'un QR code d'export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    /// Les comptes lus, dans l'ordre.
    pub entries: Vec<Otp>,
    /// Les comptes que KeyForge ne peut pas reprendre, à montrer à l'utilisateur.
    pub skipped: Vec<SkippedEntry>,
    /// Le numéro de l'export, commun à tous ses QR codes.
    pub batch_id: i32,
    /// Le rang de ce QR code, à partir de 0.
    pub batch_index: u32,
    /// Le nombre de QR codes de l'export (au moins 1).
    pub batch_size: u32,
}

/// Un compte écarté.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedEntry {
    /// L'émetteur écrit dans l'export.
    pub issuer: String,
    /// Le compte écrit dans l'export.
    pub account: String,
    /// Pourquoi.
    pub reason: AuthError,
}

/// Vrai si le texte est un export de Google Authenticator.
pub fn is_migration(text: &str) -> bool {
    has_scheme(text.trim(), SCHEME)
}

/// Lit un QR code d'export. Un compte non pris en charge (MD5…) est écarté avec sa raison ;
/// un message mal formé est refusé en entier.
pub fn parse_migration(text: &str) -> Result<Migration> {
    let text = text.trim();
    if text.len() > Limits::SECRET {
        return Err(AuthError::TooLarge);
    }
    let (host, _, query) = split(strip_scheme(text, SCHEME).ok_or(AuthError::Format)?);
    if !host.eq_ignore_ascii_case("offline") {
        return Err(AuthError::Format);
    }
    let payload = decode_data(parameter(query, "data").ok_or(AuthError::Migration)?)?;

    let mut migration =
        Migration { entries: Vec::new(), skipped: Vec::new(), batch_id: 0, batch_index: 0, batch_size: 1 };
    let mut fields = Fields::new(&payload);
    while let Some((number, value)) = fields.next()? {
        match number {
            1 => {
                if migration.entries.len() + migration.skipped.len() >= MAX_ENTRIES {
                    return Err(AuthError::TooLarge);
                }
                let raw = Parameters::read(value.bytes()?)?;
                match raw.build() {
                    Ok(otp) => migration.entries.push(otp),
                    Err(reason) => migration.skipped.push(raw.skipped(reason)),
                }
            }
            // La version (champ 2) n'est pas contrôlée : les champs utiles n'ont jamais
            // changé de sens, et ceux qu'une version ajoute sont ignorés.
            3 => migration.batch_size = int32(value.varint()?)?.max(1),
            4 => migration.batch_index = int32(value.varint()?)?,
            // Un int32 négatif s'écrit sur 64 bits : seuls les 32 bits de poids faible portent.
            5 => migration.batch_id = value.varint()? as i32,
            _ => {}
        }
    }
    if migration.batch_index >= migration.batch_size {
        return Err(AuthError::Migration);
    }
    Ok(migration)
}

fn int32(value: u64) -> Result<u32> {
    i32::try_from(value).ok().and_then(|v| u32::try_from(v).ok()).ok_or(AuthError::Migration)
}

/// Le base64 du lien. Un `+` relu comme une espace, l'alphabet « url » et le remplissage
/// absent sont acceptés : tout dépend de l'app qui a lu le QR code.
fn decode_data(encoded: &str) -> Result<Zeroizing<Vec<u8>>> {
    let mut text = Zeroizing::new(Vec::with_capacity(encoded.len()));
    text.extend(percent_decode_str(encoded).map(|byte| match byte {
        b' ' | b'-' => b'+',
        b'_' => b'/',
        other => other,
    }));
    while text.last() == Some(&b'=') {
        text.pop();
    }
    BASE64_NOPAD.decode(&text).map(Zeroizing::new).map_err(|_| AuthError::Migration)
}

/// Les champs d'un compte, tels qu'écrits (0 : non précisé).
#[derive(Default)]
struct Parameters<'a> {
    secret: &'a [u8],
    name: &'a str,
    issuer: &'a str,
    algorithm: u64,
    digits: u64,
    kind: u64,
    counter: u64,
}

impl<'a> Parameters<'a> {
    fn read(message: &'a [u8]) -> Result<Self> {
        let mut out = Self::default();
        let mut fields = Fields::new(message);
        while let Some((number, value)) = fields.next()? {
            match number {
                1 => out.secret = value.bytes()?,
                2 => out.name = value.text()?,
                3 => out.issuer = value.text()?,
                4 => out.algorithm = value.varint()?,
                5 => out.digits = value.varint()?,
                6 => out.kind = value.varint()?,
                7 => out.counter = value.varint()?,
                _ => {}
            }
        }
        Ok(out)
    }

    /// Le nom est écrit « Émetteur:compte » ou « compte ».
    fn names(&self) -> (&'a str, &'a str) {
        let prefix = self.name.strip_prefix(self.issuer).and_then(|rest| rest.strip_prefix(':'));
        match (prefix, self.name.split_once(':')) {
            (Some(account), _) if !self.issuer.is_empty() => (self.issuer, account),
            (_, Some((issuer, account))) if self.issuer.is_empty() => (issuer, account),
            _ => (self.issuer, self.name),
        }
    }

    fn build(&self) -> Result<Otp> {
        let algorithm = match self.algorithm {
            0 | 1 => Algorithm::Sha1,
            2 => Algorithm::Sha256,
            3 => Algorithm::Sha512,
            _ => return Err(AuthError::UnsupportedAlgorithm),
        };
        let digits = match self.digits {
            0 | 1 => 6,
            2 => 8,
            _ => return Err(AuthError::InvalidParameter("nombre de chiffres")),
        };
        let kind = match self.kind {
            1 if i64::try_from(self.counter).is_err() => {
                return Err(AuthError::InvalidParameter("compteur"));
            }
            1 => OtpKind::Hotp { counter: self.counter },
            0 | 2 => OtpKind::Totp { period: 30 },
            _ => return Err(AuthError::InvalidParameter("type")),
        };
        let (issuer, account) = self.names();
        let format = CodeFormat::Decimal { digits };
        Otp::new(SecretBytes::from(self.secret), algorithm, format, kind, issuer, account)
    }

    fn skipped(&self, reason: AuthError) -> SkippedEntry {
        let (issuer, account) = self.names();
        // Un nom démesuré n'a pas à revenir jusqu'à l'écran.
        let short = |text: &str| text.trim().chars().take(128).collect();
        SkippedEntry { issuer: short(issuer), account: short(account), reason }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data_encoding::BASE64;
    use proptest::prelude::*;

    /// Un écrivain protobuf, pour fabriquer les exports.
    #[derive(Default)]
    struct Writer(Vec<u8>);

    impl Writer {
        fn raw(&mut self, mut value: u64) {
            while value > 0x7f {
                self.0.push((value & 0x7f) as u8 | 0x80);
                value >>= 7;
            }
            self.0.push(value as u8);
        }

        fn int(mut self, field: u64, value: u64) -> Self {
            self.raw(field << 3);
            self.raw(value);
            self
        }

        fn bytes(mut self, field: u64, value: &[u8]) -> Self {
            self.raw(field << 3 | 2);
            self.raw(value.len() as u64);
            self.0.extend_from_slice(value);
            self
        }
    }

    fn link(payload: &[u8]) -> String {
        let data = BASE64.encode(payload).replace('+', "%2B").replace('/', "%2F").replace('=', "%3D");
        format!("otpauth-migration://offline?data={data}")
    }

    fn entry(name: &str, issuer: &str) -> Writer {
        Writer::default()
            .bytes(1, b"Hello!\xde\xad\xbe\xef")
            .bytes(2, name.as_bytes())
            .bytes(3, issuer.as_bytes())
    }

    /// L'exemple qui circule dans toutes les descriptions du format.
    #[test]
    fn exemple_connu() {
        let link = "otpauth-migration://offline?data=CjEKCkhlbGxvId6tvu8SGEV4YW1wbGU6YWxpY2VAZ29vZ2xlLmNvbRoHRXhhbXBsZTAC";
        assert!(is_migration(link));
        assert!(!is_migration("otpauth://totp/x?secret=JBSWY3DP"));
        let migration = parse_migration(link).unwrap();
        let expected =
            Otp::parse("otpauth://totp/Example:alice@google.com?secret=JBSWY3DPEHPK3PXP&issuer=Example")
                .unwrap();
        assert_eq!(migration.entries, [expected]);
        assert!(migration.skipped.is_empty());
        assert_eq!((migration.batch_index, migration.batch_size), (0, 1));
    }

    #[test]
    fn export_complet() {
        let payload = Writer::default()
            .bytes(1, &entry("GitHub:moi", "GitHub").int(4, 1).int(5, 1).int(6, 2).0)
            .bytes(1, &entry("compteur", "").int(4, 2).int(5, 2).int(6, 1).int(7, 41).0)
            .bytes(1, &entry("Seul:compte", "").int(4, 3).bytes(8, b"identifiant").0)
            .bytes(1, &entry("vieux", "MD5 & Fils").int(4, 4).0)
            .bytes(1, &Writer::default().bytes(2, b"sans secret").0)
            .bytes(1, &entry("negatif", "").int(6, 1).int(7, u64::MAX).0)
            .int(2, 2)
            .int(3, 3)
            .int(4, 1)
            .int(5, -7i64 as u64)
            .int(99, 1)
            .0;
        let migration = parse_migration(&link(&payload)).unwrap();
        let [github, counter, alone] = migration.entries.as_slice() else { panic!("trois comptes") };
        assert_eq!((github.issuer(), github.account()), ("GitHub", "moi"));
        assert_eq!(github.format(), CodeFormat::Decimal { digits: 6 });
        assert_eq!(counter.kind(), OtpKind::Hotp { counter: 41 });
        assert_eq!(counter.format(), CodeFormat::Decimal { digits: 8 });
        assert_eq!(counter.algorithm(), Algorithm::Sha256);
        assert_eq!((alone.issuer(), alone.account()), ("Seul", "compte"));
        assert_eq!(alone.algorithm(), Algorithm::Sha512);
        assert_eq!(alone.kind(), OtpKind::Totp { period: 30 });
        assert_eq!(
            migration.skipped.iter().map(|s| (s.account.as_str(), s.reason)).collect::<Vec<_>>(),
            [
                ("vieux", AuthError::UnsupportedAlgorithm),
                ("sans secret", AuthError::InvalidSecret),
                ("negatif", AuthError::InvalidParameter("compteur")),
            ]
        );
        assert_eq!((migration.batch_id, migration.batch_index, migration.batch_size), (-7, 1, 3));
    }

    #[test]
    fn variantes_du_base64() {
        // Des octets qui donnent `+`, `/` et du remplissage.
        let secret = [0xfb, 0xff, 0xfe, 0xfb, 0xef, 0xbe, 0xff, 0xff];
        for name in ["a", "ab", "abc"] {
            let inner = Writer::default().bytes(1, &secret).bytes(2, name.as_bytes()).0;
            let payload = Writer::default().bytes(1, &inner).0;
            let standard = BASE64.encode(&payload);
            let head = "otpauth-migration://offline?data=";
            let expected = parse_migration(&link(&payload)).unwrap();
            assert_eq!(expected.entries[0].secret().expose(), secret);
            for data in [
                standard.clone(),
                standard.replace('+', "%20"),
                standard.replace('+', "-").replace('/', "_"),
                standard.trim_end_matches('=').to_owned(),
            ] {
                assert_eq!(parse_migration(&format!("{head}{data}")).unwrap(), expected, "{data}");
            }
        }
    }

    #[test]
    fn exports_refuses() {
        for bad in [
            "",
            "otpauth-migration://",
            "otpauth-migration://online?data=CjEK",
            "otpauth-migration://offline",
            "otpauth-migration://offline?data=",
            "otpauth-migration://offline?data=!!!!",
        ] {
            assert!(parse_migration(bad).is_err(), "{bad}");
        }
        // Rang au-delà du nombre de QR codes, taille négative, nom qui n'est pas de l'UTF-8.
        for payload in [
            Writer::default().int(3, 2).int(4, 2).0,
            Writer::default().int(3, u64::MAX).0,
            Writer::default().bytes(1, &Writer::default().bytes(2, b"\xff").0).0,
            Writer::default().int(1, 1).0,
        ] {
            assert_eq!(parse_migration(&link(&payload)), Err(AuthError::Migration));
        }
        let crowd = (0..=MAX_ENTRIES).fold(Writer::default(), |w, _| w.bytes(1, b"")).0;
        assert_eq!(parse_migration(&link(&crowd)), Err(AuthError::TooLarge));
        assert_eq!(parse_migration(&link(&vec![0; Limits::SECRET])), Err(AuthError::TooLarge));
    }

    #[test]
    fn troncatures_refusees_ou_partielles_sans_panique() {
        let payload = Writer::default().bytes(1, &entry("GitHub:moi", "GitHub").int(6, 2).0).0;
        for length in 1..payload.len() {
            assert!(parse_migration(&link(&payload[..length])).is_err(), "{length}");
        }
    }

    proptest! {
        #[test]
        fn octets_quelconques(data in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = parse_migration(&link(&data));
        }
    }
}
