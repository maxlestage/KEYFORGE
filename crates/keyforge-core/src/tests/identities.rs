use crate::testing::*;
use crate::{
    ErrorCode, NewIdentityKind, Session, SshAlgorithm, read_certificate, read_ssh_key,
    signing_key_fingerprint,
};
use keyforge_domain::{
    EventKind, Id, Identity, IdentityRef, IdentityStatus, IdentityType, Item, KeyMaterial, Millis, Payload,
    PublicKeyAlgorithm, SecretBytes, SecretString,
};
use keyforge_identity::ssh::{SshPrivateKey, SshPublicKey};
use keyforge_testkit::NOW;
use std::fs;

const LOCKED_KEY: &str = include_str!("../../../keyforge-identity/tests/fixtures/ssh/ed25519_ctr");
const RSA_KEY: &str = include_str!("../../../keyforge-identity/tests/fixtures/ssh/rsa");
const CERTIFICATE: &[u8] = include_bytes!("../../../keyforge-identity/tests/fixtures/x509/p256.pem");
const CERTIFICATE_KEY: &str = include_str!("../../../keyforge-identity/tests/fixtures/x509/p256.key");
const OTHER_KEY: &str = include_str!("../../../keyforge-identity/tests/fixtures/x509/feuille.key");

const WEEK: u64 = 7;

fn days(days: u64) -> Millis {
    NOW.plus_days(days)
}

fn last_event(session: &Session) -> (EventKind, Option<Id>) {
    let last = session.journal().last().unwrap();
    (last.kind, last.subject)
}

fn count<T: keyforge_domain::Record>(session: &Session) -> usize {
    session.engine().unwrap().ids::<T>().len()
}

#[test]
fn creer_chaque_type() {
    let mut test = session();
    for (kind, identity_type, algorithm) in [
        (NewIdentityKind::Ssh(SshAlgorithm::Ed25519), IdentityType::Ssh, PublicKeyAlgorithm::Ed25519),
        (NewIdentityKind::Ssh(SshAlgorithm::P256), IdentityType::Ssh, PublicKeyAlgorithm::P256),
        (NewIdentityKind::Signing, IdentityType::Signing, PublicKeyAlgorithm::Ed25519),
        (NewIdentityKind::Brocolis, IdentityType::Brocolis, PublicKeyAlgorithm::BrocolisBundle),
    ] {
        let id = test.session.create_identity(" iPhone ", kind, NOW).unwrap();
        let summary = test.session.identity(id).unwrap();
        assert_eq!((summary.name.as_str(), summary.identity_type), ("iPhone", identity_type));
        assert_eq!((summary.algorithm, summary.has_private_key), (Some(algorithm), true));
        assert_eq!(last_event(&test.session), (EventKind::IdentityCreated, Some(id)));
        assert!(test.session.identity_share_text(id).unwrap().contains(&summary.fingerprint));
        assert!(!test.session.identity_public_key(id).unwrap().is_empty());
    }
    assert_eq!(code(test.session.create_identity(" ", NewIdentityKind::Signing, NOW)), ErrorCode::Invalid);
    let test = test.reopen(later(1));
    assert_eq!(test.session.identities().unwrap().len(), 4);
    assert_eq!(count::<KeyMaterial>(&test.session), 4);
}

