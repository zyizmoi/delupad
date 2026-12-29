//! Delu Sync in the app (sync-protocol sections 7.2, 7.6): the `delu-sync`
//! client engine and ceremonies wired over the app's ports, beside git sync.
//!
//! One code path on desktop, Android and web (slice 6): the vault is the
//! library (`FsVault` natively, whose guarded writes are hash-then-rename;
//! `VfsVault` in the browser), HTTP is the shared fetch transport,
//! secrets are the keychain store git sync already uses natively and the
//! wrapped IndexedDB store on the web, time and entropy are the platform
//! adapters, and engine state (cursor, base texts, journal, sealed
//! manifests) lives outside the notes folder — app-data files natively,
//! OPFS files in the browser (section 7.4).
//!
//! Background flush: rounds run on start, focus return, edit settling and
//! window deactivation (the phone going to the background flushes pending
//! changes at once). A process-dead background job (WorkManager on Android)
//! is deferred by owner decision — pending work survives in the journal and
//! runs on the next start instead.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use delu_crypt::{BlobId, RecoveryKey, VaultId, b64_encode};
#[cfg(not(target_family = "wasm"))]
use delu_native::{FsVault, OsRandomSource, SystemClock};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, Meta, PortError, PortFuture, SecretStore,
    SyncStateStore, Vault, VaultPath,
};
use delu_sync::client::{
    Client, ClientConfig, DeviceIdentity, PreparedVault, RemovedDevice, VaultSession,
};
use delu_sync::engine::{
    FileProgress, HistoryHook, JoinPreview, LibraryDevices, NoopHistory, RoundReport, SyncEngine,
};
use serde::{Deserialize, Serialize};
#[cfg(any(target_family = "wasm", test))]
use std::future::ready;

use super::prefs;

/// The platform's entropy source: OS RNG natively, WebCrypto in the browser.
/// The one place the shared ceremonies name a concrete random source.
#[cfg(not(target_family = "wasm"))]
pub(crate) type PlatformRandom = OsRandomSource;
#[cfg(target_family = "wasm")]
pub(crate) type PlatformRandom = super::web::WebRandomSource;

/// The platform clock behind [`Ports`].
#[cfg(not(target_family = "wasm"))]
pub(crate) type PlatformClock = SystemClock;
#[cfg(target_family = "wasm")]
pub(crate) type PlatformClock = super::web::WebClock;

/// The platform engine-state store (app-data files natively, OPFS on web).
#[cfg(not(target_family = "wasm"))]
pub(crate) type PlatformStateStore = FileSyncStateStore;
#[cfg(target_family = "wasm")]
pub(crate) type PlatformStateStore = super::web::OpfsSyncStateStore;

/// A fresh platform entropy source for one ceremony or round.
pub(crate) fn platform_random() -> PlatformRandom {
    PlatformRandom::default()
}

/// The platform engine-state store, empty of any cross-platform state.
pub(crate) fn platform_state_store() -> PlatformStateStore {
    #[cfg(not(target_family = "wasm"))]
    {
        FileSyncStateStore::new()
    }
    #[cfg(target_family = "wasm")]
    {
        PlatformStateStore::default()
    }
}

/// One engine-state key as a safe relative path: each `/` segment keeps
/// alphanumerics and `.-_`, everything else becomes `_`, and empty, `.` or
/// `..` segments are refused. Shared by the file store (folder levels) and
/// the OPFS store (file paths), so neither backend can be escaped.
pub(crate) fn sanitize_state_key(key: &str) -> Result<String, PortError> {
    let mut parts: Vec<String> = Vec::new();
    for segment in key.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(PortError::Unsupported("sync state key".into()));
        }
        let clean: String = segment
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if clean.is_empty() {
            return Err(PortError::Unsupported("sync state key".into()));
        }
        parts.push(clean);
    }
    Ok(parts.join("/"))
}

/// A state-store listing prefix with any trailing `/` removed: the
/// engine's clear prefixes end in `/` (`journal/<vault>/`), and both
/// stores list by the trimmed folder (M1).
pub(crate) fn state_key_prefix(prefix: &str) -> &str {
    prefix.trim_end_matches('/')
}

/// Whether the web debounce must arm a timer for `deadline_ms` (Unix ms):
/// when no timer is live (`armed_until_ms` already past) or the live one
/// fires after the deadline. A live timer firing at or before the
/// deadline covers it — when it fires and the debounce is not yet due
/// (edits moved the deadline), the fire handler re-arms once (M2).
#[cfg_attr(
    not(target_family = "wasm"),
    allow(dead_code, reason = "only the web build's debounce arm reads it")
)]
pub(crate) fn debounce_arm_needed(armed_until_ms: i64, now_ms: i64, deadline_ms: i64) -> bool {
    armed_until_ms <= now_ms || armed_until_ms > deadline_ms
}

/// Holds edits that arrive while a round runs, so a sync's own writes do
/// not mark a fresh edit (which would schedule a second, no-op round),
/// while a real edit mid-round is marked once when the round ends (L1).
/// Native needs no gate (its watcher filters `.delu` and the settle
/// window covers the rest); the field rides in the shared state unused
/// there.
#[cfg_attr(
    not(target_family = "wasm"),
    allow(dead_code, reason = "only the web build's edit gate reads it")
)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RoundEditGate {
    pending_after_round: bool,
}

#[cfg_attr(
    not(target_family = "wasm"),
    allow(dead_code, reason = "only the web build's edit gate reads it")
)]
impl RoundEditGate {
    /// An edit at `running`: mark now (`true`) unless a round is running,
    /// in which case it is held until `on_round_end`.
    pub(crate) fn on_edit(&mut self, running: bool) -> bool {
        if running {
            self.pending_after_round = true;
            false
        } else {
            true
        }
    }

    /// The round ended: mark now if an edit was held (`true`, once).
    pub(crate) fn on_round_end(&mut self) -> bool {
        let pending = self.pending_after_round;
        self.pending_after_round = false;
        pending
    }
}

// ---------------------------------------------------------------------------
// File-backed SyncStateStore (app data, outside the library)
// ---------------------------------------------------------------------------
#[cfg(not(target_family = "wasm"))]
/// Engine state as files under `delu-sync-state/` in the settings folder.
/// Keys are the engine's (`state/<vault>`, `journal-log/<vault>/<seq>`,
/// `base/<vault>/<hash>`, `sealed/<vault>/<blob>`, ...); each `/` segment
/// becomes a folder level after sanitising, so a key can never escape.
pub(crate) struct FileSyncStateStore {
    root: PathBuf,
}

#[cfg(not(target_family = "wasm"))]
impl FileSyncStateStore {
    pub(crate) fn new() -> Self {
        Self {
            root: crate::store::Store::settings_dir().join("delu-sync-state"),
        }
    }

    #[cfg(test)]
    pub(crate) fn in_dir(root: PathBuf) -> Self {
        Self { root }
    }

    /// Every stored key under `prefix` (a file prefix like `state/<vault>`
    /// or a folder prefix like `sealed/<vault>/`), sorted. Used to clear one
    /// dead vault's state without touching other vaults' (H5).
    pub(crate) fn keys_with_prefix(&self, prefix: &str) -> Vec<String> {
        let trimmed = state_key_prefix(prefix);
        let Ok(base) = self.path_for(trimmed) else {
            return Vec::new();
        };
        if base.is_file() {
            return vec![trimmed.to_owned()];
        }
        let mut out = Vec::new();
        let mut stack = vec![(base, trimmed.to_owned())];
        while let Some((dir, key_prefix)) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let key = format!("{key_prefix}/{name}");
                let path = entry.path();
                if path.is_dir() {
                    stack.push((path, key));
                } else {
                    out.push(key);
                }
            }
        }
        out.sort();
        out
    }

    fn path_for(&self, key: &str) -> Result<PathBuf, PortError> {
        let clean = sanitize_state_key(key)?;
        let mut path = self.root.clone();
        for segment in clean.split('/') {
            path.push(segment);
        }
        Ok(path)
    }
}

#[cfg(not(target_family = "wasm"))]
impl SyncStateStore for FileSyncStateStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        let result = self
            .path_for(key)
            .and_then(|path| match std::fs::read(&path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(PortError::Io(e.to_string())),
            });
        Box::pin(std::future::ready(result))
    }

    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        let result = (|| {
            let path = self.path_for(key)?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| PortError::Io(e.to_string()))?;
            }
            // Temp sibling + rename: a reader never sees a half-written blob.
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, bytes).map_err(|e| PortError::Io(e.to_string()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            std::fs::rename(&tmp, &path).map_err(|e| PortError::Io(e.to_string()))
        })();
        Box::pin(std::future::ready(result))
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        let result = self
            .path_for(key)
            .and_then(|path| match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(PortError::Io(e.to_string())),
            });
        Box::pin(std::future::ready(result))
    }
}

#[cfg(not(target_family = "wasm"))]
/// The library folders as a [`Vault`] whose guarded writes hold the editor's
/// write lock (sync-protocol section 7.4 RC4): the hash check and the rename
/// happen inside `delu_doc::store::library_write_lock`, the same lock files
/// an editor save takes in `begin_write`, so a sync apply can never overwrite
/// a buffer the editor is saving at the same moment. The plain append/write
/// paths are the engine's own (sealed once, then applied guarded); only the
/// guarded pair overrides.
pub(crate) struct EditorLockedVault {
    inner: FsVault,
    root: PathBuf,
}

#[cfg(not(target_family = "wasm"))]
impl EditorLockedVault {
    pub(crate) fn new(inner: FsVault, root: PathBuf) -> Self {
        Self { inner, root }
    }

    fn editor_guard(&self) -> Result<delu_doc::store::LibraryWriteGuard, PortError> {
        delu_doc::store::library_write_lock(&self.root).map_err(|e| PortError::Io(e.to_string()))
    }
}

#[cfg(not(target_family = "wasm"))]
impl Vault for EditorLockedVault {
    fn place(&self) -> Option<String> {
        self.inner.place()
    }

    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.inner.list(prefix)
    }

    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        self.inner.read(path)
    }

    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.write(path, bytes)
    }

    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.append(path, bytes)
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.remove(path)
    }

    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            let _guard = self.editor_guard()?;
            self.inner.rename(from, to).await
        })
    }

    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        self.inner.stat(path)
    }

    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>>
    where
        Self: Sync,
    {
        Box::pin(async move {
            let _guard = self.editor_guard()?;
            self.inner
                .write_if_unchanged(path, expected_hash, bytes)
                .await
        })
    }

    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>>
    where
        Self: Sync,
    {
        Box::pin(async move {
            let _guard = self.editor_guard()?;
            self.inner.remove_if_unchanged(path, expected_hash).await
        })
    }
}

// ---------------------------------------------------------------------------
// The library as a Vault, over the in-memory tree the OPFS saver journals
// ---------------------------------------------------------------------------

#[cfg(any(target_family = "wasm", test))]
/// [`Vault`] over the current library in `delu_doc::vfs` — the tree the web
/// build already edits and saves to OPFS (or mirrors to a picked folder),
/// so a sync apply lands through the same journaled writes as an edit.
/// The guarded pair compares and writes in one synchronous step: on this
/// single-threaded build nothing can interleave between the hash check and
/// the write, which is the atomicity the native adapter gets from its lock.
#[derive(Debug, Clone)]
pub(crate) struct VfsVault {
    root: PathBuf,
}

#[cfg(any(target_family = "wasm", test))]
impl VfsVault {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn abs(&self, path: &VaultPath) -> PathBuf {
        self.root.join(path.as_str())
    }

    fn port_error(path: &str, e: &std::io::Error) -> PortError {
        if e.kind() == std::io::ErrorKind::NotFound {
            PortError::NotFound(path.to_owned())
        } else {
            PortError::Io(format!("{path}: {e}"))
        }
    }

    fn list_now(&self, prefix: &str) -> Result<Vec<VaultPath>, PortError> {
        let prefix = prefix.trim_end_matches('/');
        let start = if prefix.is_empty() {
            self.root.clone()
        } else {
            match VaultPath::new(prefix) {
                Ok(p) => self.root.join(p.as_str()),
                Err(e) => return Err(PortError::Io(e.to_string())),
            }
        };
        let mut found = Vec::new();
        let mut pending = vec![(start, prefix.to_owned())];
        while let Some((dir, rel)) = pending.pop() {
            let entries = match delu_doc::vfs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(Self::port_error(&rel, &e)),
            };
            for entry in entries {
                let entry = entry.map_err(|e| Self::port_error(&rel, &e))?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == ".git" || name.starts_with(".delu-tmp-") {
                    continue;
                }
                let child = if rel.is_empty() {
                    name
                } else {
                    format!("{rel}/{name}")
                };
                let Ok(vault_path) = VaultPath::new(&child) else {
                    continue;
                };
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => pending.push((entry.path(), child)),
                    Ok(kind) if kind.is_file() => found.push(vault_path),
                    _ => {}
                }
            }
        }
        found.sort();
        Ok(found)
    }
}

#[cfg(any(target_family = "wasm", test))]
impl Vault for VfsVault {
    fn place(&self) -> Option<String> {
        self.root.to_str().map(str::to_owned)
    }

    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        Box::pin(ready(self.list_now(prefix)))
    }

    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        let result =
            delu_doc::vfs::read(self.abs(path)).map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        let abs = self.abs(path);
        if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = delu_doc::vfs::create_dir_all(parent);
        }
        let result =
            delu_doc::vfs::write(&abs, bytes).map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        let abs = self.abs(path);
        if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = delu_doc::vfs::create_dir_all(parent);
        }
        let mut data = delu_doc::vfs::read(&abs).unwrap_or_default();
        data.extend_from_slice(bytes);
        let result =
            delu_doc::vfs::write(&abs, &data).map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        let result = delu_doc::vfs::remove_file(self.abs(path))
            .map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        let (from_abs, to_abs) = (self.abs(from), self.abs(to));
        let result = if delu_doc::vfs::metadata(&to_abs).is_ok() {
            Err(PortError::AlreadyExists(to.as_str().to_owned()))
        } else {
            if let Some(parent) = to_abs.parent().filter(|p| !p.as_os_str().is_empty()) {
                let _ = delu_doc::vfs::create_dir_all(parent);
            }
            delu_doc::vfs::rename(&from_abs, &to_abs)
                .map_err(|e| Self::port_error(from.as_str(), &e))
        };
        Box::pin(ready(result))
    }

    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        let result = delu_doc::vfs::metadata(self.abs(path))
            .map(|m| {
                let modified_ms = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as i64);
                Meta {
                    len: m.len(),
                    modified_ms,
                }
            })
            .map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        // One synchronous check-and-write: on the single web thread no
        // editor save can land between the hash and the write.
        let abs = self.abs(path);
        let result = match delu_doc::vfs::read(&abs) {
            Ok(current) => {
                if delu_crypt::sha256_hex(&current) == expected_hash {
                    if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
                        let _ = delu_doc::vfs::create_dir_all(parent);
                    }
                    delu_doc::vfs::write(&abs, bytes)
                        .map_err(|e| Self::port_error(path.as_str(), &e))
                } else {
                    Err(PortError::Changed(path.as_str().to_owned()))
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if expected_hash.is_empty() {
                    if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
                        let _ = delu_doc::vfs::create_dir_all(parent);
                    }
                    delu_doc::vfs::write(&abs, bytes)
                        .map_err(|e| Self::port_error(path.as_str(), &e))
                } else {
                    Err(PortError::Changed(path.as_str().to_owned()))
                }
            }
            Err(e) => Err(Self::port_error(path.as_str(), &e)),
        };
        Box::pin(ready(result))
    }

    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>> {
        let abs = self.abs(path);
        let result = match delu_doc::vfs::read(&abs) {
            Ok(current) => {
                if delu_crypt::sha256_hex(&current) == expected_hash {
                    delu_doc::vfs::remove_file(&abs)
                        .map_err(|e| Self::port_error(path.as_str(), &e))
                } else {
                    Err(PortError::Changed(path.as_str().to_owned()))
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Self::port_error(path.as_str(), &e)),
        };
        Box::pin(ready(result))
    }
}
// ---------------------------------------------------------------------------
// History hook: a replaced or removed note becomes a local version first
// ---------------------------------------------------------------------------

/// Snapshots the outgoing bytes into History as a protected pre-sync
/// version before the engine overwrites or deletes them, at the
/// library's own history limit (the same store git sync's clash
/// snapshots use).
///
/// The refusal rule (B1): never apply a destructive sync write
/// without a backup when this folder is a Delu library — a snapshot
/// that cannot be taken (broken History folder, full disk, a library
/// store that will not open) refuses the write. Two cases do not
/// block: empty bytes (there is no on-device version to lose), and a
/// folder that is not a Delu library at all (no `.delu/library/`, no
/// `index.json`): History is unavailable there by design, so the
/// refusal would stop every sync of a plain git folder forever —
/// surface it in the log and proceed instead.
#[derive(Clone)]
pub(crate) struct AppHistory {
    store: HistoryStore,
    root: PathBuf,
    internal: PathBuf,
    /// This device's name (the engine's `our_device`), for clash pairs.
    device: String,
    /// `(path, local bytes)` whose clash snapshot `on_clash` just took:
    /// the write that follows must not snapshot the same bytes again
    /// (the newest snapshot is then the other side's).
    clash_local_done: Option<(String, Vec<u8>)>,
    /// Vanished-path evidence recorded by the pre-sync snapshots of
    /// this round, consumed once by `finish_sync_removed` after the
    /// round lands (advisory only; see `sync_removed`).
    hints: std::sync::Arc<std::sync::Mutex<Vec<delu_doc::sync_removed::VanishedHint>>>,
}

/// [`Store::finish_sync_removed`](delu_doc::store::Store::finish_sync_removed) or the pass of
/// a round that was told what was renamed.
type RemovedPass = fn(
    &mut delu_doc::store::Store,
    &[delu_doc::sync_removed::VanishedHint],
    u64,
) -> anyhow::Result<delu_doc::sync_removed::RemovedReport>;

/// What [`AppHistory::open`] found at the library root.
#[derive(Clone)]
enum HistoryStore {
    /// The library store opened.
    Ready(std::sync::Arc<std::sync::Mutex<delu_doc::store::Store>>),
    /// No `.delu/library/` and no `index.json`: not a Delu library, so
    /// History is unavailable by design (see [`AppHistory`]).
    NoLibrary,
    /// A library is here but its store would not open: refuse sync
    /// writes (with the cause) rather than lose the only copy.
    Broken(String),
}

impl AppHistory {
    pub(crate) fn open(root: &Path, device: String) -> Self {
        let internal = root.join(delu_doc::store::INTERNAL);
        #[cfg(not(target_family = "wasm"))]
        let has_library = internal.is_dir() || root.join("index.json").is_file();
        #[cfg(target_family = "wasm")]
        let has_library = delu_doc::vfs::metadata(&internal).is_ok_and(|m| m.is_dir())
            || delu_doc::vfs::metadata(root.join("index.json")).is_ok_and(|m| m.is_file());
        let store = if !has_library {
            HistoryStore::NoLibrary
        } else {
            match delu_doc::store::Store::open_library(root.to_path_buf()) {
                Ok(s) => HistoryStore::Ready(std::sync::Arc::new(std::sync::Mutex::new(s))),
                Err(e) => HistoryStore::Broken(e.to_string()),
            }
        };
        Self {
            store,
            root: root.to_path_buf(),
            internal,
            device,
            clash_local_done: None,
            hints: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }

    /// Records, for each clash pair `after` brought to the note at `path` which read `before`,
    /// which version was this device's (sync-clash-and-caret §2.4): the two versions' hashes and
    /// the other device's name, in the sidecar beside the note's snapshots, never synced.
    /// Best-effort: without it the pair says "Different versions".
    pub(crate) fn record_clash_versions(
        &self,
        path: &str,
        before: &[u8],
        after: &[u8],
        devices: &LibraryDevices,
    ) {
        let HistoryStore::Ready(store) = &self.store else {
            return;
        };
        let after = String::from_utf8_lossy(after);
        if !path.ends_with(".md") || !after.contains(delu_sync::CLASH_OPEN) {
            return;
        }
        let before = String::from_utf8_lossy(before);
        let own = delu_sync::own_versions(&before, &after, devices.never_a_third);
        if own.is_empty() {
            return;
        }
        let Some(id) = store
            .lock()
            .ok()
            .and_then(|store| store.ids_at(path).into_iter().next())
        else {
            return;
        };
        let ts = delu_doc::time::now_ms();
        for version in own {
            let line = serde_json::json!({
                "ts": ts,
                "device": devices.other.as_deref().unwrap_or_default(),
                "mine": delu_crypt::sha256_hex(version.mine.as_bytes()),
                "theirs": delu_crypt::sha256_hex(version.theirs.as_bytes()),
            });
            append_clash_line(&self.internal, &id, path, &line.to_string());
        }
    }

    /// Snapshot `path`'s current bytes into History as a protected
    /// pre-sync version (the sync round must not apply its change when
    /// this fails), returning the note's store id when the path has
    /// one (so a deletion can follow the note into the Trash, H1).
    /// Notes with a store id go under that id, so the per-note History
    /// shows them; every other file — a note the store has not
    /// indexed yet, a `.delu/` sidecar, an attachment — goes under an
    /// id derived from its path, in the same History store, with the
    /// path recorded beside the snapshots so the folder stays
    /// reachable (`versions::path_snapshots` / `restore_origin_snapshot`).
    /// Content-equal bytes dedupe inside `snapshot_presync`. Empty
    /// bytes never block (nothing to lose), and a folder that is not a
    /// Delu library proceeds without a snapshot, surfaced in the log
    /// (see the rule on [`AppHistory`]).
    #[allow(clippy::print_stderr)]
    pub(crate) fn snapshot_presync_path(
        &self,
        path: &str,
        old_bytes: &[u8],
    ) -> Result<Option<String>, String> {
        if old_bytes.is_empty() {
            return Ok(None);
        }
        let store = match &self.store {
            HistoryStore::Ready(store) => store,
            HistoryStore::NoLibrary => {
                crate::logging::write(&format!(
                    "[delu-sync] no Delu library at this folder: applying the change to {path} \
                     without a History snapshot (History is unavailable by design here)"
                ));
                return Ok(None);
            }
            HistoryStore::Broken(detail) => {
                let msg = format!(
                    "couldn't open the library store for {path} ({detail}); \
                     fix the library folder, then sync again"
                );
                crate::logging::write(&format!("[delu-sync] pre-sync snapshot refused: {msg}"));
                return Err(msg);
            }
        };
        let store = store
            .lock()
            .map_err(|_| format!("the library store is locked for {path}"))?;
        let limit = store.settings().history_limit();
        let note_id = store.ids_at(path).into_iter().next();
        let derived = note_id.is_none();
        let id = note_id.clone().unwrap_or_else(|| derived_id(path));
        let ext = ext_of(path);
        let now = delu_doc::time::now_ms();
        let snapped =
            delu_doc::versions::snapshot_presync(&self.internal, &id, &ext, old_bytes, now, limit)
                .and_then(|_| {
                    if derived {
                        delu_doc::versions::set_origin_path(&self.internal, &id, path)
                    } else {
                        Ok(())
                    }
                });
        snapped.map_err(|e| {
            let msg = format!(
                "couldn't save a backup copy of {path} to History ({e}); \
                 free disk space or fix the History folder, then sync again"
            );
            crate::logging::write(&format!("[delu-sync] pre-sync snapshot refused: {msg}"));
            msg
        })?;
        Ok(note_id)
    }

    /// Record one removed-path hint for the post-round pass (R3-B1):
    /// Delu Sync calls this from `after_remove` (delete landed), git
    /// from its presync hook (checkout will land or refuse whole).
    pub(crate) fn record_hint(&self, path: &str, old_bytes: &[u8], id: Option<String>) {
        if let Ok(mut hints) = self.hints.lock() {
            hints.push(delu_doc::sync_removed::VanishedHint {
                path: path.to_string(),
                content_hash: delu_crypt::sha256_hex(old_bytes),
                id,
            });
        }
    }

    /// The post-round pass (sync-removed-notes §2.3): drain this
    /// round's hints and run the shared `delu-doc` classification
    /// through this round's store, before any other rescan of the
    /// library. A failure here never fails the round (the pull has
    /// already landed); callers log it and the next round retries.
    pub(crate) fn finish_sync_removed(
        &self,
        now_ms: u64,
    ) -> Result<delu_doc::sync_removed::RemovedReport, String> {
        self.finish_removed(now_ms, delu_doc::store::Store::finish_sync_removed)
    }

    /// The same after a Delu Sync round, which was told what was renamed.
    pub(crate) fn finish_told_removed(
        &self,
        now_ms: u64,
    ) -> Result<delu_doc::sync_removed::RemovedReport, String> {
        self.finish_removed(now_ms, delu_doc::store::Store::finish_told_removed)
    }

    fn finish_removed(
        &self,
        now_ms: u64,
        pass: RemovedPass,
    ) -> Result<delu_doc::sync_removed::RemovedReport, String> {
        let hints = self
            .hints
            .lock()
            .map(|mut h| std::mem::take(&mut *h))
            .unwrap_or_default();
        match &self.store {
            HistoryStore::Ready(store) => {
                let mut store = store
                    .lock()
                    .map_err(|_| "the library store is locked".to_string())?;
                pass(&mut store, &hints, now_ms).map_err(|e| e.to_string())
            }
            HistoryStore::NoLibrary => Ok(delu_doc::sync_removed::RemovedReport::default()),
            HistoryStore::Broken(detail) => Err(format!(
                "couldn't open the library store ({detail}); \
                 fix the library folder, then sync again"
            )),
        }
    }

    /// Snapshot both sides of one git clash through this same store
    /// (L1: one `Store` per sync round, shared with the pre-sync hook,
    /// instead of opening the library twice). Best-effort: failures
    /// are logged and never fail the sync — the clash pair itself is
    /// already in the note. No library (or a store that would not
    /// open) means no clash snapshots, as before.
    #[allow(clippy::print_stderr)]
    pub(crate) fn snapshot_clash_pair(
        &self,
        path: &str,
        our: &str,
        local: &[u8],
        their: &str,
        remote: &[u8],
    ) {
        let HistoryStore::Ready(store) = &self.store else {
            return;
        };
        let Ok(store) = store.lock() else {
            crate::logging::write(&format!(
                "[delu-sync] clash snapshot skipped (store locked): {path}"
            ));
            return;
        };
        snapshot_clash_pair(&store, &self.internal, path, our, local, their, remote);
    }

    /// Bring the library's History back under its budget (and the
    /// pinned sub-cap) once, after a round took pre-sync snapshots.
    pub(crate) fn fit_budget(&self) {
        delu_doc::versions::fit_budget(&self.internal, delu_doc::time::now_ms());
    }
}

impl HistoryHook for AppHistory {
    fn note_ids(&mut self) -> Result<Option<std::collections::BTreeMap<String, String>>, String> {
        match &self.store {
            HistoryStore::NoLibrary => Ok(None),
            HistoryStore::Broken(detail) => Err(detail.clone()),
            // A store of its own: listing after the round wrote would take the removed notes
            // from this round's store before `finish_sync_removed` has moved them to the Trash.
            HistoryStore::Ready(_) => delu_doc::store::Store::open_library(self.root.clone())
                .map(|mut store| store.note_ids())
                .map_err(|e| e.to_string()),
        }
    }

