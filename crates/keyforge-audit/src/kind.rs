use keyforge_domain::EventKind;
use serde::{Deserialize, Serialize};

/// Tous les types d'événements, dans l'ordre d'affichage. Un type ajouté au domaine empêche
/// [`label`] de compiler : l'ajouter ici en même temps.
pub const ALL_KINDS: [EventKind; 41] = [
    EventKind::Unlocked,
    EventKind::UnlockFailed,
    EventKind::Locked,
    EventKind::VaultCreated,
    EventKind::VaultUpdated,
    EventKind::VaultDeleted,
    EventKind::ItemCreated,
    EventKind::ItemUpdated,
    EventKind::ItemTrashed,
    EventKind::ItemRestored,
    EventKind::ItemPurged,
    EventKind::SecretAccessed,
    EventKind::AutoFilled,
    EventKind::Synced,
    EventKind::BackupCreated,
    EventKind::BackupVerified,
    EventKind::BackupRestored,
    EventKind::Imported,
    EventKind::Exported,
    EventKind::IdentityCreated,
    EventKind::IdentityRotated,
    EventKind::IdentityUpdated,
    EventKind::IdentityRevoked,
    EventKind::IdentityDeleted,
    EventKind::ContactAdded,
    EventKind::ContactUpdated,
    EventKind::ContactVerified,
    EventKind::ContactRevoked,
    EventKind::ContactDeleted,
    EventKind::ShareSent,
    EventKind::ShareReceived,
    EventKind::ShareRejected,
    EventKind::MessageSettled,
    EventKind::MessageExpired,
    EventKind::ProjectCreated,
    EventKind::ProjectUpdated,
    EventKind::ProjectDeleted,
    EventKind::KeysRotated,
    EventKind::SettingsChanged,
    EventKind::JournalCleared,
    EventKind::IntegrityAlert,
];

/// Une famille d'événements, pour filtrer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Ouvertures et verrouillages.
    Access,
    /// Vie des coffres, des entrées et des projets.
    Items,
    /// Usage des secrets.
    Usage,
    /// Sauvegardes, imports, exports.
    Backup,
    /// Identités et contacts.
    Identity,
    /// Messages.
    Share,
    /// Clés, réglages, intégrité.
    Security,
}

/// L'attention que mérite un événement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// La vie normale du coffre.
    Info,
    /// À remarquer : irréversible, ou des secrets sont sortis du coffre.
    Notice,
    /// À regarder : un refus ou une anomalie.
    Warning,
}

/// La famille d'un événement.
pub fn category(kind: EventKind) -> Category {
    match kind {
        EventKind::Unlocked | EventKind::UnlockFailed | EventKind::Locked => Category::Access,
        EventKind::VaultCreated
        | EventKind::VaultUpdated
        | EventKind::VaultDeleted
        | EventKind::ProjectCreated
        | EventKind::ProjectUpdated
        | EventKind::ProjectDeleted
        | EventKind::ItemCreated
        | EventKind::ItemUpdated
        | EventKind::ItemTrashed
        | EventKind::ItemRestored
        | EventKind::ItemPurged
        | EventKind::Synced => Category::Items,
        EventKind::SecretAccessed | EventKind::AutoFilled => Category::Usage,
        EventKind::BackupCreated
        | EventKind::BackupVerified
        | EventKind::BackupRestored
        | EventKind::Imported
        | EventKind::Exported => Category::Backup,
        EventKind::IdentityCreated
        | EventKind::IdentityRotated
        | EventKind::IdentityUpdated
        | EventKind::IdentityRevoked
        | EventKind::IdentityDeleted
        | EventKind::ContactAdded
        | EventKind::ContactUpdated
        | EventKind::ContactVerified
        | EventKind::ContactRevoked
        | EventKind::ContactDeleted => Category::Identity,
        EventKind::ShareSent
        | EventKind::ShareReceived
        | EventKind::ShareRejected
        | EventKind::MessageSettled
        | EventKind::MessageExpired => Category::Share,
        EventKind::KeysRotated
        | EventKind::SettingsChanged
        | EventKind::JournalCleared
        | EventKind::IntegrityAlert => Category::Security,
    }
}

