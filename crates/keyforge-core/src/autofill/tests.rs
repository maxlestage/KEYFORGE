use super::*;
use crate::testing::*;
use crate::{ErrorCode, ItemQuery, Saved, SessionKeys};
use keyforge_domain::ItemKind;
use keyforge_identity::passkey::{self, Flags};
use keyforge_testkit::{NOW, api_secret, login, note};
use proptest::prelude::*;

pub(super) const HOTP: &str =
    "otpauth://hotp/Banque:ada?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Banque&counter=0";
pub(super) const TOTP: &str =
    "otpauth://totp/Banque:ada?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Banque";

/// L'app et l'extension, avec leur trousseau partagé.
pub(super) struct Phone {
    pub(super) app: TestSession,
    pub(super) snapshot: Vec<u8>,
    pub(super) deposits: Vec<Deposit>,
}

pub(super) fn phone() -> Phone {
    phone_of(session())
}

fn phone_of(app: TestSession) -> Phone {
    let snapshot = app.session.autofill_snapshot().unwrap();
    Phone { app, snapshot, deposits: Vec::new() }
}

impl Phone {
    pub(super) fn add(&mut self, item: Item) -> Id {
        let id = self.app.save(item);
        self.refresh();
        id
    }

    pub(super) fn refresh(&mut self) {
        self.snapshot = self.app.session.autofill_snapshot().unwrap();
    }

    pub(super) fn reader(&self) -> Autofill {
        Autofill::open(&self.app.keys.autofill, &self.snapshot, &self.deposits).unwrap()
    }

    /// L'extension enregistre un identifiant.
    pub(super) fn save(&mut self, service: &str, username: &str, password: &str, now: Millis) {
        let deposit = self.reader().save(&request(service, username, password), now).unwrap();
        self.deposits.extend(deposit);
    }

    /// L'app s'ouvre : elle verse, refait l'instantané, efface.
    fn sync(&mut self, now: Millis) -> Ingested {
        let ingested = self.app.session.ingest(&self.deposits, None, now).unwrap();
        self.refresh();
        self.deposits.retain(|deposit| !ingested.done.contains(&deposit.id));
        ingested
    }

    fn active(&self) -> Vec<Item> {
        let summaries = self.app.session.items(&ItemQuery::default()).unwrap();
        summaries.iter().map(|summary| self.app.session.item(summary.id).unwrap()).collect()
    }
}

fn request(service: &str, username: &str, password: &str) -> SaveRequest {
    SaveRequest { service: service.into(), username: username.into(), password: password.into(), title: None }
}

pub(super) fn site(name: &str) -> Destination {
    Destination::Services(vec![name.into()])
}

pub(super) fn titles(entries: &[AutofillEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.title.as_str()).collect()
}

pub(super) fn with_otp(mut item: Item, uri: &str) -> Item {
    if let Payload::Login(login) = &mut item.payload {
        login.otp = Some(uri.into());
    }
    item
}

pub(super) fn new_passkey(user: &str, handle: &[u8]) -> PasskeyRequest {
    PasskeyRequest {
        relying_party: "banque.fr".into(),
        username: user.into(),
        user_handle: handle.into(),
        algorithms: vec![-257, -7],
        excluded: Vec::new(),
    }
}

/// Le contrat (§7), champ par champ.
#[test]
fn l_instantane_ne_contient_que_le_necessaire() {
    let mut phone = phone();
    let home = phone.app.home();
    let mut rich = with_otp(login(home, "Banque", "ada", "motdepasse", "https://banque.fr/login"), TOTP);
    rich.notes = "NOTE-CACHÉE".into();
    rich.tags = vec!["ÉTIQUETTE".into()];
    rich.folder = "DOSSIER".into();
    rich.fields = vec![keyforge_domain::CustomField {
        label: "LIBELLÉ".into(),
        value: "CHAMP-CACHÉ".into(),
        hidden: true,
    }];
    let id = phone.add(rich);
    phone.add(note(home, "NOTE-SEULE", "CONTENU"));
    phone.add(api_secret(home, "CLÉ-API", "VALEUR"));
    let archived = phone.add(login(home, "ARCHIVÉE", "x", "p", ""));
    let trashed = phone.add(login(home, "JETÉE", "x", "p", ""));
    phone.app.session.set_archived(&[archived], true, NOW).unwrap();
    phone.app.session.trash(&[trashed], NOW).unwrap();
    phone.refresh();

    let key = &phone.app.keys.autofill;
    let json = keyforge_crypto::open(key, &snapshot_context(), &phone.snapshot).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(value["entries"].as_array().unwrap().len(), 1);
    let entry = value["entries"][0].as_object().unwrap();
    let mut fields: Vec<_> = entry.keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        ["changed", "id", "otp", "passkeys", "password", "sites", "title", "updated", "username"]
    );
    assert_eq!(entry["id"], id.to_string());
    // Favorite, elle le dit, et rien de plus.
    phone.app.session.set_favorite(&[id], true, NOW).unwrap();
    let favorite = serde_json::to_value(&phone.app.session.autofill_entries().unwrap()[0]).unwrap();
    assert_eq!((favorite.as_object().unwrap().len(), &favorite["favorite"]), (10, &true.into()));
    assert_eq!((value.as_object().unwrap().len(), &value["synced"]), (4, &false.into()));

    // Rien n'est lisible sans la clé, ni avec une autre clé de la session.
    assert!(!phone.snapshot.windows(6).any(|bytes| bytes == b"Banque"));
    let keys = &phone.app.keys;
    for wrong in [&keys.vault, &keys.identity] {
        assert_eq!(code(Autofill::open(wrong, &phone.snapshot, &[])), ErrorCode::WrongKey);
    }
    // Ni `Debug` ne montre un secret.
    let debug = format!("{:?}", phone.reader());
    assert!(!debug.contains("motdepasse") && !debug.contains("GEZDG"));
}

