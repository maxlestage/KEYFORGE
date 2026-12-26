//! Tests croisés à plusieurs appareils. Tout l'état passe par le JSON des enregistrements
//! entre deux opérations, comme dans la base.

use crate::*;
use brocolis_proto::{Device, SenderKeyState, Token4};
use keyforge_domain::{Contact, ContactStatus, Id, KeyMaterial, Millis, SecretBytes, ShareSession};
use keyforge_testkit::{NOW, deterministic, login};
use proptest::prelude::*;
use serde::{Serialize, de::DeserializeOwned};

fn reread<T: Serialize + DeserializeOwned>(value: &T) -> T {
    serde_json::from_str(&serde_json::to_string(value).unwrap()).unwrap()
}

/// Un appareil et sa base.
#[derive(Clone)]
struct Phone {
    key: KeyMaterial,
    sessions: Vec<ShareSession>,
    contacts: Vec<Contact>,
    now: Millis,
}

impl Phone {
    fn new(seed: &str) -> Self {
        let device = Device::generate(&mut deterministic(seed), NOW.seconds(), true);
        Phone {
            key: KeyMaterial {
                id: Id::random(),
                identity: Id::random(),
                secret: SecretBytes::from(device.to_json().as_bytes()),
            },
            sessions: vec![],
            contacts: vec![],
            now: NOW,
        }
    }

    fn bundle(&self) -> PublicBundle {
        PublicBundle::parse(&own_bundle(&self.key).unwrap().to_text()).unwrap()
    }

    fn fingerprint(&self) -> String {
        self.bundle().fingerprint()
    }

    fn save_session(&mut self, session: &ShareSession) {
        self.sessions.retain(|s| s.id != session.id);
        self.sessions.push(reread(session));
    }

    fn save_contact(&mut self, contact: &Contact) {
        self.contacts.retain(|c| c.id != contact.id);
        self.contacts.push(reread(contact));
    }

    fn add(&mut self, name: &str, other: &Phone) -> Id {
        let added = add_contact(name, &other.bundle(), &self.contacts, &self.sessions, self.now).unwrap();
        self.save_contact(&added.contact);
        added.sessions.iter().for_each(|s| self.save_session(s));
        added.contact.id
    }

    fn contact(&self, id: Id) -> Contact {
        self.contacts.iter().find(|c| c.id == id).unwrap().clone()
    }

    fn try_send(&mut self, to: Id, body: &Body, delivery: Delivery) -> Result<Sent> {
        self.now.0 += 1;
        let sent = send(&self.key, &self.contact(to), &self.sessions, body, delivery, self.now)?;
        if let Some(session) = &sent.session {
            self.save_session(session);
        }
        Ok(sent)
    }

    fn send(&mut self, to: Id, text: &str) -> String {
        self.try_send(to, &Body::text(text), Delivery::Conversation).unwrap().token
    }

    fn receive(&mut self, token: &str) -> Result<Received> {
        self.now.0 += 1;
        let received =
            receive(token, std::slice::from_ref(&self.key), &self.sessions, &self.contacts, self.now)?;
        if let Some(session) = &received.session {
            self.save_session(session);
        }
        if let Some(key) = &received.key {
            self.key = reread(key);
        }
        Ok(received)
    }

    fn read(&mut self, token: &str) -> String {
        match self.receive(token).unwrap().body {
            Body::Text(text) => text.expose().to_owned(),
            other => panic!("{other:?}"),
        }
    }

    fn error(&mut self, token: &str) -> ShareError {
        self.receive(token).unwrap_err()
    }
}

/// Alice et Bob, chacun contact de l'autre, sans message échangé.
fn duo() -> (Phone, Id, Phone, Id) {
    let (mut alice, mut bob) = (Phone::new("alice"), Phone::new("bob"));
    let to_bob = alice.add("Bob", &bob);
    let to_alice = bob.add("Alice", &alice);
    (alice, to_bob, bob, to_alice)
}

fn is_initial(token: &str) -> bool {
    matches!(Token4::decode(token), Ok(Token4::Initial(..)))
}

#[test]
fn envoi_reponse_et_suite() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    // Sans réponse, chaque message est un « premier message » de la même session.
    let (one, two) = (alice.send(to_bob, "un"), alice.send(to_bob, "deux"));
    assert!(is_initial(&one) && is_initial(&two));
    assert_eq!(alice.sessions.len(), 1);
    let first = bob.receive(&format!("Coucou, ouvre ça : {one} merci")).unwrap();
    assert_eq!(first.body, Body::text("un"));
    assert_eq!(first.sender.trust, Trust::Unverified(to_alice));
    assert_eq!(first.sender.exchange_fingerprint, alice.bundle().exchange_fingerprint());
    assert_eq!(first.identity, bob.key.identity);
    assert!(first.key.is_some());
    // Le deuxième va à la session ouverte, sans toucher à la clé de l'appareil.
    let second = bob.receive(&two).unwrap();
    assert_eq!(second.body, Body::text("deux"));
    assert!(second.key.is_none());
    for round in 0..3 {
        let answer = bob.send(to_alice, &format!("b{round}"));
        assert!(!is_initial(&answer));
        assert_eq!(alice.read(&answer), format!("b{round}"));
        let next = alice.send(to_bob, &format!("a{round}"));
        assert!(!is_initial(&next));
        assert_eq!(bob.read(&next), format!("a{round}"));
    }
    assert_eq!((alice.sessions.len(), bob.sessions.len()), (1, 1));
}

