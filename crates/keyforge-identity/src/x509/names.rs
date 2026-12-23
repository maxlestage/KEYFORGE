//! Les noms d'un certificat, pour l'affichage.

use crate::armor::printable;
use crate::{IdentityError, Result};
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use der::asn1::Any;
use der::oid::AssociatedOid;
use der::{Decode, Tag, Tagged};
use keyforge_crypto::hex;
use keyforge_domain::Limits;
use x509_cert::ext::Extension;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, SubjectAltName};
use x509_cert::name::Name;

/// Ce que le domaine accepte pour un sujet ou un émetteur.
const MAX_NAME: usize = 8 * Limits::NAME;

/// Un nom alternatif d'un certificat.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AlternativeName {
    /// Un nom de domaine, parfois avec un joker (`*.example.org`).
    Dns(String),
    /// Une adresse IP.
    Ip(IpAddr),
    /// Une adresse électronique.
    Email(String),
    /// Une adresse (`https://…`, `spiffe://…`).
    Uri(String),
    /// Un nom d'un autre type, que KeyForge ne montre pas.
    Other,
}

/// Un nom à la façon de la RFC 4514 (`CN=example.org, O=Exemple, C=FR`) : le plus précis
/// d'abord, les séparateurs échappés. Un attribut inconnu garde son numéro.
pub(super) fn display(name: &Name) -> String {
    let mut out = String::new();
    let mut parts: Vec<_> = name.iter_rdn().collect();
    parts.reverse();
    for (i, rdn) in parts.into_iter().enumerate() {
        for (j, attribute) in rdn.iter().enumerate() {
            out.push_str(match (i, j) {
                (0, 0) => "",
                (_, 0) => ", ",
                _ => " + ",
            });
            let oid = attribute.oid.to_string();
            out.push_str(short_name(&oid).unwrap_or(&oid));
            out.push('=');
            match text(&attribute.value) {
                Some(value) => escape(&value, &mut out),
                None => {
                    out.push('#');
                    out.push_str(&hex(attribute.value.value()));
                }
            }
        }
        if out.len() > MAX_NAME {
            break;
        }
    }
    printable(&out, MAX_NAME)
}

fn short_name(oid: &str) -> Option<&'static str> {
    Some(match oid {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "SERIALNUMBER",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.9" => "STREET",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "T",
        "2.5.4.42" => "GN",
        "0.9.2342.19200300.100.1.1" => "UID",
        "0.9.2342.19200300.100.1.25" => "DC",
        "1.2.840.113549.1.9.1" => "E",
        _ => return None,
    })
}

/// Le texte d'un attribut, selon son type ASN.1.
fn text(value: &Any) -> Option<String> {
    let bytes = value.value();
    match value.tag() {
        Tag::Utf8String | Tag::PrintableString | Tag::Ia5String | Tag::NumericString | Tag::VisibleString => {
            core::str::from_utf8(bytes).ok().map(str::to_owned)
        }
        // En théorie T.61, en pratique toujours du Latin-1.
        Tag::TeletexString => Some(bytes.iter().map(|&b| char::from(b)).collect()),
        Tag::BmpString => {
            let (units, rest) = bytes.as_chunks::<2>();
            if !rest.is_empty() {
                return None;
            }
            char::decode_utf16(units.iter().map(|&unit| u16::from_be_bytes(unit)))
                .collect::<core::result::Result<_, _>>()
                .ok()
        }
        _ => None,
    }
}

/// Sans cela, un sujet « a, O=Banque » passerait pour deux champs.
fn escape(value: &str, out: &mut String) {
    for c in value.chars() {
        if matches!(c, ',' | '+' | '"' | '\\' | '<' | '>' | ';' | '=') {
            out.push('\\');
        }
        out.push(c);
    }
}