#[test]
fn instantane_abime_ou_plus_recent() {
    let phone = phone();
    let key = &phone.app.keys.autofill;
    for at in 0..phone.snapshot.len() {
        let mut altered = phone.snapshot.clone();
        altered[at] ^= 1;
        assert!(Autofill::open(key, &altered, &[]).is_err());
        assert!(Autofill::open(key, &phone.snapshot[..at], &[]).is_err());
    }
    let sealed = |value: serde_json::Value| seal(key, &snapshot_context(), &value).unwrap();
    let newer = sealed(serde_json::json!({ "version": 2, "tout": "autre" }));
    assert_eq!(code(Autofill::open(key, &newer, &[])), ErrorCode::NewerVersion);
    let absurd = sealed(serde_json::json!({ "version": 1, "entries": 3 }));
    assert_eq!(code(Autofill::open(key, &absurd, &[])), ErrorCode::Damaged);
    // Un dépôt n'est pas un instantané.
    let deposit = phone.reader().save(&request("a.fr", "a", "b"), NOW).unwrap().unwrap();
    assert_eq!(code(Autofill::open(key, &deposit.data, &[])), ErrorCode::WrongKey);
}

/// Les cas de `AutoFillTests.swift` : le site demandé d'abord, puis les sous-domaines, puis le
/// reste.
#[test]
fn liste_par_site() {
    let mut phone = phone();
    let home = phone.app.home();
    phone.add(login(home, "Zeta", "x", "p", "https://google.com/a"));
    phone.add(login(home, "Compte", "y", "p", "accounts.google.com"));
    phone.add(login(home, "Alpha", "x", "p", "www.google.com"));
    phone.add(login(home, "Faux", "z", "p", "notgoogle.com"));
    phone.add(login(home, "Sans mot de passe", "w", "", "google.com"));
    phone.add(login(home, "Élodie", "z", "p", ""));
    phone.add(with_otp(login(home, "Codes", "c", "", "google.com"), TOTP));

    let reader = phone.reader();
    let google = ["https://www.google.com:443/login".to_owned()];
    let list = reader.list(Wanted::Password, &google, "");
    assert_eq!(titles(&list.suggested), ["Alpha", "Zeta", "Compte"]);
    assert_eq!(titles(&list.others), ["Élodie", "Faux"]);
    assert_eq!(list.suggested[0].site.as_deref(), Some("google.com"));
    // La recherche, sans accents.
    assert_eq!(titles(&reader.list(Wanted::Password, &google, " ELODIE ").others), ["Élodie"]);
    // Un code de validation demandé : seules les entrées qui en ont un.
    let codes = reader.list(Wanted::Code, &google, "");
    assert_eq!((titles(&codes.suggested), codes.others.len()), (vec!["Codes"], 0));
    // iOS n'a rien dit du site : rien n'est suggéré.
    let blind = reader.list(Wanted::Password, &[], "");
    assert_eq!((blind.suggested.len(), blind.others.len()), (0, 5));
}

/// Les favorites d'abord, mais jamais devant l'entrée du site exact.
#[test]
fn favorites_en_tete() {
    let mut phone = phone();
    let home = phone.app.home();
    let mut favorites = Vec::new();
    for (title, url, favorite) in [
        ("Alpha", "banque.fr", false),
        ("Zeta", "banque.fr", true),
        ("Autre", "login.banque.fr", false),
        ("Sous-domaine", "login.banque.fr", true),
        ("Blog", "blog.example", false),
        ("Voyage", "voyage.example", true),
    ] {
        let id = phone.add(login(home, title, "ada", "p", url));
        favorites.extend(favorite.then_some(id));
    }
    phone.app.session.set_favorite(&favorites, true, NOW).unwrap();
    phone.refresh();
    let list = phone.reader().list(Wanted::Password, &["banque.fr".into()], "");
    assert_eq!(titles(&list.suggested), ["Zeta", "Alpha", "Sous-domaine", "Autre"]);
    assert_eq!(titles(&list.others), ["Voyage", "Blog"]);
    assert_eq!(list.others.iter().map(|entry| entry.favorite).collect::<Vec<_>>(), [true, false]);
    // Un mot de passe changé par l'extension ne la déclasse pas.
    phone.save("voyage.example", "ada", "neuf", later(1));
    assert_eq!(
        titles(&phone.reader().list(Wanted::Password, &[], "").others)[..2],
        ["Sous-domaine", "Voyage"]
    );
}

/// Un site ne reçoit jamais l'identifiant d'un autre domaine, même si l'extension le demande par
/// son identifiant.
#[test]
fn jamais_un_autre_domaine() {
    let mut phone = phone();
    let home = phone.app.home();
    for (own, asked, allowed) in [
        ("banque.fr", "banque.fr", true),
        ("banque.fr", "https://login.banque.fr/x", true),
        ("banque.fr", "banque.fr.mal.example", false),
        ("banque.fr", "fausse-banque.fr", false),
        ("banque.fr", "https://banque.fr@mal.example/", false),
        ("banque.fr", "https://mal.example\\@banque.fr/", false),
        ("a.co.uk", "b.co.uk", false),
        ("co.uk", "mal.co.uk", false),
        ("github.io", "mal.github.io", false),
        ("alice.github.io", "mal.github.io", false),
        ("apple.com", "аpple.com", false),
        ("apple.com", "xn--pple-43d.com", false),
        ("müller.de", "xn--mller-kva.de", true),
        ("localhost:3000", "http://localhost:3000", true),
        ("", "banque.fr", false),
        ("pas un site", "banque.fr", false),
        ("banque.fr", "", false),
    ] {
        let id = phone.add(with_otp(login(home, "Entrée", "ada", "p", own), TOTP));
        let reader = phone.reader();
        let expected = if allowed { None } else { Some(ErrorCode::Refused) };
        let refusal = |code: Option<CoreError>| code.map(|error| error.code);
        assert_eq!(refusal(reader.credential(id, &site(asked)).err()), expected, "{own} pour {asked}");
        assert_eq!(refusal(reader.code(id, &site(asked), NOW).err()), expected, "{own} pour {asked}");
        assert_eq!(reader.list(Wanted::Password, &[asked.into()], "").suggested.is_empty(), !allowed);
        // Choisie par l'utilisateur, averti : c'est à lui de décider.
        assert_eq!(reader.credential(id, &Destination::ChosenByUser).unwrap().password.expose(), "p");
        phone.app.session.purge(&[id], NOW).unwrap();
    }
}

