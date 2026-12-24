use crate::testing::*;
use crate::{ErrorCode, ValidationCode};
use keyforge_domain::*;
use keyforge_testkit::{NOW, note};

const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

fn otp(vault: Id, uri: &str) -> Item {
    Item::new(vault, "Code", Payload::Otp(Otp { uri: uri.into() }), NOW)
}

fn recovery(vault: Id, codes: &[&str]) -> Item {
    let codes = codes.iter().map(|code| RecoveryCode { code: (*code).into(), used_at: None }).collect();
    Item::new(vault, "Secours", Payload::Recovery(RecoveryCodes { service: "GitHub".into(), codes }), NOW)
}

#[test]
fn code_fonde_sur_l_heure() {
    let mut test = session();
    let home = test.home();
    // Vecteur de la RFC 6238 (SHA-1, 59 s), et un secret nu, complété en lien.
    let id = test.save(otp(home, SECRET));
    let generation = test.session.generation();
    let code_at = test.session.code(id, Millis(59_000)).unwrap();
    let expected = ValidationCode::Timed { code: "287082".into(), seconds_remaining: 1, period: 30 };
    assert_eq!(code_at, expected);
    assert!(!format!("{code_at:?}").contains("287082"));
    assert_eq!(test.session.generation(), generation, "lire un code n'écrit rien");
    match test.session.item(id).unwrap().payload {
        Payload::Otp(otp) => assert!(otp.uri.expose().starts_with("otpauth://totp/")),
        _ => panic!("type changé"),
    }
    assert_eq!(code(test.session.next_code(id, NOW)), ErrorCode::Refused);
    let id = test.save(note(home, "Note", ""));
    assert_eq!(code(test.session.code(id, NOW)), ErrorCode::Refused);
}

#[test]
fn code_a_compteur_enregistre_avant_d_etre_rendu() {
    let mut test = session();
    let home = test.home();
    let id = test.save(otp(home, &format!("otpauth://hotp/GitHub:ada?secret={SECRET}&counter=0")));
    assert_eq!(test.session.code(id, NOW).unwrap(), ValidationCode::OnDemand);
    // Vecteurs de la RFC 4226.
    assert_eq!(test.session.next_code(id, NOW).unwrap().expose(), "755224");
    let mut test = test.reopen(NOW);
    assert_eq!(test.session.next_code(id, NOW).unwrap().expose(), "287082");
    assert_eq!(test.session.next_code(id, NOW).unwrap().expose(), "359152");
    assert!(test.session.revisions(id).unwrap().is_empty(), "un usage n'est pas une version");
    let used = test.session.journal().iter().find(|event| event.kind == EventKind::SecretAccessed);
    let used = used.unwrap();
    assert_eq!((used.subject, used.count), (Some(id), Some(3)), "regroupés, réouverture comprise");

    // Revenir à une version passée ne remet pas le compteur en arrière.
    let mut item = test.session.item(id).unwrap();
    item.title = "Autre titre".into();
    test.session.save_item(item, NOW).unwrap();
    assert_eq!(test.session.next_code(id, NOW).unwrap().expose(), "969429");
    let revision = test.session.revisions(id).unwrap()[0].id;
    test.session.restore_revision(revision, NOW).unwrap();
    assert_eq!(test.session.item(id).unwrap().title, "Code");
    assert_eq!(test.session.next_code(id, NOW).unwrap().expose(), "338314");
}

#[test]
fn code_illisible_refuse_a_la_saisie_mais_garde_s_il_etait_la() {
    let mut test = session();
    let home = test.home();
    assert_eq!(code(test.session.save_item(otp(home, "pas un code"), NOW)), ErrorCode::Invalid);
    // Venu d'un import, il reste, et le dit quand on s'en sert.
    let imported = otp(home, "pas un code");
    let id = imported.id;
    test.session
        .change(NOW, |change| {
            change.tx.put(&imported)?;
            change.log(EventKind::Imported, None, Some(1))
        })
        .unwrap();
    assert_eq!(code(test.session.code(id, NOW)), ErrorCode::Invalid);
    test.session.save_item(Item { title: "Renommé".into(), ..imported }, NOW).unwrap();
}

#[test]
fn codes_de_secours() {
    let mut test = session();
    let home = test.home();
    let id = test.save(recovery(home, &["aaaa", "bbbb", "cccc"]));
    assert_eq!(test.session.use_recovery_code(id, Some(1), NOW).unwrap().expose(), "bbbb");
    assert_eq!(code(test.session.use_recovery_code(id, Some(1), NOW)), ErrorCode::NotUsable);
    assert_eq!(code(test.session.use_recovery_code(id, Some(9), NOW)), ErrorCode::NotFound);
    let mut test = test.reopen(NOW);
    assert_eq!(test.session.use_recovery_code(id, None, later(1)).unwrap().expose(), "aaaa");

    // Une version d'avant l'usage ne ressuscite pas les codes utilisés.
    let mut item = test.session.item(id).unwrap();
    if let Payload::Recovery(codes) = &mut item.payload {
        codes.codes.iter_mut().for_each(|code| code.used_at = None);
    }
    item.title = "Remis à neuf".into();
    test.session.save_item(item, NOW).unwrap();
    let old = test.session.revisions(id).unwrap()[0].id;
    test.session.use_recovery_code(id, Some(2), NOW).unwrap();
    test.session.restore_revision(old, NOW).unwrap();
    assert_eq!(code(test.session.use_recovery_code(id, None, NOW)), ErrorCode::NotUsable);
    let note = test.save(note(home, "Note", ""));
    assert_eq!(code(test.session.use_recovery_code(note, None, NOW)), ErrorCode::Refused);
}

/// Un code coché par erreur se décoche sans user une place de l'historique.
#[test]
fn rendre_un_code_de_secours() {
    let mut test = session();
    let home = test.home();
    let id = test.save(recovery(home, &["aaaa", "bbbb"]));
    test.session.use_recovery_code(id, Some(1), NOW).unwrap();
    let generation = test.session.generation();
    test.session.release_recovery_code(id, 1, later(5)).unwrap();
    assert_eq!(test.session.generation(), generation + 1);
    let last = test.session.journal().last().unwrap();
    assert_eq!((last.kind, last.subject), (EventKind::ItemUpdated, Some(id)));
    assert_eq!(test.session.item(id).unwrap().updated_at, later(5), "un autre appareil doit l'apprendre");
    // Déjà valable : rien n'est écrit.
    test.session.release_recovery_code(id, 0, later(6)).unwrap();
    assert_eq!(test.session.generation(), generation + 1);
    assert!(test.session.revisions(id).unwrap().is_empty());
    assert_eq!(test.session.use_recovery_code(id, Some(1), later(7)).unwrap().expose(), "bbbb");

    assert_eq!(code(test.session.release_recovery_code(id, 9, NOW)), ErrorCode::NotFound);
    assert_eq!(code(test.session.release_recovery_code(Id::random(), 0, NOW)), ErrorCode::NotFound);
    let note = test.save(note(home, "Note", ""));
    assert_eq!(code(test.session.release_recovery_code(note, 0, NOW)), ErrorCode::Refused);
}
