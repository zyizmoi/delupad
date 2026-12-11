//! [`EncryptedFileStore`]: secrets in one passphrase-encrypted file, for machines with no OS
//! keychain (a bare window manager or a headless box on Linux).
//!
//! The file is JSON: a version, the Argon2id cost settings, a random salt, a random 24-byte
//! nonce and the ciphertext (XChaCha20-Poly1305) of a JSON map from key to secret. A wrong
//! passphrase and a damaged file both fail authentication, so they look the same. The file is
//! replaced atomically and, on Unix, readable by its owner only (mode 0600). Every write
//! uses a fresh nonce.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use delu_ports::{PortError, PortFuture, SecretStore, SecretValue};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::atomic::{Access, write_atomic_as};

const VERSION: u32 = 1;
const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
/// Binds the ciphertext to this file format.
const AAD: &[u8] = b"delu-pad secrets v1";

/// Argon2id cost settings.
///
/// The defaults follow the OWASP minimum for Argon2id: 19 MiB, 2 passes, 1 lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    /// Memory in KiB.
    pub memory_kib: u32,
    /// Number of passes.
    pub iterations: u32,
    /// Degree of parallelism.
    pub lanes: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            memory_kib: 19 * 1024,
            iterations: 2,
            lanes: 1,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct FileDoc {
    version: u32,
    kdf: KdfParams,
    salt: String,
    nonce: String,
    ciphertext: String,
}

type Secrets = BTreeMap<String, Zeroizing<String>>;

/// A [`SecretStore`] over an encrypted file.
///
/// ```
/// use delu_native::EncryptedFileStore;
/// use delu_ports::{SecretStore, SecretValue};
/// use futures::executor::block_on;
///
/// let dir = tempfile::tempdir()?;
/// let path = dir.path().join("secrets.json");
/// let store = EncryptedFileStore::new(&path, SecretValue::new("correct horse"));
/// block_on(store.set("provider/anthropic", SecretValue::new("sk-1")))?;
/// let got = block_on(store.get("provider/anthropic"))?;
/// assert_eq!(got.as_ref().map(SecretValue::expose), Some("sk-1"));
/// // The key is not in the file in the clear.
/// assert!(!std::fs::read_to_string(&path)?.contains("sk-1"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct EncryptedFileStore {
    path: PathBuf,
    passphrase: SecretValue,
    kdf: KdfParams,
    /// Serialises read-modify-write cycles in this process, and holds the key derived last:
    /// Argon2 costs 19 MiB and tens of milliseconds, so it runs once per salt, not per read.
    gate: Mutex<Option<CachedKey>>,
}

/// A derived key and the salt and costs it came from.
struct CachedKey {
    salt: Vec<u8>,
    kdf: KdfParams,
    key: Zeroizing<[u8; KEY_LEN]>,
}

impl std::fmt::Debug for CachedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CachedKey(..)")
    }
}

impl EncryptedFileStore {
    /// A store in the file at `path`, locked with `passphrase`. The file is created on the
    /// first write, with its folder if needed.
    pub fn new(path: impl Into<PathBuf>, passphrase: SecretValue) -> Self {
        Self::with_params(path, passphrase, KdfParams::default())
    }

    /// Like [`EncryptedFileStore::new`] with explicit Argon2id costs for a new file. An
    /// existing file keeps the costs it was written with.
    pub fn with_params(path: impl Into<PathBuf>, passphrase: SecretValue, kdf: KdfParams) -> Self {
        Self {
            path: path.into(),
            passphrase,
            kdf,
            gate: Mutex::new(None),
        }
    }