    fn before_overwrite(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String> {
        if let Some((done_path, done_bytes)) = &self.clash_local_done
            && done_path == path
            && done_bytes.as_slice() == old_bytes
        {
            self.clash_local_done = None;
            return Ok(());
        }
        self.snapshot_presync_path(path, old_bytes).map(|_| ())
    }

    fn before_remove(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String> {
        // Snapshot only (sync-removed-notes §2.3): the hint waits for
        // `after_remove`, when the delete has landed (R3-B1).
        self.snapshot_presync_path(path, old_bytes).map(|_| ())
    }

    fn after_rename(&mut self, from: &str, to: &str, numbered: bool) {
        // At once, not when the round ends: a save in between would write the old name.
        let HistoryStore::Ready(store) = &self.store else {
            return;
        };
        let followed = store
            .lock()
            .map_err(|_| "the library store is locked".to_string())
            .and_then(|mut store| {
                store
                    .follow_sync_renames(&[(from.to_owned(), to.to_owned())], numbered)
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = followed {
            crate::logging::write(&format!("[delu-sync] following a renamed file failed: {e}"));
        }
    }

    fn after_remove(&mut self, path: &str, old_bytes: &[u8]) {
        // The delete landed: record the trigger hint (id resolved on
        // the pre-round index, still stale here). Nothing else — the
        // post-round pass decides rename vs delete by id.
        let id = match &self.store {
            HistoryStore::Ready(store) => store
                .lock()
                .ok()
                .and_then(|store| store.ids_at(path).into_iter().next()),
            _ => None,
        };
        self.record_hint(path, old_bytes, id);
    }

    fn on_clash(
        &mut self,
        path: &str,
        local_bytes: &[u8],
        remote_bytes: &[u8],
        other_device: &str,
    ) {
        if !path.ends_with(".md") {
            return;
        }
        let HistoryStore::Ready(store) = &self.store else {
            return;
        };
        let Ok(store) = store.lock() else { return };
        snapshot_clash_pair(
            &store,
            &self.internal,
            path,
            &self.device.clone(),
            local_bytes,
            other_device,
            remote_bytes,
        );
        self.clash_local_done = Some((path.to_string(), local_bytes.to_vec()));
    }

    fn after_clash_write(
        &mut self,
        path: &str,
        old_bytes: &[u8],
        new_bytes: &[u8],
        devices: &LibraryDevices,
    ) {
        self.record_clash_versions(path, old_bytes, new_bytes, devices);
    }
}

/// Snapshots both sides of one clash into the note's version history before
/// the merged write, at the library's own history limit, and records the
/// pair in a sidecar (`clash-pairs.jsonl` beside the snapshots) so History
/// can offer exactly this pair later. Clash snapshots are plain versions:
/// no named-version labels, so they neither trim the user's named versions
/// nor enjoy the named-version budget exemption. Shared by Delu Sync
/// rounds (the engine hook) and built-in git sync (its `on_clash` glue).
/// Best-effort: failures are logged and never fail the sync — the clash
/// pair itself is already in the note.
#[allow(clippy::print_stderr)]
pub(crate) fn snapshot_clash_pair(
    store: &delu_doc::store::Store,
    internal: &Path,
    path: &str,
    our: &str,
    local: &[u8],
    their: &str,
    remote: &[u8],
) {
    let Some(id) = store.ids_at(path).into_iter().next() else {
        crate::logging::write(&format!(
            "[delu-sync] clash snapshot skipped (no note id yet): {path}"
        ));
        return;
    };
    let limit = store.settings().history_limit();
    let now = delu_doc::time::now_ms();
    let mut written: Vec<(String, String)> = Vec::new();
    for (bytes, device) in [(local, our), (remote, their)] {
        let before: std::collections::HashSet<String> =
            delu_doc::versions::list(internal, &id, false)
                .iter()
                .map(|v| v.name.clone())
                .collect();
        match delu_doc::versions::snapshot_bytes(internal, &id, "md", bytes, now, limit, true) {
            Ok(_) => {}
            Err(e) => {
                crate::logging::write(&format!(
                    "[delu-sync] clash snapshot failed for {path}: {e}"
                ));
                continue;
            }
        }
        let after = delu_doc::versions::list(internal, &id, false);
        let name = after
            .iter()
            .find(|v| !before.contains(&v.name))
            .or_else(|| after.first())
            .map(|v| v.name.clone());
        if let Some(name) = name {
            written.push((device.to_string(), name));
        }
    }
    if written.len() == 2 {
        let line = serde_json::json!({
            "ts": now,
            "local_device": written[0].0,
            "local": written[0].1,
            "other_device": written[1].0,
            "other": written[1].1,
        })
        .to_string();
        append_clash_line(internal, &id, path, &line);
    } else {
        crate::logging::write(&format!(
            "[delu-sync] clash snapshot incomplete for {path}: {} of 2 sides written",
            written.len()
        ));
    }
}

/// One more line of `id`'s clash sidecar (`clash-pairs.jsonl` beside its snapshots).
fn append_clash_line(internal: &Path, id: &str, path: &str, line: &str) {
    let sidecar = internal.join("history").join(id).join("clash-pairs.jsonl");
    let mut text = delu_doc::vfs::read_to_string(&sidecar).unwrap_or_default();
    text.push_str(line);
    text.push('\n');
    if let Err(e) = delu_doc::vfs::write(&sidecar, text) {
        crate::logging::write(&format!(
            "[delu-sync] clash pair record failed for {path}: {e}"
        ));
    }
}

/// A sign that another sync tool also writes this library (BRIEF §4.4,
/// "Don't double up", sync-protocol §7.6): two engines writing one folder
/// is how notes get hurt, so Settings warns and offers to pause Delu Sync.
/// Signals with no filesystem marker (iCloud on Windows, a browser OPFS
/// vault, Android shared folders) simply never fire — documented here
/// rather than guessed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExternalSync {
    /// A `.git` folder sits at the vault root while built-in git sync is off.
    GitFolder,
    /// Syncthing/Dropbox conflict copies appeared in the vault.
    ConflictCopies,
    /// The vault root is under `~/Library/Mobile Documents` (iCloud Drive).
    ICloudDrive,
    /// The vault root is under `~/Library/CloudStorage/*` (Dropbox,
    /// OneDrive, Google Drive, or iCloud via File Provider).
    CloudStorage,
    /// The vault root is under `~/Dropbox` with a `.dropbox` marker.
    Dropbox,
}

impl ExternalSync {
    /// One plain clause for the warning row.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::GitFolder => "A .git folder sits here, but built-in git sync is off",
            Self::ConflictCopies => "Syncthing or Dropbox conflict copies appeared here",
            Self::ICloudDrive => "This folder is in iCloud Drive",
            Self::CloudStorage => {
                "This folder is in a cloud-storage folder (Dropbox, OneDrive, Google Drive, or iCloud)"
            }
            Self::Dropbox => "This folder is in Dropbox",
        }
    }
}

/// The external-sync signals for one Delu Sync library, pure over its
/// inputs (the caller reads `.git`/`.dropbox` existence and the conflict
/// copy paths through the vault's own storage, web included). Delu's own
/// conflict copies never count: they are clash evidence, not a second tool.
pub(crate) fn external_sync_signals(
    root: &Path,
    home: Option<&Path>,
    git_on: bool,
    has_git_dir: bool,
    dropbox_marker: bool,
    copy_paths: &[String],
) -> Vec<ExternalSync> {
    let mut out = Vec::new();
    if has_git_dir && !git_on {
        out.push(ExternalSync::GitFolder);
    }
    if copy_paths.iter().any(|p| {
        delu_sync::detect_conflict_copy(p)
            .is_some_and(|c| !matches!(c.source, delu_sync::ConflictSource::Delu))
    }) {
        out.push(ExternalSync::ConflictCopies);
    }
    if let Some(home) = home {
        if root
            .strip_prefix(home.join("Library").join("Mobile Documents"))
            .is_ok()
        {
            out.push(ExternalSync::ICloudDrive);
        } else if root
            .strip_prefix(home.join("Library").join("CloudStorage"))
            .is_ok()
        {
            out.push(ExternalSync::CloudStorage);
        } else if dropbox_marker && root.strip_prefix(home.join("Dropbox")).is_ok() {
            out.push(ExternalSync::Dropbox);
        }
    }
    out
}

/// The History id for a file with no document id: stable per path, so
/// every pre-sync snapshot of one sidecar lands in one History folder.
fn derived_id(path: &str) -> String {
    format!("p-{}", &delu_crypt::sha256_hex(path.as_bytes())[..16])
}

/// The snapshot extension for `path`: its own extension when it is a
/// short lowercase one History accepts, else `dat`. The rule itself
/// is `versions::valid_ext`'s (N1: one definition, two crates).
fn ext_of(path: &str) -> String {
    path.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| delu_doc::versions::valid_ext(ext))
        .unwrap_or_else(|| "dat".to_owned())
}

// ---------------------------------------------------------------------------
// Ports bundle and configuration
// ---------------------------------------------------------------------------

/// The ports one Delu Sync operation needs, built from the app's adapters.
#[derive(Clone)]
pub(crate) struct Ports {
    pub(crate) http: Arc<dyn HttpClient + Send + Sync>,
    pub(crate) clock: PlatformClock,
}

impl Default for Ports {
    fn default() -> Self {
        #[cfg(not(target_family = "wasm"))]
        let http = crate::delu_egress::sync_http(address_is_new);
        #[cfg(target_family = "wasm")]
        let http = crate::delu_egress::sync_http_web();
        Self {
            http,
            clock: PlatformClock::default(),
        }
    }
}

fn client_config(prefs: &prefs::SyncPrefs, creation_secret: Option<String>) -> ClientConfig {
    ClientConfig {
        server_origin: prefs.delu_server_origin(),
        device_name: prefs.device_name(),
        creation_secret,
    }
}

/// What a server's creation secret is saved under ([`prefs::server_name`]).
pub(crate) fn creation_secret_key(server: &str) -> String {
    format!("delu-creation-secret:{server}")
}

/// The stored setup password (creation secret) for `origin`'s server, when one
/// was typed for it. Read through the caller's secret store; never logged.
pub(crate) async fn creation_secret_for(
    secrets: &(dyn SecretStore + Send + Sync),
    origin: &str,
) -> Option<String> {
    let key = creation_secret_key(&prefs::server_name(origin)?);
    secrets
        .get(&key)
        .await
        .ok()?
        .map(|v| v.expose().to_owned())
        .filter(|s| !s.is_empty())
}

/// What a server said when asked whether it would make a new copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreationCheck {
    /// It would, or it is older than the question, which creating then finds
    /// out. The only answer that lets set-up go on.
    Open,
    /// It does not take what this device has for it.
    Refused,
    /// It makes no new copies, whoever asks.
    Closed,
    /// It asks for a pause.
    Busy,
    /// A sync server that could not answer, with the status it gave.
    Failing(u16),
    /// No sync server answers there.
    Unreachable,
    /// The address is not one the setup password may be sent to.
    NotHttps,
}

/// Asks the server, before a recovery key is made, whether it would let a new
/// copy be made with the setup password `typed`, or else the one saved for it.
/// The password goes only where a sync client would send it: `https`, or this
/// computer.
pub(crate) async fn creation_check(
    ports: &Ports,
    secrets: &(dyn SecretStore + Send + Sync),
    origin: &str,
    typed: Option<&str>,
) -> CreationCheck {
    let origin = origin.trim_end_matches('/');
    if delu_sync::qr::validate_server_origin(origin).is_err() {
        // Something after the host is a wrong address, not a missing "s".
        return if origin.starts_with("https://") {
            CreationCheck::Unreachable
        } else {
            CreationCheck::NotHttps
        };
    }
    let secret = match typed {
        Some(typed) => Some(typed.to_owned()),
        None => creation_secret_for(secrets, origin).await,
    };
    let mut request = HttpRequest::new(HttpMethod::Get, format!("{origin}/v1/creation"));
    if let Some(secret) = &secret {
        request = request.header("X-Delu-Creation-Secret", b64_encode(secret.as_bytes()));
    }
    let Ok(response) = ports.http.send(request).await else {
        return CreationCheck::Unreachable;
    };
    match (response.status, server_code(&response.body).as_deref()) {
        (204, _) => CreationCheck::Open,
        (403, Some("creation_closed")) => CreationCheck::Refused,
        (403, Some("creation_off")) => CreationCheck::Closed,
        // A server from before the question.
        (404, Some("not_found")) => CreationCheck::Open,
        (429, Some(_)) => CreationCheck::Busy,
        (status, Some(_)) => CreationCheck::Failing(status),
        // A web page or a proxy's error: no sync server.
        _ => CreationCheck::Unreachable,
    }
}

impl CreationCheck {
    /// Why set-up cannot go on, where no password would change it.
    pub(crate) fn failure(self) -> Option<DeluFailure> {
        match self {
            Self::Open | Self::Refused => None,
            Self::Closed => Some(DeluFailure::Other(CREATION_OFF.to_owned())),
            Self::Busy => Some(DeluFailure::RateLimited {
                retry_after_secs: None,
            }),
            Self::Failing(status) => Some(DeluFailure::Other(format!(
                "The server could not answer (error {status}). Try again later, or ask whoever runs it."
            ))),
            Self::Unreachable => Some(DeluFailure::Unreachable),
            Self::NotHttps => Some(DeluFailure::Other(super::setup_ui::NOT_HTTPS.to_owned())),
        }
    }
}

const CREATION_OFF: &str = "This server does not take new copies.";

const SERVER_FULL: &str = "Your sync server is full.";

// ---------------------------------------------------------------------------
// Failures, in the mockup's plain sentences
// ---------------------------------------------------------------------------

/// Why a Delu Sync step failed, as the screens need it. Copy follows
/// `sync-protocol.md` section 7.7 and mockup sections 7-9. Saved in the sync
/// settings while it needs the person ([`DeluStop`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum DeluFailure {
    /// The server only creates vaults for a caller with its creation secret,
    /// and this device has none saved for it.
    Gated,
    /// The recovery key did not unwrap the slot (wrong key or damaged slot).
    WrongRecoveryKey,
    /// A typed pairing code did not work (wrong, or the session ended).
    WrongCode,
    /// The pairing session expired (410 gone).
    Expired,
    /// This device was removed from the vault.
    Revoked,
    /// The recovery key was used here and the key change it owes is not made:
    /// this device only reads (§7.2).
    KeyOwed {
        /// The server has no room for it.
        full: bool,
    },
    /// The recovery key was used on another device since it was used here.
    RecoveredElsewhere,
    /// This device's clock is more than five minutes out.
    ClockSkew,
    /// The server could not be reached.
    Unreachable,
    /// The vault does not exist on the server (404 `vault_not_found`, e.g.
    /// the 7-day purge after a delete has run). Distinct from `Expired`
    /// (410 `gone`, a pairing session or deleting vault past its grace).
    VaultGone,
    /// The vault is not in the state this call needs (409 `invalid_state`,
    /// e.g. cancelling a deletion that another device already cancelled).
    AlreadyActive,
    /// The server asked the client to slow down (429, with `Retry-After`
    /// seconds when sent). Rounds that hit this made progress first.
    RateLimited {
        /// Server-provided wait in seconds, when sent.
        retry_after_secs: Option<u64>,
    },
    /// H2: the round paused on a mass delete (empty-looking folder), with
    /// the number of files it would have deleted. No retry until the person
    /// restores or confirms the deletions.
    MassDeletePaused(usize),
    /// The server shows an older or different history than this device last
    /// saw. Nothing is sent until the person merges with it.
    ServerWentBack,
    /// The server has no record of this device: it was added after the
    /// backup the server was restored from.
    UnknownDevice,
    /// The server has no room left (507). The change waits on this device.
    ServerFull,
    /// The server's host takes no more requests until midnight UTC (the
    /// free plan's allowance for the day is used up).
    DailyLimit,
    /// The server's host stopped a request that ran over one of its limits.
    ServerLimit,
    /// The server is from before this app (§7.5). The notes wait on this
    /// device until the server is updated.
    OldServer,
    /// The server sent a key that no device this one trusts signed. Syncing
    /// stays stopped until the person has seen to the server.
    UncheckedKey,
    /// What the other devices last sent cannot be read, so none of it is
    /// arriving. Rounds go on, and end this when one of theirs reads again.
    NothingReadable,
    /// The server's copy to start from after a removal is not one the devices
    /// made. Syncing stays stopped until the person has seen to the server.
    RootRefused,
    /// Another device changed the sync key without this one. Only adding
    /// this device again gets it the new key.
    LeftOut,
    /// Merge and sync met a key from a device this one has never seen
    /// (§7.2): adding this device again from it is the way on.
    NewSigner,
    /// Another device asked the server to delete the vault (410
    /// `vault_deleting`); it can still be cancelled within the grace.
    VaultDeleting {
        /// When the server purges the copy, Unix milliseconds.
        purge_after_ms: i64,
        /// Whether the recovery key asked: then only the key cancels.
        by_key: bool,
    },
    /// A device asked to cancel a delete that only the recovery key can.
    KeyDelete,
    /// This device's sync state can't be used.
    DamagedState,
    /// This device's key for the vault is gone from its secret store, or
    /// cannot be read. Only getting a key again helps: adding this device, or
    /// the recovery key.
    KeyLost,
    /// The vault is a newer version than this build understands.
    UpdateNeeded,
    /// Anything else, with a sentence safe to show.
    Other(String),
}

impl DeluFailure {
    /// Whether syncing stays stopped until the person does something. One
    /// that passes by itself is not such a case. A server out of reach is one
    /// only after a long silence, which the caller judges
    /// (`dsync_long_silent`).
    pub(crate) fn needs_you(&self) -> bool {
        match self {
            Self::Revoked
            | Self::KeyOwed { .. }
            | Self::RecoveredElsewhere
            | Self::ServerWentBack
            | Self::UnknownDevice
            | Self::VaultGone
            | Self::VaultDeleting { .. }
            | Self::MassDeletePaused(_)
            | Self::ServerFull
            | Self::OldServer
            | Self::ClockSkew
            | Self::DamagedState
            | Self::KeyLost
            | Self::UpdateNeeded
            | Self::UncheckedKey
            | Self::NothingReadable
            | Self::RootRefused
            | Self::LeftOut
            | Self::NewSigner => true,
            Self::Gated
            | Self::WrongRecoveryKey
            | Self::WrongCode
            | Self::Expired
            | Self::AlreadyActive
            | Self::KeyDelete
            | Self::RateLimited { .. }
            | Self::DailyLimit
            | Self::ServerLimit
            | Self::Unreachable
            | Self::Other(_) => false,
        }
    }

    /// The sentence for a failure panel (mockup sections 7-9).
    pub(crate) fn sentence(&self, host: &str) -> String {
        match self {
            Self::Gated => format!(
                "{host} asks for a setup password."
            ),
            Self::WrongRecoveryKey => {
                "That key does not open this library. Check the Library ID too.".to_owned()
            }
            Self::WrongCode => {
                "Those digits don\u{2019}t match. Check them on the other device.".to_owned()
            }
            Self::Expired => {
                "That invite has run out. Press Add on the other device again.".to_owned()
            }
            Self::Revoked => format!(
                "This device was removed from Delu Sync on {host}. It can no longer sync. Files already on this device are unchanged."
            ),
            Self::KeyOwed { full } => {
                let why = "Your other devices are signed out, but the synced copy still has its old key. Until that changes, this device only reads.";
                if *full {
                    format!("{SERVER_FULL} {why}")
                } else {
                    why.to_owned()
                }
            }
            Self::RecoveredElsewhere => {
                "Your recovery key was used on another device. Use it here to sync again.".to_owned()
            }
            Self::ClockSkew => {
                "This device's clock looks wrong. Check the date and time, then sync again."
                    .to_owned()
            }
            Self::Unreachable => {
                format!("Can't reach {host}. Check your connection, then try again. Your files on this device are not affected.")
            }
            Self::VaultGone => {
                "The synced copy is gone from the server. Your files on this device are unchanged. If you started over on another device, add this one again with a code from it. If not, turn Delu Sync on again to make a new copy."
                    .to_owned()
            }
            Self::AlreadyActive => {
                "The synced copy is already in use on the server.".to_owned()
            }
            Self::RateLimited { .. } => {
                "The server is busy. Wait a moment, then try again.".to_owned()
            }
            Self::MassDeletePaused(1) => {
                "Delu Sync paused: 1 synced file is gone from this folder".to_owned()
            }
            Self::MassDeletePaused(gone) => {
                format!("Delu Sync paused: {gone} synced files are gone from this folder")
            }
            Self::ServerWentBack => {
                "Syncing stopped: the server is older than what this device last saw. Nothing here has changed."
                    .to_owned()
            }
            Self::UnknownDevice => {
                "The server does not know this device. If it was restored from a backup, add this device again."
                    .to_owned()
            }
            Self::ServerFull => {
                "Your sync server is full. Your changes are saved on this device and will sync when there is room."
                    .to_owned()
            }
            Self::DailyLimit => {
                format!(
                    "Your sync server has used up Cloudflare's free limit for today. Your changes are saved on this device and will sync after {}. To get rid of the synced copy sooner, delete the server in your Cloudflare account.",
                    super::model::utc_midnight_at(crate::time::local_offset())
                )
            }
            Self::ServerLimit => {
                "Your sync server ran over a Cloudflare limit. Your changes are saved on this device, and Delupad will try again."
                    .to_owned()
            }
            // A server Delupad made is updated from the device that holds its record.
            Self::OldServer
                if host.ends_with(".workers.dev")
                    && prefs::get().delu_made.as_ref().is_none_or(|made| {
                        prefs::server_name(&made.address).as_deref() != Some(host)
                    }) =>
            {
                "Your sync server is older than this app. Update it from the device that set it up. Your notes are unchanged.".to_owned()
            }
            Self::OldServer => delu_sync::client::ClientError::OldServer.to_string(),
            Self::UncheckedKey => {
                "This server sent a key that Delupad could not check, so syncing stopped. Your notes are unchanged. Check the server address, or ask whoever runs the server."
                    .to_owned()
            }
            Self::NothingReadable => {
                "Your other devices' changes cannot be read from this sync server. Your notes here are unchanged. Check the server address, or ask whoever runs the server."
                    .to_owned()
            }
            Self::RootRefused => {
                "Syncing stopped: your server sent a copy of your library that your devices did not make. Your notes are unchanged. Check the server address, or ask whoever runs the server."
                    .to_owned()
            }
            Self::NewSigner => {
                "Syncing stopped: the sync key was changed by a device this one doesn't know. Your notes are unchanged. If you added a device after restoring the server, use that device to add this one again. If you didn't, don't add it: someone else may be using your server."
                    .to_owned()
            }
            Self::LeftOut => {
                "This device was left out when the sync key changed, so syncing stopped here. Your notes are unchanged."
                    .to_owned()
            }
            Self::VaultDeleting {
                purge_after_ms,
                by_key,
            } => {
                // A reason saved by an earlier build has no date.
                let when = if *purge_after_ms > 0 {
                    format!(
                        ", gone on {}",
                        super::model::day_of(*purge_after_ms, crate::time::local_offset())
                    )
                } else {
                    String::new()
                };
                format!(
                    "The synced copy on {host} is being deleted{when}. {} Syncing has stopped here, and your files on this device are unchanged. If you started over on another device, add this one again with a code from it.",
                    super::model::who_can_cancel(*by_key)
                )
            }
            Self::KeyDelete => super::model::who_can_cancel(true).to_owned(),
            Self::DamagedState => {
                "Sync state on this device is damaged. Turn Delu Sync off and on again.".to_owned()
            }
            Self::KeyLost => {
                "This device has lost its sync key, so nothing is syncing. Your notes are unchanged."
                    .to_owned()
            }
            Self::UpdateNeeded => "Update this device to keep syncing.".to_owned(),
            Self::Other(why) => why.clone(),
        }
    }
}

