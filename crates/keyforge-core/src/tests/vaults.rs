use crate::testing::*;
use crate::{ErrorCode, VaultDetails};
use keyforge_domain::EventKind;
use keyforge_testkit::{NOW, note};

fn details(name: &str) -> VaultDetails {
    VaultDetails { name: name.into(), icon: "lock".into(), color: "bleu".into() }
}

#[test]
fn vie_d_un_coffre() {
    let mut test = session();
    let work = test.session.create_vault(&details("  Travail "), later(1)).unwrap();
    let ids: Vec<_> = (0..4).map(|i| test.save(note(work, &format!("Note {i}"), "x"))).collect();
    test.session.set_archived(&ids[..1], true, NOW).unwrap();
    test.session.trash(&ids[..2], NOW).unwrap();
    test.session.set_archived(&ids[2..3], true, NOW).unwrap();
    let vaults = test.session.vaults().unwrap();
    assert_eq!(vaults.len(), 2);
    let summary = &vaults[1];
    assert_eq!((summary.id, &summary.details), (work, &details("Travail")));
    assert_eq!((summary.active, summary.archived, summary.trashed), (1, 1, 2));

    test.session.rename_vault(work, "Bureau", later(2)).unwrap();
    let generation = test.session.generation();
    test.session.rename_vault(work, "Bureau", later(3)).unwrap();
    assert_eq!(test.session.generation(), generation, "rien n'a changé");
    let summary = test.session.vaults().unwrap().remove(1);
    assert_eq!((summary.details, summary.updated_at), (details("Bureau"), later(2)));
    assert_eq!(code(test.session.rename_vault(work, " ", NOW)), ErrorCode::Invalid);

    assert_eq!(test.session.delete_vault(work, NOW).unwrap(), 4);
    assert_eq!(code(test.session.item(ids[3])), ErrorCode::NotFound);
    let last = test.session.journal().last().unwrap();
    assert_eq!((last.kind, last.subject, last.count), (EventKind::VaultDeleted, Some(work), Some(4)));
    assert_eq!(code(test.session.delete_vault(work, NOW)), ErrorCode::NotFound);
    let home = test.home();
    assert_eq!(code(test.session.delete_vault(home, NOW)), ErrorCode::Refused);
    test.session.verify().unwrap();
}
