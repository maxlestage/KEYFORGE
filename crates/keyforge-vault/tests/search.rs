//! Filtres et recherche.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use keyforge_domain::*;
use keyforge_testkit::{NOW, login, note};
use keyforge_vault::*;

fn filled() -> VaultEngine {
    let (mut engine, _) = memory();
    let home = home(&engine);
    let work = engine.create_vault("Travail", later(1)).unwrap().id;
    let mut items = [
        login(home, "Impôts", "ada@exemple.fr", "motdepasse-unique", "https://impots.gouv.fr"),
        login(home, "Banque Élan", "ada", "x", "https://elan.fr/login?jeton=caché"),
        login(work, "La Banque postale", "postier", "x", ""),
        login(work, "Télébanque", "", "x", ""),
        login(work, "Courrier", "ada", "x", "https://mail.banque.fr"),
        note(work, "Banque", "contenu confidentiel"),
    ];
    items[0].tags = vec!["État".into(), "Papiers".into()];
    items[0].folder = "Administration/Impôts".into();
    items[1].favorite = true;
    items[1].tags = vec!["papiers".into()];
    items[5].folder = "Administration".into();
    items[5].fields = vec![CustomField { label: "Coffret".into(), value: "xyzzy".into(), hidden: false }];
    items[5].notes = "plugh".into();
    engine.transaction(|tx| items.iter().try_for_each(|item| tx.put(item))).unwrap();
    engine
}

fn found<'a>(engine: &'a VaultEngine, query: &str) -> Vec<&'a str> {
    titles(engine.search(query, &ItemFilter::default()))
}

#[test]
fn classement() {
    let engine = filled();
    assert_eq!(
        found(&engine, "banque"),
        ["Banque", "Banque Élan", "La Banque postale", "Télébanque", "Courrier"],
        "titre exact, début, mot du titre, morceau du titre, autre champ"
    );
    assert_eq!(found(&engine, "  BÂNQUE   elan "), ["Banque Élan"]);
    assert_eq!(found(&engine, "postale banque"), ["La Banque postale"], "dans n'importe quel ordre");
    assert_eq!(found(&engine, "banque ada"), ["Banque Élan", "Courrier"], "à travers les champs");
    assert_eq!(found(&engine, "banque absente"), [""; 0]);
}

#[test]
fn champs_cherches_et_secrets_jamais() {
    let engine = filled();
    for (query, title) in [
        ("impots", "Impôts"),
        ("gouv.fr", "Impôts"),
        ("ada@exemple", "Impôts"),
        ("etat", "Impôts"),
        ("administration/imp", "Impôts"),
    ] {
        assert_eq!(found(&engine, query), [title], "{query}");
    }
    for secret in ["motdepasse", "unique", "confidentiel", "xyzzy", "coffret", "plugh", "caché", "jeton"] {
        assert_eq!(found(&engine, secret), [""; 0], "{secret}");
    }
}

