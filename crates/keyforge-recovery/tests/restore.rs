//! Des plans de restauration exécutés sur un vrai coffre : ce que `keyforge-vault` accepte,
//! pas seulement ce que le plan annonce.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Device, later};
use keyforge_domain::{
    BackupMode, Contact, ContactStatus, FileRecord, Id, Identity, IdentityRef, IdentityStatus, IdentityType,
    Item, KeyMaterial, Millis, Payload, PublicKey, PublicKeyAlgorithm, Revision, SecretBytes,
};
use keyforge_recovery::{Backup, Existing, RestorePlan, Selection, Strategy, VerifiedBackup};
use keyforge_testkit::{NOW, login};
use keyforge_vault::HISTORY_MAX;

fn titled(item: &Item, title: &str) -> Item {
    Item { title: title.into(), ..item.clone() }
}

/// Une entrée enregistrée dans le premier coffre.
fn bank(device: &mut Device) -> Item {
    let item = login(device.home(), "Banque", "ada", "s3cret", "");
    device.vault.save_item(item.clone(), NOW).unwrap();
    item
}

/// Change le fichier d'un document ; l'ancien reste dans l'historique.
fn replace_document(device: &mut Device, item: &Item, data: &[u8], now: Millis) {
    let new = device.document(item.vault, data, now);
    device
        .vault
        .transaction(|tx| {
            tx.save_item(Item { payload: new.payload, ..item.clone() }, now)?;
            tx.purge(new.id)
        })
        .unwrap();
}

fn plan(backup: &VerifiedBackup, records: Backup, strategy: Strategy) -> RestorePlan {
    backup.plan_restore(&Existing { records, ..Existing::default() }, strategy, later(100))
}

fn file_of(item: &Item) -> Id {
    match &item.payload {
        Payload::Document(document) => document.file,
        _ => panic!("pas un document"),
    }
}

/// Le téléphone neuf a déjà un coffre vide, que la sauvegarde ne connaît pas.
#[test]
fn remplacer_sur_un_telephone_neuf() {
    let mut old = Device::new();
    let item = bank(&mut old);
    let backup = old.back_up(BackupMode::Complete);
    let mut new = Device::new();
    new.restore(&backup, Strategy::Replace, later(1)).unwrap();
    assert_eq!((new.vault.vaults().len(), new.home()), (1, old.home()));
    assert_eq!(new.vault.item(item.id), old.vault.item(item.id));
    new.check();
}

#[test]
fn le_document_remplace_reste_lisible_dans_l_historique() {
    let mut newer = Device::new();
    let item = newer.document(newer.home(), b"ancien", NOW);
    let first = newer.back_up(BackupMode::Complete);
    let mut other = Device::new();
    other.restore(&first, Strategy::Replace, later(1)).unwrap();

    replace_document(&mut newer, &item, b"nouveau", later(5));
    let second = newer.back_up(BackupMode::Complete);
    other.restore(&second, Strategy::Merge, later(9)).unwrap();
    other.check();
    let revisions = other.vault.revisions(item.id).unwrap();
    let file = other.vault.get::<FileRecord>(file_of(&revisions[0].item)).unwrap().expect("clé perdue");
    assert_eq!(other.blobs.read(&file).unwrap().expose(), b"ancien");
}

#[test]
fn une_entree_deplacee_se_fusionne() {
    // La sauvegarde a la version la plus récente, dans un autre coffre.
    let mut a = Device::new();
    let item = bank(&mut a);
    let before = a.back_up(BackupMode::Complete);
    let mut b = Device::new();
    b.restore(&before, Strategy::Replace, later(1)).unwrap();
    let work = a.vault.create_vault("Travail", NOW).unwrap().id;
    a.vault.save_item(titled(a.vault.item(item.id).unwrap(), "Renommée"), later(4)).unwrap();
    a.vault.move_to(item.id, work, later(5)).unwrap();
    b.restore(&a.back_up(BackupMode::Complete), Strategy::Merge, later(9)).unwrap();
    assert_eq!(b.vault.item(item.id).unwrap().vault, work);
    assert_eq!(b.vault.revisions(item.id).unwrap()[0].item.vault, work);
    b.check();

    // C'est l'entrée en place qui a bougé ; une de ses versions revient de l'archive.
    a.vault.save_item(titled(a.vault.item(item.id).unwrap(), "Autre"), later(6)).unwrap();
    let archive = a.back_up(BackupMode::Archive);
    let revision = a.vault.revisions(item.id).unwrap()[0].id;
    let home = a.home();
    a.vault.move_to(item.id, home, later(7)).unwrap();
    // Déplacée avec son entrée, elle est la même : rien à restaurer.
    assert!(plan(&archive, a.contents(), Strategy::Merge).revisions.create.is_empty());
    a.vault.remove::<Revision>(revision).unwrap();
    a.restore(&archive, Strategy::Merge, later(9)).unwrap();
    assert_eq!(a.vault.revisions(item.id).unwrap()[0].item.vault, home);
    a.check();
}

