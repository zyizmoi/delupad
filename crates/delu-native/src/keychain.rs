//! [`KeyringSecretStore`]: a [`SecretStore`] over the OS keychain, through `keyring-core`.
//!
//! One store per platform, chosen at compile time:
//!
//! | Platform | Store |
//! |---|---|
//! | macOS | `apple-native-keyring-store`, "keychain" module (works for unsigned builds) |
//! | Windows | `windows-native-keyring-store` (Credential Manager) |
//! | Linux, BSD | `zbus-secret-service-keyring-store` (pure-Rust Secret Service) |
//! | Android | `android-native-keyring-store` (Keystore-encrypted `SharedPreferences`) |
//!
//! Windows limits one credential blob to about 2.5 KB. An API key fits; a long OAuth token
//! pair may not, and then `set` fails with an I/O error that says so.
//!
//! The service names below carry spaces so a person recognises them in a password prompt or
//! a keyring app. Every platform store Delupad uses takes spaces: the macOS store rejects
//! only an empty service; Windows generic credential target names carry a length limit and
//! no character ban (the store validates non-empty and length only); the Linux Secret
//! Service holds the service as a plain attribute string; and Android's named store keeps
//! one fixed SharedPreferences file and Keystore alias whatever the service is - the
//! service is only part of each entry's id, and the one value it may not contain is that
//! store's divider. [`MigratingSecretStore`] moves an entry from a legacy service to its
//! current one on first read.
//!
//! Keychain calls are blocking and may show an OS prompt. The futures returned here run the
//! call when polled, so spawn them off the UI thread.

use std::collections::HashMap;
use std::sync::Arc;

use delu_ports::{PortError, PortFuture, SecretStore, SecretValue};
use keyring_core::{CredentialStore, Entry};
use zeroize::Zeroizing;

use crate::error::Error;

/// The keychain service holding AI provider keys and ChatGPT sign-in tokens. Its name is
/// what a person sees in the keychain password prompt, so it is the product name, not an
/// identifier.
pub const AI_KEYS_SERVICE: &str = "Delupad AI keys";

/// The service AI provider keys and ChatGPT sign-in tokens were saved under before
/// [`AI_KEYS_SERVICE`]. Read (and migrated) lazily; never written any more.
pub const AI_KEYS_LEGACY_SERVICE: &str = "pad.delu.reader";

/// The keychain service holding the Delu Sync token, git tokens and chosen SSH keys. (The
/// app id `app.delu.pad` is a different name, for the bundle and the package; it does not
/// change.)
pub const SYNC_GIT_SERVICE: &str = "Delupad sync and git";

/// The service the Delu Sync token, git tokens and SSH keys were saved under before
/// [`SYNC_GIT_SERVICE`]. Read (and migrated) lazily; never written any more.
pub const SYNC_GIT_LEGACY_SERVICE: &str = "app.delu.pad";

/// A [`SecretStore`] backed by a `keyring-core` credential store.
///
/// Every secret is saved under one service name, with the key as the user name. Values are
/// written as UTF-8 bytes.
///
/// Tests build it with [`keyring_core::mock::Store`], which keeps secrets in memory:
///
/// ```
/// use delu_native::KeyringSecretStore;
/// use delu_ports::{SecretStore, SecretValue};
/// use futures::executor::block_on;
///
/// let backend = keyring_core::mock::Store::new()?;
/// let store = KeyringSecretStore::new(backend, "delu-pad");
/// block_on(store.set("provider/anthropic", SecretValue::new("sk-1")))?;
/// let got = block_on(store.get("provider/anthropic"))?;
/// assert_eq!(got.as_ref().map(SecretValue::expose), Some("sk-1"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct KeyringSecretStore {
    store: Arc<CredentialStore>,
    service: String,
}

impl KeyringSecretStore {
    /// Uses `store` and saves secrets under the service name `service`.
    ///
    /// The argument is anything that coerces to `Arc<CredentialStore>`, such as the `Arc` a
    /// platform store's `new()` returns.
    pub fn new(store: Arc<CredentialStore>, service: impl Into<String>) -> Self {
        Self {
            store,
            service: service.into(),
        }
    }

    /// The keychain of this platform, with secrets under the service name `service`.
    ///
    /// # Errors
    /// [`Error::Keychain`] if the platform store cannot start (on Linux: no Secret Service on
    /// the session bus), or [`Error::NoKeychain`] on a platform with no store.
    pub fn platform(service: impl Into<String>) -> Result<Self, Error> {
        Ok(Self::new(platform_store()?, service))
    }

    /// The platform keychain as a [`MigratingSecretStore`]: new entries under `service`,
    /// entries left under the legacy service `legacy_service` migrated on first read.
    ///
    /// # Errors
    /// As [`Self::platform`].
    pub fn platform_migrating(
        service: impl Into<String>,
        legacy_service: impl Into<String>,
    ) -> Result<MigratingSecretStore<Self, Self>, Error> {
        let backend = platform_store()?;
        Ok(MigratingSecretStore::new(
            Self::new(backend.clone(), service),
            Some(Self::new(backend, legacy_service)),
        ))
    }

