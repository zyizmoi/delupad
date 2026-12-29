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
    /// Every store opened for the same pair of names in this process shares one
    /// [`MigrationSeen`], so the legacy service is asked at most once per name per
    /// process however many instances or windows the app opens.
    ///
    /// # Errors
    /// As [`Self::platform`].
    pub fn platform_migrating(
        service: impl Into<String>,
        legacy_service: impl Into<String>,
    ) -> Result<MigratingSecretStore<Self, Self>, Error> {
        let backend = platform_store()?;
        let service = service.into();
        let legacy_service = legacy_service.into();
        let seen = shared_seen(&service, &legacy_service);
        Ok(MigratingSecretStore::with_seen(
            Self::new(backend.clone(), service),
            Some(Self::new(backend, legacy_service)),
            seen,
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

/// What one session learned about a name's legacy entry, so the legacy service is asked
/// about each name at most once and an unmigrated entry or a refused removal is never
/// re-asked (which would prompt again). A refused read is not remembered: see
/// [`LegacyAttempt::Denied`]. One entry per secret name; the app's names are a fixed small set
/// (provider keys, sync and git tokens), so the map stays small.
#[derive(Debug, Clone)]
enum LegacyAttempt {
    /// The legacy service holds nothing under this name (a miss, a migrated entry, a saved
    /// or removed one).
    Miss,
    /// A removal of this name was refused (the current or the legacy delete): the name
    /// reads as that error until a removal succeeds, so a leftover entry is never hidden.
    /// A refused legacy *read* is not remembered here: a person pressing Try again asks
    /// again, and nothing asks by itself (the app holds its automatic reads after a
    /// denial).
    Denied(PortError),
    /// The legacy value was read but could not be moved (the write to the current service
    /// failed, or the read-back did not match): this session returns it from memory and
    /// the legacy entry stays put.
    Unmigrated(SecretValue),
}

/// What the stores of one renamed service pair remember together: each name's
/// [`LegacyAttempt`], plus the lock that lets only one read at a time ask the legacy
/// service (concurrent readers wait as a pending future, never as a blocked thread, and
/// the lock is re-checked against the current service once held, so a reader that waited
/// behind a finished move reads the moved entry instead of asking again). Cloneable:
/// clones share both. [`KeyringSecretStore::platform_migrating`] hands out the one shared
/// instance per service-name pair in this process; [`MigratingSecretStore::new`] makes a
/// private one.
#[derive(Debug, Default, Clone)]
pub struct MigrationSeen {
    attempts: Arc<std::sync::Mutex<HashMap<String, LegacyAttempt>>>,
    move_lock: Arc<futures::lock::Mutex<()>>,
}

impl MigrationSeen {
    /// An empty remembered set with its own move lock.
    pub fn new() -> Self {
        Self::default()
    }

    fn remembered(&self, key: &str) -> Option<LegacyAttempt> {
        self.attempts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(key)
            .cloned()
    }

    fn remember(&self, key: &str, attempt: LegacyAttempt) {
        self.attempts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_owned(), attempt);
    }
}

/// The one [`MigrationSeen`] per service-name pair in this process (the app's renamed
/// pairs, plus any throwaway pairs a test opens). Bounded by the distinct pairs opened.
fn shared_seen(service: &str, legacy: &str) -> MigrationSeen {
    static REGISTRY: std::sync::LazyLock<
        std::sync::Mutex<HashMap<(String, String), MigrationSeen>>,
    > = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));
    REGISTRY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry((service.to_owned(), legacy.to_owned()))
        .or_default()
        .clone()
}

/// A [`SecretStore`] over a current service and, optionally, the legacy service a renamed
/// service migrates entries from. The one migration path every renamed store shares:
///
/// - A read asks the current service first; the current entry always wins. Only a miss
///   asks the legacy service, at most once per name per session: the remembered answers
///   live in a [`MigrationSeen`] shared by every instance of the pair (see
///   [`KeyringSecretStore::platform_migrating`]), and one move at a time asks the legacy
///   service, so concurrent readers of one name cannot both ask.
/// - A legacy value is written to the current service, read back to verify, and only
///   then deleted from the legacy service. A failed write returns the legacy value and
///   keeps the legacy entry; a failed read-back also deletes the unverified current
///   entry, so it can never shadow the intact legacy one: a key is never lost to a
///   rename.
/// - A save writes the current service and removes the legacy entry of that name; a
///   removal removes both, so a removed key can never come back. If that legacy removal
///   on a save is refused, the save still stands (the current entry wins every read) and
///   the leftover is cleared by "Remove Delupad's data", which deletes every service
///   outright. A removal whose either delete is refused instead reports the failure and
///   remembers it as refused (never as gone): reads keep failing rather than hiding a
///   leftover entry, and removing again retries both deletes.
///
/// With no legacy service a plain pass-through to the current one.
#[derive(Debug)]
pub struct MigratingSecretStore<N, L> {
    current: N,
    legacy: Option<L>,
    seen: MigrationSeen,
}

