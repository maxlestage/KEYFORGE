use crate::testing::*;
use crate::{ErrorCode, ItemQuery, ItemSort, TRASH_DAYS};
use keyforge_domain::*;
use keyforge_testkit::{NOW, api_secret, login, note};
use keyforge_vault::{HISTORY_MAX, ItemFilter, ItemState, Saved};

const SECRET: &str = "s3cr3t";

/// Une entrée de chaque type, chaque champ secret contenant [`SECRET`].
fn every_kind(vault: Id) -> Vec<Item> {
    let secret = || SecretString::from(SECRET);
    let uri = format!("otpauth://totp/GitHub:ada?secret=GEZDGNBVGY3TQOJQ&issuer=GitHub&x={SECRET}");
    let payloads = vec![
        Payload::Login(Login {
            username: "ada".into(),
            password: secret(),
            urls: vec![format!("https://ada:{SECRET}@www.Banque.fr:443/x?jeton={SECRET}#{SECRET}")],
            otp: Some(uri.as_str().into()),
            password_changed_at: None,
        }),
        Payload::SecureNote(SecureNote { content: secret() }),
        Payload::ApiSecret(ApiSecret {
            name: "STRIPE".into(),
            value: secret(),
            service: "Stripe".into(),
            environment: "test".into(),
            ..ApiSecret::default()
        }),
        Payload::SshKey(SshKey {
            algorithm: "ssh-ed25519".into(),
            private_key: secret(),
            passphrase: secret(),
            ..SshKey::default()
        }),
        Payload::Certificate(Certificate {
            subject: "CN=exemple.fr".into(),
            private_key: secret(),
            not_after: Some(later(9)),
            ..Certificate::default()
        }),
        Payload::Otp(Otp { uri: uri.as_str().into() }),
        Payload::Recovery(RecoveryCodes {
            service: "GitHub".into(),
            codes: vec![RecoveryCode { code: secret(), used_at: None }],
        }),
        Payload::Identity(IdentityRef { identity: Id::random() }),
        Payload::Document(Document {
            file: Id::random(),
            file_name: "../../contrat.pdf".into(),
            mime: "application/pdf".into(),
            size: 3,
        }),
        Payload::Payment(Payment {
            holder: "Ada Lovelace".into(),
            number: secret(),
            security_code: secret(),
            pin: secret(),
            ..Payment::default()
        }),
        Payload::Passkey(Passkey {
            relying_party: "banque.fr".into(),
            username: "ada".into(),
            user_handle: SecretBytes::from(SECRET.as_bytes()),
            credential_id: vec![1],
            private_key: SecretBytes::new(vec![7; 32]),
        }),
    ];
    payloads
        .into_iter()
        .enumerate()
        .map(|(rank, payload)| {
            let mut item = Item::new(vault, format!("Titre {rank:02}"), payload, NOW);
            item.notes = secret();
            item.fields = vec![CustomField { label: SECRET.into(), value: secret(), hidden: false }];
            item
        })
        .collect()
}