#[test]
fn identifiant_rempli_et_entree_disparue() {
    let mut phone = phone();
    let home = phone.app.home();
    let named = phone.add(login(home, "Banque", " ada ", "p", "banque.fr"));
    let nameless = phone.add(login(home, "Forum", "", "p", "forum.example"));
    let empty = phone.add(login(home, "Vide", "x", "", "banque.fr"));
    let reader = phone.reader();
    assert_eq!(reader.credential(named, &site("banque.fr")).unwrap().user, "ada");
    assert_eq!(reader.credential(nameless, &site("forum.example")).unwrap().user, "Forum");
    assert_eq!(code(reader.credential(empty, &site("banque.fr"))), ErrorCode::Refused);
    assert_eq!(code(reader.credential(Id::random(), &Destination::ChosenByUser)), ErrorCode::NotFound);
    assert_eq!(code(reader.code(named, &site("banque.fr"), NOW)), ErrorCode::Refused);
}

/// `VaultSave.plan`, cas par cas (`AutoFillTests.swift`).
#[test]
fn plan_d_enregistrement() {
    let mut phone = phone();
    let home = phone.app.home();
    let bank = phone.add(login(home, "Banque", "Moi@exemple.fr", "ancien", "https://www.banque.fr/login"));
    phone.add(login(home, "Banque pro", "pro", "p", "banque.fr"));
    let forum = phone.add(login(home, "Forum", "", "f", "forum.example"));
    let reader = phone.reader();
    let plan =
        |service: &str, user: &str, password: &str| reader.save_plan(&request(service, user, password));
    let updates = |plan: SavePlan| match plan {
        SavePlan::Update { entry } => Some(entry.id),
        _ => None,
    };
    let adds = |plan: SavePlan| match plan {
        SavePlan::Add { title } => Some(title),
        _ => None,
    };

    assert_eq!(plan("banque.fr", "moi@exemple.fr", "ancien"), SavePlan::Unchanged);
    assert_eq!(plan("banque.fr", "x", ""), SavePlan::Unchanged);
    assert_eq!(updates(plan("https://banque.fr/x", " moi@exemple.fr ", "neuf")), Some(bank));
    // L'unique entrée du site sans nom d'utilisateur, mais jamais un choix au hasard entre deux.
    assert_eq!(updates(plan("forum.example", "", "g")), Some(forum));
    assert_eq!(adds(plan("banque.fr", "", "g")).as_deref(), Some("banque.fr"));
    // Un sous-domaine n'est pas le même site, un autre port non plus.
    assert_eq!(adds(plan("secure.banque.fr", "moi@exemple.fr", "z")).as_deref(), Some("secure.banque.fr"));
    assert_eq!(updates(plan("https://banque.fr:8443", "moi@exemple.fr", "z")), Some(bank));
    assert_eq!(adds(plan("", "moi", "z")).as_deref(), Some("Sans titre"));
    let titled = SaveRequest { title: Some(" Ma banque ".into()), ..request("banque.fr", "neuf", "x") };
    assert_eq!(adds(reader.save_plan(&titled)).as_deref(), Some("Ma banque"));
}

/// Un mot de passe déjà rangé pour ce compte n'est pas à enregistrer, même s'il y a des doublons ou si
/// le formulaire n'a pas donné le nom d'utilisateur.
#[test]
fn mot_de_passe_deja_connu() {
    let mut phone = phone();
    let home = phone.app.home();
    for (user, password) in [("ada", "un"), ("ada", "deux"), ("bob", "trois")] {
        phone.add(login(home, "Banque", user, password, "banque.fr"));
    }
    let reader = phone.reader();
    for (user, password) in [("ada", "un"), ("ada", "deux"), ("", "deux"), ("", "trois")] {
        let plan = reader.save_plan(&request("banque.fr", user, password));
        assert_eq!(plan, SavePlan::Unchanged, "{user} {password}");
    }
    // Celui d'un autre compte, ou d'un autre site, ne dit rien de celui-ci.
    assert!(matches!(reader.save_plan(&request("banque.fr", "bob", "un")), SavePlan::Update { .. }));
    assert!(matches!(reader.save_plan(&request("banque.fr", "eve", "un")), SavePlan::Add { .. }));
    assert!(matches!(reader.save_plan(&request("forum.example", "", "un")), SavePlan::Add { .. }));
}

#[test]
fn nouvel_identifiant_vu_puis_verse() {
    let mut phone = phone();
    phone.save("https://www.boutique.example/inscription", " ada ", "un", later(1_000));
    // L'extension voit son dépôt avant que l'app ne l'ait versé, et peut le corriger.
    let list = phone.reader().list(Wanted::Password, &["boutique.example".into()], "");
    assert_eq!(titles(&list.suggested), ["boutique.example"]);
    let id = list.suggested[0].id;
    phone.save("boutique.example", "ADA", "deux", later(500));
    assert_eq!(phone.deposits.len(), 2);
    assert!(phone.reader().save(&request("boutique.example", "ada", "deux"), later(1)).unwrap().is_none());

    let before = phone.app.session.journal().len();
    // Dans le désordre, et en double.
    phone.deposits.reverse();
    phone.deposits.push(phone.deposits[0].clone());
    let ingested = phone.app.session.ingest(&phone.deposits, None, later(9_000)).unwrap();
    assert_eq!((ingested.done.len(), ingested.refused.len()), (2, 0));
    let item = phone.app.session.item(id).unwrap();
    let Payload::Login(saved) = &item.payload else { panic!() };
    assert_eq!((item.title.as_str(), saved.username.as_str()), ("boutique.example", "ada"));
    assert_eq!((saved.password.expose(), &saved.urls[..]), ("deux", &["boutique.example".to_owned()][..]));
    assert_eq!((item.vault, item.created_at), (phone.app.home(), later(1_000)));
    let past = phone.app.session.revisions(id).unwrap();
    assert_eq!((past.len(), past[0].secret_replaced), (1, true));
    let kinds: Vec<_> = phone.app.session.journal()[before..].iter().map(|event| event.kind).collect();
    assert_eq!(kinds, [EventKind::ItemCreated, EventKind::ItemUpdated, EventKind::AutoFilled]);

    // Reverser ne change rien, même entre-temps modifié, même effacé.
    phone.app.save_at(with_password(item, "trois"), later(10_000));
    let generation = phone.app.session.generation();
    assert_eq!(phone.app.session.ingest(&phone.deposits, None, later(11_000)).unwrap(), ingested);
    assert_eq!(phone.app.session.generation(), generation);
    assert_eq!(password(&phone.app.session.item(id).unwrap()), "trois");
    // L'app tuée avant d'effacer les dépôts : l'extension ne les rejoue pas.
    phone.refresh();
    assert_eq!(phone.reader().credential(id, &site("boutique.example")).unwrap().password.expose(), "trois");
    phone.app.session.purge(&[id], later(12_000)).unwrap();
    phone.app.session.ingest(&phone.deposits, None, later(13_000)).unwrap();
    assert_eq!(phone.active().len(), 0);
}

