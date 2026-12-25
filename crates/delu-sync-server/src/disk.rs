//! The self-host server's data folder.
//!
//! ```text
//! LOCK               held by the running server
//! format             the folder's format number
//! challenge-secret   keys recovery challenges
//! creation-secret    needed to create a vault
//! vaults/<id>/vault.db      SQLite: devices, change list, sessions, counters
//! vaults/<id>/blobs/<blob>  the encrypted objects
//! ```
//!
//! Folders are `0700` and files `0600`. A request is one transaction: blob
//! bytes reach the disk before the row that names them is committed, and a
//! reply is sent only after the commit.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use delu_crypt::{BlobId, VaultId};
use delu_ports::RandomSource;

use crate::adapter_support::{
    BAD_SIG_PER_SOURCE_PER_MIN, canonical_vault_id, is_bad_signature, is_creation, signed_route,
    vault_segment,
};
use crate::sql_store::{BlobFiles, SharedCounters, SqlExecError, SqlStore};
use crate::sqlite::{Fault, SqliteExec, is_full};
use crate::{MemoryStore, Request, Response, ServerConfig, Store as _, handle, purge_if_due};

/// The folder format this build reads and writes.
const FORMAT: u32 = 2;
const PURGING: &str = ".purge-";
/// Bound on the bad-signature counts held in memory.
const MAX_BAD_SIG_SOURCES: usize = 4096;

/// Why the data folder cannot be used.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DataError {
    /// The folder, or a file in it, cannot be written.
    #[error("cannot write to the data folder ({0})")]
    NotWritable(io::ErrorKind),
    /// Another server holds the folder.
    #[error("the data folder is already in use by another server")]
    InUse,
    /// No room left.
    #[error("the disk holding the data folder is full")]
    Full,
    /// A later version wrote the folder.
    #[error("the data folder was made by a newer version (format {0}); update delu-sync-server")]
    Newer(u32),
    /// The folder holds something else.
    #[error("the folder is not empty and is not a Delu Sync data folder")]
    NotOurs,
    /// A secret is gone while vaults that depend on it remain.
    #[error(
        "{0} is missing from the data folder, which already holds vaults; restore it from your backup"
    )]
    MissingSecret(&'static str),
    /// A secret file is empty or not a plain file.
    #[error("{0} in the data folder is not a usable secret file; restore it from your backup")]
    BadSecret(&'static str),
}

impl From<io::Error> for DataError {
    fn from(error: io::Error) -> Self {
        if is_full(&error) {
            Self::Full
        } else {
            Self::NotWritable(error.kind())
        }
    }
}

/// The secrets the server makes for itself on first start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secret {
    /// Keys the stateless recovery challenges.
    Challenge,
    /// What a person types in the app to create a vault.
    Creation,
}

impl Secret {
    /// The file it is kept in.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Challenge => "challenge-secret",
            Self::Creation => "creation-secret",
        }
    }
}

/// A transaction that wrote nothing because the disk failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the disk failed")]
pub struct DiskFailed {
    /// It ran out of room.
    pub full: bool,
}

impl DiskFailed {
    /// The protocol answer: never a success.
    #[must_use]
    pub fn response(self) -> Response {
        let (status, code, message) = if self.full {
            (507, "storage_full", "The server has no room left.")
        } else {
            (500, "internal_error", "Something went wrong on the server.")
        };
        Response::json(
            status,
            serde_json::json!({ "error": { "code": code, "message": message } }),
        )
    }
}

/// One vault's store over its database and blob files.
pub type VaultStore = SqlStore<SqliteExec>;

/// The open data folder. It holds the folder's lock until dropped.
pub struct DataDir {
    root: PathBuf,
    _lock: File,
    /// Rate windows per vault, kept across requests (the busy ones are also
    /// in the database, so a restart does not clear them).
    counters: HashMap<VaultId, SharedCounters>,
    /// `(vault, source) -> (minute, bad signatures)`, likewise.
    bad_signatures: HashMap<(VaultId, String), (i64, u32)>,
    /// The database takes no more writes.
    #[cfg(test)]
    no_room: bool,
}