#[test]
fn importer_une_cle_ssh() {
    let mut test = session();
    let mut import = |key: &str, phrase: Option<&str>| {
        let phrase = phrase.map(SecretString::from);
        test.session.import_ssh_identity("Serveur", &key.into(), phrase.as_ref(), NOW)
    };
    assert_eq!(code(import(LOCKED_KEY, None)), ErrorCode::PassphraseRequired);
    assert_eq!(code(import(LOCKED_KEY, Some("autre"))), ErrorCode::WrongPassphrase);
    assert_eq!(code(import(RSA_KEY, None)), ErrorCode::Unsupported);
    assert_eq!(code(import("rien", None)), ErrorCode::Damaged);
    let id = import(LOCKED_KEY, Some("phrase de test")).unwrap();
    assert_eq!(code(import(LOCKED_KEY, Some("phrase de test"))), ErrorCode::AlreadyExists);

    // Rendue sous une autre phrase, c'est toujours la même clé.
    let phrase = SecretString::from("nouvelle phrase");
    let exported = test.session.export_identity_private_key(id, Some(&phrase), NOW).unwrap();
    assert_eq!(last_event(&test.session), (EventKind::Exported, Some(id)));
    assert!(SshPrivateKey::import(&exported, None).is_err());
    let key = SshPrivateKey::import(&exported, Some(&phrase)).unwrap();
    assert_eq!(key.fingerprint(), test.session.identity(id).unwrap().fingerprint);
    let line = SshPublicKey::parse(&test.session.identity_public_key(id).unwrap()).unwrap();
    assert_eq!((line.fingerprint, line.comment.as_str()), (key.fingerprint(), "Serveur"));
    let empty = SecretString::default();
    assert_eq!(
        code(test.session.export_identity_private_key(id, Some(&empty), NOW)),
        ErrorCode::WeakPassphrase
    );
}

/// Une entrée du coffre, pas une identité : l'éditeur n'a que ce que l'utilisateur a collé.
#[test]
fn remplir_une_entree_cle_ssh() {
    let locked: SecretString = LOCKED_KEY.into();
    let key = read_ssh_key(&locked, None).unwrap();
    assert_eq!((key.algorithm.as_str(), &key.private_key), ("ssh-ed25519", &locked));
    assert!(key.public_key.starts_with("ssh-ed25519 ") && key.fingerprint.starts_with("SHA256:"));
    assert!(key.passphrase.is_empty());
    assert_eq!(code(read_ssh_key(&locked, Some(&"fausse".into()))), ErrorCode::WrongPassphrase);
    let phrase = SecretString::from("phrase de test");
    assert_eq!(read_ssh_key(&locked, Some(&phrase)).unwrap().passphrase, phrase);
    // KeyForge n'ouvre pas une clé RSA, mais la range et la décrit.
    assert_eq!(read_ssh_key(&RSA_KEY.into(), None).unwrap().algorithm, "ssh-rsa");
    assert_eq!(code(read_ssh_key(&"pas une clé".into(), None)), ErrorCode::Damaged);
}

#[test]
fn remplir_une_entree_certificat() {
    let read = read_certificate(CERTIFICATE, Some(&CERTIFICATE_KEY.into())).unwrap();
    assert!(!read.subject.is_empty() && !read.issuer.is_empty() && read.fingerprint.len() == 64);
    assert_eq!(code(read_certificate(CERTIFICATE, Some(&OTHER_KEY.into()))), ErrorCode::Invalid);
    assert!(read_certificate(CERTIFICATE, Some(&" ".into())).unwrap().private_key.is_empty());
    assert_eq!(code(read_certificate(b"rien", None)), ErrorCode::Damaged);
    // L'échéance vient du certificat : sans elle, une entrée expirée ne serait jamais signalée.
    let mut test = session();
    let vault = test.session.vaults().unwrap()[0].id;
    let item = Item::new(vault, "Site", Payload::Certificate(read.clone()), NOW);
    let id = item.id;
    test.session.save_item(item, NOW).unwrap();
    assert_eq!(test.session.summary(id).unwrap().expires_at, read.not_after);
    assert!(read.not_after.is_some());
}

#[test]
fn importer_un_certificat() {
    let mut test = session();
    let mut import = |key: Option<&str>| {
        let key = key.map(SecretString::from);
        test.session.import_certificate("Site", CERTIFICATE, key.as_ref(), NOW)
    };
    assert_eq!(code(import(Some(OTHER_KEY))), ErrorCode::Invalid);
    let id = import(Some(CERTIFICATE_KEY)).unwrap();
    assert_eq!(code(import(None)), ErrorCode::AlreadyExists);

    let info = test.session.identity_certificate(id).unwrap();
    let summary = test.session.identity(id).unwrap();
    assert_eq!((&summary.fingerprint, summary.expires_at), (&info.sha256, Some(info.not_after)));
    let exported = test.session.export_identity_private_key(id, None, NOW).unwrap();
    assert_eq!(exported.expose(), CERTIFICATE_KEY);
    assert_eq!(code(test.session.renew_identity(id, NOW)), ErrorCode::Refused);

    // Sans sa clé, elle se consulte seulement.
    test.session.delete_identity(id, NOW).unwrap();
    let id = test.session.import_certificate("Site", CERTIFICATE, Some(&" ".into()), NOW).unwrap();
    assert!(!test.session.identity(id).unwrap().has_private_key);
    assert_eq!(code(test.session.export_identity_private_key(id, None, NOW)), ErrorCode::Refused);
    let signer = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    assert_eq!(code(test.session.identity_certificate(signer)), ErrorCode::Refused);
}

