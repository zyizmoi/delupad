//! [`Store`] over a SQL database: one database per vault (Durable Object
//! SQLite on the Worker, an in-memory SQLite in native tests), tables
//! mirroring the trait one-to-one. The SQL calls sit behind the small
//! [`SqlExec`] trait so the same store runs the protocol natively over
//! SQLite and in workerd over the Durable Object storage API.
//!
//! Blob bytes go into the database (the Worker) or into files
//! ([`BlobFiles`], the self-host server). In the database they are rows of
//! at most [`BLOB_PART_BYTES`], written by the request that stores the
//! blob, inside its one transaction: an upload that does not finish leaves
//! nothing, and whatever drops a blob's row drops its pieces too.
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
    BlobState, ChangeEntry, DeviceRecord, Naming, PairingEnd, PairingRecord, PairingState,
    PutOutcome, RateClass, Store, StoreError, StoredObject, VaultRecord, VaultState,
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

    /// The bytes the database has in use, freed pages aside, which is what
    /// Cloudflare's `sql.databaseSize` counts.
    ///
    /// # Errors
    /// [`SqlExecError`] if the database cannot say.
    fn database_size(&self) -> Result<u64, SqlExecError> {
        let rows = self.exec(
            "SELECT (page_count - freelist_count) * page_size \
             FROM pragma_page_count, pragma_freelist_count, pragma_page_size",
            &[],
        )?;
        match rows.first().and_then(|row| row.first()) {
            Some(SqlValue::Integer(size)) => u64::try_from(*size).map_err(|_| SqlExecError),
            // No database yet.
            None => Ok(0),
            Some(_) => Err(SqlExecError),
        }
    }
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

/// DDL for the per-vault database, `WITHOUT ROWID` but for the file pieces
/// (the tables are keyed by their primary keys; a rowid index per table is
/// pure write overhead — slice-5 review I7). Run lazily, once per
/// database, from `create_vault` (see module docs).
const KEY_RECORDS_TABLE: &str = "CREATE TABLE IF NOT EXISTS key_records (vault_id TEXT NOT NULL, epoch INTEGER NOT NULL, record BLOB NOT NULL, PRIMARY KEY (vault_id, epoch)) WITHOUT ROWID";

const RECOVERY_KEYS_TABLE: &str = "CREATE TABLE IF NOT EXISTS recovery_keys (vault_id TEXT PRIMARY KEY, recovery_pub BLOB NOT NULL) WITHOUT ROWID";

/// The device whose Recover has not been followed by a key change yet; no row
/// when none is. Its own table, so that a store already there gets it.
const RECOVERING_TABLE: &str = "CREATE TABLE IF NOT EXISTS recovering (vault_id TEXT PRIMARY KEY, fingerprint BLOB NOT NULL) WITHOUT ROWID";

/// A blob's bytes in pieces. A table with rowids, as SQLite advises for
/// rows this large (<https://sqlite.org/withoutrowid.html>).
const PARTS_TABLE: &str = "CREATE TABLE IF NOT EXISTS blob_parts (vault_id TEXT NOT NULL, blob_id TEXT NOT NULL, part INTEGER NOT NULL, bytes BLOB NOT NULL, PRIMARY KEY (vault_id, blob_id, part))";

/// What devices named as no longer needed, one row for each request, the ids
/// packed 16 bytes each. No key and no index, so that a row costs one write.
/// The row of an empty `device` holds when clearing last ran.
const UNNEEDED_TABLE: &str = "CREATE TABLE IF NOT EXISTS unneeded (vault_id TEXT NOT NULL, device BLOB NOT NULL, at_ms INTEGER NOT NULL, ids BLOB NOT NULL)";

/// The last day each device was heard from.
const HEARD_TABLE: &str = "CREATE TABLE IF NOT EXISTS heard (vault_id TEXT NOT NULL, device BLOB NOT NULL, day INTEGER NOT NULL, PRIMARY KEY (vault_id, device)) WITHOUT ROWID";