impl DataDir {
    /// Opens (or starts) the data folder at `root`.
    ///
    /// # Errors
    /// [`DataError`] when the folder is in use, not writable, full, from a
    /// newer version or holding something else.
    pub fn open(root: &Path) -> Result<Self, DataError> {
        create_private_dir(root)?;
        let format = root.join("format");
        if !format.exists() {
            for entry in fs::read_dir(root)? {
                let name = entry?.file_name();
                if name != "LOCK" && name != "format.tmp" {
                    return Err(DataError::NotOurs);
                }
            }
        }
        let lock = private_options()
            .create(true)
            .truncate(false)
            .open(root.join("LOCK"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(DataError::InUse),
            Err(fs::TryLockError::Error(error)) => return Err(error.into()),
        }
        set_private_dir(root)?;
        match fs::read_to_string(&format) {
            Ok(text) => match text.trim().parse::<u32>() {
                Ok(FORMAT) => {}
                Ok(newer) if newer > FORMAT => return Err(DataError::Newer(newer)),
                // Format 1 had no key records. An older server must not open
                // the folder once there are some: it would take uploads under
                // a key that a removed device holds.
                Ok(1) => replace(&format, format!("{FORMAT}\n").as_bytes())?,
                _ => return Err(DataError::NotOurs),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                write_new(&format, format!("{FORMAT}\n").as_bytes())?;
            }
            Err(error) => return Err(error.into()),
        }
        // A full or read-only disk is refused now, not at the first upload.
        let probe = root.join("probe");
        let written = write_new(&probe, &[0; 4096]);
        let _ = fs::remove_file(&probe);
        written?;
        create_private_dir(&root.join("vaults"))?;
        sync_dir(root)?;
        let data = Self {
            root: root.to_owned(),
            _lock: lock,
            counters: HashMap::new(),
            bad_signatures: HashMap::new(),
            #[cfg(test)]
            no_room: false,
        };
        data.remove_leftovers()?;
        Ok(data)
    }

    /// The secret kept in the folder, made on first use.
    ///
    /// # Errors
    /// [`DataError::MissingSecret`] rather than making a new one while the
    /// folder holds vaults; [`DataError::BadSecret`] for an unusable file.
    pub fn secret<R: RandomSource>(&self, which: Secret, rng: &mut R) -> Result<String, DataError> {
        let name = which.file_name();
        let path = self.root.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {
                let text = fs::read_to_string(&path)?.trim().to_owned();
                if text.is_empty() {
                    return Err(DataError::BadSecret(name));
                }
                Ok(text)
            }
            Ok(_) => Err(DataError::BadSecret(name)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !self.vault_ids()?.is_empty() {
                    return Err(DataError::MissingSecret(name));
                }
                let mut bytes = [0u8; 32];
                rng.fill(&mut bytes)
                    .map_err(|_| DataError::NotWritable(io::ErrorKind::Other))?;
                let text = bytes.iter().fold(String::new(), |mut hex, byte| {
                    let _ = write!(hex, "{byte:02x}");
                    hex
                });
                write_new(&path, format!("{text}\n").as_bytes())?;
                Ok(text)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Answers one request from the folder. `source` is the caller's throttle
    /// key, against which bad signatures are counted.
    pub fn handle<R: RandomSource>(
        &mut self,
        cfg: &ServerConfig,
        request: Request,
        source: Option<&str>,
        now_ms: i64,
        rng: &mut R,
    ) -> Response {
        let creation = is_creation(&request.method, &request.path);
        let vault = if creation {
            vault_in_body(&request.body)
        } else {
            vault_segment(&request.path).and_then(canonical_vault_id)
        };
        // Anything that names no vault here reads and writes nothing on disk.
        let Some(vault) = vault.filter(|vault| creation || self.database(*vault).exists()) else {
            return handle(&mut MemoryStore::new(), cfg, request, now_ms, rng);
        };
        let source = source.filter(|_| signed_route(&request.method, &request.path));
        let window = now_ms.div_euclid(60_000);
        let key = source.map(|source| (vault, source.to_owned()));
        let seen = key.as_ref().map_or(0, |key| {
            self.bad_signatures
                .get(key)
                .filter(|(at, _)| *at == window)
                .map_or(0, |(_, count)| *count)
        });
        let outcome = self.transaction(
            vault,
            |store| {
                let count = source.map_or(0, |s| seen.max(store.bad_sig_count(s, window)));
                if count >= BAD_SIG_PER_SOURCE_PER_MIN {
                    let response = Response::json(
                        429,
                        serde_json::json!({ "error": { "code": "rate_limited",
                            "message": "Too many requests. Try again later." } }),
                    )
                    .with_header("Retry-After", "60".into());
                    return (response, None);
                }
                let response = handle(store, cfg, request, now_ms, rng);
                let bad = response.status == 401 && is_bad_signature(&response.body);
                let count = source.filter(|_| bad).map(|source| {
                    store.record_bad_sig(source, window, count + 1);
                    count + 1
                });
                (response, count)
            },
            |(response, _)| response.status < 500,
        );
        match outcome {
            Ok((response, count)) => {
                if let (Some(key), Some(count)) = (key, count) {
                    self.bad_signatures.retain(|_, (at, _)| *at == window);
                    if self.bad_signatures.len() < MAX_BAD_SIG_SOURCES {
                        self.bad_signatures.insert(key, (window, count));
                    }
                }
                response
            }
            Err(failed) => failed.response(),
        }
    }

    /// Runs `work` on one vault's store as one transaction, committed when
    /// `keep` accepts its result and nothing on disk failed.
    ///
    /// # Errors
    /// [`DiskFailed`], with nothing written.
    pub fn transaction<T>(
        &mut self,
        vault: VaultId,
        work: impl FnOnce(&mut VaultStore) -> T,
        keep: impl FnOnce(&T) -> bool,
    ) -> Result<T, DiskFailed> {
        let dir = self.vault_dir(vault);
        let fault = Fault::default();
        let exec = SqliteExec::new(self.database(vault), fault.clone());
        #[cfg(test)]
        if self.no_room {
            exec.run_out_of_room();
        }
        let counters = self.counters.get(&vault).cloned().unwrap_or_default();
        let written = Rc::new(RefCell::new(Vec::new()));
        let mut store = SqlStore::with_shared_counters(exec.clone(), counters.clone())
            .with_blob_files(Box::new(VaultBlobs {
                dir: dir.join("blobs"),
                fault: fault.clone(),
                written: written.clone(),
            }));
        // The files go first; see `remove_vault`.
        store.set_defer_purge(true);
        let out = work(&mut store);
        let failed = store.has_error();
        let wanted = !failed && keep(&out);
        let committed = if wanted {
            exec.commit().is_ok()
        } else {
            exec.rollback();
            false
        };
        if !committed {
            // Nothing half-made stays behind.
            for path in written.borrow().iter() {
                let _ = fs::remove_file(path);
            }
            if exec.created() {
                let _ = fs::remove_dir_all(&dir);
            }
            if failed || wanted {
                return Err(DiskFailed {
                    full: fault.disk_full(),
                });
            }
            return Ok(out);
        }
        // Only now that the rows are gone for good. A file left by a kill
        // here stays until the vault is deleted.
        for blob in store.take_dropped() {
            if let Err(error) = fs::remove_file(dir.join("blobs").join(blob.to_string()))
                && error.kind() != io::ErrorKind::NotFound
            {
                fault.note_io(&error);
            }
        }
        if store.purge_requested() {
            // The vault already answers as gone; a failure is retried later.
            if let Err(error) = self.remove_vault(vault) {
                fault.note_io(&error);
            }
        } else if self.database(vault).exists() {
            self.counters.insert(vault, counters);
        }
        Ok(out)
    }

    /// Purges vaults whose delete grace is over and expired pairing sessions,
    /// so an idle vault does not wait for a request.
    pub fn sweep(&mut self, now_ms: i64) {
        let Ok(vaults) = self.vault_ids() else {
            return;
        };
        for vault in vaults {
            // A failure is already logged, and the next sweep tries again.
            let _ = self.transaction(
                vault,
                |store| {
                    if !purge_if_due(store, &vault, now_ms) {
                        store.prune_expired_pairings(&vault, now_ms);
                    }
                },
                |()| true,
            );
        }
    }

    fn vault_dir(&self, vault: VaultId) -> PathBuf {
        self.root.join("vaults").join(vault.to_string())
    }

    fn database(&self, vault: VaultId) -> PathBuf {
        self.vault_dir(vault).join("vault.db")
    }

    fn vault_ids(&self) -> io::Result<Vec<VaultId>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(self.root.join("vaults"))? {
            let name = entry?.file_name();
            if let Some(vault) = name.to_str().and_then(canonical_vault_id)
                && self.database(vault).exists()
            {
                out.push(vault);
            }
        }
        Ok(out)
    }

    fn remove_vault(&mut self, vault: VaultId) -> io::Result<()> {
        let vaults = self.root.join("vaults");
        let going = vaults.join(format!("{PURGING}{vault}"));
        // Renamed first, so a kill leaves a whole vault or none.
        fs::rename(self.vault_dir(vault), &going)?;
        sync_dir(&vaults)?;
        self.counters.remove(&vault);
        fs::remove_dir_all(going)
    }

    /// What a killed server left: half-written blobs and half-purged vaults.
    fn remove_leftovers(&self) -> io::Result<()> {
        for entry in fs::read_dir(self.root.join("vaults"))? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with(PURGING) {
                fs::remove_dir_all(entry.path())?;
                continue;
            }
            let Ok(blobs) = fs::read_dir(entry.path().join("blobs")) else {
                continue;
            };
            for blob in blobs {
                let path = blob?.path();
                if path.extension().is_some_and(|e| e == "tmp") {
                    fs::remove_file(path)?;
                }
            }
        }
        Ok(())
    }
}

fn vault_in_body(body: &[u8]) -> Option<VaultId> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    canonical_vault_id(value.get("vault_id")?.as_str()?)
}

