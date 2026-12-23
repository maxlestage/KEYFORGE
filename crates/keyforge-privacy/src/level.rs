use crate::{Policy, Setting};
use serde::{Deserialize, Serialize};

/// Un niveau prêt à l'emploi. Chacun est au moins aussi strict que le précédent sur chaque
/// réglage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Pour tous les jours : le coffre se referme vite, les gestes courants restent directs.
    Standard,
    /// Une authentification avant chaque geste sensible.
    Reinforced,
    /// Rien ne reste ouvert, tout se redemande.
    Maximal,
}

impl Level {
    /// Tous les niveaux, du moins au plus strict.
    pub const ALL: [Level; 3] = [Level::Standard, Level::Reinforced, Level::Maximal];

    /// Le nom du niveau.
    pub fn name(self) -> &'static str {
        match self {
            Level::Standard => "Standard",
            Level::Reinforced => "Renforcé",
            Level::Maximal => "Maximal",
        }
    }

    /// À qui il convient, en une phrase.
    pub fn explanation(self) -> &'static str {
        match self {
            Level::Standard => {
                "Le coffre se referme vite et s'ouvre par Face ID ; exporter, partager ou effacer redemande votre accord."
            }
            Level::Reinforced => {
                "Révéler ou copier un secret redemande Face ID, et le coffre se referme dès que vous quittez l'app."
            }
            Level::Maximal => {
                "Chaque geste sensible redemande Face ID et les délais sont les plus courts, au prix du confort."
            }
        }
    }

    /// Les réglages du niveau.
    pub fn policy(self) -> Policy {
        let (inactivity_lock, background_lock, session_limit) = match self {
            Level::Standard => (120, 60, 4 * 3_600),
            Level::Reinforced => (60, 0, 3_600),
            Level::Maximal => (30, 0, 900),
        };
        let (clipboard_clear, reveal_timeout, auth_grace) = match self {
            Level::Standard => (30, 30, 60),
            Level::Reinforced => (30, 15, 30),
            Level::Maximal => (10, 5, 0),
        };
        let every_action = self >= Level::Reinforced;
        Policy {
            inactivity_lock,
            background_lock,
            session_limit,
            clipboard_clear,
            clipboard_local_only: true,
            reveal_timeout,
            mask_secrets: true,
            hide_in_app_switcher: true,
            hide_when_captured: true,
            auth_grace,
            auth_to_reveal: every_action,
            auth_to_copy: every_action,
            auth_to_export: true,
            auth_to_share: true,
            auth_to_delete: true,
            auth_to_change_settings: true,
        }
    }
}

impl Policy {
    /// Le niveau effectif : le plus haut dont **chaque** réglage est atteint ou dépassé. Un
    /// seul réglage affaibli fait descendre d'un niveau. `None` : en dessous de Standard.
    pub fn level(&self) -> Option<Level> {
        Level::ALL.into_iter().rev().find(|level| self.missing_for(*level).is_empty())
    }

    /// Les réglages à durcir pour atteindre un niveau.
    pub fn missing_for(&self, level: Level) -> Vec<Setting> {
        self.weaker_than(&level.policy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn niveaux_croissants_et_effectifs() {
        for level in Level::ALL {
            assert_eq!(level.policy().level(), Some(level));
        }
        for pair in Level::ALL.windows(2) {
            assert!(pair[1].policy().missing_for(pair[0]).is_empty());
            assert!(!pair[0].policy().missing_for(pair[1]).is_empty());
        }
    }

    #[test]
    fn un_seul_reglage_affaibli_fait_descendre() {
        let mut policy = Level::Maximal.policy();
        policy.clipboard_clear = 30;
        assert_eq!(policy.level(), Some(Level::Reinforced));
        assert_eq!(policy.missing_for(Level::Maximal), [Setting::ClipboardClear]);
        policy.hide_in_app_switcher = false;
        assert_eq!(policy.level(), None);
        // Plus strict que Standard sur un point ne suffit pas à monter.
        let policy = Policy { inactivity_lock: 15, ..Policy::default() };
        assert_eq!(policy.level(), Some(Level::Standard));
    }
}