    /// The file this store reads and writes.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn io(msg: impl std::fmt::Display) -> PortError {
        PortError::Io(format!("secrets file: {msg}"))
    }

    /// The key for `salt` and `kdf`: the cached one when they match, else derived and cached.
    fn key_for(
        &self,
        cache: &mut Option<CachedKey>,
        salt: &[u8],
        kdf: KdfParams,
    ) -> Result<Zeroizing<[u8; KEY_LEN]>, PortError> {
        if let Some(c) = cache.as_ref().filter(|c| c.salt == salt && c.kdf == kdf) {
            return Ok(c.key.clone());
        }
        let key = derive_key(&self.passphrase, salt, kdf)?;
        *cache = Some(CachedKey {
            salt: salt.to_vec(),
            kdf,
            key: key.clone(),
        });
        Ok(key)
    }

    /// Opens the file: the key, the doc's salt and costs, and the secrets inside.
    fn open(&self, cache: &mut Option<CachedKey>) -> Result<Unlocked, PortError> {
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut salt = vec![0u8; SALT_LEN];
                getrandom::fill(&mut salt).map_err(Self::io)?;
                let key = self.key_for(cache, &salt, self.kdf)?;
                return Ok(Unlocked {
                    key,
                    salt,
                    kdf: self.kdf,
                    secrets: Secrets::new(),
                });
            }
            Err(e) => return Err(Self::io(e)),
        };
        let doc: FileDoc =
            serde_json::from_slice(&bytes).map_err(|_| Self::io("not a secrets file"))?;
        if doc.version != VERSION {
            return Err(Self::io(format!("unsupported version {}", doc.version)));
        }
        let salt = from_hex(&doc.salt).ok_or_else(|| Self::io("damaged salt"))?;
        let nonce = from_hex(&doc.nonce).ok_or_else(|| Self::io("damaged nonce"))?;
        let ciphertext = from_hex(&doc.ciphertext).ok_or_else(|| Self::io("damaged data"))?;
        let nonce = XNonce::try_from(nonce.as_slice()).map_err(|_| Self::io("damaged nonce"))?;
        let key = self.key_for(cache, &salt, doc.kdf)?;
        let plain = cipher(&key)?
            .decrypt(
                &nonce,
                Payload {
                    msg: &ciphertext,
                    aad: AAD,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Self::io("wrong passphrase or damaged file"))?;
        let secrets: Secrets =
            serde_json::from_slice(&plain).map_err(|_| Self::io("damaged contents"))?;
        Ok(Unlocked {
            key,
            salt,
            kdf: doc.kdf,
            secrets,
        })
    }

    /// Encrypts `u.secrets` with a fresh nonce and replaces the file.
    fn save(&self, u: &Unlocked) -> Result<(), PortError> {
        let plain = Zeroizing::new(serde_json::to_vec(&u.secrets).map_err(Self::io)?);
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(Self::io)?;
        let ciphertext = cipher(&u.key)?
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &plain,
                    aad: AAD,
                },
            )
            .map_err(|_| Self::io("encryption failed"))?;
        let doc = FileDoc {
            version: VERSION,
            kdf: u.kdf,
            salt: to_hex(&u.salt),
            nonce: to_hex(&nonce),
            ciphertext: to_hex(&ciphertext),
        };
        let json = serde_json::to_vec_pretty(&doc).map_err(Self::io)?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(Self::io)?;
        }
        // Created owner-only from the start, never readable by others even for a moment.
        write_atomic_as(&self.path, &json, Access::Private).map_err(Self::io)?;
        owner_only(&self.path).map_err(Self::io)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Option<CachedKey>>, PortError> {
        self.gate.lock().map_err(|_| Self::io("lock poisoned"))
    }

    fn read(&self, key: &str) -> Result<Option<SecretValue>, PortError> {
        let mut g = self.lock()?;
        Ok(self
            .open(&mut g)?
            .secrets
            .get(key)
            .map(|v| SecretValue::new(v.as_str())))
    }

    fn write(&self, key: &str, value: &SecretValue) -> Result<(), PortError> {
        let mut g = self.lock()?;
        let mut u = self.open(&mut g)?;
        u.secrets
            .insert(key.to_owned(), Zeroizing::new(value.expose().to_owned()));
        self.save(&u)
    }

    fn remove(&self, key: &str) -> Result<(), PortError> {
        let mut g = self.lock()?;
        if !self.path.exists() {
            return Ok(());
        }
        let mut u = self.open(&mut g)?;
        if u.secrets.remove(key).is_some() {
            self.save(&u)?;
        }
        Ok(())
    }

    /// Checks that the passphrase opens the file (a missing file is fine).
    pub(crate) fn check(&self) -> Result<(), PortError> {
        let mut g = self.lock()?;
        self.open(&mut g).map(|_| ())
    }
}

struct Unlocked {
    key: Zeroizing<[u8; KEY_LEN]>,
    salt: Vec<u8>,
    kdf: KdfParams,
    secrets: Secrets,
}

fn derive_key(
    passphrase: &SecretValue,
    salt: &[u8],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, PortError> {
    let params = Params::new(kdf.memory_kib, kdf.iterations, kdf.lanes, Some(KEY_LEN))
        .map_err(|e| PortError::Io(format!("secrets file: bad key settings: {e}")))?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.expose().as_bytes(), salt, key.as_mut())
        .map_err(|e| PortError::Io(format!("secrets file: key derivation failed: {e}")))?;
    Ok(key)
}

fn cipher(key: &[u8; KEY_LEN]) -> Result<XChaCha20Poly1305, PortError> {
    XChaCha20Poly1305::new_from_slice(key)
        .map_err(|_| PortError::Io("secrets file: bad key length".into()))
}