#[test]
fn desordre_perte_et_rejeu() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    let first: Vec<String> = (0..4).map(|i| alice.send(to_bob, &format!("p{i}"))).collect();
    // Le message 2 arrive d'abord ; le 1 est perdu.
    for i in [2, 0, 3] {
        assert_eq!(bob.read(&first[i]), format!("p{i}"));
        assert_eq!(bob.error(&first[i]), ShareError::Replay);
    }
    let answer = bob.send(to_alice, "r");
    assert_eq!(alice.read(&answer), "r");
    assert_eq!(alice.error(&answer), ShareError::Replay);
    let later: Vec<String> = (0..3).map(|i| alice.send(to_bob, &format!("s{i}"))).collect();
    for i in [2, 1, 0] {
        assert_eq!(bob.read(&later[i]), format!("s{i}"));
    }
    // Le message perdu finit par arriver.
    assert_eq!(bob.read(&first[1]), "p1");
    // Son propre message, renvoyé.
    assert_eq!(alice.error(&later[0]), ShareError::Replay);
}

#[test]
fn rejeu_refuse_meme_si_la_session_est_effacee() {
    let (mut alice, to_bob, mut bob, _) = duo();
    let token = alice.send(to_bob, "x");
    bob.read(&token);
    bob.sessions.clear();
    assert_eq!(bob.error(&token), ShareError::Replay);
}

#[test]
fn deux_sessions_simultanees_convergent() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    let from_alice = alice.send(to_bob, "A");
    let from_bob = bob.send(to_alice, "B");
    assert_eq!(alice.read(&from_bob), "B");
    assert_eq!(bob.read(&from_alice), "A");
    assert_eq!((alice.sessions.len(), bob.sessions.len()), (2, 2));
    for i in 0..4 {
        let token = alice.send(to_bob, &format!("a{i}"));
        assert_eq!(bob.read(&token), format!("a{i}"));
        let token = bob.send(to_alice, &format!("b{i}"));
        assert_eq!(alice.read(&token), format!("b{i}"));
    }
    // Aucune session de plus, et les deux côtés emploient désormais la même.
    assert_eq!((alice.sessions.len(), bob.sessions.len()), (2, 2));
    let latest = |p: &Phone| {
        let record = p.sessions.iter().max_by_key(|s| s.last_used_at).unwrap().clone();
        brocolis_proto::Session4::from_json(record.state.expose()).unwrap().session_id()
    };
    assert_eq!(latest(&alice), latest(&bob));
}

#[test]
fn messages_autonomes_pour_keyforge_1() {
    let (mut alice, to_bob, bob, _) = duo();
    let alone: Vec<String> = (0..3)
        .map(|i| {
            let body = Body::text(format!("seul {i}"));
            alice.try_send(to_bob, &body, Delivery::Standalone).unwrap().token
        })
        .collect();
    // KeyForge 1 n'appelle qu'`accept4` : chaque message doit s'ouvrir seul.
    let mut device = keys::load(&bob.key).unwrap();
    for token in &alone {
        let token = Token4::decode(token).unwrap();
        assert!(device.accept4(&token, NOW.seconds(), &mut deterministic("kf1")).is_ok());
    }
    // La conversation suivante reprend la dernière session.
    assert_eq!(alice.sessions.len(), 3);
    alice.send(to_bob, "suite");
    assert_eq!(alice.sessions.len(), 3);
}

#[test]
fn recommencer_quand_le_correspondant_a_tout_perdu() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    let token = alice.send(to_bob, "x");
    bob.read(&token);
    let answer = bob.send(to_alice, "y");
    alice.read(&answer);
    bob.sessions.clear();
    let lost = alice.send(to_bob, "perdu");
    assert_eq!(bob.error(&lost), ShareError::NotForMe);
    let fresh = alice.try_send(to_bob, &Body::text("neuf"), Delivery::Standalone).unwrap().token;
    assert_eq!(bob.read(&fresh), "neuf");
    // La suite reste dans la session neuve, pas dans celle qui est morte.
    let next = alice.send(to_bob, "encore");
    assert_eq!(bob.read(&next), "encore");
}