/// Said when a step stopped after the server may already have done it: never
/// that nothing was changed.
pub(crate) const UNFINISHED: &str =
    "This did not finish, and the server may already have done it. Try again.";

/// Reads a saved reason. An earlier build saved `VaultDeleting` without its
/// date; refusing it would set aside every sync setting with it.
fn saved_why<'de, D: serde::Deserializer<'de>>(from: D) -> Result<DeluFailure, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    if value.as_str() == Some("VaultDeleting") {
        return Ok(DeluFailure::VaultDeleting {
            purge_after_ms: 0,
            by_key: false,
        });
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

/// Why syncing is stopped until the person acts, and for which library: the
/// one record Settings and the sign outside it both read. Saved, so a restart
/// does not silence it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DeluStop {
    /// What the person has to know.
    #[serde(deserialize_with = "saved_why")]
    pub(crate) why: DeluFailure,
    /// The library folder it is about, as the settings' `delu_root` names it.
    pub(crate) root: String,
}

impl From<&delu_sync::client::ClientError> for DeluFailure {
    fn from(error: &delu_sync::client::ClientError) -> Self {
        failure_of_client(error, false)
    }
}

impl From<delu_sync::client::ClientError> for DeluFailure {
    fn from(error: delu_sync::client::ClientError) -> Self {
        failure_of_client(&error, false)
    }
}

/// Maps a client-ceremony failure. `recovering` selects the wrong-recovery-key
/// sentence for an authentication failure (a damaged slot reads the same).
pub(crate) fn failure_of_client(
    error: &delu_sync::client::ClientError,
    recovering: bool,
) -> DeluFailure {
    use delu_sync::client::ClientError;
    match error {
        ClientError::Rejected {
            code,
            retry_after_secs,
            ..
        } => match code.as_str() {
            "creation_closed" => DeluFailure::Gated,
            "creation_off" => DeluFailure::Other(CREATION_OFF.to_owned()),
            "revoked" => DeluFailure::Revoked,
            "gone" => DeluFailure::Expired,
            "vault_not_found" => DeluFailure::VaultGone,
            "key_delete" => DeluFailure::KeyDelete,
            "invalid_state" => DeluFailure::AlreadyActive,
            "too_many_devices" => DeluFailure::Other(format!(
                "This library already has {} devices, the most it can have. Remove one to add another.",
                delu_crypt::MAX_DEVICES
            )),
            "clock_skew" => DeluFailure::ClockSkew,
            "rate_limited" => DeluFailure::RateLimited {
                retry_after_secs: *retry_after_secs,
            },
            "storage_full" => DeluFailure::Other(SERVER_FULL.into()),
            "recover_waiting" => DeluFailure::Other(
                "Finish using your recovery key on the other device first, or use it here.".into(),
            ),
            "daily_limit" => DeluFailure::DailyLimit,
            "internal_error" => DeluFailure::Other(SERVER_PROBLEM.into()),
            "server_limit" => DeluFailure::ServerLimit,
            _ => DeluFailure::Other(format!(
                "Your sync server refused the request ({code}). Your notes are unchanged. Try again later, or ask whoever runs the server."
            )),
        },
        ClientError::Deleting(deleting) => DeluFailure::VaultDeleting {
            purge_after_ms: deleting.purge_after_ms,
            by_key: deleting.by_key,
        },
        ClientError::Unfinished(_) => DeluFailure::Other(UNFINISHED.to_owned()),
        ClientError::Pending => DeluFailure::Expired,
        ClientError::Crypto(delu_crypt::Error::BadSignature) => DeluFailure::UncheckedKey,
        ClientError::Crypto(delu_crypt::Error::NotWrapped) => DeluFailure::LeftOut,
        ClientError::UnfamiliarSigner => DeluFailure::NewSigner,
        ClientError::RecoveredElsewhere => DeluFailure::RecoveredElsewhere,
        ClientError::OldServer => DeluFailure::OldServer,
        ClientError::NotSyncedYet => DeluFailure::Other("Sync once, then add a device.".to_owned()),
        ClientError::Crypto(delu_crypt::Error::Authentication) if recovering => {
            DeluFailure::WrongRecoveryKey
        }
        ClientError::Transport(_) | ClientError::NoServer => DeluFailure::Unreachable,
        ClientError::Crypto(_) if recovering => DeluFailure::WrongRecoveryKey,
        ClientError::Crypto(delu_crypt::Error::UnknownVersion(_))
        | ClientError::Manifest(delu_sync::manifest::ManifestError::UnknownVersion(_)) => {
            DeluFailure::UpdateNeeded
        }
        ClientError::BadResponse | ClientError::Crypto(_) | ClientError::Manifest(_) => {
            DeluFailure::Other(UNREADABLE.to_owned())
        }
        other => DeluFailure::Other(other.to_string()),
    }
}

/// The server failed. Whoever set it up through Delupad runs it, so nobody is sent elsewhere.
const SERVER_PROBLEM: &str =
    "Your sync server had a problem. Your notes are unchanged. Try again in a few minutes.";

/// For what the server sends that cannot be made sense of: the reason is in the
/// log, not on the screen.
pub(super) const UNREADABLE: &str = "Your sync server sent something Delupad could not read. Your notes are unchanged. Try again, or ask whoever runs the server.";

pub(crate) fn failure_of_engine(error: &delu_sync::engine::EngineError) -> DeluFailure {
    use delu_sync::engine::EngineError;
    match error {
        // A round says more than a ceremony does about these two.
        EngineError::Client(delu_sync::client::ClientError::Rejected { code, .. })
            if code == "storage_full" =>
        {
            DeluFailure::ServerFull
        }
        EngineError::Client(delu_sync::client::ClientError::Rejected {
            status: 401, code, ..
        }) if code == "bad_signature" => DeluFailure::UnknownDevice,
        EngineError::Client(e) => failure_of_client(e, false),
        EngineError::Port(_) => DeluFailure::Unreachable,
        EngineError::BadState => DeluFailure::DamagedState,
        EngineError::Rollback => DeluFailure::ServerWentBack,
        EngineError::NotListed => DeluFailure::Other("Sync once, then remove the device.".into()),
        EngineError::RecoveryKeyDiffers { .. } => DeluFailure::Other(error.to_string()),
        EngineError::MassDeletePaused { deletes, .. } => DeluFailure::MassDeletePaused(*deletes),
        EngineError::RootRefused => DeluFailure::RootRefused,
        EngineError::Crypto(delu_crypt::Error::UnknownVersion(_))
        | EngineError::Manifest(delu_sync::manifest::ManifestError::UnknownVersion(_)) => {
            DeluFailure::UpdateNeeded
        }
        EngineError::Manifest(_)
        | EngineError::Crypto(_)
        | EngineError::Graph(_)
        | EngineError::Planner(_)
        | EngineError::MissingContent { .. }
        | EngineError::BlobHashMismatch { .. } => DeluFailure::Other(UNREADABLE.to_owned()),
        other => DeluFailure::Other(other.to_string()),
    }
}

/// Whether the server refused because a Recover's key change is not made.
pub(crate) fn refused_for_recover(error: &delu_sync::client::ClientError) -> bool {
    matches!(
        error,
        delu_sync::client::ClientError::Rejected { code, .. } if code == "recover_waiting"
    )
}

/// Why the key change a Recover owes is not made, as the screens say it.
pub(crate) fn failure_of_owed(owed: delu_sync::engine::KeyOwed) -> DeluFailure {
    use delu_sync::engine::KeyOwed;
    match owed {
        KeyOwed::ServerFull => DeluFailure::KeyOwed { full: true },
        KeyOwed::RecoveredElsewhere => DeluFailure::RecoveredElsewhere,
        _ => DeluFailure::KeyOwed { full: false },
    }
}

/// Why a change is still waiting after a round that otherwise ran: what the
/// server answered to it, or that no answer came.
pub(crate) fn failure_of_refusal(refusal: Option<&delu_sync::engine::Refusal>) -> DeluFailure {
    let Some(refused) = refusal else {
        return DeluFailure::Unreachable;
    };
    failure_of_engine(&delu_sync::engine::EngineError::Client(
        delu_sync::client::ClientError::Rejected {
            status: refused.status,
            code: refused.code.clone(),
            retry_after_secs: refused.retry_after_secs,
        },
    ))
}

/// When the next round may run after `failure`, as a debounce edit
/// timestamp (the debounce fires 120 s after it) plus the new consecutive
/// failure count. Terminal kinds (`Revoked`, `VaultGone`, `AlreadyActive`)
/// never re-arm. A 429 holds the count (the round made journal progress
/// before the server said slow down) and retries at `Retry-After`, capped
/// at 60 s (default 60 s when the server sent none). A daily limit holds the
/// count too and waits for midnight UTC. Everything else backs
/// off exponentially from 120 s: in front it stays at 2 minutes, so a server
/// that is back is found soon; `away` it grows to 30 minutes. Zed's
/// reconnect doubles to a fixed cap the same way (`zed:crates/client/src/client.rs`,
/// `MAX_RECONNECTION_DELAY`, 30 s for its open socket); ours is longer because
/// each try is a whole round.
pub(crate) fn retry_edit_at(
    failure: &DeluFailure,
    failures_before: u32,
    now_ms: u64,
    away: bool,
) -> (Option<u64>, u32) {
    const IDLE_MS: u64 = 120_000;
    let cap_ms: u64 = if away { 1_800_000 } else { IDLE_MS };
    match failure {
        DeluFailure::Revoked
        | DeluFailure::VaultGone
        | DeluFailure::AlreadyActive
        | DeluFailure::ServerWentBack
        | DeluFailure::UnknownDevice
        | DeluFailure::UncheckedKey
        | DeluFailure::NothingReadable
        | DeluFailure::RootRefused
        | DeluFailure::LeftOut
        | DeluFailure::NewSigner
        | DeluFailure::KeyLost
        | DeluFailure::UpdateNeeded
        | DeluFailure::MassDeletePaused(_) => (None, failures_before),
        DeluFailure::RateLimited { retry_after_secs } => {
            let wait_ms = retry_after_secs
                .map(|s| (s * 1000).min(60_000))
                .unwrap_or(60_000);
            (
                Some((now_ms + wait_ms).saturating_sub(IDLE_MS)),
                failures_before,
            )
        }
        // The host takes nothing more until midnight UTC, which is what a
        // server's Retry-After says too. Coming back to the app still tries.
        DeluFailure::DailyLimit => {
            const DAY_MS: u64 = 86_400_000;
            let midnight = (now_ms / DAY_MS + 1) * DAY_MS;
            (Some(midnight.saturating_sub(IDLE_MS)), failures_before)
        }
        _ => {
            let failures = failures_before.saturating_add(1);
            let shift = (failures - 1).min(4);
            let delay_ms = (IDLE_MS << shift).min(cap_ms);
            (Some((now_ms + delay_ms).saturating_sub(IDLE_MS)), failures)
        }
    }
}

/// Clears a dead vault's binding from prefs (H5): the next Turn on reaches
/// fresh consent instead of resuming the corpse. Library files, keychain
/// device keys, and other vaults' state are untouched.
pub(crate) fn clear_dead_vault_binding(p: &mut prefs::SyncPrefs) {
    p.delu_enabled = false;
    p.delu_consent_pending = 0;
    p.delu_deleting = false;
    p.delu_delete_at = 0;
    p.delu_delete_by_key = false;
    p.delu_newer_missing = false;
    p.delu_starting_over = String::new();
    p.delu_old_copy = String::new();
    p.delu_vault_id = String::new();
    p.delu_root = String::new();
    p.delu_vault_origin = String::new();
    p.delu_line = None;
    p.delu_last_sync_secs = 0;
}

/// Deletes every sync-state key belonging to `vault_id` (cursor, scan,
/// journal, sealed manifests, base texts). Returns how many were removed.
/// Never touches library files.
pub(crate) async fn clear_vault_state(store: &PlatformStateStore, vault_id: VaultId) -> usize {
    let mut removed = 0;
    for prefix in [
        format!("state/{vault_id}"),
        format!("scan/{vault_id}"),
        format!("journal/{vault_id}/"),
        format!("sealed/{vault_id}/"),
        format!("base/{vault_id}/"),
    ] {
        #[cfg(not(target_family = "wasm"))]
        let keys = store.keys_with_prefix(&prefix);
        #[cfg(target_family = "wasm")]
        let keys = store.keys_with_prefix(&prefix).await;
        for key in keys {
            if store.delete(&key).await.is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

// ---------------------------------------------------------------------------
// One sync round
// ---------------------------------------------------------------------------

/// Why a round did not run, or did not finish.
#[derive(Debug)]
pub(crate) enum RoundError {
    /// This device has no usable key for the vault.
    KeyLost,
    /// The engine stopped.
    Engine(delu_sync::engine::EngineError),
}

impl std::fmt::Display for RoundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KeyLost => f.write_str("no usable sync key on this device"),
            Self::Engine(e) => e.fmt(f),
        }
    }
}

impl<E: Into<delu_sync::engine::EngineError>> From<E> for RoundError {
    fn from(error: E) -> Self {
        Self::Engine(error.into())
    }
}

impl From<&RoundError> for DeluFailure {
    fn from(error: &RoundError) -> Self {
        match error {
            RoundError::KeyLost => Self::KeyLost,
            RoundError::Engine(e) => failure_of_engine(e),
        }
    }
}

/// A round that moves fewer files than this says only "Syncing…": an ordinary one does not
/// flicker.
pub(crate) const MANY_FILES: usize = 100;

/// Whether the line is worth drawing again at `at`: about a hundred times in a long round, and
/// never for each file.
pub(crate) fn worth_telling(at: FileProgress) -> bool {
    at.total >= MANY_FILES
        && (at.done.is_multiple_of((at.total / 100).max(10)) || at.done == at.total)
}

/// Only a server no round has finished against may be a Cloudflare address that is still
/// starting. One that has worked and does not answer now is said so after one try.
pub(crate) fn address_is_new() -> bool {
    prefs::get().delu_last_sync_secs == 0
}

/// One sync round over the library at `root`: pull and merge under the
/// section 4 rules, then push what changed. Blocking IO stays on the
/// caller's background executor; the history hook snapshots first.
#[allow(clippy::print_stderr)]
pub(crate) async fn run_round(
    ports: &Ports,
    secrets: &(dyn SecretStore + Send + Sync),
    prefs: &prefs::SyncPrefs,
    root: &Path,
    vault_id: VaultId,
    allow_mass_deletes: bool,
    told: &(dyn Fn(FileProgress) + Send + Sync),
) -> Result<RoundReport, RoundError> {
    let mut rng = platform_random();
    let config = client_config(prefs, None);
    let mut client = Client::try_new(
        ports.http.as_ref(),
        secrets,
        &ports.clock,
        config.clone(),
        &mut rng,
    )?;
    let session = match client.load_session(vault_id).await {
        Ok(Some(session)) => session,
        // The secret store did not answer: the key may well be there.
        Err(e @ delu_sync::client::ClientError::Transport(_)) => return Err(e.into()),
        Ok(None) | Err(_) => return Err(RoundError::KeyLost),
    };
    #[cfg(not(target_family = "wasm"))]
    let vault = EditorLockedVault::new(
        FsVault::open(root)
            .map_err(|e| delu_sync::engine::EngineError::Port(PortError::Io(e.to_string())))?,
        root.to_path_buf(),
    );
    #[cfg(target_family = "wasm")]
    let vault = VfsVault::new(root.to_path_buf());
    let state = platform_state_store();
    let history = AppHistory::open(root, prefs.device_name());
    let mut engine = SyncEngine::new(
        ports.http.as_ref(),
        secrets,
        &vault,
        &state,
        &ports.clock,
        &mut rng,
        history.clone(),
        config,
        session,
        false,
    );
    engine.set_allow_mass_delete(allow_mass_deletes);
    engine.set_on_progress(told);
    let result = engine.sync_round().await;
    // Post-round pass (sync-removed-notes §2.3, R3-B1): only when the
    // round landed. An errored or paused round (MassDeletePaused,
    // transport failure) applied nothing the hooks recorded as
    // removed, so the pass must not run at all — notes missing from
    // disk for other reasons are never trashed. Its failures are
    // logged, never turned into a round error.
    let mut trashed: Vec<String> = Vec::new();
    if result.is_ok() {
        let now_ms = u64::try_from(ports.clock.now_ms()).unwrap_or(0);
        match history.finish_told_removed(now_ms) {
            Ok(report) => {
                // The outcome sentence counts true deletes the pass
                // trashed, not every removed path (a rename's old path
                // is not a deletion).
                trashed = report
                    .trashed
                    .iter()
                    .map(|(_, path)| path.clone())
                    .collect();
                for (id, why) in &report.failed {
                    crate::logging::write(&format!(
                        "[delu-sync] sync-removed pass failed for {id}: {why}"
                    ));
                }
            }
            Err(e) => {
                crate::logging::write(&format!("[delu-sync] sync-removed pass failed: {e}"));
            }
        }
    }
    history.fit_budget();
    Ok(result.map(|mut r| {
        r.remote_deletes = trashed;
        r
    })?)
}

/// Whether the library at `root` holds anything a round would still send. Looks at the disk
/// only: no request, nothing written.
pub(crate) async fn has_unsent(
    ports: &Ports,
    secrets: &(dyn SecretStore + Send + Sync),
    prefs: &prefs::SyncPrefs,
    root: &Path,
    vault_id: VaultId,
) -> Result<bool, delu_sync::engine::EngineError> {
    let mut rng = platform_random();
    let config = client_config(prefs, None);
    let mut client = Client::try_new(
        ports.http.as_ref(),
        secrets,
        &ports.clock,
        config.clone(),
        &mut rng,
    )?;
    let session = client
        .load_session(vault_id)
        .await
        .ok()
        .flatten()
        .ok_or(delu_sync::engine::EngineError::BadState)?;
    #[cfg(not(target_family = "wasm"))]
    let vault = FsVault::open(root)
        .map_err(|e| delu_sync::engine::EngineError::Port(PortError::Io(e.to_string())))?;
    #[cfg(target_family = "wasm")]
    let vault = VfsVault::new(root.to_path_buf());
    let state = platform_state_store();
    let mut engine = SyncEngine::new(
        ports.http.as_ref(),
        secrets,
        &vault,
        &state,
        &ports.clock,
        &mut rng,
        NoopHistory,
        config,
        session,
        false,
    );
    engine.has_unsent().await
}

/// The notes this library shares with the synced copy, for the sheet that asks before a
/// joined or recovered device's first round. Reads only.
pub(crate) async fn join_preview(
    ports: &Ports,
    secrets: &(dyn SecretStore + Send + Sync),
    state: &PlatformStateStore,
    prefs: &prefs::SyncPrefs,
    root: &Path,
    vault_id: VaultId,
) -> Result<JoinPreview, delu_sync::engine::EngineError> {
    let mut rng = platform_random();
    let config = client_config(prefs, None);
    let mut client = Client::try_new(
        ports.http.as_ref(),
        secrets,
        &ports.clock,
        config.clone(),
        &mut rng,
    )?;
    let session = client
        .load_session(vault_id)
        .await
        .ok()
        .flatten()
        .ok_or(delu_sync::engine::EngineError::BadState)?;
    #[cfg(not(target_family = "wasm"))]
    let vault = FsVault::open(root)
        .map_err(|e| delu_sync::engine::EngineError::Port(PortError::Io(e.to_string())))?;
    #[cfg(target_family = "wasm")]
    let vault = VfsVault::new(root.to_path_buf());
    let mut engine = SyncEngine::new(
        ports.http.as_ref(),
        secrets,
        &vault,
        state,
        &ports.clock,
        &mut rng,
        NoopHistory,
        config,
        session,
        false,
    );
    engine.join_preview().await
}

/// H2 restore over the library at `root`: writes the base copies back over
/// the local deletions a paused round refused, discarding them. Same ports
/// and vault as [`run_round`]; returns how many files came back.
pub(crate) async fn restore_base_copy(
    ports: &Ports,
    secrets: &(dyn SecretStore + Send + Sync),
    prefs: &prefs::SyncPrefs,
    root: &Path,
    vault_id: VaultId,
) -> Result<usize, delu_sync::engine::EngineError> {
    let mut rng = platform_random();
    let config = client_config(prefs, None);
    let mut client = Client::try_new(
        ports.http.as_ref(),
        secrets,
        &ports.clock,
        config.clone(),
        &mut rng,
    )?;
    let session = client
        .load_session(vault_id)
        .await
        .ok()
        .flatten()
        .ok_or(delu_sync::engine::EngineError::BadState)?;
    #[cfg(not(target_family = "wasm"))]
    let vault = EditorLockedVault::new(
        FsVault::open(root)
            .map_err(|e| delu_sync::engine::EngineError::Port(PortError::Io(e.to_string())))?,
        root.to_path_buf(),
    );
    #[cfg(target_family = "wasm")]
    let vault = VfsVault::new(root.to_path_buf());
    let state = platform_state_store();
    let history = AppHistory::open(root, prefs.device_name());
    let mut engine = SyncEngine::new(
        ports.http.as_ref(),
        secrets,
        &vault,
        &state,
        &ports.clock,
        &mut rng,
        history,
        config,
        session,
        false,
    );
    engine.restore_from_base().await
}

/// What needs an engine outside a round. None of these writes a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EngineCall {
    /// Carry on from a server that went back (the Merge and sync press).
    Merge,
    /// List the removed devices a server that went back lets in again.
    ReturnedDevices,
    /// List the devices a removal of these fingerprints would leave without
    /// the new key.
    Unlisted(Vec<String>),
    /// Remove these devices and start a new key (mockup section 4b). Run a
    /// round first.
    Remove(Vec<RemovedDevice>),
    /// Make the key change a Recover still owes.
    ChangeKey,
}

/// Runs `call` and returns the devices it lists, or for the others those the
/// server signed out. A list by fingerprint, with no names.
pub(crate) async fn engine_call(
    ports: &Ports,
    secrets: &(dyn SecretStore + Send + Sync),
    state: &PlatformStateStore,
    prefs: &prefs::SyncPrefs,
    root: &Path,
    vault_id: VaultId,
    call: EngineCall,
) -> Result<Vec<RemovedDevice>, delu_sync::engine::EngineError> {
    let mut rng = platform_random();
    let config = client_config(prefs, None);
    let mut client = Client::try_new(
        ports.http.as_ref(),
        secrets,
        &ports.clock,
        config.clone(),
        &mut rng,
    )?;
    let session = client
        .load_session(vault_id)
        .await
        .ok()
        .flatten()
        .ok_or(delu_sync::engine::EngineError::BadState)?;
    #[cfg(not(target_family = "wasm"))]
    let vault = FsVault::open(root)
        .map_err(|e| delu_sync::engine::EngineError::Port(PortError::Io(e.to_string())))?;
    #[cfg(target_family = "wasm")]
    let vault = VfsVault::new(root.to_path_buf());
    let mut engine = SyncEngine::new(
        ports.http.as_ref(),
        secrets,
        &vault,
        state,
        &ports.clock,
        &mut rng,
        NoopHistory,
        config,
        session,
        false,
    );
    let fingerprints = match call {
        EngineCall::ReturnedDevices => return engine.returned_devices().await,
        EngineCall::Merge => engine.merge_with_server().await?,
        EngineCall::Unlisted(gone) => engine.unlisted_devices(&gone).await?,
        EngineCall::Remove(gone) => engine.remove_devices(&gone).await?,
        EngineCall::ChangeKey => engine.change_key_after_recover().await?,
    };
    Ok(fingerprints
        .into_iter()
        .map(|fingerprint| RemovedDevice {
            fingerprint,
            name: String::new(),
        })
        .collect())
}

