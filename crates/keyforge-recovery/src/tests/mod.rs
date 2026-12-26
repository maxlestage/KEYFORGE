//! Les tests de la crate : le format, les entrées hostiles, le plan de restauration.

mod format;
mod plan;

use crate::{Backup, BackupOptions, Settings, VerifiedBackup, read_backup, write_backup};
use keyforge_crypto::brocolis::Cost;
use keyforge_domain::{
    ApiSecret, BackupMode, BackupRecord, Contact, ContactStatus, Document, FileRecord, Id, Identity,
    IdentityRef, IdentityStatus, IdentityType, Item, KeyMaterial, Millis, Payload, Project, PublicKey,
    PublicKeyAlgorithm, Revision, SecretBytes, Vault,
};
use keyforge_files::{BlobStore, NewFile, Tracker};
use keyforge_testkit::{NOW, login, note};
use tempfile::TempDir;

pub(crate) const PHRASE: &str = "correct cheval pile agrafe";

pub(crate) fn options(mode: BackupMode) -> BackupOptions {
    BackupOptions { mode, cost: Cost::Minimum, now: NOW }
}

/// Un coffre de démonstration : un enregistrement de chaque type, tous reliés.
pub(crate) struct World {
    pub(crate) dir: TempDir,
    pub(crate) files: BlobStore,
    pub(crate) backup: Backup,
}

pub(crate) fn identity(name: &str, seed: u8) -> (Identity, KeyMaterial) {
    let (id, key) = (Id::random(), Id::random());
    let identity = Identity {
        id,
        name: name.into(),
        identity_type: IdentityType::Signing,
        public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: vec![seed; 32] }],
        private_keys: vec![key],
        fingerprint: format!("AAAA-{seed}"),
        created_at: NOW,
        expires_at: None,
        status: IdentityStatus::Active,
        protocol_version: 1,
    };
    (identity, KeyMaterial { id: key, identity: id, secret: SecretBytes::new(vec![seed; 32]) })
}

pub(crate) fn contact(name: &str, seed: u8) -> Contact {
    Contact {
        id: Id::random(),
        name: name.into(),
        bundle: vec![seed; 100],
        bundle_at: None,
        fingerprint: format!("BBBB-{seed}"),
        status: ContactStatus::Verified,
        verified_at: Some(NOW),
        signing_key: Some(vec![seed; 32]),
        created_at: NOW,
        updated_at: NOW,
    }
}

pub(crate) fn document(file: &FileRecord) -> Item {
    let payload = Payload::Document(Document {
        file: file.id,
        file_name: file.file_name.clone(),
        mime: file.mime.clone(),
        size: file.size,
    });
    Item::new(file.vault, "Passeport", payload, NOW)
}

pub(crate) fn attach(files: &BlobStore, vault: Id, data: &[u8]) -> FileRecord {
    let mut data = data;
    files.import(&mut data, NewFile::new(vault, "passeport.pdf", "application/pdf", NOW)).unwrap()
}

/// Le contenu d'exemple ; `document` octets dans le fichier joint.
pub(crate) fn world(size: usize) -> World {
    let dir = tempfile::tempdir().unwrap();
    let files = BlobStore::new(dir.path().join("blobs")).unwrap();
    let (home, work) = (Vault::new("Personnel", NOW), Vault::new("Travail", NOW));
    let project = Project {
        id: Id::random(),
        name: "Site".into(),
        description: String::new(),
        environments: vec!["production".into()],
        created_at: NOW,
        updated_at: NOW,
    };
    let (identity, key) = identity("Signature", 1);
    let data: Vec<u8> = (0..size).map(|i| (i % 253) as u8).collect();
    let file = attach(&files, home.id, &data);

    let bank = login(home.id, "Banque", "alice", "hunter2-secret", "https://banque.example");
    let mut old_bank = bank.clone();
    old_bank.payload = login(home.id, "Banque", "alice", "ancien-secret", "").payload;
    let mut trashed = note(work.id, "Vieille note", "à jeter");
    trashed.trashed_at = Some(NOW);
    let api = ApiSecret {
        name: "STRIPE_KEY".into(),
        value: "sk_test_1".into(),
        project: Some(project.id),
        ..ApiSecret::default()
    };
    let api = Item::new(work.id, "Stripe", Payload::ApiSecret(api), NOW);
    let reference =
        Item::new(work.id, "Ma clé", Payload::Identity(IdentityRef { identity: identity.id }), NOW);

    let mut settings = Settings::new();
    settings.insert("lock_after".into(), 60.into());
    let backup = Backup {
        revisions: vec![Revision { id: Id::random(), item: old_bank, replaced_at: NOW }],
        items: vec![bank, trashed, api, reference, document(&file)],
        vaults: vec![home, work],
        identities: vec![identity],
        keys: vec![key],
        contacts: vec![contact("Bob", 9)],
        projects: vec![project],
        settings,
        files: vec![file],
    };
    World { dir, files, backup }
}

impl World {
    pub(crate) fn write(&self, mode: BackupMode) -> (Vec<u8>, BackupRecord) {
        let mut out = Vec::new();
        let record = write_backup(&self.backup, &self.files, PHRASE, options(mode), &mut out).unwrap();
        (out, record)
    }

    /// Écrit puis relit.
    pub(crate) fn reread(&self, mode: BackupMode) -> VerifiedBackup {
        read_backup(self.write(mode).0.as_slice(), PHRASE, self.dir.path()).unwrap()
    }
}

/// Le contenu d'une sauvegarde sans les clés de fichiers, qui changent à chaque exemplaire.
pub(crate) fn without_file_keys(backup: &Backup) -> Backup {
    let mut backup = backup.clone();
    backup.files.iter_mut().for_each(|file| file.key = SecretBytes::new(vec![0; 32]));
    backup
}

pub(crate) fn later(ms: u64) -> Millis {
    Millis(NOW.0 + ms)
}
