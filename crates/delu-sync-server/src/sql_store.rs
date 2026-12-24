//! [`Store`] over a SQL database: one database per vault (Durable Object
//! SQLite on the Worker, an in-memory SQLite in native tests), tables
//! mirroring the trait one-to-one. The SQL calls sit behind the small
//! [`SqlExec`] trait so the same store runs the protocol natively over
//! SQLite and in workerd over the Durable Object storage API.
//!
//! Blob *bytes* never enter SQL on the Worker: `put_blob` stages them
//! (pending row, no sequence number, no change row — slice-5 review C2)
//! and the object flushes the staged bytes to R2 before
//! [`Store::commit_blob`] marks the blob stored and sequences it. The
//! staged bytes are also kept in a per-instance map so a native store
//! (no object store behind it) can serve `get_blob` itself; the Worker
//! never reads that map (it streams from R2 after authorisation).
//!
//! Schema is created lazily by `create_vault` only — after the handler
//! has verified the creator signature and the creation gate — so an
//! unauthenticated request to a fresh object writes nothing and creates
//! no database (C3). Rate counters live in memory (I7): the object is
//! single-instance per vault, and a fixed window that resets on
//! eviction is fine. SQL failures record [`Store::has_error`] instead of
//! masquerading as protocol answers (M1).

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use delu_crypt::{BlobId, PairingId, VaultId, content_hash};

use crate::{
    BlobState, ChangeEntry, DeviceRecord, PairingEnd, PairingRecord, PairingState, PutOutcome,
    RateClass, Store, StoreError, VaultRecord, VaultState,
};

/// One SQL value (the subset these tables use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqlValue {
    /// SQL NULL.
    Null,
    /// A 64-bit integer.
    Integer(i64),
    /// A text value.
    Text(String),
    /// A blob value.
    Blob(Vec<u8>),
}

/// A SQL execution failure. The store only records that it happened
/// (see [`Store::has_error`]); adapters do not inspect it further.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("sql execution failed")]
pub struct SqlExecError;

/// The SQL seam: one statement at a time, parameters bound (never
/// interpolated). Implementations are the Durable Object SQLite API
/// (Worker) and rusqlite (native tests).
pub trait SqlExec {
    /// Executes `query` with bound `params`. `Ok(rows)` for reads,
    /// `Ok(vec![])` for writes.
    ///
    /// # Errors
    /// [`SqlExecError`] on any SQL failure.
    fn exec(&self, query: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError>;
}

type Row = Vec<SqlValue>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(value: &str) -> SqlValue {
    SqlValue::Text(value.to_owned())
}
fn blob(value: &[u8]) -> SqlValue {
    SqlValue::Blob(value.to_vec())
}
fn int(value: i64) -> SqlValue {
    SqlValue::Integer(value)
}
fn null() -> SqlValue {
    SqlValue::Null
}

fn as_text(value: &SqlValue) -> Option<String> {
    match value {
        SqlValue::Text(s) => Some(s.clone()),
        _ => None,
    }
}
fn as_bytes(value: &SqlValue) -> Option<Vec<u8>> {
    match value {
        SqlValue::Blob(b) => Some(b.clone()),
        _ => None,
    }
}
fn as_int(value: &SqlValue) -> Option<i64> {
    match value {
        SqlValue::Integer(i) => Some(*i),
        _ => None,
    }
}
fn as_opt_bytes(value: &SqlValue) -> Option<Vec<u8>> {
    match value {
        SqlValue::Blob(b) => Some(b.clone()),
        _ => None,
    }
}
fn col(row: &Row, index: usize) -> Option<&SqlValue> {
    row.get(index)
}

/// DDL for the per-vault database, `WITHOUT ROWID` throughout (the
/// tables are keyed by their primary keys; a rowid index per table is
/// pure write overhead — slice-5 review I7). Run lazily, once per
/// database, from `create_vault` (see module docs).
const KEY_RECORDS_TABLE: &str = "CREATE TABLE IF NOT EXISTS key_records (vault_id TEXT NOT NULL, epoch INTEGER NOT NULL, record BLOB NOT NULL, PRIMARY KEY (vault_id, epoch)) WITHOUT ROWID";

const RECOVERY_KEYS_TABLE: &str = "CREATE TABLE IF NOT EXISTS recovery_keys (vault_id TEXT PRIMARY KEY, recovery_pub BLOB NOT NULL) WITHOUT ROWID";

const HELD_TABLE: &str = "CREATE TABLE IF NOT EXISTS held (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, until_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, fingerprint)) WITHOUT ROWID";

/// The root each device holds back; the key lets it have only one.
const ROOTS_TABLE: &str = "CREATE TABLE IF NOT EXISTS roots (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, blob_id TEXT NOT NULL, PRIMARY KEY (vault_id, fingerprint)) WITHOUT ROWID";

const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS vaults (vault_id TEXT PRIMARY KEY, slot BLOB NOT NULL, enrol_pub BLOB NOT NULL, state_kind TEXT NOT NULL, since_ms INTEGER) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS devices (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, ed_pub BLOB NOT NULL, x_pub BLOB NOT NULL, scope TEXT NOT NULL, PRIMARY KEY (vault_id, fingerprint)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS revoked (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, PRIMARY KEY (vault_id, fingerprint)) WITHOUT ROWID",
    KEY_RECORDS_TABLE,
    RECOVERY_KEYS_TABLE,
    HELD_TABLE,
    ROOTS_TABLE,
    "CREATE TABLE IF NOT EXISTS blobs (vault_id TEXT NOT NULL, blob_id TEXT NOT NULL, sha256 BLOB NOT NULL, size INTEGER NOT NULL, kind INTEGER NOT NULL, state TEXT NOT NULL, seq INTEGER, PRIMARY KEY (vault_id, blob_id)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS changes (vault_id TEXT NOT NULL, seq INTEGER NOT NULL, blob_id TEXT NOT NULL, size INTEGER NOT NULL, kind INTEGER NOT NULL, PRIMARY KEY (vault_id, seq)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS seq_counter (vault_id TEXT PRIMARY KEY, last_seq INTEGER NOT NULL) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS pairings (vault_id TEXT NOT NULL, pairing_id TEXT NOT NULL, expires_ms INTEGER NOT NULL, join_sealed BLOB, wrap_sealed BLOB, hello BLOB, pake_msg_a BLOB, state TEXT NOT NULL, PRIMARY KEY (vault_id, pairing_id)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS used_challenges (vault_id TEXT NOT NULL, challenge BLOB NOT NULL, expires_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, challenge)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS replay (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, nonce TEXT NOT NULL, seen_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, fingerprint, nonce)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS rate_persist (counter_key TEXT PRIMARY KEY, bucket INTEGER NOT NULL, count INTEGER NOT NULL) WITHOUT ROWID",
];

const MINUTE_MS: i64 = 60_000;

/// Blob bytes a store keeps itself, outside the database (the self-host
/// server's files). Without one, `put_blob` stages the bytes for the
/// adapter to place (the Worker's R2).
pub trait BlobFiles {
    /// Writes the bytes so that they survive a power cut, before returning.
    ///
    /// # Errors
    /// [`SqlExecError`] if they were not all written.
    fn write(&self, blob_id: &BlobId, bytes: &[u8]) -> Result<(), SqlExecError>;