#[test]
fn expediteur_inconnu_puis_ajoute() {
    let (mut alice, mut bob) = (Phone::new("alice"), Phone::new("bob"));
    let to_bob = alice.add("Bob", &bob);
    let first = alice.send(to_bob, "qui suis-je ?");
    let received = bob.receive(&first).unwrap();
    assert_eq!(received.sender.trust, Trust::Unknown);
    assert_eq!(received.sender.identity_key, alice.bundle().identity_key());
    assert_eq!(received.sender.exchange_fingerprint, alice.bundle().exchange_fingerprint());
    assert_eq!(received.body, Body::text("qui suis-je ?"));
    // Le message suivant se lit encore, toujours inconnu.
    let second = alice.send(to_bob, "encore moi");
    assert_eq!(bob.receive(&second).unwrap().sender.trust, Trust::Unknown);
    assert_eq!(bob.error(&first), ShareError::Replay);
    // Une fois ajouté, la conversation est la sienne : la réponse y passe.
    let to_alice = bob.add("Alice", &alice);
    assert!(bob.sessions.iter().all(|s| s.contact == to_alice));
    let answer = bob.send(to_alice, "bonjour");
    assert!(!is_initial(&answer));
    assert_eq!(alice.read(&answer), "bonjour");
}

#[test]
fn revocation() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    let before = alice.send(to_bob, "avant");
    bob.read(&before);
    let pending = alice.send(to_bob, "dans la session");
    let fresh = alice.try_send(to_bob, &Body::text("neuf"), Delivery::Standalone).unwrap().token;
    let revoked = revoke_contact(&bob.contact(to_alice), bob.now);
    bob.save_contact(&revoked);
    // Ni par une session ouverte, ni par une neuve ; et rien n'est rendu, donc rien ne change.
    assert_eq!(bob.error(&pending), ShareError::ContactRevoked(to_alice));
    assert_eq!(bob.error(&fresh), ShareError::ContactRevoked(to_alice));
    assert_eq!(
        bob.try_send(to_alice, &Body::text("non"), Delivery::Conversation).unwrap_err(),
        ShareError::ContactRevoked(to_alice)
    );
    // La révocation ne se contourne ni par un ajout, ni par un nouveau paquet, ni par une
    // vérification.
    let bundle = alice.bundle();
    let again = add_contact("Alice bis", &bundle, &bob.contacts, &bob.sessions, NOW);
    assert_eq!(again.unwrap_err(), ShareError::ContactRevoked(to_alice));
    let change = IdentityChange::Accept;
    let update = update_bundle(&revoked, &bundle, change, &bob.contacts, &bob.sessions, NOW);
    assert_eq!(update.unwrap_err(), ShareError::ContactRevoked(to_alice));
    assert!(verify_contact(&revoked, &bundle.fingerprint(), NOW).is_err());
    // Rétabli : non vérifié, et les messages refusés se lisent, l'état n'ayant pas bougé.
    bob.save_contact(&reinstate_contact(&revoked, NOW));
    assert_eq!(bob.receive(&pending).unwrap().sender.trust, Trust::Unverified(to_alice));
    assert_eq!(bob.read(&fresh), "neuf");
}

#[test]
fn verification() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    assert!(alice.try_send(to_bob, &Body::text("x"), Delivery::Conversation).unwrap().recipient_unverified);
    let contact = bob.contact(to_alice);
    assert_eq!(
        verify_contact(&contact, &bob.fingerprint(), NOW).unwrap_err(),
        ShareError::FingerprintMismatch
    );
    assert_eq!(verify_contact(&contact, "", NOW).unwrap_err(), ShareError::FingerprintMismatch);
    let spoken = alice.fingerprint().to_lowercase().replace('-', " ");
    let verified = verify_contact(&contact, &spoken, NOW).unwrap();
    assert_eq!((verified.status, verified.verified_at), (ContactStatus::Verified, Some(NOW)));
    bob.save_contact(&verified);
    let token = alice.send(to_bob, "y");
    assert_eq!(bob.receive(&token).unwrap().sender.trust, Trust::Verified(to_alice));
    assert!(!bob.try_send(to_alice, &Body::text("x"), Delivery::Conversation).unwrap().recipient_unverified);
}

#[test]
fn paquets_refuses_et_doublons() {
    let (alice, _, bob, to_alice) = duo();
    assert_eq!(
        add_contact("Encore", &alice.bundle(), &bob.contacts, &[], NOW).unwrap_err(),
        ShareError::KnownContact(to_alice)
    );
    assert!(matches!(add_contact("  ", &alice.bundle(), &[], &[], NOW), Err(ShareError::Domain(_))));
    let text = alice.bundle().to_text();
    assert_eq!(text.len(), 1892);
    let wrapped = text.as_bytes().chunks(60).map(|c| core::str::from_utf8(c).unwrap()).collect::<Vec<_>>();
    assert_eq!(PublicBundle::parse(&wrapped.join("\r\n")).unwrap(), alice.bundle());
    // Le texte de partage entier (`keyforge_identity::export::share_text`), pas seulement le
    // paquet : c'est ce que le correspondant reçoit et colle.
    let shared = format!("Identité Brocolis (post-quantique) : iPhone\nEmpreinte : AB12\n\n{text}\n");
    assert_eq!(PublicBundle::parse(&shared).unwrap(), alice.bundle());
    assert!(PublicBundle::parse(&format!("{text}\n{}", bob.bundle().to_text())).is_err());
    let mut forged = alice.bundle().to_bytes();
    forged[80] ^= 1;
    assert_eq!(PublicBundle::from_bytes(&forged).unwrap_err(), ShareError::InvalidBundle);
    for bad in ["", "pas un paquet", &text[..1000], &"A".repeat(100_000)] {
        assert_eq!(PublicBundle::parse(bad).unwrap_err(), ShareError::InvalidBundle);
    }
    let classic = Device::generate(&mut deterministic("vieux"), 0, false).bundle().unwrap();
    assert_eq!(PublicBundle::parse(&classic.to_base64()).unwrap_err(), ShareError::NotPostQuantum);
}

