//! Les imports d'autres apps et les exports en clair.

// clippy.toml n'autorise ces raccourcis que dans les fonctions `#[test]`, pas dans leurs aides.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use keyforge_domain::{
    ApiSecret, CustomField, DomainError, Id, Item, Limits, Login, Millis, Passkey, Payload, SecretBytes,
    Vault,
};
use keyforge_formats::{
    ColumnMap, FormatError, IgnoreReason, Import, ImportLimits, NoticeKind, Source, Target, csv_headers,
    detect, export_plaintext_csv, export_plaintext_json, import, import_csv_with,
};
use keyforge_testkit::{NOW, login, note};
use proptest::prelude::*;

const OTP: &str =
    "otpauth://totp/Banque:moi?secret=JBSWY3DPEHPK3PXP&issuer=Banque&algorithm=SHA1&digits=6&period=30";

fn target() -> Target {
    Target { vault: Id::from_bytes([7; 16]), now: NOW }
}

fn read(text: &str, source: Source) -> Import {
    assert_eq!(detect(text.as_bytes()), Ok(source));
    let import = import(text.as_bytes(), &target()).unwrap();
    assert_eq!(import.report.source, source);
    assert_eq!(import.items.len() + import.report.ignored.len(), import.report.read);
    for item in &import.items {
        assert!(item.validate().is_ok());
        assert_eq!(item.vault, target().vault);
    }
    import
}

fn as_login(item: &Item) -> &Login {
    match &item.payload {
        Payload::Login(login) => login,
        other => panic!("{:?}", other.kind()),
    }
}

fn field<'a>(item: &'a Item, label: &str) -> Option<&'a CustomField> {
    item.fields.iter().find(|field| field.label == label)
}

fn value<'a>(item: &'a Item, label: &str) -> &'a str {
    field(item, label).unwrap_or_else(|| panic!("{label}")).value.expose()
}

fn has(import: &Import, item: usize, kind: NoticeKind) -> bool {
    import.report.notices.iter().any(|n| n.item == import.items[item].id && n.kind == kind)
}

#[test]
fn mots_de_passe_d_apple() {
    let csv = format!(
        "\u{FEFF}Title,URL,Username,Password,Notes,OTPAuth\r\n\
         Banque,https://banque.example/,moi,\"p,\"\"1\"\"\n\",\"Une note\nsur deux lignes\",{OTP}\r\n\
         ,https://www.forum.example/,,p2,,\r\n\
         Wi-Fi,,,,Clé du voisin,\r\n\
         ,,,,,\r\n\
         Cassé,x.example,,p,,otpauth://totp/x?secret=1\r\n"
    );
    let import = read(&csv, Source::ApplePasswords);
    assert_eq!(import.items.len(), 4);
    assert_eq!(import.report.ignored[0].position, 4);
    assert_eq!(import.report.ignored[0].reason, IgnoreReason::Empty);

    let bank = as_login(&import.items[0]);
    assert_eq!((bank.username.as_str(), bank.password.expose()), ("moi", "p,\"1\"\n"));
    assert_eq!(bank.urls, ["https://banque.example/"]);
    assert_eq!(bank.otp.as_ref().unwrap().expose(), OTP);
    assert_eq!(import.items[0].notes.expose(), "Une note\nsur deux lignes");
    assert_eq!((import.items[0].created_at, import.items[0].updated_at), (NOW, NOW));

    assert_eq!(import.items[1].title, "forum.example");
    assert!(has(&import, 1, NoticeKind::TitleDeduced));
    // Rien pour se connecter : c'est une note.
    let Payload::SecureNote(wifi) = &import.items[2].payload else { panic!() };
    assert_eq!(wifi.content.expose(), "Clé du voisin");
    assert!(as_login(&import.items[3]).otp.is_none());
    assert!(has(&import, 3, NoticeKind::UnreadableOtp));
    assert_eq!(value(&import.items[3], "Code de validation"), "otpauth://totp/x?secret=1");
}

#[test]
fn chrome_et_edge() {
    let import = read(
        "name,url,username,password,note\nexemple.fr,https://exemple.fr/,moi,secret,à garder\nexemple.fr,https://exemple.fr/,moi,secret,à garder\n",
        Source::Chrome,
    );
    assert_eq!(import.items[0].title, "exemple.fr");
    assert_eq!(import.items[0].notes.expose(), "à garder");
    // Le doublon exact est signalé, pas retiré d'office.
    assert_eq!(import.items.len(), 2);
    assert_eq!(import.report.duplicates.len(), 1);
    assert_eq!(import.report.duplicates[0].of, import.items[0].id);
    let mut import = import;
    import.drop_duplicates();
    assert_eq!(import.items.len(), 1);
}