#[test]
fn remplacer_quand_le_document_a_change_depuis() {
    let mut device = Device::new();
    let item = device.document(device.home(), b"un", NOW);
    let backup = device.back_up(BackupMode::Complete);
    replace_document(&mut device, &item, b"deux", later(3));
    device.restore(&backup, Strategy::Replace, later(9)).unwrap();
    device.check();
    assert_eq!(device.vault.ids::<FileRecord>(), [file_of(&item)]);
    assert!(device.vault.revisions(item.id).unwrap().is_empty());
}

/// Un fichier que seule une version passée cite.
#[test]
fn le_fichier_de_l_historique() {
    let mut device = Device::new();
    let item = device.document(device.home(), b"un", NOW);
    replace_document(&mut device, &item, b"deux", later(3));

    // Remettre une archive sur elle-même ne change rien, et surtout n'efface pas sa clé.
    let archive = device.back_up(BackupMode::Archive);
    let same = device.restore(&archive, Strategy::Replace, later(9)).unwrap();
    assert!(same.is_empty(), "{:?}", same.delete);
    device.check();
    assert_eq!(device.vault.ids::<FileRecord>().len(), 2);

    // Une archive le répare s'il est endommagé.
    let mut existing = Existing { records: device.contents(), ..Existing::default() };
    existing.damaged_files.insert(file_of(&item));
    let repair = archive.plan_restore(&existing, Strategy::Merge, later(9));
    assert_eq!(repair.blobs.len(), 1);

    // Sans l'historique, il ne part pas dans la sauvegarde : rien ne le citerait.
    let complete = device.back_up(BackupMode::Complete);
    assert_eq!(complete.preview().files, 1);
    let mut new = Device::new();
    new.restore(&complete, Strategy::Merge, later(9)).unwrap();
    assert_eq!(new.vault.ids::<FileRecord>().len(), 1);
}

#[test]
fn historique_plein() {
    let mut device = Device::new();
    let item = bank(&mut device);
    let edit = |device: &mut Device, from: u64| {
        for i in from..=from + HISTORY_MAX as u64 {
            device.vault.save_item(titled(&item, &format!("t{i}")), later(i)).unwrap();
        }
    };
    edit(&mut device, 1000);
    let archive = device.back_up(BackupMode::Archive);
    let wanted = device.contents();
    edit(&mut device, 2000);
    // Les versions qui partent ne prennent pas la place de celles qui reviennent.
    device.restore(&archive, Strategy::Replace, later(3000)).unwrap();
    assert_eq!(device.contents(), wanted);

    // L'horloge a reculé : la version remplacée est quand même la plus récente.
    let current = titled(device.vault.item(item.id).unwrap(), "à garder");
    device.vault.save_item(current, later(1500)).unwrap();
    let mut newer = wanted.clone();
    newer.items[0].updated_at = later(9000);
    let backup = device.back_up_contents(&newer, BackupMode::Complete);
    device.restore(&backup, Strategy::Merge, NOW).unwrap();
    assert_eq!(device.vault.revisions(item.id).unwrap()[0].item.title, "à garder");
}