#[test]
fn aucun_secret_dans_les_resumes() {
    let mut test = session();
    let items = every_kind(test.home());
    test.session
        .change(NOW, |change| {
            items.iter().try_for_each(|item| change.tx.put(item))?;
            change.log(EventKind::Imported, None, Some(items.len() as u64))
        })
        .unwrap();
    let query = ItemQuery { sort: ItemSort::Title, ..ItemQuery::default() };
    let summaries = test.session.items(&query).unwrap();
    assert_eq!(summaries.len(), 11);
    let shown = format!("{summaries:?} {:?} {:?}", test.session, test.session.journal());
    assert!(!shown.contains(SECRET), "{shown}");
    let subtitles: Vec<_> = summaries.iter().map(|item| item.subtitle.as_str()).collect();
    assert_eq!(
        subtitles,
        [
            "ada",
            "",
            "Stripe · test",
            "ssh-ed25519",
            "CN=exemple.fr",
            "ada",
            "GitHub · 1 encore valable",
            "",
            "contrat.pdf",
            "Ada Lovelace",
            "ada"
        ]
    );
    assert_eq!(summaries[0].site.as_deref(), Some("banque.fr"));
    assert!(summaries[0].has_otp && summaries[5].has_otp && !summaries[1].has_otp);
    assert!(summaries[0].has_passkey && summaries[10].has_passkey && !summaries[5].has_passkey);
    assert_eq!(summaries[4].expires_at, Some(later(9)));
    let query = ItemQuery { with_otp: true, ..ItemQuery::default() };
    assert_eq!(test.session.items(&query).unwrap().len(), 2);
    assert_eq!(test.session.summary(items[0].id).unwrap(), summaries[0]);

    // La passkey d'un autre compte, ou mise à la corbeille, ne compte pas.
    let mut other = items[0].clone();
    if let Payload::Login(login) = &mut other.payload {
        login.username = "grace".into();
    }
    test.session.save_item(other, NOW).unwrap();
    assert!(!test.session.summary(items[0].id).unwrap().has_passkey);
    test.session.save_item(items[0].clone(), NOW).unwrap();
    assert!(test.session.summary(items[0].id).unwrap().has_passkey);
    test.session.trash(&[items[10].id], NOW).unwrap();
    assert!(!test.session.summary(items[0].id).unwrap().has_passkey);
}

#[test]
fn lister_chercher_trier() {
    let mut test = session();
    let (home, work) = (test.home(), test.vault("Travail"));
    let mut bank = login(home, "Banque", "ada", "x", "https://banque.fr");
    bank.tags = vec![" Argent ".into(), "argent".into(), "".into()];
    bank.folder = "/Perso / Finances/".into();
    bank.expires_at = Some(later(50));
    let bank = test.save(bank);
    test.session.save_item(note(work, "Autre banque", ""), later(10)).unwrap();
    test.session.save_item(api_secret(work, "CLE", "x"), later(5)).unwrap();
    let list = |query: ItemQuery| {
        let items = test.session.items(&query).unwrap();
        items.into_iter().map(|item| item.title).collect::<Vec<_>>()
    };
    let sort = |sort| list(ItemQuery { sort, ..ItemQuery::default() });
    assert_eq!(sort(ItemSort::Relevance), ["Autre banque", "Banque", "CLE"]);
    assert_eq!(sort(ItemSort::Updated), ["Autre banque", "CLE", "Banque"]);
    assert_eq!(sort(ItemSort::Created), ["Autre banque", "CLE", "Banque"]);
    assert_eq!(sort(ItemSort::Expiry), ["Banque", "Autre banque", "CLE"]);
    let text = |text: &str, sort| list(ItemQuery { text: text.into(), sort, ..ItemQuery::default() });
    assert_eq!(text("banque", ItemSort::Relevance), ["Banque", "Autre banque"]);
    assert_eq!(text("banque", ItemSort::Title), ["Autre banque", "Banque"]);
    let filter = ItemFilter { vault: Some(work), ..ItemFilter::default() };
    assert_eq!(list(ItemQuery { filter, ..ItemQuery::default() }), ["Autre banque", "CLE"]);

    let summary = test.session.summary(bank).unwrap();
    assert_eq!((summary.tags, summary.folder.as_str()), (vec!["Argent".to_owned()], "Perso/Finances"));
    assert_eq!(test.session.tags(&ItemFilter::default()).unwrap(), ["Argent"]);
    assert_eq!(test.session.folders(&ItemFilter::default()).unwrap(), ["Perso/Finances"]);
}

