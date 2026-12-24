//! The [`SyncStateStore`] port: Delu Sync's per-device state outside the
//! synced folder (§7.4, §7.6). Native adapter: app-data files beside
//! `delu-sync.json`; web adapter: OPFS. The engine owns the key scheme and
//! serialization; this port is a dumb byte-blob store:
//!
//! - `state/<vault_id>` — the engine's JSON state (cursor, pinned head,
//!   reconstructed snapshot map, epoch, manifest ids since the snapshot).
//! - `journal/<vault_id>` — the append-only upload journal (JSON lines).
//! - `sealed/<vault_id>/<blob_id>` — sealed envelope bytes kept for
//!   seal-once resend and manifest-graph refolds.
//! - `base/<vault_id>/<hex sha256 of path>` — last-synced file texts (the
//!   merge base), so merges run offline.
//! - `folder-mark-name` — this device's name for the mark it leaves in a
//!   synced folder.

use crate::{PortError, PortFuture};

/// Byte-blob storage for sync engine state. Keys are opaque strings chosen
/// by the engine (`state/…`, `journal/…`, `sealed/…`, `base/…`).
///
/// ```
/// use delu_ports::{PortError, PortFuture, SyncStateStore};
/// use std::collections::HashMap;
/// use std::sync::Mutex;
///
/// #[derive(Default)]
/// struct Mem(Mutex<HashMap<String, Vec<u8>>>);
///
/// impl SyncStateStore for Mem {
///     fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
///         let value = self.0.lock().unwrap().get(key).cloned();
///         Box::pin(async move { Ok(value) })
///     }
///     fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
///         self.0.lock().unwrap().insert(key.to_string(), bytes.to_vec());
///         Box::pin(async move { Ok(()) })
///     }
///     fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
///         self.0.lock().unwrap().remove(key);
///         Box::pin(async move { Ok(()) })
///     }
/// }
///
/// # let _ = futures::executor::block_on(async {
/// let store = Mem::default();
/// store.put("state/v1", b"{}").await?;
/// assert_eq!(store.get("state/v1").await?, Some(b"{}".to_vec()));
/// # Ok::<(), PortError>(())
/// # });
/// ```
pub trait SyncStateStore {
    /// Reads a blob, or `None` when the key is absent.
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>>;

    /// Stores a blob, replacing any previous value.
    ///
    /// # Errors
    /// [`PortError`] on storage failure.
    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>>;

    /// Removes a blob; deleting an absent key is not an error.
    ///
    /// # Errors
    /// [`PortError`] on storage failure.
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>>;
}
