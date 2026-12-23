//! Les données de KeyForge 1 : coffre scellé ou en clair, sauvegarde texte, identité.
#![no_main]

use keyforge_crypto::brocolis::{Cost, protect_key, protected_key_cost, seal_text};
use keyforge_domain::SecretBytes;
use keyforge_formats::{Target, VaultV1, decode_vault_v1, encode_backup_v1, is_backup_v1, open_backup_v1};
use keyforge_fuzz::{NOW, PHRASE, VAULT, key, mode};
use keyforge_identity::legacy::import_device;
use libfuzzer_sys::fuzz_target;
use std::sync::LazyLock;

static PROTECTED: LazyLock<String> = LazyLock::new(|| protect_key(&key(), PHRASE, Cost::Minimum).unwrap());

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 5) else { return };
    let text = core::str::from_utf8(data);
    match (mode, text) {
        (0, _) => {
            if let Ok(vault) = decode_vault_v1(data, Some(&key())) {
                check(vault);
            }
        }
        // Le même contenu, bien scellé : dans un coffre, puis dans une sauvegarde.
        (1, Ok(text)) => {
            let Ok(sealed) = seal_text(&key(), text) else { return };
            if let Ok(vault) = decode_vault_v1(sealed.as_bytes(), Some(&key())) {
                check(vault);
            }
        }
        (2, Ok(text)) => {
            let Ok(sealed) = seal_text(&key(), text) else { return };
            if let Ok(vault) = open_backup_v1(&format!("{} {sealed}", *PROTECTED), PHRASE) {
                check(vault);
            }
        }
        (3, Ok(text)) => {
            is_backup_v1(text);
            // Le coût d'une clé v2 se lit d'abord, comme le fait `keyforge-core` ; celui d'une
            // clé v1 (600 000 tours de PBKDF2) est trop lent pour chercher.
            let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            if let Ok((memory, passes)) = protected_key_cost(&compact)
                && memory <= 256 * 1024
                && passes <= 8
                && let Ok(vault) = open_backup_v1(text, PHRASE)
            {
                check(vault);
            }
        }
        (4, _) => {
            if let Ok(import) = import_device(&SecretBytes::from(data), "Téléphone", NOW) {
                keyforge_identity::brocolis::open(&import.new.identity, &import.new.material).unwrap();
            }
        }
        _ => {}
    }
});

fn check(vault: VaultV1) {
    let expected = vault.items.len() + vault.unknown.len();
    let Ok(import) = vault.into_import(&Target { vault: VAULT, now: NOW }) else { return };
    assert_eq!(import.report.read, expected);
    assert_eq!(import.items.len() + import.report.ignored.len(), expected);
    for item in &import.items {
        item.validate().unwrap();
    }
    // Les anciennes apps relisent ce que KeyForge leur écrit.
    if let Ok(backup) = encode_backup_v1(&import.items, PHRASE, Cost::Minimum, NOW) {
        assert_eq!(open_backup_v1(&backup.text, PHRASE).unwrap().items.len(), import.items.len());
    }
}
