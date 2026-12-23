//! La sauvegarde `.keyforge` : le conteneur, puis un flux bien chiffré au contenu quelconque
//! (un fichier piégé dont on donne la phrase), son aperçu et son plan de restauration.
#![no_main]

use keyforge_crypto::SymmetricKey;
use keyforge_crypto::brocolis::{Cost, protect_key};
use keyforge_domain::{BackupMode, Id, Record};
use keyforge_files::BlobStore;
use keyforge_fuzz::{NOW, PHRASE, SECTIONS, backup_clear, key, mode, seal_backup};
use keyforge_recovery::{
    Backup, BackupOptions, Existing, RestoreTarget, Strategy, VerifiedBackup, read_backup, verify_backup,
    write_backup,
};
use keyforge_storage::Store;
use keyforge_vault::{MasterKeys, VaultEngine, VaultError, VaultTx};
use libfuzzer_sys::fuzz_target;
use std::sync::LazyLock;
use tempfile::TempDir;

static DIR: LazyLock<TempDir> = LazyLock::new(|| tempfile::tempdir().unwrap());
static HEADER: LazyLock<(SymmetricKey, Vec<u8>)> = LazyLock::new(|| {
    let key = key();
    let token = protect_key(&key, PHRASE, Cost::Minimum).unwrap();
    let json = serde_json::to_vec(&serde_json::json!({ "key": token })).unwrap();
    let start = [b"KEYFORGE-BACKUP\n".as_slice(), &[0, 1], &(json.len() as u32).to_be_bytes()].concat();
    (key, [start, json].concat())
});

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 5) else { return };
    let (key, header) = &*HEADER;
    let file = match mode {
        0 => data.to_vec(),
        1 => seal_backup(header, key, data),
        // Une ligne par section JSON, puis une par fichier joint.
        _ => {
            let lines: Vec<&[u8]> = data.split(|byte| *byte == b'\n').collect();
            let (sections, files) = lines.split_at(SECTIONS.len().min(lines.len()));
            let mode = ["complete", "selective", "archive"][usize::from(mode - 2)];
            let Some(clear) = backup_clear(mode, sections, files) else { return };
            seal_backup(header, key, &clear)
        }
    };
    let Ok(preview) = verify_backup(file.as_slice(), PHRASE) else { return };
    let backup = read_backup(file.as_slice(), PHRASE, DIR.path()).unwrap();
    assert_eq!(backup.preview(), &preview);
    plan(&backup);
    let strategies = [Strategy::Merge, Strategy::Replace, Strategy::Copies];
    restore(&backup, strategies[data.len() % 3]);
    rewrite(&backup);
});

fn plan(backup: &VerifiedBackup) {
    let _ = backup.contents().dangling();
    let mut moved = backup.contents().clone();
    for item in &mut moved.items {
        item.title.push('x');
        item.updated_at.0 ^= 1;
    }
    moved.vaults.pop();
    moved.identities.pop();
    for records in [Backup::default(), backup.contents().clone(), moved] {
        let existing = Existing { records, ..Existing::default() };
        for strategy in [Strategy::Merge, Strategy::Replace, Strategy::Copies] {
            let _ = backup.plan_restore(&existing, strategy, NOW).summary();
        }
    }
}

/// Un vrai coffre accepte le plan : sinon la sauvegarde s'ouvrirait sans pouvoir se restaurer.
fn restore(backup: &VerifiedBackup, strategy: Strategy) {
    let masters = MasterKeys::random();
    let mut engine = VaultEngine::create(Store::in_memory().unwrap(), &masters, NOW).unwrap();
    let records = Backup { vaults: engine.all().unwrap(), ..Backup::default() };
    let existing = Existing { records, ..Existing::default() };
    let plan = backup.plan_restore(&existing, strategy, NOW);
    match engine.transaction(|tx| plan.write_records(&mut Target(tx))) {
        // Une sauvegarde « complète » sans aucun coffre : refusée, rien n'a changé.
        Err(VaultError::LastVault) if backup.contents().vaults.is_empty() => return,
        written => written.unwrap(),
    }
    engine.verify().unwrap();
    if strategy == Strategy::Copies {
        return;
    }
    // Restaurer une seconde fois ne change plus rien (l'historique, borné, mis à part).
    let records = Backup {
        vaults: engine.all().unwrap(),
        items: engine.all().unwrap(),
        revisions: engine.all().unwrap(),
        identities: engine.all().unwrap(),
        keys: engine.all().unwrap(),
        contacts: engine.all().unwrap(),
        projects: engine.all().unwrap(),
        settings: backup.contents().settings.clone(),
        files: engine.all().unwrap(),
    };
    let existing = Existing { records, ..Existing::default() };
    let plan = backup.plan_restore(&existing, strategy, NOW);
    assert!(plan.vaults.iter().next().is_none() && plan.items.iter().next().is_none());
    assert!(plan.identities.iter().next().is_none() && plan.keys.iter().next().is_none());
    assert!(plan.contacts.iter().next().is_none() && plan.projects.iter().next().is_none());
    assert!(plan.files.iter().next().is_none() && plan.settings.is_none());
}

struct Target<'a, 'b>(&'a mut VaultTx<'b>);

impl RestoreTarget for Target<'_, '_> {
    type Error = VaultError;

    fn put<T: Record>(&mut self, record: &T) -> Result<(), VaultError> {
        self.0.put(record)
    }

    fn remove<T: Record>(&mut self, id: Id) -> Result<(), VaultError> {
        self.0.remove::<T>(id).map(drop)
    }
}

/// Ce qui a été lu se réécrit et se relit à l'identique, aux clés des fichiers près.
fn rewrite(backup: &VerifiedBackup) {
    let empty;
    let files = match backup.staged_files() {
        Some(files) => files,
        None => {
            empty = BlobStore::new(DIR.path().join("vide")).unwrap();
            &empty
        }
    };
    let options = BackupOptions { mode: BackupMode::Archive, cost: Cost::Minimum, now: NOW };
    let mut out = Vec::new();
    write_backup(backup.contents(), files, PHRASE, options, &mut out).unwrap();
    let again = read_backup(out.as_slice(), PHRASE, DIR.path()).unwrap();
    let mut contents = again.contents().clone();
    for (file, original) in contents.files.iter_mut().zip(&backup.contents().files) {
        file.key = original.key.clone();
    }
    assert_eq!(&contents, backup.contents());
}
