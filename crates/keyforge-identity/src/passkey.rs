//! Les passkeys : KeyForge comme fournisseur d'identifiants WebAuthn (niveau 2), en ES256.
//!
//! Le système (iOS) parle au site et calcule `clientDataHash` ; cette crate fabrique la paire
//! de clés, les données d'authentificateur et les signatures.
//!
//! **Sauvegarde.** Une sauvegarde `.keyforge` contient les passkeys et se restaure sur un autre
//! appareil, et la synchronisation, si elle est active, les y porte ; WebAuthn compte l'export et
//! l'import manuels comme une sauvegarde. Le drapeau BE (« peut être sauvegardée ») est donc toujours
//! à 1 : annoncer une clé liée à cet appareil serait faux, et un site s'en servirait pour lui
//! accorder plus de confiance. Il n'est pas réglable : un site refuse qu'il change entre la
//! création et une connexion.
//!
//! **Compteur.** Toujours 0 (« non pris en charge ») : une sauvegarde restaurée le ferait
//! reculer, et le site croirait à un clonage.

use crate::cbor::Value;
use crate::{IdentityError, Result};
use keyforge_crypto::{Random, random_bytes, sha256};
use keyforge_domain::{Limits, Passkey, SecretBytes};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::Generate;
use zeroize::Zeroizing;

/// L'identifiant de modèle de KeyForge (`1def3b62-b498-449b-a890-af6fb830bcaf`) : un UUID
/// tiré une fois pour toutes, le même pour tous les utilisateurs (il ne trace personne).
pub const AAGUID: [u8; 16] =
    [0x1d, 0xef, 0x3b, 0x62, 0xb4, 0x98, 0x44, 0x9b, 0xa8, 0x90, 0xaf, 0x6f, 0xb8, 0x30, 0xbc, 0xaf];

/// L'identifiant COSE d'ES256 (ECDSA P-256, SHA-256).
pub const ES256: i64 = -7;

/// La taille d'un identifiant de passkey créé par KeyForge.
pub const CREDENTIAL_ID_LEN: usize = 32;

/// WebAuthn limite l'identifiant d'utilisateur à 64 octets.
const MAX_USER_HANDLE: usize = 64;

/// Ce que l'authentificateur affirme au site. Tout est faux par défaut : n'affirmer que ce
/// qui a eu lieu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Flags {
    /// UP : la personne était là (elle a fait un geste).
    pub user_present: bool,
    /// UV : elle a été vérifiée (Face ID, Touch ID, code).
    pub user_verified: bool,
    /// BS : la passkey est dans une sauvegarde en ce moment. Peut changer d'une connexion à
    /// l'autre.
    pub backed_up: bool,
}

impl Flags {
    /// Présente et vérifiée, passkey pas encore sauvegardée.
    pub const VERIFIED: Flags = Flags { user_present: true, user_verified: true, backed_up: false };

    /// BE : toujours, voir le module.
    const BACKUP_ELIGIBLE: u8 = 0x08;
    const ATTESTED: u8 = 0x40;

    fn byte(self) -> u8 {
        Self::BACKUP_ELIGIBLE
            | u8::from(self.user_present)
            | u8::from(self.user_verified) << 2
            | u8::from(self.backed_up) << 4
    }
}

/// Ce qu'un site demande pour créer une passkey.
#[derive(Clone, Copy, Debug)]
pub struct NewPasskey<'a> {
    /// Le site (`rp.id`), tel que transmis par le système.
    pub relying_party: &'a str,
    /// Le nom d'utilisateur affiché.
    pub username: &'a str,
    /// L'identifiant d'utilisateur choisi par le site (1 à 64 octets).
    pub user_handle: &'a [u8],
    /// Les algorithmes COSE que le site accepte. Vide : le site n'a rien précisé, ce que
    /// WebAuthn entend comme ES256 ou RS256.
    pub algorithms: &'a [i64],
}

/// Une passkey créée, et la réponse au site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    /// La passkey, à enregistrer **avant** de répondre : sinon le site aurait un compte que
    /// personne ne peut ouvrir.
    pub passkey: Passkey,
    /// Les données d'authentificateur (aussi contenues dans l'attestation).
    pub authenticator_data: Vec<u8>,
    /// L'objet d'attestation CBOR, de format `none`.
    pub attestation_object: Vec<u8>,
}

/// La réponse à une demande de connexion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assertion {
    /// L'identifiant de la passkey.
    pub credential_id: Vec<u8>,
    /// L'identifiant d'utilisateur du site.
    pub user_handle: SecretBytes,
    /// Les données d'authentificateur.
    pub authenticator_data: Vec<u8>,
    /// La signature ECDSA, en DER, de `authenticator_data ‖ client_data_hash`.
    pub signature: Vec<u8>,
}

