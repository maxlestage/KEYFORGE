//! Ce qui sort du disque avant d'être authentifié : sceaux, clés enveloppées, flux de
//! fichiers, textes scellés et clés protégées de Brocolis.
#![no_main]

use keyforge_crypto::{Context, brocolis, open, seal, stream, unwrap_key};
use keyforge_files::stream::OpenReader;
use keyforge_fuzz::{PHRASE, key, mode};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((mode, data)) = mode(data, 5) else { return };
    let (key, context) = (key(), Context::new("fuzz"));
    match mode {
        // Des octets quelconques, sous la bonne clé.
        0 => {
            if let Ok(plain) = open(&key, &context, data) {
                let again = seal(&key, &context, &plain).unwrap();
                assert_eq!(open(&key, &context, &again).unwrap(), plain);
            }
            let _ = unwrap_key(&key, &context, data);
        }
        1 => {
            let whole = stream::open_all(&key, &context, data);
            // Les deux lecteurs d'un même flux disent la même chose.
            assert_eq!(whole.ok().map(|z| z.to_vec()), read_stream(&key, &context, data));
        }
        // Un clair quelconque, dont un octet du chiffré est changé, puis dont la fin manque.
        2 => {
            let Some((&[at, flip], plain)) = data.split_first_chunk::<2>() else { return };
            for (sealed, opens) in [
                (seal(&key, &context, plain).unwrap(), open as fn(&_, &_, &[u8]) -> _),
                (stream::seal_all(&key, &context, plain).unwrap(), stream::open_all),
            ] {
                assert_eq!(opens(&key, &context, &sealed).unwrap().as_slice(), plain);
                let at = usize::from(at) * sealed.len() / 256;
                assert!(opens(&key, &context, &sealed[..at]).is_err());
                let mut altered = sealed;
                altered[at] ^= flip.max(1);
                assert!(opens(&key, &context, &altered).is_err());
            }
        }
        // Un clair authentique mais mal rempli.
        3 => {
            if let Ok(plain) = brocolis_proto::remplissage::unpad(data) {
                // Brocolis tolère des blocs nuls en trop, pas autre chose.
                let (padded, rest) = data.split_at(brocolis_proto::remplissage::pad(plain).len());
                assert_eq!(brocolis_proto::remplissage::pad(plain).as_slice(), padded);
                assert!(rest.iter().all(|byte| *byte == 0));
            }
        }
        _ => {
            let Ok(text) = core::str::from_utf8(data) else { return };
            let _ = brocolis::open_text(&key, text);
            let _ = brocolis::open_legacy_text(&key, text);
            // Le coût est toujours lu, et borné, avant de calculer (la v1 est trop lente ici).
            if let Ok((memory, passes)) = brocolis::protected_key_cost(text)
                && memory <= 256 * 1024
                && passes <= 8
            {
                let _ = brocolis::unprotect_key(text, PHRASE);
            }
        }
    }
});

fn read_stream(key: &keyforge_crypto::SymmetricKey, context: &Context, data: &[u8]) -> Option<Vec<u8>> {
    let mut reader = OpenReader::new(data, key, context).ok()?;
    let mut out = Vec::new();
    while let Some(chunk) = reader.next_chunk().ok()? {
        out.extend_from_slice(&chunk);
    }
    assert!(reader.is_finished());
    Some(out)
}