    /// Reads `size` bytes back.
    ///
    /// # Errors
    /// [`SqlExecError`] if the bytes are missing or of another length.
    fn read(&self, blob_id: &BlobId, size: u64) -> Result<Vec<u8>, SqlExecError>;
}

/// Bytes staged by `put_blob` in this request, awaiting the adapter's
/// external flush + [`Store::commit_blob`] (Worker: one blob per PUT).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedBlob {
    /// The blob being stored.
    pub blob_id: BlobId,
    /// Envelope bytes (the hash below is over exactly these).
    pub bytes: Vec<u8>,
    /// Raw SHA-256 of `bytes` — the hash the object places in R2's
    /// `sha256` put option (it guards the object→R2 hop; the client's
    /// bytes are covered by the request signature, M3).
    pub sha256: [u8; 32],
    /// Envelope kind byte.
    pub kind: u8,
}
/// Shared per-vault counters, owned by the Durable Object (one
/// instance per vault) and lent to each request's store, so windows
/// survive across requests (N1). Past a quarter of a limit the count
/// is also persisted lazily to SQL (at most every ~10% of the limit
/// after that) and reloaded on wake, so hibernation cannot reset an
/// abusive window to zero (V2); below a quarter a reset loses at
/// most that much, which the protocol records honestly (§7.5).
#[derive(Clone, Default)]
pub struct SharedCounters {
    /// `(class, minute bucket) -> count`.
    pub rate: Arc<Mutex<HashMap<(RateClass, i64), u32>>>,
    /// `(pairing id, minute bucket) -> count`.
    pub pairing_polls: Arc<Mutex<HashMap<(PairingId, i64), u32>>>,
    loaded: Arc<Mutex<std::collections::HashSet<String>>>,
}

impl SharedCounters {
    /// Empty counters (a fresh window for every key).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// [`Store`] over any [`SqlExec`], plus the per-request staging maps.
pub struct SqlStore<E: SqlExec> {
    exec: E,
    schema_ready: Cell<bool>,
    error: Cell<bool>,
    staged: Vec<StagedBlob>,
    /// Blobs whose rows this request dropped: their bytes are to go too.
    dropped: Vec<BlobId>,
    local_bytes: HashMap<BlobId, Vec<u8>>,
    purge_requested: Cell<bool>,
    defer_purge: bool,
    counters: SharedCounters,
    files: Option<Box<dyn BlobFiles>>,
}

impl<E: SqlExec> SqlStore<E> {
    /// Opens the store. Probes whether the schema exists and writes nothing
    /// for a new store (schema creation waits for `create_vault`); a store
    /// made before key records gets the tables added since.
    #[must_use]
    pub fn new(exec: E) -> Self {
        let ready = exec
            .exec(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'vaults'",
                &[],
            )
            .is_ok_and(|rows| !rows.is_empty());
        let error = if ready {
            [
                KEY_RECORDS_TABLE,
                RECOVERY_KEYS_TABLE,
                HELD_TABLE,
                ROOTS_TABLE,
            ]
            .iter()
            .any(|table| exec.exec(table, &[]).is_err())
        } else {
            exec.exec("SELECT name FROM sqlite_master LIMIT 0", &[])
                .is_err()
        };
        Self {
            exec,
            schema_ready: Cell::new(ready),
            error: Cell::new(error),
            staged: Vec::new(),
            dropped: Vec::new(),
            local_bytes: HashMap::new(),
            purge_requested: Cell::new(false),
            defer_purge: false,
            counters: SharedCounters::new(),
            files: None,
        }
    }

    /// Keeps blob bytes in `files`: `put_blob` writes them there and the
    /// handler commits at once, with no external flush.
    #[must_use]
    pub fn with_blob_files(mut self, files: Box<dyn BlobFiles>) -> Self {
        self.files = Some(files);
        self
    }

    /// Opens the store over shared counters owned by the caller (the
    /// Durable Object), so per-vault windows persist across requests
    /// (N1) and are reloaded from SQL after hibernation (V2).
    #[must_use]
    pub fn with_shared_counters(exec: E, counters: SharedCounters) -> Self {
        let mut store = Self::new(exec);
        store.counters = counters;
        store
    }
    /// Stored count for one counter in `bucket`, loaded once per
    /// instance (V2 wake-up): 0 when already loaded or nothing stored.
    fn stored_count(&self, key: &str, bucket: i64) -> u32 {
        if !self.schema_ready.get() {
            return 0;
        }
        self.ensure_persist_table();
        // Prune wake-up bookkeeping from older windows (R4).
        lock(&self.counters.loaded).retain(|loaded| match loaded.rsplit_once('@') {
            Some((_, b)) => b.parse::<i64>().map_or(true, |b| b + 1 >= bucket),
            None => true,
        });
        let loaded_key = format!("{key}@{bucket}");
        if !lock(&self.counters.loaded).insert(loaded_key) {
            return 0;
        }
        match self.one(
            "SELECT bucket, count FROM rate_persist WHERE counter_key = ?",
            vec![text(key)],
        ) {
            Some(row) if row.first().and_then(as_int) == Some(bucket) => {
                u32::try_from(row.get(1).and_then(as_int).unwrap_or(0)).unwrap_or(u32::MAX)
            }
            _ => 0,
        }
    }

