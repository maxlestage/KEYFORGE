//! Reprendre un instantané resté dans le trousseau, et ses vecteurs figés (`vectors/autofill`).

use super::tests::*;
use super::*;
use crate::testing::*;
use crate::{ErrorCode, ItemQuery, SessionKeys};
use keyforge_domain::{self as domain, CustomField, ItemKind};
use keyforge_identity::passkey::Flags;
use keyforge_testkit::{NOW, login, note};
use proptest::prelude::*;
use std::fs;
use std::path::PathBuf;

fn id(n: u8) -> Id {
    Id::from_bytes([n; 16])
}

fn passkey_item(vault: Id, title: &str, credential: u8) -> Item {
    let passkey = Passkey {
        relying_party: "banque.fr".into(),
        username: "ada".into(),
        user_handle: b"42".as_slice().into(),
        credential_id: vec![credential; 16],
        private_key: [credential; 32].as_slice().into(),
    };
    Item::new(vault, title, Payload::Passkey(passkey), NOW)
}

/// Un coffre neuf, sous d'autres clés, qui reprend ce que le trousseau de `phone` a gardé.
fn reinstall(phone: &Phone, now: Millis) -> (TestSession, AutofillImport) {
    let mut t = session();
    let report = import(&mut t, phone, now);
    (t, report)
}

fn import(t: &mut TestSession, phone: &Phone, now: Millis) -> AutofillImport {
    let vault = t.home();
    let key = &phone.app.keys.autofill;
    let report = t.session.import_autofill(key, &phone.snapshot, &phone.deposits, vault, now).unwrap();
    assert!(report.verified);
    // La refaire ne change rien, pas même la génération.
    let generation = t.session.generation();
    let again = t.session.import_autofill(key, &phone.snapshot, &phone.deposits, vault, now).unwrap();
    assert_eq!(t.session.generation(), generation, "{again:?}");
    assert!(again.verified && again.created.is_empty() && again.updated.is_empty());
    assert!(again.conflicts.is_empty() && again.deposits == report.deposits);
    report
}

fn active(t: &TestSession) -> Vec<Item> {
    let summaries = t.session.items(&ItemQuery::default()).unwrap();
    summaries.iter().map(|summary| t.session.item(summary.id).unwrap()).collect()
}

fn past(t: &TestSession, id: Id) -> Vec<Item> {
    let revisions = t.session.revisions(id).unwrap();
    revisions.iter().map(|revision| t.session.revision(revision.id).unwrap()).collect()
}

fn login_of(item: &Item) -> &Login {
    match &item.payload {
        Payload::Login(login) => login,
        _ => panic!("pas un identifiant"),
    }
}

/// L'app réinstallée : identifiants, codes, passkeys et dépôts reviennent, prêts à servir.
#[test]
fn app_reinstallee() {
    let mut phone = phone();
    let home = phone.app.home();
    let bank = phone.add(with_otp(login(home, "Banque", "ada", "un", "https://banque.fr/login"), TOTP));
    let counted = phone.add(with_otp(login(home, "Compteur", "ada", "p", "compteur.fr"), HOTP));
    let code_only = phone.add(Item::new(home, "Code", Payload::Otp(domain::Otp { uri: HOTP.into() }), NOW));
    phone.add(note(home, "Note", "jamais dans l'instantané"));
    phone.app.session.set_favorite(&[bank], true, NOW).unwrap();
    let old = phone.reader().create_passkey(&new_passkey("ada", b"42"), Flags::VERIFIED, NOW).unwrap();
    phone.deposits.push(old.deposit);
    phone.app.session.ingest(&phone.deposits, None, NOW).unwrap();
    phone.refresh();
    // L'app n'a pas eu le temps d'effacer ce premier dépôt, ni de verser les suivants.
    phone.save("banque.fr", "ada", "deux", later(1_000));
    phone.save("boutique.example", "ada", "trois", later(2_000));
    let next = phone.reader().next_code(counted, &site("compteur.fr"), later(3_000)).unwrap();
    phone.deposits.push(next.deposit);
    let new = phone.reader().create_passkey(&new_passkey("bob", b"43"), Flags::VERIFIED, NOW).unwrap();
    phone.deposits.push(new.deposit);
    phone.deposits.push(Deposit { id: id(9), data: vec![1, 2, 3] });

    let (mut t, report) = reinstall(&phone, later(10_000));
    assert_eq!((report.created.len(), report.updated.len(), report.conflicts.len()), (4, 0, 0));
    assert_eq!((report.unchanged, report.refused), (0, 0));
    assert_eq!((report.deposits.done.len(), &report.deposits.refused[..]), (5, &[id(9)][..]));
    assert_eq!(active(&t).len(), 6);
    let item = t.session.item(bank).unwrap();
    assert_eq!((login_of(&item).password.expose(), item.favorite), ("deux", true));
    assert_eq!(past(&t, bank).iter().map(password).collect::<Vec<_>>(), ["un"]);
    assert!(login_of(&item).otp.is_some());
    // Un générateur seul en redevient un, et le compteur continue après le dernier code donné.
    assert_eq!(t.session.item(code_only).unwrap().kind(), ItemKind::Otp);
    assert_eq!(t.session.next_code(counted, later(10_001)).unwrap().expose(), "287082");
    // Une seule ligne pour l'instantané, sans nom ni site.
    let imported: Vec<_> =
        t.session.journal().iter().filter(|event| event.kind == EventKind::Imported).collect();
    assert_eq!((imported.len(), imported[0].count), (1, Some(4)));

    // L'extension se sert aussitôt des passkeys reprises.
    let snapshot = t.session.autofill_snapshot().unwrap();
    let reader = Autofill::open(&t.keys.autofill, &snapshot, &[]).unwrap();
    for credential in [old.value.credential_id, new.value.credential_id] {
        assert!(reader.sign_in(&credential, "banque.fr", &[], &[7; 32], Flags::VERIFIED).is_ok());
    }
    assert_eq!(reader.list(Wanted::Password, &["boutique.example".into()], "").suggested.len(), 1);

    // Jeté puis repris, tout revient : c'est demandé.
    t.session.trash(&[bank, code_only], later(11_000)).unwrap();
    let report = import(&mut t, &phone, later(12_000));
    assert_eq!(report.updated.len(), 2);
    assert!(t.session.item(bank).unwrap().is_active());
}