#[test]
fn exporter_les_autres_cles_privees() {
    let mut test = session();
    let signer = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let device = test.session.create_identity("iPhone", NewIdentityKind::Brocolis, NOW).unwrap();
    let phrase = SecretString::from("phrase");
    let lines = test.session.journal().len();
    // Une phrase ignorée laisserait croire la clé protégée.
    assert_eq!(
        code(test.session.export_identity_private_key(signer, Some(&phrase), NOW)),
        ErrorCode::Refused
    );
    assert_eq!(code(test.session.export_identity_private_key(device, None, NOW)), ErrorCode::Refused);
    assert_eq!(test.session.journal().len(), lines);
    let seed = test.session.export_identity_private_key(signer, None, NOW).unwrap();
    assert_eq!(seed.len(), 64);
    assert!(!format!("{:?} {:?}", test.session, test.session.identities()).contains(seed.expose()));
}

#[test]
fn signer_et_verifier() {
    let mut test = session();
    let id = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let signature = test.session.sign_text(id, "bonjour", NOW).unwrap();
    let verified = test.session.verify_text("bonjour", &signature).unwrap();
    assert_eq!(verified.identity.unwrap().id, id);
    let public = test.session.identity_public_key(id).unwrap();
    assert_eq!(signing_key_fingerprint(&public).unwrap(), verified.fingerprint);
    assert_eq!(code(test.session.verify_text("Bonjour", &signature)), ErrorCode::Damaged);
    assert_eq!(code(test.session.verify_text("bonjour", "rien")), ErrorCode::Damaged);

    let path = test.dir.path().join("contrat.pdf");
    fs::write(&path, b"contenu").unwrap();
    let of_file = test.session.sign_file(id, &path, NOW).unwrap();
    assert!(test.session.verify_file(&path, &of_file).is_ok());
    assert_eq!(code(test.session.verify_text("contenu", &of_file)), ErrorCode::Damaged);
    fs::write(&path, b"contenu modifie").unwrap();
    assert_eq!(code(test.session.verify_file(&path, &of_file)), ErrorCode::Damaged);
    assert_eq!(code(test.session.sign_file(id, &test.dir.path().join("absent"), NOW)), ErrorCode::NotFound);

    // Dans un autre coffre, la signature est juste mais ne désigne personne.
    let other = session();
    assert_eq!(other.session.verify_text("bonjour", &signature).unwrap().identity, None);

    test.session.revoke_identity(id, "essai", NOW).unwrap();
    assert_eq!(code(test.session.sign_text(id, "bonjour", NOW)), ErrorCode::NotUsable);
    let verified = test.session.verify_text("bonjour", &signature).unwrap();
    assert!(matches!(verified.identity.unwrap().status, IdentityStatus::Revoked { .. }));
}