// ---------------------------------------------------------------------------
// The vault calls outside a ceremony (devices, delete)
// ---------------------------------------------------------------------------

/// A refused devices, delete or cancel call. A 401 or 403 with no sentence of
/// its own is a device the server no longer lets in.
fn failure_of_vault_call(error: delu_sync::client::ClientError) -> DeluFailure {
    use delu_sync::client::ClientError;
    match &error {
        ClientError::Rejected {
            status: 401 | 403,
            code,
            ..
        } if !matches!(code.as_str(), "clock_skew" | "creation_closed") => DeluFailure::Revoked,
        _ => failure_of_client(&error, false),
    }
}

fn server_code(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    value["error"]["code"].as_str().map(ToOwned::to_owned)
}

/// Runs one of the client's vault calls. None of them reads a stored key: the
/// identity is handed in.
macro_rules! vault_call {
    ($ports:ident, $config:ident, |$client:ident| $call:expr) => {{
        let secrets = delu_ports::MemorySecretStore::new();
        let mut rng = platform_random();
        let mut $client = Client::try_new(
            $ports.http.as_ref(),
            &secrets,
            &$ports.clock,
            $config.clone(),
            &mut rng,
        )?;
        $call.await.map_err(failure_of_vault_call)
    }};
}

/// One enrolled device as the server lists it (mockup section 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServerDevice {
    /// Fingerprint text, as the roster carries it.
    pub fingerprint: String,
    /// Display name when the server knows one.
    pub name: String,
    /// When it was added, in Unix milliseconds, where the device list says.
    pub(crate) added_ms: Option<u64>,
    /// Whether this row is this device (no Remove offered, mockup section 4).
    pub(crate) is_own: bool,
}

/// The server's devices, or without its answer the ones this device knows of,
/// each with the name and time the encrypted device list gives it: `known`,
/// first mention first.
pub(crate) fn device_rows(
    server: Option<Vec<ServerDevice>>,
    known: &[delu_sync::manifest::RosterEntry],
    own: (&str, &str),
) -> Vec<ServerDevice> {
    let (own_fingerprint, own_name) = own;
    let mut rows = server.unwrap_or_else(|| {
        let mut rows: Vec<ServerDevice> = Vec::new();
        for entry in known {
            if rows.iter().all(|row| row.fingerprint != entry.fingerprint) {
                rows.push(ServerDevice {
                    fingerprint: entry.fingerprint.clone(),
                    name: String::new(),
                    added_ms: None,
                    is_own: false,
                });
            }
        }
        rows
    });
    if rows.iter().all(|row| row.fingerprint != own_fingerprint) {
        rows.insert(
            0,
            ServerDevice {
                fingerprint: own_fingerprint.to_owned(),
                name: String::new(),
                added_ms: None,
                is_own: true,
            },
        );
    }
    for row in &mut rows {
        let of = || known.iter().filter(|e| e.fingerprint == row.fingerprint);
        let name = of().find(|e| !e.name.is_empty()).map(|e| e.name.clone());
        row.added_ms = of().find_map(delu_sync::manifest::RosterEntry::added_ms);
        row.is_own = row.fingerprint == own_fingerprint;
        if row.is_own {
            row.name = own_name.to_owned();
        } else if let Some(name) = name {
            row.name = name;
        }
    }
    rows
}

/// Lists the vault's enrolled devices from the server (signed).
pub(crate) async fn list_devices(
    ports: &Ports,
    identity: &DeviceIdentity,
    config: &ClientConfig,
    vault_id: VaultId,
) -> Result<Vec<ServerDevice>, DeluFailure> {
    let listed = vault_call!(ports, config, |client| client
        .list_devices(identity, vault_id))?;
    Ok(listed
        .into_iter()
        .map(|device| ServerDevice {
            fingerprint: device.fingerprint,
            name: device.name,
            added_ms: None,
            is_own: false,
        })
        .collect())
}

/// Soft-deletes the vault on the server (7-day purge grace, section 7.5) and
/// returns when it is purged.
pub(crate) async fn delete_vault(
    ports: &Ports,
    identity: &DeviceIdentity,
    config: &ClientConfig,
    vault_id: VaultId,
) -> Result<i64, DeluFailure> {
    vault_call!(ports, config, |client| client
        .delete_vault(identity, vault_id))
}

/// The server's date for a delete made now, or of the one already running.
pub(crate) async fn delete_date(
    ports: &Ports,
    identity: &DeviceIdentity,
    config: &ClientConfig,
    vault_id: VaultId,
) -> Result<i64, DeluFailure> {
    match vault_call!(ports, config, |client| client
        .delete_date(identity, vault_id))
    {
        Err(DeluFailure::VaultDeleting { purge_after_ms, .. }) => Ok(purge_after_ms),
        other => other,
    }
}

/// Cancels a soft-delete within its grace.
pub(crate) async fn cancel_delete(
    ports: &Ports,
    identity: &DeviceIdentity,
    config: &ClientConfig,
    vault_id: VaultId,
) -> Result<(), DeluFailure> {
    vault_call!(ports, config, |client| client
        .cancel_delete(identity, vault_id))
}

/// How "Start over"'s last step ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Replaced {
    /// The old synced copy is being deleted and the new one is made.
    Done,
    /// Another device deleted the old copy first: no new one was made here.
    Overtaken,
    /// No new copy yet. With `old_deleting` the old one is being deleted, or may be (the
    /// answer never came); without it the old one is as it was.
    Failed {
        /// What went wrong.
        why: DeluFailure,
        /// Whether trying again still has a deletion of ours to carry on from.
        old_deleting: bool,
    },
}

/// The last step of "Start over", run once the new recovery key is kept: deletes the old synced
/// copy, then makes the new one. The deletion goes first because the server accepts it once,
/// which is what keeps two devices from both making a new copy. A new copy the server refuses
/// cancels the deletion. `asked_before` says an earlier try already asked for the deletion, so
/// finding the old copy gone is our own doing. Safe to run again with the same `prepared`.
pub(crate) async fn replace_synced_copy(
    ports: &Ports,
    client: &mut Client<'_, PlatformRandom>,
    config: &ClientConfig,
    old: &DeviceIdentity,
    old_id: VaultId,
    prepared: &mut PreparedVault,
    asked_before: bool,
) -> Replaced {
    match delete_vault(ports, old, config, old_id).await {
        Ok(_) => {}
        Err(DeluFailure::VaultDeleting { .. } | DeluFailure::VaultGone) if asked_before => {}
        Err(DeluFailure::VaultDeleting { .. } | DeluFailure::VaultGone) => {
            return Replaced::Overtaken;
        }
        Err(why) => {
            // With no clear answer the server may have done it.
            let unknown = matches!(why, DeluFailure::Unreachable | DeluFailure::Other(_));
            return Replaced::Failed {
                why,
                old_deleting: unknown || asked_before,
            };
        }
    }
    match client.commit_create(prepared).await {
        Ok(_) => Replaced::Done,
        Err(e) => {
            let cancelled = matches!(
                cancel_delete(ports, old, config, old_id).await,
                Ok(()) | Err(DeluFailure::AlreadyActive)
            );
            Replaced::Failed {
                why: failure_of_client(&e, false),
                old_deleting: !cancelled,
            }
        }
    }
}

/// "Start over" when this device cannot sign the others out: makes the new copy, then deletes
/// the old one with its recovery key, so that a failure leaves both and never none. Safe to
/// run again with the same `prepared`.
pub(crate) async fn replace_with_key(
    client: &mut Client<'_, PlatformRandom>,
    old_id: VaultId,
    old_key: &RecoveryKey,
    prepared: &mut PreparedVault,
) -> Replaced {
    match client.start_over_with_key(prepared, old_id, old_key).await {
        Ok(_) => Replaced::Done,
        Err(e) => Replaced::Failed {
            why: failure_of_client(&e, true),
            old_deleting: false,
        },
    }
}

/// The head manifest id an approver signs into a pairing wrap: the session's
/// pinned head, or the creation snapshot when nothing has synced yet. A device
/// back by the recovery key has none until its first round ends.
pub(crate) fn approver_head(
    session: &VaultSession,
) -> Result<BlobId, delu_sync::client::ClientError> {
    session
        .head_manifest_id
        .ok_or(delu_sync::client::ClientError::NotSyncedYet)
}

/// An ID as it was typed, without the spaces and hyphens it is read in.
fn bare_id(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        // Read off paper, as Crockford has it and the recovery key is read.
        .map(|c| match c {
            'O' | 'o' => '0',
            'I' | 'i' | 'L' | 'l' => '1',
            c => c,
        })
        .collect()
}

/// Parses a typed vault id (Crockford text in either case; spaces and hyphens
/// are dropped).
pub(crate) fn parse_vault_id(text: &str) -> Result<VaultId, DeluFailure> {
    bare_id(text).parse::<VaultId>().map_err(|_| {
        DeluFailure::Other("That Library ID doesn't look right. Copy it again.".into())
    })
}

/// Parses a pairing id the same way.
pub(crate) fn parse_pairing_id(text: &str) -> Result<delu_crypt::PairingId, DeluFailure> {
    bare_id(text)
        .parse::<delu_crypt::PairingId>()
        .map_err(|_| DeluFailure::Other("That Invite ID doesn't look right. Copy it again.".into()))
}

/// What is wrong with an ID typed by hand, for the line under its box. One
/// that is short is not wrong while it is being `typing`.
pub(crate) fn id_says(text: &str, typing: bool) -> Option<String> {
    const LENGTH: usize = 26;
    let id = bare_id(text);
    if id.is_empty() {
        return None;
    }
    if id
        .chars()
        .any(|c| matches!(c.to_ascii_uppercase(), 'I' | 'L' | 'O' | 'U'))
    {
        return Some("IDs never have I, L, O or U.".to_owned());
    }
    let length = id.chars().count();
    if length > LENGTH {
        let over = length - LENGTH;
        let characters = if over == 1 { "character" } else { "characters" };
        return Some(format!("{over} {characters} too many. It has {LENGTH}."));
    }
    if length < LENGTH {
        return (!typing).then(|| match LENGTH - length {
            1 => format!("One character is missing. It has {LENGTH}."),
            short => format!("{short} characters are missing. It has {LENGTH}."),
        });
    }
    // The right length: only what no ID can hold is left.
    id.parse::<VaultId>()
        .is_err()
        .then(|| "That is not an ID. Copy it again.".to_owned())
}

/// The first word of the line a device that is already in copies for one that
/// joins.
const PAIRING_TAG: &str = "delupad-pair";

/// Where to join, as one line to copy: the server's address, the vault id and
/// the pairing id. Never the code, so the line alone lets nobody in.
pub(crate) fn pairing_text(server: &str, vault: &str, pairing: &str) -> String {
    format!("{PAIRING_TAG} {server} {vault} {pairing}")
}

/// Reads [`pairing_text`] out of whatever was pasted around it. An address the
/// app would not sync with is not read.
pub(crate) fn parse_pairing_text(text: &str) -> Option<(String, VaultId, delu_crypt::PairingId)> {
    let mut words = text
        .split_whitespace()
        .skip_while(|word| *word != PAIRING_TAG)
        .skip(1);
    let server = words.next()?;
    delu_sync::qr::validate_server_origin(server).ok()?;
    let vault = words.next()?.parse().ok()?;
    let pairing = words.next()?.parse().ok()?;
    Some((server.to_owned(), vault, pairing))
}

/// A device fingerprint for display: six groups of four Crockford characters
/// (mockup sections 4-6), from the fingerprint's base64url text via its bytes
/// when they can be recovered, else the text itself grouped.
pub(crate) fn fingerprint_display(fingerprint_text: &str) -> String {
    if let Ok(bytes) = delu_crypt::b64_decode(fingerprint_text)
        && let Ok(array) = <[u8; 16]>::try_from(bytes.as_slice())
    {
        return format_fingerprint(&array);
    }
    fingerprint_text.to_owned()
}

