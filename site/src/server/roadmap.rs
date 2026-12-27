//! La feuille de route : ce que la page « Feuille de route » affiche, et rien d'autre.
//!
//! **Pour la mettre à jour, changez une ligne** : le champ `state` d'une entrée de
//! [`ROADMAP`], ou `done` d'une étape de [`STEPS`]. L'entrée change d'elle-même de rubrique,
//! dans les deux langues.
//!
//! - [`State::Available`] : dans la version que TestFlight distribue aujourd'hui, pas
//!   seulement dans le dépôt ;
//! - [`State::InProgress`] : quelqu'un y travaille, ce n'est pas encore dans TestFlight ;
//! - [`State::Planned`] : prévu, pas encore dans TestFlight, même si le code existe déjà.
//!
//! Une rubrique sans aucune ligne ne s'affiche pas, et son état quitte la légende.
//!
//! Ni année, ni mois, ni échéance dans ces textes : la page dit qu'elle n'en donne pas, et un
//! test le vérifie. Les textes sont écrits en français puis en anglais.

use crate::i18n::Lang;

/// Un texte en français, puis en anglais.
pub type Text = (&'static str, &'static str);

/// L'état d'une entrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Available,
    InProgress,
    Planned,
}

impl State {
    pub const ALL: [State; 3] = [State::Available, State::InProgress, State::Planned];

    /// Le nom de l'état dans le HTML (`data-state`, classe CSS, ancre de la rubrique).
    pub fn code(self) -> &'static str {
        match self {
            State::Available => "available",
            State::InProgress => "progress",
            State::Planned => "planned",
        }
    }

    /// Une forme par état : il se lit sans la couleur.
    pub fn icon(self) -> &'static str {
        match self {
            State::Available => "state-full",
            State::InProgress => "state-half",
            State::Planned => "state-empty",
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            State::Available => lang.t("Disponible en test", "Available for testing"),
            State::InProgress => lang.t("En cours", "In progress"),
            State::Planned => lang.t("Prévu", "Planned"),
        }
    }

    /// Ce que l'état veut dire, pour la légende.
    pub fn meaning(self, lang: Lang) -> &'static str {
        match self {
            State::Available => lang.t(
                "Dans la version de test actuelle, distribuée par TestFlight.",
                "In the current test version, distributed through TestFlight.",
            ),
            State::InProgress => lang.t(
                "Le travail a commencé, mais ce n'est pas encore dans la version de test.",
                "Work has started, but it is not in the test version yet.",
            ),
            State::Planned => lang.t(
                "C'est prévu, mais ce n'est pas encore dans la version de test.",
                "It is planned, but it is not in the test version yet.",
            ),
        }
    }
}

impl State {
    /// Vrai si une ligne au moins porte cet état.
    pub fn is_used(self) -> bool {
        ROADMAP.iter().any(|e| e.state == self)
    }
}

/// Une ligne de la feuille de route.
pub struct Entry {
    /// L'ancre de la ligne, unique et la même dans les deux langues.
    pub id: &'static str,
    /// Le seul champ à changer quand le travail avance.
    pub state: State,
    pub icon: &'static str,
    pub title: Text,
    pub text: Text,
}

/// Une étape avant la sortie sur l'App Store.
pub struct Step {
    pub id: &'static str,
    /// `true` seulement quand l'étape est terminée.
    pub done: bool,
    pub icon: &'static str,
    pub title: Text,
    pub text: Text,
}

