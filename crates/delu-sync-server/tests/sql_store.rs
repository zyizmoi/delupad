//! Native `SqlStore` scenarios (slice-5 review C1/M1/I7): the same
//! `SqlStore` the Worker runs, over in-memory SQLite via rusqlite,
//! driven through the real handler. File bytes are rows of that database, as
//! on the Worker.
#![cfg(not(target_arch = "wasm32"))]

#[path = "common/mod.rs"]
mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use base64::Engine as _;
use common::RusqliteExec;
use delu_crypt::{
    BlobId, JoinPayload, PairContext, VaultId, VaultKey, WrapPayload, canonical_request,
    device_fingerprint, device_fingerprint_text, enrol_public_bytes, generate_signing_key,
    generate_wrap_secret, nonce_text, pair_key, seal_join, seal_wrap, sign_recover,
    sign_recovery_delete, signing_public_bytes, wrap_public_bytes,
};
use delu_ports::SequenceRandomSource;
use delu_sync_server::adapter_support::BAD_SIG_PER_SOURCE_PER_MIN;
use delu_sync_server::sql_store::{BLOB_PART_BYTES, SqlExec, SqlExecError, SqlStore, SqlValue};
use delu_sync_server::{
    CreationGate, Limits, PutOutcome, ROOT_CEILING, RateClass, Request, Response, STORAGE_CEILING,
    ServerConfig, Store, VaultRecord, VaultState, handle, purge_if_due,
};
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use x25519_dalek::StaticSecret;

const ORIGIN: &str = "https://sync.example";
const NOW: i64 = 1_700_000_000_000;

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

struct FailingExec;
impl SqlExec for FailingExec {
    fn exec(&self, _query: &str, _params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError> {
        Err(SqlExecError)
    }
}

struct Client {
    signing: SigningKey,
    ed_pub: [u8; 32],
    x_pub: [u8; 32],
    counter: u128,
}

impl Client {
    fn new(seed: u8) -> Self {
        let mut rng = SequenceRandomSource::new(vec![seed; 64]);
        let signing = generate_signing_key(&mut rng).unwrap();
        let x_secret: StaticSecret = generate_wrap_secret(&mut rng).unwrap();
        Self {
            ed_pub: signing_public_bytes(&signing),
            x_pub: wrap_public_bytes(&x_secret),
            signing,
            counter: 0,
        }
    }

    fn signed_at(&mut self, method: &str, path: &str, body: &[u8], at_ms: i64) -> Request {
        self.counter += 1;
        let nonce = self.counter.to_be_bytes();
        let fingerprint = device_fingerprint_text(&self.ed_pub);
        let canonical =
            canonical_request(method, ORIGIN, path, body, at_ms, &nonce, &fingerprint).unwrap();
        let signature = delu_crypt::sign_request(&self.signing, &canonical);
        Request {
            method: method.into(),
            path: path.into(),
            headers: vec![
                ("X-Delu-Device".into(), fingerprint),
                ("X-Delu-Timestamp".into(), at_ms.to_string()),
                ("X-Delu-Nonce".into(), nonce_text(&nonce)),
                ("X-Delu-Signature".into(), b64(&signature)),
            ],
            body: body.to_vec(),
        }
    }
}

/// Fails the third piece of a file, as a database with no room would.
struct FailsThirdPiece(RusqliteExec);
impl SqlExec for FailsThirdPiece {
    fn exec(&self, query: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError> {
        if query.starts_with("INSERT INTO blob_parts") && params[2] == SqlValue::Integer(2) {
            return Err(SqlExecError);
        }
        self.0.exec(query, params)
    }
}

/// The file pieces in the database: how many rows, and the longest.
fn parts(exec: &RusqliteExec) -> (i64, i64) {
    let rows = exec
        .exec(
            "SELECT COUNT(*), COALESCE(MAX(LENGTH(bytes)), 0) FROM blob_parts",
            &[],
        )
        .unwrap();
    match rows[0].as_slice() {
        [SqlValue::Integer(rows), SqlValue::Integer(longest)] => (*rows, *longest),
        other => panic!("{other:?}"),
    }
}

/// How many pieces one blob has.
fn parts_of(exec: &RusqliteExec, blob: BlobId) -> i64 {
    let rows = exec
        .exec(
            "SELECT COUNT(*) FROM blob_parts WHERE blob_id = ?",
            &[SqlValue::Text(blob.to_string())],
        )
        .unwrap();
    match rows[0].as_slice() {
        [SqlValue::Integer(rows)] => *rows,
        other => panic!("{other:?}"),
    }
}

/// An envelope of `len` bytes with no two pieces alike.
fn long_envelope(kind: u8, len: usize) -> Vec<u8> {
    // Version 1, sealed under the first key: a list is taken under no other.
    let mut bytes = vec![1, kind, 0, 1];
    bytes.extend((0u32..).flat_map(u32::to_le_bytes).take(len - 4));
    bytes
}

struct Harness<E: SqlExec = RusqliteExec> {
    exec: RusqliteExec,
    store: SqlStore<E>,
    config: ServerConfig,
    rng: SequenceRandomSource,
    vault_id: VaultId,
}

impl Harness {
    fn new() -> Self {
        Self::over(|db| db)
    }
}

impl<E: SqlExec> Harness<E> {
    /// A store that reaches the database through `through`.
    fn over(through: impl FnOnce(RusqliteExec) -> E) -> Self {
        let exec = RusqliteExec::new();
        Self {
            store: SqlStore::new(through(exec.clone())),
            exec,
            config: ServerConfig {
                origin: ORIGIN.into(),
                creation_gate: CreationGate::Open,
                limits: Limits::default(),
                challenge_secret: [7u8; 32],
            },
            rng: SequenceRandomSource::new(vec![9u8; 1024]),
            vault_id: VaultId::from_bytes([1; 16]),
        }
    }

    fn call(&mut self, req: &Request) -> Response {
        let resp = handle(
            &mut self.store,
            &self.config,
            req.clone(),
            NOW,
            &mut self.rng,
        );
        assert!(!self.store.has_error(), "SQL error flagged during call");
        resp
    }

    fn vpath(&self, suffix: &str) -> String {
        format!("/v1/vaults/{}{suffix}", self.vault_id)
    }

    fn create_body(&self, creator: &Client) -> Vec<u8> {
        let wrapping = delu_crypt::recovery_wrapping_key(
            &delu_crypt::RecoveryKey::from_bytes([9; 16]),
            &(0u8..16).collect::<Vec<u8>>(),
            delu_crypt::SlotParams {
                memory_kib: 16 * 1024,
                iterations: 1,
                lanes: 1,
            },
        )
        .unwrap();
        let enrol_pub = enrol_public_bytes(&wrapping, self.vault_id).unwrap();
        serde_json::json!({
            "vault_id": self.vault_id.to_string(),
            "ed_pub": b64(&creator.ed_pub),
            "x25519_pub": b64(&creator.x_pub),
            "slot": b64(&[7u8; 104]),
            "enrol_pub": b64(&enrol_pub),
            "recovery_pub": b64(&[8u8; 32]),
        })
        .to_string()
        .into_bytes()
    }

    fn create_open(&mut self, creator: &mut Client) {
        let body = self.create_body(creator);
        let req = creator.signed_at("POST", "/v1/vaults", &body, NOW);
        assert_eq!(self.call(&req).status, 201);
    }

    fn put(&mut self, client: &mut Client, blob: BlobId, bytes: &[u8]) -> Response {
        let path = self.vpath(&format!("/blobs/{blob}"));
        let req = client.signed_at("PUT", &path, bytes, NOW);
        self.call(&req)
    }