/// Six groups of four, from 16 fingerprint bytes (mockup display form).
pub(crate) fn format_fingerprint(bytes: &[u8; 16]) -> String {
    // Crockford-encode the 16 bytes (26 chars) and group by four.
    let text = VaultId::from_bytes(*bytes).to_string();
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An earlier build saved this reason without its date. Refusing it would
    /// set aside every sync setting with it.
    #[test]
    fn a_delete_saved_without_its_date_keeps_the_sync_settings() {
        let saved = r#"{"delu_enabled":true,"delu_stop":{"why":"VaultDeleting","root":"/notes"}}"#;
        let prefs: prefs::SyncPrefs = serde_json::from_str(saved).expect("still read");
        assert!(prefs.delu_enabled);
        let why = prefs.delu_stop.expect("stop").why;
        assert_eq!(
            why,
            DeluFailure::VaultDeleting {
                purge_after_ms: 0,
                by_key: false
            }
        );
        assert!(!why.sentence("sync.example").contains("1970"));
    }

    #[test]
    fn a_step_the_server_may_have_done_never_says_nothing_changed() {
        use delu_sync::client::ClientError;
        let error = ClientError::Unfinished(Box::new(ClientError::Crypto(
            delu_crypt::Error::Authentication,
        )));
        let why = failure_of_client(&error, true);
        assert_eq!(why, DeluFailure::Other(UNFINISHED.to_owned()));
        assert!(!why.sentence("sync.example").contains("Nothing was changed"));
    }

    /// What a person sees for every error a round or a removal can end with.
    /// `EngineError` is non-exhaustive, so the compiler cannot ask for an arm
    /// in `failure_of_engine`: an arm that is lost fails here.
    #[test]
    fn every_engine_error_says_what_the_person_sees() {
        use delu_sync::client::ClientError;
        use delu_sync::engine::EngineError;
        use delu_sync::graph::GraphError;
        use delu_sync::manifest::ManifestError;
        use delu_sync::planner::PlannerError;

        let refused = |status, code: &str| {
            EngineError::Client(ClientError::Rejected {
                status,
                code: code.into(),
                retry_after_secs: None,
            })
        };
        let other = |sentence: &str| DeluFailure::Other(sentence.to_owned());
        let unreadable = || other(UNREADABLE);
        let cases = [
            (refused(507, "storage_full"), DeluFailure::ServerFull),
            (refused(401, "bad_signature"), DeluFailure::UnknownDevice),
            (
                EngineError::Client(ClientError::OldServer),
                DeluFailure::OldServer,
            ),
            (
                EngineError::Port(PortError::Io("down".into())),
                DeluFailure::Unreachable,
            ),
            (
                EngineError::Manifest(ManifestError::UnknownVersion(9)),
                DeluFailure::UpdateNeeded,
            ),
            (EngineError::Manifest(ManifestError::Json), unreadable()),
            (
                EngineError::Crypto(delu_crypt::Error::UnknownVersion(9)),
                DeluFailure::UpdateNeeded,
            ),
            (
                EngineError::Crypto(delu_crypt::Error::Authentication),
                unreadable(),
            ),
            (EngineError::Graph(GraphError::Cycle), unreadable()),
            (
                EngineError::Planner(PlannerError::Annotation(delu_sync::Error::InvalidPiece(
                    "piece".into(),
                ))),
                unreadable(),
            ),
            (EngineError::Rollback, DeluFailure::ServerWentBack),
            (
                EngineError::NotListed,
                other("Sync once, then remove the device."),
            ),
            (
                EngineError::RecoveryKeyDiffers {
                    added_by: "Pixel".into(),
                },
                other(
                    &EngineError::RecoveryKeyDiffers {
                        added_by: "Pixel".into(),
                    }
                    .to_string(),
                ),
            ),
            (
                EngineError::UpdateNeeded,
                other("Update Delupad, then remove the device."),
            ),
            (EngineError::RootRefused, DeluFailure::RootRefused),
            (
                EngineError::MissingContent {
                    path: "a.md".into(),
                },
                unreadable(),
            ),
            (
                EngineError::BlobHashMismatch {
                    path: "a.md".into(),
                },
                unreadable(),
            ),
            (EngineError::BadState, DeluFailure::DamagedState),
            (
                EngineError::MassDeletePaused {
                    deletes: 3,
                    base: 4,
                },
                DeluFailure::MassDeletePaused(3),
            ),
        ];
        for (error, seen) in cases {
            assert_eq!(failure_of_engine(&error), seen, "{error:?}");
        }
    }

    proptest::proptest! {
        /// The line another device copies reads back as it was written, with
        /// whatever a chat or a mail put around it, and never names a server
        /// the app would not sync with.
        #[test]
        fn the_copied_pairing_line_reads_back(
            host in "[a-z]{1,12}(\\.[a-z]{2,5}){1,2}",
            port in proptest::option::of(1u16..),
            vault in proptest::array::uniform16(0u8..),
            pairing in proptest::array::uniform16(0u8..),
            before in "[ a-zA-Z:\n]{0,20}",
            after in "[ a-zA-Z.\n]{0,20}",
        ) {
            let vault = VaultId::from_bytes(vault);
            let pairing = delu_crypt::PairingId::from_bytes(pairing);
            let host = port.map_or_else(|| host.clone(), |port| format!("{host}:{port}"));
            let line = pairing_text(
                &format!("https://{host}"),
                &vault.to_string(),
                &pairing.to_string(),
            );
            let read = parse_pairing_text(&format!("{before} {line} {after}"));
            proptest::prop_assert_eq!(read, Some((format!("https://{host}"), vault, pairing)));
            let plain = line.replace("https://", "http://");
            proptest::prop_assert_eq!(parse_pairing_text(&plain), None);
        }
    }

    proptest::proptest! {
        /// Slice 5: an ID shown in fours reads back with spaces, hyphens and
        /// small letters, and says nothing is wrong with it.
        #[test]
        fn an_id_shown_in_fours_is_read_back_as_typed(
            bytes: [u8; 16],
            between in "[ -]{0,2}",
            small: bool,
        ) {
            let id = VaultId::from_bytes(bytes);
            let text = id.to_string();
            let typed: String = text
                .chars()
                .enumerate()
                .flat_map(|(i, c)| {
                    let gap = (i > 0 && i % 4 == 0).then_some(between.as_str());
                    let c = if small { c.to_ascii_lowercase() } else { c };
                    gap.unwrap_or("").chars().chain([c])
                })
                .collect();
            proptest::prop_assert_eq!(parse_vault_id(&typed).ok(), Some(id));
            proptest::prop_assert_eq!(id_says(&typed, false), None);
        }
    }

    #[test]
    fn an_id_typed_by_hand_says_what_is_wrong_with_it() {
        let whole = "7K2Q 4M9X 8T3A 6BPD K5R9 2W7C 9H";
        assert_eq!(id_says("", false), None);
        assert_eq!(id_says(whole, false), None);
        let short = &whole[..whole.len() - 1];
        assert_eq!(
            id_says(short, false).as_deref(),
            Some("One character is missing. It has 26.")
        );
        assert_eq!(id_says(short, true), None, "still being typed");
        assert_eq!(
            id_says(&whole[..whole.len() - 2], false).as_deref(),
            Some("2 characters are missing. It has 26.")
        );
        assert_eq!(
            id_says(&format!("{whole}7"), true).as_deref(),
            Some("1 character too many. It has 26.")
        );
        assert_eq!(
            id_says("7K2U", true).as_deref(),
            Some("IDs never have I, L, O or U.")
        );
        // O for 0, and I or L for 1, as copied by hand.
        let paper = whole.replace('0', "O").replace('1', "l");
        assert_eq!(id_says(&paper, false), None);
        let zeros = delu_crypt::VaultId::from_bytes([0; 16]);
        let typed = "Oo".repeat(13);
        assert_eq!(super::parse_vault_id(&typed).ok(), Some(zeros));
    }

    #[test]
    fn state_keys_cannot_escape() {
        let dir = delu_doc::test_dir::test_dir("delu-dsync-test");
        let store = FileSyncStateStore::in_dir(dir.clone());
        let runtime = futures::executor::block_on(async {
            store.put("state/V1", b"one").await?;
            store.put("base/V1/abc", b"two").await?;
            assert!(store.put("../escape", b"x").await.is_err());
            assert_eq!(store.get("state/V1").await?, Some(b"one".to_vec()));
            assert_eq!(store.get("missing/key").await?, None);
            store.delete("state/V1").await?;
            assert_eq!(store.get("state/V1").await?, None);
            Ok::<(), PortError>(())
        });
        runtime.expect("state store round trip");
    }

    #[test]
    fn presync_snapshot_restores_a_sync_deleted_sidecar() {
        // A `.delu/` sidecar has no document id: its pre-sync snapshot
        // lands in History under the path-derived id, byte-exact, so the
        // copy a sync deletes stays recoverable from History.
        let dir = delu_doc::test_dir::test_dir("delu-sidecar-pin");
        std::fs::create_dir_all(dir.join(delu_doc::store::INTERNAL)).expect("library");
        let history = AppHistory::open(&dir, "test".into());
        let sidecar = ".delu/annotations/abc.jsonl";
        let bytes: &[u8] = b"{\"event\":1}\n{\"event\":2}\n";
        history
            .snapshot_presync_path(sidecar, bytes)
            .expect("pin the sidecar");
        let internal = dir.join(delu_doc::store::INTERNAL);
        let id = derived_id(sidecar);
        let versions = delu_doc::versions::list(&internal, &id, false);
        assert_eq!(versions.len(), 1);
        assert_eq!(
            delu_doc::versions::read_bytes(&internal, &id, &versions[0].name, false)
                .expect("read the pinned copy"),
            bytes
        );
        // The same bytes again dedupe: still one copy, no new file.
        history
            .snapshot_presync_path(sidecar, bytes)
            .expect("pin again");
        assert_eq!(delu_doc::versions::list(&internal, &id, false).len(), 1);
        // H1: the folder records the path it belongs to, and the
        // snapshot restores byte-exact to that path.
        assert_eq!(
            delu_doc::versions::origin_path(&internal, &id, false).as_deref(),
            Some(sidecar)
        );
        let listed = delu_doc::versions::path_snapshots(&internal);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, sidecar);
        let dest = delu_doc::versions::restore_origin_snapshot(&internal, &id, false, None, &dir)
            .expect("restore the sidecar snapshot");
        assert_eq!(std::fs::read(&dest).expect("restored sidecar"), bytes);
        std::fs::remove_dir_all(&dir).expect("cleanup");
        // B1 rule: a folder that is not a Delu library at all has no
        // History by design — the snapshot proceeds without one
        // (surfaced in the log) instead of blocking every sync; and
        // empty bytes never had content to lose, so they never block
        // either, library or not.
        let bare = delu_doc::test_dir::test_dir("delu-sidecar-bare");
        AppHistory::open(&bare, "test".into())
            .snapshot_presync_path(sidecar, bytes)
            .expect("no library by design: proceed without a snapshot");
        AppHistory::open(&bare, "test".into())
            .snapshot_presync_path(sidecar, b"")
            .expect("empty bytes: nothing to lose");
        std::fs::remove_dir_all(&bare).expect("cleanup");
        // But a real library whose History folder is broken refuses:
        // a file where the snapshot directory belongs.
        let broken = delu_doc::test_dir::test_dir("delu-sidecar-broken");
        let hist_dir = broken.join(delu_doc::store::INTERNAL).join("history");
        std::fs::create_dir_all(&hist_dir).expect("history dir");
        std::fs::write(hist_dir.join(derived_id(sidecar)), b"not a dir").expect("sabotage");
        let refusal =
            AppHistory::open(&broken, "test".into()).snapshot_presync_path(sidecar, bytes);
        let refusal = refusal.expect_err("broken History folder refuses the sync write");
        assert!(refusal.contains(sidecar), "{refusal}");
        assert!(refusal.contains("then sync again"), "{refusal}");
    }

    #[test]
    fn sync_deleted_note_lands_in_the_trash_with_its_history() {
        // H1: a note a sync round deletes follows its pre-sync
        // snapshot into the Trash, so restoring from the Trash brings
        // the note (and its History) back instead of the copy sitting
        // unreachable in `history/<id>/`.
        let dir = delu_doc::test_dir::test_dir("delu-sync-trash");
        std::fs::write(dir.join("Plan.md"), "# Plan\n\nMine.\n").expect("note");
        let plan_id = {
            let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("library");
            let _ = store.list();
            store
                .ids_at("Plan.md")
                .into_iter()
                .next()
                .expect("indexed note id")
        };
        let mut history = AppHistory::open(&dir, "test".into());
        history
            .before_remove("Plan.md", b"# Plan\n\nMine.\n")
            .expect("snapshot the sync-deleted note");
        // R2-B1: before the delete lands nothing is trashed yet —
        // the note is still live with its History in place.
        let internal = dir.join(delu_doc::store::INTERNAL);
        {
            let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("reopen");
            assert!(
                store.list_trash().is_empty(),
                "not trashed before the delete"
            );
            assert!(
                store.list().iter().any(|e| e.id == plan_id),
                "still a live note before the delete lands"
            );
            assert_eq!(
                delu_doc::versions::list(&internal, &plan_id, false).len(),
                1
            );
            assert!(delu_doc::versions::list(&internal, &plan_id, true).is_empty());
        }
        // The engine deletes the file; the post-round pass then
        // trashes the true delete (the rescan must not lose it).
        std::fs::remove_file(dir.join("Plan.md")).expect("engine delete");
        history.after_remove("Plan.md", b"# Plan\n\nMine.\n");
        let report = history
            .finish_sync_removed(delu_doc::time::now_ms())
            .expect("finish pass");
        assert_eq!(
            report.trashed,
            vec![(plan_id.clone(), "Plan.md".to_string())]
        );
        let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("reopen");
        let trash = store.list_trash();
        assert!(
            trash.iter().any(|t| t.id == plan_id),
            "the sync-deleted note is in the Trash: {trash:?}"
        );
        assert!(
            delu_doc::versions::list(&internal, &plan_id, false).is_empty(),
            "its History followed it into history-trash"
        );
        assert_eq!(
            delu_doc::versions::list(&internal, &plan_id, true).len(),
            1,
            "the pre-sync snapshot is kept with the trashed note"
        );
        assert!(
            !store.list().iter().any(|e| e.id == plan_id),
            "not resurrected as a live note by the rescan"
        );
        store.restore(&plan_id).expect("restore from the Trash");
        assert_eq!(
            std::fs::read_to_string(dir.join("Plan.md")).expect("restored note file"),
            "# Plan\n\nMine.\n"
        );
        assert_eq!(
            delu_doc::versions::list(&internal, &plan_id, false).len(),
            1
        );
    }

    #[test]
    fn a_delete_that_does_not_land_leaves_note_and_history_untouched() {
        // Spec §4 #7: `before_remove` snapshots + hints, then the
        // conditional delete refuses (the person typed during the
        // round). The post-round pass sees the id live (tier 1) and
        // no-ops; the next round, when the delete lands, trashes it.
        let dir = delu_doc::test_dir::test_dir("delu-sync-noland");
        std::fs::write(dir.join("Plan.md"), "# Plan\n\nMine.\n").expect("note");
        let plan_id = {
            let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("library");
            let _ = store.list();
            store.ids_at("Plan.md").into_iter().next().expect("note id")
        };
        let mut history = AppHistory::open(&dir, "test".into());
        history
            .before_remove("Plan.md", b"# Plan\n\nMine.\n")
            .expect("snapshot only");
        // The delete refuses: the file (with newer text) stays.
        std::fs::write(dir.join("Plan.md"), "# Plan\n\nMine, edited.\n").expect("edit");
        let report = history
            .finish_sync_removed(delu_doc::time::now_ms())
            .expect("pass no-ops on a live id");
        assert_eq!(report, delu_doc::sync_removed::RemovedReport::default());
        let internal = dir.join(delu_doc::store::INTERNAL);
        let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("reopen");
        assert!(
            store.list_trash().is_empty(),
            "nothing trashed: {:?}",
            store.list_trash()
        );
        assert!(
            store.list().iter().any(|e| e.id == plan_id),
            "the note is still live under its id"
        );
        assert_eq!(
            delu_doc::versions::list(&internal, &plan_id, false).len(),
            1,
            "its History stayed in place"
        );
        assert!(
            delu_doc::versions::list(&internal, &plan_id, true).is_empty(),
            "nothing in history-trash"
        );
        // Next round: the delete lands (edited bytes snapshot + hint),
        // and now the pass trashes the true delete.
        history
            .before_remove("Plan.md", b"# Plan\n\nMine, edited.\n")
            .expect("snapshot the landed delete");
        std::fs::remove_file(dir.join("Plan.md")).expect("delete lands");
        history.after_remove("Plan.md", b"# Plan\n\nMine, edited.\n");
        let report = history
            .finish_sync_removed(delu_doc::time::now_ms())
            .expect("pass trashes the landed delete");
        assert_eq!(
            report.trashed,
            vec![(plan_id.clone(), "Plan.md".to_string())]
        );
        let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("reopen");
        assert_eq!(store.list_trash().len(), 1);
    }

    #[test]
    fn renamed_or_moved_note_keeps_its_history_and_skips_the_trash() {
        // R2-B1 scenario 1 (Delu Sync side): the other device renamed
        // or moved the note — write new path + remove old path. The
        // note stays live at its new path, nothing is trashed, and
        // its History follows it (never history-trash).
        for new_path in ["Renamed.md", "Sub/Plan.md"] {
            let dir = delu_doc::test_dir::test_dir("delu-sync-rename");
            let bytes: &[u8] = b"# Plan\n\nMine.\n";
            std::fs::write(dir.join("Plan.md"), bytes).expect("note");
            let plan_id = {
                let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("library");
                let _ = store.list();
                store.ids_at("Plan.md").into_iter().next().expect("note id")
            };
            let mut history = AppHistory::open(&dir, "test".into());
            history.before_remove("Plan.md", bytes).expect("snapshot");
            // The rename/move lands: new path written, old path gone.
            if let Some(parent) = dir.join(new_path).parent() {
                std::fs::create_dir_all(parent).expect("parent");
            }
            std::fs::write(dir.join(new_path), bytes).expect("new path");
            std::fs::remove_file(dir.join("Plan.md")).expect("old path gone");
            history.after_remove("Plan.md", bytes);
            let report = history
                .finish_sync_removed(delu_doc::time::now_ms())
                .expect("finish pass");
            assert!(report.trashed.is_empty(), "not a delete: {report:?}");
            let internal = dir.join(delu_doc::store::INTERNAL);
            let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("reopen");
            assert!(
                store.list_trash().is_empty(),
                "a rename/move is not a delete ({new_path}): {:?}",
                store.list_trash()
            );
            assert!(
                delu_doc::versions::list(&internal, &plan_id, true).is_empty(),
                "History never landed in history-trash ({new_path})"
            );
            let listed = store.list();
            assert!(
                listed.iter().any(|e| e.meta.rel == new_path),
                "the note is live at {new_path}: {listed:?}"
            );
            let live_id = store
                .ids_at(new_path)
                .into_iter()
                .next()
                .expect("live note id at the new path");
            assert!(
                !delu_doc::versions::list(&internal, &live_id, false).is_empty(),
                "History followed the note to {new_path} (id {live_id})"
            );
        }
    }

    #[test]
    fn finish_sync_removed_waits_for_the_library_write_lock() {
        // Spec §4 #11: from a second Store instance, the pass respects
        // `begin_write` — it waits while another writer holds the
        // library lock instead of writing the Trash/index over it.
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = delu_doc::test_dir::test_dir("delu-sync-lock");
        let bytes: &[u8] = b"# Plan\n\nMine.\n";
        std::fs::write(dir.join("Plan.md"), bytes).expect("note");
        {
            let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("library");
            let _ = store.list();
        }
        let mut history = AppHistory::open(&dir, "test".into());
        history.before_remove("Plan.md", bytes).expect("snapshot");
        std::fs::remove_file(dir.join("Plan.md")).expect("delete landed");
        history.after_remove("Plan.md", bytes);
        // The write lock lives under the test state root, which is
        // per-thread in tests: the worker adopts this thread's root
        // so both writers contend for the same lock file (in the app
        // the data dir is one per machine).
        let state_root = delu_doc::app_dirs::data_dir();
        let guard = delu_doc::store::library_write_lock(&dir).expect("hold the write lock");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            delu_doc::app_dirs::adopt_test_root(state_root);
            let _ = tx.send(history.finish_sync_removed(delu_doc::time::now_ms()));
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(400)).is_err(),
            "blocked while the library write lock is held"
        );
        drop(guard);
        let result = rx
            .recv_timeout(Duration::from_secs(30))
            .expect("completes once the lock is released");
        let report = result.expect("finish pass after lock");
        assert_eq!(
            report.trashed.len(),
            1,
            "the note reached the Trash: {report:?}"
        );
        let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("reopen");
        assert_eq!(store.list_trash().len(), 1, "the note reached the Trash");
    }

    #[test]
    fn missing_files_without_a_round_remove_are_never_trashed() {
        // R3-B1 app level (§4 #12 paused round): the note files vanish
        // without any hook recording a remove (unmounted folder /
        // paused round — no hooks ran). AppHistory's pass then has
        // no hints and must leave everything alone; when the files
        // return they are live under the same ids with History intact.
        let dir = delu_doc::test_dir::test_dir("delu-sync-paused");
        let internal = dir.join(delu_doc::store::INTERNAL);
        let mut ids = vec![];
        let mut bodies = vec![];
        {
            let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("library");
            for i in 0..3 {
                let body = format!("# Note {i}\n").into_bytes();
                std::fs::write(dir.join(format!("Note{i}.md")), &body).unwrap();
                bodies.push(body);
            }
            let _ = store.list();
            for i in 0..3 {
                let id = store
                    .ids_at(&format!("Note{i}.md"))
                    .into_iter()
                    .next()
                    .unwrap();
                delu_doc::versions::snapshot_presync(
                    &internal,
                    &id,
                    "md",
                    &bodies[i],
                    delu_doc::time::now_ms(),
                    20,
                )
                .unwrap();
                ids.push(id);
            }
        }
        for i in 0..3 {
            std::fs::remove_file(dir.join(format!("Note{i}.md"))).unwrap();
        }
        let history = AppHistory::open(&dir, "test".into());
        let report = history
            .finish_sync_removed(delu_doc::time::now_ms())
            .expect("no hints: pass no-ops");
        assert_eq!(report, delu_doc::sync_removed::RemovedReport::default());
        for i in 0..3 {
            std::fs::write(dir.join(format!("Note{i}.md")), &bodies[i]).unwrap();
        }
        let mut store = delu_doc::store::Store::open_library(dir.clone()).expect("reopen");
        assert!(store.list_trash().is_empty());
        assert_eq!(store.list().len(), 3);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(store.ids_at(&format!("Note{i}.md")), vec![id.clone()]);
            assert!(!delu_doc::versions::list(&internal, id, false).is_empty());
            assert!(delu_doc::versions::list(&internal, id, true).is_empty());
        }
    }

    #[test]
    fn failure_sentences_are_plain() {
        assert_eq!(
            DeluFailure::Gated.sentence("h"),
            "h asks for a setup password."
        );
        assert!(
            DeluFailure::Unreachable
                .sentence("delu-sync.example")
                .contains("Can't reach")
        );
        assert!(
            DeluFailure::WrongCode
                .sentence("h")
                .contains("digits don\u{2019}t match")
        );
    }

    #[test]
    fn vault_id_parse_tolerates_spacing() {
        let id = VaultId::from_bytes([7u8; 16]);
        let text = id.to_string();
        let spaced = format!("{} {}", &text[..8], &text[8..]);
        assert_eq!(parse_vault_id(&spaced).expect("parse"), id);
    }

    /// RC4 (H2): a guarded apply waits for the editor's write lock, then
    /// refuses as Changed because the editor saved newer bytes meanwhile —
    /// it can never overwrite an open buffer mid-save.
    #[test]
    fn guarded_write_waits_for_editor_lock_then_refuses_stale() {
        use std::sync::mpsc;
        use std::time::Duration;

        use delu_ports::{Vault as _, VaultPath};

        use super::EditorLockedVault;

        let dir = delu_doc::test_dir::test_dir("delu-editor-lock");
        let vault = FsVault::open(&dir).expect("vault");
        let path = VaultPath::new("Plan.md").expect("path");
        futures::executor::block_on(vault.write(&path, b"v1")).expect("write v1");
        let hash_of = |bytes: &[u8]| -> String {
            use sha2::{Digest, Sha256};
            use std::fmt::Write as _;
            let digest = Sha256::digest(bytes);
            let mut out = String::with_capacity(64);
            for b in digest {
                let _ = write!(out, "{b:02x}");
            }
            out
        };
        let hash_v1 = hash_of(b"v1");
        // The editor holds the library write lock (as in begin_write).
        let editor_guard = delu_doc::store::library_write_lock(&dir).expect("editor lock");

        let (tx, rx) = mpsc::channel();
        let dir_in_thread = dir.clone();
        let path_in_thread = path.clone();
        let handle = std::thread::spawn(move || {
            let locked = EditorLockedVault::new(
                FsVault::open(&dir_in_thread).expect("vault in thread"),
                dir_in_thread,
            );
            let result = futures::executor::block_on(locked.write_if_unchanged(
                &path_in_thread,
                &hash_v1,
                b"merged",
            ));
            let _ = tx.send(result.is_ok());
        });

        // Blocked on the editor lock: no completion while it is held.
        assert!(
            rx.recv_timeout(Duration::from_millis(400)).is_err(),
            "guarded write must wait for the editor lock"
        );

        // The editor saves newer bytes under the lock.
        std::fs::write(dir.join("Plan.md"), b"editor v2").expect("editor save");
        drop(editor_guard);

        let applied = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("guarded write finishes after release");
        handle.join().expect("thread");
        assert!(
            !applied,
            "stale guarded write must refuse after the editor save"
        );
        assert_eq!(
            std::fs::read(dir.join("Plan.md")).expect("read back"),
            b"editor v2",
            "editor bytes survive"
        );

        // A guarded write carrying the current hash still applies cleanly.
        let locked = EditorLockedVault::new(FsVault::open(&dir).expect("vault"), dir.clone());
        let hash_v2 = hash_of(&futures::executor::block_on(locked.read(&path)).expect("read v2"));
        futures::executor::block_on(locked.write_if_unchanged(&path, &hash_v2, b"merged"))
            .expect("fresh guarded write applies");
        assert_eq!(
            futures::executor::block_on(locked.read(&path)).expect("read merged"),
            b"merged"
        );
    }

    /// H1: a purged vault's `vault_not_found` is a typed outcome, never the
    /// generic refusal (the substring check it replaces never matched).
    #[test]
    fn vault_not_found_and_invalid_state_are_typed() {
        let refused = |status, code: &str| {
            super::failure_of_vault_call(delu_sync::client::ClientError::Rejected {
                status,
                code: code.into(),
                retry_after_secs: None,
            })
        };
        assert_eq!(
            refused(404, "vault_not_found"),
            super::DeluFailure::VaultGone
        );
        assert_eq!(
            refused(409, "invalid_state"),
            super::DeluFailure::AlreadyActive
        );
        assert_eq!(refused(401, "unauthorized"), super::DeluFailure::Revoked);
        assert_eq!(refused(401, "clock_skew"), super::DeluFailure::ClockSkew);
        assert_eq!(
            refused(409, "too_many_devices"),
            super::DeluFailure::Other(
                "This library already has 32 devices, the most it can have. Remove one to add another."
                    .into()
            )
        );
        let rejected = delu_sync::client::ClientError::Rejected {
            status: 429,
            code: "rate_limited".into(),
            retry_after_secs: Some(7),
        };
        assert_eq!(
            super::failure_of_client(&rejected, false),
            super::DeluFailure::RateLimited {
                retry_after_secs: Some(7)
            }
        );
        assert_eq!(
            super::failure_of_client(&delu_sync::client::ClientError::NotSyncedYet, false),
            super::DeluFailure::Other("Sync once, then add a device.".into())
        );
        let gone = delu_sync::client::ClientError::Rejected {
            status: 404,
            code: "vault_not_found".into(),
            retry_after_secs: None,
        };
        assert_eq!(
            super::failure_of_client(&gone, false),
            super::DeluFailure::VaultGone
        );
    }

    /// A day's allowance comes back at midnight UTC, in front or away.
    #[test]
    fn a_daily_limit_waits_for_midnight_utc() {
        use super::{DeluFailure, retry_edit_at};
        let midnight = 20_000 * 86_400_000u64;
        for (now, away) in [(midnight - 7_200_000, false), (midnight - 30_000, true)] {
            let (at, failures) = retry_edit_at(&DeluFailure::DailyLimit, 2, now, away);
            assert_eq!(at.map(|at| at + 120_000), Some(midnight));
            assert_eq!(failures, 2);
        }
        // Reached at midnight itself, the next one.
        let (at, _) = retry_edit_at(&DeluFailure::DailyLimit, 0, midnight, false);
        assert_eq!(at.map(|at| at + 120_000), Some(midnight + 86_400_000));
    }

    /// Rate-limit advice: 429 holds the backoff counter and retries at
    /// Retry-After (capped 60 s); terminal kinds never re-arm; transient
    /// kinds back off exponentially from 120 s.
    #[test]
    fn retry_plan_holds_on_rate_limit_and_backs_off_otherwise() {
        use super::{DeluFailure, retry_edit_at};
        let now = 10_000_000u64;
        let (at, n) = retry_edit_at(
            &DeluFailure::RateLimited {
                retry_after_secs: Some(30),
            },
            3,
            now,
            true,
        );
        assert_eq!(n, 3, "429 holds the failure count");
        // The edit timestamp must make the debounce (last + 120 s) fire at
        // now + Retry-After.
        assert_eq!(at.unwrap() + 120_000, now + 30_000);
        let (at, n) = retry_edit_at(
            &DeluFailure::RateLimited {
                retry_after_secs: Some(600),
            },
            0,
            now,
            true,
        );
        assert_eq!(n, 0);
        assert_eq!(at.unwrap() + 120_000, now + 60_000, "capped at 60 s");
        for terminal in [
            DeluFailure::Revoked,
            DeluFailure::VaultGone,
            DeluFailure::AlreadyActive,
        ] {
            let (at, _) = retry_edit_at(&terminal, 2, now, true);
            assert_eq!(at, None, "{terminal:?} must not re-arm");
        }
        let (at, n) = retry_edit_at(&DeluFailure::Unreachable, 0, now, true);
        assert_eq!((at.unwrap() + 120_000, n), (now + 120_000, 1));
        let (at, n) = retry_edit_at(&DeluFailure::Unreachable, 1, now, true);
        assert_eq!((at.unwrap() + 120_000, n), (now + 240_000, 2));
        let (at, n) = retry_edit_at(&DeluFailure::Unreachable, 9, now, true);
        assert_eq!((at.unwrap() + 120_000, n), (now + 1_800_000, 10));
        let (at, n) = retry_edit_at(&DeluFailure::Unreachable, 9, now, false);
        assert_eq!(
            (at.unwrap() + 120_000, n),
            (now + 120_000, 10),
            "in front, 2 minutes"
        );
    }
}

/// App-level flow tests: the real client ceremonies and engine rounds over
/// the app's own adapters (FsVault on temp folders, the file state store)
/// against the slice-2 in-memory server behind a fake HTTP port. No sockets,
/// no real network (spec slices 3-4 acceptance, app side).
/// The sync server in memory, behind the app's HTTP port.
#[cfg(test)]
pub(crate) mod test_server {
    use std::sync::{Arc, Mutex};

    use delu_ports::{
        HttpClient, HttpMethod, HttpRequest, HttpResponse, PortFuture, SequenceRandomSource,
    };
    use delu_sync_server::{MemoryStore, ServerConfig, handle};

    pub(crate) const ORIGIN: &str = "https://sync.example.com";

    pub(crate) struct FakeServer {
        pub(crate) store: MemoryStore,
        pub(crate) config: ServerConfig,
        pub(crate) now: Arc<Mutex<i64>>,
        pub(crate) rng: SequenceRandomSource,
        /// Manifest PUTs are answered with this status and code instead.
        pub(crate) refuse_manifests: Option<(u16, &'static str)>,
        /// What the wire does to requests.
        pub(crate) net: Net,
    }

    /// A network that can be lost at a chosen request.
    #[derive(Default)]
    pub(crate) struct Net {
        /// Nothing gets through.
        pub(crate) offline: bool,
        /// The first request with this method and path ending takes the network down. With
        /// the last `true` the server still does it, and only the answer is lost.
        pub(crate) cut_at: Option<(&'static str, &'static str, bool)>,
        /// Every request that arrived, as "METHOD /path".
        pub(crate) asked: Vec<String>,
        /// The server is one from before `GET /v1/creation`.
        pub(crate) no_creation_route: bool,
        /// Every request is answered with this status and error code.
        pub(crate) refuse: Option<(u16, &'static str)>,
        /// How many of the next requests for a new library fail inside the server.
        pub(crate) failing_libraries: usize,
    }

    #[derive(Clone)]
    pub(crate) struct FakeHttp {
        pub(crate) server: Arc<Mutex<FakeServer>>,
    }

    impl HttpClient for FakeHttp {
        fn send(
            &self,
            request: HttpRequest,
        ) -> PortFuture<'_, Result<HttpResponse, delu_ports::PortError>> {
            let server = self.server.clone();
            Box::pin(async move {
                let path = request
                    .url
                    .strip_prefix(ORIGIN)
                    .unwrap_or(&request.url)
                    .to_string();
                let method = match request.method {
                    HttpMethod::Get => "GET",
                    HttpMethod::Post => "POST",
                    HttpMethod::Put => "PUT",
                    HttpMethod::Delete => "DELETE",
                    _ => "PATCH",
                }
                .to_string();
                let mut guard = server.lock().unwrap();
                let FakeServer {
                    store,
                    config,
                    now,
                    rng,
                    refuse_manifests,
                    net,
                } = &mut *guard;
                let lost = || delu_ports::PortError::Io("offline".into());
                if net.offline {
                    return Err(lost());
                }
                net.asked.push(format!("{method} {path}"));
                if net.no_creation_route && path == "/v1/creation" {
                    return Ok(HttpResponse {
                        status: 404,
                        headers: vec![],
                        body: br#"{"error":{"code":"not_found","message":"no"}}"#.to_vec(),
                    });
                }
                if let Some((status, code)) = net.refuse {
                    return Ok(HttpResponse {
                        status,
                        headers: vec![],
                        body: format!(r#"{{"error":{{"code":"{code}","message":"no"}}}}"#)
                            .into_bytes(),
                    });
                }
                if net.failing_libraries > 0 && method == "POST" && path == "/v1/vaults" {
                    net.failing_libraries -= 1;
                    return Ok(HttpResponse {
                        status: 500,
                        headers: vec![],
                        body: br#"{"error":{"code":"internal_error","message":"no"}}"#.to_vec(),
                    });
                }
                let mut answer_lost = false;
                if let Some((cut, ending, reaches)) = net.cut_at
                    && cut == method
                    && path.ends_with(ending)
                {
                    net.cut_at = None;
                    net.offline = true;
                    if !reaches {
                        return Err(lost());
                    }
                    answer_lost = true;
                }
                if let Some((status, code)) = *refuse_manifests
                    && method == "PUT"
                    && matches!(delu_crypt::parse_header(&request.body), Ok(h) if matches!(h.kind_byte, 2 | 3 | 5))
                {
                    return Ok(HttpResponse {
                        status,
                        headers: vec![],
                        body: format!(r#"{{"error":{{"code":"{code}","message":"no"}}}}"#)
                            .into_bytes(),
                    });
                }
                let now_ms = *now.lock().unwrap();
                let response = handle(
                    store,
                    config,
                    delu_sync_server::Request {
                        method,
                        path,
                        headers: request.headers,
                        body: request.body,
                    },
                    now_ms,
                    rng,
                );
                if answer_lost {
                    return Err(lost());
                }
                Ok(HttpResponse {
                    status: response.status,
                    headers: response.headers,
                    body: response.body,
                })
            })
        }
    }
}

#[cfg(test)]
mod flow_tests {
    use std::sync::{Arc, Mutex};

    use crate::delu_sync::prefs;
    use delu_crypt::{
        PairContext, VaultId, b64_encode, canonical_request, device_fingerprint_text, nonce_text,
        sign_request,
    };
    use delu_native::FsVault;
    use delu_ports::{
        Clock, HttpClient, HttpMethod, HttpRequest, MemorySecretStore, PortFuture, RandomSource,
        SequenceRandomSource, SyncStateStore, Vault, VaultPath,
    };
    use delu_sync::client::{Client, ClientConfig, DeviceIdentity, VaultSession};
    use delu_sync::engine::{NoopHistory, SyncEngine};
    use delu_sync_server::{CreationGate, Limits, MemoryStore, ServerConfig, Store};

    use super::test_server::{FakeHttp, FakeServer, ORIGIN};
    use super::{DeluFailure, FileSyncStateStore, failure_of_client, failure_of_engine};

