use crate::session::Source;
use crate::testing::disk::{Fault, FaultyDisk};
use crate::testing::*;
use crate::{
    Body, Delivery, ErrorCode, IdentityChange, NewIdentityKind, ReceivedMessage, Result, Session, SharedFile,
    SharedItem, Trust,
};
use keyforge_domain::{
    ContactStatus, Document, EventKind, FileRecord, Id, Item, Millis, Payload, RecoveryCode, RecoveryCodes,
    SecretBytes, SecretString, ShareSession,
};
use keyforge_files::{BlobStore, FilesError, NewFile};
use keyforge_testkit::{NOW, login, note};
use std::fs;
use std::path::Path;

/// Quelqu'un : son coffre et son identité Brocolis.
pub(super) struct Person {
    pub(super) test: TestSession,
    pub(super) me: Id,
}

impl Person {
    pub(super) fn new(name: &str) -> Self {
        let mut test = session();
        let me = test.session.create_identity(name, NewIdentityKind::Brocolis, NOW).unwrap();
        Person { test, me }
    }

    pub(super) fn bundle(&self) -> String {
        self.test.session.identity_public_key(self.me).unwrap()
    }

    /// Ajoute `other` à ses contacts.
    pub(super) fn meets(&mut self, other: &Person) -> Id {
        self.test.session.add_contact("Contact", &other.bundle(), NOW).unwrap()
    }

    pub(super) fn write(&mut self, to: Id, text: &str) -> String {
        self.write_as(to, text, Delivery::Conversation, NOW).unwrap()
    }

    pub(super) fn write_as(&mut self, to: Id, text: &str, delivery: Delivery, now: Millis) -> Result<String> {
        Ok(self.test.session.send_text(self.me, to, &text.into(), delivery, now)?.token)
    }

    pub(super) fn read(&mut self, token: &str) -> Result<ReceivedMessage> {
        self.read_at(token, NOW)
    }

    pub(super) fn read_at(&mut self, token: &str, now: Millis) -> Result<ReceivedMessage> {
        self.test.session.receive(token, now)?.remove(0)
    }

    pub(super) fn reopen(self, now: Millis) -> Self {
        Person { test: self.test.reopen(now), me: self.me }
    }

    pub(super) fn sessions(&self) -> usize {
        self.test.session.share_sessions().unwrap().len()
    }

    pub(super) fn last_event(&self) -> (EventKind, Option<Id>) {
        let last = self.test.session.journal().last().unwrap();
        (last.kind, last.subject)
    }
}

/// Ada et Bob, chacun ayant l'autre pour contact.
pub(super) fn pair() -> (Person, Id, Person, Id) {
    let (mut ada, mut bob) = (Person::new("Ada"), Person::new("Bob"));
    let (to_bob, to_ada) = (ada.meets(&bob), bob.meets(&ada));
    (ada, to_bob, bob, to_ada)
}

pub(super) fn text(received: &ReceivedMessage) -> &str {
    match &received.body {
        Body::Text(text) => text.expose(),
        _ => panic!("pas un texte"),
    }
}

fn file_count(directory: &Path) -> usize {
    fs::read_dir(directory).unwrap().count()
}

#[test]
fn conversation_a_travers_les_lancements() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    for turn in 0..3 {
        let question = ada.write(to_bob, "question");
        assert_eq!(ada.last_event(), (EventKind::ShareSent, Some(to_bob)));
        let received = bob.read(&question).unwrap();
        assert_eq!((text(&received), received.identity), ("question", bob.me));
        assert_eq!(received.sender.trust, Trust::Unverified(to_ada));
        assert_eq!(bob.last_event(), (EventKind::ShareReceived, Some(to_ada)));
        let answer = bob.write(to_ada, "réponse");
        assert_eq!(text(&ada.read(&answer).unwrap()), "réponse");
        assert_eq!((ada.sessions(), bob.sessions()), (1, 1), "tour {turn}");
        (ada, bob) = (ada.reopen(later(turn)), bob.reopen(later(turn)));
        assert_eq!(code(bob.read(&question)), ErrorCode::Replay);
    }
    assert!(bob.test.session.journal().iter().any(|event| event.kind == EventKind::ShareRejected));
    let contact = bob.test.session.contact(to_ada).unwrap();
    assert_eq!(contact.last_message_at, Some(NOW));
}