/// Crée une passkey ES256 et l'attestation `none` à rendre au site.
pub fn register(
    request: &NewPasskey<'_>,
    flags: Flags,
    rng: &mut (impl Random + ?Sized),
) -> Result<Registration> {
    if !request.algorithms.is_empty() && !request.algorithms.contains(&ES256) {
        return Err(IdentityError::UnsupportedAlgorithm("ce site n'accepte pas ES256"));
    }
    check_relying_party(request.relying_party)?;
    if request.username.len() > Limits::NAME {
        return Err(IdentityError::InvalidInput("nom d'utilisateur"));
    }
    if !(1..=MAX_USER_HANDLE).contains(&request.user_handle.len()) {
        return Err(IdentityError::InvalidInput("identifiant d'utilisateur"));
    }
    let credential_id: [u8; CREDENTIAL_ID_LEN] = random_bytes(rng);
    let key = SigningKey::generate_from_rng(rng);
    let private_key = SecretBytes::from(Zeroizing::new(key.to_bytes()).as_slice());

    let mut data = authenticator_data(request.relying_party, flags.byte() | Flags::ATTESTED);
    data.extend_from_slice(&AAGUID);
    data.extend_from_slice(&(CREDENTIAL_ID_LEN as u16).to_be_bytes());
    data.extend_from_slice(&credential_id);
    data.extend_from_slice(&cose_key(&key)?);

    let attestation_object = Value::Map(vec![
        (Value::Text("fmt"), Value::Text("none")),
        (Value::Text("attStmt"), Value::Map(Vec::new())),
        (Value::Text("authData"), Value::Bytes(data.clone())),
    ])
    .encode();
    Ok(Registration {
        passkey: Passkey {
            relying_party: request.relying_party.to_owned(),
            username: request.username.to_owned(),
            user_handle: SecretBytes::from(request.user_handle),
            credential_id: credential_id.to_vec(),
            private_key,
        },
        authenticator_data: data,
        attestation_object,
    })
}

/// Répond à une demande de connexion de `relying_party`.
///
/// Le site doit être exactement celui de la passkey : c'est ce qui rend l'hameçonnage
/// impossible. Si la demande liste des passkeys acceptées, c'est à l'appelant d'en choisir
/// une.
pub fn assert(
    passkey: &Passkey,
    relying_party: &str,
    client_data_hash: &[u8; 32],
    flags: Flags,
) -> Result<Assertion> {
    if passkey.relying_party != relying_party {
        return Err(IdentityError::WrongRelyingParty);
    }
    check_relying_party(relying_party)?;
    let key = signing_key(passkey)?;
    let authenticator_data = authenticator_data(relying_party, flags.byte());
    let signature: Signature = key
        .try_sign(&[authenticator_data.as_slice(), client_data_hash].concat())
        .map_err(|_| IdentityError::Signature)?;
    Ok(Assertion {
        credential_id: passkey.credential_id.clone(),
        user_handle: passkey.user_handle.clone(),
        authenticator_data,
        signature: signature.to_der().as_bytes().to_vec(),
    })
}

/// La clé publique d'une passkey, au format COSE (ce que le site a enregistré).
pub fn public_key(passkey: &Passkey) -> Result<Vec<u8>> {
    cose_key(&signing_key(passkey)?)
}

fn signing_key(passkey: &Passkey) -> Result<SigningKey> {
    const MALFORMED: IdentityError = IdentityError::Malformed("clé privée de la passkey");
    // `from_slice` compléterait une clé tronquée par des zéros : la taille est exigée ici.
    if passkey.private_key.len() != 32 {
        return Err(MALFORMED);
    }
    SigningKey::from_slice(passkey.private_key.expose()).map_err(|_| MALFORMED)
}

/// Un `rp.id` est un nom de domaine en ASCII. Il n'est ni corrigé ni mis en minuscules : le
/// site compare une empreinte de ses octets exacts.
fn check_relying_party(relying_party: &str) -> Result<()> {
    let plain = relying_party.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if relying_party.is_empty() || relying_party.len() > 253 || !plain {
        return Err(IdentityError::InvalidInput("site de la passkey"));
    }
    Ok(())
}

/// `rpIdHash (32) ‖ drapeaux (1) ‖ compteur (4)`.
fn authenticator_data(relying_party: &str, flags: u8) -> Vec<u8> {
    let mut data = sha256(relying_party.as_bytes()).to_vec();
    data.push(flags);
    data.extend_from_slice(&0u32.to_be_bytes());
    data
}

/// `{1: 2 (EC2), 3: -7 (ES256), -1: 1 (P-256), -2: x, -3: y}` (RFC 9053, §7.1.1).
fn cose_key(key: &SigningKey) -> Result<Vec<u8>> {
    let point = key.verifying_key().to_sec1_point(false);
    let (Some(x), Some(y)) = (point.x(), point.y()) else {
        return Err(IdentityError::Malformed("clé publique de la passkey"));
    };
    Ok(Value::Map(vec![
        (Value::Int(1), Value::Int(2)),
        (Value::Int(3), Value::Int(ES256)),
        (Value::Int(-1), Value::Int(1)),
        (Value::Int(-2), Value::Bytes(x.to_vec())),
        (Value::Int(-3), Value::Bytes(y.to_vec())),
    ])
    .encode())
}