#[test]
fn les_dates_sont_tenues_par_le_coeur() {
    let mut test = session();
    let mut item = login(test.home(), "Banque", "ada", "un", "");
    // L'appelant peut dire n'importe quoi.
    (item.created_at, item.updated_at) = (Millis(1), Millis(2));
    item.trashed_at = Some(Millis(3));
    let changed = |item: &Item| match &item.payload {
        Payload::Login(login) => login.password_changed_at,
        _ => None,
    };
    let id = item.id;
    assert_eq!(test.session.save_item(item, NOW).unwrap(), Saved::Created);
    let first = test.session.item(id).unwrap();
    assert_eq!((first.created_at, first.updated_at, first.trashed_at), (NOW, NOW, None));
    assert_eq!(changed(&first), Some(NOW));

    // Changer autre chose ne rajeunit pas le mot de passe, même si l'appelant perd sa date.
    let mut renamed = Item { title: "Ma banque".into(), ..first.clone() };
    if let Payload::Login(login) = &mut renamed.payload {
        login.password_changed_at = None;
    }
    assert_eq!(test.session.save_item(renamed.clone(), later(5)).unwrap(), Saved::Updated);
    assert_eq!(changed(&test.session.item(id).unwrap()), Some(NOW));
    let generation = test.session.generation();
    assert_eq!(test.session.save_item(renamed.clone(), later(6)).unwrap(), Saved::Unchanged);
    assert_eq!(test.session.generation(), generation);

    test.session.save_item(with_password(renamed, "deux"), later(9)).unwrap();
    let last = test.session.item(id).unwrap();
    assert_eq!((changed(&last), last.created_at, last.updated_at), (Some(later(9)), NOW, later(9)));

    // Une clé d'API : datée quand sa valeur change, sauf si l'appelant la date lui-même.
    let mut key = api_secret(test.home(), "CLE", "a");
    let rotated = |test: &TestSession, id| match test.session.item(id).unwrap().payload {
        Payload::ApiSecret(api) => api.rotated_at,
        _ => None,
    };
    test.save(key.clone());
    assert_eq!(rotated(&test, key.id), Some(NOW));
    if let Payload::ApiSecret(api) = &mut key.payload {
        (api.value, api.rotated_at) = ("b".into(), Some(later(3)));
    }
    test.session.save_item(key.clone(), later(20)).unwrap();
    assert_eq!(rotated(&test, key.id), Some(later(3)));
}

#[test]
fn historique() {
    let mut test = session();
    let id = test.save(login(test.home(), "Banque", "ada", "un", ""));
    let item = |test: &TestSession| test.session.item(id).unwrap();
    for (rank, value) in ["deux", "trois"].iter().enumerate() {
        test.session.save_item(with_password(item(&test), value), later(rank as u64 + 1)).unwrap();
    }
    test.session.save_item(Item { title: "Ma banque".into(), ..item(&test) }, later(3)).unwrap();
    let revisions = test.session.revisions(id).unwrap();
    assert!(!format!("{revisions:?}").contains("deux"));
    let replaced: Vec<_> = revisions.iter().map(|r| (r.title.as_str(), r.secret_replaced)).collect();
    assert_eq!(replaced, [("Banque", false), ("Banque", true), ("Banque", true)]);
    assert_eq!(password(&test.session.revision(revisions[2].id).unwrap()), "un");

    test.session.trash(&[id], later(4)).unwrap();
    assert_eq!(test.session.restore_revision(revisions[2].id, later(5)).unwrap(), Saved::Updated);
    assert_eq!((password(&item(&test)), item(&test).trashed_at), ("un", None));
    assert_eq!(test.session.journal().last().unwrap().kind, EventKind::ItemRestored);
    assert_eq!(test.session.revisions(id).unwrap().len(), 4, "restaurer ne perd rien");
    for i in 0..HISTORY_MAX as u64 {
        test.session.save_item(with_password(item(&test), &format!("v{i}")), later(10 + i)).unwrap();
    }
    assert_eq!(test.session.revisions(id).unwrap().len(), HISTORY_MAX);
    assert_eq!(code(test.session.revisions(Id::random())), ErrorCode::NotFound);
    assert_eq!(code(test.session.restore_revision(Id::random(), NOW)), ErrorCode::NotFound);
}