/// The root each device holds back; the key lets it have only one.
const ROOTS_TABLE: &str = "CREATE TABLE IF NOT EXISTS roots (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, blob_id TEXT NOT NULL, PRIMARY KEY (vault_id, fingerprint)) WITHOUT ROWID";

const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS vaults (vault_id TEXT PRIMARY KEY, slot BLOB NOT NULL, enrol_pub BLOB NOT NULL, state_kind TEXT NOT NULL, since_ms INTEGER) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS devices (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, ed_pub BLOB NOT NULL, x_pub BLOB NOT NULL, scope TEXT NOT NULL, added_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, fingerprint)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS revoked (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, PRIMARY KEY (vault_id, fingerprint)) WITHOUT ROWID",
    KEY_RECORDS_TABLE,
    RECOVERY_KEYS_TABLE,
    RECOVERING_TABLE,
    ROOTS_TABLE,
    PARTS_TABLE,
    UNNEEDED_TABLE,
    HEARD_TABLE,
    "CREATE TABLE IF NOT EXISTS blobs (vault_id TEXT NOT NULL, blob_id TEXT NOT NULL, sha256 BLOB NOT NULL, size INTEGER NOT NULL, kind INTEGER NOT NULL, state TEXT NOT NULL, seq INTEGER, PRIMARY KEY (vault_id, blob_id)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS changes (vault_id TEXT NOT NULL, seq INTEGER NOT NULL, blob_id TEXT NOT NULL, size INTEGER NOT NULL, kind INTEGER NOT NULL, sender BLOB NOT NULL, PRIMARY KEY (vault_id, seq)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS seq_counter (vault_id TEXT PRIMARY KEY, last_seq INTEGER NOT NULL) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS pairings (vault_id TEXT NOT NULL, pairing_id TEXT NOT NULL, expires_ms INTEGER NOT NULL, join_sealed BLOB, wrap_sealed BLOB, hello BLOB, pake_msg_a BLOB, state TEXT NOT NULL, PRIMARY KEY (vault_id, pairing_id)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS used_challenges (vault_id TEXT NOT NULL, challenge BLOB NOT NULL, expires_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, challenge)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS replay (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, nonce TEXT NOT NULL, seen_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, fingerprint, nonce)) WITHOUT ROWID",
    "CREATE TABLE IF NOT EXISTS rate_persist (counter_key TEXT PRIMARY KEY, bucket INTEGER NOT NULL, count INTEGER NOT NULL) WITHOUT ROWID",
];

const MINUTE_MS: i64 = 60_000;

/// The most of a blob one row holds: well under the largest value Cloudflare
/// takes in a Durable Object's database.
pub const BLOB_PART_BYTES: usize = 1 << 20;

/// Blob bytes kept outside the database (the self-host server's files).
/// Without one, they are kept in the database.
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