    const NOW: i64 = 1_700_000_000_000;

    #[derive(Clone)]
    struct FakeClock(Arc<Mutex<i64>>);

    impl Clock for FakeClock {
        fn now_ms(&self) -> i64 {
            *self.0.lock().unwrap()
        }
    }

    struct XorShift(u64);

    impl RandomSource for XorShift {
        fn fill(&mut self, dest: &mut [u8]) -> Result<(), delu_ports::PortError> {
            for slot in dest.iter_mut() {
                let mut x = self.0;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                self.0 = x;
                *slot = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8;
            }
            Ok(())
        }
    }

    struct Harness {
        http: FakeHttp,
        clock: FakeClock,
        now: Arc<Mutex<i64>>,
    }

    impl Harness {
        fn new(gate: CreationGate) -> Self {
            let now = Arc::new(Mutex::new(NOW));
            let server = Arc::new(Mutex::new(FakeServer {
                store: MemoryStore::new(),
                config: ServerConfig {
                    origin: ORIGIN.into(),
                    creation_gate: gate,
                    limits: Limits::default(),
                    challenge_secret: [7u8; 32],
                },
                now: now.clone(),
                rng: SequenceRandomSource::new((0u8..=255).cycle().take(16384).collect()),
                refuse_manifests: None,
                net: Default::default(),
            }));
            Self {
                http: FakeHttp { server },
                clock: FakeClock(now.clone()),
                now,
            }
        }

        fn advance_ms(&self, ms: i64) {
            *self.now.lock().unwrap() += ms;
        }
    }

    struct Device {
        vault: FsVault,
        state: FileSyncStateStore,
        secrets: MemorySecretStore,
    }

    impl Device {
        fn new() -> Self {
            let dir = delu_doc::test_dir::test_dir("delu-app-flow");
            Self {
                vault: FsVault::open(&dir).expect("vault"),
                state: FileSyncStateStore::in_dir(delu_doc::test_dir::test_dir("delu-app-state")),
                secrets: MemorySecretStore::new(),
            }
        }

        fn write(&self, path: &str, text: &str) {
            let p = VaultPath::new(path).expect("path");
            futures::executor::block_on(self.vault.write(&p, text.as_bytes())).expect("write");
        }

        fn read(&self, path: &str) -> Option<String> {
            let p = VaultPath::new(path).ok()?;
            let bytes = futures::executor::block_on(self.vault.read(&p)).ok()?;
            String::from_utf8(bytes).ok()
        }

        fn client<'a>(
            &'a self,
            h: &'a Harness,
            rng: &'a mut XorShift,
            secret: Option<String>,
            name: &str,
        ) -> Client<'a, XorShift> {
            Client::try_new(
                &h.http,
                &self.secrets,
                &h.clock,
                ClientConfig {
                    server_origin: ORIGIN.into(),
                    device_name: name.into(),
                    creation_secret: secret,
                },
                rng,
            )
            .expect("client")
        }

        fn round(
            &self,
            h: &Harness,
            rng: &mut XorShift,
            session: VaultSession,
        ) -> Result<delu_sync::engine::RoundReport, delu_sync::engine::EngineError> {
            let mut engine = SyncEngine::new(
                &h.http,
                &self.secrets,
                &self.vault,
                &self.state,
                &h.clock,
                rng,
                NoopHistory,
                ClientConfig {
                    server_origin: ORIGIN.into(),
                    device_name: "test".into(),
                    creation_secret: None,
                },
                session,
                false,
            );
            futures::executor::block_on(engine.sync_round())
        }

        fn client_via<'a>(
            &'a self,
            http: &'a (dyn HttpClient + Send + Sync),
            clock: &'a FakeClock,
            rng: &'a mut XorShift,
            secret: Option<String>,
            name: &str,
        ) -> Client<'a, XorShift> {
            Client::try_new(
                http,
                &self.secrets,
                clock,
                ClientConfig {
                    server_origin: ORIGIN.into(),
                    device_name: name.into(),
                    creation_secret: secret,
                },
                rng,
            )
            .expect("client")
        }