#[test]
fn corbeille() {
    let mut test = session();
    let home = test.home();
    let ids: Vec<_> = (0..3).map(|i| test.save(note(home, &format!("Note {i}"), "x"))).collect();
    let trashed = ItemQuery {
        filter: ItemFilter { state: ItemState::Trashed, ..ItemFilter::default() },
        ..ItemQuery::default()
    };
    assert_eq!(test.session.trash(&ids, NOW).unwrap(), 3);
    assert_eq!(test.session.trash(&ids[..1], later(9)).unwrap(), 0, "le délai court depuis la première fois");
    assert_eq!(test.session.items(&trashed).unwrap().len(), 3);
    assert_eq!(test.session.restore(&ids[..1], NOW).unwrap(), 1);
    // Enregistrer une entrée de la corbeille ne l'en sort pas.
    let mut item = test.session.item(ids[1]).unwrap();
    (item.title, item.trashed_at) = ("Modifiée".into(), None);
    test.session.save_item(item, NOW).unwrap();
    assert_eq!(test.session.item(ids[1]).unwrap().trashed_at, Some(NOW));
    assert_eq!(test.session.purge(&ids[1..2], NOW).unwrap(), 1);
    assert_eq!(test.session.empty_trash(Some(Id::random()), NOW).unwrap(), 0);
    assert_eq!(test.session.empty_trash(None, NOW).unwrap(), 1);
    assert_eq!(test.session.items(&ItemQuery::default()).unwrap().len(), 1);

    test.session.trash(&ids[..1], NOW).unwrap();
    let test = test.reopen(NOW.plus_days(TRASH_DAYS));
    assert_eq!(code(test.session.item(ids[0])), ErrorCode::NotFound);
}

/// Une horloge fausse le temps d'une ouverture ne vide pas la corbeille.
#[test]
fn horloge_avancee_un_instant() {
    let mut test = session();
    let id = test.save(note(test.home(), "Jetée hier", "x"));
    test.session.trash(&[id], NOW).unwrap();
    let test = test.reopen(NOW.plus_days(400)).reopen(NOW.plus_days(1));
    assert!(test.session.item(id).is_ok());
    // Une longue absence : à la première ouverture on la voit encore, à la suivante elle part.
    let test = test.reopen(NOW.plus_days(70));
    assert!(test.session.item(id).is_ok());
    let test = test.reopen(NOW.plus_days(71));
    assert_eq!(code(test.session.item(id)), ErrorCode::NotFound);
}

#[test]
fn actions_en_lot() {
    let mut test = session();
    let (home, work) = (test.home(), test.vault("Travail"));
    let ids: Vec<_> = (0..3).map(|i| test.save(note(home, &format!("Note {i}"), "x"))).collect();
    let twice = [ids[0], ids[1], ids[0]];
    let lines = test.session.journal().len();
    assert_eq!(test.session.set_favorite(&twice, true, NOW).unwrap(), 2);
    assert_eq!(test.session.set_favorite(&ids, true, NOW).unwrap(), 1);
    assert_eq!(test.session.move_items(&ids, work, NOW).unwrap(), 3);
    assert_eq!(test.session.set_folder(&ids, "Projets//Site ", NOW).unwrap(), 3);
    assert_eq!(test.session.add_tag(&ids, "Été", NOW).unwrap(), 3);
    assert_eq!(test.session.add_tag(&ids, " ete ", NOW).unwrap(), 0, "déjà là");
    assert_eq!(test.session.remove_tag(&ids[..1], "ETE", NOW).unwrap(), 1);
    assert_eq!(test.session.set_archived(&ids, true, NOW).unwrap(), 3);
    assert_eq!(test.session.set_archived(&ids[..1], false, NOW).unwrap(), 1);
    assert_eq!(test.session.journal().len(), lines + 8, "une ligne par action");
    let summary = test.session.summary(ids[1]).unwrap();
    assert_eq!((summary.vault, summary.folder.as_str()), (work, "Projets/Site"));
    assert!(summary.favorite && summary.archived && summary.tags == ["Été"]);

    // Tout ou rien.
    let generation = test.session.generation();
    assert_eq!(code(test.session.trash(&[ids[0], Id::random()], NOW)), ErrorCode::NotFound);
    assert_eq!(code(test.session.move_items(&ids, Id::random(), NOW)), ErrorCode::NotFound);
    assert_eq!(test.session.trash(&[], NOW).unwrap(), 0);
    assert_eq!(test.session.generation(), generation);
    assert_eq!(test.session.item(ids[0]).unwrap().trashed_at, None);

    let copy = test.session.duplicate(ids[0], NOW).unwrap();
    assert_eq!(test.session.item(copy).unwrap().title, "Note 0 (copie)");
    test.session.verify().unwrap();
}

