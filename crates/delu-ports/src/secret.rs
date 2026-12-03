//! The [`SecretStore`] port: API keys and other secrets.

use std::fmt;

use crate::{PortError, PortFuture};

/// A secret string whose `Debug` output hides the value.
///
/// ```
/// let s = delu_ports::SecretValue::new("sk-123");
/// assert_eq!(format!("{s:?}"), "SecretValue(<redacted>)");
/// assert_eq!(s.expose(), "sk-123");
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue(String);

impl SecretValue {
    /// Wraps a secret.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret itself. Call only where it is actually used.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

/// Storage for secrets: the OS keychain on desktop, an encrypted store in the browser.
pub trait SecretStore {
    /// The secret stored under `key`, if any.
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>>;

    /// Stores or replaces a secret.
    fn set<'a>(&'a self, key: &'a str, value: SecretValue)
    -> PortFuture<'a, Result<(), PortError>>;

    /// Deletes a secret. Deleting a missing key is not an error.
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>>;
}
