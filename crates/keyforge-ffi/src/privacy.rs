//! La confidentialité : la politique, ses décisions, et les préférences partagées.

use crate::error::Result;
use crate::guard::contain;
use crate::session::KeyForgeSession;
use crate::types::{Millis, now};

pub(crate) use keyforge_core::{LockReason, SessionTimes};

pub(crate) type PrivacyAction = keyforge_core::Action;
pub(crate) type PrivacyLevel = keyforge_core::Level;
pub(crate) type PrivacyPolicy = keyforge_core::Policy;
pub(crate) type PrivacySetting = keyforge_core::Setting;
pub(crate) type SharedPreference = keyforge_core::Preference;

/// La politique de confidentialité. Les durées sont en secondes ; plus court est plus strict.
#[uniffi::remote(Record)]
pub struct PrivacyPolicy {
    /// Verrouiller après ce temps sans toucher l'écran.
    pub inactivity_lock: u32,
    /// Verrouiller après ce temps en arrière-plan (0 : aussitôt).
    pub background_lock: u32,
    /// Verrouiller au bout de ce temps, quoi qu'il arrive.
    pub session_limit: u32,
    /// Effacer un secret du presse-papiers après ce temps.
    pub clipboard_clear: u32,
    /// Garder le presse-papiers sur cet appareil.
    pub clipboard_local_only: bool,
    /// Masquer de nouveau un secret révélé après ce temps.
    pub reveal_timeout: u32,
    /// Afficher les secrets masqués jusqu'à ce qu'on les révèle.
    pub mask_secrets: bool,
    /// Cacher le contenu dans le sélecteur d'apps.
    pub hide_in_app_switcher: bool,
    /// Cacher le contenu quand l'écran est enregistré ou recopié.
    pub hide_when_captured: bool,
    /// Pendant ce temps après une authentification, ne pas la redemander.
    pub auth_grace: u32,
    /// S'authentifier pour révéler un secret.
    pub auth_to_reveal: bool,
    /// S'authentifier pour copier un secret.
    pub auth_to_copy: bool,
    /// S'authentifier pour exporter ou sauvegarder.
    pub auth_to_export: bool,
    /// S'authentifier pour envoyer un secret à quelqu'un.
    pub auth_to_share: bool,
    /// S'authentifier pour effacer définitivement.
    pub auth_to_delete: bool,
    /// S'authentifier pour changer ces réglages.
    pub auth_to_change_settings: bool,
}

/// Un réglage de la politique.
#[uniffi::remote(Enum)]
pub enum PrivacySetting {
    /// `inactivityLock`.
    InactivityLock,
    /// `backgroundLock`.
    BackgroundLock,
    /// `sessionLimit`.
    SessionLimit,
    /// `clipboardClear`.
    ClipboardClear,
    /// `clipboardLocalOnly`.
    ClipboardLocalOnly,
    /// `revealTimeout`.
    RevealTimeout,
    /// `maskSecrets`.
    MaskSecrets,
    /// `hideInAppSwitcher`.
    HideInAppSwitcher,
    /// `hideWhenCaptured`.
    HideWhenCaptured,
    /// `authGrace`.
    AuthGrace,
    /// `authToReveal`.
    AuthToReveal,
    /// `authToCopy`.
    AuthToCopy,
    /// `authToExport`.
    AuthToExport,
    /// `authToShare`.
    AuthToShare,
    /// `authToDelete`.
    AuthToDelete,
    /// `authToChangeSettings`.
    AuthToChangeSettings,
}

/// Un réglage, pour l'écran qui le montre.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PrivacySettingInfo {
    /// Le réglage.
    pub setting: PrivacySetting,
    /// Son nom.
    pub name: String,
    /// Ce qu'il fait, et contre quoi, en une phrase.
    pub explanation: String,
    /// La durée la plus courte, en secondes ; `nil` pour un oui ou non.
    pub min_seconds: Option<u32>,
    /// La durée la plus longue.
    pub max_seconds: Option<u32>,
}

/// Tous les réglages, dans l'ordre d'affichage.
#[uniffi::export]
pub fn privacy_settings() -> Vec<PrivacySettingInfo> {
    PrivacySetting::ALL
        .into_iter()
        .map(|setting| {
            let info = setting.info();
            PrivacySettingInfo {
                setting,
                name: info.name.to_owned(),
                explanation: info.explanation.to_owned(),
                min_seconds: info.bounds.map(|(min, _)| min),
                max_seconds: info.bounds.map(|(_, max)| max),
            }
        })
        .collect()
}

/// Un niveau de protection prêt à l'emploi.
#[uniffi::remote(Enum)]
pub enum PrivacyLevel {
    /// Pour tous les jours.
    Standard,
    /// Une authentification avant chaque geste sensible.
    Reinforced,
    /// Rien ne reste ouvert, tout se redemande.
    Maximal,
}

/// Un niveau, pour l'écran qui le propose.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PrivacyLevelInfo {
    /// Le niveau.
    pub level: PrivacyLevel,
    /// Son nom.
    pub name: String,
    /// À qui il convient, en une phrase.
    pub explanation: String,
    /// Ses réglages.
    pub policy: PrivacyPolicy,
}

/// Les niveaux, du moins au plus strict.
#[uniffi::export]
pub fn privacy_levels() -> Vec<PrivacyLevelInfo> {
    PrivacyLevel::ALL
        .into_iter()
        .map(|level| PrivacyLevelInfo {
            level,
            name: level.name().to_owned(),
            explanation: level.explanation().to_owned(),
            policy: level.policy(),
        })
        .collect()
}

/// Le niveau atteint : un seul réglage affaibli fait descendre. `nil` : en dessous de Standard.
#[uniffi::export]
pub fn privacy_level(policy: PrivacyPolicy) -> Option<PrivacyLevel> {
    policy.level()
}

