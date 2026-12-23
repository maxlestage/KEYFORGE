//! Un fichier `.env` : lecture, réécriture à l'octet près, modification, import et export.
#![no_main]

use keyforge_developer::{Dotenv, export_dotenv, new_project, plan_import};
use keyforge_fuzz::{NOW, VAULT};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(file) = Dotenv::from_bytes(data) else { return };
    assert_eq!(file.render().expose().as_bytes(), data);

    let variables = file.variables();
    let keys: Vec<&str> = variables.keys().copied().chain(["NOUVELLE"]).collect();
    for key in keys.into_iter().take(8) {
        // Une valeur hostile tirée du fichier lui-même.
        let value = file.entries().last().map(|entry| entry.value().clone()).unwrap_or_default();
        let mut changed = file.clone();
        if changed.set(key, value.clone()).is_ok() {
            let read = Dotenv::parse(changed.render().expose()).unwrap();
            assert_eq!(read.get(key), Some(&value));
            assert_eq!(read.variables(), changed.variables());
        }
        if changed.remove(key).is_ok() {
            assert_eq!(Dotenv::parse(changed.render().expose()).unwrap().get(key), None);
        }
    }

    let project = new_project("Site", NOW).unwrap();
    let environment = &project.environments[0];
    let Ok(plan) = plan_import(&project, &[], environment, VAULT, &file, NOW) else { return };
    let Ok(export) = export_dotenv(&project, &plan.created, environment) else { return };
    let again = Dotenv::parse(export.text.expose()).unwrap();
    assert_eq!(again.variables().len(), export.count);
    assert!(again.variables().iter().all(|(key, value)| file.get(key) == Some(value)));
});