/// Un document dupliqué puis déplacé : son fichier est rangé dans un seul des deux coffres.
#[test]
fn selection_d_un_document_partage_entre_deux_coffres() {
    let mut device = Device::new();
    let item = device.document(device.home(), b"partage", NOW);
    let work = device.vault.create_vault("Travail", NOW).unwrap().id;
    let copy = device.vault.duplicate(item.id, NOW).unwrap();
    device.vault.move_to(copy, work, NOW).unwrap();
    let selection = Selection { items: [item.id].into(), ..Selection::default() };
    let selected = device.contents().select(&selection);
    assert!(selected.dangling().is_empty());
    let backup = device.back_up_contents(&selected, BackupMode::Selective);
    let mut new = Device::new();
    new.restore(&backup, Strategy::Merge, later(1)).unwrap();
    new.check();
    assert_eq!(new.vault.ids::<FileRecord>(), [file_of(&item)]);
}

/// Le paquet d'une identité Brocolis, comme celui d'un contact, change chaque semaine ; son
/// empreinte jamais.
#[test]
fn une_identite_se_reconnait_malgre_un_paquet_renouvele() {
    let mut device = Device::new();
    let (id, key) = (Id::random(), Id::random());
    let identity = Identity {
        id,
        name: "iPhone".into(),
        identity_type: IdentityType::Brocolis,
        public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::BrocolisBundle, bytes: vec![1; 32] }],
        private_keys: vec![key],
        fingerprint: "AAAA-BBBB".into(),
        created_at: NOW,
        expires_at: None,
        status: IdentityStatus::Active,
        protocol_version: 4,
    };
    let contact = Contact {
        id: Id::random(),
        name: "Bob".into(),
        bundle: vec![1; 100],
        bundle_at: None,
        fingerprint: "CCCC-DDDD".into(),
        status: ContactStatus::Verified,
        verified_at: Some(NOW),
        signing_key: Some(vec![7; 32]),
        created_at: NOW,
        updated_at: NOW,
    };
    let reference = Item::new(device.home(), "Moi", Payload::Identity(IdentityRef { identity: id }), NOW);
    device
        .vault
        .transaction(|tx| {
            tx.put(&identity)?;
            tx.put(&KeyMaterial { id: key, identity: id, secret: SecretBytes::new(vec![1; 32]) })?;
            tx.put(&contact)?;
            tx.put(&reference)
        })
        .unwrap();
    let backup = device.back_up(BackupMode::Complete);

    let renewed = |id| {
        let mut identity = Identity { id, ..identity.clone() };
        identity.public_keys[0].bytes = vec![2; 32];
        identity
    };
    // Copies : pas de second exemplaire de la clé privée, dans un état périmé.
    let mut records = device.contents();
    records.identities = vec![renewed(id)];
    let copies = plan(&backup, records.clone(), Strategy::Copies);
    assert!(copies.identities.create.is_empty() && copies.keys.create.is_empty());

    // Fusion : pareil quand elle est en place sous un autre identifiant, et l'entrée la suit.
    // Le contact révoqué sous un autre identifiant et un autre paquet ne revient pas.
    let known = Id::random();
    records.identities = vec![renewed(known)];
    records.keys[0] = KeyMaterial { id: Id::random(), identity: known, ..records.keys[0].clone() };
    records.items.clear();
    let revoked = Contact {
        id: Id::random(),
        bundle: vec![2; 100],
        bundle_at: None,
        status: ContactStatus::Revoked,
        verified_at: None,
        ..contact
    };
    records.contacts = vec![revoked];
    let merged = plan(&backup, records.clone(), Strategy::Merge);
    assert!(merged.identities.create.is_empty() && merged.keys.create.is_empty());
    assert_eq!(merged.items.create[0].payload, Payload::Identity(IdentityRef { identity: known }));
    assert!(merged.contacts.create.is_empty() && merged.dangling.is_empty());

    // Une révocation connue de la sauvegarde vaut aussi pour le paquet renouvelé.
    let mut source = device.contents();
    source.identities[0].status = IdentityStatus::Revoked { at: later(1), reason: String::new() };
    let backup = device.back_up_contents(&source, BackupMode::Complete);
    records.identities = vec![renewed(id)];
    let merged = plan(&backup, records, Strategy::Merge);
    assert_eq!(merged.identities.replace[0].status, source.identities[0].status);
    assert_eq!(merged.identities.replace[0].public_keys, renewed(id).public_keys);
}