#[test]
fn mot_de_passe_remplace() {
    let mut phone = phone();
    let home = phone.app.home();
    let mut item = with_otp(login(home, "Banque", "ada", "ancien", "banque.fr"), TOTP);
    item.notes = "à garder".into();
    let id = phone.add(item);
    phone.save("banque.fr", "ada", "neuf", later(1_000));
    assert_eq!(phone.reader().credential(id, &site("banque.fr")).unwrap().password.expose(), "neuf");
    phone.sync(later(2_000));
    assert!(phone.deposits.is_empty());
    let item = phone.app.session.item(id).unwrap();
    let Payload::Login(login) = &item.payload else { panic!() };
    assert_eq!((login.password.expose(), item.notes.expose()), ("neuf", "à garder"));
    assert_eq!((login.password_changed_at, login.otp.is_some()), (Some(later(1_000)), true));
    let past = phone.app.session.revisions(id).unwrap();
    assert_eq!(password(&phone.app.session.revision(past[0].id).unwrap()), "ancien");
}

/// Changé des deux côtés : le plus récent reste, l'autre est dans l'historique.
#[test]
fn mot_de_passe_change_des_deux_cotes() {
    let mut phone = phone();
    let home = phone.app.home();
    let id = phone.add(login(home, "Banque", "ada", "ancien", "banque.fr"));
    phone.save("banque.fr", "ada", "extension", later(1_000));
    let item = phone.app.session.item(id).unwrap();
    phone.app.save_at(with_password(item, "app"), later(2_000));
    phone.sync(later(3_000));
    assert_eq!(password(&phone.app.session.item(id).unwrap()), "app");
    let past = phone.app.session.revisions(id).unwrap();
    let past: Vec<_> = past.iter().map(|r| phone.app.session.revision(r.id).unwrap()).collect();
    let past: Vec<_> = past.iter().map(password).collect();
    assert_eq!(past, ["ancien", "extension"]);
}

/// Le site a déjà accepté ce mot de passe : l'entrée jetée ou effacée revient.
#[test]
fn entree_jetee_ou_effacee_entre_temps() {
    for erase in [false, true] {
        let mut phone = phone();
        let home = phone.app.home();
        let id = phone.add(login(home, "Banque", "ada", "ancien", "banque.fr"));
        phone.save("banque.fr", "", "neuf", later(1_000));
        phone.app.session.trash(&[id], later(2_000)).unwrap();
        if erase {
            phone.app.session.purge(&[id], later(2_000)).unwrap();
        }
        phone.sync(later(3_000));
        let item = phone.app.session.item(id).unwrap();
        assert!(item.is_active());
        let Payload::Login(login) = &item.payload else { panic!() };
        assert_eq!((login.username.as_str(), login.password.expose()), ("ada", "neuf"));
        assert_eq!(item.title, "Banque");
    }
}

#[test]
fn codes_de_validation() {
    let mut phone = phone();
    let home = phone.app.home();
    let timed = phone.add(with_otp(login(home, "Heure", "ada", "p", "banque.fr"), TOTP));
    let counted = phone.add(with_otp(login(home, "Compteur", "ada", "p", "banque.fr"), HOTP));
    let broken = {
        // Un code illisible, venu d'un import.
        let item = with_otp(login(home, "Illisible", "ada", "p", "banque.fr"), "n'importe quoi");
        let id = item.id;
        phone
            .app
            .session
            .change(NOW, |c| Ok((c.tx.put(&item)?, c.log(EventKind::Imported, None, None)?)))
            .unwrap();
        phone.refresh();
        id
    };
    let bank = site("banque.fr");
    let mut reader = phone.reader();
    assert_eq!(reader.code(timed, &bank, NOW).unwrap(), phone.app.session.code(timed, NOW).unwrap());
    assert_eq!(reader.code(counted, &bank, NOW).unwrap(), crate::ValidationCode::OnDemand);
    assert_eq!(code(reader.code(broken, &bank, NOW)), ErrorCode::Refused);
    assert_eq!(code(reader.next_code(timed, &bank, NOW)), ErrorCode::Refused);
    assert_eq!(code(reader.next_code(counted, &site("autre.fr"), NOW)), ErrorCode::Refused);

    // Les codes de la RFC 4226, chacun une seule fois, d'une ouverture à l'autre.
    let mut codes = Vec::new();
    for _ in 0..3 {
        let next = phone.reader().next_code(counted, &bank, NOW).unwrap();
        phone.deposits.push(next.deposit);
        codes.push(next.value.expose().to_owned());
    }
    assert_eq!(codes, ["755224", "287082", "359152"]);
    // Le premier dépôt versé après les autres ne ramène pas le compteur en arrière.
    let first = phone.deposits.remove(0);
    phone.sync(later(1));
    phone.deposits.push(first);
    phone.sync(later(2));
    assert_eq!(phone.app.session.next_code(counted, later(3)).unwrap().expose(), "969429");
    assert!(phone.app.session.revisions(counted).unwrap().is_empty());
}