/// Ce que la liste montre sous le titre se cherche : le compte d'un code, l'algorithme d'une clé, le
/// titulaire d'une carte. Leurs secrets, jamais.
#[test]
fn codes_cles_cartes_et_certificats() {
    let (mut engine, _) = memory();
    let home = home(&engine);
    let otp = |uri: &str| Payload::Otp(Otp { uri: uri.into() });
    let ssh = SshKey {
        algorithm: "ssh-ed25519".into(),
        public_key: "ssh-ed25519 AAAApublique".into(),
        private_key: "BEGIN OPENSSH privee".into(),
        passphrase: "phrasedecle".into(),
        fingerprint: "SHA256:Zk9+aBc".into(),
    };
    let card = Payment {
        holder: "Ada Lovelace".into(),
        number: "4970123412341234".into(),
        security_code: "737".into(),
        pin: "8642".into(),
        ..Payment::default()
    };
    let certificate = Certificate {
        subject: "CN=exemple.fr".into(),
        issuer: "CN=Autorité Racine".into(),
        private_key: "BEGIN PRIVATE privee".into(),
        ..Certificate::default()
    };
    let items = [
        ("GitHub", otp("otpauth://totp/Forge:ada%40exemple.org?secret=JBSWY3DPEHPK3PXP&issuer=Forge")),
        ("GitHub pro", otp("otpauth://hotp/ada%40travail.example?secret=GEZDGNBVGY3TQOJQ&counter=4")),
        ("Clé nue", otp("GEZDGNBVGY3TQOJQGEZDGNBV")),
        ("Lien abîmé", otp("otpauth://totp/perdu?secret=")),
        ("Serveur", Payload::SshKey(ssh)),
        ("Carte bleue", Payload::Payment(card)),
        ("Site", Payload::Certificate(certificate)),
    ]
    .map(|(title, payload)| Item::new(home, title, payload, NOW));
    engine.transaction(|tx| items.iter().try_for_each(|item| tx.put(item))).unwrap();

    for (query, title) in [
        ("ada@exemple.org", "GitHub"),
        ("github forge", "GitHub"),
        ("travail.example", "GitHub pro"),
        ("ED25519", "Serveur"),
        ("sha256:zk9+abc", "Serveur"),
        ("lovelace", "Carte bleue"),
        ("autorite racine", "Site"),
        ("cn=exemple.fr", "Site"),
    ] {
        assert_eq!(found(&engine, query), [title], "{query}");
    }
    for secret in [
        "jbswy3dpehpk3pxp",
        "gezdgnbvgy3tqojq",
        "otpauth",
        "secret",
        "counter",
        "perdu",
        "aaaapublique",
        "privee",
        "phrasedecle",
        "4970",
        "1234",
        "737",
        "8642",
        "begin",
    ] {
        assert_eq!(found(&engine, secret), [""; 0], "{secret}");
    }
}

#[test]
fn filtres() {
    let engine = filled();
    let titles = |filter: ItemFilter| titles(engine.items(&filter));
    let work = engine.vaults()[1].id;
    let all = ItemFilter::default;
    assert_eq!(titles(all()).len(), 6);
    assert_eq!(titles(ItemFilter { vault: Some(work), ..all() }).len(), 4);
    assert_eq!(titles(ItemFilter { kinds: vec![ItemKind::SecureNote], ..all() }), ["Banque"]);
    assert_eq!(titles(ItemFilter { favorites: true, ..all() }), ["Banque Élan"]);
    assert_eq!(titles(ItemFilter { tag: Some("PAPIERS".into()), ..all() }), ["Banque Élan", "Impôts"]);
    assert_eq!(titles(ItemFilter { tag: Some("pap".into()), ..all() }), [""; 0]);
    assert_eq!(titles(ItemFilter { folder: Some("administration".into()), ..all() }), ["Banque", "Impôts"]);
    assert_eq!(titles(ItemFilter { folder: Some(String::new()), ..all() }).len(), 4);
    let banks = engine.search("banque", &ItemFilter { vault: Some(work), ..all() });
    assert_eq!(banks.len(), 4);
    assert_eq!(engine.folders(&all()), ["Administration", "Administration/Impôts"]);
    assert_eq!(engine.tags(&all()), ["Papiers", "papiers", "État"]);
}

#[test]
fn recherche_vide_ou_demesuree() {
    let engine = filled();
    assert_eq!(found(&engine, "  ").len(), 6);
    assert_eq!(found(&engine, &"b".repeat(2000)), [""; 0]);
    assert_eq!(found(&engine, &"b ".repeat(100)), [""; 0]);
}

#[test]
fn la_recherche_suit_les_changements() {
    let mut engine = filled();
    let id = engine.search("impots", &ItemFilter::default())[0].id;
    let renamed = Item { title: "Fisc".into(), ..engine.item(id).unwrap().clone() };
    engine.save_item(renamed, later(1)).unwrap();
    assert_eq!(found(&engine, "fisc"), ["Fisc"]);
    engine.trash(id, NOW).unwrap();
    assert_eq!(found(&engine, "fisc"), [""; 0]);
    let trash = ItemFilter { state: ItemState::Trashed, ..Default::default() };
    assert_eq!(titles(engine.search("fisc", &trash)), ["Fisc"]);
}
