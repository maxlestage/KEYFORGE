//! Les types de base qui traversent le pont. `uniffi.toml` dit ce qu'ils deviennent en Swift :
//! `UUID`, `Date`, `Int`, `URL`, et deux types qui masquent leur contenu quand on les imprime.

pub(crate) use keyforge_core::domain::{Id, Millis, SecretBytes, SecretString};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) type Count = usize;
pub(crate) type FilePath = PathBuf;

uniffi::custom_type!(Id, String, {
    remote,
    try_lift: |text| Id::parse(&text).ok_or_else(|| uniffi::deps::anyhow::anyhow!("identifiant invalide")),
    lower: |id| id.to_string(),
});

uniffi::custom_type!(Millis, u64, {
    remote,
    try_lift: |value| Ok(Millis(value)),
    lower: |instant| instant.0,
});

uniffi::custom_type!(Count, u64, {
    remote,
    try_lift: |value| Ok(usize::try_from(value)?),
    lower: |count| count as u64,
});

uniffi::custom_type!(FilePath, String, {
    remote,
    try_lift: |text| Ok(PathBuf::from(text)),
    lower: |path| path.to_string_lossy().into_owned(),
});

uniffi::custom_type!(SecretString, String, {
    remote,
    try_lift: |text| Ok(SecretString::new(text)),
    lower: |secret| secret.expose().to_owned(),
});

uniffi::custom_type!(SecretBytes, Vec<u8>, {
    remote,
    try_lift: |bytes| Ok(SecretBytes::new(bytes)),
    lower: |secret| secret.expose().to_vec(),
});

/// L'heure du système, à la milliseconde **supérieure** : une date prise par Swift juste avant
/// l'appel, arrondie à la plus proche, ne doit pas paraître venir du futur.
pub(crate) fn now() -> Millis {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Millis(u64::try_from(since.as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX))
}