/// Chaque message est lu avec l'état laissé par le précédent.
#[test]
fn plusieurs_messages_d_un_coup() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let (one, two) = (ada.write(to_bob, "un"), ada.write(to_bob, "deux"));
    let altered = one.replace("]]", "A]]");
    let pasted = format!("Voici :\n{one}\net {altered} puis {two}\n{one}\nBonne journée");
    let read = bob.test.session.receive(&pasted, NOW).unwrap();
    let texts: Vec<_> = read.iter().map(|r| r.as_ref().map(text).map_err(|e| e.code)).collect();
    assert_eq!((texts[0], texts[2], texts[3]), (Ok("un"), Ok("deux"), Err(ErrorCode::Replay)));
    assert!(texts[1].is_err());
    assert_eq!((texts.len(), bob.sessions()), (4, 1));
    for nothing in ["", "bonjour", "[[BROCOLIS:v4:", "]][[BROCOLIS"] {
        assert_eq!(code(bob.test.session.receive(nothing, NOW)), ErrorCode::Invalid);
    }
    let flood = "[[BROCOLIS:v4:AAAA]]".repeat(65);
    assert_eq!(code(bob.test.session.receive(&flood, NOW)), ErrorCode::TooLarge);
}

#[test]
fn contact_verifie_revoque_reintegre() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    let contact = bob.test.session.contact(to_ada).unwrap();
    assert_eq!(contact.status, ContactStatus::Unverified);
    let wrong = bob.test.session.verify_contact(to_ada, "0000-0000-0000-0000", NOW);
    assert_eq!(code(wrong), ErrorCode::FingerprintMismatch);
    let compared = contact.fingerprint.to_lowercase().replace('-', " ");
    bob.test.session.verify_contact(to_ada, &compared, later(1)).unwrap();
    let token = ada.write(to_bob, "x");
    assert_eq!(bob.read(&token).unwrap().sender.trust, Trust::Verified(to_ada));

    bob.test.session.revoke_contact(to_ada, NOW).unwrap();
    assert_eq!(bob.last_event(), (EventKind::ContactRevoked, Some(to_ada)));
    let token = ada.write(to_bob, "y");
    assert_eq!(code(bob.read(&token)), ErrorCode::NotUsable);
    assert_eq!(bob.last_event(), (EventKind::ShareRejected, Some(to_ada)));
    assert_eq!(code(bob.write_as(to_ada, "z", Delivery::default(), NOW)), ErrorCode::NotUsable);
    let bundle = ada.bundle();
    assert_eq!(code(bob.test.session.add_contact("Encore", &bundle, NOW)), ErrorCode::NotUsable);
    assert_eq!(
        code(bob.test.session.update_contact_bundle(to_ada, &bundle, IdentityChange::Accept, NOW)),
        ErrorCode::NotUsable
    );

    // Un refus n'a rien consommé : le message se lit une fois la révocation levée.
    bob.test.session.reinstate_contact(to_ada, NOW).unwrap();
    let received = bob.read(&token).unwrap();
    assert_eq!((text(&received), received.sender.trust), ("y", Trust::Unverified(to_ada)));

    // Réintégrer un contact en règle ne lui retire pas sa vérification.
    bob.test.session.verify_contact(to_ada, &compared, NOW).unwrap();
    bob.test.session.reinstate_contact(to_ada, NOW).unwrap();
    assert_eq!(bob.test.session.contact(to_ada).unwrap().status, ContactStatus::Verified);
}

#[test]
fn paquets_de_cles() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    let info = bob.test.session.read_bundle(&format!("Mon paquet : {}", ada.bundle())).unwrap();
    assert_eq!((info.contact, info.identity), (Some(to_ada), None));
    assert_eq!(info.fingerprint, ada.test.session.identity(ada.me).unwrap().fingerprint);
    assert_eq!(bob.test.session.read_bundle(&bob.bundle()).unwrap().identity, Some(bob.me));
    assert_eq!(code(bob.test.session.read_bundle("rien")), ErrorCode::Damaged);
    assert_eq!(code(bob.test.session.add_contact("Ada", &ada.bundle(), NOW)), ErrorCode::AlreadyExists);
    assert_eq!(code(bob.test.session.add_contact(" ", &Person::new("C").bundle(), NOW)), ErrorCode::Invalid);

    let compared = info.fingerprint;
    bob.test.session.verify_contact(to_ada, &compared, NOW).unwrap();
    let token = ada.write(to_bob, "x");
    bob.read(&token).unwrap();
    // Clés pré-signées neuves, même identité : la vérification et la conversation restent.
    ada.test.session.rotate_prekeys(ada.me, NOW).unwrap();
    let mut update =
        |bundle: &str, change| bob.test.session.update_contact_bundle(to_ada, bundle, change, NOW);
    assert!(!update(&ada.bundle(), IdentityChange::Refuse).unwrap());
    // Une autre identité : refusée, puis acceptée après avertissement.
    let renewed = ada.test.session.renew_identity(ada.me, NOW).unwrap();
    let bundle = ada.test.session.identity_public_key(renewed).unwrap();
    assert_eq!(code(update(&bundle, IdentityChange::Refuse)), ErrorCode::FingerprintMismatch);
    assert_eq!(bob.test.session.contact(to_ada).unwrap().status, ContactStatus::Verified);
    assert_eq!(bob.sessions(), 1);
    assert!(bob.test.session.update_contact_bundle(to_ada, &bundle, IdentityChange::Accept, NOW).unwrap());
    assert_eq!(bob.test.session.contact(to_ada).unwrap().status, ContactStatus::Unverified);
    assert_eq!(bob.sessions(), 0);
}

