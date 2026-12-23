//! Les préférences de l'app que tous les appareils du compte partagent, et ce que la
//! synchronisation voit des réglages.
//!
//! Ce sont celles que KeyForge 1 partageait déjà : effacement du presse-papiers, vibrations, mode et
//! options du générateur. Du reste, rien ne voyage. Le verrouillage biométrique, l'apparence et
//! l'accueil ne passent même pas par ici : l'app les garde sur l'appareil. De la politique de
//! confidentialité, seul le délai du presse-papiers part : relâcher le verrouillage d'un appareil ne
//! doit pas affaiblir les autres à leur insu.

use crate::privacy::{clipboard_clear, with_clipboard_clear};
use crate::{CoreError, ErrorCode, Result, Session};
use keyforge_domain::Millis;
use serde_json::{Map, Value};

/// Une préférence partagée, dont le cœur garde la valeur sans l'interpréter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preference {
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

/// Le délai du presse-papiers, tel qu'il voyage.
const CLIPBOARD: &str = "settings.clipboardExpiry";

/// Les noms des réglages partagés. Ils font partie du format : un appareil qui en reçoit un autre
/// laisse les réglages du compte à ceux qui le connaissent.
pub(crate) const SHARED: [&str; 7] = [
    CLIPBOARD,
    Preference::Haptics.name(),
    Preference::GeneratorMode.name(),
    Preference::PasswordOptions.name(),
    Preference::PassphraseOptions.name(),
    Preference::PinOptions.name(),
    Preference::GibberishOptions.name(),
];

/// Le plus long texte d'une préférence.
const MAX_VALUE: usize = 8 * 1024;

impl Preference {
    /// Toutes les préférences.
    pub const ALL: [Preference; 6] = [
        Preference::Haptics,
        Preference::GeneratorMode,
        Preference::PasswordOptions,
        Preference::PassphraseOptions,
        Preference::PinOptions,
        Preference::GibberishOptions,
    ];

    const fn name(self) -> &'static str {
        match self {
            Preference::Haptics => "settings.haptics",
            Preference::GeneratorMode => "settings.defaultMode",
            Preference::PasswordOptions => "generator.passwordOptions",
            Preference::PassphraseOptions => "generator.passphraseOptions",
            Preference::PinOptions => "generator.pinOptions",
            Preference::GibberishOptions => "generator.gibberishOptions",
        }
    }
}

impl Session {
    /// Une préférence partagée, telle que l'app l'a donnée. `None` : jamais choisie.
    pub fn preference(&self, preference: Preference) -> Result<Option<String>> {
        let settings = self.settings()?;
        Ok(settings.get(preference.name()).and_then(Value::as_str).map(str::to_owned))
    }

    /// Range une préférence partagée : un texte au choix de l'app (du JSON, un mot), sans secret, de
    /// 8 Kio au plus. `None` : revenir à la valeur par défaut. Rien ne s'inscrit au journal.
    pub fn set_preference(&mut self, preference: Preference, value: Option<&str>, now: Millis) -> Result<()> {
        if value.is_some_and(|value| value.len() > MAX_VALUE) {
            return Err(CoreError::new(ErrorCode::TooLarge, "préférence trop longue"));
        }
        let mut values = self.settings()?;
        let old = match value {
            Some(value) => values.insert(preference.name().to_owned(), value.into()),
            None => values.remove(preference.name()),
        };
        if old.as_ref().and_then(Value::as_str) == value {
            return Ok(());
        }
        self.change(now, |change| {
            change.unremarkable();
            change.put_settings(values)
        })
    }
}

/// Reprend les préférences de KeyForge 1, sauf celles déjà choisies ici. Ce qui n'est pas un texte
/// est gardé en JSON.
pub(crate) fn adopt_v1_preferences(values: &mut Map<String, Value>, old: &Map<String, Value>) {
    for name in Preference::ALL.map(Preference::name) {
        let Some(value) = old.get(name).filter(|value| !value.is_null()) else { continue };
        let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        if text.len() <= MAX_VALUE && !values.contains_key(name) {
            values.insert(name.to_owned(), text.into());
        }
    }
}

/// Les réglages tels que la synchronisation les voit : le délai du presse-papiers sorti de la
/// politique. Absent, il a sa valeur par défaut.
pub(crate) fn to_shared(mut values: Map<String, Value>) -> Map<String, Value> {
    values.remove(CLIPBOARD);
    if let Some(seconds) = clipboard_clear(&values) {
        values.insert(CLIPBOARD.to_owned(), seconds.into());
    }
    values
}

/// L'inverse de [`to_shared`]. Un délai reçu est ramené dans ses bornes.
pub(crate) fn from_shared(mut values: Map<String, Value>) -> Result<Map<String, Value>> {
    let seconds = values.remove(CLIPBOARD).and_then(|value| value.as_u64());
    with_clipboard_clear(values, seconds)
}
