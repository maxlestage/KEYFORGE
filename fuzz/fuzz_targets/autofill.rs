//! Le remplissage automatique : l'instantané que lit l'extension, et les dépôts qu'elle laisse à l'app.
#![no_main]

use keyforge_core::{
    Autofill, Deposit, Destination, HISTORY_MAX, PasskeyFlags, PasskeyRequest, SavePlan, SaveRequest,
    Session, SessionKeys, Wanted,
};
use keyforge_crypto::{Context, SymmetricKey};
use keyforge_domain::Id;
use keyforge_fuzz::{NOW, key, login, mode};
use libfuzzer_sys::fuzz_target;

/// Les sites essayés : celui des graines, un parent public, un homographe, l'identifiant d'une app.
const SERVICES: [&str; 5] = [
    "https://banque.example/connexion",
    "banque.example",
    "github.io",
    "https://xn--bnque-0pa.example",
    "com.app",
];

fuzz_target!(|data: &[u8]| {
    match mode(data, 4) {
        Some((0, data)) => {
            assert!(Autofill::open(&key(), data, &[]).is_err());
            let snapshot = sealed(
                &Context::new("autofill-snapshot"),
                br#"{"version":1,"entries":[],"ingested":[],"synced":false}"#,
            );
            let deposit = Deposit { id: id(1), data: data.to_vec() };
            let reader = Autofill::open(&key(), &snapshot, std::slice::from_ref(&deposit)).unwrap();
            assert_eq!(reader.unreadable(), [deposit.id]);
        }
        Some((1, data)) => read(data),
        Some((2, data)) => ingest(data),
        Some((_, data)) => import(data),
        None => {}
    }
});

fn id(byte: u8) -> Id {
    Id::from_bytes([byte; 16])
}

fn sealed(context: &Context, clear: &[u8]) -> Vec<u8> {
    keyforge_crypto::seal(&key(), context, clear).unwrap()
}

/// Un dépôt **bien** scellé par ligne : ce que ferait une extension fautive ou compromise.
fn deposits<'a>(lines: impl Iterator<Item = &'a [u8]>) -> Vec<Deposit> {
    let deposit = |(rank, line): (usize, &[u8])| {
        let id = id(100 + rank as u8);
        Deposit { id, data: sealed(&Context::new("autofill-deposit").with(id.as_bytes()), line) }
    };
    lines.take(12).enumerate().map(deposit).collect()
}

/// L'instantané sur la première ligne, puis les dépôts.
fn read(data: &[u8]) {
    let mut lines = data.split(|byte| *byte == b'\n');
    let snapshot = sealed(&Context::new("autofill-snapshot"), lines.next().unwrap_or_default());
    let deposits = deposits(lines);
    let Ok(mut reader) = Autofill::open(&key(), &snapshot, &deposits) else { return };
    for service in SERVICES {
        let asked = [service.to_owned()];
        let to = Destination::Services(asked.to_vec());
        for wanted in [Wanted::Password, Wanted::Code] {
            let list = reader.list(wanted, &asked, "");
            // Un secret ne va qu'à son site : ce qui n'est pas proposé est refusé.
            for entry in &list.others {
                assert!(
                    reader.credential(entry.id, &to).is_err() && reader.code(entry.id, &to, NOW).is_err()
                );
            }
            for entry in &list.suggested {
                let given = match wanted {
                    Wanted::Password => reader.credential(entry.id, &to).is_ok(),
                    Wanted::Code => reader.code(entry.id, &to, NOW).is_ok(),
                };
                assert!(given, "proposé, puis refusé");
            }
            reader.list(wanted, &asked, "banque");
        }
        for choice in reader.passkeys(service, &[]) {
            let flags = PasskeyFlags { user_present: true, user_verified: true, backed_up: false };
            let _ = reader.sign_in(&choice.credential_id, service, &[], &[7; 32], flags);
        }
    }
    reader.identities();
    let everyone: Vec<Id> = reader.list(Wanted::Code, &[], "").others.iter().map(|entry| entry.id).collect();
    for id in everyone {
        let _ = reader.code(id, &Destination::ChosenByUser, NOW);
        let _ = reader.next_code(id, &Destination::ChosenByUser, NOW);
    }
    let request = SaveRequest {
        service: SERVICES[0].into(),
        username: "ada".into(),
        password: "neuf".into(),
        title: None,
    };
    if let Ok(Some(_)) = reader.save(&request, NOW) {
        assert_eq!(reader.save_plan(&request), SavePlan::Unchanged);
    }
    let request = PasskeyRequest {
        relying_party: SERVICES[1].into(),
        username: "ada".into(),
        user_handle: vec![1],
        ..PasskeyRequest::default()
    };
    let flags = PasskeyFlags { user_present: true, user_verified: true, backed_up: false };
    let _ = reader.create_passkey(&request, flags, NOW);
}

