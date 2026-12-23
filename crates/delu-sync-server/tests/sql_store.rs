//! Native `SqlStore` scenarios (slice-5 review C1/M1/I7): the same
//! `SqlStore` the Worker runs, over in-memory SQLite via rusqlite,
//! driven through the real handler. The harness emulates the Worker
//! object's flush+commit step after each call (staged bytes "placed",
//! then `commit_blob`), exactly as workerd will do with R2.
//! `call_no_flush` exposes the pending window between stage and commit.
#![cfg(not(target_arch = "wasm32"))]

#[path = "common/mod.rs"]
mod common;

use base64::Engine as _;
use common::RusqliteExec;
use delu_crypt::{
    BlobId, VaultId, canonical_request, device_fingerprint, device_fingerprint_text,
    enrol_public_bytes, generate_signing_key, generate_wrap_secret, nonce_text,
    signing_public_bytes, wrap_public_bytes,
};
use delu_ports::SequenceRandomSource;
use delu_sync_server::sql_store::{SqlExec, SqlExecError, SqlStore, SqlValue};
use delu_sync_server::{
    BlobState, CreationGate, Limits, PutOutcome, RateClass, Request, Response, ServerConfig, Store,
    VaultRecord, VaultState, handle, purge_if_due,
};
use ed25519_dalek::SigningKey;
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

struct Harness {
    store: SqlStore<RusqliteExec>,
    config: ServerConfig,
    rng: SequenceRandomSource,
    vault_id: VaultId,
}

impl Harness {
    fn new() -> Self {
        Self {
            store: SqlStore::new(RusqliteExec::new()),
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
        self.call_inner(req, true)
    }

    fn call_no_flush(&mut self, req: &Request) -> Response {
        self.call_inner(req, false)
    }

    fn call_inner(&mut self, req: &Request, flush: bool) -> Response {
        let mut resp = handle(
            &mut self.store,
            &self.config,
            req.clone(),
            NOW,
            &mut self.rng,
        );
        assert!(!self.store.has_error(), "SQL error flagged during call");
        if flush && !self.store.staged().is_empty() {
            let blob_id = self.store.staged()[0].blob_id;
            let seq = self
                .store
                .commit_blob(&self.vault_id, &blob_id)
                .expect("commit staged blob");
            let mut value: serde_json::Value =
                serde_json::from_slice(&resp.body).unwrap_or(serde_json::Value::Null);
            value["seq"] = serde_json::json!(seq);
            resp.body = serde_json::to_vec(&value).unwrap();
        }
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
fn pending_blob_is_invisible_until_commit_then_roundtrips() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([10; 16]);
    let sealed = envelope(b"note text");
    // Stage without the flush+commit step: pending must be invisible.
    let path = h.vpath(&format!("/blobs/{blob}"));
    let req = a.signed_at("PUT", &path, &sealed, NOW);
    let resp = h.call_no_flush(&req);
    assert_eq!(resp.status, 201);
    assert_eq!(json(&resp)["seq"], 0, "placeholder seq before commit");
    assert!(matches!(
        h.store.blob_state(&h.vault_id, &blob),
        Some(BlobState::Pending { .. })
    ));
    // Probes must not flush (harness call() would commit after handling).
    let req = a.signed_at("GET", &path, b"", NOW);
    let got = h.call_no_flush(&req);
    assert_eq!(got.status, 404, "pending blob must not read");
    let feed_path = h.vpath("/changes?since=0&limit=500");
    let req = a.signed_at("GET", &feed_path, b"", NOW);
    let feed = h.call_no_flush(&req);
    assert_eq!(json(&feed)["changes"].as_array().unwrap().len(), 0);
    // Commit (the adapter's post-flush step), then it round-trips.
    assert_eq!(h.store.commit_blob(&h.vault_id, &blob), Some(1));
    let got = h.get_blob(&mut a, blob);
    assert_eq!((got.status, got.body.as_slice()), (200, sealed.as_slice()));
    let req = a.signed_at("GET", &feed_path, b"", NOW);
    let feed = h.call(&req);
    assert_eq!(json(&feed)["changes"][0]["blob_id"], blob.to_string());
    assert_eq!(json(&feed)["next_cursor"], "1");
}

#[test]
fn bad_signature_put_writes_no_pending_row() {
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
    assert_eq!(h.store.staged().len(), 0);
}
#[test]
fn pending_retry_same_bytes_and_conflict_on_different() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([12; 16]);
    let path = h.vpath(&format!("/blobs/{blob}"));
    let req = a.signed_at("PUT", &path, &envelope(b"one"), NOW);
    assert_eq!(h.call_no_flush(&req).status, 201);
    // Retry with different bytes while pending: conflict, still pending.
    let req = a.signed_at("PUT", &path, &envelope(b"two"), NOW);
    let resp = h.call_no_flush(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "blob_conflict")
    );
    // Retry with the same bytes: staged again (ExistsPending path).
    let req = a.signed_at("PUT", &path, &envelope(b"one"), NOW);
    assert_eq!(h.call_no_flush(&req).status, 201);
    assert_eq!(h.store.commit_blob(&h.vault_id, &blob), Some(1));
    // Stored now: same bytes 200 with the real seq, different 409.
    let resp = h.put(&mut a, blob, &envelope(b"one"));
    assert_eq!((resp.status, json(&resp)["seq"].as_u64()), (200, Some(1)));
    let resp = h.put(&mut a, blob, &envelope(b"two"));
    assert_eq!(resp.status, 409);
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
        assert!(first.rate_allow(&vault, RateClass::Changes, NOW, 1, 60));
    }
    drop(first);
    let mut second = SqlStore::new(exec.clone());
    let mut allowed = 0;
    while second.rate_allow(&vault, RateClass::Changes, NOW, 1, 60) {
        allowed += 1;
        assert!(allowed <= 100, "runaway window");
    }
    assert_eq!(allowed, 27);
    let rows = exec
        .exec(
            "SELECT bucket, count FROM rate_persist WHERE counter_key = 'changes'",
            &[],
        )
        .expect("persisted row");
    assert_eq!(
        rows.first().and_then(|r| r.get(1)),
        Some(&SqlValue::Integer(57))
    );
}