#[test]
fn firefox() {
    let import = read(
        "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\
         \"https://a.example\",\"moi\",\"p\",,\"https://a.example\",\"{dbd4b1cc-7a5f-4a1f-9e1c-6b2f7f6c1a11}\",\"1600000000000\",\"1700000000000\",\"1650000000000\"\n\
         \"https://b.example\",\"moi\",\"p\",\"Zone privée\",\"https://login.b.example\",\"\",\"x\",\"\",\"\"\n",
        Source::Firefox,
    );
    let first = &import.items[0];
    assert_eq!(first.title, "a.example");
    assert_eq!((first.created_at, first.updated_at), (Millis(1_600_000_000_000), Millis(1_650_000_000_000)));
    assert_eq!(as_login(first).password_changed_at, Some(Millis(1_650_000_000_000)));
    assert!(first.fields.is_empty());
    let second = &import.items[1];
    assert_eq!(value(second, "httpRealm"), "Zone privée");
    assert_eq!(value(second, "formActionOrigin"), "https://login.b.example");
    assert_eq!(value(second, "timeCreated"), "x");
    assert_eq!(second.created_at, NOW);
}

#[test]
fn bitwarden_csv() {
    let import = read(
        "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
         Travail,1,login,Serveur,note,\"PIN: 1234\nCommentaire: a\nb: c: d\",1,\"https://a.example/x,y,https://b.example\",moi,p,JBSWY3DPEHPK3PXP\n\
         ,,note,Journal,Cher journal,,0,,,,\n\
         ,,login,Vide,seulement une note,,0,,,,\n",
        Source::BitwardenCsv,
    );
    let server = &import.items[0];
    assert!(server.favorite);
    assert_eq!(server.folder, "Travail");
    assert_eq!(as_login(server).urls, ["https://a.example/x,y", "https://b.example"]);
    assert_eq!(value(server, "PIN"), "1234");
    assert_eq!(value(server, "Commentaire"), "a");
    assert_eq!(value(server, "b"), "c: d");
    assert!(as_login(server).otp.as_ref().unwrap().expose().starts_with("otpauth://totp/Serveur:moi?"));
    assert!(has(&import, 0, NoticeKind::ReauthenticationNotImported));
    assert!(
        matches!(&import.items[1].payload, Payload::SecureNote(n) if n.content.expose() == "Cher journal")
    );
    assert_eq!(as_login(&import.items[2]), &Login::default());
    assert_eq!(import.items[2].notes.expose(), "seulement une note");
}

#[test]
fn onepassword() {
    let import = read(
        "Title,Website,Username,Password,One-time password,Favorite status,Archived status,Tags,Notes,Section 1\n\
         Banque,https://banque.example,moi,p,,true,TRUE,perso;argent,note,valeur\n",
        Source::OnePassword,
    );
    let item = &import.items[0];
    assert!(item.favorite && item.archived);
    assert_eq!(item.tags, ["perso", "argent"]);
    assert_eq!(value(item, "Section 1"), "valeur");
    assert!(has(&import, 0, NoticeKind::ExtraKeptInField));
}

#[test]
fn dashlane() {
    let import = read(
        "username,username2,username3,title,password,note,url,category,otpSecret\n\
         moi,moi@exemple.fr,,Boutique,p,n,https://boutique.example,Achats,\n",
        Source::Dashlane,
    );
    let item = &import.items[0];
    assert_eq!((item.title.as_str(), item.folder.as_str()), ("Boutique", "Achats"));
    assert_eq!(value(item, "username2"), "moi@exemple.fr");
    let import = read("title,note\nCode de la porte,1234\n", Source::Dashlane);
    assert!(matches!(&import.items[0].payload, Payload::SecureNote(n) if n.content.expose() == "1234"));
}

