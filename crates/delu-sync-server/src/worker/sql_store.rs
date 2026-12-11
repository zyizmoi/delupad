//! [`Store`] over a Durable Object's SQLite database: one database per
//! vault object (deploy doc §9), tables mirroring the trait one-to-one.
//! Blob *bytes* never enter SQL: `put_blob` stages them in memory and the
//! object flushes them to R2 (conditional put + declared-hash integrity)
//! after the handler segment commits; `get_blob` serves the bytes the
//! object pre-loaded from R2 for this request. Metadata (hash, size, seq)
//! is SQL, so an `ExistsSame` answer never depends on R2.

use std::collections::HashMap;

use delu_crypt::{BlobId, PairingId, VaultId, content_hash};
use worker::{SqlStorage, SqlStorageValue};

use crate::{
    ChangeEntry, DeviceRecord, PairingRecord, PairingState, PutOutcome, RateClass, Store,
    StoreError, VaultRecord, VaultState,
};

type Row = Vec<SqlStorageValue>;

/// DDL for the per-vault database (idempotent; run on open).
const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS vaults (vault_id TEXT PRIMARY KEY, slot BLOB NOT NULL, enrol_pub BLOB NOT NULL, state_kind TEXT NOT NULL, since_ms INTEGER)",
    "CREATE TABLE IF NOT EXISTS devices (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, ed_pub BLOB NOT NULL, x_pub BLOB NOT NULL, scope TEXT NOT NULL, PRIMARY KEY (vault_id, fingerprint))",
    "CREATE TABLE IF NOT EXISTS revoked (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, PRIMARY KEY (vault_id, fingerprint))",
    "CREATE TABLE IF NOT EXISTS blobs (vault_id TEXT NOT NULL, blob_id TEXT NOT NULL, sha256 BLOB NOT NULL, size INTEGER NOT NULL, seq INTEGER NOT NULL, PRIMARY KEY (vault_id, blob_id))",
    "CREATE TABLE IF NOT EXISTS changes (vault_id TEXT NOT NULL, seq INTEGER NOT NULL, blob_id TEXT NOT NULL, size INTEGER NOT NULL, kind INTEGER NOT NULL, PRIMARY KEY (vault_id, seq))",
    "CREATE TABLE IF NOT EXISTS seq_counter (vault_id TEXT PRIMARY KEY, last_seq INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS pairings (vault_id TEXT NOT NULL, pairing_id TEXT NOT NULL, expires_ms INTEGER NOT NULL, join_sealed BLOB, wrap_sealed BLOB, hello BLOB, pake_msg_a BLOB, state TEXT NOT NULL, PRIMARY KEY (vault_id, pairing_id))",
    "CREATE TABLE IF NOT EXISTS used_challenges (vault_id TEXT NOT NULL, challenge BLOB NOT NULL, expires_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, challenge))",
    "CREATE TABLE IF NOT EXISTS pairing_polls (vault_id TEXT NOT NULL, pairing_id TEXT NOT NULL, bucket INTEGER NOT NULL, count INTEGER NOT NULL, PRIMARY KEY (vault_id, pairing_id, bucket))",
    "CREATE TABLE IF NOT EXISTS replay (vault_id TEXT NOT NULL, fingerprint BLOB NOT NULL, nonce TEXT NOT NULL, seen_ms INTEGER NOT NULL, PRIMARY KEY (vault_id, fingerprint, nonce))",
    "CREATE TABLE IF NOT EXISTS rate (vault_id TEXT NOT NULL, class TEXT NOT NULL, bucket INTEGER NOT NULL, count INTEGER NOT NULL, PRIMARY KEY (vault_id, class, bucket))",
];

fn text(value: &str) -> SqlStorageValue {
    SqlStorageValue::String(value.to_owned())
}
fn blob(value: &[u8]) -> SqlStorageValue {
    SqlStorageValue::Blob(value.to_vec())
}
fn int(value: i64) -> SqlStorageValue {
    SqlStorageValue::Integer(value)
}
fn null() -> SqlStorageValue {
    SqlStorageValue::Null
}

fn as_text(value: &SqlStorageValue) -> Option<String> {
    match value {
        SqlStorageValue::String(s) => Some(s.clone()),
        _ => None,
    }
}
fn as_bytes(value: &SqlStorageValue) -> Option<Vec<u8>> {
    match value {
        SqlStorageValue::Blob(b) => Some(b.clone()),
        _ => None,
    }
}
fn as_int(value: &SqlStorageValue) -> Option<i64> {
    match value {
        SqlStorageValue::Integer(i) => Some(*i),
        _ => None,
    }
}
fn as_opt_bytes(value: &SqlStorageValue) -> Option<Vec<u8>> {
    match value {
        SqlStorageValue::Blob(b) => Some(b.clone()),
        _ => None,
    }
}