#[test]
fn renommer_et_supprimer_un_contact() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    bob.test.session.rename_contact(to_ada, " Ada L. ", later(1)).unwrap();
    let generation = bob.test.session.generation();
    bob.test.session.rename_contact(to_ada, "Ada L.", later(2)).unwrap();
    assert_eq!(bob.test.session.generation(), generation);
    assert_eq!(bob.test.session.contacts().unwrap()[0].name, "Ada L.");
    assert_eq!(code(bob.test.session.rename_contact(to_ada, "", NOW)), ErrorCode::Invalid);

    let token = ada.write(to_bob, "un");
    bob.read(&token).unwrap();
    bob.test.session.delete_contact(to_ada, NOW).unwrap();
    assert_eq!((bob.test.session.contacts().unwrap().len(), bob.sessions()), (0, 0));
    assert_eq!(code(bob.read(&token)), ErrorCode::Replay, "la clé se souvient");
    let token = ada.write_as(to_bob, "deux", Delivery::Standalone, NOW).unwrap();
    assert_eq!(bob.read(&token).unwrap().sender.trust, Trust::Unknown);
    assert_eq!(code(bob.test.session.delete_contact(to_ada, NOW)), ErrorCode::NotFound);
}

/// Un inconnu peut écrire ; ajouté ensuite, sa conversation continue.
#[test]
fn expediteur_inconnu_puis_ajoute() {
    let (mut ada, mut bob) = (Person::new("Ada"), Person::new("Bob"));
    let to_bob = ada.meets(&bob);
    let token = ada.write(to_bob, "un");
    let received = bob.read(&token).unwrap();
    assert_eq!(received.sender.trust, Trust::Unknown);
    assert_eq!(bob.last_event(), (EventKind::ShareReceived, None));
    assert_eq!(bob.test.session.share_sessions().unwrap()[0].contact, None);
    let info = bob.test.session.read_bundle(&ada.bundle()).unwrap();
    assert_eq!(info.exchange_fingerprint, received.sender.exchange_fingerprint);
    let to_ada = bob.meets(&ada);
    // Une fois ajouté, le contact porte la même : ses vieux messages se rattachent à lui.
    let known = bob.test.session.contact(to_ada).unwrap();
    assert_eq!(known.exchange_fingerprint, Some(info.exchange_fingerprint));
    assert_eq!(bob.test.session.share_sessions().unwrap()[0].contact, Some(to_ada));
    let answer = bob.write(to_ada, "deux");
    assert_eq!(text(&ada.read(&answer).unwrap()), "deux");
    assert_eq!((ada.sessions(), bob.sessions()), (1, 1));
}

#[test]
fn une_identite_remplacee_lit_encore_une_revoquee_non() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    let (first, second) = (ada.write(to_bob, "un"), ada.write(to_bob, "deux"));
    let late = ada.write_as(to_bob, "tard", Delivery::Standalone, NOW).unwrap();
    let old = bob.me;
    bob.me = bob.test.session.renew_identity(old, NOW).unwrap();
    // À l'ouverture suivante, l'ancienne n'est pas renouvelée, seulement purgée.
    let mut bob = bob.reopen(NOW.plus_days(20));
    let received = bob.read_at(&first, NOW.plus_days(20)).unwrap();
    assert_eq!((text(&received), received.identity), ("un", old));
    let refused = bob.test.session.send_text(old, to_ada, &"x".into(), Delivery::default(), NOW);
    assert_eq!(code(refused), ErrorCode::NotUsable);

    bob.test.session.revoke_identity(old, "téléphone perdu", NOW).unwrap();
    assert_eq!(code(bob.read(&second)), ErrorCode::NotForMe);
    assert_eq!(code(bob.read(&late)), ErrorCode::NotForMe);
    // Supprimer l'identité emporte ses conversations.
    assert_eq!(bob.sessions(), 1);
    bob.test.session.delete_identity(old, NOW).unwrap();
    assert_eq!(bob.sessions(), 0);
}