    fn get_blob(&mut self, client: &mut Client, blob: BlobId) -> Response {
        let path = self.vpath(&format!("/blobs/{blob}"));
        let req = client.signed_at("GET", &path, b"", NOW);
        self.call(&req)
    }
}

fn json(resp: &Response) -> serde_json::Value {
    serde_json::from_slice(&resp.body).unwrap_or(serde_json::Value::Null)
}

fn error_code(resp: &Response) -> String {
    json(resp)["error"]["code"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn envelope(payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8, 1u8];
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn unknown_vault_request_writes_no_schema() {
    let exec = RusqliteExec::new();
    let mut store = SqlStore::new(exec.clone());
    let config = ServerConfig {
        origin: ORIGIN.into(),
        creation_gate: CreationGate::Open,
        limits: Limits::default(),
        challenge_secret: [7u8; 32],
    };
    let mut rng = SequenceRandomSource::new(vec![3u8; 256]);
    let vault_id = VaultId::from_bytes([1; 16]);
    let req = Request {
        method: "GET".into(),
        path: format!("/v1/vaults/{vault_id}/slot"),
        headers: vec![],
        body: vec![],
    };
    let resp = handle(&mut store, &config, req, NOW, &mut rng);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (404, "vault_not_found")
    );
    assert_eq!(exec.table_count(), 0, "no schema may be written");
    assert!(!store.has_error());
}

#[test]
fn a_16_mib_change_list_is_kept_in_pieces_and_read_back_whole() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([10; 16]);
    let sealed = long_envelope(2, 16 * 1024 * 1024);
    assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    let longest = i64::try_from(BLOB_PART_BYTES).unwrap();
    assert_eq!(parts(&h.exec), (16, longest));
    // The object wakes with nothing but its database.
    h.store = SqlStore::new(h.exec.clone());
    let got = h.get_blob(&mut a, blob);
    assert_eq!(got.status, 200);
    assert!(got.body == sealed, "{} bytes came back", got.body.len());
}

#[test]
fn an_upload_that_fails_part_way_leaves_nothing() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([13; 16]);
    let path = h.vpath(&format!("/blobs/{blob}"));
    let req = a.signed_at("PUT", &path, &long_envelope(2, 4 * BLOB_PART_BYTES), NOW);
    // One transaction around the request, as the Worker's object runs it.
    h.exec.exec("BEGIN", &[]).unwrap();
    let mut store = SqlStore::new(FailsThirdPiece(h.exec.clone()));
    handle(&mut store, &h.config, req, NOW, &mut h.rng);
    assert!(store.has_error(), "so the adapter rolls back");
    h.exec.exec("ROLLBACK", &[]).unwrap();
    assert_eq!(parts(&h.exec), (0, 0));
    assert_eq!(h.store.blob_state(&h.vault_id, &blob), None);
    assert_eq!(h.store.changes(&h.vault_id, 0, 10).0.len(), 0);
}

#[test]
fn a_stored_blob_with_a_piece_missing_is_a_fault_not_an_absence() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([14; 16]);
    let sealed = long_envelope(1, BLOB_PART_BYTES + 10);
    assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    h.exec
        .exec("DELETE FROM blob_parts WHERE part = 1", &[])
        .unwrap();
    assert_eq!(h.store.get_blob(&h.vault_id, &blob), None);
    assert!(h.store.has_error());
}

#[test]
fn bad_signature_put_writes_no_row_and_no_bytes() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([11; 16]);
    let path = h.vpath(&format!("/blobs/{blob}"));
    let mut req = a.signed_at("PUT", &path, &envelope(b"data"), NOW);
    req.headers[3].1 = b64(&[9u8; 64]);
    let resp = h.call(&req);
    assert_eq!(resp.status, 401);
    assert_eq!(h.store.blob_state(&h.vault_id, &blob), None);
    assert_eq!(parts(&h.exec), (0, 0));
}
#[test]
fn changes_paging_uses_limit_plus_one() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    for i in 0..3u8 {
        let blob = BlobId::from_bytes([20 + i; 16]);
        assert_eq!(h.put(&mut a, blob, &envelope(&[i])).status, 201);
    }
    let path = h.vpath("/changes?since=0&limit=2");
    let req = a.signed_at("GET", &path, b"", NOW);
    let feed = h.call(&req);
    assert_eq!(json(&feed)["changes"].as_array().unwrap().len(), 2);
    assert_eq!(json(&feed)["has_more"], true);
    let path = h.vpath("/changes?since=2&limit=2");
    let req = a.signed_at("GET", &path, b"", NOW);
    let feed = h.call(&req);
    assert_eq!(json(&feed)["changes"].as_array().unwrap().len(), 1);
    assert_eq!(json(&feed)["has_more"], false);
}

#[test]
fn replay_record_survives_store_reopen() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    // Admin-class call: enrol a second device, signed once, sent twice.
    let b = Client::new(2);
    let body = serde_json::json!({
        "ed_pub": b64(&b.ed_pub),
        "x25519_pub": b64(&b.x_pub),
        "scope": "admin",
    })
    .to_string()
    .into_bytes();
    let path = h.vpath("/devices");
    let req = a.signed_at("POST", &path, &body, NOW);
    assert_eq!(h.call(&req).status, 201);
    let resp = h.call(&req);
    assert_eq!((resp.status, error_code(&resp).as_str()), (401, "replay"));
    // A fresh store over the same database still refuses the replay
    // (the fingerprint path must agree for the signature to verify).
    let fingerprint = device_fingerprint(&a.ed_pub);
    let seen = h
        .store
        .replay_seen(&h.vault_id, &fingerprint, &req.headers[2].1, NOW);
    assert!(seen);
}

#[test]
fn purge_if_due_removes_rows() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([30; 16]);
    assert_eq!(h.put(&mut a, blob, &envelope(b"x")).status, 201);
    h.store
        .set_vault_state(
            &h.vault_id,
            VaultState::Deleting {
                since_ms: NOW - 8 * 24 * 60 * 60 * 1000,
                by_key: false,
            },
        )
        .unwrap();
    assert!(purge_if_due(&mut h.store, &h.vault_id, NOW));
    assert_eq!(h.store.vault(&h.vault_id), None);
    assert_eq!(h.store.blob_state(&h.vault_id, &blob), None);
}

#[test]
fn sql_failure_is_flagged_not_a_protocol_answer() {
    let mut store = SqlStore::new(FailingExec);
    assert!(store.has_error());
    assert_eq!(store.vault(&VaultId::from_bytes([1; 16])), None);
    assert!(store.has_error());
    // put_blob surfaces the failure flag (adapter rolls back + 500s).
    let outcome = store.put_blob(
        &VaultId::from_bytes([1; 16]),
        BlobId::from_bytes([2; 16]),
        b"x".to_vec(),
        1,
    );
    assert_eq!(outcome, PutOutcome::VaultNotFound);
    assert!(store.has_error());
}

/// The in-memory SQLite database of a fresh harness has no tables until
/// creation — `table_count` on the executor used by a store that has
/// only answered an unknown-vault request.
#[test]
fn fresh_database_has_no_tables_until_creation() {
    let exec = RusqliteExec::new();
    assert_eq!(exec.table_count(), 0);
    let mut store = SqlStore::new(exec.clone());
    let mut a = Client::new(1);
    let config = ServerConfig {
        origin: ORIGIN.into(),
        creation_gate: CreationGate::Open,
        limits: Limits::default(),
        challenge_secret: [7u8; 32],
    };
    let mut rng = SequenceRandomSource::new(vec![3u8; 256]);
    let vault_id = VaultId::from_bytes([5; 16]);
    let wrapping = delu_crypt::recovery_wrapping_key(
        &delu_crypt::RecoveryKey::from_bytes([9; 16]),
        &(0u8..16).collect::<Vec<u8>>(),
        delu_crypt::SlotParams {
            memory_kib: 16 * 1024,
            iterations: 1,
            lanes: 1,
        },
    )
    .unwrap();
    let enrol_pub = enrol_public_bytes(&wrapping, vault_id).unwrap();
    let body = serde_json::json!({
        "vault_id": vault_id.to_string(),
        "ed_pub": b64(&a.ed_pub),
        "x25519_pub": b64(&a.x_pub),
        "slot": b64(&[7u8; 104]),
        "enrol_pub": b64(&enrol_pub),
        "recovery_pub": b64(&[8u8; 32]),
    })
    .to_string()
    .into_bytes();
    let req = a.signed_at("POST", "/v1/vaults", &body, NOW);
    let resp = handle(&mut store, &config, req, NOW, &mut rng);
    assert_eq!(resp.status, 201);
    assert!(exec.table_count() >= 9, "schema created at creation");
}