struct VaultBlobs {
    dir: PathBuf,
    fault: Fault,
    written: Rc<RefCell<Vec<PathBuf>>>,
}

impl BlobFiles for VaultBlobs {
    fn write(&self, blob_id: &BlobId, bytes: &[u8]) -> Result<(), SqlExecError> {
        let path = self.dir.join(blob_id.to_string());
        create_private_dir(&self.dir)
            .and_then(|()| replace(&path, bytes))
            .map_err(|error| {
                self.fault.note_io(&error);
                SqlExecError
            })?;
        self.written.borrow_mut().push(path);
        Ok(())
    }

    fn read(&self, blob_id: &BlobId, size: u64) -> Result<Vec<u8>, SqlExecError> {
        let bytes = fs::read(self.dir.join(blob_id.to_string())).map_err(|error| {
            self.fault.note_io(&error);
            SqlExecError
        })?;
        if u64::try_from(bytes.len()) != Ok(size) {
            eprintln!("delu-sync-server: a stored object has the wrong length");
            return Err(SqlExecError);
        }
        Ok(bytes)
    }
}

/// Puts `bytes` at `path` whole and durably, or not at all.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let done = private_options()
        .create_new(true)
        .open(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path))
        .and_then(|()| path.parent().map_or(Ok(()), sync_dir));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// Like [`replace`], but refuses a path that already holds anything, a