/// Faite avant la reprise, une sauvegarde ne contient pas ces entrées, si vieille que soit leur date.
#[test]
fn reprise_apres_une_sauvegarde() {
    let mut phone = phone();
    phone.add(login(phone.app.home(), "Banque", "ada", "un", "banque.fr"));
    let mut t = session();
    let backup = keyforge_domain::BackupRecord {
        id: id(8),
        created_at: later(5),
        mode: keyforge_domain::BackupMode::Complete,
        items: 0,
        size: 1,
        sha256: "00".into(),
        verified_at: Some(later(5)),
    };
    let noted =
        |c: &mut Change<'_, '_>| Ok((c.tx.put(&backup)?, c.log(EventKind::BackupCreated, None, None)?));
    t.session.change(later(5), noted).unwrap();
    let report = import(&mut t, &phone, later(10));
    assert!(t.session.item(report.created[0]).unwrap().updated_at < later(5));
    let audit = t.session.security_report(later(10)).unwrap();
    assert_eq!(audit.of_kind(crate::guard::FindingKind::BackupOutdated).count(), 1);
}

/// Un coffre restauré d'une vieille sauvegarde, puis l'instantané : chaque écart garde ses deux versions,
/// la plus récente en place.
#[test]
fn deux_versions_d_une_entree() {
    let day = |n: u64| later(n * Millis::DAY);
    // Ce que disait l'entrée quand l'instantané a été fait, et ce qu'elle dit maintenant.
    struct Case {
        theirs: (&'static str, &'static str, Option<&'static str>),
        seen: u64,
        ours: (&'static str, &'static str, Option<&'static str>),
        edited: u64,
        kept: (&'static str, &'static str, bool),
        conflict: bool,
    }
    let case =
        |theirs, seen, ours, edited, kept, conflict| Case { theirs, seen, ours, edited, kept, conflict };
    let other = TOTP.replace("GEZDG", "MFRGG");
    let other: &'static str = Box::leak(other.into_boxed_str());
    for (rank, case) in [
        // L'instantané est plus récent : il l'emporte, l'ancienne version va dans l'historique.
        case(
            ("Banque", "neuf", Some(TOTP)),
            5,
            ("Banque", "ancien", None),
            1,
            ("Banque", "neuf", true),
            false,
        ),
        case(("Ma banque", "un", None), 5, ("Banque", "un", None), 1, ("Ma banque", "un", false), false),
        // Le coffre est plus récent : l'instantané va dans l'historique.
        case(("Banque", "ancien", None), 1, ("Banque", "neuf", None), 5, ("Banque", "neuf", false), true),
        case(("Banque", "un", None), 1, ("Ma banque", "un", None), 5, ("Ma banque", "un", false), true),
        // Un code qui manque ne s'invente pas : il est ajouté.
        case(("Banque", "un", Some(TOTP)), 1, ("Banque", "un", None), 5, ("Banque", "un", true), false),
        // Deux générateurs différents : le plus récent en place, l'autre dans l'historique.
        case(("Banque", "un", Some(other)), 1, ("Banque", "un", Some(TOTP)), 5, ("Banque", "un", true), true),
        // Un code absent de l'instantané n'enlève pas celui du coffre.
        case(("Banque", "neuf", None), 5, ("Banque", "un", Some(TOTP)), 1, ("Banque", "neuf", true), false),
    ]
    .into_iter()
    .enumerate()
    {
        let build = |vault, (title, password, otp): (&str, &str, Option<&str>)| {
            let item = Item { id: id(1), ..login(vault, title, "ada", password, "banque.fr") };
            match otp {
                Some(otp) => with_otp(item, otp),
                None => item,
            }
        };
        let mut phone = phone();
        phone.app.save_at(build(phone.app.home(), case.theirs), day(case.seen));
        phone.refresh();
        let mut t = session();
        let mut own = build(t.home(), case.ours);
        (own.notes, own.folder) = ("à garder".into(), "Perso".into());
        t.save_at(own.clone(), day(case.edited));

        let report = import(&mut t, &phone, day(9));
        let changed = if case.conflict { &report.conflicts } else { &report.updated };
        assert_eq!((&changed[..], report.created.len()), (&[id(1)][..], 0), "cas {rank}");
        let item = t.session.item(id(1)).unwrap();
        let kept = login_of(&item);
        assert_eq!(
            (item.title.as_str(), kept.password.expose(), kept.otp.is_some()),
            case.kept,
            "cas {rank}"
        );
        assert_eq!((item.notes.expose(), item.folder.as_str()), ("à garder", "Perso"));
        // Les deux versions sont là, entières.
        let versions: Vec<Item> = [item].into_iter().chain(past(&t, id(1))).collect();
        for (title, password, otp) in [case.theirs, case.ours] {
            let found = versions.iter().any(|version| {
                let login = login_of(version);
                let code = login.otp.as_ref().and_then(|otp| Otp::parse(otp.expose()).ok());
                let expected = otp.map(|otp| Otp::parse(otp).unwrap());
                version.title == title
                    && login.password.expose() == password
                    && (expected.is_none() || code == expected)
            });
            assert!(found, "cas {rank} : {title} {password}");
        }
        assert_eq!(active(&t).len(), 1);
    }
}

/// Un code retiré exprès du coffre n'y revient pas : l'instantané plus ancien va dans l'historique.
#[test]
fn un_code_retire_ne_revient_pas() {
    let mut phone = phone();
    let entry = Item { id: id(1), ..login(phone.app.home(), "Banque", "ada", "un", "banque.fr") };
    phone.app.save_at(with_otp(entry.clone(), TOTP), later(1));
    phone.refresh();
    phone.app.save_at(entry, later(2));
    let snapshot = phone.snapshot.clone();
    let key = phone.app.keys.autofill.clone();
    let home = phone.app.home();
    let report = phone.app.session.import_autofill(&key, &snapshot, &[], home, later(3)).unwrap();
    // Son propre instantané, un peu ancien : cette version est déjà dans l'historique.
    assert_eq!((report.unchanged, report.updated.len(), report.conflicts.len()), (1, 0, 0));
    assert!(login_of(&phone.app.session.item(id(1)).unwrap()).otp.is_none());
}

/// Une passkey remplacée ne sert à rien dans un historique : les deux deviennent des entrées.
#[test]
fn deux_passkeys_du_meme_compte() {
    let mut phone = phone();
    let home = phone.app.home();
    phone.add(Item { id: id(1), ..passkey_item(home, "Banque", 7) });
    let mut t = session();
    t.save(Item { id: id(1), ..passkey_item(t.home(), "Banque", 8) });
    // La même que celle de l'instantané, sous un autre nom, dans le cas suivant.
    let report = import(&mut t, &phone, later(1));
    let [beside] = report.conflicts[..] else { panic!("{report:?}") };
    assert_ne!(beside, id(1));
    let snapshot = t.session.autofill_snapshot().unwrap();
    let reader = Autofill::open(&t.keys.autofill, &snapshot, &[]).unwrap();
    let found: Vec<_> = reader.passkeys("banque.fr", &[]).into_iter().map(|c| c.credential_id).collect();
    assert_eq!(found, [vec![7; 16], vec![8; 16]]);

    let mut t = session();
    t.save(passkey_item(t.home(), "Renommée", 7));
    assert_eq!(import(&mut t, &phone, later(1)).unchanged, 1);
    assert_eq!(active(&t).len(), 1);
}

/// Les mêmes comptes, déjà là sous d'autres identifiants : après un import, par exemple.
#[test]
fn aucun_doublon() {
    let mut phone = phone();
    let home = phone.app.home();
    phone.add(login(home, "banque.fr", "Ada", "un", "https://www.banque.fr/login"));
    phone.add(login(home, "Wi-Fi maison", "", "12345678", ""));
    phone.add(login(home, "Wi-Fi bureau", "", "12345678", ""));
    phone.add(Item::new(home, "Code", Payload::Otp(domain::Otp { uri: HOTP.into() }), NOW));
    let hidden = phone.add(login(home, "Forum", "ada", "deux", "forum.example"));
    let archived = phone.add(login(home, "Archivée", "ada", "trois", "archive.example"));

    let mut t = session();
    let (home, work) = (t.home(), t.vault("Travail"));
    t.save(login(work, "Ma banque", "ada", "un", "banque.fr"));
    t.save(login(home, "Wi-Fi maison", "", "12345678", ""));
    let ahead = HOTP.replace("counter=0", "counter=5").replace("Banque", "Autre");
    let code = t.save(with_otp(login(home, "Porte-clés", "ada", "p", "x.fr"), &ahead));
    // Jeté, un double ne compte pas : il disparaîtra. Archivé, il compte.
    let trashed = t.save(login(home, "Forum", "ada", "deux", "forum.example"));
    t.session.trash(&[trashed], NOW).unwrap();
    let kept = t.save(login(home, "Archivée", "ada", "trois", "archive.example"));
    t.session.set_archived(&[kept], true, NOW).unwrap();

    let report = import(&mut t, &phone, later(1));
    let mut created: Vec<_> = report.created.iter().map(|id| t.session.item(*id).unwrap().title).collect();
    created.sort();
    assert_eq!(created, ["Forum", "Wi-Fi bureau"]);
    assert_eq!((report.unchanged, report.created.contains(&hidden)), (4, true));
    assert!(t.session.item(archived).is_err());
    assert_eq!(t.session.next_code(code, later(2)).unwrap().expose(), "254676", "jamais en arrière");
}

/// Dans le coffre, l'entrée 1 a le contenu de la 2 de l'instantané, et doit en changer : elle ne tient pas
/// lieu de la 2, dont le mot de passe ne serait plus que dans un historique.
#[test]
fn une_entree_qui_change_ne_tient_pas_lieu_d_une_autre() {
    let mut phone = phone();
    let home = phone.app.home();
    let forum = |vault, rank| Item { id: id(rank), ..login(vault, "Forum", "ada", "deux", "forum.example") };
    phone.app.save_at(forum(home, 2), later(1));
    phone.app.save_at(Item { id: id(1), ..login(home, "Banque", "ada", "un", "banque.fr") }, later(5));
    phone.refresh();
    let mut t = session();
    t.save(forum(t.home(), 1));
    let report = import(&mut t, &phone, later(9));
    assert_eq!((&report.created[..], &report.updated[..]), (&[id(2)][..], &[id(1)][..]));
    let current = [1, 2].map(|rank| password(&t.session.item(id(rank)).unwrap()).to_owned());
    assert_eq!(current, ["un", "deux"]);
}

/// Un double dont le compteur est en retard avance : le site refuserait un code déjà donné.
#[test]
fn compteur_d_un_double_en_retard() {
    let mut phone = phone();
    let ahead = HOTP.replace("counter=0", "counter=5");
    phone.add(Item::new(
        phone.app.home(),
        "Code",
        Payload::Otp(domain::Otp { uri: ahead.as_str().into() }),
        NOW,
    ));
    let mut t = session();
    let id = t.save(Item::new(t.home(), "Le mien", Payload::Otp(domain::Otp { uri: HOTP.into() }), NOW));
    assert_eq!(import(&mut t, &phone, later(1)).updated, [id]);
    assert_eq!(t.session.next_code(id, later(2)).unwrap().expose(), "254676");
    assert!(t.session.revisions(id).unwrap().is_empty());
}

/// Un identifiant qui n'a qu'un code et un nom d'utilisateur a, dans l'instantané, l'air d'un générateur
/// seul : le reprendre dans son propre coffre ne le double pas.
#[test]
fn un_identifiant_qui_n_a_qu_un_code() {
    let mut phone = phone();
    let home = phone.app.home();
    let entry = phone.add(with_otp(login(home, "Banque", "ada", "", ""), HOTP));
    phone.app.session.next_code(entry, later(1)).unwrap();
    let old = phone.snapshot.clone();
    phone.refresh();
    let key = phone.app.keys.autofill.clone();
    for snapshot in [old, phone.snapshot.clone()] {
        let report = phone.app.session.import_autofill(&key, &snapshot, &[], home, later(9)).unwrap();
        assert_eq!((report.unchanged, report.created.len(), report.verified), (1, 0, true));
    }
    assert_eq!(active(&phone.app).len(), 1);
    assert_eq!(phone.app.session.item(entry).unwrap().kind(), ItemKind::Login);
    assert_eq!(phone.app.session.next_code(entry, later(10)).unwrap().expose(), "287082");
}

/// Ce que l'extension a fait d'une entrée que le coffre a sous un autre identifiant.
#[test]
fn depots_sur_un_double() {
    let mut phone = phone();
    let home = phone.app.home();
    let counted = phone.add(with_otp(login(home, "Compteur", "ada", "p", "compteur.fr"), HOTP));
    phone.add(login(home, "Banque", "ada", "un", "banque.fr"));
    let next = phone.reader().next_code(counted, &site("compteur.fr"), later(1)).unwrap();
    assert_eq!(next.value.expose(), "755224");
    phone.deposits.push(next.deposit);
    phone.save("banque.fr", "ada", "deux", later(2));
    phone.save("boutique.example", "ada", "trois", later(3));

    let mut t = session();
    let home = t.home();
    let double = t.save(with_otp(login(home, "Compteur", "ada", "p", "compteur.fr"), HOTP));
    t.save(login(home, "Banque", "ada", "un", "banque.fr"));
    t.save(login(home, "Ma boutique", "ada", "trois", "boutique.example"));
    let report = import(&mut t, &phone, later(9));
    assert_eq!(report.deposits.done.len(), 3);
    // Le code déjà donné ne ressert pas.
    assert_eq!(t.session.next_code(double, later(10)).unwrap().expose(), "287082");
    let mut found: Vec<_> =
        active(&t).iter().map(|item| (login_of(item).urls[0].clone(), password(item).to_owned())).collect();
    found.sort();
    // Le nouveau mot de passe de la banque a son entrée ; celle qui avait l'ancien n'est pas touchée.
    let expected =
        [("banque.fr", "deux"), ("banque.fr", "un"), ("boutique.example", "trois"), ("compteur.fr", "p")];
    assert_eq!(found, expected.map(|(site, password)| (site.to_owned(), password.to_owned())));
}

/// Le double du coffre est lui-même ce qu'un dépôt va changer : il ne tient lieu de rien, sans quoi
/// l'ancien mot de passe ne serait plus que dans son historique.
#[test]
fn depot_qui_change_le_double() {
    let mut phone = phone();
    let home = phone.app.home();
    let forum = |vault, rank| Item { id: id(rank), ..login(vault, "Forum", "ada", "un", "forum.example") };
    phone.add(forum(home, 1));
    phone.save("forum.example", "ada", "deux", later(5));
    // Le dépôt vise l'entrée 1, que l'instantané ne nomme pas ; il en a une autre, identique.
    phone.app.session.purge(&[id(1)], later(6)).unwrap();
    phone.add(forum(home, 2));
    let mut t = session();
    t.save(forum(t.home(), 1));
    let report = import(&mut t, &phone, later(9));
    assert_eq!((&report.created[..], report.deposits.done.len()), (&[id(2)][..], 1));
    let current = [1, 2].map(|rank| password(&t.session.item(id(rank)).unwrap()).to_owned());
    assert_eq!(current, ["deux", "un"]);
}

/// L'instantané tel que l'écrivait la version d'avant : sans favori ni date de modification.
fn as_before(phone: &mut Phone) {
    let key = &phone.app.keys.autofill;
    let mut snapshot: Snapshot = open(key, &snapshot_context(), &phone.snapshot).unwrap();
    for entry in &mut snapshot.entries {
        (entry.favorite, entry.updated) = (false, None);
    }
    phone.snapshot = seal(key, &snapshot_context(), &snapshot).unwrap();
}

/// Un instantané de la version d'avant ne date pas ses entrées : l'entrée entière qui revient d'iCloud
/// l'emporte quand même, sauf sur un compteur, qui ne recule pas.
#[test]
fn ancien_instantane_puis_synchronisation() {
    use crate::{SyncKey, V1Sources};
    let mut phone = phone();
    let home = phone.app.home();
    let rich = |mut item: Item| {
        item.notes = "à garder".into();
        item
    };
    let bank = phone.add(rich(login(home, "Banque", "ada", "un", "banque.fr")));
    let pass = phone.add(rich(passkey_item(home, "Passkey", 7)));
    let counted = phone.add(rich(with_otp(login(home, "Compteur", "ada", "p", "compteur.fr"), HOTP)));
    let (key, sources) = (SyncKey::generate().unwrap(), V1Sources::default());
    let cloud = phone.app.session.sync(&key, &[], &sources, later(1)).unwrap().publish;
    phone.app.session.next_code(counted, later(2)).unwrap();
    phone.refresh();
    as_before(&mut phone);

    let (mut t, report) = reinstall(&phone, later(10));
    assert_eq!(report.created.len(), 3);
    t.session.sync(&key, &cloud, &sources, later(20)).unwrap();
    for id in [bank, pass] {
        assert_eq!(t.session.item(id).unwrap().notes.expose(), "à garder");
    }
    assert_eq!(t.session.next_code(counted, later(30)).unwrap().expose(), "287082");
    assert!(past(&t, counted).iter().any(|item| item.notes.expose() == "à garder"));
}

/// Un vrai instantané ne nomme une entrée qu'une fois. Un faux, qui la répète, ne chasse pas les vraies
/// versions de l'historique.
#[test]
fn une_entree_repetee_ne_vide_pas_l_historique() {
    let mut t = session();
    let home = t.home();
    let mine = t.save(login(home, "Banque", "ada", "le mien", "banque.fr"));
    let entry = |n: u64| Entry {
        password: format!("faux {n}").as_str().into(),
        updated: Some(later(10 + n)),
        ..Entry::of(&Item { id: mine, ..login(home, "Banque", "ada", "", "banque.fr") }).unwrap()
    };
    let entries = (0..50).map(entry).collect();
    let snapshot = Snapshot { version: VERSION, entries, ingested: BTreeSet::new(), synced: true };
    let key = SymmetricKey::random();
    let sealed = seal(&key, &snapshot_context(), &snapshot).unwrap();
    for round in 0..3 {
        let report = t.session.import_autofill(&key, &sealed, &[], home, later(100 + round)).unwrap();
        assert!(report.verified && report.refused > 0, "{report:?}");
        assert!(past(&t, mine).iter().any(|item| password(item) == "le mien"));
    }
}

/// Des dépôts bien scellés mais absurdes : chacun est refusé ou rangé ailleurs, et n'empêche ni les autres
/// d'être versés, ni l'instantané d'être repris.
#[test]
fn depots_hostiles() {
    let mut phone = phone();
    let home = phone.app.home();
    let entry =
        |vault| Item { id: id(1), ..with_otp(login(vault, "Banque", "ada", "un", "banque.fr"), HOTP) };
    phone.app.save_at(entry(home), later(1));
    phone.refresh();
    let key = phone.app.keys.autofill.clone();
    let mut t = session();
    let own = t.home();
    let login_action = |item, password: &str| Action::Login {
        item,
        title: "x".into(),
        site: "a.fr".into(),
        username: "ada".into(),
        password: password.into(),
    };
    let label = "é".repeat(20_000);
    let long = HOTP.replace("Banque:ada", &label).replace("counter=0", "counter=9");
    let actions = [
        // L'identifiant d'un coffre, puis celui des réglages.
        login_action(home, "p1"),
        login_action(own, "p2"),
        login_action(Settings::ID, "p3"),
        // Trop long pour l'historique ; un code illisible, sans effet.
        login_action(id(1), &"x".repeat(200_000)),
        Action::Counter { item: id(1), otp: long.as_str().into() },
        login_action(id(2), "p4"),
    ];
    let deposits: Vec<_> = actions
        .into_iter()
        .zip(1..)
        .map(|(action, at)| Deposit::seal(&key, &Note { version: VERSION, at: Millis(at), action }).unwrap())
        .collect();
    let refused = [deposits[3].id];
    // L'identifiant de la banque a changé après ces dépôts.
    let mut bank = entry(home);
    if let Payload::Login(login) = &mut bank.payload {
        login.password_changed_at = Some(later(1));
    }
    phone.app.save_at(bank, later(2));
    phone.refresh();

    let ingested = phone.app.session.ingest(&deposits, None, later(3)).unwrap();
    assert_eq!(ingested.refused, refused);
    assert_eq!(active(&phone.app).len(), 5);
    let report = t.session.import_autofill(&key, &phone.snapshot, &deposits, own, later(4)).unwrap();
    assert_eq!(report.deposits.refused, refused);
    assert_eq!((report.created.len(), report.verified, active(&t).len()), (1, true, 5));
}

/// La même passkey sous un autre nom d'utilisateur n'en est pas une deuxième.
#[test]
fn passkey_au_nom_change() {
    for (theirs, ours, kept) in [(1, 5, "Ada L."), (5, 1, "ada")] {
        let mut phone = phone();
        let item = Item { id: id(1), ..passkey_item(phone.app.home(), "Banque", 7) };
        phone.app.save_at(item, later(theirs));
        phone.refresh();
        for rank in [1, 2] {
            let mut t = session();
            let mut own = Item { id: id(rank), ..passkey_item(t.home(), "Banque", 7) };
            if let Payload::Passkey(passkey) = &mut own.payload {
                passkey.username = "Ada L.".into();
            }
            t.save_at(own, later(ours));
            let report = import(&mut t, &phone, later(9));
            assert!(report.created.is_empty(), "{report:?}");
            let [item] = &active(&t)[..] else { panic!("la passkey est en double") };
            let Payload::Passkey(passkey) = &item.payload else { panic!() };
            assert_eq!(passkey.username, if rank == 1 { kept } else { "Ada L." });
        }
    }
}

/// Revenu exprès à un ancien mot de passe après la dernière sauvegarde : c'est lui qui sert, pas celui que
/// le coffre restauré avait encore en place.
#[test]
fn un_ancien_mot_de_passe_remis_en_service() {
    let mut phone = phone();
    let entry = |vault, password| Item { id: id(1), ..login(vault, "Banque", "ada", password, "banque.fr") };
    let mut t = session();
    for item in ["un", "deux"].into_iter().zip([1, 2]) {
        t.save_at(entry(t.home(), item.0), later(item.1));
        phone.app.save_at(entry(phone.app.home(), item.0), later(item.1));
    }
    let first = phone.app.session.revisions(id(1)).unwrap()[0].id;
    phone.app.session.restore_revision(first, later(5)).unwrap();
    phone.refresh();
    let report = import(&mut t, &phone, later(9));
    assert_eq!(report.updated, [id(1)]);
    assert_eq!(password(&t.session.item(id(1)).unwrap()), "un");
    assert!(past(&t, id(1)).iter().any(|item| password(item) == "deux"));
}

/// Deux appareils du même compte reprennent le même instantané : la passkey rangée à côté l'est une fois.
#[test]
fn la_meme_reprise_sur_deux_appareils() {
    use crate::{SyncElement, SyncKey, V1Sources};
    let mut phone = phone();
    phone.add(Item { id: id(1), ..passkey_item(phone.app.home(), "Banque", 7) });
    let (key, sources) = (SyncKey::generate().unwrap(), V1Sources::default());
    let mut devices = [session(), session()];
    let home = devices[0].home();
    devices[0].save(Item { id: id(1), ..passkey_item(home, "Banque", 8) });
    let mut cloud: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut settle = |devices: &mut [TestSession; 2], now: u64| {
        for turn in 0..6 {
            let given: Vec<_> = cloud
                .iter()
                .map(|(name, value)| SyncElement { name: name.clone(), value: value.clone() })
                .collect();
            let device = &mut devices[turn % 2];
            let merged = device.session.sync(&key, &given, &sources, later(now + turn as u64)).unwrap();
            cloud.extend(merged.publish.into_iter().map(|element| (element.name, element.value)));
        }
    };
    settle(&mut devices, 10);
    for device in &mut devices {
        assert_eq!(import(device, &phone, later(20)).conflicts.len(), 1);
    }
    settle(&mut devices, 30);
    for device in &devices {
        assert_eq!(active(device).len(), 2);
    }
}

/// Tout ce qui n'est pas un instantané lisible est refusé, et rien ne change.
#[test]
fn instantane_refuse() {
    let mut phone = phone();
    phone.add(login(phone.app.home(), "Banque", "ada", "un", "banque.fr"));
    phone.save("a.fr", "ada", "p", NOW);
    let mut t = session();
    let (home, generation) = (t.home(), t.session.generation());
    let key = phone.app.keys.autofill.clone();
    let mut refused = |key: &SymmetricKey, snapshot: &[u8], vault| {
        let error = t.session.import_autofill(key, snapshot, &phone.deposits, vault, NOW).unwrap_err();
        assert!(!error.message.contains("banque"), "{}", error.message);
        assert_eq!((t.session.generation(), active(&t).len()), (generation, 0));
        error.code
    };
    for at in 0..phone.snapshot.len() {
        let mut altered = phone.snapshot.clone();
        altered[at] ^= 1;
        refused(&key, &altered, home);
        refused(&key, &phone.snapshot[..at], home);
    }
    let sealed = |value: serde_json::Value| seal(&key, &snapshot_context(), &value).unwrap();
    assert_eq!(refused(&SymmetricKey::random(), &phone.snapshot, home), ErrorCode::WrongKey);
    assert_eq!(refused(&key, &phone.deposits[0].data, home), ErrorCode::WrongKey);
    assert_eq!(refused(&key, &sealed(serde_json::json!({ "version": 2 })), home), ErrorCode::NewerVersion);
    let absurd = sealed(serde_json::json!({ "version": 1, "entries": [{ "id": 3 }] }));
    assert_eq!(refused(&key, &absurd, home), ErrorCode::Damaged);
    assert_eq!(refused(&key, &vec![1; (64 << 20) + 1], home), ErrorCode::TooLarge);
    assert_eq!(refused(&key, &phone.snapshot, id(3)), ErrorCode::NotFound);
}

/// Un instantané bien scellé, écrit par une extension compromise ou une version défaillante.
#[test]
fn contenu_hostile() {
    let mut t = session();
    let home = t.home();
    let mine = t.save(login(home, "Banque", "ada", "le mien", "banque.fr"));
    let empty = Entry {
        id: id(1),
        title: "x".into(),
        sites: Vec::new(),
        username: String::new(),
        password: "p".into(),
        changed: None,
        otp: None,
        passkeys: Vec::new(),
        favorite: false,
        updated: None,
    };
    let passkey = |credential: u8, len: usize| Passkey {
        relying_party: "a.fr".into(),
        credential_id: vec![credential; 8],
        private_key: SecretBytes::new(vec![1; len]),
        ..Passkey::default()
    };
    let entries = vec![
        // Deux fois le même identifiant, et celui d'un coffre, des réglages, d'une entrée.
        Entry { password: "a".into(), ..empty.clone() },
        Entry { password: "b".into(), ..empty.clone() },
        Entry { id: home, title: "coffre".into(), ..empty.clone() },
        Entry { id: Settings::ID, title: "réglages".into(), ..empty.clone() },
        // Des dates impossibles ne font pas gagner cette version pour toujours.
        Entry {
            id: mine,
            password: "le leur".into(),
            changed: Some(Millis(u64::MAX)),
            updated: Some(Millis(u64::MAX)),
            ..empty.clone()
        },
        Entry {
            id: id(2),
            title: "  ".into(),
            sites: vec!["https://site.example/x".into()],
            ..empty.clone()
        },
        Entry {
            id: id(3),
            otp: Some("pas un code".into()),
            passkeys: vec![passkey(1, 32), passkey(2, 32), passkey(3, 5)],
            ..empty.clone()
        },
        // Refusées par les règles du coffre.
        Entry { id: id(4), title: "x".repeat(5_000), ..empty.clone() },
        Entry { id: id(5), sites: vec!["a.fr".into(); 300], ..empty.clone() },
        Entry { id: id(6), passkeys: vec![passkey(4, 3)], password: SecretString::default(), ..empty },
    ];
    let snapshot = Snapshot { version: VERSION, entries, ingested: BTreeSet::new(), synced: true };
    let key = SymmetricKey::random();
    let sealed = seal(&key, &snapshot_context(), &snapshot).unwrap();
    let action = Action::Login {
        item: id(7),
        title: " ".into(),
        site: String::new(),
        username: String::new(),
        password: "p".into(),
    };
    let deposit = Deposit::seal(&key, &Note { version: VERSION, at: Millis(u64::MAX), action }).unwrap();
    let import = |t: &mut TestSession| {
        t.session.import_autofill(&key, &sealed, std::slice::from_ref(&deposit), home, later(5)).unwrap()
    };
    let report = import(&mut t);
    assert!(report.verified);
    assert_eq!((report.refused, &report.deposits.refused[..]), (4, &[deposit.id][..]));
    assert_eq!((report.created.len(), &report.conflicts[..]), (7, &[id(1)][..]));
    let item = t.session.item(mine).unwrap();
    assert_eq!((password(&item), item.updated_at), ("le leur", later(5)));
    assert_eq!(login_of(&item).password_changed_at, Some(later(5)));
    assert_eq!(past(&t, mine).iter().map(password).collect::<Vec<_>>(), ["le mien"]);
    assert_eq!(t.session.item(id(2)).unwrap().title, "site.example");
    assert!(!format!("{report:?}").contains("le leur"));
    let (generation, items) = (t.session.generation(), active(&t));
    assert_eq!(import(&mut t).unchanged, 9);
    assert_eq!((t.session.generation(), active(&t)), (generation, items));
    t.session.verify().unwrap();
}

/// Le disque tombe à chaque étape : tout ou rien, le journal avec, et recommencer termine.
#[test]
fn coupure_pendant_la_reprise() {
    use crate::session::Source;
    use crate::testing::disk::{Fault, FaultyDisk};
    use keyforge_storage::Store;
    use keyforge_vault::{MasterKeys, VaultEngine};

    let mut phone = phone();
    let home = phone.app.home();
    phone.add(Item { id: id(1), ..login(home, "Banque", "ada", "deux", "banque.fr") });
    phone.add(passkey_item(home, "Banque", 7));
    phone.save("a.fr", "ada", "trois", later(1));
    let keys = SessionKeys::generate();
    let masters = MasterKeys { vault: keys.vault.clone(), identity: keys.identity.clone() };
    let disk = FaultyDisk::new(Vec::new());
    let mut engine = VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW).unwrap();
    let home = engine.vaults()[0].id;
    let old = Millis(NOW.0 - 5_000);
    engine.save_item(Item { id: id(1), ..login(home, "Banque", "ada", "un", "banque.fr") }, old).unwrap();
    engine.close().unwrap();
    let bytes = disk.current();
    let key = &phone.app.keys.autofill;
    let (mut undone, mut late) = (0, 0);
    for step in 0..5_000 {
        let dir = tempfile::tempdir().unwrap();
        let disk = FaultyDisk::new(bytes.clone());
        let mut session =
            Session::open_source(dir.path(), Source::Disk(disk.clone()), &keys, None, NOW).unwrap();
        let lines = session.journal().len();
        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        disk.heal_on_failure();
        let done = session.import_autofill(key, &phone.snapshot, &phone.deposits, home, later(9));
        let faulty = disk.heal() > step;
        let count = session.items(&ItemQuery::default()).unwrap().len();
        let current = password(&session.item(id(1)).unwrap()).to_owned();
        match &done {
            Ok(report) => {
                assert_eq!((count, current.as_str()), (3, "deux"));
                // Une panne pendant la relecture se dit : ne rien effacer.
                assert!(report.verified || faulty);
                late += usize::from(!report.verified);
            }
            Err(_) => {
                assert_eq!((count, current.as_str(), session.journal().len()), (1, "un", lines));
                undone += 1;
            }
        }
        let again = session.import_autofill(key, &phone.snapshot, &phone.deposits, home, later(9)).unwrap();
        assert!(again.verified);
        assert_eq!(session.items(&ItemQuery::default()).unwrap().len(), 3);
        assert_eq!(session.revisions(id(1)).unwrap().len(), 1);
        if !faulty {
            assert!(undone > 4, "{undone} {late}");
            return;
        }
    }
    panic!("jamais entière");
}

/// Reprise avant que le compte iCloud n'ait tout livré : la version entière l'emporte sur celle de
/// l'instantané, qui n'a ni notes ni dossier, et une vieille suppression ne reprend pas l'entrée.
#[test]
fn reprise_puis_synchronisation() {
    use crate::{SyncElement, SyncKey, V1Sources};
    let mut phone = phone();
    let home = phone.app.home();
    let mut rich = login(home, "Banque", "ada", "un", "banque.fr");
    rich.notes = "à garder".into();
    rich.fields = vec![CustomField { label: "Agence".into(), value: "0042".into(), hidden: false }];
    let bank = phone.add(rich);
    let forum = phone.add(login(home, "Forum", "ada", "deux", "forum.example"));
    let (key, sources) = (SyncKey::generate().unwrap(), V1Sources::default());
    let cloud = phone.app.session.sync(&key, &[], &sources, later(1)).unwrap().publish;
    let purge = {
        phone.app.session.purge(&[forum], later(2)).unwrap();
        phone.app.session.sync(&key, &cloud, &sources, later(3)).unwrap().publish
    };
    let mut elements: BTreeMap<String, Vec<u8>> =
        cloud.into_iter().chain(purge).map(|element| (element.name, element.value)).collect();
    let (mut t, report) = reinstall(&phone, later(10));
    assert_eq!(report.created.len(), 2);
    for round in 0..2 {
        let given: Vec<_> = elements
            .iter()
            .map(|(name, value)| SyncElement { name: name.clone(), value: value.clone() })
            .collect();
        let merged = t.session.sync(&key, &given, &sources, later(20 + round)).unwrap();
        elements.extend(merged.publish.into_iter().map(|element| (element.name, element.value)));
    }
    let item = t.session.item(bank).unwrap();
    assert_eq!((item.notes.expose(), item.fields.len(), password(&item)), ("à garder", 1, "un"));
    assert_eq!(password(&t.session.item(forum).unwrap()), "deux");
    // Reprendre encore ne ramène pas la version pauvre.
    assert_eq!(import(&mut t, &phone, later(30)).unchanged, 2);
}

/// Un dépôt versé avant l'instantané, mais dont l'entrée n'y est plus : archivée dans l'ancien coffre,
/// elle n'existe nulle part ailleurs.
#[test]
fn depot_dont_l_entree_manque() {
    let mut phone = phone();
    phone.save("a.fr", "ada", "p", NOW);
    let ingested = phone.app.session.ingest(&phone.deposits, None, NOW).unwrap();
    let item = active(&phone.app)[0].id;
    phone.app.session.set_archived(&[item], true, NOW).unwrap();
    phone.refresh();
    let (t, report) = reinstall(&phone, later(1));
    assert_eq!((report.created.len(), report.deposits), (0, ingested));
    assert_eq!(password(&t.session.item(item).unwrap()), "p");
}

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../vectors/autofill")
}