#[test]
fn renouveler_remplacer_revoquer() {
    let mut test = session();
    let old = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let new = test.session.renew_identity(old, later(1)).unwrap();
    let status = IdentityStatus::Rotated { at: later(1), by: new };
    assert_eq!(test.session.identity(old).unwrap().status, status);
    assert_eq!(test.session.identity(new).unwrap().name, "Moi");
    assert_eq!(code(test.session.renew_identity(old, NOW)), ErrorCode::NotUsable);
    assert!(test.session.sign_text(new, "x", NOW).is_ok());
    // Celles en service d'abord.
    let order: Vec<Id> = test.session.identities().unwrap().iter().map(|i| i.id).collect();
    assert_eq!(order, [new, old]);

    let third = test.session.create_identity("Autre", NewIdentityKind::Signing, NOW).unwrap();
    let ssh = NewIdentityKind::Ssh(SshAlgorithm::Ed25519);
    let ssh = test.session.create_identity("SSH", ssh, NOW).unwrap();
    assert_eq!(code(test.session.replace_identity(new, ssh, NOW)), ErrorCode::Refused);
    assert_eq!(code(test.session.replace_identity(new, old, NOW)), ErrorCode::NotUsable);
    test.session.replace_identity(new, third, NOW).unwrap();
    assert_eq!(last_event(&test.session), (EventKind::IdentityRotated, Some(new)));

    assert_eq!(code(test.session.revoke_identity(new, " ", NOW)), ErrorCode::Invalid);
    test.session.revoke_identity(new, "divulguée", NOW).unwrap();
    assert_eq!(code(test.session.revoke_identity(new, "encore", NOW)), ErrorCode::NotUsable);
    assert_eq!(code(test.session.identity(Id::random())), ErrorCode::NotFound);
}

#[test]
fn supprimer_efface_les_deux_moities() {
    let mut test = session();
    let id = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let kept = test.session.create_identity("Autre", NewIdentityKind::Signing, NOW).unwrap();
    let home = test.home();
    let entry = test.save(Item::new(home, "Clé", Payload::Identity(IdentityRef { identity: id }), NOW));
    assert_eq!(code(test.session.delete_identity(id, NOW)), ErrorCode::Refused);
    // De la corbeille, l'entrée peut encore revenir.
    test.session.trash(&[entry], NOW).unwrap();
    let refusal = test.session.delete_identity(id, NOW).unwrap_err();
    assert_eq!(refusal.code, ErrorCode::Refused);
    assert!(refusal.message.contains("corbeille"), "{refusal}");
    test.session.purge(&[entry], NOW).unwrap();
    test.session.delete_identity(id, NOW).unwrap();
    assert_eq!(last_event(&test.session), (EventKind::IdentityDeleted, Some(id)));
    assert_eq!((count::<Identity>(&test.session), count::<KeyMaterial>(&test.session)), (1, 1));
    assert_eq!(code(test.session.delete_identity(id, NOW)), ErrorCode::NotFound);
    assert!(test.session.sign_text(kept, "x", NOW).is_ok());
}

#[test]
fn les_cles_pre_signees_se_renouvellent_a_l_ouverture() {
    let mut test = session();
    let id = test.session.create_identity("iPhone", NewIdentityKind::Brocolis, NOW).unwrap();
    let state = |session: &Session| {
        let identity = session.identity_record(id).unwrap();
        (session.identity_key(&identity).unwrap(), identity)
    };
    let first = state(&test.session);
    let mut test = test.reopen(days(WEEK - 1));
    assert_eq!(state(&test.session), first, "pas encore échues");

    test = test.reopen(days(WEEK));
    let second = state(&test.session);
    assert_eq!(second.1.fingerprint, first.1.fingerprint);
    assert_ne!((&second.0, &second.1.public_keys), (&first.0, &first.1.public_keys));
    let rotations = |session: &Session| {
        session
            .journal()
            .iter()
            .filter(|e| (e.kind, e.subject) == (EventKind::IdentityRotated, Some(id)))
            .count()
    };
    assert_eq!(rotations(&test.session), 1);
    test = test.reopen(days(WEEK));
    assert_eq!((rotations(&test.session), state(&test.session)), (1, second.clone()));

    // À la demande, puis plus du tout une fois révoquée.
    test.session.rotate_prekeys(id, days(WEEK)).unwrap();
    assert_ne!(state(&test.session).1.public_keys, second.1.public_keys);
    test.session.revoke_identity(id, "essai", days(WEEK)).unwrap();
    let revoked = state(&test.session);
    assert_eq!(code(test.session.rotate_prekeys(id, days(WEEK))), ErrorCode::NotUsable);
    test = test.reopen(days(100));
    assert_eq!(state(&test.session), revoked);
    let signer = test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    assert_eq!(code(test.session.rotate_prekeys(signer, NOW)), ErrorCode::Refused);
}