#[test]
fn partager_une_entree() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let home = ada.test.home();
    let mut item = login(home, "Banque", "ada", "s3cret", "https://banque.example");
    item.tags = vec!["privé".into()];
    let item = ada.test.save(item);
    let sent = ada.test.session.send_item(ada.me, to_bob, item, Delivery::default(), NOW).unwrap();
    assert!(sent.recipient_unverified);
    let kinds: Vec<_> =
        ada.test.session.journal().iter().rev().take(2).map(|e| (e.kind, e.subject)).collect();
    assert_eq!(kinds, [(EventKind::ShareSent, Some(to_bob)), (EventKind::SecretAccessed, Some(item))]);

    let Body::Item(shared) = bob.read(&sent.token).unwrap().body else { panic!("pas une entrée") };
    let work = bob.test.vault("Travail");
    let id = bob.test.session.accept_item(&shared, work, later(5)).unwrap();
    let accepted = bob.test.session.item(id).unwrap();
    assert_eq!((accepted.vault, accepted.title.as_str(), password(&accepted)), (work, "Banque", "s3cret"));
    assert_eq!((accepted.created_at, accepted.tags.len()), (later(5), 0));
    assert_ne!(id, item);
    assert_eq!(code(bob.test.session.accept_item(&shared, Id::random(), NOW)), ErrorCode::NotFound);

    // Directement archivée, elle n'est à aucun moment dans le remplissage automatique.
    let quiet = bob.test.session.accept_item_archived(&shared, work, later(6)).unwrap();
    assert_eq!(bob.last_event(), (EventKind::ItemCreated, Some(quiet)));
    assert!(bob.test.session.item(quiet).unwrap().archived);
    let offered = bob.test.session.autofill_identities().unwrap();
    assert_eq!(offered.iter().map(|offer| offer.item).collect::<Vec<_>>(), [id]);
    assert_eq!(bob.test.session.set_archived(&[quiet], false, NOW).unwrap(), 1);

    // Un code de validation illisible, repris d'un import par l'expéditeur, est gardé.
    let mut odd = *shared;
    if let Payload::Login(login) = &mut odd.payload {
        login.otp = Some("illisible".into());
    }
    assert!(bob.test.session.accept_item(&odd, work, NOW).is_ok());
    let empty = SharedItem { title: " ".into(), ..odd };
    assert_eq!(code(bob.test.session.accept_item(&empty, work, NOW)), ErrorCode::Invalid);
}

#[test]
fn les_codes_de_secours_utilises_restent_ici() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let codes = ["un", "deux"].map(|code| RecoveryCode { code: code.into(), used_at: None }).to_vec();
    let payload = Payload::Recovery(RecoveryCodes { service: "Forge".into(), codes });
    let home = ada.test.home();
    let item = ada.test.save(Item::new(home, "Secours", payload, NOW));
    ada.test.session.use_recovery_code(item, Some(0), NOW).unwrap();
    let sent = ada.test.session.send_item(ada.me, to_bob, item, Delivery::default(), NOW).unwrap();
    let Body::Item(shared) = bob.read(&sent.token).unwrap().body else { panic!("pas une entrée") };
    let Payload::Recovery(received) = shared.payload else { panic!("pas des codes") };
    assert_eq!(received.codes.iter().map(|c| c.code.expose()).collect::<Vec<_>>(), ["deux"]);
}

#[test]
fn partager_un_fichier() {
    let (mut ada, to_bob, mut bob, _) = pair();
    // Plus d'un bloc.
    let content: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
    let (out, inbox) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let source = inbox.path().join("relevé.pdf");
    fs::write(&source, &content).unwrap();
    let mut send = |source: &Path, now| {
        let delivery = Delivery::default();
        ada.test.session.send_file(ada.me, to_bob, source, "application/pdf", out.path(), delivery, now)
    };
    let sent = send(&source, NOW).unwrap();
    assert!(!sent.path.to_string_lossy().contains("relevé"));
    assert_eq!(code(send(&inbox.path().join("absent"), NOW)), ErrorCode::NotFound);
    assert_eq!(file_count(out.path()), 1);

    let Body::File(file) = bob.read(&sent.message.token).unwrap().body else { panic!("pas un fichier") };
    let destination = inbox.path().join("copie.pdf");
    bob.test.session.export_received_file(&file, &sent.path, &destination).unwrap();
    assert_eq!(fs::read(&destination).unwrap(), content);

    let home = bob.test.home();
    let id = bob.test.session.accept_file(&file, &sent.path, home, later(1)).unwrap();
    let Payload::Document(document) = bob.test.session.item(id).unwrap().payload else {
        panic!("pas un document")
    };
    assert_eq!((document.file_name.as_str(), document.size), ("relevé.pdf", 70_000));
    assert_ne!(document.file, file.blob, "l'expéditeur ne choisit pas l'identifiant");
    let record =
        |session: &Session, id: Id| session.engine().unwrap().get::<FileRecord>(id).unwrap().unwrap();
    let stored = record(&bob.test.session, document.file);
    assert_eq!(bob.test.session.blobs().read(&stored).unwrap().expose(), content);

    // Et le document repart vers quelqu'un d'autre, sans passer en clair par le disque.
    let mut carol = Person::new("Carol");
    let to_carol = bob.meets(&carol);
    let sent =
        bob.test.session.send_document(bob.me, to_carol, id, out.path(), Delivery::default(), NOW).unwrap();
    let Body::File(file) = carol.read(&sent.message.token).unwrap().body else { panic!("pas un fichier") };
    assert_ne!(file.key, stored.key);
    carol.test.session.export_received_file(&file, &sent.path, &destination).unwrap();
    assert_eq!(fs::read(&destination).unwrap(), content);
    let memo = bob.test.save(note(home, "Mémo", "x"));
    let refused =
        bob.test.session.send_document(bob.me, to_carol, memo, out.path(), Delivery::default(), NOW);
    assert_eq!(code(refused), ErrorCode::Refused);
}