fn vector_key() -> SymmetricKey {
    SymmetricKey::from_slice(&[0x33; 32]).unwrap()
}

fn vector_deposits() -> Vec<Deposit> {
    #[derive(Deserialize)]
    struct Written {
        id: Id,
        data: String,
    }
    let written: Vec<Written> =
        serde_json::from_slice(&fs::read(folder().join("depots.json")).unwrap()).unwrap();
    let bytes = |text: &str| {
        let pairs = text.as_bytes().chunks(2).map(|pair| std::str::from_utf8(pair).unwrap());
        pairs.map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()
    };
    written.iter().map(|deposit| Deposit { id: deposit.id, data: bytes(&deposit.data) }).collect()
}

/// L'instantané d'avant les favoris et celui d'aujourd'hui, avec les mêmes dépôts : tous deux se lisent,
/// se remplissent et se reprennent.
#[test]
fn vecteurs_figes() {
    for (name, favorites) in [("sans-favori.bin", 0), ("avec-favori.bin", 1)] {
        let (key, deposits) = (vector_key(), vector_deposits());
        let snapshot = fs::read(folder().join(name)).unwrap();
        let reader = Autofill::open(&key, &snapshot, &deposits).unwrap();
        assert!(reader.unreadable().is_empty(), "{name}");
        let list = reader.list(Wanted::Password, &["banque.example".into()], "");
        assert_eq!((titles(&list.suggested), list.others.len()), (vec!["Banque"], 2), "{name}");
        assert_eq!(list.suggested.iter().filter(|entry| entry.favorite).count(), favorites, "{name}");
        let filled = reader.credential(id(1), &site("banque.example")).unwrap();
        assert_eq!(filled.password.expose(), "motdepasse-3", "{name}");
        assert_eq!(reader.passkeys("banque.example", &[]).len(), 1, "{name}");

        let mut t = session();
        let home = t.home();
        let report = t.session.import_autofill(&key, &snapshot, &deposits, home, later(100)).unwrap();
        assert_eq!((report.created.len(), report.refused, report.verified), (4, 0, true), "{name}");
        assert_eq!(report.deposits.done, [id(60), id(61), id(62), id(63)], "{name}");
        let passwords: Vec<_> = [1, 2, 5].map(|n| t.session.item(id(n)).unwrap()).to_vec();
        let passwords: Vec<_> = passwords.iter().map(password).collect();
        assert_eq!(passwords, ["motdepasse-3", "motdepasse-2", "motdepasse-4"], "{name}");
        assert_eq!(t.session.item(id(3)).unwrap().kind(), ItemKind::Otp);
        assert_eq!(t.session.item(id(4)).unwrap().kind(), ItemKind::Passkey);
        let otp = Otp::of_item(&t.session.item(id(1)).unwrap()).unwrap();
        assert_eq!(otp.kind(), keyforge_auth::OtpKind::Hotp { counter: 7 }, "{name}");
        assert_eq!(t.session.item(id(1)).unwrap().favorite, favorites == 1);
    }
}