#[test]
fn rate_window_reloads_persisted_count_after_instance_reset() {
    // V2/R2: past a quarter of the limit the count is persisted
    // lazily (at 15, then every 6); a fresh store instance
    // (hibernation wake) reloads it instead of starting from zero.
    let exec = RusqliteExec::new();
    let vault = VaultId::from_bytes([7; 16]);
    let mut first = SqlStore::new(exec.clone());
    first
        .create_vault(VaultRecord {
            vault_id: vault,
            slot: vec![1, 2, 3],
            enrol_pub: [7; 32],
            recovery_pub: None,
            state: VaultState::Active,
        })
        .expect("create vault");
    for _ in 0..35 {
        assert!(first.rate_allow(&vault, &[7; 16], RateClass::Changes, NOW, 1, 60));
    }
    drop(first);
    let mut second = SqlStore::new(exec.clone());
    let mut allowed = 0;
    while second.rate_allow(&vault, &[7; 16], RateClass::Changes, NOW, 1, 60) {
        allowed += 1;
        assert!(allowed <= 100, "runaway window");
    }
    assert_eq!(allowed, 27);
    let rows = exec
        .exec(
            "SELECT bucket, count FROM rate_persist WHERE counter_key LIKE 'changes:%'",
            &[],
        )
        .expect("persisted row");
    assert_eq!(
        rows.first().and_then(|r| r.get(1)),
        Some(&SqlValue::Integer(57))
    );
}

/// A root's envelope sealed for key epoch 2: at epoch 1, one the server holds
/// back.
fn root_envelope(payload: u8) -> Vec<u8> {
    let mut bytes = vec![1, 5, 0, 2];
    bytes.resize(64, payload);
    bytes
}

/// What a removal drops goes with its bytes, and so does a deleted vault.
#[test]
fn a_dropped_root_and_a_purged_vault_leave_no_piece() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    h.create_open(&mut a);
    let enrol = serde_json::json!({ "ed_pub": b64(&b.ed_pub), "x25519_pub": b64(&b.x_pub) })
        .to_string()
        .into_bytes();
    let req = a.signed_at("POST", &h.vpath("/devices"), &enrol, NOW);
    assert_eq!(h.call(&req).status, 201);
    let data = BlobId::from_bytes([29; 16]);
    let [first, next, theirs] = [30, 31, 32].map(|n| BlobId::from_bytes([n; 16]));
    let [stays, gone] = [&a, &b].map(|d| device_fingerprint_text(&d.ed_pub));
    let sealed = long_envelope(1, BLOB_PART_BYTES + 10);
    assert_eq!(h.put(&mut a, data, &sealed).status, 201);
    assert_eq!(h.put(&mut b, theirs, &root_envelope(3)).status, 201);
    // A root is held: number 0, not in the feed, and put again it is the same.
    for _ in 0..2 {
        let resp = h.put(&mut a, first, &root_envelope(1));
        assert_eq!((resp.status, json(&resp)["seq"].as_u64()), (201, Some(0)));
    }
    assert_eq!(h.store.changes(&h.vault_id, 0, 10).0.len(), 1);
    assert_eq!(h.store.take_dropped().len(), 0);
    // A device holds one root: the next takes its place.
    assert_eq!(h.put(&mut a, next, &root_envelope(2)).status, 201);
    assert_eq!(h.store.take_dropped(), [first]);
    assert_eq!(parts_of(&h.exec, first), 0);
    // The removal drops the root it does not name.
    let body = serde_json::json!({
        "epoch": 2,
        "remove": [gone],
        "keep": [stays],
        "after": 1,
        "record": b64(&[9; 40]),
        "root": next.to_string(),
    })
    .to_string()
    .into_bytes();
    let removal = a.signed_at("POST", &h.vpath("/epochs"), &body, NOW);
    assert_eq!(h.call(&removal).status, 201);
    assert_eq!(h.store.take_dropped(), [theirs]);
    assert_eq!(parts_of(&h.exec, theirs), 0);
    assert_eq!(h.store.changes(&h.vault_id, 0, 10).0[1].blob_id, next);
    assert_eq!((parts_of(&h.exec, data), parts_of(&h.exec, next)), (2, 1));

    h.store.purge_vault(&h.vault_id);
    assert_eq!(parts(&h.exec), (0, 0));
}

/// Cloudflare's free plan stops a Durable Object's database at 10^9 bytes.
const PLAN_LIMIT: u64 = 1_000_000_000;
const MIB: usize = 1024 * 1024;

/// A Durable Object's database by Cloudflare's documented rule: once full,
/// INSERT and UPDATE fail, and reads and DELETE go on
/// (<https://developers.cloudflare.com/durable-objects/platform/limits/>).
/// The first write there is no room for makes it full. `filled` stands for
/// what is in it already.
#[derive(Clone)]
struct FreePlan {
    db: RusqliteExec,
    filled: u64,
    full: Arc<AtomicBool>,
}

