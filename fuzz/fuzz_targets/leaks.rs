//! Une liste d'empreintes téléchargée par l'utilisateur, et l'analyse d'un mot de passe
//! quelconque.
#![no_main]

use keyforge_domain::Item;
use keyforge_fuzz::{NOW, login, mode};
use keyforge_generator::analyze;
use keyforge_guard::{audit, check_leaks};
use libfuzzer_sys::fuzz_target;
use std::io::Read;
use std::sync::LazyLock;

static ITEMS: LazyLock<Vec<Item>> = LazyLock::new(|| {
    vec![
        login(1, "A", "ada", "password", ""),
        login(2, "B", "ada", "password", ""),
        login(3, "C", "ada", "azerty", ""),
        login(4, "D", "ada", "", ""),
    ]
});

/// Rend quelques octets à la fois, comme un disque ou un tube peut le faire.
struct Slow<'a>(&'a [u8], usize);

impl Read for Slow<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let room = self.1.min(buffer.len());
        self.0.read(&mut buffer[..room])
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 17) else { return };
    if mode > 0 {
        let whole = check_leaks(&ITEMS, data, u64::MAX);
        assert_eq!(check_leaks(&ITEMS, Slow(data, mode.into()), u64::MAX), whole);
        let _ = check_leaks(&ITEMS, data, u64::from(mode) * 16);
        if let Ok(result) = whole {
            assert_eq!(result.passwords, 3);
            assert!(result.exposed.len() <= 3);
        }
    } else if let Ok(text) = core::str::from_utf8(data) {
        assert!(analyze(text).bits.is_finite());
        let items: Vec<Item> = text.split('\n').take(32).map(|p| login(1, "A", "", p, "")).collect();
        audit(&items, &[], &[], &[], NOW, |password| analyze(password).bits, |_| Vec::new());
    }
});