/// Le lecteur d'avant, recopié tel qu'il était : il lit le nouvel instantané, et n'y perd que ce qu'il ne
/// connaissait pas.
#[test]
fn un_ancien_lecteur_lit_le_nouvel_instantane() {
    #[derive(Deserialize)]
    struct OldEntry {
        id: Id,
        title: String,
        sites: Vec<String>,
        username: String,
        password: SecretString,
        changed: Option<Millis>,
        otp: Option<SecretString>,
        passkeys: Vec<Passkey>,
    }
    #[derive(Deserialize)]
    struct OldSnapshot {
        version: u16,
        entries: Vec<OldEntry>,
        ingested: BTreeSet<Id>,
        synced: bool,
    }
    let read = |name: &str| {
        let bytes = fs::read(folder().join(name)).unwrap();
        let snapshot: OldSnapshot = open(&vector_key(), &snapshot_context(), &bytes).unwrap();
        assert_eq!((snapshot.version, snapshot.synced), (1, true));
        let entries = snapshot.entries.into_iter().map(|entry| {
            let OldEntry { id, title, sites, username, password, changed, otp, passkeys } = entry;
            (id, title, sites, username, password, changed, otp, passkeys)
        });
        (entries.collect::<Vec<_>>(), snapshot.ingested)
    };
    assert_eq!(read("avec-favori.bin"), read("sans-favori.bin"));
}