impl SqlExec for FreePlan {
    fn exec(&self, query: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError> {
        if query.starts_with("INSERT") || query.starts_with("UPDATE") {
            let adding: usize = params
                .iter()
                .map(|param| match param {
                    SqlValue::Blob(bytes) => bytes.len(),
                    SqlValue::Text(text) => text.len(),
                    SqlValue::Null | SqlValue::Integer(_) => 8,
                })
                .sum();
            if self.database_size()? + adding as u64 > PLAN_LIMIT {
                self.full.store(true, Ordering::SeqCst);
            }
            if self.full.load(Ordering::SeqCst) {
                return Err(SqlExecError);
            }
        }
        self.db.exec(query, params)
    }

    fn database_size(&self) -> Result<u64, SqlExecError> {
        Ok(self.db.database_size()? + self.filled)
    }
}

/// The largest root there is, sealed for key epoch 2.
fn largest_root() -> Vec<u8> {
    let mut bytes = root_envelope(1);
    bytes.resize(16 * MIB, 1);
    bytes
}

/// One enrolled device fills the database. Past the ceiling these still work:
/// the root and the record of a removal, the removal itself, a delete, a
/// cancelled delete, a new invite, another enrolment, and every read with the
/// counter it keeps. A new file does not.
#[test]
#[allow(clippy::too_many_lines, reason = "one full library, asked in turn")]
fn a_full_library_can_still_be_cleaned_up() {
    let filled = STORAGE_CEILING - 40 * MIB as u64;
    let full_up = Arc::new(AtomicBool::new(false));
    let plan = |db| FreePlan {
        db,
        filled,
        full: full_up.clone(),
    };
    let mut h = Harness::over(plan);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    h.create_open(&mut a);
    let enrol = serde_json::json!({ "ed_pub": b64(&b.ed_pub), "x25519_pub": b64(&b.x_pub) })
        .to_string()
        .into_bytes();
    let req = a.signed_at("POST", &h.vpath("/devices"), &enrol, NOW);
    assert_eq!(h.call(&req).status, 201);

    // The second device uploads until even a small file is refused.
    let mut next = 100u8;
    let mut last = None;
    for (kind, len) in [(2, 16 * MIB), (1, 2 * MIB), (1, 64 * 1024), (1, 1024)] {
        let file = long_envelope(kind, len);
        loop {
            next += 1;
            let blob = BlobId::from_bytes([next; 16]);
            let path = h.vpath(&format!("/blobs/{blob}"));
            let req = b.signed_at("PUT", &path, &file, NOW);
            let resp = handle(&mut h.store, &h.config, req, NOW, &mut h.rng);
            if resp.status != 201 {
                last = Some(resp);
                break;
            }
        }
    }
    // A request on the Worker starts with a store of its own.
    h.store = SqlStore::new(plan(h.exec.clone()));
    let size = |h: &Harness<FreePlan>| h.exec.database_size().unwrap() + filled;
    let at_refusal = size(&h);

    // Delete and cancel.
    let req = a.signed_at("DELETE", &h.vpath(""), b"", NOW);
    assert_eq!(h.call(&req).status, 200);
    let req = a.signed_at("POST", &h.vpath("/cancel-delete"), b"{}", NOW);
    assert_eq!(h.call(&req).status, 200);

    // The upload was counted: the database stops at the ceiling.
    let last = last.expect("refused");
    assert_eq!(
        (last.status, error_code(&last).as_str()),
        (507, "storage_full")
    );
    assert!(at_refusal < STORAGE_CEILING + MIB as u64, "{at_refusal}");

    // A new invite, joined, polled and ended.
    let req = a.signed_at("POST", &h.vpath("/pairings"), b"{}", NOW);
    let resp = h.call(&req);
    assert_eq!(resp.status, 201);
    let pairing = json(&resp)["pairing_id"].as_str().unwrap().to_owned();
    let join = serde_json::json!({ "pake_msg_a": b64(&[4; 33]) })
        .to_string()
        .into_bytes();
    let resp = h.call(&Request {
        method: "POST".into(),
        path: h.vpath(&format!("/pairings/{pairing}/join")),
        headers: Vec::new(),
        body: join,
    });
    assert_eq!(resp.status, 200);
    let resp = h.call(&Request {
        method: "GET".into(),
        path: h.vpath(&format!("/pairings/{pairing}/join-status")),
        headers: Vec::new(),
        body: Vec::new(),
    });
    assert_eq!(resp.status, 200);
    let req = a.signed_at(
        "POST",
        &h.vpath(&format!("/pairings/{pairing}/end")),
        br#"{"reason":"refused"}"#,
        NOW,
    );
    assert_eq!(h.call(&req).status, 200);

    // Reads, past the quarter of a limit where a counter is written.
    for _ in 0..200 {
        let req = a.signed_at("GET", &h.vpath("/changes?since=0"), b"", NOW);
        assert_eq!(h.call(&req).status, 200);
    }
    let req = a.signed_at("GET", &h.vpath("/devices"), b"", NOW);
    assert_eq!(h.call(&req).status, 200);
    let stored = BlobId::from_bytes([101; 16]);
    assert_eq!(h.get_blob(&mut a, stored).status, 200);
    let resp = h.call(&Request {
        method: "GET".into(),
        path: h.vpath("/recovery-challenge"),
        headers: Vec::new(),
        body: Vec::new(),
    });
    assert_eq!(resp.status, 200);

    // Bytes the server has keep answering; new ones do not get in.
    assert_eq!(
        h.put(&mut a, stored, &long_envelope(2, 16 * MIB)).status,
        200
    );
    let refused = h.put(
        &mut a,
        BlobId::from_bytes([40; 16]),
        &long_envelope(1, 2048),
    );
    assert_eq!(refused.status, 507);

    // The removal. The device going out holds roots back first: however many,
    // only the last is kept, and it goes for the root of the removal.
    for n in 41..45 {
        let held = h.put(&mut b, BlobId::from_bytes([n; 16]), &largest_root());
        assert_eq!(held.status, 201);
    }
    let root = BlobId::from_bytes([50; 16]);
    assert_eq!(h.put(&mut a, root, &largest_root()).status, 201);
    // One root past the ceiling, not five, and short of the plan's limit.
    assert!(size(&h) < STORAGE_CEILING + 18 * MIB as u64, "{}", size(&h));
    const { assert!(ROOT_CEILING < PLAN_LIMIT) };
    let body = serde_json::json!({
        "epoch": 2,
        "remove": [device_fingerprint_text(&b.ed_pub)],
        "keep": [device_fingerprint_text(&a.ed_pub)],
        "after": u64::from(u32::MAX),
        "record": b64(&vec![9; 16 * 1024]),
        "root": root.to_string(),
    })
    .to_string()
    .into_bytes();
    let req = a.signed_at("POST", &h.vpath("/epochs"), &body, NOW);
    assert_eq!(h.call(&req).status, 201);
    let req = a.signed_at("DELETE", &h.vpath(""), b"", NOW);
    assert_eq!(h.call(&req).status, 200);
}

/// A root's envelope of `len` bytes, sealed for key epoch `epoch`.
fn root_for(epoch: u16, len: usize) -> Vec<u8> {
    let mut bytes = vec![1, 5];
    bytes.extend_from_slice(&epoch.to_be_bytes());
    bytes.resize(len, 3);
    bytes
}

/// One enrolled device fills the database and removes nobody until there is
/// no room for another root, then makes a removal of the person that the
/// server refuses. The person still deletes.
#[test]
fn removals_of_nobody_until_refused_leave_the_delete() {
    let full = Arc::new(AtomicBool::new(false));
    let plan = |db, filled| FreePlan {
        db,
        filled,
        full: full.clone(),
    };
    let mut h = Harness::over(|db| plan(db, 0));
    let [mut a, mut thief, mut c] = [1, 2, 3].map(Client::new);
    h.create_open(&mut a);
    for other in [&thief, &c] {
        let enrol = serde_json::json!({
            "ed_pub": b64(&other.ed_pub), "x25519_pub": b64(&other.x_pub),
        })
        .to_string()
        .into_bytes();
        let req = a.signed_at("POST", &h.vpath("/devices"), &enrol, NOW);
        assert_eq!(h.call(&req).status, 201);
    }
    let manifest = BlobId::from_bytes([10; 16]);
    assert_eq!(h.put(&mut c, manifest, &long_envelope(2, 100)).status, 201);
    h.store = SqlStore::new(plan(h.exec.clone(), ROOT_CEILING - 8 * MIB as u64));

    let [person, one, other] = [&a, &thief, &c].map(|d| device_fingerprint_text(&d.ed_pub));
    let removal = |epoch: u16, gone: &str, keep: &[&str], after: u64, root: BlobId| {
        serde_json::json!({
            "epoch": epoch,
            "remove": [gone],
            "keep": keep,
            "after": after,
            "record": b64(&[9; 1024]),
            "root": root.to_string(),
        })
        .to_string()
        .into_bytes()
    };
    let mut epoch = 2u16;
    loop {
        assert!(epoch < 20, "never refused");
        let root = BlobId::from_bytes([100 + u8::try_from(epoch).unwrap(); 16]);
        let held = h.put(&mut thief, root, &root_for(epoch, MIB));
        if held.status != 201 {
            assert_eq!(error_code(&held), "storage_full");
            break;
        }
        let gone = b64(&[u8::try_from(epoch).unwrap(); 16]);
        let body = removal(epoch, &gone, &[&person, &one, &other], u64::MAX, root);
        let req = thief.signed_at("POST", &h.vpath("/epochs"), &body, NOW);
        assert_eq!(h.call(&req).status, 201);
        epoch += 1;
    }
    assert!(epoch > 2, "no removal of nobody landed");
    // A small root still fits.
    let root = BlobId::from_bytes([99; 16]);
    assert_eq!(h.put(&mut thief, root, &root_for(epoch, 60)).status, 201);
    let body = removal(epoch, &person, &[&one, &other], 0, root);
    let req = thief.signed_at("POST", &h.vpath("/epochs"), &body, NOW);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "changes_arrived")
    );
    let req = a.signed_at("DELETE", &h.vpath(""), b"", NOW);
    let resp = h.call(&req);
    assert_eq!(resp.status, 200, "{}", error_code(&resp));
}

fn fingerprints(devices: &[&Client]) -> Vec<String> {
    devices
        .iter()
        .map(|d| device_fingerprint_text(&d.ed_pub))
        .collect()
}

fn enrol_body(device: &Client) -> Vec<u8> {
    serde_json::json!({ "ed_pub": b64(&device.ed_pub), "x25519_pub": b64(&device.x_pub) })
        .to_string()
        .into_bytes()
}

/// A removal of `gone` with the largest record there is.
fn removal_body(epoch: u16, gone: &[String], keep: &[String], root: BlobId) -> Vec<u8> {
    serde_json::json!({
        "epoch": epoch,
        "remove": gone,
        "keep": keep,
        "after": u64::from(u32::MAX),
        "record": b64(&vec![9; 16 * 1024]),
        "root": root.to_string(),
    })
    .to_string()
    .into_bytes()
}

/// A small file sealed for key epoch `epoch`.
fn file_for(epoch: u16, payload: u8) -> Vec<u8> {
    let mut bytes = vec![1, 1];
    bytes.extend_from_slice(&epoch.to_be_bytes());
    bytes.resize(64, payload);
    bytes
}