#[test]
fn rotation_des_cles_pre_signees() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    let fingerprint = bob.fingerprint();
    let week = NOW.plus_days(7);
    assert!(!needs_rotation(&bob.key, Millis(week.0 - 1000)).unwrap());
    assert!(needs_rotation(&bob.key, week).unwrap());
    // Créée alors que l'horloge avait un an d'avance.
    assert!(needs_rotation(&bob.key, Millis(NOW.0 - 365 * Millis::DAY)).unwrap());
    assert!(!needs_rotation(&bob.key, Millis(NOW.0 - 60_000)).unwrap());
    // Un message fait avec l'ancien paquet, en retard.
    let late = alice.try_send(to_bob, &Body::text("tard"), Delivery::Standalone).unwrap().token;
    let later = alice.try_send(to_bob, &Body::text("trop tard"), Delivery::Standalone).unwrap().token;
    let rotation = rotate(&bob.key, week).unwrap();
    bob.key = reread(&rotation.key);
    bob.now = week;
    assert_eq!(bob.fingerprint(), fingerprint);
    assert!(!needs_rotation(&bob.key, week).unwrap());
    assert_eq!(bob.read(&late), "tard");

    // Alice reçoit le nouveau paquet : même identité, la vérification est gardée.
    let verified = verify_contact(&alice.contact(to_bob), &fingerprint, alice.now).unwrap();
    alice.save_contact(&verified);
    alice.now = week;
    let update = update_bundle(
        &verified,
        &rotation.bundle,
        IdentityChange::Refuse,
        &alice.contacts,
        &alice.sessions,
        alice.now,
    )
    .unwrap();
    assert!(!update.identity_changed && update.removed_sessions.is_empty());
    assert_eq!(update.contact.status, ContactStatus::Verified);
    alice.save_contact(&update.contact);
    // Les sessions sans réponse visaient peut-être l'ancienne clé : une neuve s'ouvre.
    let sessions = alice.sessions.len();
    let token = alice.send(to_bob, "nouveau paquet");
    assert_eq!(alice.sessions.len(), sessions + 1);

    // Passé le délai de grâce, l'ancienne clé n'ouvre plus rien, la nouvelle si.
    bob.now = week.plus_days(30);
    assert_eq!(bob.error(&later), ShareError::NotForMe);
    let purged = purge_key(&bob.key, bob.now).unwrap().unwrap();
    assert!(purged.secret.len() < bob.key.secret.len());
    bob.key = purged;
    assert_eq!(purge_key(&bob.key, bob.now).unwrap(), None);
    assert_eq!(bob.read(&token), "nouveau paquet");
    // Une session ouverte ne dépend plus des clés pré-signées.
    let answer = bob.send(to_alice, "ok");
    assert_eq!(alice.read(&answer), "ok");
}

#[test]
fn paquet_peut_etre_perime() {
    let (mut alice, to_bob, _, _) = duo();
    assert!(!alice.try_send(to_bob, &Body::text("x"), Delivery::Conversation).unwrap().bundle_may_be_expired);
    alice.now = NOW.plus_days(38);
    assert!(alice.try_send(to_bob, &Body::text("x"), Delivery::Standalone).unwrap().bundle_may_be_expired);
    // Vérifier le contact ne rajeunit pas son paquet.
    let contact = alice.contact(to_bob);
    let verified = verify_contact(&contact, &contact.fingerprint, alice.now).unwrap();
    assert_eq!(verified.bundle_at, contact.bundle_at);
    alice.save_contact(&verified);
    assert!(alice.try_send(to_bob, &Body::text("x"), Delivery::Standalone).unwrap().bundle_may_be_expired);
}