/// Quoi qu'il arrive au fichier joint ou à l'envoi, aucun reste : ni clair, ni chiffré sans clé.
#[test]
fn fichier_abime_ou_envoi_refuse() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let out = tempfile::tempdir().unwrap();
    let source = ada.test.dir.path().join("a.txt");
    fs::write(&source, vec![7u8; 70_000]).unwrap();
    let delivery = Delivery::default();
    let sent = ada.test.session.send_file(ada.me, to_bob, &source, "", out.path(), delivery, NOW).unwrap();
    let Body::File(file) = bob.read(&sent.message.token).unwrap().body else { panic!("pas un fichier") };
    let good = fs::read(&sent.path).unwrap();
    let home = bob.test.home();
    let blobs = bob.test.dir.path().join("blobs");
    let destination = bob.test.dir.path().join("sortie");
    let generation = bob.test.session.generation();
    for (at, cut) in [(0, 0), (40, 0), (good.len() - 1, 0), (0, 1), (0, 65_000), (0, good.len())] {
        let mut bad = good.clone();
        bad[at] ^= u8::from(cut == 0);
        bad.truncate(good.len() - cut);
        fs::write(&sent.path, &bad).unwrap();
        assert_eq!(code(bob.test.session.accept_file(&file, &sent.path, home, NOW)), ErrorCode::Damaged);
        let exported = bob.test.session.export_received_file(&file, &sent.path, &destination);
        assert_eq!(code(exported), ErrorCode::Damaged);
        assert!(!destination.exists() && file_count(&blobs) == 0);
    }
    fs::write(&sent.path, &good).unwrap();
    let nowhere = bob.test.session.accept_file(&file, &sent.path, Id::random(), NOW);
    assert_eq!(code(nowhere), ErrorCode::NotFound);
    let huge = SharedFile { size: u64::MAX, ..file.clone() };
    assert_eq!(code(bob.test.session.accept_file(&huge, &sent.path, home, NOW)), ErrorCode::Damaged);
    assert_eq!((bob.test.session.generation(), file_count(&blobs)), (generation, 0));

    ada.test.session.revoke_contact(to_bob, NOW).unwrap();
    let refused = ada.test.session.send_file(ada.me, to_bob, &source, "", out.path(), delivery, NOW);
    assert_eq!(code(refused), ErrorCode::NotUsable);
    assert_eq!(file_count(out.path()), 1);

    // Un document dont le chiffré est abîmé : la vraie cause, pas une panne du disque.
    let id = bob.test.session.accept_file(&file, &sent.path, home, NOW).unwrap();
    let Payload::Document(document) = bob.test.session.item(id).unwrap().payload else {
        panic!("pas un document")
    };
    let path = blobs.join(format!("{}.kfb", document.file));
    let mut bytes = fs::read(&path).unwrap();
    bytes[66_000] ^= 1;
    fs::write(&path, bytes).unwrap();
    let to_ada = bob.test.session.contacts().unwrap()[0].id;
    let refused = bob.test.session.send_document(bob.me, to_ada, id, out.path(), delivery, NOW);
    assert_eq!(code(refused), ErrorCode::Damaged);
    assert_eq!(file_count(out.path()), 1);
}

#[test]
fn conversations_et_leur_fin() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    let token = ada.write(to_bob, "un");
    bob.read(&token).unwrap();
    let sessions = bob.test.session.share_sessions().unwrap();
    assert_eq!((sessions[0].contact, sessions[0].identity), (Some(to_ada), bob.me));
    bob.test.session.end_share_session(sessions[0].id, NOW).unwrap();
    assert_eq!(bob.last_event(), (EventKind::ContactUpdated, Some(to_ada)));
    assert_eq!(code(bob.test.session.end_share_session(sessions[0].id, NOW)), ErrorCode::NotFound);
    // La fin d'une conversation ne permet pas de rejouer ses messages.
    assert_eq!(code(bob.read(&token)), ErrorCode::Replay);
    let fresh = bob.write(to_ada, "deux");
    assert_eq!(text(&ada.read(&fresh).unwrap()), "deux");
}

/// Un inconnu qui n'écrit plus ne laisse rien ; un contact garde sa dernière conversation.
#[test]
fn menage_des_conversations_a_l_ouverture() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let mut stranger = Person::new("Inconnu");
    let target = stranger.meets(&bob);
    let (known, unknown) = (ada.write(to_bob, "un"), stranger.write(target, "deux"));
    bob.read(&known).unwrap();
    bob.read(&unknown).unwrap();
    let bob = bob.reopen(NOW.plus_days(100));
    assert_eq!(bob.sessions(), 2);
    let bob = bob.reopen(NOW.plus_days(200));
    assert_eq!(bob.sessions(), 1);
    assert!(bob.test.session.share_sessions().unwrap()[0].contact.is_some());
}