/// L'app a pris de l'avance sur un dépôt pas encore versé.
#[test]
fn compteur_jamais_en_arriere() {
    let mut phone = phone();
    let home = phone.app.home();
    let id = phone.add(with_otp(login(home, "Compteur", "ada", "p", "banque.fr"), HOTP));
    let first = phone.reader().next_code(id, &site("banque.fr"), NOW).unwrap();
    for _ in 0..3 {
        phone.app.session.next_code(id, NOW).unwrap();
    }
    phone.refresh();
    phone.deposits.push(first.deposit);
    assert_eq!(phone.reader().next_code(id, &site("banque.fr"), NOW).unwrap().value.expose(), "969429");
    phone.sync(NOW);
    assert_eq!(phone.app.session.next_code(id, NOW).unwrap().expose(), "969429");
}

#[test]
fn passkey_creee_puis_utilisee() {
    let mut phone = phone();
    let travail = phone.app.vault("Travail");
    phone.add(login(phone.app.home(), "Autre", "bob", "p", "banque.fr"));
    phone.add(login(travail, "Banque", "Ada", "p", "https://www.banque.fr/"));
    let created = phone.reader().create_passkey(&new_passkey("ada", b"42"), Flags::VERIFIED, NOW).unwrap();
    phone.deposits.push(created.deposit);
    let id = created.value.credential_id;

    let mut item = None;
    for ingested in [false, true] {
        if ingested {
            phone.sync(later(1));
        }
        let reader = phone.reader();
        let choices = reader.passkeys("banque.fr", &[]);
        assert_eq!((choices.len(), choices[0].title.as_str()), (1, "Banque"));
        assert_eq!((choices[0].username.as_str(), &choices[0].credential_id), ("ada", &id));
        assert_eq!(*item.get_or_insert(choices[0].item), choices[0].item);
        let answer = reader.sign_in(&id, "banque.fr", &[], &[7; 32], Flags::VERIFIED).unwrap();
        assert_eq!((&answer.credential_id, answer.user_handle.expose()), (&id, &b"42"[..]));
        // Elle ne se remplit pas comme un mot de passe.
        assert_eq!(reader.list(Wanted::Password, &["banque.fr".into()], "").suggested.len(), 2);
    }
    // Dans le coffre de l'identifiant du même compte, qui sait maintenant l'avoir.
    let item = phone.app.session.item(item.unwrap()).unwrap();
    assert_eq!((item.vault, item.title.as_str()), (travail, "Banque"));
    let summaries = phone.app.session.items(&ItemQuery::default()).unwrap();
    let with: Vec<_> =
        summaries.iter().filter(|s| s.has_passkey).map(|s| (s.title.as_str(), s.kind)).collect();
    assert_eq!(with.len(), 2);
    assert!(with.contains(&("Banque", ItemKind::Login)) && with.contains(&("Banque", ItemKind::Passkey)));
}

/// `rp.id` exact, `allowCredentials`, `excludeCredentials`.
#[test]
fn choix_d_une_passkey() {
    let mut phone = phone();
    let home = phone.app.home();
    let mut ids = Vec::new();
    for (relying_party, user) in
        [("banque.fr", "ada"), ("banque.fr", "bob"), ("login.banque.fr", "ada"), ("alice.github.io", "ada")]
    {
        let request =
            PasskeyRequest { relying_party: relying_party.into(), ..new_passkey(user, user.as_bytes()) };
        let created = phone.reader().create_passkey(&request, Flags::VERIFIED, NOW).unwrap();
        ids.push(created.value.credential_id);
        phone.deposits.push(created.deposit);
    }
    phone.add(login(home, "Banque", "ada", "p", "banque.fr"));
    phone.sync(NOW);
    let mut reader = phone.reader();
    let found = |rp: &str, allowed: &[Vec<u8>]| -> Vec<Vec<u8>> {
        phone.reader().passkeys(rp, allowed).into_iter().map(|choice| choice.credential_id).collect()
    };
    assert_eq!(found("banque.fr", &[]), ids[..2]);
    assert_eq!(found("banque.fr", &ids[1..]), ids[1..2]);
    assert_eq!(found("banque.fr", &[vec![1, 2, 3]]).len(), 0);
    for other in ["login.banque.fr.mal.example", "fr", "BANQUE.fr", "mal.github.io", "github.io", ""] {
        assert_eq!(found(other, &[]).len(), 0, "{other}");
        let refused = reader.sign_in(&ids[0], other, &[], &[0; 32], Flags::VERIFIED);
        assert_eq!(code(refused), ErrorCode::NotFound);
    }
    let refused = reader.sign_in(&ids[0], "banque.fr", &ids[1..2], &[0; 32], Flags::VERIFIED);
    assert_eq!(code(refused), ErrorCode::NotFound);

    let excluded = PasskeyRequest { excluded: vec![vec![9], ids[0].clone()], ..new_passkey("eve", b"eve") };
    let refused = reader.create_passkey(&excluded, Flags::VERIFIED, NOW);
    assert_eq!(code(refused), ErrorCode::AlreadyExists);
    // Une passkey d'un autre site dans la liste n'exclut rien, et ne se dit pas.
    let elsewhere = PasskeyRequest { excluded: vec![ids[2].clone()], ..new_passkey("eve", b"eve") };
    assert!(reader.create_passkey(&elsewhere, Flags::VERIFIED, NOW).is_ok());
    for public in ["co.uk", "github.io", "GitHub.io", "com", ""] {
        let request = PasskeyRequest { relying_party: public.into(), ..new_passkey("eve", b"eve") };
        assert_eq!(
            code(reader.create_passkey(&request, Flags::VERIFIED, NOW)),
            ErrorCode::Invalid,
            "{public}"
        );
    }
    let rsa = PasskeyRequest { algorithms: vec![-257], ..new_passkey("eve", b"eve") };
    assert_eq!(code(reader.create_passkey(&rsa, Flags::VERIFIED, NOW)), ErrorCode::Unsupported);
}

