use crate::Policy;
use keyforge_domain::Millis;
use serde::{Deserialize, Serialize};

/// Ce qui peut exiger une nouvelle authentification, coffre déjà ouvert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Afficher un secret.
    Reveal,
    /// Copier un secret.
    Copy,
    /// Exporter ou sauvegarder.
    Export,
    /// Envoyer un secret à quelqu'un.
    Share,
    /// Effacer définitivement.
    Delete,
    /// Changer la politique.
    ChangeSettings,
}

/// Pourquoi verrouiller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockReason {
    /// L'horloge a reculé : les durées ne veulent plus rien dire.
    ClockWentBack,
    /// La durée maximale d'ouverture est atteinte.
    SessionLimit,
    /// L'app est restée trop longtemps en arrière-plan.
    Background,
    /// Personne n'a touché l'écran.
    Inactivity,
}

/// Les instants d'une ouverture du coffre, tenus par l'application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionTimes {
    /// Quand le coffre a été ouvert.
    pub unlocked_at: Millis,
    /// Le dernier geste de l'utilisateur.
    pub last_activity_at: Millis,
    /// Depuis quand l'app est en arrière-plan ; `None` au premier plan.
    pub background_since: Option<Millis>,
}

impl SessionTimes {
    /// Le coffre vient d'être ouvert.
    pub fn unlocked(now: Millis) -> Self {
        SessionTimes { unlocked_at: now, last_activity_at: now, background_since: None }
    }
}

/// Vrai si `seconds` se sont écoulées depuis `start`. Une horloge qui a reculé compte comme
/// un délai dépassé.
fn elapsed(start: Millis, seconds: u32, now: Millis) -> bool {
    now < start || now.since(start) >= u64::from(seconds) * 1000
}

fn after(start: Millis, seconds: u32) -> Millis {
    Millis(start.0.saturating_add(u64::from(seconds) * 1000))
}

impl Policy {
    /// Faut-il verrouiller maintenant, et pourquoi ? `None` : le coffre peut rester ouvert.
    ///
    /// À appeler au retour au premier plan avant d'afficher quoi que ce soit, et à
    /// l'échéance de [`Policy::lock_deadline`].
    pub fn must_lock(&self, times: &SessionTimes, now: Millis) -> Option<LockReason> {
        let policy = self.bounded();
        let latest =
            times.unlocked_at.max(times.last_activity_at).max(times.background_since.unwrap_or_default());
        // Aucun de ces instants ne peut être dans le futur, ni un geste précéder l'ouverture.
        if now < latest || times.last_activity_at < times.unlocked_at {
            return Some(LockReason::ClockWentBack);
        }
        if elapsed(times.unlocked_at, policy.session_limit, now) {
            return Some(LockReason::SessionLimit);
        }
        if times.background_since.is_some_and(|since| elapsed(since, policy.background_lock, now)) {
            return Some(LockReason::Background);
        }
        elapsed(times.last_activity_at, policy.inactivity_lock, now).then_some(LockReason::Inactivity)
    }

    /// Le premier instant où [`Policy::must_lock`] dira oui si rien ne change : quand régler
    /// la minuterie.
    pub fn lock_deadline(&self, times: &SessionTimes) -> Millis {
        let policy = self.bounded();
        let deadline = after(times.unlocked_at, policy.session_limit)
            .min(after(times.last_activity_at, policy.inactivity_lock));
        times.background_since.map_or(deadline, |since| deadline.min(after(since, policy.background_lock)))
    }

    /// Quand un secret copié à `copied_at` doit quitter le presse-papiers.
    pub fn clipboard_expiry(&self, copied_at: Millis) -> Millis {
        after(copied_at, self.bounded().clipboard_clear)
    }

    /// Vrai si le presse-papiers est à effacer. Au retour au premier plan, le système a pu
    /// suspendre la minuterie.
    pub fn must_clear_clipboard(&self, copied_at: Millis, now: Millis) -> bool {
        elapsed(copied_at, self.bounded().clipboard_clear, now)
    }

    /// Vrai si un secret révélé à `revealed_at` est à masquer de nouveau.
    pub fn must_mask_again(&self, revealed_at: Millis, now: Millis) -> bool {
        self.mask_secrets && elapsed(revealed_at, self.bounded().reveal_timeout, now)
    }

