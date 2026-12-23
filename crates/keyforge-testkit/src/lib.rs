//! Jeux de données, hasard déterministe et vecteurs pour les tests de KeyForge.
//! Ne fait jamais partie de l'application.

use keyforge_domain::{ApiSecret, Id, Item, Login, Millis, Payload, SecureNote};

/// Un générateur déterministe (celui de Brocolis) : **tests seulement**.
pub fn deterministic(seed: &str) -> brocolis_proto::hasard::Deterministic {
    brocolis_proto::hasard::Deterministic::new(seed.as_bytes())
}

/// Un instant fixe : le 1er janvier 2027 à minuit UTC.
pub const NOW: Millis = Millis(1_798_761_600_000);

/// Un identifiant de connexion.
pub fn login(vault: Id, title: &str, username: &str, password: &str, url: &str) -> Item {
    let payload = Payload::Login(Login {
        username: username.into(),
        password: password.into(),
        urls: if url.is_empty() { Vec::new() } else { vec![url.into()] },
        ..Login::default()
    });
    Item::new(vault, title, payload, NOW)
}

/// Une note.
pub fn note(vault: Id, title: &str, content: &str) -> Item {
    Item::new(vault, title, Payload::SecureNote(SecureNote { content: content.into() }), NOW)
}

/// Une clé d'API.
pub fn api_secret(vault: Id, name: &str, value: &str) -> Item {
    let payload =
        Payload::ApiSecret(ApiSecret { name: name.into(), value: value.into(), ..ApiSecret::default() });
    Item::new(vault, name, payload, NOW)
}
