//! La comparaison volontaire à une liste d'empreintes que l'utilisateur a téléchargée
//! lui-même, au format « Have I Been Pwned » : une ligne `SHA-1:nombre` par mot de passe.
//!
//! SHA-1 n'est là que parce que ces listes l'utilisent : il ne protège rien dans KeyForge.
//! Les empreintes des mots de passe ne vivent que le temps de la lecture.

use crate::passwords::password;
use crate::{GuardError, Result};
use keyforge_domain::{Id, Item};
use sha1::{Digest, Sha1};
use std::io::{BufRead, BufReader, Read};
use zeroize::Zeroizing;

/// La plus grande liste acceptée (128 Gio) : la liste complète en fait environ 40.
pub const MAX_LIST_BYTES: u64 = 128 * 1024 * 1024 * 1024;

/// Quarante chiffres hexadécimaux, `:`, vingt chiffres au plus, la fin de ligne : 64 suffit.
const MAX_LINE: u64 = 64;
/// La marque d'ordre des octets, que des éditeurs ajoutent en tête de fichier.
const BOM: &[u8] = b"\xef\xbb\xbf";

/// Un mot de passe qui figure dans la liste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exposure {
    /// L'entrée.
    pub item: Id,
    /// Combien de fois la liste dit l'avoir vu (1 si elle ne le dit pas).
    pub seen: u64,
}

/// Le résultat d'une comparaison.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeakCheck {
    /// Le nombre de mots de passe comparés.
    pub passwords: usize,
    /// Le nombre d'empreintes lues. À montrer : une liste partielle ne prouve rien pour ce
    /// qu'elle ne contient pas.
    pub hashes: u64,
    /// Les entrées dont le mot de passe est dans la liste, dans l'ordre des entrées.
    pub exposed: Vec<Exposure>,
}

/// Compare les mots de passe des entrées en usage à une liste d'empreintes SHA-1, triée ou
/// non. Rien n'est envoyé ni écrit.
///
/// La liste est lue au fil de l'eau : la mémoire ne dépend que du nombre d'entrées. Au-delà
/// de `max_bytes` (au plus [`MAX_LIST_BYTES`]), la lecture s'arrête avec
/// [`GuardError::TooLarge`]. Pour l'interrompre, il suffit que `list` rende une erreur.
pub fn check_leaks(items: &[Item], list: impl Read, max_bytes: u64) -> Result<LeakCheck> {
    let mut hashes: Vec<(Zeroizing<[u8; 20]>, usize)> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.is_active())
        .filter_map(|(index, item)| {
            Some((Zeroizing::new(Sha1::digest(password(item)?.as_bytes()).into()), index))
        })
        .collect();
    hashes.sort_unstable_by(|a, b| a.0.cmp(&b.0));

    let mut result = LeakCheck { passwords: hashes.len(), ..LeakCheck::default() };
    let mut found: Vec<(usize, u64)> = Vec::new();
    let mut reader = BufReader::with_capacity(64 * 1024, list);
    let mut left = max_bytes.min(MAX_LIST_BYTES);
    let mut number = 0u64;
    let mut line = Vec::with_capacity(MAX_LINE as usize);
    loop {
        line.clear();
        let read = (&mut reader)
            .take(MAX_LINE)
            .read_until(b'\n', &mut line)
            .map_err(|error| GuardError::Read(error.kind()))?;
        if read == 0 {
            break;
        }
        left = left.checked_sub(read as u64).ok_or(GuardError::TooLarge)?;
        number = number.saturating_add(1);
        let text = if number == 1 { line.strip_prefix(BOM).unwrap_or(&line) } else { &line };
        let text = text.trim_ascii();
        if text.is_empty() {
            continue;
        }
        let (hash, seen) = parse_line(text).ok_or(GuardError::InvalidLine(number))?;
        result.hashes = result.hashes.saturating_add(1);
        let start = hashes.partition_point(|(own, _)| **own < hash);
        for (_, index) in hashes.iter().skip(start).take_while(|(own, _)| **own == hash) {
            found.push((*index, seen));
        }
        // Une liste qui répète la même ligne ne doit pas faire grandir ce tableau.
        if found.len() > 2 * hashes.len() {
            merge(&mut found);
        }
    }
    if result.hashes == 0 {
        return Err(GuardError::Empty);
    }
    merge(&mut found);
    result.exposed = found
        .iter()
        .filter_map(|&(index, seen)| items.get(index).map(|item| Exposure { item: item.id, seen }))
        .collect();
    Ok(result)
}

/// Une seule ligne par entrée, avec le plus grand nombre annoncé.
fn merge(found: &mut Vec<(usize, u64)>) {
    found.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    found.dedup_by_key(|entry| entry.0);
}