    /// The service name secrets are saved under.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    /// One read of a key that does not exist: succeeds when the keychain is reachable.
    pub(crate) fn probe(&self) -> Result<(), PortError> {
        self.read("delu/probe").map(|_| ())
    }

    /// Deletes every secret saved under this store's service name, and nothing else: the
    /// "Remove Delupad's data" cleanup of the keychain. Returns how many entries went.
    ///
    /// # Errors
    /// A store failure, or [`PortError::Unsupported`] when the platform store cannot list its
    /// entries (Android's cannot).
    pub fn delete_all(&self) -> Result<usize, PortError> {
        // macOS and the Secret Service match the service attribute exactly; Windows searches
        // its target name (`{user}.{service}`) by regex, so the service is matched at its end.
        #[cfg(target_os = "windows")]
        let pattern = format!(r"\.{}$", regex_escape(&self.service));
        #[cfg(target_os = "windows")]
        let spec = HashMap::from([("pattern", pattern.as_str())]);
        #[cfg(not(target_os = "windows"))]
        let spec = HashMap::from([("service", self.service.as_str())]);
        let entries = Entry::search_in_store(&self.store, &spec).map_err(keychain_error)?;
        let mut deleted = 0;
        for entry in entries {
            // Windows' pattern is a suffix match, so it can also reach an
            // entry of another app whose service ends the same way. Verify
            // each hit really is `<key>.<this service>` before deleting it:
            // the stored specifiers rebuild the target name (the store splits
            // it at the last dot, so the pieces are recombined first), and
            // the key is the entry's user name.
            #[cfg(target_os = "windows")]
            if !entry_is_ours(&entry, &self.service) {
                continue;
            }
            match entry.delete_credential() {
                Ok(()) => deleted += 1,
                Err(keyring_core::Error::NoEntry) => {}
                Err(err) => return Err(keychain_error(err)),
            }
        }
        Ok(deleted)
    }

    fn entry(&self, key: &str) -> Result<Entry, PortError> {
        Entry::new_in_store(&self.store, &self.service, key).map_err(keychain_error)
    }

    fn read(&self, key: &str) -> Result<Option<SecretValue>, PortError> {
        match self.entry(key)?.get_secret() {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| PortError::Io("keychain: secret is not valid UTF-8".into()))?;
                Ok(Some(SecretValue::new(text)))
            }
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn write(&self, key: &str, value: &SecretValue) -> Result<(), PortError> {
        self.entry(key)?
            .set_secret(value.expose().as_bytes())
            .map_err(keychain_error)
    }

    fn remove(&self, key: &str) -> Result<(), PortError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error(e)),
        }
    }
}

impl SecretStore for KeyringSecretStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        Box::pin(async move { self.read(key) })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move { self.write(key, &value) })
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move { self.remove(key) })
    }
}

/// On Windows, whether `entry`'s target name is exactly `<key>.<service>` for
/// its stored key: another app's `<key>.x.<service>` must not be deleted on a
/// suffix match.
#[cfg(target_os = "windows")]
fn entry_is_ours(entry: &Entry, service: &str) -> bool {
    let Some((parsed_service, parsed_user)) = entry.get_specifiers() else {
        return false;
    };
    let Ok(attributes) = entry.get_attributes() else {
        return false;
    };
    let Some(key) = attributes.get("username") else {
        return false;
    };
    format!("{parsed_user}.{parsed_service}") == format!("{key}.{service}")
}

/// Escapes the regex characters of `text`: Windows' credential search takes a regex.
#[cfg(target_os = "windows")]
fn regex_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if r"\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Maps a keychain error to a port error. The text names the problem, never a secret.
fn keychain_error(err: keyring_core::Error) -> PortError {
    use keyring_core::Error as K;
    match err {
        K::NoEntry => PortError::NotFound("keychain entry".into()),
        K::TooLong(what, max) => PortError::Io(format!(
            "keychain: {what} is longer than the limit of {max}"
        )),
        K::NoStorageAccess(e) => PortError::Io(format!("keychain is locked or unreachable: {e}")),
        K::NotSupportedByStore(m) => PortError::Unsupported(format!("keychain: {m}")),
        other => PortError::Io(format!("keychain: {other}")),
    }
}

#[cfg(target_os = "macos")]
fn platform_store() -> Result<Arc<CredentialStore>, Error> {
    Ok(apple_native_keyring_store::keychain::Store::new().map_err(Error::Keychain)?)
}

#[cfg(target_os = "windows")]
fn platform_store() -> Result<Arc<CredentialStore>, Error> {
    Ok(windows_native_keyring_store::Store::new().map_err(Error::Keychain)?)
}

#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
fn platform_store() -> Result<Arc<CredentialStore>, Error> {
    Ok(zbus_secret_service_keyring_store::Store::new().map_err(Error::Keychain)?)
}