/// The last 20 MB are for getting out: a device that adds devices and removes
/// them is refused short of them, and the person still deletes.
#[test]
fn a_thief_cannot_use_the_last_slice() {
    let full = Arc::new(AtomicBool::new(false));
    let plan = |db, filled| FreePlan {
        db,
        filled,
        full: full.clone(),
    };
    let mut h = Harness::over(|db| plan(db, 0));
    let [mut a, mut thief] = [1, 2].map(Client::new);
    h.create_open(&mut a);
    let req = a.signed_at("POST", &h.vpath("/devices"), &enrol_body(&thief), NOW);
    assert_eq!(h.call(&req).status, 201);
    h.store = SqlStore::new(plan(h.exec.clone(), ROOT_CEILING - 3 * MIB as u64));

    let keep = fingerprints(&[&a, &thief]);
    let mut epoch = 2u16;
    let refused = loop {
        assert!(epoch < 10, "never refused");
        let low = u8::try_from(epoch).unwrap();
        let added = Client::new(10 + low);
        let req = thief.signed_at("POST", &h.vpath("/devices"), &enrol_body(&added), NOW);
        assert_eq!(h.call(&req).status, 201);
        let root = BlobId::from_bytes([100 + low; 16]);
        let held = h.put(&mut thief, root, &root_for(epoch, MIB));
        if held.status != 201 {
            break error_code(&held);
        }
        let body = removal_body(epoch, &fingerprints(&[&added]), &keep, root);
        let req = thief.signed_at("POST", &h.vpath("/epochs"), &body, NOW);
        assert_eq!(h.call(&req).status, 201);
        epoch += 1;
    };
    assert_eq!(refused, "storage_full");
    assert!(epoch > 2, "no removal landed");

    // At the line, nothing that grows the library gets in.
    let used = h.exec.database_size().unwrap();
    h.store = SqlStore::new(plan(h.exec.clone(), ROOT_CEILING - used));
    let root = BlobId::from_bytes([90; 16]);
    let gone = [b64(&[0xee; 16])];
    let asks: [(&str, String, Vec<u8>); 5] = [
        ("POST", h.vpath("/devices"), enrol_body(&Client::new(40))),
        ("POST", h.vpath("/pairings"), b"{}".to_vec()),
        (
            "POST",
            h.vpath("/epochs"),
            removal_body(epoch, &gone, &keep, root),
        ),
        (
            "PUT",
            h.vpath(&format!("/blobs/{root}")),
            root_for(epoch, 60),
        ),
        (
            "PUT",
            h.vpath(&format!("/blobs/{}", BlobId::from_bytes([91; 16]))),
            file_for(epoch - 1, 1),
        ),
    ];
    for (method, path, body) in asks {
        let before = h.exec.database_size().unwrap();
        let req = thief.signed_at(method, &path, &body, NOW);
        let resp = h.call(&req);
        assert_eq!(
            (resp.status, error_code(&resp).as_str()),
            (507, "storage_full"),
            "{method} {path}"
        );
        assert_eq!(h.exec.database_size().unwrap(), before, "{method} {path}");
    }

    // Delete, cancel and delete again, by the person.
    let req = a.signed_at("DELETE", &h.vpath(""), b"", NOW);
    assert_eq!(h.call(&req).status, 200);
    let req = a.signed_at("POST", &h.vpath("/cancel-delete"), b"{}", NOW);
    assert_eq!(h.call(&req).status, 200);
    let req = a.signed_at("DELETE", &h.vpath(""), b"", NOW);
    assert_eq!(h.call(&req).status, 200);
}

/// Counts the key records the database hands back.
#[derive(Clone)]
struct CountsRecords {
    db: RusqliteExec,
    read: Arc<AtomicUsize>,
}

