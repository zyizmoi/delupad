//! [`NativeSecretStore`]: the OS keychain, or an encrypted file when there is none.

use std::path::PathBuf;

use delu_ports::{PortError, PortFuture, SecretStore, SecretValue};

use crate::error::Error;
use crate::file_secrets::EncryptedFileStore;
use crate::keychain::{KeyringSecretStore, MigratingSecretStore};

/// Where secrets are actually kept. Show this to the user: a file is weaker than a keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SecretBackend {
    /// The operating system's keychain.
    Keychain,
    /// A file encrypted with the user's passphrase.
    EncryptedFile,
}

/// The file to use when the platform has no working keychain.
#[derive(Debug, Clone)]
pub struct FileFallback {
    /// The file. It is created on the first write.
    pub path: PathBuf,
    /// The passphrase that locks it.
    pub passphrase: SecretValue,
}

/// A [`SecretStore`] that uses the OS keychain and, only if allowed, falls back to an
/// encrypted file when the keychain is missing or unusable.
///
/// ```
/// use delu_native::{FileFallback, NativeSecretStore, SecretBackend};
/// use delu_ports::SecretValue;
///
/// // Without a keychain service this asks for the file instead; here the file is used
/// // directly so the example never touches the real keychain.
/// let dir = tempfile::tempdir()?;
/// let store = NativeSecretStore::encrypted_file(FileFallback {
///     path: dir.path().join("secrets.json"),
///     passphrase: SecretValue::new("pw"),
/// });
/// assert_eq!(store.backend(), SecretBackend::EncryptedFile);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub enum NativeSecretStore {
    /// The OS keychain (a [`MigratingSecretStore`] over the current and legacy services).
    Keychain(MigratingSecretStore<KeyringSecretStore, KeyringSecretStore>),
    /// The encrypted-file fallback.
    File(EncryptedFileStore),
}

impl NativeSecretStore {
    /// Opens the platform keychain under `service`, and probes it with one read.
    ///
    /// If it cannot be opened or the probe fails (no Secret Service on a headless Linux box) and
    /// `fallback` is given, the encrypted file is used. Without a fallback the keychain error
    /// is returned: the app must never silently store a key somewhere weaker.
    ///
    /// # Errors
    /// [`Error::Keychain`] or [`Error::NoKeychain`] when there is no usable keychain and no
    /// fallback; [`Error::SecretsFile`] if the fallback file cannot be opened with its
    /// passphrase.
    pub fn open(service: &str, fallback: Option<FileFallback>) -> Result<Self, Error> {
        Self::open_store(
            KeyringSecretStore::platform(service)
                .map(|current| MigratingSecretStore::new(current, None)),
            fallback,
        )
    }

    /// Opens the platform keychain under `service`, migrating each entry from
    /// `legacy_service` on first read (see [`MigratingSecretStore`]). The probe reads the
    /// current service only, so opening never asks the legacy service about anything.
    /// With the encrypted-file fallback there is no service split to migrate: the file
    /// holds one set of names, and entries already in it read as they are.
    ///
    /// # Errors
    /// As [`Self::open`].
    pub fn open_migrating(
        service: &str,
        legacy_service: &str,
        fallback: Option<FileFallback>,
    ) -> Result<Self, Error> {
        Self::open_store(
            KeyringSecretStore::platform_migrating(service, legacy_service),
            fallback,
        )
    }

    fn open_store(
        keychain: Result<MigratingSecretStore<KeyringSecretStore, KeyringSecretStore>, Error>,
        fallback: Option<FileFallback>,
    ) -> Result<Self, Error> {
        let keychain = keychain.and_then(|k| {
            k.current().probe().map_err(|e| match e {
                PortError::Io(m) | PortError::Unsupported(m) => Error::SecretsFile(m),
                other => Error::SecretsFile(other.to_string()),
            })?;
            Ok(k)
        });
        match (keychain, fallback) {
            (Ok(k), _) => Ok(Self::Keychain(k)),
            (Err(_), Some(f)) => {
                let file = EncryptedFileStore::new(f.path, f.passphrase);
                file.check()
                    .map_err(|e| Error::SecretsFile(e.to_string()))?;
                Ok(Self::File(file))
            }
            (Err(e), None) => Err(e),
        }
    }

    /// Uses the encrypted file, with no keychain at all.
    #[must_use]
    pub fn encrypted_file(file: FileFallback) -> Self {
        Self::File(EncryptedFileStore::new(file.path, file.passphrase))
    }

    /// Which backend is in use.
    #[must_use]
    pub fn backend(&self) -> SecretBackend {
        match self {
            Self::Keychain(_) => SecretBackend::Keychain,
            Self::File(_) => SecretBackend::EncryptedFile,
        }
    }
}

impl SecretStore for NativeSecretStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        match self {
            Self::Keychain(s) => s.get(key),
            Self::File(s) => s.get(key),
        }
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        match self {
            Self::Keychain(s) => s.set(key, value),
            Self::File(s) => s.set(key, value),
        }
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        match self {
            Self::Keychain(s) => s.delete(key),
            Self::File(s) => s.delete(key),
        }
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;

    #[test]
    fn the_file_backend_works_through_the_enum() {
        let dir = tempfile::tempdir().unwrap();
        let s = NativeSecretStore::encrypted_file(FileFallback {
            path: dir.path().join("s.json"),
            passphrase: SecretValue::new("pw"),
        });
        assert_eq!(s.backend(), SecretBackend::EncryptedFile);
        block_on(s.set("k", SecretValue::new("v"))).unwrap();
        assert_eq!(block_on(s.get("k")).unwrap().unwrap().expose(), "v");
        block_on(s.delete("k")).unwrap();
        assert!(block_on(s.get("k")).unwrap().is_none());
    }

    /// Opens the real keychain. Run with `--ignored`.
    #[test]
    #[ignore = "uses the real OS keychain"]
    fn open_prefers_the_real_keychain() {
        let s = NativeSecretStore::open("delu-pad-test", None).unwrap();
        assert_eq!(s.backend(), SecretBackend::Keychain);
    }
}