#[test]
fn changement_d_identite() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    let token = alice.send(to_bob, "x");
    bob.read(&token);
    let verified = verify_contact(&bob.contact(to_alice), &alice.fingerprint(), NOW).unwrap();
    bob.save_contact(&verified);
    let old = alice.clone();
    let mut new = Phone::new("alice, nouvel iPhone");
    let update = |c: IdentityChange, b: &Phone| {
        update_bundle(&verified, &new.bundle(), c, &b.contacts, &b.sessions, NOW)
    };
    assert_eq!(update(IdentityChange::Refuse, &bob).unwrap_err(), ShareError::IdentityChanged);
    let updated = update(IdentityChange::Accept, &bob).unwrap();
    assert!(updated.identity_changed);
    assert_eq!((updated.contact.status, updated.contact.verified_at), (ContactStatus::Unverified, None));
    assert_eq!(updated.contact.fingerprint, new.fingerprint());
    assert_eq!(updated.removed_sessions, vec![bob.sessions[0].id]);

    // L'ancienne identité ne parle plus au nom du contact, même si l'appelant a oublié
    // d'effacer ses sessions.
    bob.save_contact(&updated.contact);
    let mut careless = bob.clone();
    let ghost = old.clone().send(to_bob, "je suis encore Alice");
    let received = careless.receive(&ghost).unwrap();
    assert_eq!(received.sender.trust, Trust::Unknown);
    assert_ne!(received.session.unwrap().contact, to_alice);
    // Et l'envoi au contact n'emploie pas l'ancienne session.
    let sent = careless.send(to_alice, "pour la nouvelle");
    assert_eq!(old.clone().error(&sent), ShareError::NotForMe);
    assert_eq!(new.read(&sent), "pour la nouvelle");

    // Le paquet d'un autre contact ne peut pas être volé.
    let carole = Phone::new("carole");
    let id = bob.add("Carole", &carole);
    let stolen = update_bundle(
        &bob.contact(to_alice),
        &carole.bundle(),
        IdentityChange::Accept,
        &bob.contacts,
        &bob.sessions,
        NOW,
    );
    assert_eq!(stolen.unwrap_err(), ShareError::KnownContact(id));
}

#[test]
fn a_soi_meme() {
    let mut alice = Phone::new("alice");
    let me = alice.add("Moi", &alice.clone());
    for text in ["un", "deux"] {
        let sent = alice.try_send(me, &Body::text(text), Delivery::Conversation).unwrap();
        assert!(sent.session.is_none());
        let received = alice.receive(&sent.token).unwrap();
        assert_eq!(received.sender.trust, Trust::Myself);
        assert_eq!(received.body, Body::text(text));
        assert_eq!(alice.error(&sent.token), ShareError::Replay);
    }
}

#[test]
fn plusieurs_identites() {
    let (mut alice, bob, pro) = (Phone::new("alice"), Phone::new("bob"), Phone::new("bob, travail"));
    let to_pro = alice.add("Bob (travail)", &pro);
    let token = alice.send(to_pro, "au travail");
    let keys = [bob.key.clone(), pro.key.clone()];
    let received = receive(&token, &keys, &[], &[], NOW).unwrap();
    assert_eq!(received.identity, pro.key.identity);
    assert_eq!(received.key.unwrap().id, pro.key.id);
    // Une identité hors service ne reçoit plus, même par sa session.
    let sessions = [received.session.unwrap()];
    let next = alice.send(to_pro, "suite");
    assert!(receive(&next, &keys, &sessions, &[], NOW).is_ok());
    assert_eq!(receive(&next, &keys[..1], &sessions, &[], NOW).unwrap_err(), ShareError::NotForMe);
}

#[test]
fn entree_et_fichier() {
    let (mut alice, to_bob, mut bob, _) = duo();
    let item = login(Id::random(), "Banque", "alice", "hunter2", "https://banque.example");
    let token = alice.try_send(to_bob, &Body::item(&item).unwrap(), Delivery::Conversation).unwrap().token;
    let Body::Item(shared) = bob.receive(&token).unwrap().body else { panic!() };
    let stored = shared.into_item(Id::random(), bob.now).unwrap();
    assert_ne!(stored.id, item.id);
    assert_eq!(stored.payload, item.payload);

    let data = vec![42u8; 100_000];
    let mut blob = Vec::new();
    let file = seal_file(data.as_slice(), &mut blob, "photo.jpg", "image/jpeg").unwrap();
    let token = alice.try_send(to_bob, &Body::File(file.clone()), Delivery::Conversation).unwrap().token;
    let Body::File(received) = bob.receive(&token).unwrap().body else { panic!() };
    assert_eq!(received, file);
    let mut clear = Vec::new();
    open_file(&received, blob.as_slice(), &mut clear).unwrap();
    assert_eq!(clear, data);
}

#[test]
fn contenu_invalide_refuse_sans_changer_d_etat() {
    let (mut alice, to_bob, mut bob, _) = duo();
    // Chiffré directement : `send` refuserait ce texte.
    let mut session = keys::load(&alice.key)
        .unwrap()
        .initiate4(bob.bundle().inner(), &mut deterministic("hostile"))
        .unwrap();
    let bad = session.encrypt("[[KEYFORGE:v1:AAAA]]").unwrap();
    let newer = session.encrypt("[[KEYFORGE:v2:AAAA]]").unwrap();
    let mut rng = deterministic("groupe");
    let group =
        session.encrypt_distribution(&SenderKeyState::generate([7; 16], &mut rng).distribution()).unwrap();
    assert_eq!(bob.error(&bad), ShareError::InvalidContent);
    assert_eq!(bob.error(&newer), ShareError::NewerVersion);
    assert_eq!(bob.error(&group), ShareError::UnsupportedContent);
    // Toujours la même erreur, jamais « déjà lu » : une mise à jour pourra l'ouvrir.
    assert_eq!(bob.error(&newer), ShareError::NewerVersion);
    assert!(bob.sessions.is_empty());
    let good = session.encrypt("bon").unwrap();
    assert_eq!(bob.read(&good), "bon");
    let other = alice.send(to_bob, "et l'autre");
    assert_eq!(bob.read(&other), "et l'autre");
}

