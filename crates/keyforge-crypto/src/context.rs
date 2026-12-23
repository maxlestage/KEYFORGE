/// À quoi sert un chiffrement : ses données associées. Chaque champ est précédé de sa
/// longueur (deux contextes différents ne donnent jamais les mêmes octets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context(Vec<u8>);

impl Context {
    /// Un contexte pour l'usage `purpose` (`"record"`, `"vault-key"`…).
    pub fn new(purpose: &str) -> Self {
        Context(b"KeyForge/2".to_vec()).with(purpose.as_bytes())
    }

    /// Le même, précisé par un champ.
    #[must_use]
    pub fn with(mut self, field: &[u8]) -> Self {
        self.0.extend_from_slice(&(field.len() as u64).to_be_bytes());
        self.0.extend_from_slice(field);
        self
    }

    /// Les octets, à donner en données associées.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}
