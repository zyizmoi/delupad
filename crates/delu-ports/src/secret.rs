//! The [`SecretStore` port](SecretStore): API keys and other secrets, and the in-memory store
//! used for session-only secrets (the web default) and in tests.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use futures::future::ready;
use secrecy::{ExposeSecret, SecretString};

use crate::{PortError, PortFuture};

/// A secret string. `Debug` hides the value and the memory is zeroed when the last copy drops.
///
/// ```
/// let s = delu_ports::SecretValue::new("sk-123");
/// assert_eq!(format!("{s:?}"), "SecretValue(<redacted>)");
/// assert_eq!(s.expose(), "sk-123");
/// ```
#[derive(Clone)]
pub struct SecretValue(SecretString);

impl SecretValue {
    /// Wraps a secret.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(SecretString::from(value.into()))
    }

    /// The secret itself. Call only where it is actually used.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

// Not constant time: values are compared in tests and to skip no-op writes, never to
// authenticate anything.
impl PartialEq for SecretValue {
    fn eq(&self, other: &Self) -> bool {
        self.expose() == other.expose()
    }
}

impl Eq for SecretValue {}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

/// Storage for secrets: the OS keychain on desktop, an encrypted store in the browser.
///
/// Keys are short names such as `provider/anthropic`. Values are opaque strings; see
/// [`ProviderCredentials`](crate::ProviderCredentials) for the JSON stored per provider.
pub trait SecretStore {
    /// The secret stored under `key`, if any.
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>>;

    /// Stores or replaces a secret.
    fn set<'a>(&'a self, key: &'a str, value: SecretValue)
    -> PortFuture<'a, Result<(), PortError>>;

    /// Deletes a secret. Deleting a missing key is not an error.
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>>;
}

/// Secrets held in memory for the life of the process. Clones share the same secrets.
///
/// This is the web default: keys last for the session and are never written anywhere. It is
/// also the test double for code that needs a [`SecretStore`].
///
/// ```
/// use delu_ports::{MemorySecretStore, SecretStore, SecretValue};
/// let store = MemorySecretStore::new();
/// let key = "provider/anthropic";
/// futures::executor::block_on(store.set(key, SecretValue::new("sk-1")))?;
/// let got = futures::executor::block_on(store.get(key))?;
/// assert_eq!(got.as_ref().map(SecretValue::expose), Some("sk-1"));
/// futures::executor::block_on(store.delete(key))?;
/// assert!(futures::executor::block_on(store.get(key))?.is_none());
/// # Ok::<(), delu_ports::PortError>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct MemorySecretStore {
    secrets: Arc<Mutex<BTreeMap<String, SecretValue>>>,
}

impl MemorySecretStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<MutexGuard<'_, BTreeMap<String, SecretValue>>, PortError> {
        self.secrets
            .lock()
            .map_err(|_| PortError::Io("memory secret store lock poisoned".into()))
    }

    /// The keys stored, sorted. Values are never listed.
    ///
    /// # Errors
    /// [`PortError::Io`] if the lock is poisoned.
    pub fn keys(&self) -> Result<Vec<String>, PortError> {
        Ok(self.lock()?.keys().cloned().collect())
    }
}

impl SecretStore for MemorySecretStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        Box::pin(ready(self.lock().map(|m| m.get(key).cloned())))
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.lock().map(|mut m| {
            m.insert(key.to_owned(), value);
        })))
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.lock().map(|mut m| {
            m.remove(key);
        })))
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;

    #[test]
    fn debug_never_shows_the_value() {
        let s = SecretValue::new("hunter2");
        assert!(!format!("{s:?}").contains("hunter2"));
        let store = MemorySecretStore::new();
        block_on(store.set("k", s)).unwrap();
        assert!(!format!("{store:?}").contains("hunter2"));
    }

    #[test]
    fn equality_compares_the_values() {
        assert_eq!(SecretValue::new("a"), SecretValue::new("a"));
        assert_ne!(SecretValue::new("a"), SecretValue::new("b"));
    }

    #[test]
    fn memory_store_round_trip_and_replace() {
        let store = MemorySecretStore::new();
        assert!(block_on(store.get("k")).unwrap().is_none());
        block_on(store.set("k", SecretValue::new("one"))).unwrap();
        block_on(store.set("k", SecretValue::new("two"))).unwrap();
        assert_eq!(block_on(store.get("k")).unwrap().unwrap().expose(), "two");
        assert_eq!(store.keys().unwrap(), ["k"]);
    }

    #[test]
    fn deleting_a_missing_key_is_fine_and_clones_share() {
        let store = MemorySecretStore::new();
        let twin = store.clone();
        block_on(store.delete("nope")).unwrap();
        block_on(store.set("k", SecretValue::new("v"))).unwrap();
        assert!(block_on(twin.get("k")).unwrap().is_some());
        block_on(twin.delete("k")).unwrap();
        assert!(block_on(store.get("k")).unwrap().is_none());
    }
}