/// symlink included. The folder's lock keeps another server out.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => replace(path, bytes),
        Err(error) => Err(error),
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
    }
}

/// An empty database file, with its folder, both durable.
pub(crate) fn create_database_file(path: &Path) -> io::Result<()> {
    let Some(dir) = path.parent() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    create_private_dir(dir)?;
    private_options().create_new(true).open(path)?.sync_all()?;
    sync_dir(dir)
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Makes `path` and any missing parent, private and durable.
pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        create_private_dir(parent)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir(path)?;
    parent.map_or(Ok(()), sync_dir)
}

#[cfg_attr(
    not(unix),
    expect(
        clippy::unnecessary_wraps,
        reason = "the Unix signature; no mode to set here"
    )
)]
fn set_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Makes a folder's new and renamed entries durable (Unix only).
#[cfg_attr(
    not(unix),
    expect(
        clippy::unnecessary_wraps,
        reason = "the Unix signature; nothing to flush here"
    )
)]
fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use delu_crypt::{
        canonical_request, device_fingerprint_text, nonce_text, sign_request, signing_public_bytes,
    };
    use delu_ports::SequenceRandomSource;
    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::{CreationGate, Limits};

    const NOW: i64 = 1_700_000_000_000;
    const ORIGIN: &str = "https://sync.example";

    fn b64(bytes: &[u8]) -> String {
        delu_crypt::b64_encode(bytes)
    }

    /// A request signed by the one device of these tests.
    fn signed(method: &str, path: &str, body: &[u8], nonce: u8) -> Request {
        let key = SigningKey::from_bytes(&[5; 32]);
        let fingerprint = device_fingerprint_text(&signing_public_bytes(&key));
        let nonce = [nonce; 16];
        let canonical =
            canonical_request(method, ORIGIN, path, body, NOW, &nonce, &fingerprint).unwrap();
        Request {
            method: method.into(),
            path: path.into(),
            headers: vec![
                ("X-Delu-Device".into(), fingerprint),
                ("X-Delu-Timestamp".into(), NOW.to_string()),
                ("X-Delu-Nonce".into(), nonce_text(&nonce)),
                (
                    "X-Delu-Signature".into(),
                    b64(&sign_request(&key, &canonical)),
                ),
            ],
            body: body.to_vec(),
        }
    }

    /// A delete writes rows. With no room for them it says so and changes
    /// nothing, and works once the owner has freed space.
    #[test]
    fn a_delete_on_a_full_disk_says_the_server_has_no_room() {
        let folder = tempfile::tempdir().unwrap();
        let mut data = DataDir::open(folder.path()).unwrap();
        let config = ServerConfig {
            origin: ORIGIN.into(),
            creation_gate: CreationGate::Open,
            limits: Limits::default(),
            challenge_secret: [7; 32],
        };
        let mut rng = SequenceRandomSource::new(vec![9; 64]);
        let mut ask = |data: &mut DataDir, request: Request| {
            data.handle(&config, request, None, NOW, &mut rng)
        };
        let vault = VaultId::from_bytes([1; 16]);
        let ed_pub = signing_public_bytes(&SigningKey::from_bytes(&[5; 32]));
        let body = serde_json::json!({
            "vault_id": vault.to_string(),
            "ed_pub": b64(&ed_pub),
            "x25519_pub": b64(&[2; 32]),
            "slot": b64(&[7; 104]),
            "enrol_pub": b64(&[3; 32]),
            "recovery_pub": b64(&[4; 32]),
        })
        .to_string();
        let created = ask(&mut data, signed("POST", "/v1/vaults", body.as_bytes(), 1));
        assert_eq!(created.status, 201);

        let path = format!("/v1/vaults/{vault}");
        let slot = Request {
            method: "GET".into(),
            path: format!("{path}/slot"),
            headers: Vec::new(),
            body: Vec::new(),
        };
        data.no_room = true;
        let refused = ask(&mut data, signed("DELETE", &path, b"", 2));
        let told: serde_json::Value = serde_json::from_slice(&refused.body).unwrap();
        assert_eq!(
            (refused.status, told["error"]["code"].as_str()),
            (507, Some("storage_full"))
        );
        assert_eq!(ask(&mut data, slot.clone()).status, 200);

        data.no_room = false;
        assert_eq!(ask(&mut data, signed("DELETE", &path, b"", 3)).status, 200);
        let devices = signed("GET", &format!("{path}/devices"), b"", 4);
        assert_eq!(ask(&mut data, devices).status, 410);
    }
}