/// Shared per-vault counters, owned by the Durable Object (one
/// instance per vault) and lent to each request's store, so windows
/// survive across requests (N1). Past a quarter of a limit the count
/// is also persisted lazily to SQL (at most every ~10% of the limit
/// after that) and reloaded on wake, so hibernation cannot reset an
/// abusive window to zero (V2); below a quarter a reset loses at
/// most that much, which the protocol records honestly (§7.5).
#[derive(Clone, Default)]
pub struct SharedCounters {
    /// The count in each window.
    pub rate: Arc<Mutex<HashMap<RateWindow, u32>>>,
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

/// One device's fixed window for one class: `(device, class, minute bucket)`.
pub type RateWindow = ([u8; 16], RateClass, i64);

/// [`Store`] over any [`SqlExec`].
pub struct SqlStore<E: SqlExec> {
    exec: E,
    schema_ready: Cell<bool>,
    error: Cell<bool>,
    /// Blobs whose rows this request dropped: their files are to go too.
    dropped: Vec<BlobId>,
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
                RECOVERING_TABLE,
                ROOTS_TABLE,
                PARTS_TABLE,
                UNNEEDED_TABLE,
                HEARD_TABLE,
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
            dropped: Vec::new(),
            purge_requested: Cell::new(false),
            defer_purge: false,
            counters: SharedCounters::new(),
            files: None,
        }
    }

    /// Keeps blob bytes in `files` instead of the database.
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
        // A count of a minute that has passed is never read again.
        let _ = self.run(
            "DELETE FROM rate_persist WHERE bucket < ?",
            vec![int(bucket)],
        );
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
    /// Defers `purge_vault`: records the request and leaves the rows, for an
    /// adapter that removes the vault's files and database itself.
    pub fn set_defer_purge(&mut self, defer: bool) {
        self.defer_purge = defer;
    }

    /// The blobs whose rows this request dropped. The adapter deletes their
    /// files once the request's writes are kept, never before.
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

    /// Deletes one blob's row and bytes unless it is in the feed.
    fn drop_unsent_blob(&mut self, vault: &str, blob_id: BlobId) -> Result<(), StoreError> {
        let id = blob_id.to_string();
        self.run(
            "DELETE FROM blob_parts WHERE vault_id = ? AND blob_id IN \
             (SELECT blob_id FROM blobs WHERE vault_id = ? AND blob_id = ? AND state != 'stored')",
            vec![text(vault), text(vault), text(&id)],
        )?;
        self.run(
            "DELETE FROM blobs WHERE vault_id = ? AND blob_id = ? AND state != 'stored'",
            vec![text(vault), text(&id)],
        )?;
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

    /// Writes a blob's bytes where this store keeps them. A failure is
    /// recorded, so the request is rolled back.
    fn write_bytes(&mut self, vault: &str, blob_id: BlobId, bytes: &[u8]) {
        if let Some(files) = &self.files {
            if files.write(&blob_id, bytes).is_err() {
                self.error.set(true);
            }
            return;
        }
        let id = blob_id.to_string();
        // A blob sent again is written afresh.
        if self
            .run(
                "DELETE FROM blob_parts WHERE vault_id = ? AND blob_id = ?",
                vec![text(vault), text(&id)],
            )
            .is_err()
        {
            return;
        }
        for (part, piece) in (0i64..).zip(bytes.chunks(BLOB_PART_BYTES)) {
            if self
                .run(
                    "INSERT INTO blob_parts (vault_id, blob_id, part, bytes) VALUES (?, ?, ?, ?)",
                    vec![text(vault), text(&id), int(part), blob(piece)],
                )
                .is_err()
            {
                return;
            }
        }
    }

    /// Joins a blob's pieces, one row at a time, so a large one is held only
    /// once.
    fn read_parts(
        &self,
        vault_id: &VaultId,
        blob_id: &BlobId,
        size: u64,
    ) -> Result<Vec<u8>, SqlExecError> {
        let size = usize::try_from(size).map_err(|_| SqlExecError)?;
        let (vault, id) = (vault_id.to_string(), blob_id.to_string());
        let mut bytes = Vec::with_capacity(size);
        for part in (0i64..).take(size.div_ceil(BLOB_PART_BYTES)) {
            let piece = self
                .one(
                    "SELECT bytes FROM blob_parts WHERE vault_id = ? AND blob_id = ? AND part = ?",
                    vec![text(&vault), text(&id), int(part)],
                )
                .and_then(|row| as_bytes(col(&row, 0)?))
                .ok_or(SqlExecError)?;
            bytes.extend_from_slice(&piece);
        }
        if bytes.len() == size {
            Ok(bytes)
        } else {
            Err(SqlExecError)
        }
    }
}