#[test]
fn saisies_refusees() {
    let mut test = session();
    let home = test.home();
    let generation = test.session.generation();
    assert_eq!(code(test.session.save_item(note(home, " ", ""), NOW)), ErrorCode::Invalid);
    assert_eq!(code(test.session.save_item(note(Id::random(), "x", ""), NOW)), ErrorCode::NotFound);
    let unknown_file = every_kind(home).remove(8);
    assert_eq!(code(test.session.save_item(unknown_file, NOW)), ErrorCode::NotFound);
    // L'identifiant du coffre ne peut pas servir à une entrée.
    let clash = Item { id: home, ..note(home, "x", "") };
    assert_eq!(code(test.session.save_item(clash, NOW)), ErrorCode::AlreadyExists);
    assert_eq!(test.session.generation(), generation);
    assert_eq!(code(test.session.log_secret_access(Id::random(), NOW)), ErrorCode::NotFound);
}

#[test]
fn acces_a_un_secret_au_journal() {
    let mut test = session();
    let id = test.save(note(test.home(), "Note", "x"));
    let lines = test.session.journal().len();
    for i in 0..3 {
        test.session.log_secret_access(id, later(i)).unwrap();
    }
    assert_eq!(test.session.journal().len(), lines + 1);
    let last = test.session.journal().last().unwrap();
    assert_eq!((last.kind, last.subject, last.count), (EventKind::SecretAccessed, Some(id), Some(3)));
}

#[test]
fn enregistrer_un_lot() {
    let mut test = session();
    let home = test.home();
    let known = test.save(login(home, "Banque", "ada", "un", ""));
    let same = test.save(note(home, "Pareille", "x"));
    let changed = with_password(test.session.item(known).unwrap(), "deux");
    let unchanged = test.session.item(same).unwrap();
    let (lines, generation) = (test.session.journal().len(), test.session.generation());
    let batch = vec![note(home, "A", "x"), changed.clone(), unchanged, note(home, "B", "x")];
    let ids: Vec<Id> = batch.iter().map(|item| item.id).collect();
    let saved = test.session.save_items(batch, later(5)).unwrap();
    assert_eq!(saved, [Saved::Created, Saved::Updated, Saved::Unchanged, Saved::Created]);
    assert_eq!(test.session.generation(), generation + 1, "une seule transaction");
    let written: Vec<_> =
        test.session.journal()[lines..].iter().map(|e| (e.kind, e.subject, e.count)).collect();
    assert_eq!(
        written,
        [(EventKind::ItemCreated, None, Some(2)), (EventKind::ItemUpdated, Some(known), None)],
        "une ligne par sorte de changement"
    );
    // Comme un par un : dates tenues, version gardée.
    assert_eq!(test.session.item(ids[0]).unwrap().created_at, later(5));
    assert_eq!(test.session.revisions(known).unwrap().len(), 1);

    // Une seule entrée refusée, et aucune n'est enregistrée.
    let generation = test.session.generation();
    let good = || vec![note(home, "C", "x"), with_password(changed.clone(), "trois")];
    for (bad, expected) in [
        (note(home, " ", ""), ErrorCode::Invalid),
        (note(Id::random(), "x", ""), ErrorCode::NotFound),
        (changed.clone(), ErrorCode::Invalid),
        (Item { id: home, ..note(home, "x", "") }, ErrorCode::AlreadyExists),
    ] {
        let batch = good().into_iter().chain([bad]).collect();
        assert_eq!(code(test.session.save_items(batch, later(6))), expected);
    }
    assert_eq!(test.session.save_items(Vec::new(), later(6)).unwrap(), []);
    assert_eq!(test.session.generation(), generation);
    assert_eq!(password(&test.session.item(known).unwrap()), "deux");
    test.session.verify().unwrap();
}