/// Le disque tombe à chaque étape possible d'une réception : ou le contenu est rendu et le
/// rejouer est refusé, ou il ne l'est pas et le message se lit encore.
#[test]
fn panne_pendant_une_reception() {
    let (mut ada, to_bob, bob, _) = pair();
    let token = ada.write(to_bob, "x");
    let (dir, keys, generation) = bob.test.close();
    let bytes = fs::read(dir.path().join("keyforge.redb")).unwrap();
    let (mut read, mut kept) = (0, 0);
    for step in 0.. {
        let disk = FaultyDisk::new(bytes.clone());
        let open = |expected| {
            Session::open_source(dir.path(), Source::Disk(disk.clone()), &keys, Some(expected), NOW).unwrap()
        };
        let mut session = open(generation);
        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        disk.heal_on_failure();
        let first = session.receive(&token, NOW).unwrap().remove(0);
        let faulty = disk.heal() > step;
        let last = session.generation();
        drop(session);
        let mut session = open(last);
        // Lu et gardé, ou ni l'un ni l'autre.
        assert_eq!(session.waiting_messages().unwrap().len(), usize::from(first.is_ok()), "{step}");
        let again = session.receive(&token, NOW).unwrap().remove(0);
        assert_eq!(session.waiting_messages().unwrap().len(), 1);
        match first {
            Ok(message) => {
                assert_eq!((text(&message), code(again)), ("x", ErrorCode::Replay));
                read += 1;
            }
            Err(_) => {
                assert_eq!(text(&again.unwrap()), "x");
                kept += 1;
            }
        }
        if !faulty {
            break;
        }
    }
    assert!(read > 0 && kept > 3, "{read} {kept}");
}

/// L'état secret d'une conversation n'est jamais visible hors de sa fiche.
#[test]
fn aucun_secret_dans_les_resumes() {
    let (mut ada, to_bob, ..) = pair();
    let token = ada.write(to_bob, "mot-de-passe-secret");
    let session = &ada.test.session;
    let shown = format!(
        "{:?} {:?} {:?} {:?}",
        session.contacts(),
        session.share_sessions(),
        session.identities(),
        session.engine().unwrap().all::<ShareSession>()
    );
    assert!(
        !shown.contains("mot-de-passe-secret") && !shown.contains("root_key") && !token.contains("secret")
    );
}

/// `keyforge-share` et `keyforge-files` écrivent chacune le format KFB1 (contrat, section 5) :
/// l'une doit lire l'autre, octet pour octet.
#[test]
fn un_seul_format_de_fichier_chiffre() {
    let dir = tempfile::tempdir().unwrap();
    let store = BlobStore::new(dir.path()).unwrap();
    for size in [0, 1, 65_535, 65_536, 65_537, 200_000] {
        let content: Vec<u8> = (0..size).map(|i| (i % 253) as u8).collect();
        // Chiffré par le partage, lu comme un fichier du coffre.
        let mut blob = Vec::new();
        let shared = keyforge_share::seal_file(content.as_slice(), &mut blob, "a.bin", "").unwrap();
        fs::write(dir.path().join(shared.blob_name()), &blob).unwrap();
        let record = FileRecord {
            id: shared.blob,
            vault: Id::random(),
            key: shared.key.clone(),
            file_name: shared.file_name.clone(),
            mime: shared.mime.clone(),
            size: shared.size,
            sha256: shared.sha256.clone(),
            created_at: NOW,
        };
        assert_eq!(store.read(&record).unwrap().expose(), content, "{size}");
        // Une autre clé ou un autre identifiant ne l'ouvre pas.
        let other = FileRecord { key: SecretBytes::from(&[7u8; 32][..]), ..record };
        assert_eq!(store.verify(&other), Err(FilesError::Damaged));

        // Chiffré par le coffre, lu comme un fichier reçu.
        let new = NewFile::new(Id::random(), "b.bin", "", NOW);
        let record = store.import(&mut content.as_slice(), new).unwrap();
        let shared = SharedFile {
            blob: record.id,
            key: record.key.clone(),
            file_name: record.file_name.clone(),
            mime: record.mime.clone(),
            size: record.size,
            sha256: record.sha256.clone(),
        };
        let blob = fs::read(dir.path().join(shared.blob_name())).unwrap();
        let mut clear = Vec::new();
        keyforge_share::open_file(&shared, blob.as_slice(), &mut clear).unwrap();
        assert_eq!(clear, content, "{size}");
    }
}