/// Un état illisible ne doit priver l'utilisateur ni de son coffre, ni de ses autres identités.
#[test]
fn une_cle_illisible_n_empeche_pas_l_ouverture() {
    let mut test = session();
    let broken = test.session.create_identity("Abîmée", NewIdentityKind::Brocolis, NOW).unwrap();
    let good = test.session.create_identity("iPhone", NewIdentityKind::Brocolis, NOW).unwrap();
    let identity = test.session.identity_record(broken).unwrap();
    let key = test.session.identity_key(&identity).unwrap();
    let key = KeyMaterial { secret: SecretBytes::from(&b"{}"[..]), ..key };
    test.session
        .change(NOW, |change| {
            change.tx.put(&key)?;
            change.log(EventKind::IdentityRotated, Some(broken), None)
        })
        .unwrap();
    let before = test.session.identity_public_key(good).unwrap();
    let test = test.reopen(days(WEEK));
    assert_ne!(test.session.identity_public_key(good).unwrap(), before);
    assert_eq!(test.session.identity_key(&identity).unwrap(), key, "laissée en place");
}

/// Renommer ne touche ni aux clés, ni à l'empreinte, ni à ce que l'identité sait lire et signer.
#[test]
fn renommer() {
    let mut t = session();
    for kind in
        [NewIdentityKind::Ssh(SshAlgorithm::Ed25519), NewIdentityKind::Signing, NewIdentityKind::Brocolis]
    {
        let id = t.session.create_identity("Ancien nom", kind, NOW).unwrap();
        let before = t.session.identity_record(id).unwrap();
        t.session.rename_identity(id, "  Mac de bureau ", later(1)).unwrap();
        assert_eq!(last_event(&t.session), (EventKind::IdentityUpdated, Some(id)));
        let after = t.session.identity_record(id).unwrap();
        assert_eq!(after, Identity { name: "Mac de bureau".into(), ..before });
        assert!(t.session.identity_key(&after).is_ok());

        let generation = t.session.generation();
        t.session.rename_identity(id, "Mac de bureau", later(2)).unwrap();
        assert_eq!(code(t.session.rename_identity(id, " ", NOW)), ErrorCode::Invalid);
        assert_eq!(code(t.session.rename_identity(id, &"x".repeat(2_000), NOW)), ErrorCode::Invalid);
        assert_eq!(t.session.generation(), generation, "rien n'a changé");
        // Révoquée aussi : son nom sert encore à la reconnaître.
        t.session.revoke_identity(id, "essai", NOW).unwrap();
        t.session.rename_identity(id, "Vendu", NOW).unwrap();
        assert!(matches!(t.session.identity(id).unwrap().status, IdentityStatus::Revoked { .. }));
    }
    assert_eq!(code(t.session.rename_identity(Id::random(), "x", NOW)), ErrorCode::NotFound);
    let t = t.reopen(later(3));
    assert!(t.session.identities().unwrap().iter().all(|identity| identity.name == "Vendu"));
}

#[test]
fn poser_deplacer_et_retirer_une_echeance() {
    let mut t = session();
    for kind in
        [NewIdentityKind::Ssh(SshAlgorithm::Ed25519), NewIdentityKind::Signing, NewIdentityKind::Brocolis]
    {
        let id = t.session.create_identity("Moi", kind, NOW).unwrap();
        let before = t.session.identity_record(id).unwrap();
        t.session.set_identity_expiry(id, Some(days(40)), NOW).unwrap();
        assert_eq!(last_event(&t.session), (EventKind::IdentityUpdated, Some(id)));
        let after = t.session.identity_record(id).unwrap();
        assert_eq!(after, Identity { expires_at: Some(days(40)), ..before.clone() });

        // Le même jour n'écrit rien ; une date passée non plus.
        let generation = t.session.generation();
        t.session.set_identity_expiry(id, Some(days(40)), later(1)).unwrap();
        for past in [Millis(0), NOW] {
            assert_eq!(code(t.session.set_identity_expiry(id, Some(past), NOW)), ErrorCode::Invalid);
        }
        assert_eq!(t.session.generation(), generation);

        // Échue, elle ne sert plus ; retirer l'échéance la remet en service.
        t.session.set_identity_expiry(id, Some(days(1)), NOW).unwrap();
        assert!(!t.session.identity_record(id).unwrap().is_usable(days(1)));
        t.session.set_identity_expiry(id, None, days(2)).unwrap();
        assert_eq!(t.session.identity_record(id).unwrap(), before);
    }
    assert_eq!(code(t.session.set_identity_expiry(Id::random(), None, NOW)), ErrorCode::NotFound);
}

