//! Les messages reçus qui attendent d'être rangés.

use super::sharing::{Person, pair, text};
use crate::testing::*;
use crate::{Body, Delivery, ErrorCode, IdentityChange, Trust, WAITING_DAYS, WAITING_MAX, WaitingContent};
use keyforge_domain::{EventKind, Id, ItemKind, Message, Millis};
use keyforge_testkit::{NOW, login};
use std::fs;

/// Une app tuée entre l'ouverture d'un message et son rangement ne perd rien.
#[test]
fn un_message_ouvert_attend_son_rangement() {
    let (mut ada, to_bob, mut bob, to_ada) = pair();
    let token = ada.write(to_bob, "le code est 4821");
    let received = bob.read(&token).unwrap();
    let mut bob = bob.reopen(later(5));
    assert_eq!(code(bob.read(&token)), ErrorCode::Replay);

    let waiting = bob.test.session.waiting_messages().unwrap();
    assert_eq!(waiting.len(), 1);
    let summary = &waiting[0];
    assert_eq!((summary.id, summary.identity, summary.received_at), (received.waiting, bob.me, NOW));
    assert_eq!(summary.expires_at, NOW.plus_days(WAITING_DAYS));
    assert_eq!((&summary.content, summary.sender.trust), (&WaitingContent::Text, Trust::Unverified(to_ada)));
    assert!(!format!("{waiting:?}").contains("4821"));
    assert!(!format!("{:?}", bob.test.session.engine().unwrap().all::<Message>().unwrap()).contains("4821"));
    assert_eq!(bob.test.session.waiting_message(summary.id).unwrap(), received);

    bob.test.session.settle_message(summary.id, NOW).unwrap();
    assert_eq!(bob.last_event(), (EventKind::MessageSettled, None));
    assert!(bob.test.session.waiting_messages().unwrap().is_empty());
    assert_eq!(code(bob.test.session.waiting_message(received.waiting)), ErrorCode::NotFound);
    assert_eq!(code(bob.test.session.settle_message(received.waiting, NOW)), ErrorCode::NotFound);
}

#[test]
fn entree_et_fichier_attendent_aussi() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let home = ada.test.home();
    let item = ada.test.save(login(home, "Banque", "ada", "s3cret", "https://banque.example"));
    let sent = ada.test.session.send_item(ada.me, to_bob, item, Delivery::default(), NOW).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("relevé.pdf");
    fs::write(&source, b"contenu").unwrap();
    let mime = "application/pdf";
    let delivery = Delivery::default();
    let file = ada.test.session.send_file(ada.me, to_bob, &source, mime, dir.path(), delivery, NOW).unwrap();
    bob.read_at(&sent.token, later(1)).unwrap();
    bob.read_at(&file.message.token, later(2)).unwrap();

    let mut bob = bob.reopen(later(3));
    let waiting = bob.test.session.waiting_messages().unwrap();
    let blob_name = file.path.file_name().unwrap().to_str().unwrap().to_owned();
    let expected =
        WaitingContent::File { file_name: "relevé.pdf".into(), mime: mime.into(), size: 7, blob_name };
    assert_eq!(waiting[0].content, expected, "le plus récent d'abord");
    assert_eq!(waiting[1].content, WaitingContent::Item { title: "Banque".into(), kind: ItemKind::Login });
    assert!(!format!("{waiting:?}").contains("s3cret"));

    let vault = bob.test.home();
    let Body::File(shared) = bob.test.session.waiting_message(waiting[0].id).unwrap().body else {
        panic!("pas un fichier")
    };
    let document = bob.test.session.accept_file(&shared, &file.path, vault, NOW).unwrap();
    bob.test.session.verify_document(document).unwrap();
    let Body::Item(shared) = bob.test.session.waiting_message(waiting[1].id).unwrap().body else {
        panic!("pas une entrée")
    };
    let id = bob.test.session.accept_item(&shared, vault, NOW).unwrap();
    assert_eq!(password(&bob.test.session.item(id).unwrap()), "s3cret");
}