#[test]
fn envois_refuses() {
    let (mut ada, to_bob, _, _) = pair();
    let signer = ada.test.session.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let mut send = |from, to, text: &str| {
        code(ada.test.session.send_text(from, to, &SecretString::from(text), Delivery::default(), NOW))
    };
    assert_eq!(send(signer, to_bob, "x"), ErrorCode::Refused);
    assert_eq!(send(Id::random(), to_bob, "x"), ErrorCode::NotFound);
    assert_eq!(send(ada.me, Id::random(), "x"), ErrorCode::NotFound);
    assert_eq!(send(ada.me, to_bob, ""), ErrorCode::Invalid);
    assert_eq!(send(ada.me, to_bob, &"x".repeat(300_000)), ErrorCode::TooLarge);
    assert_eq!(ada.sessions(), 0);

    // Une entrée « document » se partage par son fichier.
    let home = ada.test.home();
    let document = Document { file: Id::random(), file_name: "a".into(), mime: String::new(), size: 0 };
    let item = Item::new(home, "Document", Payload::Document(document), NOW);
    let id = item.id;
    ada.test
        .session
        .change(NOW, |change| {
            change.tx.put(&item)?;
            change.log(EventKind::Imported, None, None)
        })
        .unwrap();
    let sent = ada.test.session.send_item(ada.me, to_bob, id, Delivery::default(), NOW);
    assert_eq!(code(sent), ErrorCode::Refused);
}

/// S'écrire à soi-même : l'essai que propose l'app.
#[test]
fn message_a_soi_meme() {
    let mut ada = Person::new("Ada");
    let bundle = ada.bundle();
    let me = ada.test.session.add_contact("Moi", &bundle, NOW).unwrap();
    let token = ada.write(me, "essai");
    let received = ada.read(&token).unwrap();
    assert_eq!((text(&received), received.sender.trust), ("essai", Trust::Myself));
    assert_eq!(code(ada.read(&token)), ErrorCode::Replay);
    assert_eq!(ada.sessions(), 0);
}

/// Le délai ne retire que l'envoi : ce qui arrive encore se lit.
#[test]
fn une_identite_echue_n_envoie_plus_mais_lit() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    let expired = NOW.plus_days(2);
    bob.test.session.set_identity_expiry(bob.me, Some(NOW.plus_days(1)), NOW).unwrap();
    let mut bob = bob.reopen(expired);
    let token = ada.write_as(to_bob, "encore", Delivery::Conversation, expired).unwrap();
    assert_eq!(text(&bob.read_at(&token, expired).unwrap()), "encore");
    let refused = bob.write_as(to_ada, "réponse", Delivery::Conversation, expired);
    assert_eq!(code(refused), ErrorCode::NotUsable);
    bob.test.session.set_identity_expiry(bob.me, None, expired).unwrap();
    let answer = bob.write_as(to_ada, "réponse", Delivery::Conversation, expired).unwrap();
    assert_eq!(text(&ada.read_at(&answer, expired).unwrap()), "réponse");
}

#[test]
fn un_message_d_un_autre_format_le_dit() {
    let mut bob = Person::new("Bob");
    let lines = bob.test.session.journal().len();
    for (pasted, expected, hint) in [
        ("Tiens : [[BROCOLIS:v3:AAAA]]", ErrorCode::Unsupported, "ancien format"),
        ("[[BROCOLIS:v5:AAAA]]", ErrorCode::NewerVersion, "mettre l'application à jour"),
        ("[[BROCOLIS:v4:AAAA", ErrorCode::Invalid, "aucun message"),
    ] {
        let refused = bob.test.session.receive(pasted, NOW).unwrap_err();
        assert_eq!(refused.code, expected, "{pasted}");
        assert!(refused.message.contains(hint), "{refused}");
    }
    assert_eq!(bob.test.session.journal().len(), lines);
}