#[cfg(target_os = "android")]
fn platform_store() -> Result<Arc<CredentialStore>, Error> {
    Ok(android_native_keyring_store::Store::new().map_err(Error::Keychain)?)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "android"
)))]
fn platform_store() -> Result<Arc<CredentialStore>, Error> {
    Err(Error::NoKeychain)
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;
    use keyring_core::mock;

    use super::*;

    fn store() -> KeyringSecretStore {
        KeyringSecretStore::new(mock::Store::new().unwrap(), "delu-test")
    }

    #[test]
    fn round_trip_replace_and_delete() {
        let s = store();
        assert!(block_on(s.get("k")).unwrap().is_none());
        block_on(s.set("k", SecretValue::new("one"))).unwrap();
        block_on(s.set("k", SecretValue::new("two"))).unwrap();
        assert_eq!(block_on(s.get("k")).unwrap().unwrap().expose(), "two");
        block_on(s.delete("k")).unwrap();
        assert!(block_on(s.get("k")).unwrap().is_none());
        block_on(s.delete("k")).unwrap();
    }

    #[test]
    fn keys_are_separate_and_unicode_values_survive() {
        let s = store();
        block_on(s.set("provider/a", SecretValue::new("sk-\u{00e9}\u{4e2d}"))).unwrap();
        block_on(s.set("provider/b", SecretValue::new("b"))).unwrap();
        assert_eq!(
            block_on(s.get("provider/a")).unwrap().unwrap().expose(),
            "sk-\u{00e9}\u{4e2d}"
        );
        assert_eq!(
            block_on(s.get("provider/b")).unwrap().unwrap().expose(),
            "b"
        );
    }

    #[test]
    fn a_failing_keychain_is_an_error_not_a_panic() {
        let backend: Arc<CredentialStore> = mock::Store::new().unwrap();
        let s = KeyringSecretStore::new(backend.clone(), "delu-test");
        block_on(s.set("k", SecretValue::new("v"))).unwrap();
        let entry = Entry::new_in_store(&backend, "delu-test", "k").unwrap();
        let cred: &mock::Cred = entry.as_any().downcast_ref().unwrap();
        cred.set_error(keyring_core::Error::NoStorageAccess("locked".into()));
        let err = block_on(s.get("k")).unwrap_err();
        assert!(
            matches!(&err, PortError::Io(m) if m.contains("locked")),
            "{err}"
        );
    }

    #[test]
    fn non_utf8_secrets_are_reported() {
        let backend: Arc<CredentialStore> = mock::Store::new().unwrap();
        let s = KeyringSecretStore::new(backend.clone(), "delu-test");
        Entry::new_in_store(&backend, "delu-test", "k")
            .unwrap()
            .set_secret(&[0xff, 0xfe])
            .unwrap();
        assert!(matches!(block_on(s.get("k")), Err(PortError::Io(_))));
    }

    #[test]
    fn delete_all_removes_only_this_services_entries() {
        let backend: Arc<CredentialStore> = mock::Store::new().unwrap();
        let ours = KeyringSecretStore::new(backend.clone(), "delu-test-app");
        let other = KeyringSecretStore::new(backend, "another-app");
        block_on(ours.set("provider/anthropic", SecretValue::new("sk-1"))).unwrap();
        block_on(ours.set("chatgpt/tokens", SecretValue::new("tokens"))).unwrap();
        block_on(other.set("delu-sync/vault/identity", SecretValue::new("keep"))).unwrap();
        assert_eq!(ours.delete_all().unwrap(), 2);
        assert!(block_on(ours.get("provider/anthropic")).unwrap().is_none());
        assert!(block_on(ours.get("chatgpt/tokens")).unwrap().is_none());
        assert_eq!(
            block_on(other.get("delu-sync/vault/identity"))
                .unwrap()
                .unwrap()
                .expose(),
            "keep",
            "another app's item is never touched"
        );
        // Nothing left is not an error.
        assert_eq!(ours.delete_all().unwrap(), 0);
    }

    #[test]
    fn debug_shows_the_service_not_secrets() {
        let s = store();
        block_on(s.set("k", SecretValue::new("TOPSECRET"))).unwrap();
        let shown = format!("{s:?}");
        assert!(shown.contains("delu-test") && !shown.contains("TOPSECRET"));
    }

    /// Talks to the real OS keychain: it may prompt, and it needs a logged-in session.
    /// Run with `cargo test -p delu-native -- --ignored keychain`.
    #[test]
    #[ignore = "uses the real OS keychain"]
    fn real_keychain_round_trip() {
        let s = KeyringSecretStore::platform("delu-pad-test").unwrap();
        let key = "test/round-trip";
        block_on(s.set(key, SecretValue::new("value"))).unwrap();
        assert_eq!(block_on(s.get(key)).unwrap().unwrap().expose(), "value");
        block_on(s.delete(key)).unwrap();
        assert!(block_on(s.get(key)).unwrap().is_none());
    }
}