    /// Lazily persists a counter from a quarter of its limit on,
    /// then at most every 10% of the limit (V2/R2): a handful of
    /// rows per abusive window, zero for normal use.
    fn persist_count(&self, key: &str, bucket: i64, before: u32, count: u32, limit: u32) {
        if !self.schema_ready.get() || limit == 0 {
            return;
        }
        let threshold = (limit / 4).max(1);
        if count < threshold {
            return;
        }
        // A count of bytes jumps, so what matters is that a step was passed.
        let step = (limit / 10).max(1);
        if before >= threshold && (before - threshold) / step == (count - threshold) / step {
            return;
        }
        let _ = self.run(
            "INSERT INTO rate_persist (counter_key, bucket, count) VALUES (?, ?, ?) \
             ON CONFLICT(counter_key) DO UPDATE SET bucket = excluded.bucket, count = excluded.count",
            vec![text(key), int(bucket), int(i64::from(count))],
        );
    }
    /// Creates the persistence table on pre-existing databases that
    /// predate it (R4 upgrade path), once per instance lifetime.
    fn ensure_persist_table(&self) {
        if !self.schema_ready.get() {
            return;
        }
        if lock(&self.counters.loaded).insert("schema:rate_persist".to_owned()) {
            let _ = self.run(
                "CREATE TABLE IF NOT EXISTS rate_persist (counter_key TEXT PRIMARY KEY, bucket INTEGER NOT NULL, count INTEGER NOT NULL) WITHOUT ROWID",
                Vec::new(),
            );
        }
    }

    /// Persisted bad-signature count for one source in `bucket`
    /// (V1 across hibernation, R4): 0 when never persisted.
    #[must_use]
    pub fn bad_sig_count(&self, source: &str, bucket: i64) -> u32 {
        self.stored_count(&format!("bad:{source}"), bucket)
    }

    /// Records a bad-signature count under the same lazy policy as
    /// the rate windows (V2/R2): nothing written below a quarter of
    /// the per-source limit, then every ~10%.
    pub fn record_bad_sig(&self, source: &str, bucket: i64, count: u32) {
        self.ensure_persist_table();
        self.persist_count(
            &format!("bad:{source}"),
            bucket,
            count.saturating_sub(1),
            count,
            crate::adapter_support::BAD_SIG_PER_SOURCE_PER_MIN,
        );
    }
    /// Defers `purge_vault` row deletions (records the request instead)
    /// until the adapter has removed the vault's external bytes (I1).
    pub fn set_defer_purge(&mut self, defer: bool) {
        self.defer_purge = defer;
    }

    /// Performs a deferred purge now (adapter: after R2 cleanup).
    pub fn purge_now(&mut self, vault_id: &VaultId) {
        self.defer_purge = false;
        self.purge_vault(vault_id);
    }

    /// Bytes staged by this request's `put_blob`, awaiting flush.
    #[must_use]
    pub fn staged(&self) -> &[StagedBlob] {
        &self.staged
    }

    /// Drains the staged bytes (the Worker flushes them to R2, then
    /// commits; a failed flush leaves the pending row for a retry).
    pub fn take_staged(&mut self) -> Vec<StagedBlob> {
        std::mem::take(&mut self.staged)
    }

    /// The blobs whose rows this request dropped. The adapter deletes their
    /// bytes once the request's writes are kept, never before.
    pub fn take_dropped(&mut self) -> Vec<BlobId> {
        std::mem::take(&mut self.dropped)
    }

    // Reason: call sites build a fresh param vec per statement; taking
    // it by value keeps them one-liners.
    #[allow(clippy::needless_pass_by_value)]
    fn run(&self, query: &str, params: Vec<SqlValue>) -> Result<Vec<Row>, StoreError> {
        if let Ok(rows) = self.exec.exec(query, &params) {
            Ok(rows)
        } else {
            self.error.set(true);
            Err(StoreError::VaultNotFound)
        }
    }

    fn one(&self, query: &str, params: Vec<SqlValue>) -> Option<Row> {
        self.run(query, params).ok().and_then(|mut rows| {
            if rows.is_empty() {
                None
            } else {
                Some(rows.remove(0))
            }
        })
    }

    fn ensure_schema(&self) -> Result<(), StoreError> {
        if self.schema_ready.get() {
            return Ok(());
        }
        for statement in SCHEMA {
            self.run(statement, Vec::new())?;
        }
        self.schema_ready.set(true);
        Ok(())
    }

    fn vault_exists(&self, vault_id: &VaultId) -> bool {
        if !self.schema_ready.get() {
            return false;
        }
        self.one(
            "SELECT vault_id FROM vaults WHERE vault_id = ?",
            vec![text(&vault_id.to_string())],
        )
        .is_some()
    }

    /// Deletes one blob's row unless it is in the feed, and notes its bytes.
    fn drop_unsent_blob(&mut self, vault: &str, blob_id: BlobId) -> Result<(), StoreError> {
        self.run(
            "DELETE FROM blobs WHERE vault_id = ? AND blob_id = ? AND state != 'stored'",
            vec![text(vault), text(&blob_id.to_string())],
        )?;
        self.staged.retain(|staged| staged.blob_id != blob_id);
        self.local_bytes.remove(&blob_id);
        self.dropped.push(blob_id);
        Ok(())
    }

    /// Whether a blob is held back with all its bytes.
    fn is_placed(&self, vault_id: &VaultId, blob_id: &BlobId) -> bool {
        self.one(
            "SELECT blob_id FROM blobs WHERE vault_id = ? AND blob_id = ? AND state = 'held'",
            vec![text(&vault_id.to_string()), text(&blob_id.to_string())],
        )
        .is_some()
    }