impl<N, L> MigratingSecretStore<N, L> {
    /// Stores under `current`; when `legacy` is given, migrates its entries on first read.
    /// The store remembers legacy answers privately; use [`Self::with_seen`] (or
    /// [`KeyringSecretStore::platform_migrating`]) when several instances of one pair
    /// must share that memory.
    pub fn new(current: N, legacy: Option<L>) -> Self {
        Self::with_seen(current, legacy, MigrationSeen::new())
    }

    /// Stores under `current`, remembering legacy answers in the shared `seen`.
    pub fn with_seen(current: N, legacy: Option<L>, seen: MigrationSeen) -> Self {
        Self {
            current,
            legacy,
            seen,
        }
    }

    /// The current service's store (the one the open probe reads).
    pub(crate) fn current(&self) -> &N {
        &self.current
    }

    fn remembered(&self, key: &str) -> Option<LegacyAttempt> {
        self.seen.remembered(key)
    }

    fn remember(&self, key: &str, attempt: LegacyAttempt) {
        if self.legacy.is_none() {
            return;
        }
        self.seen.remember(key, attempt);
    }
}

impl<N: SecretStore + Send + Sync, L: SecretStore + Send + Sync> SecretStore
    for MigratingSecretStore<N, L>
{
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        Box::pin(async move {
            match self.current.get(key).await {
                Ok(Some(value)) => return Ok(Some(value)),
                Ok(None) => {}
                Err(err) => return Err(err),
            }
            let Some(legacy) = &self.legacy else {
                return Ok(None);
            };
            // One move at a time for this pair: a concurrent reader of the same name
            // waits here as a pending future instead of asking the legacy service too.
            // The guard is held across the asks below, but it is an async lock (no thread
            // blocks on it) and no std mutex guard is held across any await.
            let _moving = self.seen.move_lock.lock().await;
            // Whoever moved (or saved) the entry while this read waited is seen here.
            match self.current.get(key).await {
                Ok(Some(value)) => return Ok(Some(value)),
                Ok(None) => {}
                Err(err) => return Err(err),
            }
            if let Some(attempt) = self.remembered(key) {
                return match attempt {
                    LegacyAttempt::Miss => Ok(None),
                    LegacyAttempt::Unmigrated(value) => Ok(Some(value)),
                    LegacyAttempt::Denied(err) => Err(err),
                };
            }
            match legacy.get(key).await {
                // Not remembered: the next read asks again (a person's retry), so a denied
                // prompt is never a dead end that only a restart clears.
                Err(err) => Err(err),
                Ok(None) => {
                    self.remember(key, LegacyAttempt::Miss);
                    Ok(None)
                }
                Ok(Some(value)) => {
                    let wrote = self.current.set(key, value.clone()).await.is_ok();
                    let migrated = wrote
                        && matches!(self.current.get(key).await, Ok(Some(back)) if back == value);
                    if migrated {
                        // Verified in the current service, so it wins every later read
                        // even if this delete is refused.
                        let _ = legacy.delete(key).await;
                        self.remember(key, LegacyAttempt::Miss);
                    } else {
                        if wrote {
                            // Never leave an unverified entry to shadow the intact
                            // legacy one in later reads or sessions.
                            let _ = self.current.delete(key).await;
                        }
                        self.remember(key, LegacyAttempt::Unmigrated(value.clone()));
                    }
                    Ok(Some(value))
                }
            }
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.current.set(key, value).await?;
            self.remember(key, LegacyAttempt::Miss);
            if let Some(legacy) = &self.legacy {
                let _ = legacy.delete(key).await;
            }
            Ok(())
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            let mut failure = None;
            if let Err(err) = self.current.delete(key).await {
                failure = Some(err);
            }
            if let Some(legacy) = &self.legacy
                && let Err(err) = legacy.delete(key).await
            {
                failure = failure.or(Some(err));
            }
            // Never remember "gone" for a removal that did not happen: reads keep
            // reporting the refusal (not a resurrection, not a silent absence) and
            // a later removal here retries both deletes.
            if let Some(err) = failure {
                self.remember(key, LegacyAttempt::Denied(err.clone()));
                Err(err)
            } else {
                self.remember(key, LegacyAttempt::Miss);
                Ok(())
            }
        })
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
        // A cancelled prompt of the Secret Service is "no access". The macOS keychain has no
        // case of its own for one: it is among the platform failures, which elsewhere may pass
        // by themselves and are tried again.
        K::NoStorageAccess(e) => {
            PortError::Locked(format!("keychain is locked or unreachable: {e}"))
        }
        K::PlatformFailure(e) if cfg!(target_os = "macos") => {
            PortError::Locked(format!("keychain did not answer: {e}"))
        }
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
            matches!(&err, PortError::Locked(m) if m.contains("locked")),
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

    /// A clockable store pair for [`MigratingSecretStore`] tests: the map and the read
    /// count stay reachable after the store moves in, so a test can seed a service,
    /// refuse its reads or writes, or make its reads disagree with what was written.
    #[derive(Default)]
    #[allow(
        clippy::struct_excessive_bools,
        reason = "a test double whose failure switches are the point"
    )]
    struct FakeStore {
        data: Arc<std::sync::Mutex<HashMap<String, String>>>,
        reads: Arc<std::sync::Mutex<usize>>,
        fail_get: bool,
        fail_set: bool,
        fail_delete: bool,
        corrupt_reads: bool,
        slow_get_ms: u64,
    }

    impl FakeStore {
        fn seeded(pairs: &[(&str, &str)]) -> Self {
            let store = Self::default();
            for (key, value) in pairs {
                store
                    .data
                    .lock()
                    .unwrap()
                    .insert((*key).to_owned(), (*value).to_owned());
            }
            store
        }

        fn get_count(&self) -> usize {
            *self.reads.lock().unwrap()
        }

        fn value(&self, key: &str) -> Option<String> {
            self.data.lock().unwrap().get(key).cloned()
        }
    }

    impl SecretStore for FakeStore {
        fn get<'a>(
            &'a self,
            key: &'a str,
        ) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
            Box::pin(async move {
                *self.reads.lock().unwrap() += 1;
                if self.fail_get {
                    return Err(PortError::Io("prompt refused".into()));
                }
                if self.slow_get_ms > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(self.slow_get_ms));
                }
                Ok(self.data.lock().unwrap().get(key).cloned().map(|value| {
                    if self.corrupt_reads {
                        SecretValue::new("something else")
                    } else {
                        SecretValue::new(value)
                    }
                }))
            })
        }

        fn set<'a>(
            &'a self,
            key: &'a str,
            value: SecretValue,
        ) -> PortFuture<'a, Result<(), PortError>> {
            Box::pin(async move {
                if self.fail_set {
                    return Err(PortError::Io("write refused".into()));
                }
                self.data
                    .lock()
                    .unwrap()
                    .insert(key.to_owned(), value.expose().to_owned());
                Ok(())
            })
        }

        fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
            Box::pin(async move {
                if self.fail_delete {
                    return Err(PortError::Io("delete refused".into()));
                }
                self.data.lock().unwrap().remove(key);
                Ok(())
            })
        }
    }

    fn migrating(
        current: FakeStore,
        legacy: FakeStore,
    ) -> MigratingSecretStore<FakeStore, FakeStore> {
        MigratingSecretStore::new(current, Some(legacy))
    }

    #[test]
    fn a_legacy_entry_migrates_on_first_read() {
        let current = FakeStore::default();
        let legacy = FakeStore::seeded(&[("k", "old")]);
        let store = migrating(current, legacy);
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("old"));
        assert_eq!(store.current.value("k").as_deref(), Some("old"));
        assert_eq!(store.legacy.as_ref().unwrap().value("k"), None);
        // The second read is served by the current service: no second legacy lookup.
        let _ = block_on(store.get("k")).unwrap();
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 1);
    }

    #[test]
    fn a_failed_migration_write_keeps_and_returns_the_legacy_value() {
        let current = FakeStore {
            fail_set: true,
            ..FakeStore::default()
        };
        let store = migrating(current, FakeStore::seeded(&[("k", "old")]));
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("old"), "never lose a key");
        assert_eq!(store.current.value("k"), None);
        assert_eq!(
            store.legacy.as_ref().unwrap().value("k").as_deref(),
            Some("old")
        );
        // Asked once: the remembered legacy value answers the next read.
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("old"));
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 1);
    }

    #[test]
    fn a_failed_verification_keeps_and_returns_the_legacy_value() {
        let current = FakeStore {
            corrupt_reads: true,
            ..FakeStore::default()
        };
        let store = migrating(current, FakeStore::seeded(&[("k", "old")]));
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("old"));
        assert_eq!(
            store.legacy.as_ref().unwrap().value("k").as_deref(),
            Some("old")
        );
        // The unverified current entry is deleted, so it cannot shadow the legacy one.
        assert_eq!(store.current.value("k"), None);
    }

    #[test]
    fn a_refused_legacy_read_asks_again_on_the_next_read() {
        let legacy = FakeStore {
            fail_get: true,
            ..FakeStore::seeded(&[("k", "old")])
        };
        let store = migrating(FakeStore::default(), legacy);
        let first = block_on(store.get("k")).unwrap_err();
        assert!(
            matches!(&first, PortError::Io(m) if m.contains("refused")),
            "{first}"
        );
        // Not remembered: a person's retry asks the legacy service again (the app
        // holds its own automatic reads after a denial, so nothing loops by itself).
        assert_eq!(block_on(store.get("k")).unwrap_err(), first);
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 2);
        assert_eq!(
            store.legacy.as_ref().unwrap().value("k").as_deref(),
            Some("old")
        );
    }

    #[test]
    fn the_current_entry_wins_and_the_legacy_service_is_not_asked() {
        let store = migrating(
            FakeStore::seeded(&[("k", "new")]),
            FakeStore::seeded(&[("k", "old")]),
        );
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("new"));
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 0);
    }

    #[test]
    fn a_legacy_miss_is_asked_once_per_name() {
        let legacy = FakeStore::default();
        let store = migrating(FakeStore::default(), legacy);
        assert!(block_on(store.get("k")).unwrap().is_none());
        // Even if an entry appears under the legacy service later in the session, the
        // name is not asked about again.
        store
            .legacy
            .as_ref()
            .unwrap()
            .data
            .lock()
            .unwrap()
            .insert("k".into(), "late".into());
        assert!(block_on(store.get("k")).unwrap().is_none());
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 1);
    }

    #[test]
    fn saving_writes_the_current_service_and_removes_the_legacy_entry() {
        let store = migrating(FakeStore::default(), FakeStore::seeded(&[("k", "old")]));
        block_on(store.set("k", SecretValue::new("fresh"))).unwrap();
        assert_eq!(store.current.value("k").as_deref(), Some("fresh"));
        assert_eq!(store.legacy.as_ref().unwrap().value("k"), None);
    }

    #[test]
    fn removing_clears_both_services_and_the_key_stays_gone() {
        let store = migrating(
            FakeStore::seeded(&[("k", "new")]),
            FakeStore::seeded(&[("k", "old")]),
        );
        block_on(store.delete("k")).unwrap();
        assert_eq!(store.current.value("k"), None);
        assert_eq!(store.legacy.as_ref().unwrap().value("k"), None);
        assert!(block_on(store.get("k")).unwrap().is_none());
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 0);
    }

    #[test]
    fn a_refused_legacy_delete_on_remove_is_reported_and_can_be_retried() {
        let legacy = FakeStore {
            fail_delete: true,
            ..FakeStore::seeded(&[("k", "old")])
        };
        let mut store = migrating(FakeStore::seeded(&[("k", "new")]), legacy);
        let err = block_on(store.delete("k")).unwrap_err();
        assert!(
            matches!(&err, PortError::Io(m) if m.contains("delete refused")),
            "{err}"
        );
        // Not remembered as gone: the next read reports the refusal instead of a
        // silent absence, and the legacy entry is still there to remove.
        let read_err = block_on(store.get("k")).unwrap_err();
        assert_eq!(read_err, err);
        assert_eq!(store.current.value("k"), None);
        assert_eq!(
            store.legacy.as_ref().unwrap().value("k").as_deref(),
            Some("old")
        );
        // Removing again retries both deletes; once they succeed the key stays gone.
        store.legacy.as_mut().unwrap().fail_delete = false;
        block_on(store.delete("k")).unwrap();
        assert_eq!(store.legacy.as_ref().unwrap().value("k"), None);
        assert!(block_on(store.get("k")).unwrap().is_none());
        // The legacy service was never read at all: the remembered refusal (then the
        // remembered removal) answered every read.
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 0);
    }

    #[test]
    fn a_refused_current_delete_on_remove_is_reported_and_the_entry_stays() {
        let current = FakeStore {
            fail_delete: true,
            ..FakeStore::seeded(&[("k", "new")])
        };
        let store = migrating(current, FakeStore::seeded(&[("k", "old")]));
        let err = block_on(store.delete("k")).unwrap_err();
        assert!(
            matches!(&err, PortError::Io(m) if m.contains("delete refused")),
            "{err}"
        );
        // Both deletes were attempted: the legacy entry went, the refused current
        // entry is still there and still reads as itself (never "gone").
        assert_eq!(store.legacy.as_ref().unwrap().value("k"), None);
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("new"));
    }

    #[test]
    fn a_refused_legacy_delete_after_migration_keeps_the_current_entry_winning() {
        let legacy = FakeStore {
            fail_delete: true,
            ..FakeStore::seeded(&[("k", "old")])
        };
        let store = migrating(FakeStore::default(), legacy);
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("old"));
        assert_eq!(store.current.value("k").as_deref(), Some("old"));
        assert_eq!(
            store.legacy.as_ref().unwrap().value("k").as_deref(),
            Some("old")
        );
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("old"));
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 1);
    }

    #[test]
    fn a_refused_legacy_delete_after_a_save_keeps_the_saved_value() {
        let legacy = FakeStore {
            fail_delete: true,
            ..FakeStore::seeded(&[("k", "old")])
        };
        let store = migrating(FakeStore::default(), legacy);
        block_on(store.set("k", SecretValue::new("fresh"))).unwrap();
        let got = block_on(store.get("k"))
            .unwrap()
            .map(|v| v.expose().to_owned());
        assert_eq!(got.as_deref(), Some("fresh"));
    }

    #[test]
    fn two_instances_sharing_seen_ask_the_legacy_service_once() {
        // Two store instances over the same two services (a second window's store),
        // sharing one MigrationSeen as platform_migrating hands out per pair: both
        // wrappers of a service share its backend map and read counter.
        type Backend = Arc<std::sync::Mutex<HashMap<String, String>>>;
        let current_data: Backend = Arc::default();
        let legacy_data: Backend = Arc::new(std::sync::Mutex::new(HashMap::from([(
            "k".to_owned(),
            "old".to_owned(),
        )])));
        let legacy_reads = Arc::new(std::sync::Mutex::new(0usize));
        let current = |data: &Backend| FakeStore {
            data: Arc::clone(data),
            ..FakeStore::default()
        };
        let legacy = |data: &Backend| FakeStore {
            data: Arc::clone(data),
            reads: Arc::clone(&legacy_reads),
            fail_get: true,
            ..FakeStore::default()
        };
        let seen = MigrationSeen::new();
        let first = MigratingSecretStore::with_seen(
            current(&current_data),
            Some(legacy(&legacy_data)),
            seen.clone(),
        );
        let second = MigratingSecretStore::with_seen(
            current(&current_data),
            Some(legacy(&legacy_data)),
            seen,
        );
        let first_err = block_on(first.get("k")).unwrap_err();
        assert_eq!(block_on(second.get("k")).unwrap_err(), first_err);
        assert_eq!(
            *legacy_reads.lock().unwrap(),
            2,
            "a refused read is asked again by the next reader, on either instance"
        );
    }

    #[test]
    fn concurrent_reads_of_one_name_ask_the_legacy_service_once() {
        let legacy = FakeStore {
            slow_get_ms: 150,
            ..FakeStore::seeded(&[("k", "old")])
        };
        let store = Arc::new(migrating(FakeStore::default(), legacy));
        let results: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..2)
                .map(|_| {
                    let store = Arc::clone(&store);
                    scope.spawn(move || {
                        block_on(store.get("k"))
                            .unwrap()
                            .map_or_default(|v| v.expose().to_owned())
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(results, ["old", "old"]);
        assert_eq!(store.legacy.as_ref().unwrap().get_count(), 1);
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