#[test]
fn csv_quelconque() {
    let csv = "Compte;Adresse web;Clé secrète;Remarque libre\nBanque;banque.example;=p1;rien\nBanque 2;;p2;;en trop\n";
    assert_eq!(detect(csv.as_bytes()), Err(FormatError::Unrecognized));
    assert_eq!(import(csv.as_bytes(), &target()), Err(FormatError::Unrecognized));
    let headers = csv_headers(csv.as_bytes()).unwrap();
    assert_eq!(headers, ["Compte", "Adresse web", "Clé secrète", "Remarque libre"]);
    let mut map = ColumnMap::guess(&headers);
    assert_eq!((map.title, map.password), (Some(0), None));
    (map.url, map.password) = (Some(1), Some(2));
    let import = import_csv_with(csv.as_bytes(), &map, &target()).unwrap();
    assert_eq!(import.report.source, Source::GenericCsv);
    // Une valeur qui ressemble à une formule est un mot de passe comme un autre.
    assert_eq!(as_login(&import.items[0]).password.expose(), "=p1");
    assert_eq!(value(&import.items[0], "Remarque libre"), "rien");
    assert_eq!(value(&import.items[1], "Colonne 5"), "en trop");

    let bare = ColumnMap { username: Some(0), password: Some(1), ..ColumnMap::default() };
    let import = import_csv_with(b"moi,p,x\ntoi,q,y\n", &bare, &target()).unwrap();
    assert_eq!(import.items.len(), 2);
    assert_eq!(value(&import.items[0], "Colonne 3"), "x");
}

const BITWARDEN: &str = r#"{
  "encrypted": false,
  "folders": [{"id": "f1", "name": "Travail/Clients"}],
  "items": [
    {"passwordHistory": [{"lastUsedDate": "2020-01-02T03:04:05.678Z", "password": "ancien"}],
     "revisionDate": "2024-01-02T00:00:00.000Z", "creationDate": "2023-01-02T00:00:00.000Z", "deletedDate": null,
     "id": "i1", "organizationId": null, "folderId": "f1", "type": 1, "reprompt": 1, "name": "Serveur",
     "notes": "note\nlongue", "favorite": true, "collectionIds": null,
     "fields": [{"name": "Texte", "value": "visible", "type": 0, "linkedId": null},
                {"name": "Masqué", "value": "caché", "type": 1, "linkedId": null},
                {"name": "Case", "value": "true", "type": 2, "linkedId": null},
                {"name": "Lié", "value": null, "type": 3, "linkedId": 100}],
     "login": {"fido2Credentials": [{"credentialId": "abc", "keyValue": "MIG"}],
               "uris": [{"match": null, "uri": "https://a.example"}, {"match": 1, "uri": "https://b.example"}],
               "username": "moi", "password": "p", "totp": "JBSWY3DPEHPK3PXP", "nouveau": 1}},
    {"id": "i2", "type": 2, "name": "Note", "notes": "contenu", "favorite": false, "secureNote": {"type": 0}},
    {"id": "i3", "type": 3, "name": "Carte", "notes": null,
     "card": {"cardholderName": "Mme X", "brand": "Visa", "number": "4242424242424242", "expMonth": "3",
              "expYear": "2030", "code": "123"}},
    {"id": "i4", "type": 4, "name": "Moi", "notes": "n",
     "identity": {"title": "Mme", "firstName": "Élodie", "lastName": "X", "ssn": "2 99", "email": null}},
    {"id": "i5", "type": 5, "name": "Clé", "notes": null,
     "sshKey": {"privateKey": "-----BEGIN", "publicKey": "ssh-ed25519 AAAA moi", "keyFingerprint": "SHA256:x"}},
    {"id": "i6", "type": 9, "name": "Futur", "futur": {"a": "b"}},
    "pas une entrée"
  ]
}"#;

