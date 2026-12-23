use keyforge_domain::EventKind;
use serde::{Deserialize, Serialize};

/// Tous les types d'événements, dans l'ordre d'affichage. Un type ajouté au domaine empêche
/// [`label`] de compiler : l'ajouter ici en même temps.
pub const ALL_KINDS: [EventKind; 27] = [
    EventKind::Unlocked,
    EventKind::UnlockFailed,
    EventKind::Locked,
    EventKind::ItemCreated,
    EventKind::ItemUpdated,
    EventKind::ItemTrashed,
    EventKind::ItemRestored,
    EventKind::ItemPurged,
    EventKind::SecretAccessed,
    EventKind::AutoFilled,
    EventKind::BackupCreated,
    EventKind::BackupVerified,
    EventKind::BackupRestored,
    EventKind::Imported,
    EventKind::Exported,
    EventKind::IdentityCreated,
    EventKind::IdentityRotated,
    EventKind::IdentityRevoked,
    EventKind::ContactAdded,
    EventKind::ContactVerified,
    EventKind::ContactRevoked,
    EventKind::ShareSent,
    EventKind::ShareReceived,
    EventKind::ShareRejected,
    EventKind::KeysRotated,
    EventKind::SettingsChanged,
    EventKind::IntegrityAlert,
];

/// Une famille d'événements, pour filtrer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Ouvertures et verrouillages.
    Access,
    /// Vie des entrées.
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
        EventKind::ItemCreated
        | EventKind::ItemUpdated
        | EventKind::ItemTrashed
        | EventKind::ItemRestored
        | EventKind::ItemPurged => Category::Items,
        EventKind::SecretAccessed | EventKind::AutoFilled => Category::Usage,
        EventKind::BackupCreated
        | EventKind::BackupVerified
        | EventKind::BackupRestored
        | EventKind::Imported
        | EventKind::Exported => Category::Backup,
        EventKind::IdentityCreated
        | EventKind::IdentityRotated
        | EventKind::IdentityRevoked
        | EventKind::ContactAdded
        | EventKind::ContactVerified
        | EventKind::ContactRevoked => Category::Identity,
        EventKind::ShareSent | EventKind::ShareReceived | EventKind::ShareRejected => Category::Share,
        EventKind::KeysRotated | EventKind::SettingsChanged | EventKind::IntegrityAlert => Category::Security,
    }
}

/// L'attention que mérite un événement.
pub fn severity(kind: EventKind) -> Severity {
    match kind {
        EventKind::UnlockFailed | EventKind::ShareRejected | EventKind::IntegrityAlert => Severity::Warning,
        EventKind::ItemPurged
        | EventKind::Exported
        | EventKind::BackupRestored
        | EventKind::IdentityRevoked
        | EventKind::ContactRevoked
        | EventKind::KeysRotated
        | EventKind::SettingsChanged => Severity::Notice,
        _ => Severity::Info,
    }
}

/// Le nom d'un événement, pour l'interface.
pub fn label(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Unlocked => "Coffre ouvert",
        EventKind::UnlockFailed => "Ouverture refusée",
        EventKind::Locked => "Coffre verrouillé",
        EventKind::ItemCreated => "Entrée créée",
        EventKind::ItemUpdated => "Entrée modifiée",
        EventKind::ItemTrashed => "Entrée mise à la corbeille",
        EventKind::ItemRestored => "Entrée restaurée",
        EventKind::ItemPurged => "Entrée effacée définitivement",
        EventKind::SecretAccessed => "Secret révélé ou copié",
        EventKind::AutoFilled => "Remplissage automatique",
        EventKind::BackupCreated => "Sauvegarde créée",
        EventKind::BackupVerified => "Sauvegarde vérifiée",
        EventKind::BackupRestored => "Sauvegarde restaurée",
        EventKind::Imported => "Données importées",
        EventKind::Exported => "Données exportées",
        EventKind::IdentityCreated => "Identité créée",
        EventKind::IdentityRotated => "Identité renouvelée",
        EventKind::IdentityRevoked => "Identité révoquée",
        EventKind::ContactAdded => "Contact ajouté",
        EventKind::ContactVerified => "Contact vérifié",
        EventKind::ContactRevoked => "Contact révoqué",
        EventKind::ShareSent => "Secret envoyé",
        EventKind::ShareReceived => "Secret reçu",
        EventKind::ShareRejected => "Message refusé",
        EventKind::KeysRotated => "Clés du coffre renouvelées",
        EventKind::SettingsChanged => "Réglage de sécurité modifié",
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
    fn les_refus_demandent_l_attention() {
        for kind in ALL_KINDS {
            let refusal = matches!(
                kind,
                EventKind::UnlockFailed | EventKind::ShareRejected | EventKind::IntegrityAlert
            );
            assert_eq!(severity(kind) == Severity::Warning, refusal);
        }
        assert_eq!(category(EventKind::Exported), Category::Backup);
    }
}