#[test]
fn alterations() {
    let (mut alice, to_bob, mut bob, to_alice) = duo();
    let first = alice.send(to_bob, "x");
    let altered = |token: &str, i: usize| {
        let mut bytes = Token4::decode(token).unwrap().to_bytes();
        bytes[i] ^= 1;
        use base64::Engine;
        format!("[[BROCOLIS:v4:{}]]", base64::engine::general_purpose::STANDARD.encode(bytes))
    };
    let length = Token4::decode(&first).unwrap().to_bytes().len();
    for i in (0..length).step_by(97).chain([length - 1]) {
        bob.error(&altered(&first, i));
    }
    assert_eq!(bob.read(&first), "x");
    let answer = bob.send(to_alice, "y");
    let length = Token4::decode(&answer).unwrap().to_bytes().len();
    for i in (0..length).step_by(97).chain([length - 1]) {
        alice.error(&altered(&answer, i));
    }
    assert_eq!(alice.error(&altered(&answer, length - 1)), ShareError::Altered);
    assert_eq!(alice.error(&altered(&answer, 20)), ShareError::NotForMe);
    assert_eq!(alice.read(&answer), "y");
}

#[test]
fn textes_colles() {
    let (mut alice, to_bob, mut bob, _) = duo();
    let (one, two) = (alice.send(to_bob, "un"), alice.send(to_bob, "deux"));
    let pasted = format!("a {one} b\n{two}] c");
    assert_eq!(find_messages(&pasted), [one.as_str(), two.as_str()]);
    // Coupé par une messagerie toutes les 76 colonnes.
    let wrapped = one.as_bytes().chunks(76).map(|c| core::str::from_utf8(c).unwrap()).collect::<Vec<_>>();
    assert_eq!(bob.read(&wrapped.join("\n")), "un");
    assert!(has_message(&two) && !has_message("[[BROCOLIS:v3:AA==]]"));
    for (text, error) in [
        ("bonjour", ShareError::NoMessage),
        ("[[BROCOLIS:v4:AAAA", ShareError::NoMessage),
        ("[[BROCOLIS:v4:]]", ShareError::Malformed),
        ("[[BROCOLIS:v4:é]]", ShareError::Malformed),
        (&one[..one.len() - 40], ShareError::NoMessage),
        ("[[BROCOLIS:v1:AA==]]", ShareError::OlderFormat),
        ("Voici : [[BROCOLIS:v3:AA==]] à plus", ShareError::OlderFormat),
        // Coupé ou non, un autre format ne se lira pas mieux.
        ("[[BROCOLIS:v3:AA", ShareError::OlderFormat),
        ("[[BROCOLIS:v5:AA==]]", ShareError::NewerFormat),
        ("[[BROCOLIS:v40:AA==]]", ShareError::NewerFormat),
        ("[[BROCOLIS:v4:AAAA [[BROCOLIS:v3:AA==", ShareError::OlderFormat),
        ("[[BROCOLIS:v0:AA==]]", ShareError::NoMessage),
        ("[[BROCOLIS:v+3:AA==]]", ShareError::NoMessage),
        ("[[BROCOLIS:v:]] [[BROCOLIS:v999999:]] [[BROCOLIS:v3", ShareError::NoMessage),
        ("[[BROCOLIS-CLE:v2:AA==]]", ShareError::NoMessage),
        (&format!("[[BROCOLIS:v4:{}]]", "A".repeat(2_000_000)), ShareError::TooLarge),
    ] {
        assert_eq!(bob.error(text), error);
    }
    // Un message v4 complet s'ouvre, même à côté d'un ancien.
    assert_eq!(bob.read(&format!("[[BROCOLIS:v3:AA==]] {two}")), "deux");
}

#[test]
fn message_pour_un_autre() {
    let (mut alice, to_bob, _, _) = duo();
    let token = alice.send(to_bob, "x");
    assert_eq!(Phone::new("eve").error(&token), ShareError::NotForMe);
}

#[test]
fn etat_illisible() {
    let (mut alice, to_bob, mut bob, _) = duo();
    let one = alice.send(to_bob, "un");
    bob.read(&one);
    let two = alice.send(to_bob, "deux");
    let mut broken = bob.clone();
    broken.sessions[0].state = "{}".into();
    // La clé dit « déjà lu » ; sans session lisible, on ne peut pas en dire plus.
    assert_eq!(broken.error(&two), ShareError::Replay);
    // Une session abîmée n'empêche pas une autre de servir.
    let mut damaged = bob.sessions[0].clone();
    damaged.id = Id::random();
    damaged.state = "abîmé".into();
    bob.sessions.insert(0, damaged);
    assert_eq!(bob.read(&two), "deux");
    bob.key.secret = SecretBytes::new(vec![0xff, 0xfe]);
    let fresh = alice.try_send(to_bob, &Body::text("x"), Delivery::Standalone).unwrap().token;
    assert_eq!(bob.error(&fresh), ShareError::State);
    assert_eq!(needs_rotation(&bob.key, NOW), Err(ShareError::State));
}