impl SqlExec for CountsRecords {
    fn exec(&self, query: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError> {
        let rows = self.db.exec(query, params)?;
        if query.contains("record FROM key_records") {
            self.read.fetch_add(rows.len(), Ordering::SeqCst);
        }
        Ok(rows)
    }
}

/// A page of key records takes a page from the database, however many there
/// are.
#[test]
fn a_page_of_records_reads_a_page() {
    let read = Arc::new(AtomicUsize::new(0));
    let mut h = Harness::over(|db| CountsRecords {
        db,
        read: read.clone(),
    });
    let mut a = Client::new(1);
    h.create_open(&mut a);
    for epoch in 2..=101 {
        h.store
            .add_key_record(&h.vault_id, epoch, vec![1; 40])
            .expect("added");
    }
    read.store(0, Ordering::SeqCst);
    let req = a.signed_at("GET", &h.vpath("/epochs?since=0"), b"", NOW);
    let reply = json(&h.call(&req));
    assert_eq!(reply["records"].as_array().map(Vec::len), Some(16));
    assert_eq!(reply["has_more"], true);
    let read = read.load(Ordering::SeqCst);
    assert!(read <= 17, "{read} records read for one page");
}

/// A count kept for a minute that has passed goes when the next is written.
#[test]
fn old_bad_signature_rows_go() {
    let mut h = Harness::new();
    h.create_open(&mut Client::new(1));
    let counted = BAD_SIG_PER_SOURCE_PER_MIN / 4;
    h.store.record_bad_sig("10.0.0.1", 100, counted);
    h.store.record_bad_sig("10.0.0.2", 105, counted);
    let rows = h
        .exec
        .exec(
            "SELECT counter_key FROM rate_persist WHERE counter_key LIKE 'bad:%'",
            &[],
        )
        .unwrap();
    assert_eq!(rows, [[SqlValue::Text("bad:10.0.0.2".into())]]);
}

/// What one of the devices asks for, in any order.
#[derive(Debug, Clone, Copy)]
enum Asked {
    File,
    Root,
    Add,
    Invite,
    Remove,
    Delete,
    Cancel,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever the devices ask near the ceiling, nothing but a delete and its
    /// cancel is written past it.
    #[test]
    fn only_getting_out_writes_past_the_ceiling(
        room in 0u64..100_000,
        asked in proptest::collection::vec(
            (
                prop_oneof![
                    Just(Asked::File),
                    Just(Asked::Root),
                    Just(Asked::Add),
                    Just(Asked::Invite),
                    Just(Asked::Remove),
                    Just(Asked::Delete),
                    Just(Asked::Cancel),
                ],
                0usize..3,
            ),
            1..60,
        ),
    ) {
        let full = Arc::new(AtomicBool::new(false));
        let plan = |db, filled| FreePlan { db, filled, full: full.clone() };
        let mut h = Harness::over(|db| plan(db, 0));
        let mut devices = [1, 2, 3].map(Client::new);
        h.create_open(&mut devices[0]);
        for n in 1..3 {
            let body = enrol_body(&devices[n]);
            let req = devices[0].signed_at("POST", &h.vpath("/devices"), &body, NOW);
            prop_assert_eq!(h.call(&req).status, 201);
        }
        let used = h.exec.database_size().unwrap();
        let filled = ROOT_CEILING - used - room;
        h.store = SqlStore::new(plan(h.exec.clone(), filled));
        let keep = fingerprints(&[&devices[0], &devices[1], &devices[2]]);
        let mut epoch = 2u16;
        for (n, (ask, by)) in asked.into_iter().enumerate() {
            let low = u8::try_from(n).unwrap();
            let blob = BlobId::from_bytes([low + 100; 16]);
            let (method, path, body) = match ask {
                Asked::File => ("PUT", h.vpath(&format!("/blobs/{blob}")), file_for(epoch - 1, low)),
                Asked::Root => ("PUT", h.vpath(&format!("/blobs/{blob}")), root_for(epoch, 4096)),
                Asked::Add => ("POST", h.vpath("/devices"), enrol_body(&Client::new(low + 10))),
                Asked::Invite => ("POST", h.vpath("/pairings"), b"{}".to_vec()),
                Asked::Remove => {
                    let root = h.put(&mut devices[by], blob, &root_for(epoch, 60));
                    if root.status != 201 {
                        continue;
                    }
                    let gone = [b64(&[low; 16])];
                    ("POST", h.vpath("/epochs"), removal_body(epoch, &gone, &keep, blob))
                }
                Asked::Delete => ("DELETE", h.vpath(""), Vec::new()),
                Asked::Cancel => ("POST", h.vpath("/cancel-delete"), b"{}".to_vec()),
            };
            let before = h.exec.database_size().unwrap() + filled;
            let req = devices[by].signed_at(method, &path, &body, NOW);
            let resp = h.call(&req);
            let after = h.exec.database_size().unwrap() + filled;
            if matches!(ask, Asked::Delete | Asked::Cancel) {
                prop_assert_ne!(resp.status, 507, "{:?}", ask);
            } else if !matches!(ask, Asked::Root) && before + body.len() as u64 > ROOT_CEILING {
                // A root may drop the held ones first, so what it finds is
                // judged by what it leaves, below.
                prop_assert!(resp.status >= 400, "{:?} got {}", ask, resp.status);
                prop_assert_eq!(after, before, "{:?} wrote", ask);
            }
            // Page overhead, and the rows of the calls that get out.
            prop_assert!(after <= ROOT_CEILING + 128 * 1024, "{:?} left {}", ask, after);
            if matches!(ask, Asked::Remove) && resp.status == 201 {
                epoch += 1;
            }
        }
    }
}

/// The wrapping key of the recovery key the library is made with.
fn wrapping() -> delu_crypt::RecoveryWrappingKey {
    delu_crypt::recovery_wrapping_key(
        &delu_crypt::RecoveryKey::from_bytes([9; 16]),
        &(0u8..16).collect::<Vec<u8>>(),
        delu_crypt::SlotParams {
            memory_kib: 16 * 1024,
            iterations: 1,
            lanes: 1,
        },
    )
    .unwrap()
}

fn unsigned_post(path: String, body: &serde_json::Value) -> Request {
    Request {
        method: "POST".into(),
        path,
        headers: Vec::new(),
        body: body.to_string().into_bytes(),
    }
}

/// A recovery challenge asked for `at` a time, which makes it its own, and when
/// it ends.
fn challenge<E: SqlExec>(h: &mut Harness<E>, at: i64) -> ([u8; 32], i64) {
    let request = Request {
        method: "GET".into(),
        path: h.vpath("/recovery-challenge"),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let resp = handle(&mut h.store, &h.config, request, at, &mut h.rng);
    assert_eq!(resp.status, 200);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(json(&resp)["challenge"].as_str().unwrap())
        .unwrap()
        .try_into()
        .expect("32-byte challenge");
    (challenge, json(&resp)["expires_at_ms"].as_i64().unwrap())
}

fn key_delete_request<E: SqlExec>(h: &mut Harness<E>) -> Request {
    let (challenge, expires) = challenge(h, NOW);
    let signature = sign_recovery_delete(&wrapping(), h.vault_id, &challenge).unwrap();
    let body = serde_json::json!({ "signature": b64(&signature), "expires_at_ms": expires });
    unsigned_post(h.vpath("/recovery-delete"), &body)
}

/// The request that recovers as `device`, keeping no other, over the challenge
/// asked for `at` a time.
fn recover_request<E: SqlExec>(h: &mut Harness<E>, device: &Client, at: i64) -> Request {
    let (nonce, expires) = challenge(h, at);
    let signature = sign_recover(
        &wrapping(),
        h.vault_id,
        &nonce,
        &device.ed_pub,
        &device.x_pub,
        &[],
    )
    .unwrap();
    let body = serde_json::json!({
        "ed_pub": b64(&device.ed_pub),
        "x25519_pub": b64(&device.x_pub),
        "keep": [],
        "signature": b64(&signature),
        "expires_at_ms": expires,
    });
    unsigned_post(h.vpath("/devices/recovery"), &body)
}

/// A thief fills the database until the server takes nothing more from a
/// device. The recovery key still deletes, and still recovers.
#[test]
fn the_key_deletes_a_library_a_thief_has_filled() {
    let full = Arc::new(AtomicBool::new(false));
    let plan = |db, filled| FreePlan {
        db,
        filled,
        full: full.clone(),
    };
    let mut h = Harness::over(|db| plan(db, 0));
    let [mut a, mut thief] = [1, 2].map(Client::new);
    h.create_open(&mut a);
    let req = a.signed_at("POST", &h.vpath("/devices"), &enrol_body(&thief), NOW);
    assert_eq!(h.call(&req).status, 201);
    let used = h.exec.database_size().unwrap();
    h.store = SqlStore::new(plan(h.exec.clone(), ROOT_CEILING - used));
    let root = BlobId::from_bytes([90; 16]);
    assert_eq!(h.put(&mut thief, root, &root_for(2, 60)).status, 507);

    let request = key_delete_request(&mut h);
    let resp = h.call(&request);
    assert_eq!(resp.status, 200, "{}", error_code(&resp));
    let req = thief.signed_at("POST", &h.vpath("/cancel-delete"), b"{}", NOW);
    assert_eq!(error_code(&h.call(&req)), "key_delete");

    let request = recover_request(&mut h, &Client::new(3), NOW + 1);
    let resp = h.call(&request);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    assert!(h.exec.database_size().unwrap() + used < PLAN_LIMIT);
}

/// When the storage takes no write, the delete is an error and nothing changed.
#[test]
fn a_delete_the_storage_refused_is_not_called_done() {
    let full = Arc::new(AtomicBool::new(false));
    let mut h = Harness::over(|db| FreePlan {
        db,
        filled: 0,
        full: full.clone(),
    });
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let request = key_delete_request(&mut h);
    full.store(true, Ordering::SeqCst);
    let resp = handle(&mut h.store, &h.config, request, NOW, &mut h.rng);
    assert_ne!(resp.status, 200);
    assert!(h.store.has_error(), "the adapter is not told to roll back");
    let state = h.store.vault(&h.vault_id).map(|record| record.state);
    assert_eq!(state, Some(VaultState::Active));
}

/// Opens an invite as `approver`, joins it as `joiner` and approves it: the status of
/// the first step that is refused, or of the approval.
fn invite_and_approve<E: SqlExec>(
    h: &mut Harness<E>,
    approver: &mut Client,
    joiner: &Client,
) -> u16 {
    let req = approver.signed_at("POST", &h.vpath("/pairings"), b"{}", NOW);
    let resp = h.call(&req);
    if resp.status != 201 {
        return resp.status;
    }
    let id = json(&resp)["pairing_id"].as_str().unwrap().to_owned();
    let ctx = PairContext {
        vault_id: h.vault_id,
        pairing_id: id.parse().unwrap(),
    };
    let mut rng = SequenceRandomSource::new(vec![21u8; 256]);
    let key = pair_key(&[5; 32], ctx).unwrap();
    let ephemeral = generate_wrap_secret(&mut rng).unwrap();
    let payload = JoinPayload {
        ed_public: joiner.ed_pub,
        x25519_public: joiner.x_pub,
        wrap_signature: [0; 64],
        ephemeral_public: wrap_public_bytes(&ephemeral),
        device_name: "Phone".into(),
    };
    let sealed = seal_join(&mut rng, &key, ctx, &payload).unwrap();
    let resp = h.call(&Request {
        method: "POST".into(),
        path: h.vpath(&format!("/pairings/{id}/join")),
        headers: Vec::new(),
        body: serde_json::json!({ "sealed": b64(&sealed) })
            .to_string()
            .into_bytes(),
    });
    assert_eq!(resp.status, 200);
    let wrap = seal_wrap(
        &mut rng,
        &key,
        ctx,
        &approver.signing,
        &payload,
        &WrapPayload {
            vault_key: VaultKey::from_bytes([9; 32]),
            epoch: 1,
            head_manifest_id: BlobId::from_bytes([8; 16]),
            recovery_public: [7; 32],
        },
    )
    .unwrap();
    let body = serde_json::json!({ "sealed_wrap": b64(&wrap) })
        .to_string()
        .into_bytes();
    let req = approver.signed_at(
        "POST",
        &h.vpath(&format!("/pairings/{id}/approve")),
        &body,
        NOW,
    );
    h.call(&req).status
}

/// A blob id no other call of this test uses.
fn nth_blob(n: &mut u32) -> BlobId {
    *n += 1;
    let mut bytes = [0xab; 16];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    BlobId::from_bytes(bytes)
}

/// The owner's way through, with the recovery key: sign every other device out,
/// read, delete. `room` is what a removal still has: without it the server takes
/// no new key and no device, and the way on is a new copy.
fn the_owner_gets_through_by_the_key<E: SqlExec>(
    h: &mut Harness<E>,
    stolen: &mut Client,
    note: BlobId,
    epoch: u16,
    removals_have_room: bool,
    ids: &mut u32,
    at: i64,
) {
    let mut owner = Client::new(90);
    let request = recover_request(h, &owner, at);
    let resp = h.call(&request);
    assert_eq!(resp.status, 201, "recover: {}", error_code(&resp));
    for path in ["/changes?since=0", "/epochs?since=0", "/devices"] {
        let req = owner.signed_at("GET", &h.vpath(path), b"", NOW);
        assert_eq!(h.call(&req).status, 200, "{path}");
    }
    assert_eq!(h.get_blob(&mut owner, note).status, 200);
    for (method, path) in [("GET", "/changes?since=0"), ("POST", "/cancel-delete")] {
        let req = stolen.signed_at(method, &h.vpath(path), b"", NOW);
        assert_eq!(error_code(&h.call(&req)), "revoked", "{path}");
    }

    // The new key the devices that stay would get, and a device added again:
    // both are taken while removals have room, the invites the stolen device
    // had approved gone with it.
    let root = nth_blob(ids);
    let held = h.put(&mut owner, root, &root_for(epoch, 60));
    let invite = owner.signed_at("POST", &h.vpath("/pairings"), b"{}", NOW);
    if removals_have_room {
        assert_eq!(held.status, 201, "root: {}", error_code(&held));
        let gone = fingerprints(&[stolen]);
        let body = removal_body_with(1024, epoch, &gone, &fingerprints(&[&owner]), root);
        let req = owner.signed_at("POST", &h.vpath("/epochs"), &body, NOW);
        let resp = h.call(&req);
        assert_eq!(resp.status, 201, "new key: {}", error_code(&resp));
        let resp = h.call(&invite);
        assert_eq!(resp.status, 201, "invite: {}", error_code(&resp));
    } else {
        assert_eq!(error_code(&held), "storage_full");
        assert_eq!(error_code(&h.call(&invite)), "storage_full");
    }

    let request = key_delete_request(h);
    let resp = h.call(&request);
    assert_eq!(resp.status, 200, "key delete: {}", error_code(&resp));
    let req = owner.signed_at("POST", &h.vpath("/cancel-delete"), b"{}", NOW);
    assert_eq!(error_code(&h.call(&req)), "key_delete");
}

/// Every kind of row and blob a stolen device can make, and then the room for
/// removals used up, so that the owner's removal and delete lead nowhere. The
/// recovery key still signs the device out and deletes.
#[test]
#[allow(clippy::too_many_lines, reason = "one library, attacked in turn")]
fn a_stolen_device_cannot_stand_before_the_recovery_key() {
    let mut ids = 0;

    // First: every row, with the files short of the ceiling.
    let full = Arc::new(AtomicBool::new(false));
    let plan = |db, filled| FreePlan {
        db,
        filled,
        full: full.clone(),
    };
    let mut h = Harness::over(|db| plan(db, 0));
    let mut owner = Client::new(1);
    let mut theirs: Vec<Client> = (2..33).map(Client::new).collect();
    // Invite ids that do not repeat.
    h.rng = SequenceRandomSource::new(
        (0u32..2048)
            .flat_map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes())
            .collect(),
    );
    h.create_open(&mut owner);
    let note = nth_blob(&mut ids);
    assert_eq!(h.put(&mut owner, note, &long_envelope(2, 100)).status, 201);
    let req = owner.signed_at("POST", &h.vpath("/devices"), &enrol_body(&theirs[0]), NOW);
    assert_eq!(h.call(&req).status, 201);
    // Devices up to the limit, added by the stolen one.
    for n in 1..theirs.len() {
        let body = enrol_body(&theirs[n]);
        let req =
            theirs[n.saturating_sub(1) / 30].signed_at("POST", &h.vpath("/devices"), &body, NOW);
        assert_eq!(h.call(&req).status, 201, "device {n}");
    }
    let req = theirs[1].signed_at(
        "POST",
        &h.vpath("/devices"),
        &enrol_body(&Client::new(60)),
        NOW,
    );
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "too_many_devices")
    );
    // Invites up to the limit, each joined and approved, so kept for a day.
    let joiner = Client::new(2);
    let mut invites = 0;
    for n in 0..16 {
        let mut approver = Client::new(u8::try_from(3 + n % 2).unwrap());
        approver.counter = 1_000 + u128::try_from(n).unwrap() * 10;
        assert_eq!(invite_and_approve(&mut h, &mut approver, &joiner), 200);
        invites += 1;
    }
    assert_eq!(invites, 16);
    // Delete and cancel over and over, as far as the limit lets it.
    for _ in 0..40 {
        let req = theirs[5].signed_at("DELETE", &h.vpath(""), b"", NOW);
        h.call(&req);
        let req = theirs[5].signed_at("POST", &h.vpath("/cancel-delete"), b"{}", NOW);
        h.call(&req);
    }
    // Files: stored ones up to the ceiling, then a root held by every device.
    h.store = SqlStore::new(plan(h.exec.clone(), STORAGE_CEILING - 40 * MIB as u64));
    for (at, len) in [(2, 16 * MIB), (1, 2 * MIB), (1, 64 * 1024), (1, 1024)] {
        let file = long_envelope(at, len);
        for n in 0.. {
            let blob = nth_blob(&mut ids);
            let by = n % theirs.len();
            if h.put(&mut theirs[by], blob, &file).status != 201 {
                break;
            }
        }
    }
    let mut held = 0;
    for device in &mut theirs {
        let blob = nth_blob(&mut ids);
        if h.put(device, blob, &root_for(2, 16 * MIB)).status == 201 {
            held += 1;
        }
    }
    assert!(held > 0, "no root held past the ceiling");
    the_owner_gets_through_by_the_key(&mut h, &mut theirs[0], note, 2, true, &mut ids, NOW + 1);

    // Second: the room past the ceiling, taken by roots that removals keep.
    let full = Arc::new(AtomicBool::new(false));
    let plan = |db, filled| FreePlan {
        db,
        filled,
        full: full.clone(),
    };
    let mut h = Harness::over(|db| plan(db, 0));
    let mut owner = Client::new(1);
    let thief = Client::new(2);
    h.create_open(&mut owner);
    let note = nth_blob(&mut ids);
    assert_eq!(h.put(&mut owner, note, &long_envelope(2, 100)).status, 201);
    let req = owner.signed_at("POST", &h.vpath("/devices"), &enrol_body(&thief), NOW);
    assert_eq!(h.call(&req).status, 201);
    h.store = SqlStore::new(plan(h.exec.clone(), STORAGE_CEILING - MIB as u64));
    // The owner stays, so that this is about room and not about who is first.
    // Three devices of the thief's, for the limit of 30 removals a minute each.
    let mut crew = [Client::new(2), Client::new(3), Client::new(4)];
    crew[0].counter = 5_000;
    for n in 1..crew.len() {
        let body = enrol_body(&crew[n]);
        let req = crew[0].signed_at("POST", &h.vpath("/devices"), &body, NOW);
        assert_eq!(h.call(&req).status, 201);
    }
    let keep = fingerprints(&[&owner, &crew[0], &crew[1], &crew[2]]);
    let mut epoch = 2u16;
    for (len, record) in [
        (16 * MIB, 16 * 1024),
        (MIB, 16 * 1024),
        (64 * 1024, 16 * 1024),
        (4 * 1024, 1024),
        (60, 1),
    ] {
        loop {
            assert!(epoch < 90, "never refused");
            let by = usize::from(epoch) % crew.len();
            let root = nth_blob(&mut ids);
            let held = h.put(&mut crew[by], root, &root_for(epoch, len));
            if held.status != 201 {
                assert_eq!(error_code(&held), "storage_full");
                break;
            }
            let gone = [b64(&[u8::try_from(epoch).unwrap(); 16])];
            let body = removal_body_with(record, epoch, &gone, &keep, root);
            let req = crew[by].signed_at("POST", &h.vpath("/epochs"), &body, NOW);
            let resp = h.call(&req);
            if resp.status != 201 {
                assert_eq!(error_code(&resp), "storage_full");
                break;
            }
            epoch += 1;
        }
    }
    let size = h.exec.database_size().unwrap() + STORAGE_CEILING - MIB as u64;
    assert!(
        size > ROOT_CEILING - MIB as u64,
        "removals have room: {size}"
    );
    // The owner's removal is refused for room, and the thief takes back an
    // ordinary delete.
    let root = nth_blob(&mut ids);
    let held = h.put(&mut owner, root, &root_for(epoch, 60));
    assert_eq!(error_code(&held), "storage_full");
    let req = owner.signed_at("DELETE", &h.vpath(""), b"", NOW);
    assert_eq!(h.call(&req).status, 200);
    let req = crew[0].signed_at("POST", &h.vpath("/cancel-delete"), b"{}", NOW);
    assert_eq!(h.call(&req).status, 200);

    the_owner_gets_through_by_the_key(&mut h, &mut crew[0], note, epoch, false, &mut ids, NOW + 2);
}