/// Les réglages à durcir pour atteindre un niveau.
#[uniffi::export]
pub fn privacy_missing(policy: PrivacyPolicy, level: PrivacyLevel) -> Vec<PrivacySetting> {
    policy.missing_for(level)
}

/// La politique en JSON, à garder hors du coffre : le générateur sert aussi coffre verrouillé, et le
/// presse-papiers comme l'écran suivent alors la dernière politique lue.
#[uniffi::export]
pub fn write_policy(policy: PrivacyPolicy) -> Result<String> {
    Ok(contain(|| keyforge_core::write_policy(&policy))?)
}

/// La politique écrite par `writePolicy`. Une durée hors de ses bornes y est ramenée.
#[uniffi::export]
pub fn read_policy(json: String) -> Result<PrivacyPolicy> {
    Ok(contain(|| keyforge_core::read_policy(&json))?)
}

/// Les moments qui décident du verrouillage.
#[uniffi::remote(Record)]
pub struct SessionTimes {
    /// Quand le coffre a été ouvert.
    pub unlocked_at: Millis,
    /// Le dernier geste de l'utilisateur.
    pub last_activity_at: Millis,
    /// Depuis quand l'app est en arrière-plan ; `nil` au premier plan.
    #[uniffi(default)]
    pub background_since: Option<Millis>,
}

/// Pourquoi verrouiller.
#[uniffi::remote(Enum)]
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

/// Faut-il verrouiller maintenant, et pourquoi ? À appeler au retour au premier plan avant
/// d'afficher quoi que ce soit, et à l'échéance de `lockDeadline`.
#[uniffi::export]
pub fn must_lock(policy: PrivacyPolicy, times: SessionTimes) -> Option<LockReason> {
    policy.must_lock(&times, now())
}

/// Quand `mustLock` dira oui si rien ne change : où régler la minuterie.
#[uniffi::export]
pub fn lock_deadline(policy: PrivacyPolicy, times: SessionTimes) -> Millis {
    policy.lock_deadline(&times)
}

/// Quand un secret copié doit quitter le presse-papiers (`expirationDate`).
#[uniffi::export]
pub fn clipboard_expiry(policy: PrivacyPolicy, copied_at: Millis) -> Millis {
    policy.clipboard_expiry(copied_at)
}

/// Vrai si le presse-papiers est à effacer, au retour au premier plan.
#[uniffi::export]
pub fn must_clear_clipboard(policy: PrivacyPolicy, copied_at: Millis) -> bool {
    policy.must_clear_clipboard(copied_at, now())
}

/// Vrai si un secret révélé est à masquer de nouveau.
#[uniffi::export]
pub fn must_mask_again(policy: PrivacyPolicy, revealed_at: Millis) -> bool {
    policy.must_mask_again(revealed_at, now())
}

/// Vrai si le contenu doit être caché : l'app n'est pas active, ou l'écran est capturé.
#[uniffi::export]
pub fn must_hide_screen(policy: PrivacyPolicy, app_active: bool, screen_captured: bool) -> bool {
    policy.must_hide_screen(app_active, screen_captured)
}

/// Un geste qui peut exiger une authentification.
#[uniffi::remote(Enum)]
pub enum PrivacyAction {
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

/// Vrai si ce geste exige une authentification, compte tenu de la dernière réussie.
#[uniffi::export]
pub fn requires_authentication(
    policy: PrivacyPolicy,
    action: PrivacyAction,
    last_authenticated_at: Option<Millis>,
) -> bool {
    policy.requires_authentication(action, last_authenticated_at, now())
}

/// Vrai si passer d'une politique à l'autre exige une authentification. Affaiblir un réglage la
/// demande toujours. À demander avant `setPolicy` : le cœur ne le vérifie pas.
#[uniffi::export]
pub fn policy_change_requires_authentication(
    current: PrivacyPolicy,
    new: PrivacyPolicy,
    last_authenticated_at: Option<Millis>,
) -> bool {
    current.change_requires_authentication(&new, last_authenticated_at, now())
}

/// Une préférence que tous les appareils du compte partagent. Le cœur n'en interprète pas la valeur.
#[uniffi::remote(Enum)]
pub enum SharedPreference {
    /// Les vibrations.
    Haptics,
    /// Le mode du générateur à l'ouverture.
    GeneratorMode,
    /// Les options des mots de passe.
    PasswordOptions,
    /// Les options des phrases.
    PassphraseOptions,
    /// Les options des codes PIN.
    PinOptions,
    /// Les options du charabia.
    GibberishOptions,
}

/// La politique et les préférences partagées.
#[uniffi::export]
impl KeyForgeSession {
    /// La politique en vigueur. Jamais choisie : celle du niveau Standard.
    pub fn policy(&self) -> Result<PrivacyPolicy> {
        self.call(|session, _| session.policy())
    }

    /// Change la politique. Une durée hors de ses bornes est refusée.
    pub fn set_policy(&self, policy: PrivacyPolicy) -> Result<()> {
        self.call(|session, now| session.set_policy(&policy, now))
    }

    /// Une préférence partagée, telle que l'app l'a donnée. `nil` : jamais choisie.
    pub fn preference(&self, preference: SharedPreference) -> Result<Option<String>> {
        self.call(|session, _| session.preference(preference))
    }

    /// Range une préférence partagée : un texte au choix de l'app, sans secret, de 8 Kio au plus.
    /// `nil` : revenir à la valeur par défaut.
    pub fn set_preference(&self, preference: SharedPreference, value: Option<String>) -> Result<()> {
        self.call(|session, now| session.set_preference(preference, value.as_deref(), now))
    }
}