/// Le même compte sur le même site : la nouvelle passkey remplace l'ancienne, gardée dans
/// l'historique.
#[test]
fn passkey_du_meme_compte_remplacee() {
    let mut phone = phone();
    for step in 0..2 {
        let created =
            phone.reader().create_passkey(&new_passkey("ada", b"42"), Flags::VERIFIED, NOW).unwrap();
        phone.deposits.push(created.deposit);
        assert_eq!(phone.reader().passkeys("banque.fr", &[]).len(), 1);
        if step == 0 {
            phone.sync(NOW);
        }
    }
    phone.sync(later(1));
    let items = phone.active();
    assert_eq!((items.len(), phone.app.session.revisions(items[0].id).unwrap().len()), (1, 1));
}

/// Une passkey répond à une vraie vérification : la clé publique est celle de l'entrée versée.
#[test]
fn la_passkey_versee_est_la_bonne() {
    let mut phone = phone();
    let created = phone.reader().create_passkey(&new_passkey("ada", b"42"), Flags::VERIFIED, NOW).unwrap();
    phone.deposits.push(created.deposit);
    phone.sync(NOW);
    let items = phone.active();
    let Payload::Passkey(stored) = &items[0].payload else { panic!() };
    let cose = passkey::public_key(stored).unwrap();
    assert!(created.value.authenticator_data.ends_with(&cose));
}

#[test]
fn depots_illisibles_gardes() {
    let mut phone = phone();
    phone.save("a.fr", "ada", "p", NOW);
    let good = phone.deposits[0].clone();
    let renamed = Deposit { id: Id::random(), ..good.clone() };
    let mut altered = good.clone();
    (altered.id, altered.data[40]) = (Id::random(), altered.data[40] ^ 1);
    let empty = Deposit { id: Id::random(), data: Vec::new() };
    let foreign = {
        let note = Note {
            version: VERSION,
            at: NOW,
            action: Action::Counter { item: Id::random(), otp: "x".into() },
        };
        Deposit::seal(&SymmetricKey::random(), &note).unwrap()
    };
    let key = &phone.app.keys.autofill;
    let newer = {
        let id = Id::random();
        Deposit { id, data: seal(key, &deposit_context(id), &serde_json::json!({ "version": 2 })).unwrap() }
    };
    // Authentique, mais refusé par les règles du coffre.
    let invalid = {
        let action = Action::Login {
            item: Id::random(),
            title: " ".into(),
            site: String::new(),
            username: String::new(),
            password: "p".into(),
        };
        Deposit::seal(key, &Note { version: VERSION, at: NOW, action }).unwrap()
    };
    let mut refused = Vec::new();
    for bad in [renamed, altered, empty, foreign, newer] {
        refused.push(bad.id);
        phone.deposits.push(bad);
    }
    let mut unreadable = phone.reader().unreadable().to_vec();
    unreadable.sort_unstable();
    refused.sort_unstable();
    assert_eq!(unreadable, refused);
    assert_eq!(phone.reader().list(Wanted::Password, &["a.fr".into()], "").suggested.len(), 1);

    refused.push(invalid.id);
    phone.deposits.push(invalid);
    let mut ingested = phone.sync(NOW);
    ingested.refused.sort_unstable();
    refused.sort_unstable();
    assert_eq!((ingested.done, ingested.refused), (vec![good.id], refused.clone()));
    assert_eq!((phone.active().len(), phone.deposits.len()), (1, 6));
    // Rien à verser : rien n'est écrit.
    let generation = phone.app.session.generation();
    phone.sync(NOW);
    assert_eq!(phone.app.session.generation(), generation);
}

#[test]
fn un_enregistrement_refuse_l_est_devant_l_utilisateur() {
    let phone = phone();
    let mut reader = phone.reader();
    let long = "x".repeat(2_000);
    assert_eq!(code(reader.save(&request("a.fr", &long, "p"), NOW)), ErrorCode::Invalid);
    assert_eq!(reader.list(Wanted::Password, &[], ""), AutofillList::default());
}

#[test]
fn suggestions_pour_ios() {
    let mut phone = phone();
    let home = phone.app.home();
    let mut item = with_otp(login(home, "Banque", "ada", "p", "https://www.banque.fr"), TOTP);
    if let Payload::Login(login) = &mut item.payload {
        login.urls.extend(["http://banque.fr/x".into(), "banque.example".into()]);
    }
    let bank = phone.add(item);
    phone.add(login(home, "Sans site", "x", "p", ""));
    phone.add(login(home, "Sans secret", "x", "", "a.fr"));
    let created = phone.reader().create_passkey(&new_passkey("ada", b"42"), Flags::VERIFIED, NOW).unwrap();
    phone.deposits.push(created.deposit);
    phone.sync(NOW);
    let found = phone.app.session.autofill_identities().unwrap();
    assert_eq!(found, phone.reader().identities());
    let of_bank: Vec<_> = found.iter().filter(|identity| identity.item == bank).collect();
    let services: Vec<_> =
        of_bank.iter().map(|identity| (identity.service.as_str(), &identity.kind)).collect();
    assert_eq!(
        services,
        [
            ("banque.example", &AutofillKind::Password),
            ("banque.example", &AutofillKind::Code),
            ("banque.fr", &AutofillKind::Password),
            ("banque.fr", &AutofillKind::Code),
        ]
    );
    let passkeys = found.iter().filter(|identity| matches!(identity.kind, AutofillKind::Passkey { .. }));
    assert_eq!((passkeys.count(), found.len()), (1, 5));
}