/// Écrit `avec-favori.bin`, une seule fois : le même contenu que `sans-favori.bin`, écrit par la version
/// d'avant, avec ce que celle-ci ajoute.
#[test]
#[ignore = "écrit vectors/autofill/avec-favori.bin, une fois pour toutes"]
fn ecrire_le_vecteur() {
    let path = folder().join("avec-favori.bin");
    assert!(!path.exists(), "le vecteur existe déjà et ne se refait pas");
    let old = fs::read(folder().join("sans-favori.bin")).unwrap();
    let mut snapshot: Snapshot = open(&vector_key(), &snapshot_context(), &old).unwrap();
    for entry in &mut snapshot.entries {
        (entry.favorite, entry.updated) = (entry.id == id(1), Some(NOW));
    }
    fs::write(path, seal(&vector_key(), &snapshot_context(), &snapshot).unwrap()).unwrap();
}

/// Une entrée quelconque, parmi peu de valeurs pour que beaucoup se ressemblent.
fn entry() -> impl Strategy<Value = Item> {
    let codes = prop_oneof![3 => Just(0u8), 1 => 1u8..4];
    ((1u8..6, 0u8..3, 0u8..3, 0u8..3), (0u8..3, codes, 0u8..4), any::<(bool, bool)>()).prop_map(
        |((rank, title, user, site), (password, code, kind), (trashed, archived))| {
            let vault = Id::from_bytes([0; 16]);
            let title = ["Banque", "Forum", "Wi-Fi"][usize::from(title)];
            let mut item = if kind == 0 {
                passkey_item(vault, title, 1 + password)
            } else {
                let user = ["", "ada", "bob"][usize::from(user)];
                let site = ["", "a.fr", "b.fr"][usize::from(site)];
                let password = ["un", "deux", "trois"][usize::from(password)];
                let item = login(vault, title, user, password, site);
                match code {
                    0 => item,
                    1 => with_otp(item, TOTP),
                    code => with_otp(item, &HOTP.replace("counter=0", &format!("counter={code}"))),
                }
            };
            (item.id, item.trashed_at, item.archived) = (id(rank), trashed.then_some(NOW), archived);
            item
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(120))]

    /// Deux coffres quelconques, l'instantané de l'un repris dans l'autre : tout ce qu'ils disaient s'y
    /// trouve ensuite, dans une entrée ou dans son historique ; chaque passkey est une entrée ; et la
    /// refaire ne change rien.
    #[test]
    fn rien_ne_se_perd(
        theirs in proptest::collection::vec((entry(), 0u64..9), 0..6),
        ours in proptest::collection::vec((entry(), 0u64..9), 0..6),
        saves in proptest::collection::vec((0u8..3, 0u8..3, 0u8..4), 0..4),
        before in any::<bool>(),
    ) {
        let mut phone = phone();
        let fill = |t: &mut TestSession, items: Vec<(Item, u64)>| {
            let home = t.home();
            for (mut item, date) in items {
                let (trashed, archived) = (item.trashed_at.take(), item.archived);
                item.vault = home;
                let id = item.id;
                t.save_at(item, later(date));
                if trashed.is_some() && !archived {
                    t.session.trash(&[id], later(date)).unwrap();
                }
            }
        };
        fill(&mut phone.app, theirs);
        phone.refresh();
        if before {
            as_before(&mut phone);
        }
        // Ce que l'extension a enregistré depuis, jamais versé.
        for (rank, (user, site, password)) in (10..).zip(saves) {
            let user = ["", "ada", "bob"][usize::from(user)];
            let site = ["a.fr", "b.fr", "c.fr"][usize::from(site)];
            let password = ["un", "deux", "trois", "quatre"][usize::from(password)];
            phone.save(site, user, password, later(rank));
        }
        let mut t = session();
        fill(&mut t, ours);
        // Un même identifiant tiré au hasard ne désigne jamais deux types d'entrées ; sans dépôt, cela se
        // supporte aussi.
        for item in active(&phone.app) {
            let own = t.session.item(item.id).map_or(item.kind(), |own| own.kind());
            prop_assume!(phone.deposits.is_empty() || own == item.kind());
        }

        // Ce que chacun disait : mot de passe, avec son nom et chacun de ses sites, générateur, passkey.
        type Facts = std::collections::BTreeSet<String>;
        let facts = |item: &Item| -> Facts {
            let mut facts = Facts::new();
            match &item.payload {
                Payload::Login(login) => {
                    let password = login.password.expose();
                    facts.insert(password.to_owned());
                    facts.extend(login.urls.iter().map(|site| format!("{password} sur {site}")));
                    if !login.username.is_empty() {
                        facts.insert(format!("{password} de {}", login.username));
                    }
                    facts.extend(Otp::of_item(item).map(|otp| format!("code {:?}", otp.secret().expose())));
                }
                Payload::Passkey(passkey) => {
                    facts.insert(format!("passkey {:?}", passkey.credential_id));
                }
                _ => {}
            }
            facts
        };
        let current = |t: &TestSession| -> Facts {
            t.session.engine().unwrap().all::<Item>().unwrap().iter().flat_map(facts).collect()
        };
        let past = |t: &TestSession| -> Facts {
            let revisions = t.session.engine().unwrap().all::<Revision>().unwrap();
            revisions.iter().flat_map(|revision| facts(&revision.item)).collect()
        };
        let (before, old) = (current(&t), past(&t));
        let mut snapshot: Facts = active(&phone.app).iter().flat_map(facts).collect();
        for deposit in &phone.deposits {
            if let Action::Login { password, .. } = deposit.open(&phone.app.keys.autofill).unwrap().action {
                snapshot.insert(password.expose().to_owned());
            }
        }
        prop_assert_eq!(import(&mut t, &phone, later(100)).refused, 0);
        let (now, after) = (current(&t), past(&t));
        for fact in before.iter().chain(&old).chain(&snapshot) {
            prop_assert!(now.contains(fact) || after.contains(fact), "{fact}");
        }
        // Une passkey remplacée exprès dans ce coffre reste dans son historique ; toute autre sert.
        for fact in snapshot.iter().filter(|fact| fact.starts_with("passkey")) {
            prop_assert!(now.contains(fact) || old.contains(fact), "{fact}");
        }
        t.session.verify().unwrap();
    }
}