#[test]
fn menage_des_sessions() {
    let (mut alice, to_bob, mut bob, _) = duo();
    for i in 0..SESSIONS_MAX + 3 {
        let body = Body::text(format!("{i}"));
        let token = alice.try_send(to_bob, &body, Delivery::Standalone).unwrap().token;
        if i < 2 {
            bob.read(&token);
        }
    }
    let purge = purge_sessions(&alice.sessions, &alice.contacts, alice.now);
    assert_eq!(purge.removed.len(), 3);
    // Les plus anciennes partent.
    assert!(alice.sessions[..3].iter().all(|s| purge.removed.contains(&s.id)));
    // Longtemps après : seule la dernière d'un contact reste.
    let late = alice.now.plus_days(SESSION_RETENTION_DAYS + 1);
    assert_eq!(purge_sessions(&alice.sessions, &alice.contacts, late).removed.len(), SESSIONS_MAX + 2);
    // D'un inconnu, rien ne reste.
    assert_eq!(purge_sessions(&bob.sessions, &[], late).removed.len(), 2);
    assert_eq!(purge_sessions(&bob.sessions, &bob.contacts, late).removed.len(), 1);
    assert!(purge_sessions(&bob.sessions, &bob.contacts, bob.now).removed.is_empty());
}

#[test]
fn les_cles_de_messages_perdus_expirent() {
    let (mut alice, to_bob, mut bob, _) = duo();
    let (lost, seen) = (alice.send(to_bob, "perdu"), alice.send(to_bob, "vu"));
    bob.read(&seen);
    assert!(purge_sessions(&bob.sessions, &bob.contacts, bob.now).updated.is_empty());
    let late = bob.now.plus_days(30);
    let purge = purge_sessions(&bob.sessions, &bob.contacts, late);
    assert_eq!((purge.updated.len(), purge.removed.len()), (1, 0));
    let updated = purge.updated[0].clone();
    assert_eq!(updated.last_used_at, bob.sessions[0].last_used_at);
    bob.save_session(&updated);
    assert_eq!(bob.error(&lost), ShareError::Replay);
}

#[test]
fn rien_de_secret_dans_debug_ni_les_erreurs() {
    let (mut alice, to_bob, mut bob, _) = duo();
    let sent = alice.try_send(to_bob, &Body::text("hunter2"), Delivery::Conversation).unwrap();
    let received = bob.receive(&sent.token).unwrap();
    let debug = format!("{sent:?} {received:?} {:?}", rotate(&bob.key, NOW).unwrap());
    for hidden in ["hunter2", "dhs_secret", "signed_prekeys", "\"rk\""] {
        assert!(!debug.contains(hidden), "{hidden}");
    }
}

/// Brocolis oublie un premier message au bout de 37 jours, en comptant sur des clés
/// renouvelées chaque semaine. Un appareil resté éteint n'a rien renouvelé : sa clé ouvre
/// encore, donc sa mémoire doit tenir aussi longtemps qu'elle.
#[test]
fn rejeu_refuse_tant_que_la_cle_vit() {
    let mut alice = Phone::new("alice");
    let me = alice.add("Moi", &alice.clone());
    // À soi-même : aucune session gardée, seule la clé de l'appareil se souvient.
    let old = alice.try_send(me, &Body::text("vieux"), Delivery::Conversation).unwrap().token;
    assert_eq!(alice.read(&old), "vieux");
    // Rien n'est renouvelé pendant des mois, puis tout reprend.
    for (day, action) in
        [(36, 0), (38, 0), (80, 1), (100, 2), (120, 0), (125, 1), (129, 0), (140, 1), (200, 0)]
    {
        alice.now = NOW.plus_days(day);
        assert!(alice.receive(&old).is_err(), "jour {day}, avant");
        match action {
            // Un autre message arrive.
            0 => {
                let other = alice.try_send(me, &Body::text("neuf"), Delivery::Conversation).unwrap().token;
                assert_eq!(alice.read(&other), "neuf");
            }
            1 => {
                if let Some(purged) = purge_key(&alice.key, alice.now).unwrap() {
                    alice.key = reread(&purged);
                }
            }
            _ => {
                let rotation = rotate(&alice.key, alice.now).unwrap();
                alice.key = reread(&rotation.key);
                let contact = alice.contact(me);
                let update =
                    update_bundle(&contact, &rotation.bundle, IdentityChange::Refuse, &[], &[], alice.now);
                alice.save_contact(&update.unwrap().contact);
            }
        }
        assert!(alice.receive(&old).is_err(), "jour {day}, après");
    }
    // La clé visée a disparu 30 jours après son remplacement : ce n'est plus un rejeu, et la
    // mémoire ne garde pas ces traces pour toujours.
    assert_eq!(alice.error(&old), ShareError::NotForMe);
}