fn parse_line(line: &[u8]) -> Option<([u8; 20], u64)> {
    let (digits, rest) = line.split_first_chunk::<40>()?;
    let mut hash = [0u8; 20];
    for (byte, pair) in hash.iter_mut().zip(digits.as_chunks::<2>().0) {
        for &digit in pair {
            let value = char::from(digit).to_digit(16).and_then(|v| u8::try_from(v).ok())?;
            *byte = *byte << 4 | value;
        }
    }
    let seen = match rest.split_first() {
        None => 1,
        Some((b':', count)) if count.iter().all(u8::is_ascii_digit) => {
            core::str::from_utf8(count).ok()?.parse().ok()?
        }
        Some(_) => return None,
    };
    Some((hash, seen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::Millis;
    use keyforge_testkit::{login, note};
    use proptest::prelude::*;
    use std::io;

    /// SHA-1 de « password », publié partout.
    const PASSWORD: &str = "5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8";
    const OTHER: &str = "000000005AD76BD555C1D6D771DE417A4B87E4B4";

    fn items(passwords: &[&str]) -> Vec<Item> {
        passwords.iter().map(|p| login(Id::random(), "x", "", p, "")).collect()
    }

    fn check(items: &[Item], list: &str) -> Result<LeakCheck> {
        check_leaks(items, list.as_bytes(), MAX_LIST_BYTES)
    }

    #[test]
    fn mots_de_passe_connus() {
        let mut items = items(&["password", "introuvable", "password", "password", ""]);
        items[3].trashed_at = Some(Millis(1));
        items.push(note(Id::random(), "x", "password"));
        let list = format!("\u{feff}{OTHER}:4\r\n\r\n{}:10434004\r\n", PASSWORD.to_lowercase());
        let found = |i: usize| Exposure { item: items[i].id, seen: 10_434_004 };
        let result = check(&items, &list).unwrap();
        assert_eq!(result, LeakCheck { passwords: 3, hashes: 2, exposed: vec![found(0), found(2)] });
    }

    #[test]
    fn formes_acceptees_et_refusees() {
        let items = items(&["password"]);
        assert_eq!(check(&items, PASSWORD).unwrap().exposed[0].seen, 1);
        assert_eq!(check(&items, OTHER).unwrap().exposed, []);
        assert_eq!(check(&items, ""), Err(GuardError::Empty));
        assert_eq!(check(&items, "\n\n"), Err(GuardError::Empty));
        for bad in [
            "bonjour",
            "8846F7EAEE8FB117AD06BDD830B7586C:12", // NTLM
            &format!("{PASSWORD}:"),
            &format!("{PASSWORD}:-1"),
            &format!("{PASSWORD}:+1"),
            &format!("{PASSWORD};1"),
            &format!("{PASSWORD}:99999999999999999999999"),
            &"A".repeat(10_000),
        ] {
            assert_eq!(check(&items, bad), Err(GuardError::InvalidLine(1)), "{bad}");
            let second = format!("{OTHER}:1\n{bad}\n");
            assert_eq!(check(&items, &second), Err(GuardError::InvalidLine(2)), "{bad}");
        }
    }

    #[test]
    fn lecture_bornee() {
        let items = items(&["password"]);
        let line = format!("{PASSWORD}:3\n");
        let endless = || io::Read::take(io::repeat(b'A'), u64::MAX);
        assert_eq!(check_leaks(&items, endless(), MAX_LIST_BYTES), Err(GuardError::InvalidLine(1)));
        let size = line.len() as u64;
        assert!(check_leaks(&items, line.as_bytes(), size).is_ok());
        assert_eq!(check_leaks(&items, line.as_bytes(), size - 1), Err(GuardError::TooLarge));
        // Une liste répétitive ne donne qu'une ligne par entrée.
        let result = check(&items, &format!("{PASSWORD}:9\n{}", line.repeat(1000))).unwrap();
        assert_eq!(result.exposed, [Exposure { item: items[0].id, seen: 9 }]);
        assert_eq!(result.hashes, 1001);
    }

    #[test]
    fn erreur_de_lecture() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("/chemin/secret"))
            }
        }
        let error = check_leaks(&items(&["password"]), Broken, MAX_LIST_BYTES).unwrap_err();
        assert_eq!(error, GuardError::Read(io::ErrorKind::Other));
        assert!(!error.to_string().contains("chemin"));
    }

    proptest! {
        #[test]
        fn octets_quelconques(data in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = check_leaks(&items(&["password"]), data.as_slice(), MAX_LIST_BYTES);
        }

        #[test]
        fn retrouve_ce_qui_y_est(passwords in proptest::collection::vec("[a-c]{1,2}", 1..20), listed in "[a-c]{1,2}") {
            let passwords: Vec<&str> = passwords.iter().map(String::as_str).collect();
            let items = items(&passwords);
            let hash: [u8; 20] = Sha1::digest(listed.as_bytes()).into();
            let list: String = hash.iter().map(|b| format!("{b:02X}")).collect();
            let expected: Vec<Id> =
                items.iter().filter(|i| password(i) == Some(listed.as_str())).map(|i| i.id).collect();
            let exposed: Vec<Id> = check(&items, &list).unwrap().exposed.iter().map(|e| e.item).collect();
            prop_assert_eq!(exposed, expected);
        }
    }
}
