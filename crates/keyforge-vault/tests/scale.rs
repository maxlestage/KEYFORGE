//! 5 000 entrées : les temps s'affichent avec `--nocapture`. Les bornes, larges, ne servent
//! qu'à voir un algorithme devenu quadratique.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use keyforge_domain::{Item, Otp, Payload};
use keyforge_storage::Store;
use keyforge_testkit::{NOW, login};
use keyforge_vault::*;
use std::time::{Duration, Instant};

const COUNT: usize = 5_000;

fn timed<T>(what: &str, body: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let value = body();
    let elapsed = start.elapsed();
    println!("{what} : {elapsed:.2?}");
    (value, elapsed)
}

#[test]
fn cinq_mille_entrees() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keyforge.redb");
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::create(&path).unwrap(), &masters, NOW).unwrap();
    let home = home(&engine);
    let items: Vec<_> = (0..COUNT)
        .map(|i| {
            let site = format!("https://service-{i}.exemple.fr");
            let mut item = login(home, &format!("Compte n° {i} é"), &format!("ada{i}"), "s3cret", &site);
            item.tags = vec![format!("lot {}", i % 50)];
            // Une sur dix est un code de validation : son lien se lit à l'ouverture.
            if i % 10 == 0 {
                let uri = format!("otpauth://totp/Service:ada{i}%40exemple.fr?secret=JBSWY3DPEHPK3PXP");
                item.payload = Payload::Otp(Otp { uri: uri.into() });
            }
            item
        })
        .collect();
    timed("import en une transaction", || {
        engine.transaction(|tx| items.iter().try_for_each(|item| tx.put(item))).unwrap();
    });
    let changed = with_password(&items[42], "nouveau");
    timed("une modification", || engine.save_item(changed, later(1)).unwrap());
    timed("vérification complète", || engine.verify().unwrap());
    timed("renouvellement des clés de données", || engine.rotate_data_keys(later(2)).unwrap());
    engine.close().unwrap();
    println!("taille du fichier : {} Kio", std::fs::metadata(&path).unwrap().len() / 1024);

    let (store, a) = timed("ouverture de la base", || Store::open(&path).unwrap());
    let (engine, b) = timed("ouverture du coffre", || VaultEngine::open(store, &masters, None).unwrap());
    assert!(a + b < Duration::from_secs(20));
    let filter = ItemFilter::default();
    let (found, c) = timed("recherche d'un titre", || engine.search("compte 4321", &filter));
    assert_eq!(found.len(), 1);
    let (found, d) = timed("recherche large", || engine.search("exemple", &filter));
    assert_eq!(found.len(), COUNT);
    let (listed, e) = timed("liste triée", || engine.items(&filter));
    assert_eq!(listed.len(), COUNT);
    let (read, _) = timed("relecture de toutes les entrées", || engine.all::<Item>().unwrap());
    assert_eq!(read.len(), COUNT);
    assert!(c.max(d).max(e) < Duration::from_secs(2));
}