    /// Vrai si le contenu doit être caché : l'app n'est pas active, ou l'écran est capturé.
    pub fn must_hide_screen(&self, app_active: bool, screen_captured: bool) -> bool {
        (self.hide_in_app_switcher && !app_active) || (self.hide_when_captured && screen_captured)
    }

    /// Vrai si cette action exige une authentification, compte tenu de la dernière réussie.
    pub fn requires_authentication(
        &self,
        action: Action,
        last_authenticated_at: Option<Millis>,
        now: Millis,
    ) -> bool {
        let required = match action {
            Action::Reveal => self.auth_to_reveal,
            Action::Copy => self.auth_to_copy,
            Action::Export => self.auth_to_export,
            Action::Share => self.auth_to_share,
            Action::Delete => self.auth_to_delete,
            Action::ChangeSettings => self.auth_to_change_settings,
        };
        required && last_authenticated_at.is_none_or(|at| elapsed(at, self.bounded().auth_grace, now))
    }

    /// Vrai si passer de cette politique à `new` exige une authentification. Affaiblir un
    /// réglage la demande toujours, sans délai de grâce : sinon, un appareil prêté ouvert
    /// suffirait à désarmer les protections.
    pub fn change_requires_authentication(
        &self,
        new: &Policy,
        last_authenticated_at: Option<Millis>,
        now: Millis,
    ) -> bool {
        !new.weaker_than(self).is_empty()
            || self.requires_authentication(Action::ChangeSettings, last_authenticated_at, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Level;
    use keyforge_testkit::NOW;
    use proptest::prelude::*;

    fn at(seconds: u64) -> Millis {
        Millis(NOW.0 + seconds * 1000)
    }

    #[test]
    fn verrouillage_a_la_seconde_pres() {
        let policy = Policy::default();
        let times = SessionTimes::unlocked(NOW);
        assert_eq!(policy.must_lock(&times, NOW), None);
        assert_eq!(policy.must_lock(&times, Millis(at(120).0 - 1)), None);
        assert_eq!(policy.must_lock(&times, at(120)), Some(LockReason::Inactivity));
        // En arrière-plan, le délai propre court depuis le départ.
        let away = SessionTimes { background_since: Some(at(10)), last_activity_at: at(10), ..times };
        assert_eq!(policy.must_lock(&away, at(69)), None);
        assert_eq!(policy.must_lock(&away, at(70)), Some(LockReason::Background));
        // Toujours actif, mais ouvert depuis trop longtemps.
        let busy = SessionTimes { last_activity_at: at(4 * 3_600), ..times };
        assert_eq!(policy.must_lock(&busy, at(4 * 3_600)), Some(LockReason::SessionLimit));
    }

    #[test]
    fn arriere_plan_immediat() {
        let policy = Level::Maximal.policy();
        let away = SessionTimes { background_since: Some(NOW), ..SessionTimes::unlocked(NOW) };
        assert_eq!(policy.must_lock(&away, NOW), Some(LockReason::Background));
    }

    #[test]
    fn horloge_reculee() {
        let policy = Policy::default();
        let times = SessionTimes { last_activity_at: at(20), ..SessionTimes::unlocked(NOW) };
        assert_eq!(policy.must_lock(&times, at(19)), Some(LockReason::ClockWentBack));
        let away = SessionTimes { background_since: Some(at(30)), ..times };
        assert_eq!(policy.must_lock(&away, at(25)), Some(LockReason::ClockWentBack));
        let incoherent = SessionTimes { last_activity_at: Millis(0), ..times };
        assert_eq!(policy.must_lock(&incoherent, at(1)), Some(LockReason::ClockWentBack));
        assert!(policy.must_clear_clipboard(at(1), NOW));
        assert!(policy.must_mask_again(at(1), NOW));
        assert!(policy.requires_authentication(Action::Export, Some(at(1)), NOW));
    }

    #[test]
    fn reglage_hors_bornes_sans_effet() {
        // Construit à la main, sans validation : la borne s'applique quand même.
        let policy = Policy { inactivity_lock: u32::MAX, clipboard_clear: u32::MAX, ..Policy::default() };
        let times = SessionTimes::unlocked(NOW);
        assert_eq!(policy.must_lock(&times, at(3_600)), Some(LockReason::Inactivity));
        assert_eq!(policy.clipboard_expiry(NOW), at(300));
        assert_eq!(policy.clipboard_expiry(Millis(u64::MAX)), Millis(u64::MAX));
    }

    #[test]
    fn presse_papiers_et_masquage() {
        let policy = Policy::default();
        assert_eq!(policy.clipboard_expiry(NOW), at(30));
        assert!(!policy.must_clear_clipboard(NOW, at(29)));
        assert!(policy.must_clear_clipboard(NOW, at(30)));
        assert!(!policy.must_mask_again(NOW, at(29)));
        assert!(policy.must_mask_again(NOW, at(30)));
        assert!(!Policy { mask_secrets: false, ..policy.clone() }.must_mask_again(NOW, at(500)));
        assert!(!policy.must_hide_screen(true, false));
        assert!(policy.must_hide_screen(false, false));
        assert!(policy.must_hide_screen(true, true));
        let open = Policy { hide_in_app_switcher: false, hide_when_captured: false, ..policy };
        assert!(!open.must_hide_screen(false, true));
    }

    #[test]
    fn authentification_par_action() {
        let standard = Policy::default();
        for (action, required) in [
            (Action::Reveal, false),
            (Action::Copy, false),
            (Action::Export, true),
            (Action::Share, true),
            (Action::Delete, true),
            (Action::ChangeSettings, true),
        ] {
            assert_eq!(standard.requires_authentication(action, None, NOW), required, "{action:?}");
            assert!(!standard.requires_authentication(action, Some(NOW), at(59)));
            assert_eq!(standard.requires_authentication(action, Some(NOW), at(60)), required);
            // Maximal : pas de délai de grâce.
            assert!(Level::Maximal.policy().requires_authentication(action, Some(NOW), NOW));
        }
    }

    #[test]
    fn affaiblir_demande_toujours_une_authentification() {
        let current = Policy { auth_to_change_settings: false, ..Policy::default() };
        let stricter = Policy { clipboard_clear: 10, ..current.clone() };
        assert!(!current.change_requires_authentication(&stricter, None, NOW));
        assert!(stricter.change_requires_authentication(&current, Some(NOW), NOW));
        // Durcir reste soumis au réglage.
        let guarded = Policy::default();
        assert!(guarded.change_requires_authentication(&Level::Maximal.policy(), None, NOW));
        assert!(!guarded.change_requires_authentication(&Level::Maximal.policy(), Some(NOW), NOW));
    }

    proptest! {
        /// L'échéance annoncée est exactement le premier instant où il faut verrouiller.
        #[test]
        fn echeance_exacte(
            activity in 0u64..20_000_000, away in proptest::option::of(0u64..5_000_000),
            inactivity in any::<u32>(), background in any::<u32>(), session in any::<u32>(),
        ) {
            let policy = Policy {
                inactivity_lock: inactivity,
                background_lock: background,
                session_limit: session,
                ..Policy::default()
            };
            let last_activity_at = Millis(NOW.0 + activity);
            let times = SessionTimes {
                unlocked_at: NOW,
                last_activity_at,
                background_since: away.map(|a| Millis(last_activity_at.0 + a)),
            };
            let deadline = policy.lock_deadline(&times);
            prop_assert!(policy.must_lock(&times, deadline).is_some());
            let latest = times.background_since.unwrap_or(last_activity_at);
            if deadline > latest {
                prop_assert_eq!(policy.must_lock(&times, Millis(deadline.0 - 1)), None);
            }
        }

        /// Durcir une politique ne garde jamais ouvert un coffre qu'elle aurait fermé.
        #[test]
        fn plus_strict_verrouille_au_moins_autant(elapsed in 0u64..20_000, active in 0u64..20_000) {
            let times = SessionTimes { last_activity_at: at(active.min(elapsed)), ..SessionTimes::unlocked(NOW) };
            for pair in Level::ALL.windows(2) {
                if pair[0].policy().must_lock(&times, at(elapsed)).is_some() {
                    prop_assert!(pair[1].policy().must_lock(&times, at(elapsed)).is_some());
                }
            }
        }
    }
}