/// Les entrées, dans l'ordre où la page les montre à l'intérieur de chaque rubrique.
pub const ROADMAP: &[Entry] = &[
    // ----- Forger, garder, remplir, partager --------------------------------------------
    Entry {
        id: "generator",
        state: State::Available,
        icon: "dice",
        title: ("Générateur et charabia", "Generator and gibberish"),
        text: (
            "Mots de passe, phrases de passe, codes PIN et un mode charabia, avec ses lettres accentuées et ses symboles. L'app mesure aussi la robustesse d'un mot de passe que vous avez déjà.",
            "Passwords, passphrases, PIN codes and a gibberish mode, with accented letters and symbols. The app also measures the strength of a password you already have.",
        ),
    },
    Entry {
        id: "vault",
        state: State::Available,
        icon: "vault",
        title: ("Un coffre chiffré", "An encrypted vault"),
        text: (
            "Vos identifiants et vos notes sont chiffrés sur l'appareil et s'ouvrent avec Face ID, Touch ID ou le code.",
            "Your logins and notes are encrypted on the device and open with Face ID, Touch ID or the passcode.",
        ),
    },
    Entry {
        id: "autofill",
        state: State::Available,
        icon: "faceid",
        title: ("Remplissage automatique", "AutoFill"),
        text: (
            "KeyForge remplit vos identifiants dans Safari et dans les apps, au-dessus du clavier. Sur iOS 26.2 et plus récent, il peut aussi enregistrer les nouveaux.",
            "KeyForge fills in your logins in Safari and in apps, above the keyboard. On iOS 26.2 and later, it can also save new ones.",
        ),
    },
    Entry {
        id: "codes",
        state: State::Available,
        icon: "hash",
        title: ("Codes de validation", "Verification codes"),
        text: (
            "Les codes à usage unique de vos comptes, ajoutés par QR code et calculés sur l'appareil.",
            "The one-time codes of your accounts, added by QR code and computed on the device.",
        ),
    },
    Entry {
        id: "backup",
        state: State::Available,
        icon: "file",
        title: ("Sauvegarde chiffrée", "Encrypted backup"),
        text: (
            "Tout le coffre dans un fichier protégé par votre phrase de passe, à ranger où vous voulez.",
            "The whole vault in a file protected by your passphrase, to keep wherever you like.",
        ),
    },
    Entry {
        id: "sharing",
        state: State::Available,
        icon: "shield",
        title: ("Partage post-quantique", "Post-quantum sharing"),
        text: (
            "Envoyez un secret que seul l'appareil de son destinataire peut ouvrir, par le canal de votre choix.",
            "Send a secret that only its recipient's device can open, through any channel you like.",
        ),
    },
    Entry {
        id: "passwords-app",
        state: State::Available,
        icon: "key",
        title: (
            "Transfert vers Mots de passe",
            "Transfer to the Passwords app",
        ),
        text: (
            "Sur iOS 26 et plus récent, copiez vos identifiants et leurs mots de passe vers l'app Mots de passe d'Apple ou un autre gestionnaire. Les notes et les codes de validation restent dans KeyForge.",
            "On iOS 26 and later, copy your usernames and passwords to Apple's Passwords app or to another manager. Notes and verification codes stay in KeyForge.",
        ),
    },
    Entry {
        id: "icloud",
        state: State::Available,
        icon: "refresh",
        title: ("Synchronisation iCloud, en option", "iCloud sync, optional"),
        text: (
            "Coupée par défaut. Si vous l'activez, le coffre passe d'un appareil à l'autre par votre trousseau iCloud, chiffré de bout en bout par Apple.",
            "Off by default. If you turn it on, the vault goes from one device to another through your iCloud Keychain, end-to-end encrypted by Apple.",
        ),
    },
    // ----- Le nouveau cœur -------------------------------------------------------------
    Entry {
        id: "rust-core",
        state: State::Available,
        icon: "anvil",
        title: (
            "Un nouveau cœur, écrit en Rust",
            "A new core, written in Rust",
        ),
        text: (
            "Le coffre est une base chiffrée où chaque entrée est scellée à part, titre et site compris.",
            "The vault is an encrypted database where each entry is sealed on its own, title and site included.",
        ),
    },
    Entry {
        id: "secure-enclave",
        state: State::Available,
        icon: "lock",
        title: (
            "La Secure Enclave, même avec iCloud",
            "The Secure Enclave, even with iCloud",
        ),
        text: (
            "Dans KeyForge 1, activer iCloud retirait la clé du coffre de la Secure Enclave. Avec le nouveau cœur et le verrouillage biométrique, la clé du coffre de l'appareil y reste, et la copie iCloud a sa propre clé, dans votre trousseau iCloud.",
            "In KeyForge 1, turning iCloud on took the vault's key out of the Secure Enclave. With the new core and the biometric lock, the key of the device's vault stays there, and the iCloud copy has its own key, in your iCloud Keychain.",
        ),
    },
    Entry {
        id: "migration",
        state: State::Available,
        icon: "layers",
        title: (
            "La reprise de votre coffre, sans perte",
            "Your current vault, carried over without loss",
        ),
        text: (
            "Tout est copié, puis relu et comparé. L'ancien coffre est gardé tant que le nouveau ne s'est pas rouvert avec succès.",
            "Everything is copied, then read back and compared. The old vault is kept until the new one has reopened successfully.",
        ),
    },
    Entry {
        id: "entry-sync",
        state: State::Available,
        icon: "refresh",
        title: (
            "Une synchronisation entrée par entrée",
            "Sync, entry by entry",
        ),
        text: (
            "Chaque entrée voyage séparément, au lieu d'un seul bloc\u{a0}: deux appareils qui modifient deux entrées différentes ne se gênent plus. iCloud reste une option, coupée par défaut.",
            "Each entry travels separately, instead of one single block: two devices changing two different entries no longer get in each other's way. iCloud stays an option, off by default.",
        ),
    },
    Entry {
        id: "appearance",
        state: State::Available,
        icon: "sun",
        title: (
            "Un mode clair, en plus du sombre",
            "A light mode, besides the dark one",
        ),
        text: (
            "L'app suit l'apparence de l'appareil, ou celle que vous choisissez dans ses réglages.",
            "The app follows the device's appearance, or the one you choose in its settings.",
        ),
    },
    Entry {
        id: "ipad",
        state: State::Available,
        icon: "phone",
        title: ("Une vraie place sur iPad", "A proper home on iPad"),
        text: (
            "Une barre latérale où chaque outil a sa place, et des écrans qui profitent de toute la largeur, avec la liste et la fiche côte à côte.",
            "A sidebar where every tool has its place, and screens that use the full width, with the list and the entry side by side.",
        ),
    },
    // ----- Les modules ------------------------------------------------------------------
    Entry {
        id: "vaults",
        state: State::Available,
        icon: "vault",
        title: ("Plusieurs coffres", "Several vaults"),
        text: (
            "Séparez le personnel du travail, classez avec des étiquettes, revenez à une version précédente et retrouvez dans la corbeille ce que vous avez supprimé.",
            "Keep personal and work apart, sort with tags, go back to an earlier version and find what you deleted in the trash.",
        ),
    },
    Entry {
        id: "documents",
        state: State::Available,
        icon: "file",
        title: ("Documents chiffrés", "Encrypted documents"),
        text: (
            "Gardez la photo de votre passeport ou un contrat dans le coffre, chiffrés comme vos mots de passe.",
            "Keep a photo of your passport or a contract in the vault, encrypted like your passwords.",
        ),
    },
    Entry {
        id: "passkeys",
        state: State::Available,
        icon: "fingerprint",
        title: ("Passkeys", "Passkeys"),
        text: (
            "Connectez-vous sans mot de passe aux sites qui le permettent, avec une passkey gardée dans KeyForge.",
            "Sign in without a password on sites that allow it, with a passkey kept in KeyForge.",
        ),
    },
    Entry {
        id: "recovery-codes",
        state: State::Available,
        icon: "clipboard",
        title: ("Codes de secours", "Recovery codes"),
        text: (
            "Rangez les codes de secours d'un compte avec son mot de passe et cochez ceux que vous avez utilisés.",
            "Store an account's recovery codes with its password and tick off the ones you have used.",
        ),
    },
    Entry {
        id: "identities",
        state: State::Available,
        icon: "key",
        title: ("Identités", "Identities"),
        text: (
            "Créez vos clés SSH, vos clés de signature et vos identités Brocolis 🥦, puis renouvelez-les ou révoquez-les au même endroit.",
            "Create your SSH keys, signing keys and Brocolis 🥦 identities, then renew or revoke them in the same place.",
        ),
    },
    Entry {
        id: "contacts",
        state: State::Available,
        icon: "shield",
        title: (
            "Partage avec des contacts vérifiés",
            "Sharing with verified contacts",
        ),
        text: (
            "Enregistrez vos contacts, vérifiez leur empreinte, puis envoyez-leur un texte, une entrée du coffre ou un fichier.",
            "Save your contacts, check their fingerprint, then send them a text, a vault entry or a file.",
        ),
    },
    Entry {
        id: "checkup",
        state: State::Available,
        icon: "gauge",
        title: ("Bilan de sécurité", "Security checkup"),
        text: (
            "Un score qui explique chaque point perdu, comme un mot de passe faible ou réutilisé, et vous mène à l'entrée à corriger.",
            "A score that explains every lost point, such as a weak or reused password, and takes you to the entry to fix.",
        ),
    },
    Entry {
        id: "developer",
        state: State::Available,
        icon: "hash",
        title: ("Espace développeur", "Developer space"),
        text: (
            "Rangez les secrets de vos projets, importez et exportez vos fichiers .env, et voyez quelles clés sont à renouveler.",
            "Store your projects' secrets, import and export your .env files, and see which keys are due for renewal.",
        ),
    },
    Entry {
        id: "chosen-backups",
        state: State::Available,
        icon: "download",
        title: (
            "Sauvegardes choisies et vérifiées",
            "Chosen and verified backups",
        ),
        text: (
            "Choisissez ce que vous sauvegardez, vérifiez qu'une sauvegarde se relit bien et regardez son contenu avant de restaurer.",
            "Choose what you back up, check that a backup reads back properly and preview its content before restoring.",
        ),
    },
    Entry {
        id: "second-chance",
        state: State::Available,
        icon: "refresh",
        title: (
            "Retrouver ce qu'on croyait perdu",
            "Getting back what seemed lost",
        ),
        text: (
            "Un coffre remplacé reste de côté, et vous pouvez y revenir. Après une réinstallation sur le même appareil, KeyForge propose de reprendre les identifiants que le remplissage automatique y gardait.",
            "A replaced vault is set aside, and you can go back to it. After reinstalling on the same device, KeyForge offers to bring back the logins AutoFill kept there.",
        ),
    },
    Entry {
        id: "imports",
        state: State::Available,
        icon: "layers",
        title: (
            "Import d'autres gestionnaires",
            "Import from other managers",
        ),
        text: (
            "Reprenez vos mots de passe depuis Mots de passe d'Apple, Chrome, Firefox, Bitwarden ou 1Password.",
            "Bring your passwords over from Apple's Passwords app, Chrome, Firefox, Bitwarden or 1Password.",
        ),
    },
    Entry {
        id: "privacy-levels",
        state: State::Available,
        icon: "eyeoff",
        title: ("Niveaux de confidentialité", "Privacy levels"),
        text: (
            "Choisissez l'un des trois niveaux prêts à l'emploi pour régler d'un coup le verrouillage, le presse-papiers et le masquage.",
            "Pick one of three ready-made levels to set locking, the clipboard and masking all at once.",
        ),
    },
    Entry {
        id: "dashboard",
        state: State::Available,
        icon: "sparkles",
        title: ("Tableau de bord", "Dashboard"),
        text: (
            "Voyez dès l'accueil votre score, l'état de vos sauvegardes et la première chose à corriger.",
            "See your score, the state of your backups and the first thing to fix, right from the home screen.",
        ),
    },
    Entry {
        id: "own-settings",
        state: State::Available,
        icon: "dice",
        title: ("Vos propres réglages", "Your own settings"),
        text: (
            "Gardez vos réglages du générateur sous un nom, et partez d'un modèle tout prêt pour une pièce d'identité, des coordonnées ou un compte bancaire.",
            "Keep your generator settings under a name, and start from a ready-made template for an ID document, contact details or a bank account.",
        ),
    },
    Entry {
        id: "reminders",
        state: State::Available,
        icon: "sparkles",
        title: ("Rappels d'échéance", "Expiry reminders"),
        text: (
            "Une notification quand un secret, une carte ou une clé arrive à échéance, sans jamais le nommer. Coupée par défaut.",
            "A notification when a secret, a card or a key is about to expire, without ever naming it. Off by default.",
        ),
    },
    Entry {
        id: "keyboards",
        state: State::Available,
        icon: "eyeoff",
        title: ("Claviers tiers refusés", "Third-party keyboards refused"),
        text: (
            "Dans KeyForge, seul le clavier d'iOS s'affiche\u{a0}: un clavier ajouté ne peut pas lire ce que vous tapez. Vous pouvez en décider autrement.",
            "In KeyForge, only the iOS keyboard shows up: an added keyboard cannot read what you type. You can decide otherwise.",
        ),
    },
    Entry {
        id: "fingerprints",
        state: State::Available,
        icon: "shield",
        title: ("Des versions vérifiables", "Verifiable versions"),
        text: (
            "Chaque version de test publie sur GitHub le code dont elle vient et ses empreintes, attestées par GitHub.",
            "Each test version publishes on GitHub the code it comes from and its fingerprints, attested by GitHub.",
        ),
    },
];