fn vault_from_row(row: &Row) -> Option<VaultRecord> {
    let vault_id: VaultId = as_text(col(row, 0)?)?.parse().ok()?;
    let slot = as_bytes(col(row, 1)?)?;
    let enrol_raw = as_bytes(col(row, 2)?)?;
    let mut enrol_pub = [0u8; 32];
    enrol_pub.copy_from_slice(enrol_raw.get(..32)?);
    let state = match as_text(col(row, 3)?)?.as_str() {
        kind @ ("deleting" | "deleting_by_key") => VaultState::Deleting {
            since_ms: as_int(col(row, 4)?)?,
            by_key: kind == "deleting_by_key",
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
        added_ms: as_int(col(row, 4)?)?,
    })
}

/// A vault's state as its two columns.
fn state_columns(state: VaultState) -> (SqlValue, SqlValue) {
    match state {
        VaultState::Active => (text("active"), null()),
        VaultState::Deleting { since_ms, by_key } => {
            let kind = if by_key {
                "deleting_by_key"
            } else {
                "deleting"
            };
            (text(kind), int(since_ms))
        }
    }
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
        let (kind, since) = state_columns(record.state);
        self.run(
            "INSERT INTO vaults (vault_id, slot, enrol_pub, state_kind, since_ms) VALUES (?, ?, ?, ?, ?)",
            vec![
                text(&record.vault_id.to_string()),
                blob(&record.slot),
                blob(&record.enrol_pub),
                kind,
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
        let (kind, since) = state_columns(state);
        self.run(
            "UPDATE vaults SET state_kind = ?, since_ms = ? WHERE vault_id = ?",
            vec![kind, since, text(&vault_id.to_string())],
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
            "recovering",
            "devices",
            "revoked",
            "key_records",
            "roots",
            "blobs",
            "blob_parts",
            "changes",
            "seq_counter",
            "pairings",
            "used_challenges",
            "replay",
            "unneeded",
            "heard",
        ] {
            let query = format!("DELETE FROM {table} WHERE vault_id = ?");
            let _ = self.run(&query, vec![text(&vault)]);
        }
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
            "SELECT fingerprint, ed_pub, x_pub, scope, added_ms FROM devices WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault_id.to_string()), blob(fingerprint)],
        )
        .and_then(|row| device_from_row(&row))
    }

    fn devices(&self, vault_id: &VaultId) -> Vec<DeviceRecord> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT fingerprint, ed_pub, x_pub, scope, added_ms FROM devices WHERE vault_id = ? ORDER BY fingerprint",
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
            "INSERT INTO devices (vault_id, fingerprint, ed_pub, x_pub, scope, added_ms) VALUES (?, ?, ?, ?, ?, ?)",
            vec![
                text(&vault),
                blob(&record.fingerprint),
                blob(&record.ed_pub),
                blob(&record.x25519_pub),
                text(&record.scope),
                int(record.added_ms),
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
        for query in [
            "DELETE FROM unneeded WHERE vault_id = ? AND device = ?",
            "DELETE FROM heard WHERE vault_id = ? AND device = ?",
        ] {
            self.run(query, vec![text(&vault), blob(fingerprint)])?;
        }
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

    fn recovering(&self, vault_id: &VaultId) -> Option<[u8; 16]> {
        if !self.schema_ready.get() {
            return None;
        }
        let row = self.one(
            "SELECT fingerprint FROM recovering WHERE vault_id = ?",
            vec![text(&vault_id.to_string())],
        )?;
        <[u8; 16]>::try_from(as_bytes(col(&row, 0)?)?.as_slice()).ok()
    }

    fn set_recovering(
        &mut self,
        vault_id: &VaultId,
        fingerprint: Option<&[u8; 16]>,
    ) -> Result<(), StoreError> {
        let vault = vault_id.to_string();
        match fingerprint {
            Some(fingerprint) => self.run(
                "INSERT OR REPLACE INTO recovering (vault_id, fingerprint) VALUES (?, ?)",
                vec![text(&vault), blob(fingerprint)],
            )?,
            None => self.run(
                "DELETE FROM recovering WHERE vault_id = ?",
                vec![text(&vault)],
            )?,
        };
        Ok(())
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

    fn key_records(&self, vault_id: &VaultId, since: u16, limit: usize) -> Vec<(u16, Vec<u8>)> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT epoch, record FROM key_records WHERE vault_id = ? AND epoch > ? \
             ORDER BY epoch LIMIT ?",
            vec![
                text(&vault_id.to_string()),
                int(i64::from(since)),
                int(i64::try_from(limit).unwrap_or(i64::MAX)),
            ],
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

    fn manifest_senders(&self, vault_id: &VaultId, after: u64) -> Vec<[u8; 16]> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT DISTINCT sender FROM changes WHERE vault_id = ? AND seq > ? AND kind IN (2, 3, 5)",
            vec![
                text(&vault_id.to_string()),
                int(i64::try_from(after).unwrap_or(i64::MAX)),
            ],
        )
        .unwrap_or_default()
        .iter()
        .filter_map(|row| as_bytes(col(row, 0)?)?.try_into().ok())
        .collect()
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
        self.commit_blob(vault_id, &blob_id, fingerprint)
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
                    self.write_bytes(&vault_id.to_string(), blob_id, &bytes);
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
                self.write_bytes(&vault, blob_id, &bytes);
                PutOutcome::CreatedPending
            }
            // Error recorded in has_error(); the adapter rolls back and
            // answers 500 — never a 409 for a storage fault (M1).
            Err(_) => PutOutcome::Conflict,
        }
    }

    fn add_naming(
        &mut self,
        vault_id: &VaultId,
        device: &[u8; 16],
        at_ms: i64,
        ids: &[BlobId],
    ) -> Result<(), StoreError> {
        let packed: Vec<u8> = ids.iter().flat_map(BlobId::as_bytes).collect();
        self.run(
            "INSERT INTO unneeded (vault_id, device, at_ms, ids) VALUES (?, ?, ?, ?)",
            vec![
                text(&vault_id.to_string()),
                blob(device),
                int(at_ms),
                SqlValue::Blob(packed),
            ],
        )?;
        Ok(())
    }

    fn namings(&self, vault_id: &VaultId) -> Vec<Naming> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT rowid, device, at_ms, ids FROM unneeded \
             WHERE vault_id = ? AND length(device) > 0 ORDER BY rowid",
            vec![text(&vault_id.to_string())],
        )
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            Some(Naming {
                key: as_int(col(row, 0)?)?,
                device: <[u8; 16]>::try_from(as_bytes(col(row, 1)?)?).ok()?,
                at_ms: as_int(col(row, 2)?)?,
                ids: as_bytes(col(row, 3)?)?
                    .as_chunks::<16>()
                    .0
                    .iter()
                    .map(|id| BlobId::from_bytes(*id))
                    .collect(),
            })
        })
        .collect()
    }

    fn delete_naming(&mut self, vault_id: &VaultId, key: i64) -> Result<(), StoreError> {
        self.run(
            "DELETE FROM unneeded WHERE vault_id = ? AND rowid = ?",
            vec![text(&vault_id.to_string()), int(key)],
        )?;
        Ok(())
    }

    fn set_heard(
        &mut self,
        vault_id: &VaultId,
        device: &[u8; 16],
        day: i64,
    ) -> Result<(), StoreError> {
        self.run(
            "INSERT INTO heard (vault_id, device, day) VALUES (?, ?, ?) \
             ON CONFLICT(vault_id, device) DO UPDATE SET day = excluded.day \
             WHERE excluded.day > heard.day",
            vec![text(&vault_id.to_string()), blob(device), int(day)],
        )?;
        Ok(())
    }

    fn heard_days(&self, vault_id: &VaultId) -> Vec<([u8; 16], i64)> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT device, day FROM heard WHERE vault_id = ?",
            vec![text(&vault_id.to_string())],
        )
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            let device = <[u8; 16]>::try_from(as_bytes(col(row, 0)?)?).ok()?;
            Some((device, as_int(col(row, 1)?)?))
        })
        .collect()
    }

    fn cleared_at(&self, vault_id: &VaultId) -> Option<i64> {
        if !self.schema_ready.get() {
            return None;
        }
        let row = self.one(
            "SELECT at_ms FROM unneeded WHERE vault_id = ? AND length(device) = 0",
            vec![text(&vault_id.to_string())],
        )?;
        as_int(col(&row, 0)?)
    }

    fn set_cleared_at(&mut self, vault_id: &VaultId, at_ms: i64) -> Result<(), StoreError> {
        let vault = vault_id.to_string();
        let query = if self.cleared_at(vault_id).is_some() {
            "UPDATE unneeded SET at_ms = ? WHERE vault_id = ? AND length(device) = 0"
        } else {
            "INSERT INTO unneeded (at_ms, vault_id, device, ids) VALUES (?, ?, x'', x'')"
        };
        self.run(query, vec![int(at_ms), text(&vault)])?;
        Ok(())
    }

    fn last_seq(&self, vault_id: &VaultId) -> u64 {
        if !self.schema_ready.get() {
            return 0;
        }
        self.one(
            "SELECT last_seq FROM seq_counter WHERE vault_id = ?",
            vec![text(&vault_id.to_string())],
        )
        .and_then(|row| u64::try_from(as_int(col(&row, 0)?)?).ok())
        .unwrap_or(0)
    }

    fn stored_objects(&self, vault_id: &VaultId) -> Vec<StoredObject> {
        if !self.schema_ready.get() {
            return Vec::new();
        }
        self.run(
            "SELECT blob_id, kind, seq FROM blobs WHERE vault_id = ? AND state = 'stored' ORDER BY seq",
            vec![text(&vault_id.to_string())],
        )
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            Some(StoredObject {
                id: as_text(col(row, 0)?)?.parse().ok()?,
                kind: u8::try_from(as_int(col(row, 1)?)?).ok()?,
                seq: u64::try_from(as_int(col(row, 2)?)?).ok()?,
            })
        })
        .collect()
    }

    fn drop_object(
        &mut self,
        vault_id: &VaultId,
        blob_id: BlobId,
        from_feed: bool,
    ) -> Result<(), StoreError> {
        let params = || vec![text(&vault_id.to_string()), text(&blob_id.to_string())];
        // The feed has no index by id: its row is found by the object's number.
        if from_feed {
            self.run(
                "DELETE FROM changes WHERE vault_id = ? AND seq = \
                 (SELECT seq FROM blobs WHERE vault_id = ? AND blob_id = ?)",
                vec![
                    text(&vault_id.to_string()),
                    text(&vault_id.to_string()),
                    text(&blob_id.to_string()),
                ],
            )?;
        }
        self.run(
            "DELETE FROM blob_parts WHERE vault_id = ? AND blob_id = ?",
            params(),
        )?;
        self.run(
            "DELETE FROM blobs WHERE vault_id = ? AND blob_id = ?",
            params(),
        )?;
        self.dropped.push(blob_id);
        Ok(())
    }

    fn database_size(&self) -> u64 {
        self.exec.database_size().unwrap_or_else(|SqlExecError| {
            self.error.set(true);
            u64::MAX
        })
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

    fn commit_blob(
        &mut self,
        vault_id: &VaultId,
        blob_id: &BlobId,
        sender: &[u8; 16],
    ) -> Option<u64> {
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
                    "INSERT INTO changes (vault_id, seq, blob_id, size, kind, sender) VALUES (?, ?, ?, ?, ?, ?)",
                    vec![
                        text(&vault),
                        int(seq),
                        text(&blob_id.to_string()),
                        int(i64::try_from(size).unwrap_or(i64::MAX)),
                        int(i64::from(kind)),
                        blob(sender),
                    ],
                )
                .ok()?;
                self.run(
                    "UPDATE seq_counter SET last_seq = ? WHERE vault_id = ?",
                    vec![int(seq), text(&vault)],
                )
                .ok()?;
                Some(u64::try_from(seq).unwrap_or(0))
            }
        }
    }

    fn has_error(&self) -> bool {
        self.error.get()
    }

    fn purge_requested(&self) -> bool {
        self.purge_requested.get()
    }

    fn get_blob(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<Vec<u8>> {
        let Some(BlobState::Stored { size, .. }) = self.blob_state(vault_id, blob_id) else {
            return None;
        };
        let bytes = match &self.files {
            Some(files) => files.read(blob_id, size),
            None => self.read_parts(vault_id, blob_id, size),
        };
        // A stored row whose bytes are gone is a fault, never "not found".
        bytes.map_err(|_| self.error.set(true)).ok()
    }

    fn changes(&self, vault_id: &VaultId, since: u64, limit: usize) -> (Vec<ChangeEntry>, bool) {
        if !self.schema_ready.get() {
            return (Vec::new(), false);
        }
        // limit+1 rows: has_more without counting the feed (I7).
        let ask = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let Ok(rows) = self.run(
            "SELECT seq, blob_id, size, kind, sender FROM changes WHERE vault_id = ? AND seq > ? ORDER BY seq LIMIT ?",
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
                    sender: <[u8; 16]>::try_from(as_bytes(col(row, 4)?)?).ok()?,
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

    fn delete_pairings(&mut self, vault_id: &VaultId) {
        if !self.schema_ready.get() {
            return;
        }
        let rows = self
            .run(
                "SELECT pairing_id FROM pairings WHERE vault_id = ?",
                vec![text(&vault_id.to_string())],
            )
            .unwrap_or_default();
        for id in rows
            .iter()
            .filter_map(|row| as_text(row.first()?)?.parse().ok())
        {
            self.delete_pairing(vault_id, &id);
        }
    }

    fn close_open_pairings(&mut self, vault_id: &VaultId) {
        if !self.schema_ready.get() {
            return;
        }
        let rows = self
            .run(
                "SELECT pairing_id FROM pairings WHERE vault_id = ? \
                 AND state IN ('open', 'pake_started', 'joined')",
                vec![text(&vault_id.to_string())],
            )
            .unwrap_or_default();
        for id in rows
            .iter()
            .filter_map(|row| as_text(row.first()?)?.parse().ok())
        {
            self.delete_pairing(vault_id, &id);
        }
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
        device: &[u8; 16],
        class: RateClass,
        now_ms: i64,
        cost: u32,
        limit: u32,
    ) -> bool {
        // One database holds one vault.
        let _ = vault_id;
        if limit == 0 {
            return false;
        }
        let bucket = now_ms.div_euclid(MINUTE_MS);
        let name = match class {
            RateClass::Put => "put",
            RateClass::GetBlob => "get_blob",
            RateClass::GetBytes => "get_bytes",
            RateClass::Changes => "changes",
            RateClass::Pairing => "pairing",
            RateClass::Admin => "admin",
        };
        let key = format!("{name}:{:032x}", u128::from_be_bytes(*device));
        let stored = self.stored_count(&key, bucket);
        let (before, current) = {
            let mut rate = lock(&self.counters.rate);
            rate.retain(|(_, _, b), _| *b + 1 >= bucket);
            let count = rate.entry((*device, class, bucket)).or_insert(0);
            *count = (*count).max(stored);
            if *count >= limit {
                return false;
            }
            let before = *count;
            *count = count.saturating_add(cost);
            (before, *count)
        };
        self.persist_count(&key, bucket, before, current, limit);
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
