//! Ce que l'on colle ou reçoit d'un correspondant : jetons et paquets Brocolis, contenu d'un
//! message authentique, fichier joint.
#![no_main]

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use brocolis_proto::{Device, Session4};
use keyforge_domain::{Contact, Id, KeyMaterial, SecretBytes, ShareSession};
use keyforge_fuzz::{NOW, VAULT, mode};
use keyforge_share::{
    Body, Delivery, PublicBundle, ShareError, SharedFile, add_contact, find_messages, open_file, own_bundle,
    receive, send, update_bundle,
};
use keyforge_testkit::deterministic;
use libfuzzer_sys::fuzz_target;
use std::sync::LazyLock;

struct Pair {
    alice: KeyMaterial,
    bob: KeyMaterial,
    /// Alice et Bob, chacun contact de l'autre.
    contacts: [Contact; 2],
    /// Une session d'Alice vers Bob, pas encore utilisée.
    fresh: Session4,
    /// Celle d'une conversation commencée, chez Alice puis chez Bob.
    ongoing: Session4,
    known: ShareSession,
}

fn device(seed: &str, id: u8) -> (Device, KeyMaterial) {
    let device = Device::generate(&mut deterministic(seed), NOW.seconds(), true);
    let secret = SecretBytes::from(device.to_json().as_bytes());
    let (id, identity) = (Id::from_bytes([id; 16]), Id::from_bytes([id + 1; 16]));
    (device, KeyMaterial { id, identity, secret })
}

static PAIR: LazyLock<Pair> = LazyLock::new(|| {
    let ((alice_device, alice), (_, bob)) = (device("alice", 1), device("bob", 3));
    let contact = |name, key| add_contact(name, &own_bundle(key).unwrap(), &[], &[], NOW).unwrap().contact;
    let contacts = [contact("Alice", &alice), contact("Bob", &bob)];
    let bundle = brocolis_proto::KeyBundle::from_bytes(&contacts[1].bundle).unwrap();
    let mut rng = deterministic("session");
    let fresh = alice_device.initiate4(&bundle, &mut rng).unwrap();
    let first = send(&alice, &contacts[1], &[], &Body::text("un"), Delivery::Conversation, NOW).unwrap();
    let ongoing = Session4::from_json(first.session.as_ref().unwrap().state.expose()).unwrap();
    let known =
        receive(&first.token, std::slice::from_ref(&bob), &[], &contacts, NOW).unwrap().session.unwrap();
    Pair { alice, bob, contacts, fresh, ongoing, known }
});

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 5) else { return };
    match mode {
        0 => {
            if let Ok(text) = core::str::from_utf8(data) {
                find_messages(text);
                open(text);
                bundle(text);
            }
        }
        // Les octets d'un jeton, puis d'un paquet : le base64 ne se devine pas en mutant.
        1 => open(&format!("[[BROCOLIS:v4:{}]]", STANDARD.encode(data))),
        2 => bundle(&STANDARD.encode(data)),
        // Un message authentique au contenu quelconque.
        3 => {
            let Ok(text) = core::str::from_utf8(data) else { return };
            let Ok(token) = PAIR.fresh.clone().encrypt(text) else { return };
            let next = PAIR.ongoing.clone().encrypt(text).unwrap();
            let read = |token: &str, sessions: &[ShareSession]| {
                receive(token, std::slice::from_ref(&PAIR.bob), sessions, &PAIR.contacts, NOW)
                    .map(|received| received.body)
            };
            let received = read(&token, &[]);
            // Premier message ou suite d'une conversation : le même texte donne la même chose.
            assert_eq!(read(&next, std::slice::from_ref(&PAIR.known)), received);
            match received {
                Ok(received) => body(received),
                Err(error) => {
                    assert!(matches!(error, ShareError::InvalidContent | ShareError::NewerVersion));
                }
            }
        }
        // Un fichier joint, puis le même décrit de travers, puis des octets quelconques à sa place.
        _ => {
            let mut sealed = Vec::new();
            let file = keyforge_share::seal_file(data, &mut sealed, "a.pdf", "").unwrap();
            let mut plain = Vec::new();
            open_file(&file, sealed.as_slice(), &mut plain).unwrap();
            assert_eq!(plain, data);
            let hostile = SharedFile { size: u64::MAX, ..file };
            assert!(open_file(&hostile, sealed.as_slice(), &mut Vec::new()).is_err());
            assert!(open_file(&hostile, data, &mut Vec::new()).is_err());
        }
    }
});

fn open(text: &str) {
    let pair = &*PAIR;
    let _ = receive(
        text,
        &[pair.bob.clone(), pair.alice.clone()],
        std::slice::from_ref(&pair.known),
        &pair.contacts,
        NOW,
    );
}

fn bundle(text: &str) {
    let Ok(bundle) = PublicBundle::parse(text) else { return };
    assert_eq!(PublicBundle::parse(&bundle.to_text()).unwrap(), bundle);
    let contact = &PAIR.contacts[0];
    let sessions = std::slice::from_ref(&PAIR.known);
    let _ = update_bundle(contact, &bundle, keyforge_share::IdentityChange::Accept, &[], sessions, NOW);
    let added = add_contact("Nouveau", &bundle, &[], sessions, NOW).unwrap();
    // Un paquet accepté sert vraiment à chiffrer.
    send(&PAIR.alice, &added.contact, &[], &Body::text("x"), Delivery::Standalone, NOW).unwrap();
}

/// Ce qui a été accepté se range dans un coffre et se renvoie à l'identique.
fn body(body: Body) {
    if let Body::Item(item) = &body {
        item.clone().into_item(VAULT, NOW).unwrap();
    }
    let pair = &*PAIR;
    let sent = match send(&pair.alice, &pair.contacts[1], &[], &body, Delivery::Standalone, NOW) {
        Ok(sent) => sent,
        // Un texte vide se reçoit d'une autre app, mais ne s'envoie pas ; une entrée réécrite
        // peut être un peu plus longue que reçue.
        Err(ShareError::Empty | ShareError::TooLarge) => return,
        Err(error) => panic!("{error}"),
    };
    let again = receive(&sent.token, std::slice::from_ref(&pair.bob), &[], &[], NOW).unwrap();
    assert_eq!(again.body, body);
}