/// Deux identités du même appareil s'écrivent : les deux bouts de la session sont ici.
#[test]
fn entre_deux_identites_du_meme_appareil() {
    let (perso, work) = (Phone::new("perso"), Phone::new("travail"));
    let keys = [perso.key.clone(), work.key.clone()];
    let mut shared = Phone::new("base");
    let to_work = shared.add("Moi (travail)", &work);
    let to_perso = shared.add("Moi (perso)", &perso);
    let mut turn = |from: usize, to: Id, text: &str| {
        shared.now.0 += 1;
        let body = Body::text(text);
        let sent = send(
            &keys[from],
            &shared.contact(to),
            &shared.sessions,
            &body,
            Delivery::Conversation,
            shared.now,
        );
        let sent = sent.unwrap();
        shared.save_session(&sent.session.unwrap());
        let received = receive(&sent.token, &keys, &shared.sessions, &shared.contacts, shared.now).unwrap();
        assert_eq!(received.body, body);
        assert_eq!(received.identity, keys[1 - from].identity);
        shared.save_session(received.session.as_ref().unwrap());
        // Un rejeu reste un rejeu.
        let keys = [
            received.key.clone().filter(|k| k.id == keys[0].id).unwrap_or(keys[0].clone()),
            received.key.filter(|k| k.id == keys[1].id).unwrap_or(keys[1].clone()),
        ];
        let again = receive(&sent.token, &keys, &shared.sessions, &shared.contacts, shared.now);
        assert_eq!(again.unwrap_err(), ShareError::Replay);
    };
    for text in ["un", "deux"] {
        turn(0, to_work, text);
        turn(1, to_perso, text);
    }
}

/// Un contenu composé à la main est refusé à l'envoi : le destinataire, lui, le refuserait
/// sans que l'expéditeur le sache.
#[test]
fn contenu_invalide_refuse_a_l_envoi() {
    use keyforge_domain::{IdentityRef, Payload};
    let (mut alice, to_bob, _, _) = duo();
    let Body::Item(item) = Body::item(&login(Id::random(), "Banque", "a", "b", "")).unwrap() else {
        panic!()
    };
    let payload = Payload::Identity(IdentityRef { identity: Id::random() });
    let local = Body::Item(Box::new(SharedItem { payload, ..(*item).clone() }));
    let untitled = Body::Item(Box::new(SharedItem { title: " ".into(), ..*item }));
    let file = seal_file(&b"x"[..], &mut Vec::new(), "a", "").unwrap();
    let keyless = Body::File(SharedFile { key: SecretBytes::default(), ..file });
    for body in [local, untitled, keyless] {
        assert!(alice.try_send(to_bob, &body, Delivery::Standalone).is_err(), "{body:?}");
    }
    assert!(alice.sessions.is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    /// Une conversation quelconque : chacun écrit quand il veut, les messages arrivent dans
    /// le désordre, certains en double. Tout finit par se lire, une fois et une seule.
    #[test]
    fn conversation_quelconque(steps in proptest::collection::vec((any::<bool>(), any::<bool>(), 0usize..8), 1..25)) {
        let (mut alice, to_bob, mut bob, to_alice) = duo();
        let mut transit: [Vec<(String, String)>; 2] = [vec![], vec![]];
        for (step, (from_alice, write, pick)) in steps.into_iter().enumerate() {
            if write {
                let text = format!("m{step}");
                let token = if from_alice { alice.send(to_bob, &text) } else { bob.send(to_alice, &text) };
                transit[usize::from(from_alice)].push((text, token));
            } else {
                let queue = &mut transit[usize::from(from_alice)];
                if queue.is_empty() {
                    continue;
                }
                let (text, token) = queue.remove(pick % queue.len());
                let reader = if from_alice { &mut bob } else { &mut alice };
                prop_assert_eq!(reader.read(&token), text);
                prop_assert_eq!(reader.error(&token), ShareError::Replay);
            }
        }
        for (from_alice, queue) in [(true, &transit[1]), (false, &transit[0])] {
            let reader = if from_alice { &mut bob } else { &mut alice };
            for (text, token) in queue.iter().rev() {
                prop_assert_eq!(&reader.read(token), text);
            }
        }
    }

    #[test]
    fn entree_hostile_sans_panique(text in ".{0,200}", bytes in proptest::collection::vec(any::<u8>(), 0..3000)) {
        use base64::Engine;
        let mut phone = Phone::new("hostile");
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        prop_assert!(phone.receive(&text).is_err());
        let token = format!("[[BROCOLIS:v4:{encoded}]]");
        prop_assert!(phone.receive(&token).is_err());
        let _ = PublicBundle::parse(&encoded);
        let _ = PublicBundle::parse(&text);
    }
}
