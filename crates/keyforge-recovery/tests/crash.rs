//! Une restauration interrompue à chaque écriture de la base : après réouverture, le coffre
//! d'avant ou le coffre restauré, entier, et chaque document lisible.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

#[path = "../../keyforge-storage/tests/common/mod.rs"]
mod disk;

mod common;

use common::{Device, later};
use disk::{Fault, FaultyDisk};
use keyforge_domain::BackupMode;
use keyforge_recovery::{Existing, Strategy};
use keyforge_storage::Store;
use keyforge_testkit::NOW;
use keyforge_vault::{MasterKeys, VaultEngine};

#[test]
fn restauration_interrompue_a_chaque_ecriture() {
    let mut source = Device::new();
    source.document(source.home(), b"passeport", NOW);
    let backup = source.back_up(BackupMode::Complete);

    let (mut kept, mut applied_despite_error) = (0, 0);
    for step in 0.. {
        assert!(step < 5_000);
        let (disk, masters) = (FaultyDisk::new(Vec::new()), MasterKeys::random());
        let mut device = Device::on(Store::with_backend(disk.clone()).unwrap(), &masters);
        device.document(device.home(), b"ancien", NOW);
        let before = device.contents();
        let existing = Existing { records: before.clone(), ..Existing::default() };
        let plan = backup.plan_restore(&existing, Strategy::Replace, later(1));
        plan.install_files(&backup, &device.blobs, &keyforge_files::Tracker::new()).unwrap();
        disk.fail_after(step, if step % 2 == 0 { Fault::Torn } else { Fault::DiskFull });
        let done = device.write(&plan);
        disk.heal();

        // L'app est tuée : la base est rouverte, puis les orphelins balayés.
        let survivor = Store::with_backend(FaultyDisk::new(disk.current())).unwrap();
        device.vault = VaultEngine::open(survivor, &masters, None).unwrap();
        device.sweep();
        device.check();
        let after = device.contents();
        if after == before {
            assert!(done.is_err(), "confirmée puis perdue");
            kept += 1;
        } else {
            assert_eq!((&after.vaults, &after.items), (&source.contents().vaults, &source.contents().items));
            applied_despite_error += usize::from(done.is_err());
        }
        if done.is_ok() {
            break;
        }
    }
    // Une erreur ne dit pas que rien n'a été écrit : retirer alors les fichiers installés
    // (`rollback_files`) ferait perdre ceux d'un coffre bel et bien restauré.
    assert!(kept > 4 && applied_despite_error > 0, "{kept} {applied_despite_error}");
}