#[cfg(unix)]
fn owner_only(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn owner_only(_path: &Path) -> std::io::Result<()> {
    // The per-user profile folder is already private on Windows.
    Ok(())
}

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

impl SecretStore for EncryptedFileStore {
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

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;

    /// Cheap costs so the tests stay fast in debug builds.
    const FAST: KdfParams = KdfParams {
        memory_kib: 64,
        iterations: 1,
        lanes: 1,
    };

    fn store(dir: &Path, pass: &str) -> EncryptedFileStore {
        EncryptedFileStore::with_params(dir.join("sub/secrets.json"), SecretValue::new(pass), FAST)
    }

    #[test]
    fn round_trip_across_instances_and_the_file_hides_values() {
        let dir = tempfile::tempdir().unwrap();
        let a = store(dir.path(), "pw");
        block_on(a.set("provider/x", SecretValue::new("sk-PLAIN-1"))).unwrap();
        block_on(a.set("provider/y", SecretValue::new("sk-PLAIN-2"))).unwrap();
        let b = store(dir.path(), "pw");
        assert_eq!(
            block_on(b.get("provider/x")).unwrap().unwrap().expose(),
            "sk-PLAIN-1"
        );
        assert!(block_on(b.get("missing")).unwrap().is_none());
        let raw = fs::read_to_string(b.path()).unwrap();
        assert!(!raw.contains("PLAIN") && !raw.contains("provider"));
    }

    #[test]
    fn wrong_passphrase_fails_and_never_reveals_anything() {
        let dir = tempfile::tempdir().unwrap();
        block_on(store(dir.path(), "right").set("k", SecretValue::new("v"))).unwrap();
        let err = block_on(store(dir.path(), "wrong").get("k")).unwrap_err();
        assert!(
            matches!(&err, PortError::Io(m) if m.contains("wrong passphrase")),
            "{err}"
        );
        // A wrong passphrase must not overwrite the file either.
        assert!(block_on(store(dir.path(), "wrong").set("k2", SecretValue::new("v"))).is_err());
        assert_eq!(
            block_on(store(dir.path(), "right").get("k"))
                .unwrap()
                .unwrap()
                .expose(),
            "v"
        );
    }

    #[test]
    fn every_write_uses_a_fresh_nonce_and_keeps_the_salt() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), "pw");
        block_on(s.set("k", SecretValue::new("v"))).unwrap();
        let first: serde_json::Value =
            serde_json::from_slice(&fs::read(s.path()).unwrap()).unwrap();
        block_on(s.set("k", SecretValue::new("v"))).unwrap();
        let second: serde_json::Value =
            serde_json::from_slice(&fs::read(s.path()).unwrap()).unwrap();
        assert_ne!(first["nonce"], second["nonce"]);
        assert_eq!(first["salt"], second["salt"]);
    }

    #[test]
    fn tampering_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), "pw");
        block_on(s.set("k", SecretValue::new("v"))).unwrap();
        let mut doc: serde_json::Value =
            serde_json::from_slice(&fs::read(s.path()).unwrap()).unwrap();
        let ct = doc["ciphertext"].as_str().unwrap().to_owned();
        let flipped = if ct.starts_with('0') { "1" } else { "0" };
        doc["ciphertext"] = format!("{flipped}{}", &ct[1..]).into();
        fs::write(s.path(), serde_json::to_vec(&doc).unwrap()).unwrap();
        assert!(block_on(s.get("k")).is_err());
    }

    #[test]
    fn junk_and_future_files_are_errors_not_panics() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), "pw");
        fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        fs::write(s.path(), "not json").unwrap();
        assert!(block_on(s.get("k")).is_err());
        fs::write(
            s.path(),
            r#"{"version":9,"kdf":{"memory_kib":64,"iterations":1,"lanes":1},"salt":"","nonce":"","ciphertext":""}"#,
        )
        .unwrap();
        let err = block_on(s.get("k")).unwrap_err();
        assert!(matches!(&err, PortError::Io(m) if m.contains("unsupported version")));
        fs::write(
            s.path(),
            r#"{"version":1,"kdf":{"memory_kib":64,"iterations":1,"lanes":1},"salt":"zz","nonce":"00","ciphertext":"00"}"#,
        )
        .unwrap();
        assert!(block_on(s.get("k")).is_err());
    }

    #[test]
    fn delete_removes_one_key_and_a_missing_file_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), "pw");
        block_on(s.delete("nope")).unwrap();
        assert!(!s.path().exists());
        block_on(s.set("a", SecretValue::new("1"))).unwrap();
        block_on(s.set("b", SecretValue::new("2"))).unwrap();
        block_on(s.delete("a")).unwrap();
        block_on(s.delete("a")).unwrap();
        assert!(block_on(s.get("a")).unwrap().is_none());
        assert!(block_on(s.get("b")).unwrap().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path(), "pw");
        block_on(s.set("k", SecretValue::new("v"))).unwrap();
        let mode = fs::metadata(s.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn hex_round_trips_and_rejects_bad_input() {
        assert_eq!(
            from_hex(&to_hex(&[0, 1, 254, 255])),
            Some(vec![0, 1, 254, 255])
        );
        assert_eq!(from_hex("abc"), None);
        assert_eq!(from_hex("zz"), None);
        assert_eq!(from_hex("\u{e9}\u{e9}"), None);
    }

    #[test]
    fn debug_does_not_show_the_passphrase() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!format!("{:?}", store(dir.path(), "hunter2")).contains("hunter2"));
    }
}