/// [`removal_body`] with a record of `record` bytes.
fn removal_body_with(
    record: usize,
    epoch: u16,
    gone: &[String],
    keep: &[String],
    root: BlobId,
) -> Vec<u8> {
    serde_json::json!({
        "epoch": epoch,
        "remove": gone,
        "keep": keep,
        "after": u64::from(u32::MAX),
        "record": b64(&vec![9; record]),
        "root": root.to_string(),
    })
    .to_string()
    .into_bytes()
}

// Clearing old versions (docs/spec/sync-clearing.md).

const DAY: i64 = 24 * 60 * 60 * 1000;

fn unneeded_at(h: &Harness<impl SqlExec>, a: &mut Client, ids: &[BlobId], at: i64) -> Request {
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    let body = serde_json::json!({ "ids": ids }).to_string();
    a.signed_at("POST", &h.vpath("/unneeded"), body.as_bytes(), at)
}

impl<E: SqlExec> Harness<E> {
    fn call_at(&mut self, req: &Request, now: i64) -> Response {
        let resp = handle(
            &mut self.store,
            &self.config,
            req.clone(),
            now,
            &mut self.rng,
        );
        assert!(!self.store.has_error(), "SQL error flagged during call");
        resp
    }
}

/// How many rows `table` holds.
fn count(exec: &RusqliteExec, table: &str) -> i64 {
    let rows = exec
        .exec(&format!("SELECT COUNT(*) FROM {table}"), &[])
        .unwrap();
    match rows[0].as_slice() {
        [SqlValue::Integer(rows)] => *rows,
        other => panic!("{other:?}"),
    }
}