/// Les dépôts scellés par l'ancienne clé sont versés avant le renouvellement ; après, l'instantané
/// est refait.
#[test]
fn renouvellement_des_cles() {
    let mut phone = phone();
    phone.save("a.fr", "ada", "p", NOW);
    let new = SessionKeys::generate();
    phone.app.session.rotate_keys(&new, NOW).unwrap();
    assert_eq!(phone.app.session.ingest(&phone.deposits, None, NOW).unwrap().refused, [phone.deposits[0].id]);
    phone.refresh();
    assert_eq!(code(Autofill::open(&phone.app.keys.autofill, &phone.snapshot, &[])), ErrorCode::WrongKey);
    assert!(Autofill::open(&new.autofill, &phone.snapshot, &[]).is_ok());
}

/// Une panne du disque pendant l'ingestion : tout ou rien, et recommencer termine.
#[test]
fn coupure_pendant_l_ingestion() {
    use crate::session::Source;
    use crate::testing::disk::{Fault, FaultyDisk};
    use keyforge_storage::Store;
    use keyforge_vault::{MasterKeys, VaultEngine};

    let keys = SessionKeys::generate();
    let masters = MasterKeys { vault: keys.vault.clone(), identity: keys.identity.clone() };
    let disk = FaultyDisk::new(Vec::new());
    VaultEngine::create(Store::with_backend(disk.clone()).unwrap(), &masters, NOW).unwrap().close().unwrap();
    let bytes = disk.current();
    let mut deposits = Vec::new();
    {
        let dir = tempfile::tempdir().unwrap();
        let source = Source::Disk(FaultyDisk::new(bytes.clone()));
        let session = Session::open_source(dir.path(), source, &keys, None, NOW).unwrap();
        let mut reader = Autofill::open(&keys.autofill, &session.autofill_snapshot().unwrap(), &[]).unwrap();
        for password in ["un", "deux", "trois"] {
            deposits.extend(reader.save(&request("a.fr", "ada", password), NOW).unwrap());
        }
    }
    for step in 0.. {
        let dir = tempfile::tempdir().unwrap();
        let disk = FaultyDisk::new(bytes.clone());
        let source = Source::Disk(disk.clone());
        let mut session = Session::open_source(dir.path(), source, &keys, None, NOW).unwrap();
        disk.fail_after(step, Fault::Torn);
        disk.heal_on_failure();
        let done = session.ingest(&deposits, None, NOW);
        let faulty = disk.heal() > step;
        let count = session.items(&ItemQuery::default()).unwrap().len();
        assert_eq!(count, usize::from(done.is_ok()), "à l'étape {step}");
        assert_eq!(session.ingest(&deposits, None, NOW).unwrap().done.len(), 3);
        let items = session.items(&ItemQuery::default()).unwrap();
        assert_eq!((items.len(), session.revisions(items[0].id).unwrap().len()), (1, 2));
        assert_eq!(password(&session.item(items[0].id).unwrap()), "trois");
        if !faulty {
            assert!(step > 4);
            return;
        }
    }
}

/// L'adresse d'une app Android (export de Google) n'est pas un site : `com.banque.app` est aussi un
/// domaine, à qui veut. L'adresse d'une page qui en cite une autre reste celle de la page.
#[test]
fn une_adresse_ne_designe_que_son_site() {
    let mut phone = phone();
    let home = phone.app.home();
    for (own, asked, allowed) in [
        ("android://b64==@com.banque.app/", "https://com.banque.app/", false),
        ("androidapp://com.banque.app", "https://com.banque.app/", false),
        ("ssh://banque.fr", "https://banque.fr/", false),
        ("banque.fr/connexion?retour=https://mal.example/", "https://mal.example/", false),
        ("banque.fr/connexion?retour=https://mal.example/", "https://banque.fr/", true),
        ("banque.fr#https://mal.example/", "https://mal.example/", false),
        ("HTTPS://banque.fr", "banque.fr", true),
    ] {
        let id = phone.add(login(home, "Entrée", "ada", "p", own));
        let reader = phone.reader();
        assert_eq!(reader.credential(id, &site(asked)).is_ok(), allowed, "{own} pour {asked}");
        assert_eq!(reader.list(Wanted::Password, &[asked.into()], "").suggested.is_empty(), !allowed);
        phone.app.session.purge(&[id], NOW).unwrap();
    }
}

/// L'app a changé le mot de passe et refait l'instantané, un dépôt plus ancien encore en attente :
/// l'extension remplit celui que le coffre gardera.
#[test]
fn un_vieux_depot_ne_cache_pas_un_mot_de_passe_plus_recent() {
    let mut phone = phone();
    let id = phone.add(login(phone.app.home(), "Banque", "ada", "ancien", "banque.fr"));
    phone.save("banque.fr", "ada", "extension", later(1_000));
    let item = phone.app.session.item(id).unwrap();
    phone.app.save_at(with_password(item, "app"), later(2_000));
    phone.refresh();
    let filled = |phone: &Phone| phone.reader().credential(id, &site("banque.fr")).unwrap().password;
    assert_eq!(filled(&phone).expose(), "app");
    phone.sync(later(3_000));
    assert_eq!(filled(&phone).expose(), "app");
}

/// Mot de passe daté d'une horloge en avance, remise à l'heure depuis : le nouveau l'emporte quand
/// même.
#[test]
fn horloge_reculee_depuis_le_dernier_mot_de_passe() {
    let mut phone = phone();
    let id = phone.add(login(phone.app.home(), "Banque", "ada", "ancien", "banque.fr"));
    let item = phone.app.session.item(id).unwrap();
    phone.app.save_at(with_password(item, "app"), later(86_400_000));
    phone.refresh();
    phone.save("banque.fr", "ada", "neuf", later(1_000));
    phone.sync(later(2_000));
    assert_eq!(password(&phone.app.session.item(id).unwrap()), "neuf");
}