    /// Native serving: staged bytes stay with this instance.
    fn keep_staged(&mut self, blob_id: &BlobId) {
        if let Some(pos) = self.staged.iter().position(|s| s.blob_id == *blob_id) {
            let staged = self.staged.remove(pos);
            self.local_bytes.insert(*blob_id, staged.bytes);
        }
    }

    fn stage(&mut self, blob_id: BlobId, bytes: Vec<u8>, sha256: [u8; 32], kind: u8) {
        if let Some(files) = &self.files {
            if files.write(&blob_id, &bytes).is_err() {
                self.error.set(true);
            }
            return;
        }
        self.staged.retain(|s| s.blob_id != blob_id);
        self.staged.push(StagedBlob {
            blob_id,
            bytes,
            sha256,
            kind,
        });
    }
}

fn vault_from_row(row: &Row) -> Option<VaultRecord> {
    let vault_id: VaultId = as_text(col(row, 0)?)?.parse().ok()?;
    let slot = as_bytes(col(row, 1)?)?;
    let enrol_raw = as_bytes(col(row, 2)?)?;
    let mut enrol_pub = [0u8; 32];
    enrol_pub.copy_from_slice(enrol_raw.get(..32)?);
    let state = match as_text(col(row, 3)?)?.as_str() {
        "deleting" => VaultState::Deleting {
            since_ms: as_int(col(row, 4)?)?,
        },
        _ => VaultState::Active,
    };
    let recovery_pub = col(row, 5)
        .and_then(as_opt_bytes)
        .and_then(|bytes| <[u8; 32]>::try_from(bytes.as_slice()).ok());
    Some(VaultRecord {
        vault_id,
        slot,
        enrol_pub,
        recovery_pub,
        state,
    })
}

fn device_from_row(row: &Row) -> Option<DeviceRecord> {
    let fp_raw = as_bytes(col(row, 0)?)?;
    let ed_raw = as_bytes(col(row, 1)?)?;
    let x_raw = as_bytes(col(row, 2)?)?;
    let mut fingerprint = [0u8; 16];
    let mut ed_pub = [0u8; 32];
    let mut x25519_pub = [0u8; 32];
    fingerprint.copy_from_slice(fp_raw.get(..16)?);
    ed_pub.copy_from_slice(ed_raw.get(..32)?);
    x25519_pub.copy_from_slice(x_raw.get(..32)?);
    Some(DeviceRecord {
        fingerprint,
        ed_pub,
        x25519_pub,
        scope: as_text(col(row, 3)?)?,
    })
}

impl<E: SqlExec> Store for SqlStore<E> {
    fn vault(&self, vault_id: &VaultId) -> Option<VaultRecord> {
        if !self.schema_ready.get() {
            return None;
        }
        self.one(
            "SELECT v.vault_id, v.slot, v.enrol_pub, v.state_kind, v.since_ms, r.recovery_pub FROM vaults v LEFT JOIN recovery_keys r ON r.vault_id = v.vault_id WHERE v.vault_id = ?",
            vec![text(&vault_id.to_string())],
        )
        .and_then(|row| vault_from_row(&row))
    }

    fn create_vault(&mut self, record: VaultRecord) -> Result<(), StoreError> {
        self.ensure_schema()?;
        if self.vault_exists(&record.vault_id) {
            return Err(StoreError::VaultExists);
        }
        let (kind, since) = match record.state {
            VaultState::Active => ("active", null()),
            VaultState::Deleting { since_ms } => ("deleting", int(since_ms)),
        };
        self.run(
            "INSERT INTO vaults (vault_id, slot, enrol_pub, state_kind, since_ms) VALUES (?, ?, ?, ?, ?)",
            vec![
                text(&record.vault_id.to_string()),
                blob(&record.slot),
                blob(&record.enrol_pub),
                text(kind),
                since,
            ],
        )?;
        if let Some(recovery_pub) = &record.recovery_pub {
            self.run(
                "INSERT INTO recovery_keys (vault_id, recovery_pub) VALUES (?, ?)",
                vec![text(&record.vault_id.to_string()), blob(recovery_pub)],
            )?;
        }
        self.run(
            "INSERT OR IGNORE INTO seq_counter (vault_id, last_seq) VALUES (?, 0)",
            vec![text(&record.vault_id.to_string())],
        )?;
        Ok(())
    }

    fn set_vault_state(&mut self, vault_id: &VaultId, state: VaultState) -> Result<(), StoreError> {
        if !self.vault_exists(vault_id) {
            return Err(StoreError::VaultNotFound);
        }
        let (kind, since) = match state {
            VaultState::Active => ("active", null()),
            VaultState::Deleting { since_ms } => ("deleting", int(since_ms)),
        };
        self.run(
            "UPDATE vaults SET state_kind = ?, since_ms = ? WHERE vault_id = ?",
            vec![text(kind), since, text(&vault_id.to_string())],
        )?;
        Ok(())
    }

    fn purge_vault(&mut self, vault_id: &VaultId) {
        if self.defer_purge {
            self.purge_requested.set(true);
            return;
        }
        if !self.schema_ready.get() {
            return;
        }
        let vault = vault_id.to_string();
        for table in [
            "vaults",
            "recovery_keys",
            "devices",
            "revoked",
            "key_records",
            "held",
            "roots",
            "blobs",
            "changes",
            "seq_counter",
            "pairings",
            "used_challenges",
            "replay",
        ] {
            let query = format!("DELETE FROM {table} WHERE vault_id = ?");
            let _ = self.run(&query, vec![text(&vault)]);
        }
        self.staged.clear();
        self.local_bytes.clear();
        let _ = self.run("DELETE FROM rate_persist", Vec::new());
        lock(&self.counters.rate).clear();
        lock(&self.counters.pairing_polls).clear();
        lock(&self.counters.loaded).clear();
    }