/// L'attention que mérite un événement.
pub fn severity(kind: EventKind) -> Severity {
    match kind {
        EventKind::UnlockFailed
        | EventKind::ShareRejected
        | EventKind::MessageExpired
        | EventKind::IntegrityAlert => Severity::Warning,
        EventKind::ItemPurged
        | EventKind::VaultDeleted
        | EventKind::ProjectDeleted
        | EventKind::Exported
        | EventKind::BackupRestored
        | EventKind::IdentityRevoked
        | EventKind::IdentityDeleted
        | EventKind::ContactDeleted
        | EventKind::ContactRevoked
        | EventKind::KeysRotated
        | EventKind::SettingsChanged
        | EventKind::JournalCleared => Severity::Notice,
        _ => Severity::Info,
    }
}

/// Le nom d'un événement, pour l'interface.
pub fn label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Unlocked => "KeyForge déverrouillé",
        EventKind::UnlockFailed => "Ouverture refusée",
        EventKind::Locked => "KeyForge verrouillé",
        EventKind::VaultCreated => "Coffre créé",
        EventKind::VaultUpdated => "Coffre modifié",
        EventKind::VaultDeleted => "Coffre supprimé",
        EventKind::ItemCreated => "Entrée créée",
        EventKind::ItemUpdated => "Entrée modifiée",
        EventKind::ItemTrashed => "Entrée mise à la corbeille",
        EventKind::ItemRestored => "Entrée restaurée",
        EventKind::ItemPurged => "Entrée effacée définitivement",
        EventKind::SecretAccessed => "Secret révélé ou copié",
        EventKind::AutoFilled => "Remplissage automatique",
        EventKind::Synced => "Changements reçus d'iCloud",
        EventKind::BackupCreated => "Sauvegarde créée",
        EventKind::BackupVerified => "Sauvegarde vérifiée",
        EventKind::BackupRestored => "Sauvegarde restaurée",
        EventKind::Imported => "Données importées",
        EventKind::Exported => "Données exportées",
        EventKind::IdentityCreated => "Identité créée",
        EventKind::IdentityRotated => "Identité renouvelée",
        EventKind::IdentityUpdated => "Identité modifiée",
        EventKind::IdentityRevoked => "Identité révoquée",
        EventKind::IdentityDeleted => "Identité supprimée",
        EventKind::ContactAdded => "Contact ajouté",
        EventKind::ContactUpdated => "Contact modifié",
        EventKind::ContactVerified => "Contact vérifié",
        EventKind::ContactRevoked => "Contact révoqué",
        EventKind::ContactDeleted => "Contact supprimé",
        EventKind::ShareSent => "Secret envoyé",
        EventKind::ShareReceived => "Secret reçu",
        EventKind::ShareRejected => "Message refusé",
        EventKind::MessageSettled => "Message reçu retiré de l'attente",
        EventKind::MessageExpired => "Messages reçus effacés, faute d'avoir été rangés",
        EventKind::ProjectCreated => "Projet créé",
        EventKind::ProjectUpdated => "Projet modifié",
        EventKind::ProjectDeleted => "Projet supprimé",
        EventKind::KeysRotated => "Clés du coffre renouvelées",
        EventKind::SettingsChanged => "Réglage de sécurité modifié",
        EventKind::JournalCleared => "Journal effacé",
        EventKind::IntegrityAlert => "Anomalie d'intégrité",
    }
}

/// Vrai pour les événements qui se répètent en rafale, donc regroupés : les usages d'un
/// même secret, et les refus qu'un tiers peut provoquer à volonté. Leur `count` est un
/// nombre de fois ; celui des autres est une quantité (entrées importées…).
pub fn is_repetitive(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::SecretAccessed
            | EventKind::AutoFilled
            | EventKind::UnlockFailed
            | EventKind::ShareRejected
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn types_et_noms_distincts() {
        assert_eq!(ALL_KINDS.iter().map(|k| label(*k)).collect::<HashSet<_>>().len(), ALL_KINDS.len());
        assert_eq!(ALL_KINDS.iter().collect::<HashSet<_>>().len(), ALL_KINDS.len());
    }

    #[test]
    fn les_refus_et_les_pertes_demandent_l_attention() {
        for kind in ALL_KINDS {
            let refusal = matches!(
                kind,
                EventKind::UnlockFailed
                    | EventKind::ShareRejected
                    | EventKind::MessageExpired
                    | EventKind::IntegrityAlert
            );
            assert_eq!(severity(kind) == Severity::Warning, refusal);
        }
        assert_eq!(category(EventKind::Exported), Category::Backup);
        // Un journal vidé pour cacher quelque chose le dit encore.
        assert_eq!(severity(EventKind::JournalCleared), Severity::Notice);
    }
}