/// L'expéditeur est reconnu d'après les contacts du moment.
#[test]
fn expediteur_d_aujourd_hui() {
    let (mut ada, mut bob) = (Person::new("Ada"), Person::new("Bob"));
    let to_bob = ada.meets(&bob);
    let token = ada.write(to_bob, "un");
    bob.read(&token).unwrap();
    let trust = |bob: &Person| bob.test.session.waiting_messages().unwrap()[0].sender.trust;
    assert_eq!(trust(&bob), Trust::Unknown);
    let to_ada = bob.meets(&ada);
    let fingerprint = bob.test.session.contact(to_ada).unwrap().fingerprint;
    bob.test.session.verify_contact(to_ada, &fingerprint, NOW).unwrap();
    assert_eq!(trust(&bob), Trust::Verified(to_ada));
    // Révoqué depuis : son état le dit, et le message reste lisible.
    bob.test.session.revoke_contact(to_ada, NOW).unwrap();
    assert_eq!(trust(&bob), Trust::Unverified(to_ada));
    // Le contact a changé d'identité : ce n'est plus lui qui a écrit.
    bob.test.session.reinstate_contact(to_ada, NOW).unwrap();
    let other = Person::new("Autre téléphone").bundle();
    bob.test.session.update_contact_bundle(to_ada, &other, IdentityChange::Accept, NOW).unwrap();
    assert_eq!(trust(&bob), Trust::Unknown);
    bob.test.session.delete_identity(bob.me, NOW).unwrap();
    assert_eq!(text(&bob.test.session.waiting_message(waiting_id(&bob)).unwrap()), "un");

    let me = ada.test.session.add_contact("Moi", &ada.bundle(), NOW).unwrap();
    let note = ada.write_as(me, "à moi", Delivery::Standalone, NOW).unwrap();
    assert_eq!(ada.read(&note).unwrap().sender.trust, Trust::Myself);
    assert_eq!(trust(&ada), Trust::Myself);
}

fn waiting_id(person: &Person) -> Id {
    person.test.session.waiting_messages().unwrap()[0].id
}

/// Trop de messages en attente : le suivant n'est pas ouvert, donc pas perdu.
#[test]
fn le_nombre_est_borne_sans_perte() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let first = ada.write(to_bob, "un");
    let received = bob.read(&first).unwrap();
    let model = bob.test.session.engine().unwrap().get::<Message>(received.waiting).unwrap().unwrap();
    let fill = |change: &mut crate::change::Change<'_, '_>| {
        for _ in 1..WAITING_MAX {
            change.tx.put(&Message { id: Id::random(), ..model.clone() })?;
        }
        change.log(EventKind::ShareReceived, None, None)
    };
    bob.test.session.change(NOW, fill).unwrap();
    let second = ada.write(to_bob, "deux");
    let generation = bob.test.session.generation();
    assert_eq!(code(bob.read(&second)), ErrorCode::Refused);
    assert_eq!(bob.test.session.generation(), generation);
    bob.test.session.settle_message(received.waiting, NOW).unwrap();
    assert_eq!(text(&bob.read(&second).unwrap()), "deux");
}