    fn device(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<DeviceRecord> {
        if !self.schema_ready.get() {
            return None;
        }
        self.one(
            "SELECT fingerprint, ed_pub, x_pub, scope FROM devices WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault_id.to_string()), blob(fingerprint)],
        )
        .and_then(|row| device_from_row(&row))
    }

    fn devices(&self, vault_id: &VaultId) -> Vec<DeviceRecord> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT fingerprint, ed_pub, x_pub, scope FROM devices WHERE vault_id = ? ORDER BY fingerprint",
            vec![text(&vault_id.to_string())],
        )
        .unwrap_or_default()
        .iter()
        .filter_map(device_from_row)
        .collect()
    }

    fn add_device(&mut self, vault_id: &VaultId, record: DeviceRecord) -> Result<(), StoreError> {
        if !self.vault_exists(vault_id) {
            return Err(StoreError::VaultNotFound);
        }
        if self.device(vault_id, &record.fingerprint).is_some() {
            return Err(StoreError::DeviceExists);
        }
        if self.is_revoked(vault_id, &record.fingerprint) {
            return Err(StoreError::DeviceRemoved);
        }
        let vault = vault_id.to_string();
        self.run(
            "INSERT INTO devices (vault_id, fingerprint, ed_pub, x_pub, scope) VALUES (?, ?, ?, ?, ?)",
            vec![
                text(&vault),
                blob(&record.fingerprint),
                blob(&record.ed_pub),
                blob(&record.x25519_pub),
                text(&record.scope),
            ],
        )?;
        Ok(())
    }

    fn remove_device(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
    ) -> Result<(), StoreError> {
        let vault = vault_id.to_string();
        self.run(
            "DELETE FROM devices WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault), blob(fingerprint)],
        )?;
        self.run(
            "INSERT OR IGNORE INTO revoked (vault_id, fingerprint) VALUES (?, ?)",
            vec![text(&vault), blob(fingerprint)],
        )?;
        Ok(())
    }