        fn round_via(
            &self,
            http: &(dyn HttpClient + Send + Sync),
            clock: &FakeClock,
            rng: &mut XorShift,
            session: VaultSession,
        ) -> Result<delu_sync::engine::RoundReport, delu_sync::engine::EngineError> {
            let mut engine = SyncEngine::new(
                http,
                &self.secrets,
                &self.vault,
                &self.state,
                clock,
                rng,
                NoopHistory,
                ClientConfig {
                    server_origin: ORIGIN.into(),
                    device_name: "test".into(),
                    creation_secret: None,
                },
                session,
                false,
            );
            futures::executor::block_on(engine.sync_round())
        }
    }

    /// A new Cloudflare address answers its own "error code: 1042" page on and off: this one
    /// does so twice before each request that it lets through.
    struct StillStarting {
        server: FakeHttp,
        asked: Mutex<u32>,
    }

    impl HttpClient for StillStarting {
        fn send(
            &self,
            request: HttpRequest,
        ) -> PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
            let mut asked = self.asked.lock().unwrap();
            *asked += 1;
            if (*asked).is_multiple_of(3) {
                return self.server.send(request);
            }
            Box::pin(std::future::ready(Ok(delu_ports::HttpResponse {
                status: 404,
                headers: Vec::new(),
                body: b"error code: 1042\n".to_vec(),
            })))
        }
    }

    /// The line is drawn again about a hundred times in a long round, and a short one never
    /// shows a count.
    #[test]
    fn a_count_is_told_only_for_many_files_and_not_for_each() {
        let told = |total| {
            (0..=total)
                .filter(|&done| super::worth_telling(super::FileProgress { done, total }))
                .count()
        };
        assert_eq!(told(99), 0);
        assert_eq!(told(100), 11);
        assert!((99..=103).contains(&told(2_307)), "{}", told(2_307));
    }

    /// An older server can be updated only from the device that holds the record of the
    /// Cloudflare account it is in: another says so.
    #[test]
    fn an_older_server_says_which_device_updates_it() {
        let host = "delupad-sync.mika.workers.dev";
        let said = || DeluFailure::OldServer.sentence(host);
        prefs::update(|p| p.delu_made = None).expect("save");
        assert!(said().contains("Update it from the device that set it up."));
        assert!(
            DeluFailure::OldServer
                .sentence("sync.example.com")
                .contains("Update the server"),
            "a server of one's own"
        );
        prefs::update(|p| {
            p.delu_made = Some(prefs::Made {
                address: format!("https://{host}"),
                ..prefs::Made::default()
            });
        })
        .expect("save");
        assert!(said().contains("Update the server"), "{}", said());
        prefs::update(|p| p.delu_made = None).expect("save");
    }

    /// Only an address that has never answered is waited for: once a round has finished, a
    /// server that does not answer is asked once, and turning sync off or losing the copy makes
    /// the next address new again.
    #[test]
    fn a_server_that_has_synced_here_is_not_waited_for() {
        let h = Harness::new(CreationGate::Open);
        let starting = Arc::new(StillStarting {
            server: h.http.clone(),
            asked: Mutex::new(0),
        });
        let http =
            crate::delu_egress::waits_for_the_address(starting.clone(), super::address_is_new);
        let ask = || {
            *starting.asked.lock().unwrap() = 0;
            let request = HttpRequest::new(delu_ports::HttpMethod::Get, "https://a.test/v1/x");
            let answer = futures::executor::block_on(http.send(request)).expect("answer");
            (answer.status, *starting.asked.lock().unwrap())
        };
        prefs::update(|p| p.delu_last_sync_secs = 0).expect("save");
        assert_eq!(ask().1, 3, "a new address is asked again");
        prefs::update(|p| p.delu_last_sync_secs = 1).expect("save");
        assert_eq!(ask(), (404, 1), "one that has worked is asked once");
        prefs::update(super::clear_dead_vault_binding).expect("save");
        assert_eq!(ask().1, 3, "what follows it is a new one");
    }

    /// What follows "Done" on a new server: the library is made, the first files go up and a
    /// second device joins.
    #[test]
    fn a_server_that_is_still_starting_shows_no_error() {
        let h = Harness::new(CreationGate::Open);
        let starting = || StillStarting {
            server: h.http.clone(),
            asked: Mutex::new(0),
        };
        let a = Device::new();
        let b = Device::new();
        let mut rng_a = XorShift(41);
        let mut rng_b = XorShift(42);
        a.write("Plan.md", "# Plan\n");
        let mut prepared = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;

        // Sent once, the page is an error on screen.
        let error = {
            let bare = starting();
            let mut client = a.client_via(&bare, &h.clock, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect_err("refused")
        };
        assert_eq!(failure_of_client(&error, false), DeluFailure::Unreachable);

        // Through the app's wait, nothing fails.
        let http = crate::delu_egress::waits_for_the_address(Arc::new(starting()), || true);
        let http = http.as_ref();
        {
            let mut client = a.client_via(http, &h.clock, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        let head = prepared.session.head_manifest_id.expect("head");
        a.round_via(http, &h.clock, &mut rng_a, prepared.session)
            .expect("first upload");
        let mut session_a = futures::executor::block_on(
            a.client_via(http, &h.clock, &mut rng_a, None, "alpha")
                .load_session(vault_id),
        )
        .expect("load")
        .expect("session");
        let invite = futures::executor::block_on(
            a.client_via(http, &h.clock, &mut rng_a, None, "alpha")
                .open_pairing(&session_a),
        )
        .expect("open pairing");
        let code = delu_crypt::generate_manual_code(&mut rng_a).expect("code");
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let (_hello, approver) = futures::executor::block_on(
            a.client_via(http, &h.clock, &mut rng_a, None, "alpha")
                .start_manual_approver(&session_a, invite.pairing_id, head, &code),
        )
        .expect("hello");
        let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
            &b.secrets, &mut rng_b, vault_id,
        ))
        .expect("identity b");
        let progress_b = futures::executor::block_on(
            b.client_via(http, &h.clock, &mut rng_b, None, "bravo")
                .join_manual(vault_id, invite.pairing_id, &code, &identity_b, "bravo"),
        )
        .expect("join");
        let msg_a = futures::executor::block_on(
            a.client_via(http, &h.clock, &mut rng_a, None, "alpha")
                .poll_manual_msg_a(&session_a, ctx),
        )
        .expect("msg a");
        let pake_key = approver.finish(&msg_a).expect("finish pake");
        let payload = futures::executor::block_on(
            a.client_via(http, &h.clock, &mut rng_a, None, "alpha")
                .poll_manual_join(&session_a, ctx, &pake_key),
        )
        .expect("poll join");
        futures::executor::block_on(
            a.client_via(http, &h.clock, &mut rng_a, None, "alpha")
                .approve_manual(&mut session_a, ctx, &pake_key, &payload, head),
        )
        .expect("approve");
        let session_b = futures::executor::block_on(
            b.client_via(http, &h.clock, &mut rng_b, None, "bravo")
                .collect_manual(&progress_b, &identity_b),
        )
        .expect("collect");
        b.round_via(http, &h.clock, &mut rng_b, session_b)
            .expect("b first round");
        assert_eq!(b.read("Plan.md").as_deref(), Some("# Plan\n"));
    }

    /// One signed DELETE through the fake (device removal / vault deletion).
    fn signed_delete(
        h: &Harness,
        identity: &DeviceIdentity,
        rng: &mut XorShift,
        path: &str,
    ) -> u16 {
        let mut nonce = [0u8; 16];
        rng.fill(&mut nonce).expect("rng");
        let now_ms = h.clock.now_ms();
        let fingerprint = device_fingerprint_text(&identity.ed_pub());
        let canonical =
            canonical_request("DELETE", ORIGIN, path, b"", now_ms, &nonce, &fingerprint)
                .expect("canon");
        let signature = sign_request(&identity.signing, &canonical);
        let request = HttpRequest::new(HttpMethod::Delete, format!("{ORIGIN}{path}"))
            .header("X-Delu-Device", fingerprint)
            .header("X-Delu-Timestamp", now_ms.to_string())
            .header("X-Delu-Nonce", nonce_text(&nonce))
            .header("X-Delu-Signature", b64_encode(&signature));
        futures::executor::block_on(h.http.send(request))
            .expect("send")
            .status
    }

    /// One signed call through the fake, returning (status, body).
    fn signed_call(
        h: &Harness,
        identity: &DeviceIdentity,
        rng: &mut XorShift,
        method: HttpMethod,
        path: &str,
        body: &[u8],
    ) -> (u16, Vec<u8>) {
        let mut nonce = [0u8; 16];
        rng.fill(&mut nonce).expect("rng");
        let now_ms = h.clock.now_ms();
        let fingerprint = device_fingerprint_text(&identity.ed_pub());
        let method_name = match method {
            HttpMethod::Post => "POST",
            HttpMethod::Delete => "DELETE",
            _ => "GET",
        };
        let canonical = canonical_request(
            method_name,
            ORIGIN,
            path,
            body,
            now_ms,
            &nonce,
            &fingerprint,
        )
        .expect("canon");
        let signature = sign_request(&identity.signing, &canonical);
        let request = HttpRequest::new(method, format!("{ORIGIN}{path}"))
            .body(body.to_vec())
            .header("X-Delu-Device", fingerprint)
            .header("X-Delu-Timestamp", now_ms.to_string())
            .header("X-Delu-Nonce", nonce_text(&nonce))
            .header("X-Delu-Signature", b64_encode(&signature));
        let response = futures::executor::block_on(h.http.send(request)).expect("send");
        (response.status, response.body)
    }

    #[test]
    fn create_pair_sync_clash_remove_recover_delete() {
        let h = Harness::new(CreationGate::Open);
        let a = Device::new();
        let b = Device::new();
        let c = Device::new();
        let mut rng_a = XorShift(11);
        let mut rng_b = XorShift(22);
        let mut rng_c = XorShift(33);

        a.write("Plan.md", "# Plan\n\nFirst version.\n");
        // Create (prepare shows the key once; commit after keeping it).
        let mut prepared = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let recovery_text = prepared.recovery_key.to_string();
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        let session_a = prepared.session;
        let head_a = session_a.head_manifest_id.expect("creator head");
        a.round(&h, &mut rng_a, session_a).expect("a first round");

        // Manual pairing: A opens + hello, B joins by typed code, A approves.
        let session_a = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.load_session(vault_id))
                .expect("load")
                .expect("session")
        };
        let invite = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.open_pairing(&session_a)).expect("open pairing")
        };
        let code = delu_crypt::generate_manual_code(&mut rng_a).expect("code");
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let approver = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let (_hello, approver) = futures::executor::block_on(client.start_manual_approver(
                &session_a,
                invite.pairing_id,
                head_a,
                &code,
            ))
            .expect("hello");
            approver
        };
        let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
            &b.secrets, &mut rng_b, vault_id,
        ))
        .expect("identity b");
        let progress_b = {
            let mut client = b.client(&h, &mut rng_b, None, "bravo");
            futures::executor::block_on(client.join_manual(
                vault_id,
                invite.pairing_id,
                &code,
                &identity_b,
                "bravo",
            ))
            .expect("join manual")
        };
        let pake_key = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let msg_a = futures::executor::block_on(client.poll_manual_msg_a(&session_a, ctx))
                .expect("msg a");
            approver.finish(&msg_a).expect("finish pake")
        };
        let payload = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.poll_manual_join(&session_a, ctx, &pake_key))
                .expect("poll join")
        };
        {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let mut session_a = session_a;
            futures::executor::block_on(client.approve_manual(
                &mut session_a,
                ctx,
                &pake_key,
                &payload,
                head_a,
            ))
            .expect("approve");
        }
        let session_b = {
            let mut client = b.client(&h, &mut rng_b, None, "bravo");
            futures::executor::block_on(client.collect_manual(&progress_b, &identity_b))
                .expect("collect")
        };
        // B already holds A's note; before its first round the app says so.
        b.write("Plan.md", "# Plan\n\nFirst version.\n");
        *h.now.lock().unwrap() = i64::try_from(crate::time::now_ms()).expect("now");
        let ports = super::Ports {
            http: Arc::new(FakeHttp {
                server: h.http.server.clone(),
            }),
            clock: super::PlatformClock::default(),
        };
        let prefs = super::prefs::SyncPrefs {
            delu_vault_origin: ORIGIN.into(),
            ..Default::default()
        };
        let preview = futures::executor::block_on(super::join_preview(
            &ports,
            &b.secrets,
            &b.state,
            &prefs,
            b.vault.root(),
            vault_id,
        ))
        .expect("preview");
        assert_eq!((preview.same, preview.differ), (1, 0));
        // B pulls A's note; edits it; A pulls B's edit.
        b.round(&h, &mut rng_b, session_b).expect("b first round");
        assert_eq!(
            b.read("Plan.md").as_deref(),
            Some("# Plan\n\nFirst version.\n")
        );
        b.write("Plan.md", "# Plan\n\nSecond version from B.\n");
        let session_b = futures::executor::block_on(
            b.client(&h, &mut rng_b, None, "bravo")
                .load_session(vault_id),
        )
        .expect("load b")
        .expect("b session");
        b.round(&h, &mut rng_b, session_b).expect("b push round");
        let session_a2 = futures::executor::block_on(
            a.client(&h, &mut rng_a, None, "alpha")
                .load_session(vault_id),
        )
        .expect("load a2")
        .expect("a session");
        a.round(&h, &mut rng_a, session_a2).expect("a pull round");
        assert_eq!(
            a.read("Plan.md").as_deref(),
            Some("# Plan\n\nSecond version from B.\n")
        );

        // Clash: both edit the same words offline; both versions survive on A.
        a.write("Plan.md", "# Plan\n\nAlpha wording here.\n");
        b.write("Plan.md", "# Plan\n\nBravo wording here.\n");
        let session_b = futures::executor::block_on(
            b.client(&h, &mut rng_b, None, "bravo")
                .load_session(vault_id),
        )
        .expect("load b")
        .expect("b session");
        b.round(&h, &mut rng_b, session_b).expect("b clash round");
        let session_a3 = futures::executor::block_on(
            a.client(&h, &mut rng_a, None, "alpha")
                .load_session(vault_id),
        )
        .expect("load a3")
        .expect("a session");
        let report = a.round(&h, &mut rng_a, session_a3).expect("a clash round");
        assert!(
            !report.clashes.is_empty() || !report.conflicts.is_empty(),
            "clash reported: {report:?}"
        );
        let merged = a.read("Plan.md").expect("merged note");
        assert!(
            merged.contains("delu-clash"),
            "clash tokens in merged note: {merged}"
        );
        // A markdown clash keeps both versions inline between clash tokens (section 3);
        // the copy form is covered by the engine harness for unmergeable files.

        // Remove B: its next round fails revoked.
        let ports = super::Ports {
            http: Arc::new(h.http.clone()),
            clock: super::PlatformClock::default(),
        };
        let prefs = super::prefs::SyncPrefs {
            delu_vault_origin: ORIGIN.into(),
            ..Default::default()
        };
        futures::executor::block_on(super::engine_call(
            &ports,
            &a.secrets,
            &a.state,
            &prefs,
            a.vault.root(),
            vault_id,
            super::EngineCall::Remove(vec![delu_sync::client::RemovedDevice {
                fingerprint: device_fingerprint_text(&identity_b.ed_pub()),
                name: "bravo".into(),
            }]),
        ))
        .expect("remove b");
        let session_b2 = futures::executor::block_on(
            b.client(&h, &mut rng_b, None, "bravo")
                .load_session(vault_id),
        )
        .expect("load b2")
        .expect("b session");
        match b.round(&h, &mut rng_b, session_b2) {
            Ok(_) => panic!("a removed device must not sync"),
            Err(e) => assert_eq!(
                failure_of_engine(&e),
                DeluFailure::Revoked,
                "removed device maps revoked: {e}"
            ),
        }

        // Recover from empty with the recovery key; wrong key fails closed.
        let wrong = delu_crypt::RecoveryKey::generate(&mut rng_c).expect("wrong key");
        {
            let mut client = c.client(&h, &mut rng_c, None, "charlie");
            let err = futures::executor::block_on(client.recover(vault_id, &wrong, &[]))
                .expect_err("wrong key must fail");
            assert_eq!(failure_of_client(&err, true), DeluFailure::WrongRecoveryKey);
        }
        let key = delu_crypt::RecoveryKey::parse(&recovery_text).expect("parse key");
        // alpha stays: it deletes the copy below.
        let alpha = futures::executor::block_on(
            a.client(&h, &mut rng_a, None, "alpha")
                .load_session(vault_id),
        )
        .expect("load a")
        .map(|s| device_fingerprint_text(&s.identity.ed_pub()))
        .expect("a session");
        let session_c = {
            let mut client = c.client(&h, &mut rng_c, None, "charlie");
            let found = futures::executor::block_on(client.look(vault_id, &key)).expect("look");
            let stays: Vec<_> = found
                .devices
                .into_iter()
                .flatten()
                .filter(|device| device.fingerprint == alpha)
                .filter_map(|device| device.entry)
                .collect();
            futures::executor::block_on(client.recover(vault_id, &key, &stays)).expect("recover")
        };
        c.round(&h, &mut rng_c, session_c).expect("c first round");
        assert!(
            c.read("Plan.md").is_some(),
            "recovered device pulled the note"
        );

        // Delete the vault on the server: later rounds fail, local files stay.
        let session_a5 = futures::executor::block_on(
            a.client(&h, &mut rng_a, None, "alpha")
                .load_session(vault_id),
        )
        .expect("load a5")
        .expect("a session");
        assert_eq!(
            signed_delete(
                &h,
                &session_a5.identity,
                &mut rng_a,
                &format!("/v1/vaults/{vault_id}")
            ),
            200
        );
        if a.round(&h, &mut rng_a, session_a5).is_ok() {
            panic!("a deleted vault must not sync");
        }
        assert!(a.read("Plan.md").is_some());
    }

    /// A server restored from a backup: the device stops before it sends,
    /// Merge and sync carries on from the older server, and the newer text
    /// stays.
    #[test]
    fn a_restored_server_stops_sync_until_the_press() {
        let h = Harness::new(CreationGate::Open);
        *h.now.lock().unwrap() = i64::try_from(crate::time::now_ms()).expect("now");
        let a = Device::new();
        let mut rng = XorShift(51);
        a.write("Plan.md", "# Plan\n\nFirst version.\n");
        let mut prepared = {
            let mut client = a.client(&h, &mut rng, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client(&h, &mut rng, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        let round = |rng: &mut XorShift| {
            let session = futures::executor::block_on(
                a.client(&h, rng, None, "alpha").load_session(vault_id),
            )
            .expect("load")
            .expect("session");
            a.round(&h, rng, session)
        };
        round(&mut rng).expect("first round");
        let backup = h.http.server.lock().unwrap().store.clone();
        a.write("Plan.md", "# Plan\n\nWritten after the backup.\n");
        round(&mut rng).expect("second round");
        h.http.server.lock().unwrap().store = backup;

        let err = round(&mut rng).expect_err("older server");
        assert_eq!(failure_of_engine(&err), DeluFailure::ServerWentBack);
        let ports = super::Ports {
            http: Arc::new(h.http.clone()),
            clock: super::PlatformClock::default(),
        };
        let prefs = super::prefs::SyncPrefs {
            delu_vault_origin: ORIGIN.into(),
            ..Default::default()
        };
        let press = |call| {
            futures::executor::block_on(super::engine_call(
                &ports,
                &a.secrets,
                &a.state,
                &prefs,
                a.vault.root(),
                vault_id,
                call,
            ))
        };
        assert!(
            press(super::EngineCall::ReturnedDevices)
                .expect("listed")
                .is_empty()
        );
        press(super::EngineCall::Merge).expect("merge");
        round(&mut rng).expect("rounds run again");
        assert_eq!(
            a.read("Plan.md").as_deref(),
            Some("# Plan\n\nWritten after the backup.\n")
        );
    }

    /// A 200 that names no server version is no delete, list or cancel.
    #[test]
    fn delete_list_and_cancel_refuse_an_answer_without_a_version() {
        struct Bare(&'static str);
        impl HttpClient for Bare {
            fn send(
                &self,
                _: HttpRequest,
            ) -> PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>>
            {
                let body = self.0.as_bytes().to_vec();
                Box::pin(async move {
                    Ok(delu_ports::HttpResponse {
                        status: 200,
                        headers: vec![],
                        body,
                    })
                })
            }
        }
        let identity = DeviceIdentity::generate(&mut XorShift(5)).expect("identity");
        let vault = VaultId::from_bytes([1; 16]);
        let config = ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "alpha".into(),
            creation_secret: None,
        };
        for page in [r#"{"devices":[]}"#, "<html>Sign in</html>"] {
            let ports = super::Ports {
                http: Arc::new(Bare(page)),
                clock: super::PlatformClock::default(),
            };
            let refused = |result: Result<(), DeluFailure>| {
                assert!(
                    matches!(
                        result,
                        Err(DeluFailure::OldServer | DeluFailure::Unreachable)
                    ),
                    "{page}: {result:?}"
                );
            };
            refused(
                futures::executor::block_on(super::delete_vault(&ports, &identity, &config, vault))
                    .map(drop),
            );
            refused(futures::executor::block_on(super::cancel_delete(
                &ports, &identity, &config, vault,
            )));
            refused(
                futures::executor::block_on(super::list_devices(&ports, &identity, &config, vault))
                    .map(drop),
            );
        }
    }

    /// The other two stops of a restored or full server have their own words.
    #[test]
    fn an_unknown_device_and_a_full_server_say_so() {
        let refused = |status, code: &str| {
            failure_of_engine(&delu_sync::engine::EngineError::Client(
                delu_sync::client::ClientError::Rejected {
                    status,
                    code: code.into(),
                    retry_after_secs: None,
                },
            ))
        };
        assert_eq!(refused(401, "bad_signature"), DeluFailure::UnknownDevice);
        assert_eq!(
            refused(403, "bad_signature"),
            DeluFailure::Other(
                "Your sync server refused the request (bad_signature). Your notes are unchanged. Try again later, or ask whoever runs the server.".into()
            )
        );
        assert_eq!(refused(507, "storage_full"), DeluFailure::ServerFull);
        // Cloudflare's own limits, from the server or from its edge's pages:
        // each passes by itself and has its own sentence.
        for (status, code, why) in [
            (429, "daily_limit", DeluFailure::DailyLimit),
            (503, "server_limit", DeluFailure::ServerLimit),
        ] {
            assert_eq!(refused(status, code), why);
            assert!(!why.needs_you(), "{why:?}");
            assert!(!why.sentence("h").contains(code), "{why:?}");
        }
        assert!(
            !DeluFailure::ServerFull
                .sentence("h")
                .contains("storage_full")
        );
        // A full server is tried again; an unknown device is not.
        let now = 1_000_000;
        assert!(
            super::retry_edit_at(&DeluFailure::ServerFull, 0, now, true)
                .0
                .is_some()
        );
        // A server from before this app stays until somebody updates it, and
        // the rounds go on trying, so an update is found.
        let old = super::failure_of_client(&delu_sync::client::ClientError::OldServer, false);
        assert_eq!(old, DeluFailure::OldServer);
        assert!(old.needs_you());
        assert!(super::retry_edit_at(&old, 0, now, true).0.is_some());
        let crypto = |error| {
            failure_of_engine(&delu_sync::engine::EngineError::Client(
                delu_sync::client::ClientError::Crypto(error),
            ))
        };
        assert_eq!(
            crypto(delu_crypt::Error::BadSignature),
            DeluFailure::UncheckedKey
        );
        assert_eq!(crypto(delu_crypt::Error::NotWrapped), DeluFailure::LeftOut);
        assert_eq!(
            failure_of_engine(&delu_sync::engine::EngineError::Client(
                delu_sync::client::ClientError::UnfamiliarSigner,
            )),
            DeluFailure::NewSigner
        );
        assert!(DeluFailure::NothingReadable.needs_you());
        // A copy the devices did not make needs the person, and what only the
        // log can use is not put on the screen.
        let refused = failure_of_engine(&delu_sync::engine::EngineError::RootRefused);
        assert_eq!(refused, DeluFailure::RootRefused);
        assert!(refused.needs_you());
        assert_eq!(super::retry_edit_at(&refused, 0, now, true).0, None);
        let deleted = failure_of_engine(&delu_sync::engine::EngineError::Client(
            delu_sync::client::ClientError::NoServer,
        ));
        assert_eq!(deleted, DeluFailure::Unreachable);
        let garbled = failure_of_engine(&delu_sync::engine::EngineError::Client(
            delu_sync::client::ClientError::BadResponse,
        ));
        assert_eq!(
            garbled.sentence("host"),
            "Your sync server sent something Delupad could not read. Your notes are unchanged. Try again, or ask whoever runs the server."
        );
        for stop in [
            DeluFailure::UnknownDevice,
            DeluFailure::ServerWentBack,
            DeluFailure::UncheckedKey,
            DeluFailure::NothingReadable,
            DeluFailure::LeftOut,
            DeluFailure::NewSigner,
        ] {
            assert_eq!(super::retry_edit_at(&stop, 0, now, true).0, None);
        }
    }

    #[test]
    fn gated_creation_without_secret_fails_closed() {
        let h = Harness::new(CreationGate::Secret("test-secret".into()));
        let a = Device::new();
        let mut rng = XorShift(7);
        a.write("N.md", "# N\n");
        let mut prepared = {
            let mut client = a.client(&h, &mut rng, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let err = {
            let mut client = a.client(&h, &mut rng, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared))
                .expect_err("gated create must fail")
        };
        assert_eq!(failure_of_client(&err, false), DeluFailure::Gated);
        // With the setup password creation succeeds.
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client(&h, &mut rng, Some("test-secret".into()), "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared))
                .expect("commit with secret");
        }
        assert!(vault_id.to_string().len() == 26);
    }

    #[test]
    fn wrong_pairing_code_and_expiry_fail_closed() {
        let h = Harness::new(CreationGate::Open);
        let a = Device::new();
        let b = Device::new();
        let mut rng_a = XorShift(41);
        let mut rng_b = XorShift(42);
        let mut prepared = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        let session_a = prepared.session;
        let head = session_a.head_manifest_id.expect("head");
        let invite = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.open_pairing(&session_a)).expect("open")
        };
        let code = delu_crypt::generate_manual_code(&mut rng_a).expect("code");
        let approver = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let (_hello, approver) = futures::executor::block_on(client.start_manual_approver(
                &session_a,
                invite.pairing_id,
                head,
                &code,
            ))
            .expect("hello");
            approver
        };
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
            &b.secrets, &mut rng_b, vault_id,
        ))
        .expect("id b");
        // Wrong code: the joiner's sealed message still posts (the server cannot
        // read it), but the approver cannot open it — PAKE keys differ. That is
        // the fail-closed point, and no device is enrolled.
        let wrong_code = if code.contains('0') {
            "1111 1111".to_owned()
        } else {
            "0000 0000".to_owned()
        };
        {
            let mut client = b.client(&h, &mut rng_b, None, "bravo");
            let _progress = futures::executor::block_on(client.join_manual(
                vault_id,
                invite.pairing_id,
                &wrong_code,
                &identity_b,
                "bravo",
            ))
            .expect("sealed join posts");
        }
        let err = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let msg_a = futures::executor::block_on(client.poll_manual_msg_a(&session_a, ctx))
                .expect("msg a");
            let key = approver.finish(&msg_a).expect("responder derives its key");
            futures::executor::block_on(client.poll_manual_join(&session_a, ctx, &key))
                .map(|_| ())
                .expect_err("wrong-code join must not open")
        };
        assert!(
            matches!(err, delu_sync::client::ClientError::Crypto(_)),
            "wrong code is a crypto failure: {err:?}"
        );
        // Expired session (past 10 minutes): the hello fetch is gone.
        h.advance_ms(11 * 60 * 1000);
        let err = {
            let mut client = b.client(&h, &mut rng_b, None, "bravo");
            futures::executor::block_on(client.join_manual(
                vault_id,
                invite.pairing_id,
                &code,
                &identity_b,
                "bravo",
            ))
            .map(|_| ())
            .expect_err("expired must fail")
        };
        assert_eq!(
            failure_of_client(&err, false),
            DeluFailure::Expired,
            "expired maps Expired: {err:?}"
        );
    }

    /// Live check against the deployed server (owner approved, ignored by
    /// default): two harness devices over real HTTPS with throwaway notes,
    /// a deliberate clash, then Delete vault on server.
    ///
    /// Secret confinement: the creation secret is read from
    /// `DELU_SYNC_CREATION_SECRET` by this ignored test process only. The
    /// caller puts it there from the keychain (service
    /// `delu-sync-creation-secret`) without echoing it, e.g.
    /// `DELU_SYNC_CREATION_SECRET=$(security find-generic-password -s delu-sync-creation-secret -w) cargo test ...`.
    /// It is never printed, logged, or included in any output of this test
    /// (test output shows only step markers), and it must never be committed,
    /// written to a file by the test, or passed anywhere else.
    /// Run with:
    /// `cargo test -p delu-pad --bin delu-pad live_deployed -- --ignored --nocapture`
    #[test]
    #[ignore = "live: needs DELU_SYNC_LIVE_ORIGIN and the creation secret in DELU_SYNC_CREATION_SECRET"]
    fn live_deployed_server_two_devices() {
        use delu_native::OsRandomSource;
        let secret = std::env::var("DELU_SYNC_CREATION_SECRET").expect("creation secret env");
        assert!(!secret.is_empty());
        let origin = std::env::var("DELU_SYNC_LIVE_ORIGIN")
            .expect("DELU_SYNC_LIVE_ORIGIN names the server to test against");
        let ports = super::Ports::default();
        let a = Device::new();
        let b = Device::new();
        let mut rng_a = OsRandomSource;
        let mut rng_b = OsRandomSource;
        let cfg_a = ClientConfig {
            server_origin: origin.clone(),
            device_name: "live-a".into(),
            creation_secret: None,
        };
        let cfg_b = ClientConfig {
            server_origin: origin.clone(),
            device_name: "live-b".into(),
            creation_secret: None,
        };
        fn live_load(
            dev: &Device,
            ports: &super::Ports,
            rng: &mut OsRandomSource,
            cfg: &ClientConfig,
            vault: VaultId,
        ) -> VaultSession {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &dev.secrets,
                &ports.clock,
                cfg.clone(),
                rng,
            )
            .expect("client");
            futures::executor::block_on(client.load_session(vault))
                .expect("load")
                .expect("session")
        }
        fn live_round(
            dev: &Device,
            ports: &super::Ports,
            rng: &mut OsRandomSource,
            cfg: &ClientConfig,
            session: VaultSession,
        ) -> delu_sync::engine::RoundReport {
            let mut engine = SyncEngine::new(
                ports.http.as_ref(),
                &dev.secrets,
                &dev.vault,
                &dev.state,
                &ports.clock,
                rng,
                NoopHistory,
                cfg.clone(),
                session,
                false,
            );
            futures::executor::block_on(engine.sync_round()).expect("round")
        }
        a.write("Plan.md", "# Plan\n\nFirst version.\n");
        let mut prepared = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let cfg = ClientConfig {
                creation_secret: Some(secret),
                ..cfg_a.clone()
            };
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg,
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.commit_create(&mut prepared))
                .expect("commit create");
        }
        let report = live_round(&a, &ports, &mut rng_a, &cfg_a, prepared.session);
        assert!(report.published.is_some());
        eprintln!("live: A created vault and published first round");
        let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        let head = session_a.head_manifest_id.expect("head");
        let invite = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.open_pairing(&session_a)).expect("open pairing")
        };
        let code = delu_crypt::generate_manual_code(&mut rng_a).expect("code");
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let approver = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            let (_hello, approver) = futures::executor::block_on(client.start_manual_approver(
                &session_a,
                invite.pairing_id,
                head,
                &code,
            ))
            .expect("hello");
            approver
        };
        let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
            &b.secrets, &mut rng_b, vault_id,
        ))
        .expect("identity b");
        let progress_b = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &b.secrets,
                &ports.clock,
                cfg_b.clone(),
                &mut rng_b,
            )
            .expect("client");
            futures::executor::block_on(client.join_manual(
                vault_id,
                invite.pairing_id,
                &code,
                &identity_b,
                "live-b",
            ))
            .expect("join")
        };
        let pake_key = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            let msg_a = futures::executor::block_on(client.poll_manual_msg_a(&session_a, ctx))
                .expect("msg a");
            approver.finish(&msg_a).expect("finish pake")
        };
        let payload = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.poll_manual_join(&session_a, ctx, &pake_key))
                .expect("poll join")
        };
        {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            let mut session_a = session_a;
            futures::executor::block_on(client.approve_manual(
                &mut session_a,
                ctx,
                &pake_key,
                &payload,
                head,
            ))
            .expect("approve");
        }
        {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &b.secrets,
                &ports.clock,
                cfg_b.clone(),
                &mut rng_b,
            )
            .expect("client");
            let _session_b =
                futures::executor::block_on(client.collect_manual(&progress_b, &identity_b))
                    .expect("collect");
        }
        let session_b = live_load(&b, &ports, &mut rng_b, &cfg_b, vault_id);
        let report_b = live_round(&b, &ports, &mut rng_b, &cfg_b, session_b);
        eprintln!(
            "live: B first round pulled={} conflicts={}",
            report_b.pulled,
            report_b.conflicts.len()
        );
        assert_eq!(
            b.read("Plan.md").as_deref(),
            Some("# Plan\n\nFirst version.\n")
        );
        eprintln!("live: B paired and pulled A's note");
        b.write("Plan.md", "# Plan\n\nEdited on B.\n");
        let session_b = live_load(&b, &ports, &mut rng_b, &cfg_b, vault_id);
        live_round(&b, &ports, &mut rng_b, &cfg_b, session_b);
        let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        live_round(&a, &ports, &mut rng_a, &cfg_a, session_a);
        assert_eq!(
            a.read("Plan.md").as_deref(),
            Some("# Plan\n\nEdited on B.\n")
        );
        eprintln!("live: A pulled B's edit");
        a.write("Plan.md", "# Plan\n\nAlpha live wording.\n");
        b.write("Plan.md", "# Plan\n\nBravo live wording.\n");
        let session_b = live_load(&b, &ports, &mut rng_b, &cfg_b, vault_id);
        live_round(&b, &ports, &mut rng_b, &cfg_b, session_b);
        let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        let report = live_round(&a, &ports, &mut rng_a, &cfg_a, session_a);
        let merged = a.read("Plan.md").expect("merged");
        assert!(
            merged.contains("delu-clash"),
            "live clash keeps both versions"
        );
        assert!(!report.clashes.is_empty() || !report.conflicts.is_empty());
        eprintln!("live: clash kept both versions");
        let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        futures::executor::block_on(super::delete_vault(
            &ports,
            &session_a.identity,
            &cfg_a,
            vault_id,
        ))
        .expect("delete vault");
        eprintln!("live: vault deleted on server");
        let after = {
            let mut engine = SyncEngine::new(
                ports.http.as_ref(),
                &a.secrets,
                &a.vault,
                &a.state,
                &ports.clock,
                &mut rng_a,
                NoopHistory,
                cfg_a.clone(),
                session_a,
                false,
            );
            futures::executor::block_on(engine.sync_round())
        };
        assert!(after.is_err(), "rounds fail after vault deletion");
        assert!(
            a.read("Plan.md").is_some(),
            "local files untouched by server deletion"
        );
        let _ = std::fs::remove_dir_all(a.vault.root());
        let _ = std::fs::remove_dir_all(b.vault.root());
        eprintln!("live: PASS");
    }

    /// Live pairing with a phone (manual, ignored by
    /// default): this harness is the Mac-side approver over real HTTPS; the
    /// phone joins by typed code in the app. The pairing code and ids are
    /// printed (eprintln, test log only) for the operator typing them —
    /// they are the short-lived (10-minute) pairing credential, shown on the
    /// Mac screen exactly as the app's Add-a-device sheet shows them. The
    /// creation secret follows the confinement rules of
    /// `live_deployed_server_two_devices` and is never printed.
    #[test]
    #[ignore = "live: pairs a phone; needs DELU_SYNC_LIVE_ORIGIN and DELU_SYNC_CREATION_SECRET"]
    fn live_pixel_pairing() {
        use delu_native::OsRandomSource;
        use std::time::Duration;
        let secret = std::env::var("DELU_SYNC_CREATION_SECRET").expect("creation secret env");
        assert!(!secret.is_empty());
        let origin = std::env::var("DELU_SYNC_LIVE_ORIGIN")
            .expect("DELU_SYNC_LIVE_ORIGIN names the server to test against");
        let ports = super::Ports::default();
        let a = Device::new();
        let mut rng_a = OsRandomSource;
        let cfg_a = ClientConfig {
            server_origin: origin.clone(),
            device_name: "Studio Mac".into(),
            creation_secret: None,
        };
        fn live_load(
            dev: &Device,
            ports: &super::Ports,
            rng: &mut OsRandomSource,
            cfg: &ClientConfig,
            vault: VaultId,
        ) -> VaultSession {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &dev.secrets,
                &ports.clock,
                cfg.clone(),
                rng,
            )
            .expect("client");
            futures::executor::block_on(client.load_session(vault))
                .expect("load")
                .expect("session")
        }
        fn live_round(
            dev: &Device,
            ports: &super::Ports,
            rng: &mut OsRandomSource,
            cfg: &ClientConfig,
            session: VaultSession,
        ) -> delu_sync::engine::RoundReport {
            let mut engine = SyncEngine::new(
                ports.http.as_ref(),
                &dev.secrets,
                &dev.vault,
                &dev.state,
                &ports.clock,
                rng,
                NoopHistory,
                cfg.clone(),
                session,
                false,
            );
            futures::executor::block_on(engine.sync_round()).expect("round")
        }
        a.write("Plan.md", "# Plan\n\nFirst version from the Mac.\n");
        let mut prepared = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let cfg = ClientConfig {
                creation_secret: Some(secret),
                ..cfg_a.clone()
            };
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg,
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.commit_create(&mut prepared))
                .expect("commit create");
        }
        live_round(&a, &ports, &mut rng_a, &cfg_a, prepared.session);
        eprintln!("pixel-live: Mac vault created and first round published");
        let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        let head = session_a.head_manifest_id.expect("head");
        let invite = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.open_pairing(&session_a)).expect("open pairing")
        };
        let code = delu_crypt::generate_manual_code(&mut rng_a).expect("code");
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let approver = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            let (_hello, approver) = futures::executor::block_on(client.start_manual_approver(
                &session_a,
                invite.pairing_id,
                head,
                &code,
            ))
            .expect("hello");
            approver
        };
        eprintln!(
            "PIXEL JOIN vault_id={vault_id} pairing_id={} code={code}",
            invite.pairing_id
        );
        eprintln!(
            "pixel-live: type the code on the phone (Settings > Sync > Delu Sync > Add this device), server prefilled"
        );
        // Poll for the phone's join, then approve.
        let mut approver = Some(approver);
        let mut pake_key: Option<Vec<u8>> = None;
        let mut approved = false;
        for _ in 0..270 {
            let mut session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            if pake_key.is_none()
                && let Some(app) = approver.take()
            {
                match futures::executor::block_on(client.poll_manual_msg_a(&session_a, ctx)) {
                    Ok(msg_a) => {
                        let key = app.finish(&msg_a).expect("finish pake");
                        pake_key = Some(key.to_vec());
                    }
                    Err(_) => {
                        approver = Some(app);
                    }
                }
            }
            if let Some(key) = &pake_key {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(key);
                if let Ok(payload) =
                    futures::executor::block_on(client.poll_manual_join(&session_a, ctx, &arr))
                {
                    let head_now = session_a.head_manifest_id.expect("head");
                    futures::executor::block_on(client.approve_manual(
                        &mut session_a,
                        ctx,
                        &arr,
                        &payload,
                        head_now,
                    ))
                    .expect("approve");
                    approved = true;
                    eprintln!("pixel-live: approved {} joining", payload.device_name);
                    break;
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        assert!(approved, "the phone did not join within the pairing window");
        // Wait for the phone's first edit to arrive (it syncs on Sync now or
        // after its edit debounce), polling rounds on the Mac side.
        let mut saw_pixel_edit = false;
        for _ in 0..150 {
            let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
            live_round(&a, &ports, &mut rng_a, &cfg_a, session_a);
            if a.read("Plan.md").is_some_and(|t| t.contains("Phone edit")) {
                saw_pixel_edit = true;
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        assert!(saw_pixel_edit, "the Phone edit never arrived");
        eprintln!("pixel-live: Mac pulled the Phone edit");
        // Mac edits, then both edit the same words for the clash.
        a.write("Plan.md", "# Plan\n\nMac wording for the clash.\n");
        let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        live_round(&a, &ports, &mut rng_a, &cfg_a, session_a);
        eprintln!(
            "pixel-live: now edit the same paragraph on the phone to BRAVO wording and sync there"
        );
        let mut saw_clash = false;
        for _ in 0..150 {
            let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
            let report = live_round(&a, &ports, &mut rng_a, &cfg_a, session_a);
            let _ = report;
            if a.read("Plan.md").is_some_and(|t| t.contains("delu-clash")) {
                saw_clash = true;
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        assert!(saw_clash, "clash tokens never arrived on the Mac side");
        eprintln!("pixel-live: clash kept both versions");
        let session_a = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        futures::executor::block_on(super::delete_vault(
            &ports,
            &session_a.identity,
            &cfg_a,
            vault_id,
        ))
        .expect("delete vault");
        eprintln!("pixel-live: vault deleted on server");
        let _ = std::fs::remove_dir_all(a.vault.root());
        eprintln!("pixel-live: PASS");
    }

    /// Mac rejoin for the phone clash step (manual, ignored): joins
    /// the phone's vault by typed code (details via `DELU_REJOIN_VAULT_ID`,
    /// `DELU_REJOIN_PAIRING_ID`, `DELU_REJOIN_CODE` in the environment, read
    /// off the phone's Add-a-device sheet — short-lived pairing credential,
    /// test log/screen only), edits the shared paragraph, pushes, then polls
    /// until the phone's merge lands with clash tokens. Deletes the vault.
    #[test]
    #[ignore = "live: rejoins the phone's vault from the Mac; needs DELU_REJOIN_* env"]
    fn live_mac_rejoin_pairing() {
        use delu_native::OsRandomSource;
        use std::time::Duration;
        let vault_id: VaultId = std::env::var("DELU_REJOIN_VAULT_ID")
            .expect("rejoin vault id env")
            .parse()
            .expect("vault id parses");
        let pairing_id: delu_crypt::PairingId = std::env::var("DELU_REJOIN_PAIRING_ID")
            .expect("rejoin pairing id env")
            .parse()
            .expect("pairing id parses");
        let code = std::env::var("DELU_REJOIN_CODE").expect("rejoin code env");
        let origin = std::env::var("DELU_SYNC_LIVE_ORIGIN")
            .expect("DELU_SYNC_LIVE_ORIGIN names the server to test against");
        let ports = super::Ports::default();
        let a = Device::new();
        let mut rng_a = OsRandomSource;
        let cfg_a = ClientConfig {
            server_origin: origin.clone(),
            device_name: "Studio Mac".into(),
            creation_secret: None,
        };
        fn live_load(
            dev: &Device,
            ports: &super::Ports,
            rng: &mut OsRandomSource,
            cfg: &ClientConfig,
            vault: VaultId,
        ) -> VaultSession {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &dev.secrets,
                &ports.clock,
                cfg.clone(),
                rng,
            )
            .expect("client");
            futures::executor::block_on(client.load_session(vault))
                .expect("load")
                .expect("session")
        }
        fn live_round(
            dev: &Device,
            ports: &super::Ports,
            rng: &mut OsRandomSource,
            cfg: &ClientConfig,
            session: VaultSession,
        ) -> delu_sync::engine::RoundReport {
            let mut engine = SyncEngine::new(
                ports.http.as_ref(),
                &dev.secrets,
                &dev.vault,
                &dev.state,
                &ports.clock,
                rng,
                NoopHistory,
                cfg.clone(),
                session,
                false,
            );
            futures::executor::block_on(engine.sync_round()).expect("round")
        }
        let identity = futures::executor::block_on(DeviceIdentity::load_or_create(
            &a.secrets, &mut rng_a, vault_id,
        ))
        .expect("identity");
        let progress = {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            futures::executor::block_on(client.join_manual(
                vault_id,
                pairing_id,
                &code,
                &identity,
                "Studio Mac",
            ))
            .expect("join manual")
        };
        eprintln!("rejoin: joined by typed code; waiting for phone approval");
        let mut session = None;
        for _ in 0..150 {
            let mut client = Client::try_new(
                ports.http.as_ref(),
                &a.secrets,
                &ports.clock,
                cfg_a.clone(),
                &mut rng_a,
            )
            .expect("client");
            match futures::executor::block_on(client.collect_manual(&progress, &identity)) {
                Ok(s) => {
                    session = Some(s);
                    break;
                }
                Err(delu_sync::client::ClientError::Pending) => {}
                Err(e) => panic!("collect failed: {e}"),
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        assert!(session.is_some(), "phone never approved within 5 minutes");
        eprintln!("rejoin: approved and collected");
        let session = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        live_round(&a, &ports, &mut rng_a, &cfg_a, session);
        let pulled = a.read("Plan.md").expect("pulled plan");
        assert!(
            pulled.contains("First version from the Mac."),
            "unexpected pulled content: {pulled}"
        );
        a.write("Plan.md", "# Plan\n\nMac clash wording.\n");
        let session = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        live_round(&a, &ports, &mut rng_a, &cfg_a, session);
        eprintln!("rejoin: Mac clash edit pushed; waiting for phone merge");
        let mut saw_clash = false;
        for _ in 0..150 {
            let session = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
            live_round(&a, &ports, &mut rng_a, &cfg_a, session);
            if a.read("Plan.md").is_some_and(|t| t.contains("delu-clash")) {
                saw_clash = true;
                break;
            }
            std::thread::sleep(Duration::from_secs(4));
        }
        assert!(saw_clash, "clash tokens never arrived on the Mac side");
        eprintln!("rejoin: clash kept both versions");
        let session = live_load(&a, &ports, &mut rng_a, &cfg_a, vault_id);
        futures::executor::block_on(super::delete_vault(
            &ports,
            &session.identity,
            &cfg_a,
            vault_id,
        ))
        .expect("delete vault");
        eprintln!("rejoin: vault deleted on server");
        let _ = std::fs::remove_dir_all(a.vault.root());
        eprintln!("rejoin: PASS");
    }
    /// H1 flow: delete, purge past grace, then a signed cancel-delete answers
    /// 404 vault_not_found, mapped typed (never the generic refusal); a
    /// cancel on a live vault answers 409 invalid_state, typed as
    /// AlreadyActive (resume, not error).
    #[test]
    fn cancel_after_purge_maps_vault_gone() {
        let h = Harness::new(CreationGate::Open);
        let a = Device::new();
        let mut rng_a = XorShift(77);
        a.write("Plan.md", "# Plan\n\nBody.\n");
        let mut prepared = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        a.round(&h, &mut rng_a, prepared.session).expect("round");
        let session_a = futures::executor::block_on(
            a.client(&h, &mut rng_a, None, "alpha")
                .load_session(vault_id),
        )
        .expect("load")
        .expect("session");
        let refused = |status, body: &[u8]| {
            super::failure_of_vault_call(delu_sync::client::ClientError::Rejected {
                status,
                code: delu_sync::client::refusal_code(status, body).expect("a refusal"),
                retry_after_secs: None,
            })
        };
        // Cancel on a live vault: invalid_state, typed.
        let (status, body) = signed_call(
            &h,
            &session_a.identity,
            &mut rng_a,
            HttpMethod::Post,
            &format!("/v1/vaults/{vault_id}/cancel-delete"),
            b"{}",
        );
        assert_eq!(status, 409);
        assert_eq!(refused(status, &body), super::DeluFailure::AlreadyActive);
        // Delete, purge past the grace, then cancel: vault_not_found, typed.
        assert_eq!(
            signed_delete(
                &h,
                &session_a.identity,
                &mut rng_a,
                &format!("/v1/vaults/{vault_id}")
            ),
            200
        );
        {
            let mut guard = h.http.server.lock().unwrap();
            guard.store.purge_vault(&vault_id);
        }
        let (status, body) = signed_call(
            &h,
            &session_a.identity,
            &mut rng_a,
            HttpMethod::Post,
            &format!("/v1/vaults/{vault_id}/cancel-delete"),
            b"{}",
        );
        assert_eq!(status, 404);
        assert_eq!(refused(status, &body), super::DeluFailure::VaultGone);
    }

    /// The web build's folder goes through the same check: a copy of it is
    /// not read against the first folder's record.
    #[test]
    fn a_copy_of_the_web_folder_deletes_nothing() {
        let h = Harness::new(CreationGate::Open);
        let a = Device::new();
        let mut rng = XorShift(7);
        let mut prepared = {
            let mut client = a.client(&h, &mut rng, None, "web");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client(&h, &mut rng, None, "web");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        let round = |folder: &std::path::Path, rng: &mut XorShift| {
            let session =
                futures::executor::block_on(a.client(&h, rng, None, "web").load_session(vault_id))
                    .expect("load")
                    .expect("session");
            let vault = super::VfsVault::new(folder.to_path_buf());
            let mut engine = SyncEngine::new(
                &h.http,
                &a.secrets,
                &vault,
                &a.state,
                &h.clock,
                rng,
                NoopHistory,
                ClientConfig {
                    server_origin: ORIGIN.into(),
                    device_name: "web".into(),
                    creation_secret: None,
                },
                session,
                false,
            );
            futures::executor::block_on(engine.sync_round()).expect("round");
        };
        let names: Vec<String> = (0..10).map(|i| format!("Note {i:02}.md")).collect();
        let first = delu_doc::test_dir::test_dir("delu-web-first");
        std::fs::create_dir_all(&first).expect("dir");
        for name in &names {
            std::fs::write(first.join(name), name).expect("note");
        }
        round(&first, &mut rng);

        // A copy with two notes fewer, the hidden mark copied too.
        let copy = delu_doc::test_dir::test_dir("delu-web-copy");
        std::fs::create_dir_all(copy.join(".delu/library")).expect("dir");
        for name in &names[2..] {
            std::fs::write(copy.join(name), name).expect("note");
        }
        for entry in std::fs::read_dir(first.join(".delu/library")).expect("mark") {
            let entry = entry.expect("entry");
            let to = copy.join(".delu/library").join(entry.file_name());
            std::fs::copy(entry.path(), to).expect("copy");
        }
        round(&copy, &mut rng);
        for name in &names {
            assert!(copy.join(name).exists(), "{name} taken for deleted");
        }
    }

    /// Rate-limit advice: a 300-note first sync converges under a synthetic
    /// 110-PUTs-per-minute throttle (429 + Retry-After, clock advanced a
    /// minute per window) without starving — journal progress is kept, so
    /// delegated PUTs stay near one per note instead of re-uploading.
    #[test]
    fn first_sync_converges_under_put_limit() {
        use delu_ports::HttpResponse;

        struct ThrottleHttp {
            inner: FakeHttp,
            now: Arc<Mutex<i64>>,
            window_puts: Arc<Mutex<u32>>,
            delegated_puts: Arc<Mutex<u32>>,
        }

        impl HttpClient for ThrottleHttp {
            fn send(
                &self,
                request: HttpRequest,
            ) -> PortFuture<'_, Result<HttpResponse, delu_ports::PortError>> {
                if request.method == HttpMethod::Put {
                    let mut n = self.window_puts.lock().unwrap();
                    *n += 1;
                    if *n > 110 {
                        *n = 0;
                        *self.now.lock().unwrap() += 61_000;
                        return Box::pin(std::future::ready(Ok(HttpResponse {
                            status: 429,
                            headers: vec![("Retry-After".into(), "5".into())],
                            body: br#"{"error":{"code":"rate_limited","message":"Too many requests. Try again later."}}"#
                                .to_vec(),
                        })));
                    }
                    *self.delegated_puts.lock().unwrap() += 1;
                }
                self.inner.send(request)
            }
        }

        let h = Harness::new(CreationGate::Open);
        let throttle = ThrottleHttp {
            inner: h.http.clone(),
            now: h.now.clone(),
            window_puts: Arc::new(Mutex::new(0)),
            delegated_puts: Arc::new(Mutex::new(0)),
        };
        let a = Device::new();
        let b = Device::new();
        let mut rng_a = XorShift(101);
        let mut rng_b = XorShift(202);
        const NOTES: u32 = 300;
        let mut prepared = {
            let mut client = a.client_via(&throttle, &h.clock, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client_via(&throttle, &h.clock, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        for i in 0..NOTES {
            a.write(
                &format!("Notes/Note{i:03}.md"),
                &format!("# Note {i}\n\nBody {i}.\n"),
            );
        }
        let load_a = |rng: &mut XorShift| {
            futures::executor::block_on(
                a.client_via(&throttle, &h.clock, rng, None, "alpha")
                    .load_session(vault_id),
            )
            .expect("load a")
            .expect("session a")
        };
        let mut a_rounds = 0;
        let mut published = false;
        for _ in 0..12 {
            a_rounds += 1;
            let session = load_a(&mut rng_a);
            match a.round_via(&throttle, &h.clock, &mut rng_a, session) {
                Ok(report) => {
                    if report.published.is_some() {
                        published = true;
                        break;
                    }
                }
                Err(e) => {
                    assert!(
                        matches!(
                            super::failure_of_engine(&e),
                            super::DeluFailure::RateLimited { .. }
                        ),
                        "only rate limiting may interrupt the push: {e}"
                    );
                }
            }
        }
        assert!(published, "300-note push converged in {a_rounds} rounds");
        assert!(a_rounds <= 6, "push took {a_rounds} rounds (want <= 6)");
        let delegated = *throttle.delegated_puts.lock().unwrap();
        assert!(
            delegated <= NOTES + 60,
            "journal progress kept: {delegated} delegated PUTs for {NOTES} notes"
        );

        // B joins by typed code and pulls everything.
        let session_a = load_a(&mut rng_a);
        let head = session_a.head_manifest_id.expect("head");
        let invite = {
            let mut client = a.client_via(&throttle, &h.clock, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.open_pairing(&session_a)).expect("open pairing")
        };
        let code = delu_crypt::generate_manual_code(&mut rng_a).expect("code");
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let approver = {
            let mut client = a.client_via(&throttle, &h.clock, &mut rng_a, None, "alpha");
            let (_hello, approver) = futures::executor::block_on(client.start_manual_approver(
                &session_a,
                invite.pairing_id,
                head,
                &code,
            ))
            .expect("hello");
            approver
        };
        let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
            &b.secrets, &mut rng_b, vault_id,
        ))
        .expect("identity b");
        let progress_b = {
            let mut client = b.client_via(&throttle, &h.clock, &mut rng_b, None, "bravo");
            futures::executor::block_on(client.join_manual(
                vault_id,
                invite.pairing_id,
                &code,
                &identity_b,
                "bravo",
            ))
            .expect("join manual")
        };
        let pake_key = {
            let mut client = a.client_via(&throttle, &h.clock, &mut rng_a, None, "alpha");
            let msg_a = futures::executor::block_on(client.poll_manual_msg_a(&session_a, ctx))
                .expect("msg a");
            approver.finish(&msg_a).expect("finish pake")
        };
        let payload = {
            let mut client = a.client_via(&throttle, &h.clock, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.poll_manual_join(&session_a, ctx, &pake_key))
                .expect("poll join")
        };
        {
            let mut client = a.client_via(&throttle, &h.clock, &mut rng_a, None, "alpha");
            let mut session_a = session_a;
            futures::executor::block_on(client.approve_manual(
                &mut session_a,
                ctx,
                &pake_key,
                &payload,
                head,
            ))
            .expect("approve");
        }
        {
            let mut client = b.client_via(&throttle, &h.clock, &mut rng_b, None, "bravo");
            futures::executor::block_on(client.collect_manual(&progress_b, &identity_b))
                .expect("collect");
        }
        let mut b_rounds = 0;
        for _ in 0..12 {
            b_rounds += 1;
            let session = futures::executor::block_on(
                b.client_via(&throttle, &h.clock, &mut rng_b, None, "bravo")
                    .load_session(vault_id),
            )
            .expect("load b")
            .expect("session b");
            match b.round_via(&throttle, &h.clock, &mut rng_b, session) {
                Ok(_) => {}
                Err(e) => {
                    assert!(
                        matches!(
                            super::failure_of_engine(&e),
                            super::DeluFailure::RateLimited { .. }
                        ),
                        "only rate limiting may interrupt the pull: {e}"
                    );
                }
            }
            let have = futures::executor::block_on(b.vault.list(""))
                .expect("list b")
                .iter()
                .filter(|p| p.as_str().ends_with(".md"))
                .count();
            if have as u32 >= NOTES {
                break;
            }
        }
        assert_eq!(
            b.read("Notes/Note299.md").as_deref(),
            Some("# Note 299\n\nBody 299.\n")
        );
        assert_eq!(
            b.read("Notes/Note000.md").as_deref(),
            Some("# Note 0\n\nBody 0.\n")
        );
        assert!(b_rounds <= 6, "pull took {b_rounds} rounds");
    }
    /// H5: the second device of a purged vault gets VaultGone from its round,
    /// then clearing the dead binding (prefs + that vault's sync state) makes
    /// the next Turn on reach fresh consent instead of resuming the corpse.
    #[test]
    fn second_device_of_purged_vault_clears_binding() {
        let h = Harness::new(CreationGate::Open);
        let a = Device::new();
        let b = Device::new();
        let mut rng_a = XorShift(55);
        let mut rng_b = XorShift(66);
        a.write("Plan.md", "# Plan\n\nFirst version.\n");
        let mut prepared = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.prepare_vault()).expect("prepare")
        };
        let vault_id = prepared.session.vault_id;
        {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.commit_create(&mut prepared)).expect("commit");
        }
        let session_a = prepared.session;
        let head = session_a.head_manifest_id.expect("head");
        let session_a_for_round = delu_sync::client::VaultSession {
            vault_id: session_a.vault_id,
            epoch: session_a.epoch,
            head_manifest_id: session_a.head_manifest_id,
            roster: session_a.roster.clone(),
            identity: session_a.identity.cloned(),
            vault_key: session_a.vault_key.clone(),
            recovery_public: session_a.recovery_public,
            recovery_from: session_a.recovery_from.clone(),
            links: session_a.links.clone(),
            record: session_a.record.clone(),
            trust: session_a.trust.clone(),
            newer_missing: session_a.newer_missing,
            recover: session_a.recover.clone(),
        };
        a.round(&h, &mut rng_a, session_a_for_round)
            .expect("a round");
        // B joins by typed code (manual PAKE, as in the main flow test).
        let invite = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.open_pairing(&session_a)).expect("open pairing")
        };
        let code = delu_crypt::generate_manual_code(&mut rng_a).expect("code");
        let ctx = PairContext {
            vault_id,
            pairing_id: invite.pairing_id,
        };
        let approver = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let (_hello, approver) = futures::executor::block_on(client.start_manual_approver(
                &session_a,
                invite.pairing_id,
                head,
                &code,
            ))
            .expect("hello");
            approver
        };
        let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
            &b.secrets, &mut rng_b, vault_id,
        ))
        .expect("identity b");
        let progress_b = {
            let mut client = b.client(&h, &mut rng_b, None, "bravo");
            futures::executor::block_on(client.join_manual(
                vault_id,
                invite.pairing_id,
                &code,
                &identity_b,
                "bravo",
            ))
            .expect("join manual")
        };
        let pake_key = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let msg_a = futures::executor::block_on(client.poll_manual_msg_a(&session_a, ctx))
                .expect("msg a");
            approver.finish(&msg_a).expect("finish pake")
        };
        let payload = {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            futures::executor::block_on(client.poll_manual_join(&session_a, ctx, &pake_key))
                .expect("poll join")
        };
        {
            let mut client = a.client(&h, &mut rng_a, None, "alpha");
            let mut session_a = session_a;
            futures::executor::block_on(client.approve_manual(
                &mut session_a,
                ctx,
                &pake_key,
                &payload,
                head,
            ))
            .expect("approve");
        }
        let session_b = {
            let mut client = b.client(&h, &mut rng_b, None, "bravo");
            futures::executor::block_on(client.collect_manual(&progress_b, &identity_b))
                .expect("collect")
        };
        b.round(&h, &mut rng_b, session_b).expect("b first round");
        assert_eq!(
            b.read("Plan.md").as_deref(),
            Some("# Plan\n\nFirst version.\n")
        );
        // A deletes the vault and the server purges it past grace.
        let session_a = futures::executor::block_on(
            a.client(&h, &mut rng_a, None, "alpha")
                .load_session(vault_id),
        )
        .expect("load a")
        .expect("session a");
        assert_eq!(
            signed_delete(
                &h,
                &session_a.identity,
                &mut rng_a,
                &format!("/v1/vaults/{vault_id}")
            ),
            200
        );
        h.http.server.lock().unwrap().store.purge_vault(&vault_id);
        // B's next round learns the vault is gone, typed.
        let session_b = futures::executor::block_on(
            b.client(&h, &mut rng_b, None, "bravo")
                .load_session(vault_id),
        )
        .expect("load b")
        .expect("session b");
        let err = b
            .round(&h, &mut rng_b, session_b)
            .expect_err("round on purged vault");
        assert_eq!(
            super::failure_of_engine(&err),
            super::DeluFailure::VaultGone
        );
        // The UI clear (H5): binding fields empty, this vault's sync state
        // gone, library files untouched.
        let mut prefs = super::super::prefs::SyncPrefs::default();
        prefs.delu_enabled = true;
        prefs.delu_root = b.vault.root().to_string_lossy().into_owned();
        prefs.delu_vault_id = vault_id.to_string();
        prefs.delu_vault_origin = ORIGIN.into();
        prefs.delu_deleting = true;
        super::clear_dead_vault_binding(&mut prefs);
        assert!(prefs.delu_vault_id.is_empty() && prefs.delu_root.is_empty());
        assert!(prefs.delu_vault_origin.is_empty() && !prefs.delu_enabled && !prefs.delu_deleting);
        let cleared = futures::executor::block_on(super::clear_vault_state(&b.state, vault_id));
        assert!(cleared > 0, "B had sync state for the vault to clear");
        assert_eq!(
            futures::executor::block_on(b.state.get(&format!("state/{vault_id}")))
                .expect("get state"),
            None
        );
        assert!(
            b.state
                .keys_with_prefix(&format!("sealed/{vault_id}/"))
                .is_empty()
        );
        assert_eq!(
            b.read("Plan.md").as_deref(),
            Some("# Plan\n\nFirst version.\n"),
            "library files are never touched by the clear"
        );
    }

    #[test]
    fn state_prefix_trims_trailing_slash_on_both_stores() {
        // The engine's clear prefixes end in '/'; both stores must list
        // with them (M1: the web store returned nothing).
        assert_eq!(super::state_key_prefix("sealed/V/"), "sealed/V");
        assert_eq!(super::state_key_prefix("journal/V/"), "journal/V");
        assert_eq!(super::state_key_prefix("state/V"), "state/V");
        let dir = delu_doc::test_dir::test_dir("delu-prefix-test");
        let store = super::FileSyncStateStore::in_dir(dir.clone());
        futures::executor::block_on(store.put("sealed/V/blob1", b"one")).expect("put");
        futures::executor::block_on(store.put("sealed/V/blob2", b"two")).expect("put");
        assert_eq!(
            store.keys_with_prefix("sealed/V/"),
            ["sealed/V/blob1", "sealed/V/blob2"]
        );
    }

    #[test]
    fn debounce_burst_arms_one_timer_at_a_time() {
        // Typing burst: an edit every 200 ms for 60 s under a 120 s idle
        // debounce arms exactly one timer; it fires once at the deadline
        // (M2: previously one 120 s timer per tick).
        let idle = 120_000_i64;
        let mut armed_until = 0_i64;
        let mut arms = 0_u32;
        let mut fires = 0_u32;
        let mut now = 0_i64;
        while now <= 60_000 {
            if armed_until > 0 && armed_until <= now {
                fires += 1;
                armed_until = 0;
            }
            let deadline = now + idle;
            if super::debounce_arm_needed(armed_until, now, deadline) {
                arms += 1;
                armed_until = deadline;
            }
            now += 200;
        }
        assert_eq!(arms, 1, "one timer for the whole burst");
        assert_eq!(fires, 0);
        // A retry re-arm with an earlier deadline (edited below now)
        // supersedes a live later timer.
        assert!(super::debounce_arm_needed(armed_until, now, now));
        // No live timer always arms.
        assert!(super::debounce_arm_needed(0, now, now + idle));
    }

    #[test]
    fn edits_during_a_round_mark_once_at_round_end() {
        // L1: sync's own writes during a round must not mark edits (no
        // second round ~2 min later), but a real edit during the round
        // must not be lost either.
        let mut gate = super::RoundEditGate::default();
        assert!(gate.on_edit(false), "idle edit marks now");
        assert!(!gate.on_round_end());
        assert!(!gate.on_edit(true), "edit mid-round is held");
        assert!(!gate.on_edit(true));
        assert!(gate.on_round_end(), "held edit marks at round end");
        assert!(!gate.on_round_end(), "only once");
    }

    #[test]
    fn vfs_vault_guarded_writes_compare_hashes() {
        use delu_ports::Vault as _;

        let dir = delu_doc::test_dir::test_dir("delu-vfs-vault-test");
        let vault = super::VfsVault::new(dir.clone());
        let path = delu_ports::VaultPath::new("Essays/Plan.md").expect("path");
        let block_on = futures::executor::block_on::<
            std::pin::Pin<
                Box<dyn futures::Future<Output = Result<(), delu_ports::PortError>> + Send>,
            >,
        >;
        block_on(vault.write(&path, b"one")).expect("write");
        let one = delu_crypt::sha256_hex(b"one");
        block_on(vault.write_if_unchanged(&path, &one, b"two")).expect("fresh write lands");
        let stale = block_on(vault.write_if_unchanged(&path, &one, b"three"))
            .expect_err("stale write refused");
        assert!(
            matches!(stale, delu_ports::PortError::Changed(_)),
            "{stale:?}"
        );
        assert_eq!(
            futures::executor::block_on(vault.read(&path)).expect("read"),
            b"two"
        );
        let fresh = delu_ports::VaultPath::new("Fresh.md").expect("path");
        block_on(vault.write_if_unchanged(&fresh, "", b"new"))
            .expect("create guarded by empty hash");
        let other = delu_ports::VaultPath::new("Other.md").expect("path");
        assert!(
            matches!(
                block_on(vault.write_if_unchanged(&other, &one, b"x")),
                Err(delu_ports::PortError::Changed(_))
            ),
            "missing file with a hash refuses"
        );
        let two = delu_crypt::sha256_hex(b"two");
        assert!(matches!(
            block_on(vault.remove_if_unchanged(&path, &one)),
            Err(delu_ports::PortError::Changed(_))
        ));
        block_on(vault.remove_if_unchanged(&path, &two)).expect("fresh remove lands");
        block_on(vault.remove_if_unchanged(&path, &two)).expect("missing remove is ok");
        let listed = futures::executor::block_on(vault.list("")).expect("list");
        assert_eq!(listed.len(), 1, "only Fresh.md remains: {listed:?}");
    }
}

