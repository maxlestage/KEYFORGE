//! La synchronisation : ce que le trousseau iCloud rend, et l'état que la base en garde.
#![no_main]

#[path = "../../crates/keyforge-sync/tests/common/mod.rs"]
mod device;

use device::{Device, Keychain};
use keyforge_crypto::{Context, SymmetricKey};
use keyforge_domain::{Id, Settings, Vault};
use keyforge_fuzz::{NOW, VAULT, key, login, mode};
use keyforge_sync::{SyncKey, SyncState};
use libfuzzer_sys::fuzz_target;
use std::sync::LazyLock;

/// La clé de synchronisation, et celle de ses sceaux.
static KEYS: LazyLock<(SyncKey, SymmetricKey)> = LazyLock::new(|| {
    let seals = key().derive(&Context::new("sync").with(b"seal")).unwrap();
    (SyncKey::from_bytes(key().expose()).unwrap(), seals)
});

fuzz_target!(|data: &[u8]| {
    match mode(data, 3) {
        Some((0, data)) => raw(data),
        Some((1, data)) => authentic(data),
        Some((_, data)) => state(data),
        None => {}
    }
});

/// Un appareil avec un coffre et une entrée.
fn device() -> Device {
    let mut device = Device::default();
    device.vaults.insert(VAULT, Vault { id: VAULT, ..Vault::new("Coffre", NOW) });
    let bank = login(1, "Banque", "ada", "un", "https://banque.example");
    device.items.insert(bank.id, bank);
    device
}

/// Des octets que KeyForge n'a pas scellés, sous le bon nom et sous un autre.
fn raw(data: &[u8]) {
    let mut device = device();
    let name = KEYS.0.element_name(Id::from_bytes([1; 16])).unwrap();
    device.keychain = Keychain::from([(name.clone(), data.to_vec()), ("autre".into(), data.to_vec())]);
    let before = device.clone();
    let plan = device.plan(&KEYS.0, NOW);
    assert_eq!(plan.ignored.len(), 2);
    assert!(plan.is_local_noop() && plan.unpublish.is_empty());
    // Un élément illisible n'est ni effacé, ni remplacé.
    assert!(plan.publish.iter().all(|element| element.name != name));
    assert_eq!(device.keychain, before.keychain);
}

/// Un élément **bien** scellé par ligne, `{"at": …, "body": {type: …}}` : ce que publierait un autre
/// appareil du compte, fautif ou hostile.
fn authentic(data: &[u8]) {
    let mut keychain = Keychain::new();
    for line in data.split(|byte| *byte == b'\n').take(16) {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
        let Some(id) = value.get("body").and_then(identifier) else { continue };
        let name = KEYS.0.element_name(id).unwrap();
        let context = Context::new("sync-element").with(&[1]).with(name.as_bytes());
        let mut clear = (line.len() as u32).to_be_bytes().to_vec();
        clear.extend(line);
        clear.resize(clear.len().max(1024).next_power_of_two(), 0);
        let sealed = keyforge_crypto::seal(&KEYS.1, &context, &clear).unwrap();
        let number = key().derive(&Context::new("sync").with(b"key-id")).unwrap();
        keychain.insert(name, [&[1], &number.expose()[..8], &sealed].concat());
    }
    let (mut one, mut two) = (device(), Device::new(NOW));
    one.keychain = keychain;
    settle(&mut one);
    // Un second appareil qui lit le même trousseau arrive au même contenu.
    two.keychain = one.keychain.clone();
    settle(&mut two);
    one.keychain = two.keychain.clone();
    settle(&mut one);
    assert_eq!(one.keychain, two.keychain);
    // Sauf ce que l'un des deux a écarté : une entrée dont le coffre ne se lit pas, par exemple.
    let mut ignored = one.plan(&KEYS.0, NOW).ignored;
    ignored.extend(two.plan(&KEYS.0, NOW).ignored);
    for device in [&mut one, &mut two] {
        device.items.retain(|id, _| ignored.iter().all(|ignored| ignored.id != Some(*id)));
    }
    assert_eq!(one.items, two.items);
}

/// L'enregistrement dont parle un contenu : c'est lui qui donne son nom à l'élément.
fn identifier(body: &serde_json::Value) -> Option<Id> {
    let (kind, content) = body.as_object()?.iter().next()?;
    let id = match kind.as_str() {
        "settings" => return Some(Settings::ID),
        "vault" => content.get("vault")?.get("id")?,
        _ => content.get("id")?,
    };
    Id::parse(id.as_str()?)
}

/// Fusionne jusqu'au repos : une fusion refaite ne change rien, et l'état se relit.
fn settle(device: &mut Device) {
    for _ in 0..4 {
        let plan = device.sync(&KEYS.0, NOW);
        reread(&device.state);
        if plan.is_local_noop() && plan.is_remote_noop() {
            return;
        }
    }
    panic!("la fusion ne se repose pas");
}

fn reread(state: &SyncState) {
    let parts = state.to_parts().unwrap();
    assert_eq!(&SyncState::from_parts(parts.values().map(|part| part.as_slice())).unwrap(), state);
}

/// Un morceau de l'état par ligne, tel que la base le rendrait.
fn state(data: &[u8]) {
    let _ = SyncState::from_bytes(data);
    let Ok(state) = SyncState::from_parts(data.split(|byte| *byte == b'\n').take(8)) else { return };
    reread(&state);
    let mut device = device();
    device.state = state;
    let plan = device.plan(&KEYS.0, NOW);
    reread(&plan.state);
    let bank = device.items.values().next().unwrap().clone();
    device.state.delete_item(&bank, NOW);
    assert!(device.state.deleted_at(bank.id).is_some());
    device.state.restored([bank.id], NOW);
    device.state.deleted_in_keyforge_1(bank.id, NOW);
    reread(&device.state);
}