    fn is_revoked(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> bool {
        if !self.schema_ready.get() {
            return false;
        }
        self.one(
            "SELECT fingerprint FROM revoked WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault_id.to_string()), blob(fingerprint)],
        )
        .is_some()
    }

    fn epoch(&self, vault_id: &VaultId) -> u16 {
        if !self.schema_ready.get() {
            return 1;
        }
        self.one(
            "SELECT MAX(epoch) FROM key_records WHERE vault_id = ?",
            vec![text(&vault_id.to_string())],
        )
        .and_then(|row| row.first().and_then(as_int))
        .and_then(|epoch| u16::try_from(epoch).ok())
        .unwrap_or(1)
    }

    fn key_records(&self, vault_id: &VaultId, since: u16) -> Vec<(u16, Vec<u8>)> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT epoch, record FROM key_records WHERE vault_id = ? AND epoch > ? ORDER BY epoch",
            vec![text(&vault_id.to_string()), int(i64::from(since))],
        )
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            let epoch = u16::try_from(row.first().and_then(as_int)?).ok()?;
            Some((epoch, row.get(1).and_then(as_bytes)?.clone()))
        })
        .collect()
    }

    fn add_key_record(
        &mut self,
        vault_id: &VaultId,
        epoch: u16,
        record: Vec<u8>,
    ) -> Result<(), StoreError> {
        if !self.vault_exists(vault_id) {
            return Err(StoreError::VaultNotFound);
        }
        if self.epoch(vault_id).checked_add(1) != Some(epoch) {
            return Err(StoreError::EpochTaken);
        }
        self.run(
            "INSERT INTO key_records (vault_id, epoch, record) VALUES (?, ?, ?)",
            vec![
                text(&vault_id.to_string()),
                int(i64::from(epoch)),
                blob(&record),
            ],
        )?;
        Ok(())
    }

    fn latest_manifest(&self, vault_id: &VaultId) -> u64 {
        if !self.schema_ready.get() {
            return 0;
        }
        self.one(
            "SELECT MAX(seq) FROM changes WHERE vault_id = ? AND kind IN (2, 3, 5)",
            vec![text(&vault_id.to_string())],
        )
        .and_then(|row| row.first().and_then(as_int))
        .and_then(|seq| u64::try_from(seq).ok())
        .unwrap_or(0)
    }

    fn hold_device(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        until_ms: i64,
    ) -> Result<(), StoreError> {
        self.run(
            "INSERT INTO held (vault_id, fingerprint, until_ms) VALUES (?, ?, ?) \
             ON CONFLICT(vault_id, fingerprint) DO UPDATE SET until_ms = excluded.until_ms",
            vec![
                text(&vault_id.to_string()),
                blob(fingerprint),
                int(until_ms),
            ],
        )?;
        Ok(())
    }

    fn held_until(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<i64> {
        if !self.schema_ready.get() {
            return None;
        }
        self.one(
            "SELECT until_ms FROM held WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault_id.to_string()), blob(fingerprint)],
        )
        .and_then(|row| row.first().and_then(as_int))
    }

    fn drop_unsent_manifests(&mut self, vault_id: &VaultId) -> Result<(), StoreError> {
        let vault = vault_id.to_string();
        let unsent = self.run(
            "SELECT blob_id FROM blobs WHERE vault_id = ? AND state != 'stored' AND kind IN (2, 3, 5)",
            vec![text(&vault)],
        )?;
        for row in &unsent {
            if let Some(blob_id) = col(row, 0).and_then(as_text).and_then(|id| id.parse().ok()) {
                self.drop_unsent_blob(&vault, blob_id)?;
            }
        }
        self.run("DELETE FROM roots WHERE vault_id = ?", vec![text(&vault)])?;
        Ok(())
    }

    fn hold_root(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        blob_id: BlobId,
    ) -> Result<(), StoreError> {
        let vault = vault_id.to_string();
        let before: Option<BlobId> = self
            .one(
                "SELECT blob_id FROM roots WHERE vault_id = ? AND fingerprint = ?",
                vec![text(&vault), blob(fingerprint)],
            )
            .and_then(|row| as_text(col(&row, 0)?)?.parse().ok());
        self.run(
            "INSERT INTO roots (vault_id, fingerprint, blob_id) VALUES (?, ?, ?) \
             ON CONFLICT(vault_id, fingerprint) DO UPDATE SET blob_id = excluded.blob_id",
            vec![text(&vault), blob(fingerprint), text(&blob_id.to_string())],
        )?;
        if let Some(before) = before.filter(|before| *before != blob_id) {
            self.drop_unsent_blob(&vault, before)?;
        }
        Ok(())
    }

    fn held_root(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<BlobId> {
        if !self.schema_ready.get() {
            return None;
        }
        let blob_id: BlobId = self
            .one(
                "SELECT blob_id FROM roots WHERE vault_id = ? AND fingerprint = ?",
                vec![text(&vault_id.to_string()), blob(fingerprint)],
            )
            .and_then(|row| as_text(col(&row, 0)?)?.parse().ok())?;
        self.is_placed(vault_id, &blob_id).then_some(blob_id)
    }

    fn release_root(&mut self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<u64> {
        let blob_id = self.held_root(vault_id, fingerprint)?;
        self.run(
            "DELETE FROM roots WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault_id.to_string()), blob(fingerprint)],
        )
        .ok()?;
        self.commit_blob(vault_id, &blob_id)
    }

    fn put_blob(
        &mut self,
        vault_id: &VaultId,
        blob_id: BlobId,
        bytes: Vec<u8>,
        kind_byte: u8,
    ) -> PutOutcome {
        if !self.vault_exists(vault_id) {
            return PutOutcome::VaultNotFound;
        }
        let hash = content_hash(&bytes).as_bytes();
        match self.blob_state(vault_id, &blob_id) {
            Some(BlobState::Stored { seq, sha256, .. }) => {
                return if sha256 == hash {
                    PutOutcome::ExistsSame { seq }
                } else {
                    PutOutcome::Conflict
                };
            }
            Some(BlobState::Pending { sha256, .. }) => {
                if sha256 != hash {
                    return PutOutcome::Conflict;
                }
                // A held root's bytes are not written over: a request that
                // then failed would take them with it.
                if !self.is_placed(vault_id, &blob_id) {
                    self.stage(blob_id, bytes, hash, kind_byte);
                }
                return PutOutcome::ExistsPending;
            }
            None => {}
        }
        let vault = vault_id.to_string();
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let inserted = self.run(
            "INSERT INTO blobs (vault_id, blob_id, sha256, size, kind, state, seq) VALUES (?, ?, ?, ?, ?, 'pending', NULL)",
            vec![
                text(&vault),
                text(&blob_id.to_string()),
                blob(&hash),
                int(size),
                int(i64::from(kind_byte)),
            ],
        );
        match inserted {
            Ok(_) => {
                self.stage(blob_id, bytes, hash, kind_byte);
                PutOutcome::CreatedPending
            }
            // Error recorded in has_error(); the adapter rolls back and
            // answers 500 — never a 409 for a storage fault (M1).
            Err(_) => PutOutcome::Conflict,
        }
    }

    fn blob_state(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<BlobState> {
        if !self.schema_ready.get() {
            return None;
        }
        let row = self.one(
            "SELECT sha256, size, kind, state, seq FROM blobs WHERE vault_id = ? AND blob_id = ?",
            vec![text(&vault_id.to_string()), text(&blob_id.to_string())],
        )?;
        let mut sha256 = [0u8; 32];
        sha256.copy_from_slice(as_bytes(col(&row, 0)?)?.get(..32)?);
        let size = u64::try_from(as_int(col(&row, 1)?)?).unwrap_or(u64::MAX);
        let kind = u8::try_from(as_int(col(&row, 2)?)?).unwrap_or(0);
        match as_text(col(&row, 3)?)?.as_str() {
            "stored" => Some(BlobState::Stored {
                seq: u64::try_from(as_int(col(&row, 4)?)?).unwrap_or(0),
                sha256,
                size,
                kind,
            }),
            _ => Some(BlobState::Pending { sha256, size, kind }),
        }
    }

    fn commit_blob(&mut self, vault_id: &VaultId, blob_id: &BlobId) -> Option<u64> {
        match self.blob_state(vault_id, blob_id) {
            None => None,
            Some(BlobState::Stored { seq, .. }) => Some(seq),
            Some(BlobState::Pending { size, kind, .. }) => {
                let vault = vault_id.to_string();
                let root = self
                    .one(
                        "SELECT blob_id FROM roots WHERE vault_id = ? AND blob_id = ?",
                        vec![text(&vault), text(&blob_id.to_string())],
                    )
                    .is_some();
                if root {
                    self.run(
                        "UPDATE blobs SET state = 'held' WHERE vault_id = ? AND blob_id = ?",
                        vec![text(&vault), text(&blob_id.to_string())],
                    )
                    .ok()?;
                    self.keep_staged(blob_id);
                    return Some(0);
                }
                let prior = self
                    .one(
                        "SELECT last_seq FROM seq_counter WHERE vault_id = ?",
                        vec![text(&vault)],
                    )
                    .and_then(|row| as_int(col(&row, 0)?))
                    .unwrap_or(0);
                let seq = prior + 1;
                self.run(
                    "UPDATE blobs SET state = 'stored', seq = ? WHERE vault_id = ? AND blob_id = ?",
                    vec![int(seq), text(&vault), text(&blob_id.to_string())],
                )
                .ok()?;
                self.run(
                    "INSERT INTO changes (vault_id, seq, blob_id, size, kind) VALUES (?, ?, ?, ?, ?)",
                    vec![
                        text(&vault),
                        int(seq),
                        text(&blob_id.to_string()),
                        int(i64::try_from(size).unwrap_or(i64::MAX)),
                        int(i64::from(kind)),
                    ],
                )
                .ok()?;
                self.run(
                    "UPDATE seq_counter SET last_seq = ? WHERE vault_id = ?",
                    vec![int(seq), text(&vault)],
                )
                .ok()?;
                self.keep_staged(blob_id);
                Some(u64::try_from(seq).unwrap_or(0))
            }
        }
    }

    fn needs_external_flush(&self) -> bool {
        self.files.is_none()
    }

    fn has_error(&self) -> bool {
        self.error.get()
    }

    fn purge_requested(&self) -> bool {
        self.purge_requested.get()
    }

    fn get_blob(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<Vec<u8>> {
        let Some(files) = &self.files else {
            // Empty on the Worker, so it asks nothing more there.
            let bytes = self.local_bytes.get(blob_id)?;
            let stored = matches!(
                self.blob_state(vault_id, blob_id),
                Some(BlobState::Stored { .. })
            );
            return stored.then(|| bytes.clone());
        };
        let Some(BlobState::Stored { size, .. }) = self.blob_state(vault_id, blob_id) else {
            return None;
        };
        // A stored row whose bytes are gone is a fault, never "not found".
        files
            .read(blob_id, size)
            .map_err(|_| self.error.set(true))
            .ok()
    }

    fn changes(&self, vault_id: &VaultId, since: u64, limit: usize) -> (Vec<ChangeEntry>, bool) {
        if !self.schema_ready.get() {
            return (Vec::new(), false);
        }
        // limit+1 rows: has_more without counting the feed (I7).
        let ask = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let Ok(rows) = self.run(
            "SELECT seq, blob_id, size, kind FROM changes WHERE vault_id = ? AND seq > ? ORDER BY seq LIMIT ?",
            vec![
                text(&vault_id.to_string()),
                int(i64::try_from(since).unwrap_or(i64::MAX)),
                int(ask),
            ],
        ) else {
            return (Vec::new(), false);
        };
        let mut page: Vec<ChangeEntry> = rows
            .iter()
            .filter_map(|row| {
                Some(ChangeEntry {
                    seq: u64::try_from(as_int(col(row, 0)?)?).ok()?,
                    blob_id: as_text(col(row, 1)?)?.parse().ok()?,
                    size: u64::try_from(as_int(col(row, 2)?)?).ok()?,
                    kind: u8::try_from(as_int(col(row, 3)?)?).ok()?,
                })
            })
            .collect();
        let has_more = page.len() > limit;
        page.truncate(limit);
        (page, has_more)
    }

    fn pairing(&self, vault_id: &VaultId, pairing_id: &PairingId) -> Option<PairingRecord> {
        if !self.schema_ready.get() {
            return None;
        }
        let row = self.one(
            "SELECT expires_ms, join_sealed, wrap_sealed, hello, pake_msg_a, state FROM pairings WHERE vault_id = ? AND pairing_id = ?",
            vec![text(&vault_id.to_string()), text(&pairing_id.to_string())],
        )?;
        pairing_from_row(*vault_id, *pairing_id, &row)
    }

    fn put_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError> {
        if !self.vault_exists(&record.vault_id) {
            return Err(StoreError::VaultNotFound);
        }
        if self.pairing(&record.vault_id, &record.pairing_id).is_some() {
            return Err(StoreError::PairingExists);
        }
        self.write_pairing(&record)
    }

    fn update_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError> {
        if self.pairing(&record.vault_id, &record.pairing_id).is_none() {
            return Err(StoreError::PairingNotFound);
        }
        self.write_pairing(&record)
    }

    fn delete_pairing(&mut self, vault_id: &VaultId, pairing_id: &PairingId) {
        if self.schema_ready.get() {
            let _ = self.run(
                "DELETE FROM pairings WHERE vault_id = ? AND pairing_id = ?",
                vec![text(&vault_id.to_string()), text(&pairing_id.to_string())],
            );
            // The poll counter row must not outlive the pairing (R4).
            let _ = self.run(
                "DELETE FROM rate_persist WHERE counter_key = ?",
                vec![text(&format!("pair:{pairing_id}"))],
            );
        }
        lock(&self.counters.pairing_polls).retain(|(id, _), _| id != pairing_id);
        let prefix = format!("pair:{pairing_id}@");
        lock(&self.counters.loaded).retain(|key| !key.starts_with(&prefix));
    }
    fn prune_expired_pairings(&mut self, vault_id: &VaultId, now_ms: i64) -> usize {
        if !self.schema_ready.get() {
            return 0;
        }
        // Collect the expired ids first, then delete each through
        // delete_pairing so poll counters die with their session.
        let rows = self
            .run(
                "SELECT pairing_id FROM pairings WHERE vault_id = ? AND expires_ms < ?",
                vec![text(&vault_id.to_string()), int(now_ms)],
            )
            .unwrap_or_default();
        let mut removed = 0;
        for row in &rows {
            let Some(id_text) = row.first().and_then(as_text) else {
                continue;
            };
            let Ok(pairing_id) = id_text.parse::<PairingId>() else {
                continue;
            };
            self.delete_pairing(vault_id, &pairing_id);
            removed += 1;
        }
        removed
    }

    fn open_pairing_count(&self, vault_id: &VaultId, now_ms: i64) -> usize {
        if !self.schema_ready.get() {
            return 0;
        }
        let count = self.one(
            "SELECT COUNT(*) FROM pairings WHERE vault_id = ? AND expires_ms >= ?",
            vec![text(&vault_id.to_string()), int(now_ms)],
        );
        let value = count
            .as_ref()
            .and_then(|row| row.first())
            .and_then(as_int)
            .unwrap_or(0);
        usize::try_from(value).unwrap_or(0)
    }

    fn record_used_challenge(
        &mut self,
        vault_id: &VaultId,
        challenge: &[u8; 32],
        expires_at_ms: i64,
        now_ms: i64,
    ) -> bool {
        if !self.schema_ready.get() {
            self.error.set(true);
            return false;
        }
        let vault = vault_id.to_string();
        let _ = self.run(
            "DELETE FROM used_challenges WHERE expires_ms < ?",
            vec![int(now_ms)],
        );
        if self
            .one(
                "SELECT challenge FROM used_challenges WHERE vault_id = ? AND challenge = ?",
                vec![text(&vault), blob(challenge)],
            )
            .is_some()
        {
            return false;
        }
        self.run(
            "INSERT INTO used_challenges (vault_id, challenge, expires_ms) VALUES (?, ?, ?)",
            vec![text(&vault), blob(challenge), int(expires_at_ms)],
        )
        .is_ok()
    }

    fn pairing_poll_allow(
        &mut self,
        vault_id: &VaultId,
        pairing_id: &PairingId,
        now_ms: i64,
        limit: u32,
    ) -> bool {
        let _ = vault_id;
        if limit == 0 {
            return false;
        }
        let bucket = now_ms.div_euclid(MINUTE_MS);
        let key = format!("pair:{pairing_id}");
        let stored = self.stored_count(&key, bucket);
        let current = {
            let mut polls = lock(&self.counters.pairing_polls);
            polls.retain(|(_, b), _| *b + 1 >= bucket);
            let count = polls.entry((*pairing_id, bucket)).or_insert(0);
            *count = (*count).max(stored);
            if *count >= limit {
                return false;
            }
            *count += 1;
            *count
        };
        self.persist_count(&key, bucket, current.saturating_sub(1), current, limit);
        true
    }
    fn replay_seen(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        nonce_text: &str,
        now_ms: i64,
    ) -> bool {
        if !self.schema_ready.get() {
            self.error.set(true);
            return false;
        }
        let vault = vault_id.to_string();
        let _ = self.run(
            "DELETE FROM replay WHERE vault_id = ? AND fingerprint = ? AND seen_ms < ?",
            vec![
                text(&vault),
                blob(fingerprint),
                int(now_ms.saturating_sub(crate::store::REPLAY_RETENTION_MS)),
            ],
        );
        self.one(
            "SELECT nonce FROM replay WHERE vault_id = ? AND fingerprint = ? AND nonce = ?",
            vec![text(&vault), blob(fingerprint), text(nonce_text)],
        )
        .is_some()
    }

    fn record_replay(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        nonce_text: String,
        now_ms: i64,
    ) {
        if !self.schema_ready.get() {
            self.error.set(true);
            return;
        }
        let vault = vault_id.to_string();
        let _ = self.run(
            "DELETE FROM replay WHERE vault_id = ? AND fingerprint = ? AND seen_ms < ?",
            vec![
                text(&vault),
                blob(fingerprint),
                int(now_ms.saturating_sub(crate::store::REPLAY_RETENTION_MS)),
            ],
        );
        let _ = self.run(
            "INSERT OR IGNORE INTO replay (vault_id, fingerprint, nonce, seen_ms) VALUES (?, ?, ?, ?)",
            vec![text(&vault), blob(fingerprint), text(&nonce_text), int(now_ms)],
        );
    }

    fn rate_allow(
        &mut self,
        vault_id: &VaultId,
        class: RateClass,
        now_ms: i64,
        cost: u32,
        limit: u32,
    ) -> bool {
        let _ = vault_id;
        if limit == 0 {
            return false;
        }
        let bucket = now_ms.div_euclid(MINUTE_MS);
        let key = match class {
            RateClass::Put => "put",
            RateClass::GetBlob => "get_blob",
            RateClass::GetBytes => "get_bytes",
            RateClass::Changes => "changes",
            RateClass::Pairing => "pairing",
        };
        let stored = self.stored_count(key, bucket);
        let (before, current) = {
            let mut rate = lock(&self.counters.rate);
            rate.retain(|(_, b), _| *b + 1 >= bucket);
            let count = rate.entry((class, bucket)).or_insert(0);
            *count = (*count).max(stored);
            if *count >= limit {
                return false;
            }
            let before = *count;
            *count = count.saturating_add(cost);
            (before, *count)
        };
        self.persist_count(key, bucket, before, current, limit);
        true
    }
}

fn pairing_from_row(vault_id: VaultId, pairing_id: PairingId, row: &Row) -> Option<PairingRecord> {
    let state = match as_text(col(row, 5)?)?.as_str() {
        "pake_started" => PairingState::PakeStarted,
        "joined" => PairingState::Joined,
        "approved" => PairingState::Approved,
        "ended_digits" => PairingState::Ended(PairingEnd::Digits),
        "ended_refused" => PairingState::Ended(PairingEnd::Refused),
        "ended_stopped" => PairingState::Ended(PairingEnd::Stopped),
        _ => PairingState::Open,
    };
    Some(PairingRecord {
        vault_id,
        pairing_id,
        expires_at_ms: as_int(col(row, 0)?)?,
        join_sealed: as_opt_bytes(col(row, 1)?),
        wrap_sealed: as_opt_bytes(col(row, 2)?),
        hello: as_opt_bytes(col(row, 3)?),
        pake_msg_a: as_opt_bytes(col(row, 4)?),
        state,
    })
}

impl<E: SqlExec> SqlStore<E> {
    fn write_pairing(&mut self, record: &PairingRecord) -> Result<(), StoreError> {
        let opt_blob = |value: &Option<Vec<u8>>| match value {
            Some(bytes) => blob(bytes),
            None => null(),
        };
        let state_text = match record.state {
            PairingState::Open => "open",
            PairingState::PakeStarted => "pake_started",
            PairingState::Joined => "joined",
            PairingState::Approved => "approved",
            PairingState::Ended(PairingEnd::Digits) => "ended_digits",
            PairingState::Ended(PairingEnd::Refused) => "ended_refused",
            PairingState::Ended(PairingEnd::Stopped) => "ended_stopped",
        };
        self.run(
            "INSERT INTO pairings (vault_id, pairing_id, expires_ms, join_sealed, wrap_sealed, hello, pake_msg_a, state) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(vault_id, pairing_id) DO UPDATE SET expires_ms = excluded.expires_ms, \
             join_sealed = excluded.join_sealed, wrap_sealed = excluded.wrap_sealed, \
             hello = excluded.hello, pake_msg_a = excluded.pake_msg_a, state = excluded.state",
            vec![
                text(&record.vault_id.to_string()),
                text(&record.pairing_id.to_string()),
                int(record.expires_at_ms),
                opt_blob(&record.join_sealed),
                opt_blob(&record.wrap_sealed),
                opt_blob(&record.hello),
                opt_blob(&record.pake_msg_a),
                text(state_text),
            ],
        )?;
        Ok(())
    }
}