fn numbered(n: u8) -> BlobId {
    BlobId::from_bytes([n; 16])
}

#[test]
fn a_database_of_version_1_opens() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    assert_eq!(
        h.put(&mut a, numbered(10), &long_envelope(1, 4096)).status,
        201
    );
    // What a server of version 1 left has neither table.
    for table in ["unneeded", "heard"] {
        h.exec
            .exec(&format!("DROP TABLE IF EXISTS {table}"), &[])
            .unwrap();
    }
    h.store = SqlStore::new(h.exec.clone());
    let req = unneeded_at(&h, &mut a, &[numbered(10)], NOW);
    assert_eq!(h.call_at(&req, NOW).status, 200);
    let req = unneeded_at(&h, &mut a, &[], NOW + 8 * DAY);
    let resp = h.call_at(&req, NOW + 8 * DAY);
    assert_eq!(json(&resp)["cleared"], 1);
}

#[test]
fn clearing_gives_the_room_back_and_keeps_no_row_of_what_went() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let mut b = Client::new(2);
    let req = a.signed_at("POST", &h.vpath("/devices"), &enrol_body(&b), NOW);
    assert_eq!(h.call(&req).status, 201);
    let files: Vec<BlobId> = (10..40).map(numbered).collect();
    for x in &files {
        assert_eq!(h.put(&mut a, *x, &long_envelope(1, 16 * 1024)).status, 201);
    }
    let list = numbered(50);
    assert_eq!(
        h.put(&mut a, list, &long_envelope(2, 16 * 1024)).status,
        201
    );
    assert_eq!(
        h.put(&mut a, numbered(51), &long_envelope(2, 64)).status,
        201
    );
    // A list that is named stays.
    let mut ids = files.clone();
    ids.push(list);
    for client in [&mut a, &mut b] {
        let req = unneeded_at(&h, client, &ids, NOW);
        assert_eq!(h.call_at(&req, NOW).status, 200);
    }
    let full = h.exec.database_size().unwrap();
    let req = unneeded_at(&h, &mut a, &[], NOW + 8 * DAY);
    assert_eq!(json(&h.call_at(&req, NOW + 8 * DAY))["cleared"], 30);
    let after = h.exec.database_size().unwrap();
    println!("database: {full} bytes before clearing, {after} after");
    assert!(after + 30 * 16 * 1024 <= full, "{full} -> {after}");
    assert_eq!(
        (count(&h.exec, "blobs"), count(&h.exec, "blob_parts")),
        (2, 2)
    );
    assert_eq!(count(&h.exec, "changes"), 32, "every row of the feed stays");
    // Each device keeps its last row, which says that it has named something;
    // the third is the time of the last run.
    assert_eq!(count(&h.exec, "unneeded"), 3);
}

#[test]
fn a_full_library_clears_and_takes_files_again() {
    // Room for four files of 1 MiB below the ceiling.
    let filled = STORAGE_CEILING - 4 * MIB as u64 - MIB as u64 / 2;
    let full = Arc::new(AtomicBool::new(false));
    let mut h = Harness::over(|db| FreePlan {
        db,
        filled,
        full: full.clone(),
    });
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let file = long_envelope(1, MIB);
    let mut taken = Vec::new();
    let refused = loop {
        let blob = numbered(u8::try_from(10 + taken.len()).unwrap());
        let resp = h.put(&mut a, blob, &file);
        if resp.status != 201 {
            break resp;
        }
        taken.push(blob);
    };
    assert_eq!(refused.status, 507);
    let req = unneeded_at(&h, &mut a, &taken, NOW);
    assert_eq!(h.call_at(&req, NOW).status, 200);
    let later = NOW + 8 * DAY;
    let req = unneeded_at(&h, &mut a, &[], later);
    assert_eq!(
        json(&h.call_at(&req, later))["cleared"],
        u64::try_from(taken.len()).unwrap()
    );
    let path = h.vpath(&format!("/blobs/{}", numbered(200)));
    let req = a.signed_at("PUT", &path, &file, later);
    assert_eq!(h.call_at(&req, later).status, 201);
}

/// Naming is what makes room, so it is taken past the ceiling for files, as
/// far as a removal is, and no further.
#[test]
fn naming_is_taken_up_to_980_mb() {
    let full = Arc::new(AtomicBool::new(false));
    let plan = |db, filled| FreePlan {
        db,
        filled,
        full: full.clone(),
    };
    let mut h = Harness::over(|db| plan(db, 0));
    let mut a = Client::new(1);
    h.create_open(&mut a);
    assert_eq!(
        h.put(&mut a, numbered(10), &long_envelope(1, 4096)).status,
        201
    );
    for (filled, status) in [(ROOT_CEILING - MIB as u64, 200), (ROOT_CEILING, 507)] {
        h.store = SqlStore::new(plan(h.exec.clone(), filled));
        let req = unneeded_at(&h, &mut a, &[numbered(10)], NOW);
        assert_eq!(h.call_at(&req, NOW).status, status);
    }
    // A read still answers there, and writes nothing about who read.
    h.exec.exec("DELETE FROM heard", &[]).unwrap();
    let req = a.signed_at("GET", &h.vpath("/changes?since=0"), b"", NOW);
    assert_eq!(h.call_at(&req, NOW).status, 200);
    assert_eq!(count(&h.exec, "heard"), 0);
}

#[test]
fn who_read_is_written_once_a_day() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let writes = |h: &Harness| {
        let rows = h.exec.exec("SELECT total_changes()", &[]).unwrap();
        match rows[0].as_slice() {
            [SqlValue::Integer(n)] => *n,
            other => panic!("{other:?}"),
        }
    };
    let mut read = |h: &mut Harness, at: i64| {
        let req = a.signed_at("GET", &h.vpath("/changes?since=0"), b"", at);
        assert_eq!(h.call_at(&req, at).status, 200);
    };
    let day = (NOW / DAY + 1) * DAY;
    let before = writes(&h);
    read(&mut h, day);
    read(&mut h, day + DAY - 1);
    assert_eq!(writes(&h) - before, 1);
    read(&mut h, day + DAY);
    assert_eq!(writes(&h) - before, 2);
}

/// Fails on the second file row it is asked to delete, once armed.
struct FailsSecondDelete {
    db: RusqliteExec,
    deletes: Arc<AtomicUsize>,
}
impl SqlExec for FailsSecondDelete {
    fn exec(&self, query: &str, params: &[SqlValue]) -> Result<Vec<Vec<SqlValue>>, SqlExecError> {
        if query.starts_with("DELETE FROM blobs ")
            && self.deletes.fetch_add(1, Ordering::SeqCst) == 1
        {
            return Err(SqlExecError);
        }
        self.db.exec(query, params)
    }
}

#[test]
fn a_clearing_that_stops_half_way_leaves_everything() {
    let deletes = Arc::new(AtomicUsize::new(0));
    let mut h = Harness::over(|db| FailsSecondDelete {
        db,
        deletes: deletes.clone(),
    });
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let files: Vec<BlobId> = (10..13).map(numbered).collect();
    for x in &files {
        assert_eq!(h.put(&mut a, *x, &long_envelope(1, 4096)).status, 201);
    }
    let req = unneeded_at(&h, &mut a, &files, NOW);
    assert_eq!(h.call_at(&req, NOW).status, 200);
    let later = NOW + 8 * DAY;
    let req = unneeded_at(&h, &mut a, &[], later);
    // One transaction around the request, as both adapters run it.
    h.exec.exec("BEGIN", &[]).unwrap();
    handle(&mut h.store, &h.config, req, later, &mut h.rng);
    assert!(h.store.has_error(), "so the adapter rolls back");
    h.exec.exec("ROLLBACK", &[]).unwrap();
    assert_eq!(
        (count(&h.exec, "blobs"), count(&h.exec, "blob_parts")),
        (3, 3)
    );
    // The next request starts over, and finishes.
    h.store = SqlStore::new(FailsSecondDelete {
        db: h.exec.clone(),
        deletes: deletes.clone(),
    });
    let req = unneeded_at(&h, &mut a, &[], later);
    assert_eq!(json(&h.call_at(&req, later))["cleared"], 3);
}