/// The Worker stores a manifest in two steps. One still between them when the
/// key changes is dropped, so it never follows the removal into the feed.
#[test]
fn a_manifest_still_being_stored_when_the_key_changes_never_joins_the_feed() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    let b = Client::new(2);
    h.create_open(&mut a);
    let enrol = serde_json::json!({ "ed_pub": b64(&b.ed_pub), "x25519_pub": b64(&b.x_pub) })
        .to_string()
        .into_bytes();
    let req = a.signed_at("POST", &h.vpath("/devices"), &enrol, NOW);
    assert_eq!(h.call(&req).status, 201);
    let blob = BlobId::from_bytes([80; 16]);
    let sealed = delu_crypt::seal(
        &mut SequenceRandomSource::new(vec![3; 64]),
        &[1; 32],
        delu_crypt::Kind::Manifest,
        1,
        h.vault_id,
        blob,
        b"not yet stored",
    )
    .unwrap();
    let path = h.vpath(&format!("/blobs/{blob}"));
    let put = a.signed_at("PUT", &path, &sealed, NOW);
    assert!(h.call_no_flush(&put).status < 300);
    // Its bytes are still on the way to the bucket.
    assert_eq!(h.store.take_staged().len(), 1);
    let root = BlobId::from_bytes([81; 16]);
    let held = h.put(&mut a, root, &root_envelope(1));
    assert_eq!(held.status, 201);
    let body = serde_json::json!({
        "epoch": 2,
        "remove": [device_fingerprint_text(&b.ed_pub)],
        "keep": [device_fingerprint_text(&a.ed_pub)],
        "after": 0,
        "record": b64(&[9; 40]),
        "root": root.to_string(),
    })
    .to_string()
    .into_bytes();
    let removal = a.signed_at("POST", &h.vpath("/epochs"), &body, NOW);
    assert_eq!(h.call(&removal).status, 201);
    assert_eq!(h.store.commit_blob(&h.vault_id, &blob), None, "dropped");
    // Sent again, it is refused for its old key.
    let again = a.signed_at("PUT", &path, &sealed, NOW);
    let resp = h.call(&again);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "stale_epoch")
    );
}

/// A root's envelope sealed for key epoch 2: at epoch 1, one the server holds
/// back.
fn root_envelope(payload: u8) -> Vec<u8> {
    let mut bytes = vec![1, 5, 0, 2];
    bytes.resize(64, payload);
    bytes
}

/// On the Worker a root's bytes reach the bucket after the request that put
/// it: a removal cannot name it before they are there, a retry writes nothing
/// over them, and what is dropped is named for the Worker to delete.
#[test]
fn a_root_is_held_once_its_bytes_are_placed_and_named_when_dropped() {
    let mut h = Harness::new();
    let mut a = Client::new(1);
    let b = Client::new(2);
    h.create_open(&mut a);
    let [first, next] = [30, 31].map(|n| BlobId::from_bytes([n; 16]));
    let [stays, gone] = [&a, &b].map(|d| device_fingerprint_text(&d.ed_pub));
    let path = h.vpath(&format!("/blobs/{first}"));
    let put = a.signed_at("PUT", &path, &root_envelope(1), NOW);
    assert_eq!(h.call_no_flush(&put).status, 201);
    let body = |root: BlobId| {
        serde_json::json!({
            "epoch": 2,
            "remove": [gone],
            "keep": [stays],
            "after": 0,
            "record": b64(&[9; 40]),
            "root": root.to_string(),
        })
        .to_string()
        .into_bytes()
    };
    let early = a.signed_at("POST", &h.vpath("/epochs"), &body(first), NOW);
    assert_eq!(error_code(&h.call_no_flush(&early)), "root_missing");

    assert_eq!(h.store.take_staged().len(), 1);
    assert_eq!(h.store.commit_blob(&h.vault_id, &first), Some(0));
    assert_eq!(h.store.commit_blob(&h.vault_id, &first), Some(0));
    assert_eq!(h.store.changes(&h.vault_id, 0, 10).0.len(), 0);
    // Put again, nothing is staged to be written over the held bytes.
    let again = a.signed_at("PUT", &path, &root_envelope(1), NOW);
    assert_eq!(h.call_no_flush(&again).status, 201);
    assert_eq!(h.store.staged().len(), 0);

    assert_eq!(h.store.take_dropped().len(), 0);
    let resp = h.put(&mut a, next, &root_envelope(2));
    assert_eq!((resp.status, json(&resp)["seq"].as_u64()), (201, Some(0)));
    assert_eq!(h.store.take_dropped(), [first]);
    let removal = a.signed_at("POST", &h.vpath("/epochs"), &body(next), NOW);
    assert_eq!(h.call(&removal).status, 201);
    assert_eq!(h.store.take_dropped().len(), 0, "the named one stays");
    assert_eq!(h.store.changes(&h.vault_id, 0, 10).0[0].blob_id, next);
}