/// SQL-backed [`Store`] plus the per-request blob staging maps.
pub struct SqlStore {
    sql: SqlStorage,
    /// Bytes the handler stored this request, pending the R2 flush:
    /// (`blob_id`, envelope bytes, raw SHA-256 of the bytes, `seq`).
    pub staged: Vec<(BlobId, Vec<u8>, [u8; 32], u64)>,
    /// Bytes pre-loaded from R2 for this request's blob GET.
    pub preload: HashMap<BlobId, Vec<u8>>,
}

impl SqlStore {
    /// Opens the store over a DO database handle and ensures the schema.
    pub fn new(sql: SqlStorage) -> Self {
        for statement in SCHEMA {
            if let Err(error) = sql.exec(statement, None) {
                worker::console_log!("sql schema failed: {error}");
            }
        }
        Self {
            sql,
            staged: Vec::new(),
            preload: HashMap::new(),
        }
    }

    /// Runs a statement; returns rows (empty for writes). SQL failures are
    /// logged (never payloads, keys or signatures) and surface as
    /// `StoreError::VaultNotFound` to the trait methods below — fail-closed:
    /// the handler answers a protocol error, never a half-truth.
    fn run(&self, query: &str, params: Vec<SqlStorageValue>) -> Result<Vec<Row>, StoreError> {
        let cursor = self.sql.exec(query, Some(params)).map_err(|error| {
            worker::console_log!("sql failed: {error}");
            StoreError::VaultNotFound
        })?;
        let mut rows = Vec::new();
        for row in cursor.raw() {
            match row {
                Ok(values) => rows.push(values),
                Err(error) => {
                    worker::console_log!("sql row failed: {error}");
                    return Err(StoreError::VaultNotFound);
                }
            }
        }
        Ok(rows)
    }

    fn one(&self, query: &str, params: Vec<SqlStorageValue>) -> Option<Row> {
        self.run(query, params).ok().and_then(|mut rows| {
            if rows.is_empty() {
                None
            } else {
                Some(rows.remove(0))
            }
        })
    }

    fn vault_exists(&self, vault_id: &VaultId) -> bool {
        self.one(
            "SELECT vault_id FROM vaults WHERE vault_id = ?",
            vec![text(&vault_id.to_string())],
        )
        .is_some()
    }

    /// Compensation for a failed R2 flush: drop the metadata the handler
    /// just wrote for `seq` (blob row, change row, counter step back), so
    /// metadata never points at bytes that do not exist.
    pub fn compensate_blob(&self, vault_id: &VaultId, blob_id: &BlobId, seq: u64) {
        let vault = vault_id.to_string();
        let _ = self.run(
            "DELETE FROM blobs WHERE vault_id = ? AND blob_id = ?",
            vec![text(&vault), text(&blob_id.to_string())],
        );
        let _ = self.run(
            "DELETE FROM changes WHERE vault_id = ? AND seq = ?",
            vec![text(&vault), int(i64::try_from(seq).unwrap_or(i64::MAX))],
        );
        let _ = self.run(
            "UPDATE seq_counter SET last_seq = last_seq - 1 WHERE vault_id = ? AND last_seq = ?",
            vec![text(&vault), int(i64::try_from(seq).unwrap_or(i64::MAX))],
        );
    }
}

fn vault_from_row(row: &Row) -> Option<VaultRecord> {
    let vault_id: VaultId = as_text(&row[0])?.parse().ok()?;
    let slot = as_bytes(&row[1])?;
    let enrol_raw = as_bytes(&row[2])?;
    let mut enrol_pub = [0u8; 32];
    enrol_pub.copy_from_slice(enrol_raw.get(..32)?);
    let state = match as_text(&row[3])?.as_str() {
        "deleting" => VaultState::Deleting {
            since_ms: as_int(&row[4])?,
        },
        _ => VaultState::Active,
    };
    Some(VaultRecord {
        vault_id,
        slot,
        enrol_pub,
        state,
    })
}

fn device_from_row(row: &Row) -> Option<DeviceRecord> {
    let fp_raw = as_bytes(&row[0])?;
    let ed_raw = as_bytes(&row[1])?;
    let x_raw = as_bytes(&row[2])?;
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
        scope: as_text(&row[3])?,
    })
}

const MINUTE_MS: i64 = 60_000;

