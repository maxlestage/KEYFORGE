//! Des sessions jetables, sur un vrai dossier, pour les tests de tous les modules.

use crate::{Result, Session, SessionKeys, VaultDetails};
use keyforge_domain::{Id, Item, Millis, Payload};
use keyforge_testkit::NOW;
use tempfile::TempDir;

/// Un disque en mémoire qui tombe en panne sur commande.
#[path = "../../keyforge-storage/tests/common/mod.rs"]
pub(crate) mod disk;

/// Une session ouverte et le dossier qui disparaîtra avec elle.
pub(crate) struct TestSession {
    pub(crate) session: Session,
    pub(crate) keys: SessionKeys,
    pub(crate) dir: TempDir,
}

/// Une session neuve, créée à [`NOW`].
pub(crate) fn session() -> TestSession {
    let dir = tempfile::tempdir().unwrap();
    let keys = SessionKeys::generate();
    let session = Session::create(dir.path(), &keys, NOW).unwrap();
    TestSession { session, keys, dir }
}

impl TestSession {
    /// Ferme puis rouvre, comme au lancement suivant de l'app.
    pub(crate) fn reopen(self, now: Millis) -> Self {
        let TestSession { session, keys, dir } = self;
        let generation = session.close(now).unwrap();
        let session = Session::open(dir.path(), &keys, Some(generation), now).unwrap();
        TestSession { session, keys, dir }
    }

    /// Ferme et tente de rouvrir avec d'autres arguments.
    pub(crate) fn close(self) -> (TempDir, SessionKeys, u64) {
        let generation = self.session.close(NOW).unwrap();
        (self.dir, self.keys, generation)
    }

    /// Le premier coffre.
    pub(crate) fn home(&self) -> Id {
        self.session.vaults().unwrap()[0].id
    }

    /// Un coffre de plus.
    pub(crate) fn vault(&mut self, name: &str) -> Id {
        let details = VaultDetails { name: name.into(), ..VaultDetails::default() };
        self.session.create_vault(&details, NOW).unwrap()
    }

    /// Enregistre une entrée à [`NOW`] et rend son identifiant.
    pub(crate) fn save(&mut self, item: Item) -> Id {
        self.save_at(item, NOW)
    }

    /// Enregistre une entrée et rend son identifiant.
    pub(crate) fn save_at(&mut self, item: Item, now: Millis) -> Id {
        let id = item.id;
        self.session.save_item(item, now).unwrap();
        id
    }
}

/// `NOW` plus tant de millisecondes.
pub(crate) fn later(milliseconds: u64) -> Millis {
    Millis(NOW.0 + milliseconds)
}

/// Le mot de passe d'un identifiant.
pub(crate) fn password(item: &Item) -> &str {
    match &item.payload {
        Payload::Login(login) => login.password.expose(),
        _ => panic!("pas un identifiant"),
    }
}

/// La même entrée, avec un autre mot de passe.
pub(crate) fn with_password(mut item: Item, password: &str) -> Item {
    match &mut item.payload {
        Payload::Login(login) => login.password = password.into(),
        _ => panic!("pas un identifiant"),
    }
    item
}

/// Le code d'une erreur attendue.
pub(crate) fn code<T: core::fmt::Debug>(result: Result<T>) -> crate::ErrorCode {
    result.unwrap_err().code
}
