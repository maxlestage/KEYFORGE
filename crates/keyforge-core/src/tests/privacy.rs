use crate::privacy::checked_settings;
use crate::testing::*;
use crate::{Action, ErrorCode, Level, LockReason, Policy, SessionTimes, read_policy, write_policy};
use keyforge_domain::EventKind;
use keyforge_testkit::NOW;
use serde_json::{Map, Value, json};

fn object(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn politique_rangee_et_relue() {
    let mut test = session();
    assert_eq!(test.session.policy().unwrap(), Policy::default());
    let generation = test.session.generation();
    test.session.set_policy(&Policy::default(), NOW).unwrap();
    assert_eq!(test.session.generation(), generation, "rien n'a changé");

    let maximal = Level::Maximal.policy();
    test.session.set_policy(&maximal, NOW).unwrap();
    assert_eq!(test.session.journal().last().unwrap().kind, EventKind::SettingsChanged);
    let wild = Policy { clipboard_clear: 0, ..Policy::default() };
    assert_eq!(code(test.session.set_policy(&wild, NOW)), ErrorCode::Invalid);

    let test = test.reopen(later(1));
    assert_eq!(test.session.policy().unwrap(), maximal);
}

#[test]
fn les_autres_reglages_sont_gardes() {
    let mut test = session();
    test.session
        .change(NOW, |change| {
            change.put_settings(object(json!({ "futur": [1, 2], "privacy": "illisible" })))?;
            change.log(EventKind::SettingsChanged, None, None)
        })
        .unwrap();
    assert_eq!(test.session.policy().unwrap(), Policy::default());
    test.session.set_policy(&Level::Reinforced.policy(), NOW).unwrap();
    assert_eq!(test.session.settings().unwrap()["futur"], json!([1, 2]));
    assert_eq!(test.session.policy().unwrap().level(), Some(Level::Reinforced));
}

#[test]
fn politique_en_json() {
    let policy = read_policy(r#"{"clipboard_clear":0,"auth_to_copy":true,"futur":1}"#).unwrap();
    assert_eq!(policy, Policy { clipboard_clear: 10, auth_to_copy: true, ..Policy::default() });
    assert_eq!(read_policy(&write_policy(&policy).unwrap()).unwrap(), policy);
    for bad in ["", "[]", "{", r#"{"mask_secrets":"non"}"#] {
        assert_eq!(code(read_policy(bad)), ErrorCode::Invalid, "{bad}");
    }
    assert_eq!(code(read_policy(&" ".repeat(70_000))), ErrorCode::TooLarge);
}

#[test]
fn reprise_des_reglages_de_keyforge_1() {
    for (clipboard, expected) in [
        (json!(0), 300),
        (json!(30), 30),
        (json!(120), 120),
        (json!(-1), 30),
        (json!("x"), 30),
        (json!(1), 10),
    ] {
        let mut test = session();
        let old = object(json!({ "settings.clipboardExpiry": clipboard, "settings.biometricLock": false }));
        let adopt = |test: &mut TestSession| {
            test.session.change(NOW, |change| {
                let adopted = change.adopt_v1_settings(&old)?;
                if adopted {
                    change.log(EventKind::Imported, None, None)?;
                }
                Ok(adopted)
            })
        };
        assert!(adopt(&mut test).unwrap());
        let policy = test.session.policy().unwrap();
        assert_eq!(policy, Policy { clipboard_clear: expected, ..Policy::default() }, "{clipboard}");
        // Rejouer la reprise ne défait pas un choix fait depuis.
        test.session.set_policy(&Level::Maximal.policy(), NOW).unwrap();
        assert!(!adopt(&mut test).unwrap());
        assert_eq!(test.session.policy().unwrap(), Level::Maximal.policy());
    }
}

#[test]
fn reglages_restaures() {
    let checked = |value| checked_settings(object(value)).unwrap();
    let values = checked(json!({ "a": 1, "privacy": { "clipboard_clear": 99_999 } }));
    assert_eq!((&values["a"], &values["privacy"]["clipboard_clear"]), (&json!(1), &json!(300)));
    assert_eq!(checked(json!({ "a": 1, "privacy": [] })), object(json!({ "a": 1 })));
    assert_eq!(checked(json!({})), Map::new());
}

#[test]
fn decisions() {
    let policy = session().session.policy().unwrap();
    let times = SessionTimes::unlocked(NOW);
    assert_eq!(policy.must_lock(&times, NOW), None);
    assert_eq!(policy.must_lock(&times, policy.lock_deadline(&times)), Some(LockReason::Inactivity));
    assert_eq!(policy.clipboard_expiry(NOW), later(30_000));
    assert!(policy.requires_authentication(Action::Export, None, NOW));
    assert!(!policy.requires_authentication(Action::Reveal, None, NOW));
    assert!(policy.change_requires_authentication(
        &Policy { mask_secrets: false, ..policy.clone() },
        Some(NOW),
        NOW
    ));
}