/// Un message oublié finit par partir, et le journal le dit.
#[test]
fn l_age_est_borne_et_annonce() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let (one, two) = (ada.write(to_bob, "un"), ada.write(to_bob, "deux"));
    bob.read(&one).unwrap();
    // L'app s'ouvre chaque mois : son horloge est crédible.
    let mut bob = (1..=4).fold(bob, |bob, month| bob.reopen(NOW.plus_days(20 * month)));
    bob.read_at(&two, NOW.plus_days(80)).unwrap();
    let bob = bob.reopen(NOW.plus_days(WAITING_DAYS - 1));
    assert_eq!(bob.test.session.waiting_messages().unwrap().len(), 2);
    // L'échéance se vérifie une semaine.
    let bob = bob.reopen(NOW.plus_days(WAITING_DAYS)).reopen(NOW.plus_days(WAITING_DAYS + 6));
    assert_eq!(bob.test.session.waiting_messages().unwrap().len(), 2);
    let bob = bob.reopen(NOW.plus_days(WAITING_DAYS + 7));
    let left = bob.test.session.waiting_messages().unwrap();
    assert_eq!((left.len(), left[0].received_at), (1, NOW.plus_days(80)));
    let journal = bob.test.session.journal();
    let expired: Vec<_> = journal.iter().filter(|event| event.kind == EventKind::MessageExpired).collect();
    assert_eq!((expired.len(), expired[0].count), (1, Some(1)));
    // Une horloge qui saute ne les emporte pas.
    let bob = bob.reopen(NOW.plus_days(4_000));
    assert_eq!(bob.test.session.waiting_messages().unwrap().len(), 1);
}

/// L'app se rouvre plusieurs fois par jour : une horloge fausse une heure la voit donc s'ouvrir deux fois.
#[test]
fn une_horloge_en_avance_n_emporte_rien() {
    let (mut ada, to_bob, mut bob, _) = pair();
    let token = ada.write(to_bob, "un");
    bob.read(&token).unwrap();
    let wrong = NOW.plus_days(200);
    let bob = (0..3).fold(bob, |bob, minute| bob.reopen(Millis(wrong.0 + minute * 60_000)));
    let bob = bob.reopen(later(5));
    assert_eq!(text(&bob.test.session.waiting_message(waiting_id(&bob)).unwrap()), "un");
}

/// Une pile vide remet l'horloge des années en arrière : le message reçu ce jour-là n'est pas vieux de
/// vingt ans quand elle se remet à l'heure.
#[test]
fn une_horloge_en_retard_n_emporte_rien() {
    let (mut ada, to_bob, bob, _) = pair();
    let token = ada.write(to_bob, "un");
    let bob = bob.reopen(NOW.plus_days(1)).reopen(NOW.plus_days(9));
    let reset = Millis(978_307_200_000);
    let mut bob = bob.reopen(reset);
    bob.read_at(&token, reset).unwrap();
    let bob = (10..13).fold(bob, |bob, day| bob.reopen(NOW.plus_days(day)));
    assert_eq!(text(&bob.test.session.waiting_message(waiting_id(&bob)).unwrap()), "un");
    // Il attend ensuite comme les autres.
    let bob = [30, 55, 80, 105, 113].into_iter().fold(bob, |bob, day| bob.reopen(NOW.plus_days(day)));
    assert!(bob.test.session.waiting_messages().unwrap().is_empty());
}

/// Une sauvegarde ne les contient pas, et le dit ; une restauration n'y touche pas.
#[test]
fn ni_sauvegardes_ni_effaces_par_une_restauration() {
    use super::backup::{PHRASE, request};
    use crate::{BackupScope, KeyCost};
    use keyforge_recovery::Strategy;
    let (mut ada, to_bob, mut bob, _) = pair();
    let token = ada.write(to_bob, "un");
    let path = bob.test.dir.path().join("copie.keyforge");
    let back_up = |bob: &mut Person| {
        bob.test.session.create_backup(&path, PHRASE, &request(BackupScope::Complete), NOW).unwrap()
    };
    assert_eq!(back_up(&mut bob).waiting_messages, 0);
    bob.read(&token).unwrap();
    assert_eq!(back_up(&mut bob).waiting_messages, 1);
    let backup = bob.test.session.open_backup(&path, PHRASE, KeyCost::LIMIT, NOW).unwrap();
    bob.test.session.restore_backup(&backup, Strategy::Replace, NOW).unwrap();
    assert_eq!(text(&bob.test.session.waiting_message(waiting_id(&bob)).unwrap()), "un");
}