#[test]
fn bitwarden_json() {
    let import = read(BITWARDEN, Source::BitwardenJson);
    assert_eq!(import.report.ignored[0].reason, IgnoreReason::Unreadable);
    let server = &import.items[0];
    let account = as_login(server);
    assert_eq!(server.folder, "Travail/Clients");
    assert!(server.favorite);
    assert_eq!(
        (server.created_at, server.updated_at),
        (Millis(1_672_617_600_000), Millis(1_704_153_600_000))
    );
    assert_eq!((account.username.as_str(), account.password.expose()), ("moi", "p"));
    assert_eq!(account.urls, ["https://a.example", "https://b.example"]);
    assert!(account.otp.is_some());
    assert!(!field(server, "Texte").unwrap().hidden && field(server, "Masqué").unwrap().hidden);
    assert_eq!(value(server, "Case"), "true");
    assert_eq!(value(server, "Lié"), "[lié au champ 100 de Bitwarden]");
    assert_eq!(value(server, "Ancien mot de passe (2020-01-02T03:04:05Z)"), "ancien");
    assert!(value(server, "Passkey de Bitwarden (JSON)").contains("MIG"));
    assert_eq!(value(server, "Données supplémentaires du contenu (JSON)"), r#"{"nouveau":1}"#);
    assert!(has(&import, 0, NoticeKind::PasskeyKeptInField));
    assert!(has(&import, 0, NoticeKind::ReauthenticationNotImported));

    assert!(matches!(&import.items[1].payload, Payload::SecureNote(n) if n.content.expose() == "contenu"));
    assert!(import.items[1].fields.is_empty());
    let Payload::Payment(card) = &import.items[2].payload else { panic!() };
    assert_eq!((card.holder.as_str(), card.number.expose()), ("Mme X", "4242424242424242"));
    assert_eq!((card.expiry_month, card.expiry_year, card.security_code.expose()), (3, 2030, "123"));
    assert_eq!(value(&import.items[2], "Réseau"), "Visa");
    assert!(matches!(import.items[3].payload, Payload::SecureNote(_)));
    assert_eq!(value(&import.items[3], "Prénom"), "Élodie");
    assert!(field(&import.items[3], "Numéro de sécurité sociale").unwrap().hidden);
    let Payload::SshKey(key) = &import.items[4].payload else { panic!() };
    assert_eq!((key.algorithm.as_str(), key.private_key.expose()), ("ssh-ed25519", "-----BEGIN"));
    assert_eq!(value(&import.items[5], "Type d'origine"), "9");
    assert_eq!(value(&import.items[5], "Données supplémentaires (JSON)"), r#"{"futur":{"a": "b"}}"#);
}

/// Des exports faits par d'autres outils ne respectent pas tous les types : rien ne se perd.
#[test]
fn bitwarden_aux_types_inattendus() {
    let json = r#"{"encrypted": false, "items": [{"type": 1, "name": "n",
        "fields": [{"name": "PIN", "value": 1234, "type": 0}, {"name": "Actif", "value": true, "type": 2},
                   {"name": 7, "value": "v7", "note": "en plus"}],
        "passwordHistory": ["ancien1", {"password": 12, "lastUsedDate": "hier"}],
        "login": {"password": "p", "uris": ["https://a.example", {"uri": 5, "match": 1}, {"uri": null}, 3]}}]}"#;
    let import = read(json, Source::BitwardenJson);
    let item = &import.items[0];
    assert_eq!(as_login(item).urls, ["https://a.example"]);
    assert_eq!((value(item, "PIN"), value(item, "Actif"), value(item, "7")), ("1234", "true", "v7"));
    let extra: Vec<_> = item
        .fields
        .iter()
        .filter(|f| f.label.ends_with("(JSON)"))
        .map(|f| (f.label.as_str(), f.value.expose()))
        .collect();
    assert_eq!(
        extra,
        [
            ("Site (JSON)", r#"{"uri":5}"#),
            ("Site (JSON)", "3"),
            ("Données supplémentaires du champ (JSON)", r#"{"note":"en plus"}"#),
            ("Ancien mot de passe (JSON)", "\"ancien1\""),
            ("Ancien mot de passe (JSON)", r#"{"lastUsedDate":"hier"}"#),
        ]
    );
    assert_eq!(value(item, "Ancien mot de passe"), "12");
    // Une liste trop longue fait refuser le fichier, elle n'est pas coupée en silence.
    let sites = "0,".repeat(ImportLimits::RECORDS);
    let json = format!(r#"{{"encrypted":false,"items":[{{"type":1,"login":{{"uris":[{sites}0]}}}}]}}"#);
    assert_eq!(import_error(json.as_bytes()), FormatError::TooManyRecords);
}

fn import_error(data: &[u8]) -> FormatError {
    import(data, &target()).unwrap_err()
}

/// Une collection citée plusieurs fois par une entrée n'y est recopiée qu'une fois : sinon,
/// un petit fichier remplirait la mémoire. (Pour tout l'import : `taille_totale_bornee`.)
#[test]
fn collection_citee_mille_fois() {
    let long = "h".repeat(100_000);
    let json = format!(
        r#"{{"encrypted":false,"folders":[{{"id":"f","name":"{long}"}}],"collections":[{{"id":"c","name":"{long}"}}],"items":[{{"type":2,"folderId":"f","collectionIds":[{}"c"]}}]}}"#,
        "\"c\",".repeat(500)
    );
    let import = read(&json, Source::BitwardenJson);
    let size: usize = import.items[0].fields.iter().map(|f| f.value.len()).sum();
    assert_eq!(size, 2 * long.len());
}

/// La même entrée dans deux coffres n'est pas un doublon : la retirer viderait l'un des deux.
#[test]
fn pas_de_doublon_entre_deux_coffres() {
    let vaults = [Vault::new("Famille", NOW), Vault::new("Travail", NOW)];
    let items = [0, 1, 1].map(|v| login(vaults[v].id, "Wi-Fi", "", "p", "box.example"));
    let json = export_plaintext_json(&vaults, &items, NOW).unwrap();
    let mut import = import(json.expose().as_bytes(), &target()).unwrap();
    assert_eq!(import.report.duplicates.len(), 1);
    import.drop_duplicates();
    assert_eq!(import.items.iter().map(|i| i.vault).collect::<Vec<_>>(), [vaults[0].id, vaults[1].id]);
}

#[test]
fn bitwarden_chiffre_refuse() {
    for json in [
        r#"{"encrypted": true, "encKeyValidation_DO_NOT_EDIT": "2.x", "items": []}"#,
        r#"{"encrypted": true, "passwordProtected": true, "salt": "x", "kdfType": 0, "data": "2.x"}"#,
    ] {
        assert_eq!(import(json.as_bytes(), &target()), Err(FormatError::Encrypted));
    }
}

#[test]
fn fichiers_refuses() {
    let error = |data: &[u8]| import(data, &target()).unwrap_err();
    assert_eq!(error(b""), FormatError::Unrecognized);
    assert_eq!(error(b"%PDF-1.7"), FormatError::Unrecognized);
    assert_eq!(error(b"{}"), FormatError::Unrecognized);
    assert!(matches!(error(b"{\"items\":"), FormatError::Malformed(_)));
    assert_eq!(error(b"name,url,username,password\nx,y,\xe9,z"), FormatError::Encoding);
    assert_eq!(error(&vec![b'a'; ImportLimits::FILE + 1]), FormatError::TooLarge);
    let mut rows = String::from("name,url,username,password\n");
    rows.push_str(&"a,b,c,d\n".repeat(ImportLimits::RECORDS + 1));
    assert_eq!(error(rows.as_bytes()), FormatError::TooManyRecords);
    let wide = format!("name,url,username,password\n{}\n", ",".repeat(ImportLimits::COLUMNS));
    assert_eq!(error(wide.as_bytes()), FormatError::TooManyColumns);
    let sealed = "[[BROCOLIS:v4:AAAA]]";
    assert_eq!(error(sealed.as_bytes()), FormatError::KeyRequired);
}

#[test]
fn entree_trop_grande_ignoree_sans_perdre_les_autres() {
    // Des champs au-delà de ce que les notes peuvent recevoir : la ligne est refusée, pas le fichier.
    let mut fields = String::new();
    for n in 0..300 {
        fields.push_str(&format!("c{n}: {}\n", "v".repeat(Limits::SECRET / 2)));
    }
    let csv = format!(
        "type,name,fields,login_uri,login_username,login_password\nlogin,Trop,\"{fields}\",,,p\nlogin,Bien,,,,p\n"
    );
    let import = read(&csv, Source::BitwardenCsv);
    assert_eq!(import.items.len(), 1);
    assert_eq!(import.report.ignored[0].position, 1);
    assert_eq!(import.report.ignored[0].reason, IgnoreReason::Invalid(DomainError::TooLong("notes")));
}

#[test]
fn export_json_complet() {
    let vault = Vault::new("Personnel", NOW);
    let mut full = login(vault.id, "Banque", "moi", "p", "https://a.example");
    full.fields = vec![CustomField { label: "PIN".into(), value: "1".into(), hidden: true }];
    full.tags = vec!["x".into()];
    full.trashed_at = Some(Millis(5));
    full.expires_at = Some(Millis(6));
    let passkey = Passkey {
        relying_party: "a.example".into(),
        credential_id: vec![1, 2],
        private_key: SecretBytes::new(vec![9; 32]),
        ..Passkey::default()
    };
    let api = ApiSecret {
        name: "K".into(),
        value: "v".into(),
        project: Some(Id::random()),
        ..ApiSecret::default()
    };
    let items = vec![
        full,
        note(vault.id, "Note", "🥦"),
        Item::new(vault.id, "Passkey", Payload::Passkey(passkey), NOW),
        Item::new(vault.id, "API", Payload::ApiSecret(api), NOW),
    ];
    let json = export_plaintext_json(std::slice::from_ref(&vault), &items, NOW).unwrap();
    assert_eq!(detect(json.expose().as_bytes()), Ok(Source::KeyForgeJson));
    let back = import(json.expose().as_bytes(), &target()).unwrap();
    assert_eq!(back.vaults, std::slice::from_ref(&vault));
    assert_eq!(back.items, items);
    assert!(back.report.notices.is_empty());

    // Sans son coffre, une entrée va dans le coffre choisi ; une entrée abîmée est signalée.
    let orphan = export_plaintext_json(&[], &items[..1], NOW).unwrap();
    let back = import(orphan.expose().as_bytes(), &target()).unwrap();
    assert_eq!(back.items[0].vault, target().vault);
    assert_eq!(back.report.notices[0].kind, NoticeKind::VaultReplaced);
    let broken = json.expose().replacen("\"title\":\"Note\"", "\"title\":3", 1);
    let back = import(broken.as_bytes(), &target()).unwrap();
    assert_eq!((back.items.len(), back.report.ignored.len()), (3, 1));
    let newer = json.expose().replacen("\"version\":1", "\"version\":2", 1);
    assert_eq!(import(newer.as_bytes(), &target()), Err(FormatError::UnsupportedVersion));
}

#[test]
fn le_rapport_ne_contient_pas_de_secret() {
    let csv = "name,url,username,password,autre\nx,y,z,hunter2,hunter3\n";
    let import = read(csv, Source::Chrome);
    assert!(!format!("{import:?}").contains("hunter"));
}

proptest! {
    #[test]
    fn aller_retour_csv(
        rows in proptest::collection::vec(
            ("[a-zé=@]\\PC{0,20}", "\\PC{0,20}", any::<String>(), any::<String>(), any::<bool>()), 0..8),
    ) {
        let mut items = Vec::new();
        for (title, username, password, notes, otp) in rows {
            let mut item = login(target().vault, &title, &username, &password, "https://a.example");
            item.notes = notes.into();
            if let Payload::Login(login) = &mut item.payload {
                login.otp = otp.then(|| OTP.into());
            }
            items.push(item);
        }
        let export = export_plaintext_csv(&items);
        prop_assert!(export.flattened.is_empty());
        let back = import(export.text.expose().as_bytes(), &target()).unwrap();
        prop_assert_eq!(back.items.len(), items.len());
        for (back, item) in back.items.iter().zip(&items) {
            prop_assert_eq!((&back.title, &back.payload, &back.notes), (&item.title, &item.payload, &item.notes));
        }
    }

    #[test]
    fn octets_quelconques(data in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = import(&data, &target());
        let _ = csv_headers(&data);
        let map = ColumnMap { password: Some(0), ..ColumnMap::default() };
        let _ = import_csv_with(&data, &map, &target());
    }

    /// Des fichiers presque valides : un en-tête connu, ou un JSON, puis n'importe quoi.
    #[test]
    fn presque_valides(
        start in proptest::sample::select(vec![
            "Title,URL,Username,Password,Notes,OTPAuth\n",
            "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n",
            "url,username,password,httpRealm,formActionOrigin,guid,timeCreated,timeLastUsed,timePasswordChanged\n",
        ]),
        body in "([a-z0-9é:=,\"\n;/ ]|https://|otpauth://totp/|secret=){0,120}",
    ) {
        let import = import(format!("{start}{body}").as_bytes(), &target()).unwrap();
        prop_assert_eq!(import.items.len() + import.report.ignored.len(), import.report.read);
        for item in &import.items {
            prop_assert!(item.validate().is_ok());
        }
    }

    /// Un JSON de Bitwarden dont on altère un octet.
    #[test]
    fn bitwarden_altere(at in 0..BITWARDEN.len(), byte in any::<u8>(), cut in any::<bool>()) {
        let mut data = BITWARDEN.as_bytes().to_vec();
        if cut { data.truncate(at) } else { data[at] = byte }
        if let Ok(import) = import(&data, &target()) {
            for item in &import.items {
                prop_assert!(item.validate().is_ok());
            }
        }
    }
}