impl Store for SqlStore {
    fn vault(&self, vault_id: &VaultId) -> Option<VaultRecord> {
        self.one(
            "SELECT vault_id, slot, enrol_pub, state_kind, since_ms FROM vaults WHERE vault_id = ?",
            vec![text(&vault_id.to_string())],
        )
        .and_then(|row| vault_from_row(&row))
    }

    fn create_vault(&mut self, record: VaultRecord) -> Result<(), StoreError> {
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
        let vault = vault_id.to_string();
        for table in [
            "vaults",
            "devices",
            "revoked",
            "blobs",
            "changes",
            "seq_counter",
            "pairings",
            "used_challenges",
            "pairing_polls",
            "replay",
            "rate",
        ] {
            let query = format!("DELETE FROM {table} WHERE vault_id = ?");
            let _ = self.run(&query, vec![text(&vault)]);
        }
    }

    fn device(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<DeviceRecord> {
        self.one(
            "SELECT fingerprint, ed_pub, x_pub, scope FROM devices WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault_id.to_string()), blob(fingerprint)],
        )
        .and_then(|row| device_from_row(&row))
    }

    fn devices(&self, vault_id: &VaultId) -> Vec<DeviceRecord> {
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
        let vault = vault_id.to_string();
        self.run(
            "DELETE FROM revoked WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault), blob(&record.fingerprint)],
        )?;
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
        if self.device(vault_id, fingerprint).is_none() {
            return Err(StoreError::DeviceNotFound);
        }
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
        self.one(
            "SELECT fingerprint FROM revoked WHERE vault_id = ? AND fingerprint = ?",
            vec![text(&vault_id.to_string()), blob(fingerprint)],
        )
        .is_some()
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
        let vault = vault_id.to_string();
        let blob_text = blob_id.to_string();
        if let Some(row) = self.one(
            "SELECT sha256, seq FROM blobs WHERE vault_id = ? AND blob_id = ?",
            vec![text(&vault), text(&blob_text)],
        ) {
            let existing = as_bytes(&row[0]).unwrap_or_default();
            let seq = u64::try_from(as_int(&row[1]).unwrap_or(0)).unwrap_or(0);
            return if existing == hash {
                PutOutcome::ExistsSame { seq }
            } else {
                PutOutcome::Conflict
            };
        }
        let prior = self
            .one(
                "SELECT last_seq FROM seq_counter WHERE vault_id = ?",
                vec![text(&vault)],
            )
            .and_then(|row| as_int(&row[0]))
            .unwrap_or(0);
        let seq = prior + 1;
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let write =
            (|| -> Result<(), StoreError> {
                self.run(
                "INSERT INTO blobs (vault_id, blob_id, sha256, size, seq) VALUES (?, ?, ?, ?, ?)",
                vec![text(&vault), text(&blob_text), blob(&hash), int(size), int(seq)],
            )?;
                self.run(
                "INSERT INTO changes (vault_id, seq, blob_id, size, kind) VALUES (?, ?, ?, ?, ?)",
                vec![
                    text(&vault),
                    int(seq),
                    text(&blob_text),
                    int(size),
                    int(i64::from(kind_byte)),
                ],
            )?;
                self.run(
                    "UPDATE seq_counter SET last_seq = ? WHERE vault_id = ?",
                    vec![int(seq), text(&vault)],
                )?;
                Ok(())
            })();
        match write {
            Ok(()) => {
                self.staged
                    .push((blob_id, bytes, hash, u64::try_from(seq).unwrap_or(0)));
                PutOutcome::Created {
                    seq: u64::try_from(seq).unwrap_or(0),
                }
            }
            Err(_) => PutOutcome::Conflict,
        }
    }

    fn get_blob(&self, _vault_id: &VaultId, blob_id: &BlobId) -> Option<Vec<u8>> {
        self.preload.get(blob_id).cloned()
    }

    fn changes(&self, vault_id: &VaultId, since: u64, limit: usize) -> (Vec<ChangeEntry>, bool) {
        let vault = vault_id.to_string();
        let Ok(rows) = self.run(
            "SELECT seq, blob_id, size, kind FROM changes WHERE vault_id = ? AND seq > ? ORDER BY seq LIMIT ?",
            vec![
                text(&vault),
                int(i64::try_from(since).unwrap_or(i64::MAX)),
                int(i64::try_from(limit).unwrap_or(0)),
            ],
        ) else {
            return (Vec::new(), false);
        };
        let page: Vec<ChangeEntry> = rows
            .iter()
            .filter_map(|row| {
                Some(ChangeEntry {
                    seq: u64::try_from(as_int(&row[0])?).ok()?,
                    blob_id: as_text(&row[1])?.parse().ok()?,
                    size: u64::try_from(as_int(&row[2])?).ok()?,
                    kind: u8::try_from(as_int(&row[3])?).ok()?,
                })
            })
            .collect();
        let more_row = self.one(
            "SELECT COUNT(*) FROM changes WHERE vault_id = ? AND seq > ?",
            vec![text(&vault), int(i64::try_from(since).unwrap_or(i64::MAX))],
        );
        let total = more_row
            .and_then(|row| as_int(&row[0]))
            .map_or(0, |n| u64::try_from(n).unwrap_or(0));
        (page.clone(), total > page.len() as u64)
    }

    fn pairing(&self, vault_id: &VaultId, pairing_id: &PairingId) -> Option<PairingRecord> {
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
            return Err(StoreError::PairingNotFound);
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
        let _ = self.run(
            "DELETE FROM pairings WHERE vault_id = ? AND pairing_id = ?",
            vec![text(&vault_id.to_string()), text(&pairing_id.to_string())],
        );
        let _ = self.run(
            "DELETE FROM pairing_polls WHERE vault_id = ? AND pairing_id = ?",
            vec![text(&vault_id.to_string()), text(&pairing_id.to_string())],
        );
    }

    fn record_used_challenge(
        &mut self,
        vault_id: &VaultId,
        challenge: &[u8; 32],
        expires_at_ms: i64,
        now_ms: i64,
    ) -> bool {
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
        if limit == 0 {
            return false;
        }
        let bucket = now_ms.div_euclid(MINUTE_MS);
        let vault = vault_id.to_string();
        let pid = pairing_id.to_string();
        let _ = self.run(
            "DELETE FROM pairing_polls WHERE bucket < ?",
            vec![int(bucket - 1)],
        );
        let count = self
            .one(
                "SELECT count FROM pairing_polls WHERE vault_id = ? AND pairing_id = ? AND bucket = ?",
                vec![text(&vault), text(&pid), int(bucket)],
            )
            .and_then(|row| as_int(&row[0]))
            .unwrap_or(0);
        if count >= i64::from(limit) {
            return false;
        }
        self.run(
            "INSERT INTO pairing_polls (vault_id, pairing_id, bucket, count) VALUES (?, ?, ?, ?) \
             ON CONFLICT(vault_id, pairing_id, bucket) DO UPDATE SET count = count + 1",
            vec![text(&vault), text(&pid), int(bucket), int(count + 1)],
        )
        .is_ok()
    }

    fn replay_seen(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        nonce_text: &str,
        now_ms: i64,
    ) -> bool {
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
        limit: u32,
    ) -> bool {
        if limit == 0 {
            return false;
        }
        let bucket = now_ms.div_euclid(MINUTE_MS);
        let vault = vault_id.to_string();
        let class_text = match class {
            RateClass::Put => "put",
            RateClass::GetBlob => "get_blob",
            RateClass::Changes => "changes",
        };
        let _ = self.run("DELETE FROM rate WHERE bucket < ?", vec![int(bucket - 1)]);
        let count = self
            .one(
                "SELECT count FROM rate WHERE vault_id = ? AND class = ? AND bucket = ?",
                vec![text(&vault), text(class_text), int(bucket)],
            )
            .and_then(|row| as_int(&row[0]))
            .unwrap_or(0);
        if count >= i64::from(limit) {
            return false;
        }
        self.run(
            "INSERT INTO rate (vault_id, class, bucket, count) VALUES (?, ?, ?, ?) \
             ON CONFLICT(vault_id, class, bucket) DO UPDATE SET count = count + 1",
            vec![text(&vault), text(class_text), int(bucket), int(count + 1)],
        )
        .is_ok()
    }
} // impl Store

fn pairing_from_row(vault_id: VaultId, pairing_id: PairingId, row: &Row) -> Option<PairingRecord> {
    let state = match as_text(&row[5])?.as_str() {
        "pake_started" => PairingState::PakeStarted,
        "joined" => PairingState::Joined,
        "approved" => PairingState::Approved,
        _ => PairingState::Open,
    };
    Some(PairingRecord {
        vault_id,
        pairing_id,
        expires_at_ms: as_int(&row[0])?,
        join_sealed: as_opt_bytes(&row[1]),
        wrap_sealed: as_opt_bytes(&row[2]),
        hello: as_opt_bytes(&row[3]),
        pake_msg_a: as_opt_bytes(&row[4]),
        state,
    })
}

impl SqlStore {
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
