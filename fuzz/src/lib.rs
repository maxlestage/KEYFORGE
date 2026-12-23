//! Ce que les cibles et le générateur de graines partagent : une clé, une phrase, des
//! enregistrements d'exemple. Tout est public et FACTICE.

use keyforge_crypto::{Context, SymmetricKey, hex, sha256, stream};
use keyforge_domain::{Id, Item, Millis};

/// L'heure de tous les essais.
pub const NOW: Millis = keyforge_testkit::NOW;

/// La phrase des sauvegardes et des clés SSH chiffrées.
pub const PHRASE: &str = "phrase de test";

/// Le coffre des graines.
pub const VAULT: Id = Id::from_bytes([7; 16]);

/// Les sections d'une sauvegarde `.keyforge` que l'entrée fournit, dans l'ordre.
pub const SECTIONS: [&str; 9] =
    ["vaults", "items", "revisions", "identities", "keys", "contacts", "projects", "settings", "files"];

/// La clé des vecteurs de KeyForge 1 (`vectors/legacy/secrets.json`), qui sert à tout ici.
pub fn key() -> SymmetricKey {
    SymmetricKey::from_slice(&[
        0x51, 0xb9, 0x21, 0xdf, 0x72, 0x9a, 0x70, 0xe4, 0x63, 0x56, 0x03, 0xf1, 0x00, 0x3c, 0xc9, 0xd9, 0xad,
        0x23, 0x42, 0x7c, 0x09, 0x14, 0x0f, 0xac, 0x06, 0x89, 0x69, 0xda, 0x81, 0xe4, 0xba, 0xd4,
    ])
    .unwrap()
}

/// Sépare le premier octet, qui choisit le chemin exploré, du reste de l'entrée. Le chemin 0
/// est « 0 », pour que les graines restent lisibles.
pub fn mode(data: &[u8], modes: u8) -> Option<(u8, &[u8])> {
    data.split_first().map(|(first, rest)| (first.wrapping_sub(b'0') % modes, rest))
}

/// Un identifiant de connexion, dans [`VAULT`], d'identifiant fixe.
pub fn login(id: u8, title: &str, username: &str, password: &str, url: &str) -> Item {
    let mut item = keyforge_testkit::login(VAULT, title, username, password, url);
    item.id = Id::from_bytes([id; 16]);
    item
}

/// Un fichier `.keyforge` dont le flux, bien chiffré, contient `clear` : ce que ferait
/// quelqu'un qui connaît la phrase. `header` : tout ce qui précède le flux.
pub fn seal_backup(header: &[u8], key: &SymmetricKey, clear: &[u8]) -> Vec<u8> {
    let context = Context::new("backup").with(&sha256(header));
    [header, &stream::seal_all(key, &context, clear).unwrap()].concat()
}

/// Une section du clair d'une sauvegarde : `nom (u8 longueur ‖ UTF-8) ‖ longueur ‖ octets`.
pub fn section(name: &str, data: &[u8]) -> Vec<u8> {
    [&[name.len() as u8], name.as_bytes(), &(data.len() as u64).to_be_bytes(), data].concat()
}

/// Le clair d'une sauvegarde faite de ces sections JSON et de ces fichiers, sous un manifeste
/// qui dit juste : sans cela, une empreinte fausse arrêterait la lecture avant le décodage.
/// `None` si une section n'est pas du JSON.
pub fn backup_clear(mode: &str, sections: &[&[u8]], files: &[&[u8]]) -> Option<Vec<u8>> {
    use serde_json::{Value, json};
    let mut digests = Vec::new();
    let mut body = Vec::new();
    let mut add = |name: &str, count: usize, data: &[u8]| {
        digests.push(json!({"name": name, "count": count, "sha256": hex(&sha256(data))}));
        body.extend(section(name, data));
    };
    let mut attached = Vec::new();
    for (index, name) in SECTIONS.iter().enumerate() {
        let empty: &[u8] = if *name == "settings" { b"{}" } else { b"[]" };
        let data = sections.get(index).copied().unwrap_or(empty);
        let mut value: Value = serde_json::from_slice(data).ok()?;
        let count = value.as_array().map_or_else(|| value.as_object().map_or(0, |o| o.len()), Vec::len);
        if *name != "files" {
            add(name, count, data);
            continue;
        }
        // La taille et l'empreinte d'un fichier joint suivent son contenu.
        for (index, entry) in value.as_array_mut().into_iter().flatten().enumerate() {
            let content = files.get(index).copied().unwrap_or_default();
            entry.as_object_mut()?.insert("size".into(), content.len().into());
            entry.as_object_mut()?.insert("sha256".into(), hex(&sha256(content)).into());
            let id = Id::parse(entry.get("id")?.as_str()?)?;
            attached.push((format!("file/{id}"), content));
        }
        add(name, count, &serde_json::to_vec(&value).ok()?);
    }
    for (name, content) in attached {
        add(&name, 1, content);
    }
    let manifest = json!({
        "id": VAULT, "created_at": NOW, "mode": mode, "schema": 1, "sections": digests,
    });
    let manifest = section("manifest", &serde_json::to_vec(&manifest).ok()?);
    Some([manifest, body, section("end", b"")].concat())
}
