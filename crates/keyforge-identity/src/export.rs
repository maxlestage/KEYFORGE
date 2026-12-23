//! La partie publique d'une identité, à partager. Aucune fonction d'ici ne reçoit de clé
//! privée : rien de secret ne peut en sortir.

use crate::armor::{pem, printable};
use crate::{Result, brocolis, pair, signing, ssh};
use keyforge_domain::{Identity, IdentityStatus, IdentityType, Limits};

/// La clé publique seule, dans le format que les outils attendent :
///
/// - Brocolis : le paquet en base64 (à coller comme contact) ;
/// - SSH : la ligne `authorized_keys` ;
/// - signature : `[[KEYFORGE-PUB:v1:…]]` ([`signing::parse_public_key`]) ;
/// - certificat : PEM.
pub fn public_payload(identity: &Identity) -> Result<String> {
    match identity.identity_type {
        IdentityType::Brocolis => brocolis::public_bundle(identity),
        IdentityType::Ssh => ssh::public_line(identity),
        IdentityType::Signing => signing::encode_public_key(identity),
        IdentityType::Certificate => {
            Ok(pem("CERTIFICATE", &pair::public_key(identity)?.bytes).trim_end().to_owned())
        }
    }
}

/// Un texte lisible à partager : le nom, le type, l'empreinte à comparer par un autre canal,
/// et la clé publique. Une identité qui ne doit plus servir le dit en premier ; la raison
/// d'une révocation n'est pas divulguée.
pub fn share_text(identity: &Identity) -> Result<String> {
    let kind = match identity.identity_type {
        IdentityType::Brocolis => "Identité Brocolis (post-quantique)",
        IdentityType::Ssh => "Clé SSH",
        IdentityType::Signing => "Clé de signature Ed25519",
        IdentityType::Certificate => "Certificat X.509",
    };
    let warning = match identity.status {
        IdentityStatus::Active => "",
        IdentityStatus::Rotated { .. } => "REMPLACÉE : ne plus utiliser cette clé.\n",
        IdentityStatus::Revoked { .. } => "RÉVOQUÉE : ne plus utiliser cette clé.\n",
    };
    Ok(format!(
        "{warning}{kind} : {}\nEmpreinte : {}\n\n{}\n",
        printable(&identity.name, Limits::NAME),
        printable(&identity.fingerprint, Limits::NAME),
        public_payload(identity)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::revoke;
    use crate::ssh::{SshAlgorithm, SshPublicKey};
    use keyforge_testkit::{NOW, deterministic};

    #[test]
    fn chaque_type_se_relit() {
        let rng = &mut deterministic("export");
        let device = brocolis::create("iPhone", NOW, rng).unwrap().identity;
        let bundle = brocolis_proto::KeyBundle::from_base64(&public_payload(&device).unwrap()).unwrap();
        assert_eq!(bundle.identity.fingerprint(), device.fingerprint);

        let signer = signing::create("Moi", NOW, rng).unwrap().identity;
        let text = share_text(&signer).unwrap();
        assert_eq!(signing::parse_public_key(&text).unwrap().fingerprint, signer.fingerprint);

        for algorithm in [SshAlgorithm::Ed25519, SshAlgorithm::P256] {
            let key = ssh::create("serveur", algorithm, NOW, rng).unwrap().identity;
            let line = SshPublicKey::parse(&public_payload(&key).unwrap()).unwrap();
            assert_eq!((line.fingerprint, line.comment), (key.fingerprint, "serveur".into()));
        }
    }

    #[test]
    fn texte_partageable() {
        let new = signing::create("Moi\nEmpreinte : FAUX", NOW, &mut deterministic("t")).unwrap();
        let text = share_text(&new.identity).unwrap();
        assert_eq!(text.matches("\nEmpreinte : ").count(), 1);
        assert!(text.starts_with("Clé de signature Ed25519 : Moi"));
        let revoked = revoke(&new.identity, "raison privée", NOW).unwrap();
        let text = share_text(&revoked).unwrap();
        assert!(text.starts_with("RÉVOQUÉE"));
        assert!(!text.contains("raison privée"));
    }
}