#[test]
fn la_cle_de_signature_d_un_contact() {
    let (mut ada, _, mut bob, to_ada) = pair();
    let signer = ada.test.session.create_identity("Ada", NewIdentityKind::Signing, NOW).unwrap();
    let signature = ada.test.session.sign_text(signer, "contrat", NOW).unwrap();
    let mine = ada.test.session.verify_text("contrat", &signature).unwrap();
    assert_eq!((mine.identity.unwrap().id, mine.contact), (signer, None));

    // Avant : une clé que personne ne connaît. La vérification rend de quoi la garder.
    let seen = bob.test.session.verify_text("contrat", &signature).unwrap();
    assert_eq!((&seen.identity, &seen.contact), (&None, &None));
    assert_eq!(seen.public_key, ada.test.session.identity_public_key(signer).unwrap());
    let vault = &mut bob.test.session;
    let wrong = vault.set_contact_signing_key(to_ada, &seen.public_key, "0000-0000-0000-0000", NOW);
    assert_eq!(code(wrong), ErrorCode::FingerprintMismatch);
    assert_eq!(
        code(vault.set_contact_signing_key(to_ada, &seen.public_key, "", NOW)),
        ErrorCode::FingerprintMismatch
    );
    assert_eq!(code(vault.set_contact_signing_key(to_ada, "rien", "", NOW)), ErrorCode::Damaged);
    let unknown = vault.set_contact_signing_key(Id::random(), &seen.public_key, &seen.fingerprint, NOW);
    assert_eq!(code(unknown), ErrorCode::NotFound);
    let compared = seen.fingerprint.to_lowercase().replace('-', " ");
    vault.set_contact_signing_key(to_ada, &seen.public_key, &compared, later(1)).unwrap();
    assert_eq!(bob.last_event(), (EventKind::ContactUpdated, Some(to_ada)));
    let generation = bob.test.session.generation();
    bob.test.session.set_contact_signing_key(to_ada, &seen.public_key, &compared, later(2)).unwrap();
    assert_eq!(bob.test.session.generation(), generation, "rien n'a changé");

    let mut bob = bob.reopen(later(3));
    let named = bob.test.session.verify_text("contrat", &signature).unwrap().contact.unwrap();
    assert_eq!((named.id, named.signing_fingerprint.as_ref()), (to_ada, Some(&seen.fingerprint)));
    assert_eq!(named, bob.test.session.contact(to_ada).unwrap());
    // Vérifier une clé de signature ne vérifie pas le paquet de clés.
    assert_eq!(named.status, ContactStatus::Unverified);
    // Une signature fausse ne nomme personne.
    assert_eq!(code(bob.test.session.verify_text("Contrat", &signature)), ErrorCode::Damaged);

    // Un contact renommé, vérifié ou au paquet renouvelé la garde.
    bob.test.session.rename_contact(to_ada, "Ada L.", NOW).unwrap();
    bob.test.session.verify_contact(to_ada, &named.fingerprint, NOW).unwrap();
    ada.test.session.rotate_prekeys(ada.me, NOW).unwrap();
    bob.test.session.update_contact_bundle(to_ada, &ada.bundle(), IdentityChange::Refuse, NOW).unwrap();
    assert!(bob.test.session.contact(to_ada).unwrap().signing_fingerprint.is_some());

    // Révoqué, il est encore nommé, mais ne reçoit plus de clé ; l'oublier reste possible.
    bob.test.session.revoke_contact(to_ada, NOW).unwrap();
    let named = bob.test.session.verify_text("contrat", &signature).unwrap().contact.unwrap();
    assert_eq!(named.status, ContactStatus::Revoked);
    let refused = bob.test.session.set_contact_signing_key(to_ada, &seen.public_key, &compared, NOW);
    assert_eq!(code(refused), ErrorCode::NotUsable);
    // Réintégré, tout se compare de nouveau : sa clé de signature a pu être volée avec le reste.
    bob.test.session.reinstate_contact(to_ada, NOW).unwrap();
    assert_eq!(bob.test.session.verify_text("contrat", &signature).unwrap().contact, None);
    bob.test.session.set_contact_signing_key(to_ada, &seen.public_key, &compared, NOW).unwrap();
    bob.test.session.revoke_contact(to_ada, NOW).unwrap();
    bob.test.session.remove_contact_signing_key(to_ada, NOW).unwrap();
    assert_eq!(bob.last_event(), (EventKind::ContactUpdated, Some(to_ada)));
    assert_eq!(bob.test.session.verify_text("contrat", &signature).unwrap().contact, None);
}

#[test]
fn une_cle_de_signature_n_a_qu_un_titulaire() {
    let (ada, _, mut bob, to_ada) = pair();
    let to_eve = bob.meets(&Person::new("Eve"));
    let vault = &mut bob.test.session;
    let mine = vault.create_identity("Moi", NewIdentityKind::Signing, NOW).unwrap();
    let own = vault.identity_public_key(mine).unwrap();
    let fingerprint = vault.identity(mine).unwrap().fingerprint;
    assert_eq!(
        code(vault.set_contact_signing_key(to_ada, &own, &fingerprint, NOW)),
        ErrorCode::AlreadyExists
    );
    drop(ada);
    let mut other = session();
    let key = |session: &mut Session| {
        let id = session.create_identity("Clé", NewIdentityKind::Signing, NOW).unwrap();
        (session.identity_public_key(id).unwrap(), session.identity(id).unwrap().fingerprint)
    };
    let (first, second) = (key(&mut other.session), key(&mut other.session));
    vault.set_contact_signing_key(to_ada, &first.0, &first.1, NOW).unwrap();
    assert_eq!(
        code(vault.set_contact_signing_key(to_eve, &first.0, &first.1, NOW)),
        ErrorCode::AlreadyExists
    );
    // Une autre remplace la première, qui redevient libre.
    vault.set_contact_signing_key(to_ada, &second.0, &second.1, NOW).unwrap();
    vault.set_contact_signing_key(to_eve, &first.0, &first.1, NOW).unwrap();
}