#[test]
fn une_echeance_n_est_pas_pour_toutes() {
    let mut t = session();
    let certificate = t.session.import_certificate("Site", CERTIFICATE, None, NOW).unwrap();
    let old = t.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let new = t.session.renew_identity(old, NOW).unwrap();
    let revoked = t.session.create_identity("Autre", NewIdentityKind::Signing, NOW).unwrap();
    t.session.revoke_identity(revoked, "essai", NOW).unwrap();
    let generation = t.session.generation();
    for (id, refusal) in
        [(certificate, ErrorCode::Refused), (old, ErrorCode::NotUsable), (revoked, ErrorCode::NotUsable)]
    {
        for date in [Some(days(9)), None] {
            assert_eq!(code(t.session.set_identity_expiry(id, date, NOW)), refusal);
        }
    }
    assert_eq!(t.session.generation(), generation);
    // Échue, une identité se renouvelle : la neuve n'a pas d'échéance.
    t.session.set_identity_expiry(new, Some(days(1)), NOW).unwrap();
    assert_eq!(code(t.session.sign_text(new, "x", days(1))), ErrorCode::NotUsable);
    let next = t.session.renew_identity(new, days(2)).unwrap();
    assert_eq!(t.session.identity(next).unwrap().expires_at, None);
}

/// Exporter, effacer, remettre : c'est la même clé.
#[test]
fn une_cle_de_signature_revient_de_son_export() {
    let mut t = session();
    let id = t.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let before = t.session.identity(id).unwrap();
    let signature = t.session.sign_text(id, "bonjour", NOW).unwrap();
    let seed = t.session.export_identity_private_key(id, None, NOW).unwrap();
    assert_eq!(code(t.session.import_signing_identity("Moi", &seed, NOW)), ErrorCode::AlreadyExists);
    t.session.delete_identity(id, NOW).unwrap();
    assert_eq!(t.session.verify_text("bonjour", &signature).unwrap().identity, None);

    let file = SecretString::from(format!("{}\n", seed.expose()).as_str());
    let back = t.session.import_signing_identity(" Moi ", &file, later(1)).unwrap();
    assert_eq!(last_event(&t.session), (EventKind::IdentityCreated, Some(back)));
    let after = t.session.identity(back).unwrap();
    assert_eq!((after.name.as_str(), &after.fingerprint), ("Moi", &before.fingerprint));
    assert!(after.has_private_key);
    assert_eq!(t.session.verify_text("bonjour", &signature).unwrap().identity.unwrap().id, back);
    let t = t.reopen(later(2));
    assert_eq!(t.session.sign_text(back, "bonjour", NOW).unwrap(), signature);

    let mut other = session();
    let lines = other.session.journal().len();
    let public = t.session.identity_public_key(back).unwrap();
    for (text, refusal) in [
        ("", ErrorCode::Damaged),
        (&seed.expose()[2..], ErrorCode::Damaged),
        (public.as_str(), ErrorCode::Unsupported),
    ] {
        let refused = other.session.import_signing_identity("Moi", &text.into(), NOW).unwrap_err();
        assert_eq!(refused.code, refusal);
        assert!(text.is_empty() || !refused.message.contains(text));
    }
    assert_eq!(code(other.session.import_signing_identity(" ", &seed, NOW)), ErrorCode::Invalid);
    assert_eq!((count::<Identity>(&other.session), other.session.journal().len()), (0, lines));
}