/// Enregistrée avant une sauvegarde, versée après : la sauvegarde ne l'a pas, et l'audit le dit.
#[test]
fn entree_versee_apres_une_sauvegarde() {
    let mut phone = phone();
    phone.save("a.fr", "ada", "p", later(1_000));
    let backup = keyforge_domain::BackupRecord {
        id: Id::random(),
        created_at: later(2_000),
        mode: keyforge_domain::BackupMode::Complete,
        items: 0,
        size: 1,
        sha256: "00".into(),
        verified_at: Some(later(2_000)),
    };
    phone
        .app
        .session
        .change(later(2_000), |c| Ok((c.tx.put(&backup)?, c.log(EventKind::BackupCreated, None, None)?)))
        .unwrap();
    phone.sync(later(3_000));
    let item = &phone.active()[0];
    assert_eq!((item.created_at, item.updated_at), (later(1_000), later(3_000)));
    let report = phone.app.session.security_report(later(3_000)).unwrap();
    assert_eq!(report.of_kind(crate::guard::FindingKind::BackupOutdated).count(), 1);
}

/// Un code à compteur en attente n'avance que son générateur : ni un autre, ni un code retiré.
#[test]
fn compteur_d_un_generateur_remplace() {
    let other = HOTP.replace("GEZDG", "MFRGG");
    for replacement in [Some(TOTP), Some(other.as_str()), None] {
        let mut phone = phone();
        let id = phone.add(with_otp(login(phone.app.home(), "Compteur", "ada", "p", "banque.fr"), HOTP));
        let next = phone.reader().next_code(id, &site("banque.fr"), NOW).unwrap();
        phone.deposits.push(next.deposit);
        let mut item = phone.app.session.item(id).unwrap();
        if let Payload::Login(login) = &mut item.payload {
            login.otp = replacement.map(Into::into);
        }
        phone.app.save_at(item, later(1));
        phone.refresh();
        let code_of = |reader: &mut Autofill| {
            let bank = site("banque.fr");
            let shown = reader.code(id, &bank, NOW).map_err(|error| error.code);
            (shown, reader.next_code(id, &bank, NOW).map(|next| next.value).map_err(|error| error.code))
        };
        // Sans le dépôt en attente, puis avec, puis versé.
        let key = &phone.app.keys.autofill;
        let expected = code_of(&mut Autofill::open(key, &phone.snapshot, &[]).unwrap());
        assert_eq!(code_of(&mut phone.reader()), expected, "{replacement:?}");
        phone.sync(later(2));
        assert_eq!(code_of(&mut phone.reader()), expected, "{replacement:?}");
    }
}

/// Le registre des dépôts versés reste borné et garde les derniers.
#[test]
fn registre_borne() {
    let mut phone = phone();
    let known: Vec<Id> = (0..INGESTED_MAX).map(|_| Id::random()).collect();
    let mut values = serde_json::Map::new();
    values.insert("autre".into(), 1.into());
    values.insert(INGESTED.into(), serde_json::to_value(&known).unwrap());
    phone
        .app
        .session
        .change(NOW, |c| {
            c.put_settings(values)?;
            c.log(EventKind::SettingsChanged, None, None)
        })
        .unwrap();
    phone.refresh();
    phone.save("a.fr", "ada", "p", NOW);
    let id = phone.deposits[0].id;
    phone.sync(NOW);
    let settings = phone.app.session.settings().unwrap();
    let kept = ingested(&settings);
    assert_eq!((kept.len(), kept[0], *kept.last().unwrap()), (INGESTED_MAX, known[1], id));
    assert_eq!(settings["autre"], 1);
}

#[derive(Clone, Debug)]
enum Step {
    Extension { service: usize, user: usize, password: u8 },
    App { password: u8, ingest: bool },
    Sync { delete: bool },
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0..3usize, 0..3usize, any::<u8>())
            .prop_map(|(service, user, password)| Step::Extension { service, user, password }),
        2 => any::<(u8, bool)>().prop_map(|(password, ingest)| Step::App { password, ingest }),
        2 => any::<bool>().prop_map(|delete| Step::Sync { delete }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Quel que soit l'ordre des enregistrements, des ouvertures de l'app et des dépôts non effacés,
    /// aucun mot de passe confirmé ne se perd : il est dans une entrée ou dans son historique.
    #[test]
    fn aucun_mot_de_passe_perdu(steps in proptest::collection::vec(step(), 1..14)) {
        let mut phone = phone();
        let mut given = std::collections::HashSet::new();
        for (index, step) in steps.into_iter().enumerate() {
            let now = later(1_000 * index as u64);
            match step {
                Step::Extension { service, user, password } => {
                    let service = ["a.fr", "b.fr", "login.a.fr"][service];
                    let password = format!("p{password}");
                    phone.save(service, ["ada", "bob", ""][user], &password, now);
                    given.insert(password);
                }
                Step::App { password, ingest } => {
                    if ingest {
                        phone.sync(now);
                    }
                    if let Some(item) = phone.active().into_iter().next() {
                        let password = format!("q{password}");
                        let saved = phone.app.session.save_item(with_password(item, &password), now).unwrap();
                        prop_assert_ne!(saved, Saved::Created);
                        given.insert(password);
                        phone.refresh();
                    }
                }
                Step::Sync { delete } => {
                    let kept = phone.deposits.clone();
                    phone.sync(now);
                    if !delete {
                        phone.deposits = kept;
                    }
                }
            }
        }
        // L'extension montre avant l'ingestion ce que l'app montrera après.
        let shown = |reader: Autofill| -> Vec<_> {
            let entries = reader.list(Wanted::Password, &[], "").others.into_iter();
            entries.map(|e| (reader.credential(e.id, &Destination::ChosenByUser).unwrap(), e)).collect()
        };
        let seen = shown(phone.reader());
        phone.sync(later(1_000_000));
        phone.deposits.clear();
        prop_assert_eq!(seen, shown(phone.reader()));

        let mut kept = std::collections::HashSet::new();
        for item in phone.active() {
            kept.insert(password(&item).to_owned());
            for revision in phone.app.session.revisions(item.id).unwrap() {
                kept.insert(password(&phone.app.session.revision(revision.id).unwrap()).to_owned());
            }
        }
        prop_assert!(given.is_subset(&kept), "{:?} sans {:?}", kept, given.difference(&kept));
    }
}