/// Les étapes avant la sortie sur l'App Store, dans l'ordre.
pub const STEPS: &[Step] = &[
    Step {
        id: "devices",
        done: false,
        icon: "phone",
        title: (
            "Essais sur de vrais iPhone et iPad",
            "Trials on real iPhones and iPads",
        ),
        text: (
            "Éprouver la nouvelle version hors du simulateur\u{a0}: Secure Enclave, Face ID, remplissage automatique et reprise du coffre actuel.",
            "Put the new version to the test outside the simulator: Secure Enclave, Face ID, AutoFill and carrying over the current vault.",
        ),
    },
    Step {
        id: "audit",
        done: false,
        icon: "shield",
        title: ("Audit de sécurité externe", "External security audit"),
        text: (
            "Faire examiner KeyForge et Brocolis 🥦 par des spécialistes indépendants, puis corriger ce qu'ils trouvent.",
            "Have KeyForge and Brocolis 🥦 examined by independent specialists, then fix what they find.",
        ),
    },
    Step {
        id: "app-store",
        done: false,
        icon: "apple",
        title: ("Publication sur l'App Store", "App Store release"),
        text: (
            "Seulement une fois les deux premières étapes terminées.",
            "Only once the first two steps are complete.",
        ),
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_complete_and_unique() {
        let mut ids = std::collections::HashSet::new();
        let lines = ROADMAP
            .iter()
            .map(|e| (e.id, e.icon, e.title, e.text))
            .chain(STEPS.iter().map(|s| (s.id, s.icon, s.title, s.text)));
        for (id, icon, title, text) in lines {
            assert!(ids.insert(id), "« {id} » en double");
            assert_ne!(
                crate::icons::svg(icon),
                crate::icons::svg("inconnue"),
                "{id} : icône « {icon} » inconnue"
            );
            for s in [title.0, title.1, text.0, text.1] {
                assert!(!s.trim().is_empty(), "{id}");
            }
        }
    }
}