/// Les noms alternatifs. Une extension illisible est une erreur : la taire ferait croire
/// que le certificat ne couvre aucun nom.
pub(super) fn alternative_names(extensions: &[Extension]) -> Result<Vec<AlternativeName>> {
    const MALFORMED: IdentityError = IdentityError::Malformed("noms alternatifs du certificat");
    let Some(SubjectAltName(names)) = extension(extensions).map_err(|_| MALFORMED)? else {
        return Ok(Vec::new());
    };
    let shown = |text: &str| printable(text, Limits::NAME);
    names
        .iter()
        .map(|name| {
            Ok(match name {
                GeneralName::DnsName(dns) => AlternativeName::Dns(shown(dns.as_str())),
                GeneralName::Rfc822Name(email) => AlternativeName::Email(shown(email.as_str())),
                GeneralName::UniformResourceIdentifier(uri) => AlternativeName::Uri(shown(uri.as_str())),
                GeneralName::IpAddress(address) => {
                    let bytes = address.as_bytes();
                    let v4 = <[u8; 4]>::try_from(bytes).map(|b| IpAddr::V4(Ipv4Addr::from(b)));
                    let v6 = <[u8; 16]>::try_from(bytes).map(|b| IpAddr::V6(Ipv6Addr::from(b)));
                    AlternativeName::Ip(v4.or(v6).map_err(|_| MALFORMED)?)
                }
                _ => AlternativeName::Other,
            })
        })
        .collect()
}

/// Vrai si le certificat se dit autorité.
pub(super) fn is_authority(extensions: &[Extension]) -> Result<bool> {
    extension::<BasicConstraints>(extensions)
        .map(|found| found.is_some_and(|c| c.ca))
        .map_err(|_| IdentityError::Malformed("contraintes du certificat"))
}

/// L'extension de type `T`, si elle est là une seule fois (RFC 5280, §4.2).
fn extension<'a, T: Decode<'a, Error = der::Error> + AssociatedOid>(
    extensions: &'a [Extension],
) -> der::Result<Option<T>> {
    let mut found = extensions.iter().filter(|e| e.extn_id == T::OID);
    let Some(first) = found.next() else { return Ok(None) };
    if found.next().is_some() {
        return Err(der::ErrorKind::Failed.into());
    }
    T::from_der(first.extn_value.as_bytes()).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use der::Encode;
    use der::asn1::OctetString;

    fn any(tag: Tag, bytes: &[u8]) -> Any {
        Any::new(tag, bytes).unwrap()
    }

    #[test]
    fn textes_selon_leur_type() {
        assert_eq!(text(&any(Tag::Utf8String, "é".as_bytes())).as_deref(), Some("é"));
        assert_eq!(text(&any(Tag::TeletexString, &[0xE9])).as_deref(), Some("é"));
        assert_eq!(text(&any(Tag::BmpString, &[0, 0xE9, 0xD8, 0x3E, 0xDD, 0x66])).as_deref(), Some("é🥦"));
        assert_eq!(text(&any(Tag::BmpString, &[0])), None);
        assert_eq!(text(&any(Tag::BmpString, &[0xD8, 0])), None);
        assert_eq!(text(&any(Tag::Utf8String, &[0xFF])), None);
        assert_eq!(text(&any(Tag::Integer, &[1])), None);
    }

    #[test]
    fn separateurs_echappes() {
        let mut out = String::new();
        escape("a, O=Banque + \\", &mut out);
        assert_eq!(out, "a\\, O\\=Banque \\+ \\\\");
    }

    #[test]
    fn noms_alternatifs_mal_formes() {
        let san = |der: &[u8]| Extension {
            extn_id: SubjectAltName::OID,
            critical: false,
            extn_value: OctetString::new(der).unwrap(),
        };
        let ip = |bytes: &[u8]| {
            san(&SubjectAltName(vec![GeneralName::IpAddress(OctetString::new(bytes).unwrap())])
                .to_der()
                .unwrap())
        };
        assert_eq!(
            alternative_names(&[ip(&[192, 0, 2, 1])]).unwrap(),
            [AlternativeName::Ip([192, 0, 2, 1].into())]
        );
        assert!(alternative_names(&[ip(&[1, 2, 3])]).is_err());
        assert!(alternative_names(&[san(b"\x30\x05abc")]).is_err());
        assert!(alternative_names(&[ip(&[1; 4]), ip(&[1; 4])]).is_err());
        assert!(alternative_names(&[]).unwrap().is_empty());
    }
}