#[cfg(test)]
mod external_sync_tests {
    use super::{ExternalSync, external_sync_signals};
    use std::path::{Path, PathBuf};

    fn root(p: &str) -> PathBuf {
        PathBuf::from(p)
    }

    #[test]
    fn path_signals_fire_by_location() {
        let home = Path::new("/Users/ada");
        assert_eq!(
            external_sync_signals(
                &root("/Users/ada/Library/Mobile Documents/Notes"),
                Some(home),
                false,
                false,
                false,
                &[],
            ),
            [ExternalSync::ICloudDrive]
        );
        assert_eq!(
            external_sync_signals(
                &root("/Users/ada/Library/CloudStorage/OneDrive-ada/Notes"),
                Some(home),
                false,
                false,
                false,
                &[],
            ),
            [ExternalSync::CloudStorage]
        );
        assert_eq!(
            external_sync_signals(
                &root("/Users/ada/Dropbox/Notes"),
                Some(home),
                false,
                false,
                true,
                &[],
            ),
            [ExternalSync::Dropbox]
        );
        // No .dropbox marker: a plain folder named Dropbox proves nothing.
        assert!(
            external_sync_signals(
                &root("/Users/ada/Dropbox/Notes"),
                Some(home),
                false,
                false,
                false,
                &[],
            )
            .is_empty()
        );
        // No home (web/Android): no path signal ever fires.
        assert!(
            external_sync_signals(
                &root("/Users/ada/Library/Mobile Documents/Notes"),
                None,
                false,
                false,
                true,
                &[],
            )
            .is_empty()
        );
    }

    #[test]
    fn git_folder_and_foreign_copies_fire_delus_own_do_not() {
        let notes = root("/tmp/Notes");
        assert_eq!(
            external_sync_signals(&notes, None, false, true, false, &[]),
            [ExternalSync::GitFolder]
        );
        // Built-in git sync on: its own warning row covers the folder.
        assert!(external_sync_signals(&notes, None, true, true, false, &[]).is_empty());
        let copies = vec![
            "Plan.sync-conflict-20261204-101500-ABCDEFG.md".to_string(),
            "Plan (conflict 2026-12-04 laptop).md".to_string(),
        ];
        assert_eq!(
            external_sync_signals(&notes, None, false, false, false, &copies),
            [ExternalSync::ConflictCopies]
        );
        let own_only = vec!["Plan (conflict 2026-12-04 laptop).md".to_string()];
        assert!(
            external_sync_signals(&notes, None, false, false, false, &own_only).is_empty(),
            "Delu's own clash copy is not a second tool"
        );
    }
}
