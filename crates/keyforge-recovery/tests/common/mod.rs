//! Un appareil complet : un vrai coffre, ses fichiers, et la restauration telle que
//! `keyforge-core` doit la mener.
#![allow(dead_code, missing_docs)]

use keyforge_crypto::brocolis::Cost;
use keyforge_domain::{BackupMode, Document, FileRecord, Id, Item, Millis, Payload, Record};
use keyforge_files::{BlobStore, NewFile, Tracker};
use keyforge_recovery::{
    Backup, BackupOptions, Existing, RestorePlan, RestoreTarget, Settings, Strategy, VerifiedBackup,
    read_backup, write_backup,
};
use keyforge_storage::Store;
use keyforge_testkit::NOW;
use keyforge_vault::{MasterKeys, Result, VaultEngine, VaultError, VaultTx};
use std::collections::HashSet;
use tempfile::TempDir;

pub const PHRASE: &str = "correct cheval pile agrafe";

pub struct Device {
    pub vault: VaultEngine,
    pub blobs: BlobStore,
    dir: TempDir,
}

pub fn later(milliseconds: u64) -> Millis {
    Millis(NOW.0 + milliseconds)
}

impl Device {
    /// Un appareil neuf : un seul coffre, vide.
    pub fn new() -> Self {
        Self::on(Store::in_memory().unwrap(), &MasterKeys::random())
    }

    /// Le même, sur une base donnée.
    pub fn on(store: Store, masters: &MasterKeys) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let blobs = BlobStore::new(dir.path().join("blobs")).unwrap();
        Device { vault: VaultEngine::create(store, masters, NOW).unwrap(), blobs, dir }
    }

    pub fn home(&self) -> Id {
        self.vault.vaults()[0].id
    }

    /// Ajoute un document et son fichier ; rend l'entrée.
    pub fn document(&mut self, vault: Id, data: &[u8], now: Millis) -> Item {
        let new = NewFile::new(vault, "a.pdf", "application/pdf", now);
        let file = self.blobs.import(&mut &data[..], new).unwrap();
        let payload = Payload::Document(Document {
            file: file.id,
            file_name: file.file_name.clone(),
            mime: file.mime.clone(),
            size: file.size,
        });
        let item = Item::new(vault, "Passeport", payload, now);
        self.vault
            .transaction(|tx| {
                tx.put(&file)?;
                tx.put(&item)
            })
            .unwrap();
        item
    }

    /// Tout le contenu du coffre.
    pub fn contents(&self) -> Backup {
        fn all<T: Record>(vault: &VaultEngine) -> Vec<T> {
            vault.all().unwrap()
        }
        Backup {
            vaults: all(&self.vault),
            items: all(&self.vault),
            revisions: all(&self.vault),
            identities: all(&self.vault),
            keys: all(&self.vault),
            contacts: all(&self.vault),
            projects: all(&self.vault),
            settings: Settings::new(),
            files: all(&self.vault),
        }
    }

    pub fn back_up(&self, mode: BackupMode) -> VerifiedBackup {
        self.back_up_contents(&self.contents(), mode)
    }

    /// Écrit une sauvegarde de `contents`, puis la relit.
    pub fn back_up_contents(&self, contents: &Backup, mode: BackupMode) -> VerifiedBackup {
        let options = BackupOptions { mode, cost: Cost::Minimum, now: NOW };
        let mut out = Vec::new();
        write_backup(contents, &self.blobs, PHRASE, options, &mut out).unwrap();
        read_backup(out.as_slice(), PHRASE, self.dir.path()).unwrap()
    }

    pub fn sweep(&self) {
        let known: HashSet<Id> = self.vault.ids::<FileRecord>().into_iter().collect();
        assert_eq!(self.blobs.sweep(&known).unwrap().failed, 0);
    }

    /// Les quatre étapes décrites par [`RestorePlan`].
    pub fn restore(
        &mut self,
        backup: &VerifiedBackup,
        strategy: Strategy,
        now: Millis,
    ) -> Result<RestorePlan> {
        self.sweep();
        let existing = Existing { records: self.contents(), ..Existing::default() };
        let plan = backup.plan_restore(&existing, strategy, now);
        plan.install_files(backup, &self.blobs, &Tracker::new()).unwrap();
        if let Err(error) = self.write(&plan) {
            plan.rollback_files(&self.blobs).unwrap();
            return Err(error);
        }
        self.sweep();
        Ok(plan)
    }

    /// La transaction d'un plan, seule.
    pub fn write(&mut self, plan: &RestorePlan) -> Result<()> {
        self.vault.transaction(|tx| plan.write_records(&mut Target(tx)))
    }

    /// Relit tout : la base, et chaque fichier.
    pub fn check(&mut self) {
        self.vault.verify().unwrap();
        for file in self.vault.all::<FileRecord>().unwrap() {
            self.blobs.verify(&file).unwrap();
        }
    }
}

/// La transaction du coffre, vue par la restauration.
struct Target<'a, 'b>(&'a mut VaultTx<'b>);

impl RestoreTarget for Target<'_, '_> {
    type Error = VaultError;

    fn put<T: Record>(&mut self, record: &T) -> Result<()> {
        self.0.put(record)
    }

    fn remove<T: Record>(&mut self, id: Id) -> Result<()> {
        self.0.remove::<T>(id).map(|_| ())
    }
}