/// Un vrai coffre, avec une entrée que les graines connaissent.
fn vault() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let keys = SessionKeys {
        vault: SymmetricKey::from_slice(&[1; 32]).unwrap(),
        identity: SymmetricKey::from_slice(&[2; 32]).unwrap(),
        autofill: key(),
    };
    let mut session = Session::create(dir.path(), &keys, NOW).unwrap();
    let mut bank = login(1, "Banque", "ada", "un", "https://banque.example");
    bank.vault = session.vaults().unwrap()[0].id;
    session.save_item(bank, NOW).unwrap();
    (dir, session)
}

/// Un instantané et ses dépôts repris dans un vrai coffre : refusé sans rien changer, ou repris une fois
/// pour toutes, sans rien perdre de ce que le coffre avait.
fn import(data: &[u8]) {
    let (_dir, mut session) = vault();
    let mut lines = data.split(|byte| *byte == b'\n');
    let snapshot = sealed(&Context::new("autofill-snapshot"), lines.next().unwrap_or_default());
    let deposits = deposits(lines);
    let (home, generation) = (session.vaults().unwrap()[0].id, session.generation());
    let Ok(report) = session.import_autofill(&key(), &snapshot, &deposits, home, NOW) else {
        assert_eq!(session.generation(), generation);
        return;
    };
    assert_eq!(report.deposits.done.len() + report.deposits.refused.len(), deposits.len());
    session.verify().unwrap();
    let mut versions = vec![session.item(id(1)).unwrap()];
    let past = session.revisions(id(1)).unwrap();
    versions.extend(past.iter().map(|revision| session.revision(revision.id).unwrap()));
    // Plus de versions que l'historique n'en garde : autant de dépôts ont changé la même entrée.
    if past.len() < HISTORY_MAX {
        assert!(versions.iter().any(|item| item.title == "Banque"));
        assert!(report.verified);
        let generation = session.generation();
        let again = session.import_autofill(&key(), &snapshot, &deposits, home, NOW).unwrap();
        assert_eq!((session.generation(), again.created.len()), (generation, 0));
    }
}

/// Des dépôts versés dans un vrai coffre : tous rendus, versés une seule fois, et le coffre se relit.
fn ingest(data: &[u8]) {
    let (_dir, mut session) = vault();
    let deposits = deposits(data.split(|byte| *byte == b'\n'));
    let ingested = session.ingest(&deposits, None, NOW).unwrap();
    assert_eq!(ingested.done.len() + ingested.refused.len(), deposits.len());
    let generation = session.generation();
    let again = session.ingest(&deposits, None, NOW).unwrap();
    assert_eq!((again.done.len(), session.generation()), (ingested.done.len(), generation));
    session.verify().unwrap();
    // L'extension relit ce que l'app lui prépare, et n'y rejoue aucun dépôt versé.
    let snapshot = session.autofill_snapshot().unwrap();
    let reader = Autofill::open(&key(), &snapshot, &deposits).unwrap();
    assert!(reader.unreadable().iter().all(|id| ingested.refused.contains(id)));
}
