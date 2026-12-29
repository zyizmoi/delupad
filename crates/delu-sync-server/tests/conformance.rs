//! Black-box protocol scenarios for the Delu Sync server core, written against the sync-protocol §7.5 tables and run against the
//! both stores (in-memory and `SqlStore` over SQLite — every scenario
//! runs against each). Requests are built and signed with `delu-crypt`
//! as a real client would; no sockets anywhere.
#![cfg(not(target_arch = "wasm32"))]

use delu_crypt::{
    BlobId, JoinPayload, Kind, PairContext, PairingId, VaultId, VaultKey, WrapPayload,
    canonical_request, device_fingerprint, device_fingerprint_text, enrol_public_bytes,
    enrol_signing_key, generate_pairing_secret, generate_signing_key, generate_wrap_secret,
    nonce_text, open_join, open_wrap, pair_key, seal, seal_join, seal_wrap, sign_recover,
    sign_recovery_cancel, sign_recovery_delete, sign_request, signing_public_bytes,
    wrap_public_bytes,
};
use delu_ports::{RandomSource, SequenceRandomSource};
use delu_sync_server::{
    CreationGate, DeviceRecord, Limits, MemoryStore, PairingRecord, PairingState, Request,
    Response, ServerConfig, Store, handle,
};
use ed25519_dalek::SigningKey;

#[path = "common/mod.rs"]
mod common;

use common::RusqliteExec;
use delu_sync_server::sql_store::SqlStore;

#[cfg(feature = "axum")]
use delu_sync_server::disk::DataDir;
#[cfg(feature = "axum")]
use delu_sync_server::http_axum::{AxumState, router};
#[cfg(feature = "axum")]
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

/// A server the conformance scenarios run against: the memory store, the
/// SQL store (the database the Worker object runs, bytes and all), and the
/// self-host server over HTTP.
trait TestServer {
    fn fresh() -> Self;
    fn answer(
        &mut self,
        config: &ServerConfig,
        request: Request,
        now_ms: i64,
        rng: &mut SequenceRandomSource,
        vault: VaultId,
    ) -> Response;
    /// Looks into (or changes) the vault's store behind the server's back.
    fn peek<T: Send + 'static>(
        &mut self,
        vault: VaultId,
        work: impl FnOnce(&mut dyn Store) -> T + Send + 'static,
    ) -> T;
}

impl TestServer for MemoryStore {
    fn fresh() -> Self {
        Self::new()
    }
    fn answer(
        &mut self,
        config: &ServerConfig,
        request: Request,
        now_ms: i64,
        rng: &mut SequenceRandomSource,
        _vault: VaultId,
    ) -> Response {
        handle(self, config, request, now_ms, rng)
    }
    fn peek<T: Send + 'static>(
        &mut self,
        _vault: VaultId,
        work: impl FnOnce(&mut dyn Store) -> T + Send + 'static,
    ) -> T {
        work(self)
    }
}

impl TestServer for SqlStore<RusqliteExec> {
    fn fresh() -> Self {
        SqlStore::new(RusqliteExec::new())
    }
    fn answer(
        &mut self,
        config: &ServerConfig,
        request: Request,
        now_ms: i64,
        rng: &mut SequenceRandomSource,
        _vault: VaultId,
    ) -> Response {
        let resp = handle(self, config, request, now_ms, rng);
        assert!(!self.has_error(), "store recorded a SQL error");
        resp
    }
    fn peek<T: Send + 'static>(
        &mut self,
        _vault: VaultId,
        work: impl FnOnce(&mut dyn Store) -> T + Send + 'static,
    ) -> T {
        work(self)
    }
}

/// The self-host server over a data folder, reached through loopback HTTP.
#[cfg(feature = "axum")]
struct Served {
    runtime: tokio::runtime::Runtime,
    state: AxumState,
    clock: Arc<AtomicI64>,
    listening: Option<(ServerConfig, std::net::SocketAddr)>,
    requests: u32,
    _folder: tempfile::TempDir,
}

#[cfg(feature = "axum")]
impl TestServer for Served {
    fn fresh() -> Self {
        let folder = tempfile::tempdir().expect("scratch folder");
        let data = DataDir::open(&folder.path().join("data")).expect("data folder");
        let clock = Arc::new(AtomicI64::new(NOW));
        let time = clock.clone();
        let unused = ServerConfig {
            origin: ORIGIN.into(),
            creation_gate: CreationGate::Closed,
            limits: Limits::default(),
            challenge_secret: [7u8; 32],
        };
        let state = AxumState::durable(unused, data)
            .expect("server")
            .with_clock(move || time.load(Ordering::SeqCst))
            .with_trusted_proxy(Some("127.0.0.1".parse().expect("address")));
        Self {
            runtime: tokio::runtime::Runtime::new().expect("runtime"),
            state,
            clock,
            listening: None,
            requests: 0,
            _folder: folder,
        }
    }
    fn answer(
        &mut self,
        config: &ServerConfig,
        mut request: Request,
        now_ms: i64,
        _rng: &mut SequenceRandomSource,
        _vault: VaultId,
    ) -> Response {
        self.clock.store(now_ms, Ordering::SeqCst);
        if self.listening.as_ref().is_none_or(|(c, _)| c != config) {
            let app = router(self.state.clone().with_config(config.clone()));
            let listener = self
                .runtime
                .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
                .expect("loopback");
            let addr = listener.local_addr().expect("address");
            self.runtime.spawn(async move {
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
                )
                .await
            });
            self.listening = Some((config.clone(), addr));
        }
        // Each request from another address: the per-source throttle is the
        // adapter's own (http_axum.rs tests), not the protocol's.
        self.requests += 1;
        let [_, a, b, c] = self.requests.to_be_bytes();
        request
            .headers
            .push(("X-Forwarded-For".into(), format!("10.{a}.{b}.{c}")));
        let addr = self.listening.as_ref().expect("listening").1;
        common::try_http(addr, &request).expect("http")
    }
    fn peek<T: Send + 'static>(
        &mut self,
        vault: VaultId,
        work: impl FnOnce(&mut dyn Store) -> T + Send + 'static,
    ) -> T {
        self.runtime
            .block_on(
                self.state
                    .with_data(move |data| data.transaction(vault, |s| work(s), |_| true)),
            )
            .expect("durable")
            .expect("disk")
    }
}

fn count_stored_blobs<S: TestServer>(h: &mut Harness<S>) -> usize {
    h.peek(|store, vault| {
        let rows = store.changes(&vault, 0, 1_000_000).0;
        rows.iter()
            .map(|row| row.blob_id)
            .collect::<std::collections::HashSet<_>>()
            .len()
    })
}

fn count_stored_changes<S: TestServer>(h: &mut Harness<S>) -> usize {
    h.peek(|store, vault| store.changes(&vault, 0, 1_000_000).0.len())
}
use x25519_dalek::StaticSecret;

const ORIGIN: &str = "https://sync.example";
const NOW: i64 = 1_700_000_000_000;

fn b64(bytes: &[u8]) -> String {
    delu_crypt::b64_encode(bytes)
}

struct Client {
    signing: SigningKey,
    x_secret: StaticSecret,
    ed_pub: [u8; 32],
    x_pub: [u8; 32],
    counter: u128,
}

impl Client {
    fn new(seed: u8) -> Self {
        let mut rng = SequenceRandomSource::new(vec![seed; 64]);
        let signing = generate_signing_key(&mut rng).unwrap();
        let x_secret = generate_wrap_secret(&mut rng).unwrap();
        let ed_pub = signing_public_bytes(&signing);
        let x_pub = wrap_public_bytes(&x_secret);
        Self {
            signing,
            x_secret,
            ed_pub,
            x_pub,
            counter: 0,
        }
    }

    fn fresh_nonce(&mut self) -> [u8; 16] {
        self.counter += 1;
        self.counter.to_be_bytes()
    }

    fn signed(&mut self, method: &str, path: &str, body: &[u8]) -> Request {
        self.signed_at(method, path, body, NOW)
    }

    fn signed_at(&mut self, method: &str, path: &str, body: &[u8], at_ms: i64) -> Request {
        let nonce = self.fresh_nonce();
        let fingerprint = device_fingerprint_text(&self.ed_pub);
        let canonical = canonical_request(method, ORIGIN, path, body, at_ms, &nonce, &fingerprint)
            .expect("canonical");
        let signature = sign_request(&self.signing, &canonical);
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

    fn unsigned(method: &str, path: &str, body: &[u8]) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            headers: vec![],
            body: body.to_vec(),
        }
    }
}

/// Deterministic xorshift RNG (a cycling byte sequence repeats pairing ids).
struct LcgRandom(u64);

impl RandomSource for LcgRandom {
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

struct Harness<S: TestServer = MemoryStore> {
    server: S,
    config: ServerConfig,
    rng: LcgRandom,
    now_ms: i64,
    vault_id: VaultId,
    vault_key: VaultKey,
}

impl<S: TestServer> Harness<S> {
    fn new(gate: CreationGate) -> Self {
        Self {
            server: S::fresh(),
            config: ServerConfig {
                origin: ORIGIN.into(),
                creation_gate: gate,
                limits: Limits::default(),
                challenge_secret: [7u8; 32],
            },
            rng: LcgRandom(0x5eed | 1),
            now_ms: NOW,
            vault_id: VaultId::from_bytes([1; 16]),
            vault_key: VaultKey::from_bytes([3; 32]),
        }
    }

    fn call(&mut self, req: &Request) -> Response {
        let mut rng = SequenceRandomSource::new(self.rng_bytes(64));
        self.server.answer(
            &self.config,
            req.clone(),
            self.now_ms,
            &mut rng,
            self.vault_id,
        )
    }

    fn peek<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut dyn Store, VaultId) -> T + Send + 'static,
    ) -> T {
        let vault = self.vault_id;
        self.server.peek(vault, move |store| work(store, vault))
    }

    fn rng_bytes(&mut self, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        self.rng.fill(&mut out).unwrap();
        out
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

    fn create(&mut self, creator: &mut Client) -> Response {
        let body = self.create_body(creator);
        let req = creator.signed("POST", "/v1/vaults", &body);
        self.call(&req)
    }

    fn create_open(&mut self, creator: &mut Client) {
        assert_eq!(self.create(creator).status, 201);
    }

    fn seal_blob(&mut self, blob: BlobId, kind: Kind, plaintext: &[u8]) -> Vec<u8> {
        self.seal_blob_at(blob, kind, 1, plaintext)
    }

    fn seal_blob_at(&mut self, blob: BlobId, kind: Kind, epoch: u16, plaintext: &[u8]) -> Vec<u8> {
        let mut rng = SequenceRandomSource::new(self.rng_bytes(24));
        seal(
            &mut rng,
            self.vault_key.as_bytes(),
            kind,
            epoch,
            self.vault_id,
            blob,
            plaintext,
        )
        .unwrap()
    }

    /// Sends a root for `epoch` from `client`, for a removal to name.
    fn hold_root(&mut self, client: &mut Client, id: u8, epoch: u16) -> BlobId {
        let blob = BlobId::from_bytes([id; 16]);
        let sealed = self.seal_blob_at(blob, Kind::RootManifest, epoch, &[id; 8]);
        assert_eq!(self.put(client, blob, &sealed).status, 201);
        blob
    }

    fn put(&mut self, client: &mut Client, blob: BlobId, bytes: &[u8]) -> Response {
        let path = self.vpath(&format!("/blobs/{blob}"));
        let req = client.signed_at("PUT", &path, bytes, self.now_ms);
        self.call(&req)
    }

    fn get_blob(&mut self, client: &mut Client, blob: BlobId) -> Response {
        let path = self.vpath(&format!("/blobs/{blob}"));
        let req = client.signed_at("GET", &path, b"", self.now_ms);
        self.call(&req)
    }

    fn get_blobs(&mut self, client: &mut Client, ids: &[BlobId]) -> Response {
        let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
        self.ask_blobs(client, &serde_json::json!({ "ids": ids }).to_string())
    }

    fn ask_blobs(&mut self, client: &mut Client, body: &str) -> Response {
        let path = self.vpath("/blobs:get");
        let req = client.signed_at("POST", &path, body.as_bytes(), self.now_ms);
        self.call(&req)
    }

    fn changes(&mut self, client: &mut Client, query: &str) -> Response {
        let path = self.vpath(&format!("/changes?{query}"));
        let req = client.signed_at("GET", &path, b"", self.now_ms);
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

fn create_vault_gate_and_duplicate_impl<S: TestServer>() {
    // Closed: refused even with a valid creator signature, nothing stored.
    let mut closed = Harness::<S>::new(CreationGate::Closed);
    let mut creator = Client::new(1);
    let resp = closed.create(&mut creator);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (403, "creation_off")
    );
    assert!(closed.peek(|s, v| s.vault(&v)).is_none());

    // Secret: wrong or missing secret refused; right secret creates.
    let mut gated = Harness::<S>::new(CreationGate::Secret("s3cret".into()));
    let mut creator = Client::new(1);
    let body = gated.create_body(&creator);
    let mut req = creator.signed("POST", "/v1/vaults", &body);
    assert_eq!(gated.call(&req).status, 403);
    req.headers
        .push(("X-Delu-Creation-Secret".into(), b64(b"wrong-secret")));
    let resp = gated.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (403, "creation_closed")
    );
    let mut req = creator.signed("POST", "/v1/vaults", &body);
    req.headers
        .push(("X-Delu-Creation-Secret".into(), b64(b"s3cret")));
    assert_eq!(gated.call(&req).status, 201);
    // Duplicate id with a valid signature and the secret: 409.
    let mut req = creator.signed("POST", "/v1/vaults", &body);
    req.headers
        .push(("X-Delu-Creation-Secret".into(), b64(b"s3cret")));
    let resp = gated.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "vault_exists")
    );
    // An empty configured secret is refused exactly like Closed (M2): no
    // header, and even an empty presented secret, both fail creation.
    let mut empty = Harness::<S>::new(CreationGate::Secret(String::new()));
    let mut creator = Client::new(1);
    let body = empty.create_body(&creator);
    let req = creator.signed("POST", "/v1/vaults", &body);
    assert_eq!(empty.call(&req).status, 403);
    let mut req = creator.signed("POST", "/v1/vaults", &body);
    req.headers
        .push(("X-Delu-Creation-Secret".into(), b64(b"")));
    let resp = empty.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (403, "creation_off")
    );
    assert!(empty.peek(|s, v| s.vault(&v)).is_none());

    // The check before a recovery key is made answers as creation would,
    // with no signature, and writes nothing.
    for (gate, secret, want) in [
        (CreationGate::Open, None, (204, "")),
        (CreationGate::Closed, None, (403, "creation_off")),
        (
            CreationGate::Secret("s3cret".into()),
            None,
            (403, "creation_closed"),
        ),
        (
            CreationGate::Secret("s3cret".into()),
            Some("wrong-secret"),
            (403, "creation_closed"),
        ),
        (
            CreationGate::Secret("s3cret".into()),
            Some("s3cret"),
            (204, ""),
        ),
        (
            CreationGate::Secret(String::new()),
            Some(""),
            (403, "creation_off"),
        ),
    ] {
        let mut server = Harness::<S>::new(gate);
        let mut req = Request {
            method: "GET".into(),
            path: "/v1/creation".into(),
            headers: Vec::new(),
            body: Vec::new(),
        };
        if let Some(secret) = secret {
            req.headers
                .push(("X-Delu-Creation-Secret".into(), b64(secret.as_bytes())));
        }
        let resp = server.call(&req);
        assert_eq!(
            (resp.status, error_code(&resp).as_str()),
            want,
            "{secret:?}"
        );
        assert!(server.peek(|s, v| s.vault(&v)).is_none());
    }
}

fn create_vault_bad_signature_writes_nothing_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut creator = Client::new(2);
    let body = h.create_body(&creator);
    let mut req = creator.signed("POST", "/v1/vaults", &body);
    req.headers[3].1 = b64(&[0u8; 64]);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (401, "bad_signature")
    );
    assert!(h.peek(|s, v| s.vault(&v)).is_none());
}

fn put_get_roundtrip_and_feed_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([10; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, b"note text");
    let resp = h.put(&mut a, blob, &sealed);
    assert_eq!(resp.status, 201);
    assert_eq!(json(&resp)["seq"], 1);
    let got = h.get_blob(&mut a, blob);
    assert_eq!((got.status, got.body.as_slice()), (200, sealed.as_slice()));
    let feed = h.changes(&mut a, "since=0&limit=500");
    let feed = json(&feed);
    assert_eq!(feed["changes"][0]["blob_id"], blob.to_string());
    assert_eq!(feed["changes"][0]["kind"], 1);
    assert_eq!(feed["changes"][0]["size"], sealed.len());
    assert_eq!(
        (feed["next_cursor"].as_str(), feed["has_more"].as_bool()),
        (Some("1"), Some(false))
    );
}

fn bad_signature_put_writes_no_bytes_and_no_rows_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([11; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, b"data");
    // Corrupt the signature.
    let path = h.vpath(&format!("/blobs/{blob}"));
    let mut req = a.signed_at("PUT", &path, &sealed, h.now_ms);
    req.headers[3].1 = b64(&[9u8; 64]);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (401, "bad_signature")
    );
    assert_eq!(count_stored_blobs(&mut h), 0);
    assert_eq!(count_stored_changes(&mut h), 0);
    // And the unsigned variant writes nothing either.
    let req = Client::unsigned("PUT", &path, &sealed);
    assert_eq!(h.call(&req).status, 401);
    assert_eq!(count_stored_blobs(&mut h), 0);
}

fn idempotent_reput_and_conflict_on_different_bytes_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([12; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, b"one");
    assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    // Identical bytes resent (seal-once write-ahead): 200, same seq, one row.
    let resp = h.put(&mut a, blob, &sealed);
    assert_eq!((resp.status, json(&resp)["seq"].as_u64()), (200, Some(1)));
    assert_eq!(count_stored_changes(&mut h), 1);
    // Valid signature, different bytes under the same id: 409, original kept.
    let other = h.seal_blob(blob, Kind::DataBlob, b"two");
    let resp = h.put(&mut a, blob, &other);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "blob_conflict")
    );
    let got = h.get_blob(&mut a, blob);
    assert_eq!(got.body, sealed);
}

fn changes_cursor_paging_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    for i in 0..5u8 {
        let blob = BlobId::from_bytes([20 + i; 16]);
        let sealed = h.seal_blob(blob, Kind::DataBlob, b"x");
        assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    }
    let page1 = json(&h.changes(&mut a, "since=0&limit=2"));
    assert_eq!(page1["changes"].as_array().unwrap().len(), 2);
    assert_eq!(
        (page1["next_cursor"].as_str(), page1["has_more"].as_bool()),
        (Some("2"), Some(true))
    );
    let page2 = json(&h.changes(&mut a, "since=2&limit=2"));
    assert_eq!(page2["changes"][0]["seq"], 3);
    assert_eq!(
        (page2["next_cursor"].as_str(), page2["has_more"].as_bool()),
        (Some("4"), Some(true))
    );
    let page3 = json(&h.changes(&mut a, "since=4&limit=2"));
    assert_eq!(page3["changes"].as_array().unwrap().len(), 1);
    assert_eq!(
        (page3["next_cursor"].as_str(), page3["has_more"].as_bool()),
        (Some("5"), Some(false))
    );
    // A limit above the cap clamps to one page of at most 500 (here: all 5).
    let all = json(&h.changes(&mut a, "since=0&limit=9999"));
    assert_eq!(all["changes"].as_array().unwrap().len(), 5);
    // Garbage cursor is a bad request.
    let resp = h.changes(&mut a, "since=abc");
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (400, "bad_request")
    );
}

fn concurrent_manifests_both_sequence_impl<S: TestServer>() {
    // Two devices publish manifests over the same parent: the server never
    // rejects for concurrency and sequences both; graph merge is the
    // client's slice-4 job (§7.4).
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let mut b = Client::new(2);
    enrol(&mut h, &mut a, &b);
    let m1 = BlobId::from_bytes([30; 16]);
    let m2 = BlobId::from_bytes([31; 16]);
    let s1 = h.seal_blob(m1, Kind::Manifest, b"manifest from a");
    let s2 = h.seal_blob(m2, Kind::Manifest, b"manifest from b");
    assert_eq!(h.put(&mut a, m1, &s1).status, 201);
    assert_eq!(h.put(&mut b, m2, &s2).status, 201);
    let feed = json(&h.changes(&mut a, "since=0"));
    let kinds: Vec<i64> = feed["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["kind"].as_i64().unwrap())
        .collect();
    assert_eq!(kinds, vec![2, 2]);
    assert_eq!(h.get_blob(&mut a, m2).body, s2);
}

fn enrol<S: TestServer>(h: &mut Harness<S>, admin: &mut Client, device: &Client) {
    let resp = enrol_answer(h, admin, device);
    assert_eq!(
        resp.status,
        201,
        "direct enrol: {}",
        String::from_utf8_lossy(&resp.body)
    );
}

/// What `POST …/devices` answers when `admin` asks for `device`.
fn enrol_answer<S: TestServer>(
    h: &mut Harness<S>,
    admin: &mut Client,
    device: &Client,
) -> Response {
    let path = h.vpath("/devices");
    let body = serde_json::json!({
        "ed_pub": b64(&device.ed_pub),
        "x25519_pub": b64(&device.x_pub),
        "scope": "admin",
    })
    .to_string()
    .into_bytes();
    let req = admin.signed_at("POST", &path, &body, h.now_ms);
    h.call(&req)
}

/// Opens an invite, joins it as `joiner` and has `approver` approve it: the
/// invite's id and the answer to the approval.
fn pair_up<S: TestServer>(
    h: &mut Harness<S>,
    approver: &mut Client,
    joiner: &Client,
) -> (String, Response) {
    let id = open_session(h, approver, None);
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
    let body = serde_json::json!({ "sealed": b64(&sealed) })
        .to_string()
        .into_bytes();
    let path = h.vpath(&format!("/pairings/{id}/join"));
    assert_eq!(h.call(&Client::unsigned("POST", &path, &body)).status, 200);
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
    let path = h.vpath(&format!("/pairings/{id}/approve"));
    let req = approver.signed_at("POST", &path, &body, h.now_ms);
    let resp = h.call(&req);
    (id, resp)
}

/// The wrapping key of the recovery key made of `code`; the library's is 9.
fn wrapping(code: u8) -> delu_crypt::RecoveryWrappingKey {
    delu_crypt::recovery_wrapping_key(
        &delu_crypt::RecoveryKey::from_bytes([code; 16]),
        &(0u8..16).collect::<Vec<u8>>(),
        delu_crypt::SlotParams {
            memory_kib: 16 * 1024,
            iterations: 1,
            lanes: 1,
        },
    )
    .unwrap()
}

/// A challenge not asked for before, and when it ends.
fn challenge<S: TestServer>(h: &mut Harness<S>) -> ([u8; 32], i64) {
    h.now_ms += 1;
    let path = h.vpath("/recovery-challenge");
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(resp.status, 200, "{}", error_code(&resp));
    let challenge = b64_decode(json(&resp)["challenge"].as_str().unwrap())
        .try_into()
        .expect("32-byte challenge");
    (challenge, json(&resp)["expires_at_ms"].as_i64().unwrap())
}

/// The request that recovers as `device`, keeping `keep`.
fn recover_request<S: TestServer>(
    h: &mut Harness<S>,
    device: &Client,
    keep: &[&Client],
) -> Request {
    let (challenge, expires) = challenge(h);
    let kept: Vec<[u8; 16]> = keep.iter().map(|d| device_fingerprint(&d.ed_pub)).collect();
    let signature = sign_recover(
        &wrapping(9),
        h.vault_id,
        &challenge,
        &device.ed_pub,
        &device.x_pub,
        &kept,
    )
    .unwrap();
    let body = serde_json::json!({
        "ed_pub": b64(&device.ed_pub),
        "x25519_pub": b64(&device.x_pub),
        "keep": named(keep),
        "signature": b64(&signature),
        "expires_at_ms": expires,
    })
    .to_string()
    .into_bytes();
    Client::unsigned("POST", &h.vpath("/devices/recovery"), &body)
}

/// Recovers as `device`, keeping no other.
fn recover<S: TestServer>(h: &mut Harness<S>, device: &Client) -> Response {
    let request = recover_request(h, device, &[]);
    h.call(&request)
}

/// The request `path` takes, holding `signature` over a challenge.
fn recovery_delete_body<S: TestServer>(
    h: &Harness<S>,
    signature: &[u8; 64],
    expires: i64,
) -> Request {
    let body = serde_json::json!({ "signature": b64(signature), "expires_at_ms": expires })
        .to_string()
        .into_bytes();
    Client::unsigned("POST", &h.vpath("/recovery-delete"), &body)
}

/// The request that deletes with the recovery key.
fn key_delete_request<S: TestServer>(h: &mut Harness<S>) -> Request {
    let (challenge, expires) = challenge(h);
    let signature = sign_recovery_delete(&wrapping(9), h.vault_id, &challenge).unwrap();
    recovery_delete_body(h, &signature, expires)
}

fn key_delete<S: TestServer>(h: &mut Harness<S>) -> Response {
    let request = key_delete_request(h);
    h.call(&request)
}

/// The recovery key as a signer of requests.
fn key_client<S: TestServer>(h: &Harness<S>, code: u8) -> Client {
    let mut key = Client::new(200);
    key.signing = enrol_signing_key(&wrapping(code), h.vault_id).unwrap();
    key.ed_pub = signing_public_bytes(&key.signing);
    key
}

fn cancel<S: TestServer>(h: &mut Harness<S>, client: &mut Client) -> (u16, String) {
    let req = client.signed_at("POST", &h.vpath("/cancel-delete"), b"{}", h.now_ms);
    status_and_code(&h.call(&req))
}

fn delete<S: TestServer>(h: &mut Harness<S>, client: &mut Client) -> Response {
    let req = client.signed_at("DELETE", &h.vpath(""), b"", h.now_ms);
    h.call(&req)
}

fn device_count<S: TestServer>(h: &mut Harness<S>) -> usize {
    h.peek(|store, vault| store.devices(&vault).len())
}

const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Nothing a thief does stands before the recovery key's delete, which keeps
/// the date a delete already running has.
fn the_key_deletes_while_a_thief_deletes_or_holds_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut thief = Client::new(2);
    vault_of(&mut h, &mut a, &[&thief]);
    h.hold_root(&mut thief, 200, 2);
    for _ in 0..10 {
        open_session(&mut h, &mut thief, None);
    }
    // The person is signed out, and the library is being deleted.
    let root = h.hold_root(&mut thief, 201, 2);
    let body = epoch_request(
        2,
        &named(&[&a]),
        &named(&[&thief]),
        u64::MAX,
        &[2; 40],
        root,
    );
    assert_eq!(remove(&mut h, &mut thief, &body), (201, String::new()));
    assert_eq!(delete(&mut h, &mut thief).status, 200);
    let asked = h.now_ms;

    h.now_ms += WEEK_MS / 2;
    let resp = key_delete(&mut h);
    assert_eq!(resp.status, 200, "{}", error_code(&resp));
    assert_eq!(json(&resp)["purge_after_ms"], asked + WEEK_MS);
    assert_eq!(json(&resp)["by_key"], true);

    let by_key = (409, "key_delete".to_owned());
    assert_eq!(cancel(&mut h, &mut thief), by_key);
    // Sent again, the date stays.
    h.now_ms += 60_000;
    assert_eq!(json(&key_delete(&mut h))["purge_after_ms"], asked + WEEK_MS);
    // A device is told the date and who can take it back.
    let resp = h.changes(&mut thief, "since=0");
    assert_eq!(status_and_code(&resp), (410, "vault_deleting".to_owned()));
    assert_eq!(json(&resp)["error"]["purge_after_ms"], asked + WEEK_MS);
    assert_eq!(json(&resp)["error"]["by_key"], true);

    h.now_ms = asked + WEEK_MS;
    let resp = key_delete_at(&mut h);
    assert_eq!(status_and_code(&resp), (404, "vault_not_found".to_owned()));
    assert!(h.peek(|store, vault| store.vault(&vault)).is_none());
}

/// A key delete of a library that may be gone: no challenge can be asked for.
fn key_delete_at<S: TestServer>(h: &mut Harness<S>) -> Response {
    let request = recovery_delete_body(h, &[0; 64], h.now_ms + 1000);
    h.call(&request)
}

/// The recovery key's delete is taken back by the recovery key alone.
fn a_delete_made_with_the_recovery_key_is_cancelled_by_no_device_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let captured = key_delete_request(&mut h);
    let resp = h.call(&captured);
    assert_eq!(resp.status, 200, "{}", error_code(&resp));
    let purge_after = json(&resp)["purge_after_ms"].as_i64().unwrap();
    assert_eq!(purge_after, h.now_ms + WEEK_MS);

    let by_key = (409, "key_delete".to_owned());
    for device in [&mut a, &mut b] {
        assert_eq!(cancel(&mut h, device), by_key);
        // Asking to delete does not make it one a device can cancel.
        assert_eq!(delete(&mut h, device).status, 410);
        assert_eq!(cancel(&mut h, device), by_key);
    }

    let new = Client::new(3);
    let request = recover_request(&mut h, &new, &[&a, &b]);
    assert_eq!(h.call(&request).status, 201);
    assert_eq!(h.changes(&mut a, "since=0").status, 200);
    // The delete that was sent cannot be sent again.
    let resp = h.call(&captured);
    assert_eq!(
        status_and_code(&resp),
        (401, "challenge_expired".to_owned())
    );
    assert_eq!(h.changes(&mut a, "since=0").status, 200);
}

/// Each signature does the one thing its label says.
fn a_signature_to_add_a_device_does_not_delete_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let new = Client::new(2);
    let forged = (401, "bad_signature".to_owned());

    let (nonce, expires) = challenge(&mut h);
    let adds = sign_recover(
        &wrapping(9),
        h.vault_id,
        &nonce,
        &new.ed_pub,
        &new.x_pub,
        &[],
    )
    .unwrap();
    let request = recovery_delete_body(&h, &adds, expires);
    assert_eq!(status_and_code(&h.call(&request)), forged);

    let deletes = sign_recovery_delete(&wrapping(9), h.vault_id, &nonce).unwrap();
    let body = serde_json::json!({
        "ed_pub": b64(&new.ed_pub),
        "x25519_pub": b64(&new.x_pub),
        "keep": [],
        "signature": b64(&deletes),
        "expires_at_ms": expires,
    })
    .to_string()
    .into_bytes();
    let request = Client::unsigned("POST", &h.vpath("/devices/recovery"), &body);
    assert_eq!(status_and_code(&h.call(&request)), forged);

    let other = sign_recovery_delete(&wrapping(8), h.vault_id, &nonce).unwrap();
    let request = recovery_delete_body(&h, &other, expires);
    assert_eq!(status_and_code(&h.call(&request)), forged);

    let request = key_delete_request(&mut h);
    h.now_ms += 600_001;
    let resp = h.call(&request);
    assert_eq!(
        status_and_code(&resp),
        (401, "challenge_expired".to_owned())
    );
    assert_eq!(h.changes(&mut a, "since=0").status, 200);
    assert_eq!(device_count(&mut h), 1);
}

/// The recovery key reads, so a person can be shown the devices before saying
/// which stay, a delete or not. It signs nothing that writes.
fn the_recovery_key_reads_and_writes_nothing_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([20; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, b"a note");
    assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    let mut key = key_client(&h, 9);
    let mut wrong = key_client(&h, 8);

    for deleting in [false, true] {
        if deleting {
            assert_eq!(delete(&mut h, &mut a).status, 200);
        }
        for path in ["/devices", "/epochs?since=0", "/changes?since=0"] {
            let path = h.vpath(path);
            let req = key.signed_at("GET", &path, b"", h.now_ms);
            let resp = h.call(&req);
            assert_eq!(resp.status, 200, "{path}: {}", error_code(&resp));
            // The list says when a running delete purges, and whose it is.
            if path.ends_with("/devices") {
                let running = json(&resp)["deleting"].clone();
                assert_eq!(running["by_key"].as_bool(), deleting.then_some(false));
                assert_eq!(running["purge_after_ms"].is_i64(), deleting);
            }
            let req = wrong.signed_at("GET", &path, b"", h.now_ms);
            let status = h.call(&req).status;
            assert_eq!(status, if deleting { 410 } else { 401 }, "{path}");
        }
        assert_eq!(h.get_blob(&mut key, blob).status, 200);
        let refused = (403, "wrong_scope".to_owned());
        let fresh = h.seal_blob(blob, Kind::DataBlob, b"other");
        assert_eq!(status_and_code(&h.put(&mut key, blob, &fresh)), refused);
        assert_eq!(status_and_code(&delete(&mut h, &mut key)), refused);
        assert_eq!(cancel(&mut h, &mut key), refused);
        let new = Client::new(4);
        let resp = enrol_answer(&mut h, &mut key, &new);
        assert_eq!(status_and_code(&resp), refused);
    }
}

/// Whatever was added, invited or held back, recovering with nothing kept
/// leaves this device alone.
fn recover_leaves_one_device_whatever_was_added_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut thief = Client::new(2);
    vault_of(&mut h, &mut a, &[&thief]);
    let open = open_session(&mut h, &mut thief, Some(&[4; 33]));
    for _ in 0..15 {
        h.now_ms += 60_000;
        open_session(&mut h, &mut thief, None);
    }
    h.peek(|store, vault| {
        for n in 0..512u32 {
            let mut ed_pub = [9u8; 32];
            ed_pub[..4].copy_from_slice(&n.to_be_bytes());
            store
                .add_device(
                    &vault,
                    DeviceRecord {
                        fingerprint: device_fingerprint(&ed_pub),
                        ed_pub,
                        x25519_pub: [0; 32],
                        scope: "admin".into(),
                        added_ms: 0,
                    },
                )
                .expect("added");
        }
    });
    let root = h.hold_root(&mut thief, 200, 2);

    let new = Client::new(3);
    let resp = recover(&mut h, &new);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    assert_eq!(json(&resp)["removed"].as_array().unwrap().len(), 514);
    assert_eq!(device_count(&mut h), 1);
    let path = h.vpath(&format!("/pairings/{open}/join-status"));
    assert_eq!(h.call(&Client::unsigned("GET", &path, b"")).status, 404);
    assert!(
        h.peek(move |store, vault| store.blob_state(&vault, &root))
            .is_none()
    );

    let revoked = (403, "revoked".to_owned());
    for gone in [&mut thief, &mut a] {
        let resp = h.changes(gone, "since=0");
        assert_eq!(status_and_code(&resp), revoked);
        assert_eq!(status_and_code(&delete(&mut h, gone)), revoked);
        assert_eq!(cancel(&mut h, gone), revoked);
        let resp = enrol_answer(&mut h, gone, &Client::new(5));
        assert_eq!(status_and_code(&resp), revoked);
    }
}

fn recover_keeps_only_the_devices_named_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    let mut c = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &c]);
    let mut new = Client::new(4);

    // The list is inside what the key signs: one added on the way is refused.
    let mut request = recover_request(&mut h, &new, &[&b]);
    let mut body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
    body["keep"] = serde_json::json!(named(&[&b, &c]));
    request.body = body.to_string().into_bytes();
    assert_eq!(
        status_and_code(&h.call(&request)),
        (401, "bad_signature".to_owned())
    );
    assert_eq!(device_count(&mut h), 3);

    // One named who was never added is not added.
    let stranger = Client::new(9);
    let request = recover_request(&mut h, &new, &[&b, &stranger]);
    let resp = h.call(&request);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    let mut removed: Vec<String> = serde_json::from_value(json(&resp)["removed"].clone()).unwrap();
    removed.sort();
    let mut gone = [&a, &c].map(|d| b64(&device_fingerprint(&d.ed_pub)));
    gone.sort();
    assert_eq!(removed, gone);
    assert_eq!(device_count(&mut h), 2);
    for stays in [&mut b, &mut new] {
        assert_eq!(h.changes(stays, "since=0").status, 200);
    }
    for gone in [&mut a, &mut c] {
        assert_eq!(h.changes(gone, "since=0").status, 403);
    }
    // Keeping a device that was removed does not bring it back.
    let request = recover_request(&mut h, &new, &[&a, &b]);
    assert_eq!(h.call(&request).status, 201);
    assert_eq!(h.changes(&mut a, "since=0").status, 403);
    assert_eq!(device_count(&mut h), 2);
}

fn recover_stops_a_thiefs_delete_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut thief = Client::new(2);
    vault_of(&mut h, &mut a, &[&thief]);
    assert_eq!(delete(&mut h, &mut thief).status, 200);
    let slot = h.vpath("/slot");
    assert_eq!(h.call(&Client::unsigned("GET", &slot, b"")).status, 200);

    let mut new = Client::new(3);
    let request = recover_request(&mut h, &new, &[&a]);
    let resp = h.call(&request);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    assert_eq!(h.changes(&mut new, "since=0").status, 200);
    assert_eq!(h.changes(&mut a, "since=0").status, 200);
    assert_eq!(delete(&mut h, &mut thief).status, 403);
    h.now_ms += WEEK_MS + 1;
    assert!(!h.peek({
        let now = h.now_ms;
        move |store, vault| delu_sync_server::purge_if_due(store, &vault, now)
    }));
}

/// A list naming a key that is not there would stop whoever reads the lists,
/// so none is taken: at the first key too.
fn a_device_list_is_taken_only_under_the_current_key_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    for (id, kind, epoch) in [
        (20, Kind::SnapshotManifest, 5),
        (21, Kind::SnapshotManifest, 0),
        (22, Kind::Manifest, 2),
    ] {
        let (_, _, resp) = put_at(&mut h, &mut a, id, kind, epoch);
        assert_eq!(error_code(&resp), "stale_epoch", "{kind:?} at {epoch}");
    }
    let (list, _, resp) = put_at(&mut h, &mut a, 23, Kind::SnapshotManifest, 1);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    // The feed says who sent each, so that a device can read the newest list
    // of each and no more.
    let page = json(&h.changes(&mut a, "since=0"));
    let rows = page["changes"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{page}");
    assert_eq!(rows[0]["blob_id"], list.to_string());
    assert_eq!(rows[0]["sender"], b64(&device_fingerprint(&a.ed_pub)));
}

/// The key takes a delete back and does nothing else: no device goes, and none
/// is added.
fn the_recovery_key_keeps_a_copy_and_signs_nobody_out_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);

    let cancel_request = |h: &mut Harness<S>, deletes: bool| {
        let (challenge, expires) = challenge(h);
        let sign = if deletes {
            sign_recovery_delete
        } else {
            sign_recovery_cancel
        };
        let signature = sign(&wrapping(9), h.vault_id, &challenge).unwrap();
        let body = serde_json::json!({ "signature": b64(&signature), "expires_at_ms": expires })
            .to_string()
            .into_bytes();
        Client::unsigned("POST", &h.vpath("/recovery-cancel"), &body)
    };

    assert_eq!(delete(&mut h, &mut a).status, 200);
    let request = cancel_request(&mut h, false);
    assert_eq!(h.call(&request).status, 200);
    assert_eq!(h.changes(&mut a, "since=0").status, 200);

    h.now_ms += 60_000;
    assert_eq!(key_delete(&mut h).status, 200);
    // A signature that deletes does not keep.
    let request = cancel_request(&mut h, true);
    assert_eq!(
        status_and_code(&h.call(&request)),
        (401, "bad_signature".to_owned())
    );
    h.now_ms += 60_000;
    let request = cancel_request(&mut h, false);
    assert_eq!(h.call(&request).status, 200);
    assert_eq!(h.changes(&mut a, "since=0").status, 200);
    assert_eq!(device_count(&mut h), 2);

    let mut key = key_client(&h, 9);
    let request = key.signed_at("GET", &h.vpath("/devices"), b"", h.now_ms);
    let reply = json(&h.call(&request));
    assert_eq!(reply["now_ms"], h.now_ms);
    assert!(reply["deleting"].is_null(), "{reply}");
}

fn recover_sent_twice_answers_the_same_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let new = Client::new(3);
    let first = recover_request(&mut h, &new, &[&b]);
    let resp = h.call(&first);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    let fingerprint = json(&resp)["fingerprint"].clone();

    // The reply was lost: the device asks again, over a new challenge.
    let again = recover_request(&mut h, &new, &[&b]);
    let resp = h.call(&again);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    assert_eq!(json(&resp)["fingerprint"], fingerprint);
    assert_eq!(json(&resp)["removed"], serde_json::json!([]));
    assert_eq!(device_count(&mut h), 2);
    // The very same request is not taken twice.
    let resp = h.call(&first);
    assert_eq!(
        status_and_code(&resp),
        (401, "challenge_expired".to_owned())
    );
}

fn revoke_then_reads_and_writes_stop_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let mut b = Client::new(2);
    enrol(&mut h, &mut a, &b);
    let blob = BlobId::from_bytes([40; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, b"shared");
    assert_eq!(h.put(&mut b, blob, &sealed).status, 201);

    // Replay of the enrol request (same nonce) is refused as replay.
    let path = h.vpath("/devices");
    // (Fresh enrol of a second device, captured, replayed identically.)
    let c = Client::new(3);
    let c_body = serde_json::json!({
        "ed_pub": b64(&c.ed_pub), "x25519_pub": b64(&c.x_pub), "scope": "admin",
    })
    .to_string()
    .into_bytes();
    let enrol_req = a.signed_at("POST", &path, &c_body, h.now_ms);
    assert_eq!(h.call(&enrol_req).status, 201);
    let replay = h.call(&enrol_req);
    assert_eq!(
        (replay.status, error_code(&replay).as_str()),
        (401, "replay")
    );
    // A freshly signed enrolment of the same device answers device_exists.
    let again = a.signed_at("POST", &path, &c_body, h.now_ms);
    let resp = h.call(&again);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "device_exists")
    );
    let _ = &c;

    // Revoke B; B's reads and writes stop at once with `revoked`.
    let root = h.hold_root(&mut a, 200, 2);
    let path = h.vpath("/epochs");
    let body = epoch_body(2, &[&b], root);
    let req = a.signed_at("POST", &path, &body, h.now_ms);
    assert_eq!(h.call(&req).status, 201);
    // Replaying the identical revoke request is refused as replay.
    let replay = h.call(&req);
    assert_eq!(
        (replay.status, error_code(&replay).as_str()),
        (401, "replay")
    );
    let got = h.get_blob(&mut b, blob);
    assert_eq!((got.status, error_code(&got).as_str()), (403, "revoked"));
    let sealed2 = h.seal_blob(BlobId::from_bytes([41; 16]), Kind::DataBlob, b"late");
    let resp = h.put(&mut b, BlobId::from_bytes([41; 16]), &sealed2);
    assert_eq!((resp.status, error_code(&resp).as_str()), (403, "revoked"));
    // The revoked device also cannot overwrite the existing blob.
    let evil = h.seal_blob(blob, Kind::DataBlob, b"evil");
    let resp = h.put(&mut b, blob, &evil);
    assert_eq!(resp.status, 403);
    assert_eq!(h.get_blob(&mut a, blob).body, sealed);
}

/// The body that removes `devices` and starts `epoch` from `root`. The server
/// keeps the record without reading it.
fn epoch_body(epoch: u16, devices: &[&Client], root: BlobId) -> Vec<u8> {
    let remove: Vec<String> = devices
        .iter()
        .map(|d| device_fingerprint_text(&d.ed_pub))
        .collect();
    // Every device a test makes stays unless removed, and the caller has read
    // everything.
    let keep: Vec<String> = (1..=9)
        .map(|seed| device_fingerprint_text(&Client::new(seed).ed_pub))
        .collect();
    epoch_request(
        epoch,
        &remove,
        &keep,
        u64::MAX,
        &[epoch.to_be_bytes()[1]; 40],
        root,
    )
}

/// A root nobody sent, for a removal the server refuses before it looks.
fn no_root() -> BlobId {
    BlobId::from_bytes([255; 16])
}

fn epoch_request(
    epoch: u16,
    remove: &[String],
    keep: &[String],
    after: u64,
    record: &[u8],
    root: BlobId,
) -> Vec<u8> {
    serde_json::json!({
        "root": root.to_string(),
        "epoch": epoch,
        "remove": remove,
        "keep": keep,
        "after": after,
        "record": b64(record),
    })
    .to_string()
    .into_bytes()
}

/// The fingerprints of `devices`, as `remove` and `keep` name them.
fn named(devices: &[&Client]) -> Vec<String> {
    devices
        .iter()
        .map(|d| device_fingerprint_text(&d.ed_pub))
        .collect()
}

/// A fingerprint no device has.
fn made_up(n: u32, i: u8) -> String {
    let mut bytes = [0xff; 16];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    bytes[4] = i;
    b64(&bytes)
}

/// Puts a manifest from `client` and returns its feed number.
fn manifest_from<S: TestServer>(h: &mut Harness<S>, client: &mut Client, id: u8) -> u64 {
    let (_, _, resp) = put_at(h, client, id, Kind::Manifest, 1);
    assert_eq!(resp.status, 201);
    json(&resp)["seq"].as_u64().expect("numbered")
}

/// What a device being removed sends does not put its removal out of date.
fn a_thief_sending_changes_does_not_delay_its_removal_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut thief = Client::new(2);
    vault_of(&mut h, &mut a, &[&thief]);
    let read = manifest_from(&mut h, &mut a, 70);
    // Sent between the remover's read and its removal.
    let late = manifest_from(&mut h, &mut thief, 71);
    assert!(late > read);
    let root = h.hold_root(&mut a, 200, 2);
    let body = epoch_request(2, &named(&[&thief]), &named(&[&a]), read, &[2; 40], root);
    assert_eq!(remove(&mut h, &mut a, &body), (201, String::new()));
    assert_eq!(error_code(&h.changes(&mut thief, "since=0")), "revoked");
}

/// Every enrolled device that does not stay goes, named or not, however many.
fn a_device_not_named_goes_too_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    let mut unnamed = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &unnamed]);
    // More than one removal can name.
    h.peek(|store, vault| {
        for n in 0..600u32 {
            let mut ed_pub = [9u8; 32];
            ed_pub[..4].copy_from_slice(&n.to_be_bytes());
            store
                .add_device(
                    &vault,
                    DeviceRecord {
                        fingerprint: device_fingerprint(&ed_pub),
                        ed_pub,
                        x25519_pub: [0; 32],
                        scope: "admin".into(),
                        added_ms: 0,
                    },
                )
                .expect("added");
        }
    });
    let root = h.hold_root(&mut a, 200, 2);
    let body = epoch_request(2, &named(&[&b]), &named(&[&a]), u64::MAX, &[2; 40], root);
    let req = a.signed_at("POST", &h.vpath("/epochs"), &body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    // The reply says who went, those nobody named too.
    let went = json(&resp);
    let went = went["removed"].as_array().expect("who went");
    assert_eq!(went.len(), 602);
    for gone in named(&[&b, &unnamed]) {
        assert!(went.iter().any(|f| f.as_str() == Some(gone.as_str())));
    }
    assert_eq!(h.peek(|store, vault| store.devices(&vault).len()), 1);
    for client in [&mut b, &mut unnamed] {
        assert_eq!(error_code(&h.changes(client, "since=0")), "revoked");
    }
}

/// The caller is one of those that stay: a removal cannot sign it out.
fn a_removal_that_leaves_the_caller_out_is_refused_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    let c = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &c]);
    let root = h.hold_root(&mut a, 200, 2);
    let body = epoch_request(2, &named(&[&b]), &named(&[&c]), u64::MAX, &[2; 40], root);
    assert_eq!(
        remove(&mut h, &mut a, &body),
        (409, "self_remove".to_owned())
    );
    assert_eq!(h.changes(&mut b, "since=0").status, 200, "nobody removed");
}

/// What a device that stays sent has to have been read. The device being
/// removed is not held for the refusal.
fn a_change_from_a_device_that_stays_still_makes_it_stale_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    let mut c = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &c]);
    let stays = manifest_from(&mut h, &mut c, 70);
    manifest_from(&mut h, &mut b, 71);
    let root = h.hold_root(&mut a, 200, 2);
    let (gone, keep) = (named(&[&b]), named(&[&a, &c]));
    let ask = |after| epoch_request(2, &gone, &keep, after, &[2; 40], root);
    assert_eq!(
        remove(&mut h, &mut a, &ask(stays - 1)),
        (409, "changes_arrived".to_owned())
    );
    manifest_from(&mut h, &mut b, 72);
    // Read up to what the one that stays sent: the other's counts for nothing.
    assert_eq!(remove(&mut h, &mut a, &ask(stays)), (201, String::new()));
}

/// A refused removal leaves nothing behind, however often it is made.
fn a_refused_removal_writes_no_row_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    let mut c = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &c]);
    manifest_from(&mut h, &mut c, 70);
    let root = h.hold_root(&mut a, 200, 2);
    let mut refused = |h: &mut Harness<S>, n: u32| {
        let gone: Vec<String> = named(&[&b])
            .into_iter()
            .chain((0..63).map(|i| made_up(n, i)))
            .collect();
        let body = epoch_request(2, &gone, &named(&[&a, &c]), 0, &[2; 40], root);
        // Under 30 a minute.
        h.now_ms += 2_500;
        assert_eq!(
            remove(h, &mut a, &body),
            (409, "changes_arrived".to_owned()),
            "{n}"
        );
    };
    // Until the replay records of the last minutes are as many as they get.
    for n in 0..500 {
        refused(&mut h, n);
    }
    let size = h.peek(|store, _| store.database_size());
    for n in 500..3178 {
        refused(&mut h, n);
    }
    let after = h.peek(|store, _| store.database_size());
    assert!(after <= size + 256 * 1024, "{size} grew to {after}");
    // Named every time, and it writes as before.
    manifest_from(&mut h, &mut b, 71);
}

/// Removals of nobody, and then one the server refuses that names the person:
/// the person still deletes.
fn removals_of_nobody_do_not_stop_the_delete_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut thief = Client::new(2);
    let mut c = Client::new(3);
    vault_of(&mut h, &mut a, &[&thief, &c]);
    manifest_from(&mut h, &mut c, 70);
    let everyone = named(&[&a, &thief, &c]);
    for epoch in 2..=12u8 {
        let root = h.hold_root(&mut thief, 100 + epoch, u16::from(epoch));
        let gone = [made_up(u32::from(epoch), 0)];
        let body = epoch_request(u16::from(epoch), &gone, &everyone, u64::MAX, &[2; 40], root);
        h.now_ms += 60_000;
        assert_eq!(remove(&mut h, &mut thief, &body), (201, String::new()));
    }
    let root = h.hold_root(&mut thief, 120, 13);
    let body = epoch_request(13, &named(&[&a]), &named(&[&thief, &c]), 0, &[2; 40], root);
    assert_eq!(
        remove(&mut h, &mut thief, &body),
        (409, "changes_arrived".to_owned())
    );
    let req = a.signed_at("DELETE", &h.vpath(""), b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(resp.status, 200, "{}", error_code(&resp));
}

fn key_records_come_a_page_at_a_time_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/epochs");
    let keep = [device_fingerprint_text(&a.ed_pub)];
    let mut roots = 0;
    let mut post = |h: &mut Harness<S>, epoch: u16, record: &[u8]| {
        // A device the server never heard of: nothing to enrol first.
        let gone = [b64(&[u8::try_from(epoch).unwrap(); 16])];
        // Each try has its own root, and each removal publishes one.
        roots += 1;
        let root = h.hold_root(&mut a, roots, epoch);
        let body = epoch_request(epoch, &gone, &keep, u64::MAX, record, root);
        assert!(body.len() <= delu_sync_server::adapter_support::body_cap_for("POST", &path));
        let req = a.signed_at("POST", &path, &body, h.now_ms);
        h.now_ms += 60_000;
        h.call(&req).status
    };
    // A record for 32 devices kept, 64 removed and their last changes, naming
    // a root.
    let largest =
        1 + 2 + 32 + 32 + 75 + 203 + 48 + 2 + 64 * 16 + 2 + 64 * 80 + 2 + 32 * 219 + 32 + 64;
    assert_eq!(post(&mut h, 2, &vec![1; largest]), 201);
    assert_eq!(post(&mut h, 3, &vec![1; 16 * 1024 + 1]), 400);
    for epoch in 3..=20 {
        assert_eq!(post(&mut h, epoch, &[1; 40]), 201);
    }
    let mut read = |h: &mut Harness<S>, since: u16| {
        let listing = h.vpath(&format!("/epochs?since={since}"));
        let req = a.signed_at("GET", &listing, b"", h.now_ms);
        json(&h.call(&req))
    };
    let first = read(&mut h, 0);
    assert_eq!(first["records"].as_array().map(Vec::len), Some(16));
    assert_eq!(first["has_more"], true);
    let rest = read(&mut h, 17);
    assert_eq!(rest["records"].as_array().map(Vec::len), Some(3));
    assert_eq!(rest["has_more"], false);
}

/// Each limit counts for the device that signed, so one that spends its own
/// share leaves the others theirs.
fn a_thief_spends_only_its_own_limit_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut thief = Client::new(2);
    vault_of(&mut h, &mut a, &[&thief]);
    let mut put = |h: &mut Harness<S>, n: u128| {
        let blob = BlobId::from_bytes(n.to_be_bytes());
        let sealed = h.seal_blob(blob, Kind::DataBlob, b"x");
        h.put(&mut thief, blob, &sealed).status
    };
    for n in 0..120 {
        assert_eq!(put(&mut h, 1000 + n), 201, "{n}");
    }
    assert_eq!(put(&mut h, 2000), 429);
    // The person's removal gets its root in.
    h.hold_root(&mut a, 200, 2);
}

/// Calls that change who is in, or the library itself, have a limit of their
/// own: 30 a minute a device, which bounds the replay records.
fn changes_to_who_is_in_are_limited_per_device_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut thief = Client::new(2);
    vault_of(&mut h, &mut a, &[&thief]);
    h.now_ms += 60_000;
    let again = Client::new(2);
    for n in 0..30 {
        let resp = enrol_answer(&mut h, &mut thief, &again);
        assert_eq!(resp.status, 409, "{n}");
    }
    let resp = enrol_answer(&mut h, &mut thief, &again);
    assert_eq!(status_and_code(&resp), (429, "rate_limited".to_owned()));
    assert!(resp.header("Retry-After").is_some());
    let req = thief.signed_at("DELETE", &h.vpath(""), b"", h.now_ms);
    assert_eq!(h.call(&req).status, 429);
    // The others have their own.
    let req = a.signed_at("DELETE", &h.vpath(""), b"", h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    let req = a.signed_at("POST", &h.vpath("/cancel-delete"), b"{}", h.now_ms);
    assert_eq!(h.call(&req).status, 200);
}

/// Any added device may cancel an ordinary delete, whoever asked for it.
fn any_added_device_cancels_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let b = Client::new(2);
    let c = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &c]);
    let mut devices = [a, b, c];
    for asks in 0..devices.len() {
        for cancels in 0..devices.len() {
            let req = devices[asks].signed_at("DELETE", &h.vpath(""), b"", h.now_ms);
            assert_eq!(h.call(&req).status, 200, "{asks} deletes");
            let path = h.vpath("/cancel-delete");
            let req = devices[cancels].signed_at("POST", &path, b"{}", h.now_ms);
            assert_eq!(h.call(&req).status, 200, "{cancels} cancels {asks}'s");
        }
    }
}

/// A library takes 32 devices. The recovery key still gets in.
fn the_33rd_device_is_refused_and_recover_is_not_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    for seed in 2..=32 {
        if seed == 20 {
            h.now_ms += 60_000;
        }
        enrol(&mut h, &mut a, &Client::new(seed));
    }
    h.now_ms += 60_000;
    let full = (409, "too_many_devices".to_owned());
    let one_more = Client::new(33);
    let resp = enrol_answer(&mut h, &mut a, &one_more);
    assert_eq!(status_and_code(&resp), full);
    let (_, resp) = pair_up(&mut h, &mut a, &one_more);
    assert_eq!(status_and_code(&resp), full);
    // One already in is told that, and its approval can be sent again.
    let resp = enrol_answer(&mut h, &mut a, &Client::new(2));
    assert_eq!(status_and_code(&resp), (409, "device_exists".to_owned()));
    assert_eq!(pair_up(&mut h, &mut a, &Client::new(2)).1.status, 200);
    assert_eq!(h.peek(|store, vault| store.devices(&vault).len()), 32);
    assert_eq!(recover(&mut h, &Client::new(34)).status, 201);
}

/// A removal takes at most 64 names and a 16 KiB record, and closes every
/// invite still open. One already approved is still collected.
fn a_removal_is_bounded_and_closes_open_invites_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let open = open_session(&mut h, &mut a, Some(&[4; 33]));
    let joiner = Client::new(7);
    let (approved, resp) = pair_up(&mut h, &mut a, &joiner);
    assert_eq!(resp.status, 200);
    let root = h.hold_root(&mut a, 200, 2);
    let keep = named(&[&a, &joiner]);
    let names = |more: u8| -> Vec<String> {
        named(&[&b])
            .into_iter()
            .chain((0..more).map(|i| made_up(1, i)))
            .collect()
    };
    let ask = |gone: &[String], record: usize| {
        epoch_request(2, gone, &keep, u64::MAX, &vec![2; record], root)
    };
    let bad = (400, "bad_request".to_owned());
    assert_eq!(remove(&mut h, &mut a, &ask(&names(64), 40)), bad);
    assert_eq!(remove(&mut h, &mut a, &ask(&names(0), 16 * 1024 + 1)), bad);
    let largest = ask(&names(63), 16 * 1024);
    assert_eq!(remove(&mut h, &mut a, &largest), (201, String::new()));
    let status = |h: &mut Harness<S>, id: &str| {
        let path = h.vpath(&format!("/pairings/{id}/join-status"));
        h.call(&Client::unsigned("GET", &path, b""))
    };
    assert_eq!(status(&mut h, &open).status, 404);
    assert_eq!(json(&status(&mut h, &approved))["status"], "ready");
}

/// A vault of the first of `clients` with the others enrolled.
fn vault_of<S: TestServer>(h: &mut Harness<S>, first: &mut Client, others: &[&Client]) {
    h.create_open(first);
    for other in others {
        enrol(h, first, other);
    }
}

/// The body of the key change that follows a Recover: nobody is removed, and
/// `keep` gets the new key.
fn change_body(keep: &[&Client], root: BlobId) -> Vec<u8> {
    epoch_request(2, &[], &named(keep), u64::MAX, &[2; 40], root)
}

fn enrol_status<S: TestServer>(
    h: &mut Harness<S>,
    admin: &mut Client,
    device: &Client,
) -> (u16, String) {
    status_and_code(&enrol_answer(h, admin, device))
}

fn invite_status<S: TestServer>(h: &mut Harness<S>, client: &mut Client) -> (u16, String) {
    let req = client.signed_at("POST", &h.vpath("/pairings"), b"{}", h.now_ms);
    status_and_code(&h.call(&req))
}

/// From a Recover to the key change that follows it, nobody is added and no
/// other device removes: what was chosen at Recover still stands when the key
/// is made.
fn no_device_is_added_or_removed_while_a_recover_waits_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let mut new = Client::new(3);
    let request = recover_request(&mut h, &new, &[&b]);
    assert_eq!(h.call(&request).status, 201);
    let waiting = (409, "recover_waiting".to_owned());

    for who in [&mut b, &mut new] {
        assert_eq!(enrol_status(&mut h, who, &Client::new(4)), waiting);
        assert_eq!(invite_status(&mut h, who), waiting);
    }
    // The recovery deleted every invite and none can be opened, so one put in
    // the store stands for a session that was there all the same.
    let session = PairingId::from_bytes([6; 16]);
    let expires_at_ms = h.now_ms + 60_000;
    h.peek(move |store, vault_id| {
        store
            .put_pairing(PairingRecord {
                vault_id,
                pairing_id: session,
                expires_at_ms,
                join_sealed: Some(vec![1]),
                wrap_sealed: None,
                hello: None,
                pake_msg_a: None,
                state: PairingState::Joined,
            })
            .unwrap();
    });
    let path = h.vpath(&format!("/pairings/{session}/approve"));
    let req = b.signed_at("POST", &path, b"{}", h.now_ms);
    assert_eq!(status_and_code(&h.call(&req)), waiting);
    // Another device removes nobody, and changes no key.
    let root = h.hold_root(&mut b, 200, 2);
    for body in [epoch_body(2, &[&new], root), change_body(&[&b, &new], root)] {
        assert_eq!(remove(&mut h, &mut b, &body), waiting);
    }
    assert_eq!(device_count(&mut h), 2);
    assert_eq!(h.peek(|store, vault| store.epoch(&vault)), 1);

    let root = h.hold_root(&mut new, 201, 2);
    let change = change_body(&[&b, &new], root);
    assert_eq!(remove(&mut h, &mut new, &change).0, 201);
    assert_eq!(enrol_status(&mut h, &mut b, &Client::new(4)).0, 201);
    assert_eq!(invite_status(&mut h, &mut b).0, 201);
}

/// The key is used on a second device while the first still waits: the second
/// waits now, and the first can no longer change the key.
fn a_later_recover_takes_over_the_wait_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let mut first = Client::new(3);
    let mut second = Client::new(4);
    let request = recover_request(&mut h, &first, &[&b]);
    assert_eq!(h.call(&request).status, 201);
    let request = recover_request(&mut h, &second, &[&b, &first]);
    assert_eq!(h.call(&request).status, 201);

    let root = h.hold_root(&mut first, 200, 2);
    let change = change_body(&[&b, &first], root);
    assert_eq!(
        remove(&mut h, &mut first, &change),
        (409, "recover_waiting".to_owned())
    );
    assert_eq!(h.changes(&mut second, "since=0").status, 200);
    assert_eq!(device_count(&mut h), 3);

    let root = h.hold_root(&mut second, 201, 2);
    let change = change_body(&[&b, &first, &second], root);
    assert_eq!(remove(&mut h, &mut second, &change).0, 201);
}

/// A Recover after which no key can be made holds nobody back.
fn a_recover_that_owes_no_change_holds_nobody_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let new = Client::new(3);
    let mut request = recover_request(&mut h, &new, &[&b]);
    let mut body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
    body["owes_change"] = false.into();
    request.body = body.to_string().into_bytes();
    assert_eq!(h.call(&request).status, 201);
    assert_eq!(invite_status(&mut h, &mut b).0, 201);
}

/// Deleting and keeping the copy stand beside the wait, for a device and for
/// the recovery key.
fn a_delete_is_not_held_by_a_waiting_recover_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let new = Client::new(3);
    let request = recover_request(&mut h, &new, &[&b]);
    assert_eq!(h.call(&request).status, 201);

    assert_eq!(delete(&mut h, &mut b).status, 200);
    assert_eq!(cancel(&mut h, &mut b).0, 200);
    assert_eq!(key_delete(&mut h).status, 200);
}

/// A key change may remove nobody: after a Recover that kept every device the
/// key changes all the same.
fn a_key_change_that_removes_nobody_is_taken_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let root = h.hold_root(&mut a, 200, 2);
    let req = a.signed_at(
        "POST",
        &h.vpath("/epochs"),
        &change_body(&[&a, &b], root),
        h.now_ms,
    );
    let resp = h.call(&req);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    assert_eq!(json(&resp)["removed"], serde_json::json!([]));
    for client in [&mut a, &mut b] {
        assert_eq!(json(&h.changes(client, "since=0"))["epoch"], 2);
    }
}

/// What `POST …/epochs` answers: the status and the error code.
fn remove<S: TestServer>(h: &mut Harness<S>, client: &mut Client, body: &[u8]) -> (u16, String) {
    let req = client.signed_at("POST", &h.vpath("/epochs"), body, h.now_ms);
    let resp = h.call(&req);
    (resp.status, error_code(&resp))
}

/// Puts an envelope of `kind` sealed for `epoch`, and returns it with the answer.
fn put_at<S: TestServer>(
    h: &mut Harness<S>,
    client: &mut Client,
    id: u8,
    kind: Kind,
    epoch: u16,
) -> (BlobId, Vec<u8>, Response) {
    let blob = BlobId::from_bytes([id; 16]);
    let sealed = h.seal_blob_at(blob, kind, epoch, &[id; 8]);
    let resp = h.put(client, blob, &sealed);
    (blob, sealed, resp)
}

/// The blob ids in the change feed, in order.
fn feed<S: TestServer>(h: &mut Harness<S>, client: &mut Client) -> Vec<String> {
    let page = json(&h.changes(client, "since=0"));
    page["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .map(|row| row["blob_id"].as_str().expect("id").to_owned())
        .collect()
}

/// Until the removal is made, its root is nowhere: not in the feed, not to be
/// read, and nothing else has changed. The removal then lands all at once.
fn a_root_is_held_back_until_the_removal_names_it_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let (old, _, resp) = put_at(&mut h, &mut a, 80, Kind::Manifest, 1);
    assert_eq!(resp.status, 201);

    let (root, sealed, resp) = put_at(&mut h, &mut a, 81, Kind::RootManifest, 2);
    assert_eq!((resp.status, json(&resp)["seq"].as_u64()), (201, Some(0)));
    // Sent again after a lost answer, it is answered the same.
    let again = h.put(&mut a, root, &sealed);
    assert_eq!((again.status, json(&again)["seq"].as_u64()), (201, Some(0)));

    // A removal cut off here has changed nothing.
    assert_eq!(feed(&mut h, &mut b), [old.to_string()]);
    let page = json(&h.changes(&mut b, "since=0"));
    assert_eq!(
        (page["epoch"].as_u64(), page["record"].is_null()),
        (Some(1), true)
    );
    for client in [&mut a, &mut b] {
        assert_eq!(h.get_blob(client, root).status, 404);
    }
    let mut absent = Vec::new();
    absent.extend_from_slice(&root.as_bytes());
    absent.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(h.get_blobs(&mut b, &[root]).body, absent);

    assert_eq!(remove(&mut h, &mut a, &epoch_body(2, &[&b], root)).0, 201);
    assert_eq!(feed(&mut h, &mut a), [old.to_string(), root.to_string()]);
    assert_eq!(json(&h.changes(&mut a, "since=0"))["epoch"], 2);
    let read = h.get_blob(&mut a, root);
    assert_eq!((read.status, read.body), (200, sealed.clone()));
    assert_eq!(h.get_blob(&mut b, root).status, 403);
    let again = h.put(&mut a, root, &sealed);
    assert_eq!((again.status, json(&again)["seq"].as_u64()), (200, Some(2)));
}

/// A removal that names a root has to name one it holds back itself, sealed
/// for the key the removal starts. A refusal removes nobody.
fn a_removal_naming_no_held_root_is_refused_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    let mut c = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &c]);
    let missing = (409, "root_missing".to_owned());
    let never_sent = BlobId::from_bytes([90; 16]);
    let (published, _, _) = put_at(&mut h, &mut a, 91, Kind::SnapshotManifest, 1);
    // Not sealed as a root: these are history, whatever key they name.
    let (summary, _, _) = put_at(&mut h, &mut a, 92, Kind::SnapshotManifest, 2);
    let (data, _, _) = put_at(&mut h, &mut a, 93, Kind::DataBlob, 2);
    let (other_devices, _, _) = put_at(&mut h, &mut c, 94, Kind::RootManifest, 2);
    // A root for any key but the next one is not taken at all.
    for (id, epoch) in [(99, 1), (100, 3)] {
        let (_, _, resp) = put_at(&mut h, &mut a, id, Kind::RootManifest, epoch);
        assert_eq!(error_code(&resp), "stale_epoch");
    }
    for root in [never_sent, published, summary, data, other_devices] {
        assert_eq!(
            remove(&mut h, &mut a, &epoch_body(2, &[&b], root)),
            missing,
            "{root}"
        );
    }
    let mut body: serde_json::Value =
        serde_json::from_slice(&epoch_body(2, &[&b], no_root())).expect("json");
    body["root"] = "not an id".into();
    assert_eq!(
        remove(&mut h, &mut a, body.to_string().as_bytes()),
        (400, "bad_request".to_owned())
    );
    assert_eq!(h.changes(&mut b, "since=0").status, 200, "nobody removed");
    assert_eq!(json(&h.changes(&mut a, "since=0"))["epoch"], 1);

    // After a removal, only a manifest for the very next key is taken.
    let (root, _, _) = put_at(&mut h, &mut a, 95, Kind::RootManifest, 2);
    assert_eq!(remove(&mut h, &mut a, &epoch_body(2, &[&b], root)).0, 201);
    for (id, kind, epoch) in [(96, Kind::RootManifest, 4), (97, Kind::DataBlob, 3)] {
        let (_, _, resp) = put_at(&mut h, &mut a, id, kind, epoch);
        assert_eq!(error_code(&resp), "stale_epoch");
    }
    // One sealed for this key is history, not a root for the next removal.
    let (current, _, resp) = put_at(&mut h, &mut a, 98, Kind::SnapshotManifest, 2);
    assert_eq!(resp.status, 201);
    assert_eq!(
        remove(&mut h, &mut a, &epoch_body(3, &[&c], current)),
        missing
    );
}

fn of_two_removals_one_lands_and_the_other_root_is_dropped_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let b = Client::new(2);
    let mut c = Client::new(3);
    vault_of(&mut h, &mut a, &[&b, &c]);
    let (first, _, _) = put_at(&mut h, &mut a, 100, Kind::RootManifest, 2);
    let (second, sealed, _) = put_at(&mut h, &mut c, 101, Kind::RootManifest, 2);
    assert_eq!(remove(&mut h, &mut a, &epoch_body(2, &[&b], first)).0, 201);
    assert_eq!(
        remove(&mut h, &mut c, &epoch_body(2, &[&b], second)),
        (409, "stale_epoch".to_owned())
    );
    assert_eq!(feed(&mut h, &mut c), [first.to_string()]);
    assert_eq!(h.get_blob(&mut c, second).status, 404);
    assert!(h.peek(move |store, vault| store.blob_state(&vault, &second).is_none()));
    assert_eq!(
        remove(&mut h, &mut c, &epoch_body(3, &[&b], second)),
        (409, "root_missing".to_owned())
    );
    // Sent again after the refusal it is sealed for the key now current, which
    // is not the one that sealed it: never into the feed.
    let again = h.put(&mut c, second, &sealed);
    assert_eq!(
        (again.status, error_code(&again).as_str()),
        (409, "stale_epoch")
    );
    assert_eq!(feed(&mut h, &mut c), [first.to_string()]);
}

/// A root that no removal names does not stay: its device's next one takes
/// its place.
fn a_device_holds_one_root_at_a_time_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let b = Client::new(2);
    vault_of(&mut h, &mut a, &[&b]);
    let (first, _, _) = put_at(&mut h, &mut a, 110, Kind::RootManifest, 2);
    let (second, _, _) = put_at(&mut h, &mut a, 111, Kind::RootManifest, 2);
    assert!(h.peek(move |store, vault| store.blob_state(&vault, &first).is_none()));
    assert_eq!(
        remove(&mut h, &mut a, &epoch_body(2, &[&b], first)),
        (409, "root_missing".to_owned())
    );
    assert_eq!(remove(&mut h, &mut a, &epoch_body(2, &[&b], second)).0, 201);
    assert_eq!(feed(&mut h, &mut a), [second.to_string()]);
}

fn a_new_epoch_removes_and_refuses_old_keys_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let mut b = Client::new(2);
    let mut c = Client::new(3);
    let absent = Client::new(9);
    h.create_open(&mut a);
    for other in [&b, &c] {
        let path = h.vpath("/devices");
        let body = serde_json::json!({
            "ed_pub": b64(&other.ed_pub),
            "x25519_pub": b64(&other.x_pub),
        })
        .to_string()
        .into_bytes();
        let req = a.signed_at("POST", &path, &body, h.now_ms);
        assert_eq!(h.call(&req).status, 201);
    }
    let before = BlobId::from_bytes([50; 16]);
    let old = h.seal_blob(before, Kind::DataBlob, b"before");
    assert_eq!(h.put(&mut a, before, &old).status, 201);
    let feed = json(&h.changes(&mut a, "since=0"));
    assert_eq!(
        (feed["epoch"].as_u64(), feed["record"].is_null()),
        (Some(1), true)
    );

    let path = h.vpath("/epochs");
    let refused: [(Vec<u8>, u16, &str); 2] = [
        // Not the next epoch.
        (epoch_body(3, &[&b], no_root()), 409, "stale_epoch"),
        // Removing itself.
        (epoch_body(2, &[&a], no_root()), 409, "self_remove"),
    ];
    for (body, status, code) in refused {
        let req = a.signed_at("POST", &path, &body, h.now_ms);
        let resp = h.call(&req);
        assert_eq!((resp.status, error_code(&resp).as_str()), (status, code));
    }
    assert_eq!(
        h.get_blob(&mut b, before).status,
        200,
        "nothing was removed"
    );

    // A device this server never heard of can be removed with the rest: it
    // may hold the key all the same.
    let root = h.hold_root(&mut a, 200, 2);
    let body = epoch_body(2, &[&b, &absent], root);
    let req = a.signed_at("POST", &path, &body, h.now_ms);
    assert_eq!(h.call(&req).status, 201);
    let got = h.get_blob(&mut b, before);
    assert_eq!((got.status, error_code(&got).as_str()), (403, "revoked"));
    // Neither gets in again with the same keys.
    for gone in [&b, &absent] {
        let body = serde_json::json!({
            "ed_pub": b64(&gone.ed_pub),
            "x25519_pub": b64(&gone.x_pub),
        })
        .to_string()
        .into_bytes();
        let req = a.signed_at("POST", &h.vpath("/devices"), &body, h.now_ms);
        let resp = h.call(&req);
        assert_eq!(
            (resp.status, error_code(&resp).as_str()),
            (409, "device_removed")
        );
    }
    // A second removal built on the old epoch is refused.
    let req = c.signed_at("POST", &path, &epoch_body(2, &[&a], no_root()), h.now_ms);
    assert_eq!(error_code(&h.call(&req)), "stale_epoch");

    let listing = h.vpath("/epochs?since=1");
    let req = c.signed_at("GET", &listing, b"", h.now_ms);
    let records = json(&h.call(&req));
    assert_eq!(records["epoch"], 2);
    assert_eq!(records["records"][0]["epoch"], 2);
    assert_eq!(records["records"][0]["record"], b64(&[2u8; 40]));
    let feed = json(&h.changes(&mut c, "since=0"));
    assert_eq!(feed["epoch"], 2);
    assert_eq!(feed["record"], delu_crypt::sha256_hex(&[2u8; 40]));

    // Under the old key only what is already stored is answered.
    assert_eq!(h.put(&mut c, before, &old).status, 200);
    let late = BlobId::from_bytes([51; 16]);
    let stale = h.seal_blob(late, Kind::DataBlob, b"late");
    let resp = h.put(&mut c, late, &stale);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "stale_epoch")
    );
    let mut rng = SequenceRandomSource::repeated(7);
    let fresh = seal(
        &mut rng,
        h.vault_key.as_bytes(),
        Kind::DataBlob,
        2,
        h.vault_id,
        late,
        b"late",
    )
    .unwrap();
    assert_eq!(h.put(&mut c, late, &fresh).status, 201);
}

fn wrong_scope_device_is_refused_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let mut reader = Client::new(5);
    let record = DeviceRecord {
        fingerprint: device_fingerprint(&reader.ed_pub),
        ed_pub: reader.ed_pub,
        x25519_pub: reader.x_pub,
        scope: "read".into(),
        added_ms: 0,
    };
    h.peek(|s, v| s.add_device(&v, record)).unwrap();
    let path = h.vpath("/devices");
    let req = reader.signed_at("GET", &path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (403, "wrong_scope")
    );
}

// Reason: one black-box scenario scripted start to finish; splitting it would scatter the protocol sequence it exists to pin.
#[allow(
    clippy::too_many_lines,
    reason = "one black-box scenario scripted start to finish; splitting it would scatter the protocol sequence it exists to pin"
)]
fn pairing_happy_path_forged_wrap_and_wrong_secret_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);

    // Open a session.
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(resp.status, 201);
    let pairing_id: PairingId = json(&resp)["pairing_id"].as_str().unwrap().parse().unwrap();
    let ctx = PairContext {
        vault_id: h.vault_id,
        pairing_id,
    };

    // The joiner seals its join message under the QR secret's pair key.
    let mut joiner = Client::new(7);
    let mut joiner_rng = SequenceRandomSource::new(vec![21u8; 128]);
    let secret = generate_pairing_secret(&mut joiner_rng).unwrap();
    let key = pair_key(&secret, ctx).unwrap();
    let mut eph_rng = SequenceRandomSource::new(vec![0xC3u8; 32]);
    let eph_secret = generate_wrap_secret(&mut eph_rng).unwrap();
    let payload = JoinPayload {
        ed_public: joiner.ed_pub,
        x25519_public: joiner.x_pub,
        wrap_signature: [0; 64],
        ephemeral_public: wrap_public_bytes(&eph_secret),
        device_name: "Phone".into(),
    };
    let sealed_join = seal_join(&mut joiner_rng, &key, ctx, &payload).unwrap();
    let body = serde_json::json!({ "sealed": b64(&sealed_join) })
        .to_string()
        .into_bytes();
    let path = h.vpath(&format!("/pairings/{pairing_id}/join"));
    let resp = h.call(&Client::unsigned("POST", &path, &body));
    assert_eq!(resp.status, 200);

    // The approver reads the join and opens it with the QR secret.
    let path = h.vpath(&format!("/pairings/{pairing_id}"));
    let req = a.signed_at("GET", &path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(json(&resp)["status"], "joined");
    let resp_json = json(&resp);
    let sealed_b64 = resp_json["sealed"].as_str().unwrap();
    let opened_join = open_join(&key, ctx, &b64_decode(sealed_b64)).unwrap();
    assert_eq!(opened_join.ed_public, joiner.ed_pub);
    let wrong_key = pair_key(&[0xEE; 32], ctx).unwrap();
    assert!(open_join(&wrong_key, ctx, &b64_decode(sealed_b64)).is_err());

    // Forged approval: a wrap signed by an impostor, presented by A, is
    // refused and enrols nobody; the session stays Joined.
    let wrap_payload = WrapPayload {
        vault_key: VaultKey::from_bytes([9; 32]),
        epoch: 1,
        head_manifest_id: BlobId::from_bytes([8; 16]),
        recovery_public: [7; 32],
    };
    let impostor = Client::new(8);
    let forged = seal_wrap(
        &mut joiner_rng,
        &key,
        ctx,
        &impostor.signing,
        &payload,
        &wrap_payload,
    )
    .unwrap();
    let body = serde_json::json!({ "sealed_wrap": b64(&forged) })
        .to_string()
        .into_bytes();
    let path = h.vpath(&format!("/pairings/{pairing_id}/approve"));
    let req = a.signed_at("POST", &path, &body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (403, "bad_signature")
    );
    assert!({
        let fp = device_fingerprint(&joiner.ed_pub);
        h.peek(move |s, v| s.device(&v, &fp)).is_none()
    });

    // Honest approval by the enrolled approver enrols the joiner.
    let wrap = seal_wrap(
        &mut joiner_rng,
        &key,
        ctx,
        &a.signing,
        &payload,
        &wrap_payload,
    )
    .unwrap();
    let body = serde_json::json!({ "sealed_wrap": b64(&wrap) })
        .to_string()
        .into_bytes();
    let path = h.vpath(&format!("/pairings/{pairing_id}/approve"));
    let req = a.signed_at("POST", &path, &body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!(resp.status, 200);
    // Replaying the identical approve request is refused as replay; a
    // freshly signed identical approval is idempotent (M3).
    let replay = h.call(&req);
    assert_eq!(
        (replay.status, error_code(&replay).as_str()),
        (401, "replay")
    );
    let req = a.signed_at("POST", &path, &body, h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    assert!({
        let fp = device_fingerprint(&joiner.ed_pub);
        h.peek(move |s, v| s.device(&v, &fp)).is_some()
    });
    // A wrap for a different joiner cannot replace the approved one (N3).
    let other = Client::new(9);
    let mut other_rng = SequenceRandomSource::new(vec![0xE3u8; 32]);
    let other_eph = generate_wrap_secret(&mut other_rng).unwrap();
    let other_payload = JoinPayload {
        ed_public: other.ed_pub,
        x25519_public: other.x_pub,
        wrap_signature: [0; 64],
        ephemeral_public: wrap_public_bytes(&other_eph),
        device_name: "Other".into(),
    };
    let other_wrap = seal_wrap(
        &mut joiner_rng,
        &key,
        ctx,
        &a.signing,
        &other_payload,
        &wrap_payload,
    )
    .unwrap();
    let other_body = serde_json::json!({ "sealed_wrap": b64(&other_wrap) })
        .to_string()
        .into_bytes();
    let req = a.signed_at("POST", &path, &other_body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "invalid_state")
    );
    // A second enrolled device re-approving the same joiner with its own
    // signature is idempotent (not 500, N5), and its wrap for a different
    // joiner is still refused without replacing the stored wrap.
    let b_wrap_same = seal_wrap(
        &mut joiner_rng,
        &key,
        ctx,
        &joiner.signing,
        &payload,
        &wrap_payload,
    )
    .unwrap();
    let b_body = serde_json::json!({ "sealed_wrap": b64(&b_wrap_same) })
        .to_string()
        .into_bytes();
    let req = joiner.signed_at("POST", &path, &b_body, h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    let b_wrap_other = seal_wrap(
        &mut joiner_rng,
        &key,
        ctx,
        &joiner.signing,
        &other_payload,
        &wrap_payload,
    )
    .unwrap();
    let b_body = serde_json::json!({ "sealed_wrap": b64(&b_wrap_other) })
        .to_string()
        .into_bytes();
    let req = joiner.signed_at("POST", &path, &b_body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "invalid_state")
    );

    // The joiner collects the wrap once and unwraps it; a wrong pairing
    // secret fails the MAC; reads do not delete, the ack does (M3).
    let path = h.vpath(&format!("/pairings/{pairing_id}/join-status"));
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(json(&resp)["status"], "ready");
    let wrap_b64 = json(&resp)["sealed_wrap"].as_str().unwrap().to_string();
    let wrap_bytes = b64_decode(&wrap_b64);
    let fingerprint = device_fingerprint(&a.ed_pub);
    assert!(
        open_wrap(
            &joiner.x_secret,
            &eph_secret,
            &joiner.ed_pub,
            &wrong_key,
            ctx,
            fingerprint,
            &wrap_bytes
        )
        .is_err()
    );
    let opened = open_wrap(
        &joiner.x_secret,
        &eph_secret,
        &joiner.ed_pub,
        &key,
        ctx,
        fingerprint,
        &wrap_bytes,
    )
    .unwrap();
    assert_eq!(opened.payload, wrap_payload);
    assert_eq!(opened.joiner_ed_public, joiner.ed_pub);
    // Reading does not delete (M3): a second collect still arrives, then
    // the joiner's ack deletes the session for good.
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(json(&resp)["status"], "ready");
    let ack_path = h.vpath(&format!("/pairings/{pairing_id}/join-status/ack"));
    // Unsigned ack (C02-04 review): a pairing-id holder who saw the QR
    // must not delete the approved wrap before collection.
    let resp = h.call(&Client::unsigned("POST", &ack_path, b""));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (401, "bad_signature")
    );
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(json(&resp)["status"], "ready");
    // Signed by another enrolled device (the approver): still refused —
    // only the wrap's pending joiner may acknowledge.
    let req = a.signed_at("POST", &ack_path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (403, "wrong_scope")
    );
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(json(&resp)["status"], "ready");
    // The joiner's own signed ack deletes the session for good.
    let req = joiner.signed_at("POST", &ack_path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(json(&resp)["status"], "done");
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(resp.status, 404);
    let _ = &mut joiner;
}
fn pairing_creation_rate_cap_and_prune_impl<S: TestServer>() {
    // Rate class (C02-01 review): default 10 creations per vault per
    // minute; the 11th signed POST /pairings answers 429.
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/pairings");
    for _ in 0..10 {
        let req = a.signed_at("POST", &path, b"{}", h.now_ms);
        assert_eq!(h.call(&req).status, 201);
    }
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
    assert_eq!(
        {
            let now = h.now_ms;
            h.peek(move |s, v| s.open_pairing_count(&v, now))
        },
        10
    );

    // Cap: with the rate raised, the 17th live session is refused even
    // though the minute budget is not spent.
    let mut h = Harness::<S>::new(CreationGate::Open);
    h.config.limits.pairings_per_min = 1_000_000;
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/pairings");
    let mut ids = Vec::new();
    for _ in 0..16 {
        let req = a.signed_at("POST", &path, b"{}", h.now_ms);
        let resp = h.call(&req);
        assert_eq!(resp.status, 201);
        ids.push(json(&resp)["pairing_id"].as_str().unwrap().to_string());
    }
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
    assert_eq!(
        {
            let now = h.now_ms;
            h.peek(move |s, v| s.open_pairing_count(&v, now))
        },
        16
    );

    // Prune on create: past every session's expiry, the next creation
    // sweeps the abandoned rows instead of counting them against the cap.
    h.now_ms += 600_001;
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    assert_eq!(h.call(&req).status, 201);
    assert_eq!(
        {
            let now = h.now_ms;
            h.peek(move |s, v| s.open_pairing_count(&v, now))
        },
        1
    );
    let first: PairingId = ids[0].parse().unwrap();
    assert_eq!(h.peek(move |s, v| s.pairing(&v, &first)), None);
}

fn pairing_expires_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let pairing_id: PairingId = json(&h.call(&req))["pairing_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    h.now_ms += 600_001;
    let path = h.vpath(&format!("/pairings/{pairing_id}/join"));
    let body = serde_json::json!({ "sealed": b64(b"junk") })
        .to_string()
        .into_bytes();
    let resp = h.call(&Client::unsigned("POST", &path, &body));
    assert_eq!((resp.status, error_code(&resp).as_str()), (410, "gone"));
    let path = h.vpath(&format!("/pairings/{pairing_id}"));
    let req = a.signed_at("GET", &path, b"", h.now_ms);
    let resp = h.call(&req);
    // The expired access answered 410 once and deleted the session (M5).
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (404, "not_found")
    );
}

/// Opens a session and, as the new device, sends the first message of the
/// digit exchange when `msg_a` is given.
fn open_session<S: TestServer>(h: &mut Harness<S>, a: &mut Client, msg_a: Option<&[u8]>) -> String {
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let pairing_id = json(&h.call(&req))["pairing_id"]
        .as_str()
        .unwrap()
        .to_string();
    if let Some(msg_a) = msg_a {
        let body = serde_json::json!({ "pake_msg_a": b64(msg_a) })
            .to_string()
            .into_bytes();
        let path = h.vpath(&format!("/pairings/{pairing_id}/join"));
        assert_eq!(h.call(&Client::unsigned("POST", &path, &body)).status, 200);
    }
    pairing_id
}

fn status_and_code(resp: &Response) -> (u16, String) {
    (resp.status, error_code(resp))
}

// Reason: one black-box scenario, both sides ending a session and a stranger trying.
#[allow(
    clippy::too_many_lines,
    reason = "one black-box scenario, both sides ending a session and a stranger trying"
)]
fn either_side_ends_a_pairing_and_a_stranger_learns_nothing_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let unknown = (404, "not_found".to_string());
    let msg_a: &[u8] = b"the new device's first message";
    let proof = b64(msg_a);
    let leave = |proof: &str| {
        serde_json::json!({ "proof": proof })
            .to_string()
            .into_bytes()
    };
    let reason = |why: &str| {
        serde_json::json!({ "reason": why })
            .to_string()
            .into_bytes()
    };

    // The adding device ends it: the digits did not match.
    let id = open_session(&mut h, &mut a, Some(msg_a));
    let end = h.vpath(&format!("/pairings/{id}/end"));
    let resp = h.call(&Client::unsigned("POST", &end, &reason("digits")));
    assert_eq!(resp.status, 401, "only an enrolled device signs it");
    let mut stranger = Client::new(9);
    let req = stranger.signed_at("POST", &end, &reason("digits"), h.now_ms);
    assert_eq!(h.call(&req).status, 401);
    for bad in ["stopped", "because", ""] {
        let req = a.signed_at("POST", &end, &reason(bad), h.now_ms);
        assert_eq!(h.call(&req).status, 400, "{bad}");
    }
    let req = a.signed_at("POST", &end, &reason("digits"), h.now_ms);
    let resp = h.call(&req);
    assert_eq!(resp.status, 200);
    assert_eq!(json(&resp)["reason"], "digits");

    // Twice is harmless, and the first reason stands.
    let req = a.signed_at("POST", &end, &reason("refused"), h.now_ms);
    let resp = h.call(&req);
    assert_eq!(resp.status, 200);
    assert_eq!(json(&resp)["reason"], "digits");

    // Both sides are told.
    let get = h.vpath(&format!("/pairings/{id}"));
    let req = a.signed_at("GET", &get, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(json(&resp)["status"], "ended");
    assert_eq!(json(&resp)["reason"], "digits");
    let poll = h.vpath(&format!("/pairings/{id}/join-status"));
    let told = h.vpath(&format!("/pairings/{id}/join-status?proof={proof}"));
    let resp = h.call(&Client::unsigned("GET", &told, b""));
    assert_eq!(json(&resp)["status"], "ended");
    assert_eq!(json(&resp)["reason"], "digits");

    // Anyone else reads what an unknown session reads, and nothing more is taken.
    let wrong = h.vpath(&format!(
        "/pairings/{id}/join-status?proof={}",
        b64(b"guess")
    ));
    for path in [&poll, &wrong] {
        let resp = h.call(&Client::unsigned("GET", path, b""));
        assert_eq!(status_and_code(&resp), unknown, "{path}");
    }
    let hello = h.vpath(&format!("/pairings/{id}/hello"));
    let resp = h.call(&Client::unsigned("GET", &hello, b""));
    assert_eq!(status_and_code(&resp), unknown);
    let join = h.vpath(&format!("/pairings/{id}/join"));
    let body = serde_json::json!({ "sealed": b64(b"second guess") })
        .to_string()
        .into_bytes();
    let resp = h.call(&Client::unsigned("POST", &join, &body));
    assert_eq!(status_and_code(&resp), unknown);
    let approve = h.vpath(&format!("/pairings/{id}/approve"));
    let req = a.signed_at("POST", &approve, b"{}", h.now_ms);
    assert_eq!(status_and_code(&h.call(&req)), unknown);

    // The new device stops: proved by what it sent, never by the id alone.
    let id = open_session(&mut h, &mut a, Some(msg_a));
    let path = h.vpath(&format!("/pairings/{id}/join/end"));
    let missing = h.vpath(&format!(
        "/pairings/{}/join/end",
        delu_crypt::PairingId::from_bytes([200; 16])
    ));
    let wrong = h.call(&Client::unsigned("POST", &path, &leave(&b64(b"guess"))));
    assert_eq!(status_and_code(&wrong), unknown);
    let resp = h.call(&Client::unsigned("POST", &missing, &leave(&proof)));
    assert_eq!(resp.body, wrong.body, "a wrong proof reads like no session");
    for _ in 0..2 {
        let resp = h.call(&Client::unsigned("POST", &path, &leave(&proof)));
        assert_eq!(resp.status, 200);
        assert_eq!(json(&resp)["reason"], "stopped");
    }
    let get = h.vpath(&format!("/pairings/{id}"));
    let req = a.signed_at("GET", &get, b"", h.now_ms);
    assert_eq!(json(&h.call(&req))["reason"], "stopped");

    // Nobody has joined: only the adding device can end it.
    let id = open_session(&mut h, &mut a, None);
    let path = h.vpath(&format!("/pairings/{id}/join/end"));
    let resp = h.call(&Client::unsigned("POST", &path, &leave("")));
    assert_eq!(status_and_code(&resp), unknown);
    let end = h.vpath(&format!("/pairings/{id}/end"));
    let req = a.signed_at("POST", &end, &reason("refused"), h.now_ms);
    assert_eq!(h.call(&req).status, 200);

    // A device already added is not taken back.
    let id = open_session(&mut h, &mut a, Some(msg_a));
    let pairing: PairingId = id.parse().unwrap();
    h.peek(move |s, v| {
        let mut record = s.pairing(&v, &pairing).unwrap();
        record.state = PairingState::Approved;
        s.update_pairing(record).unwrap();
    });
    let end = h.vpath(&format!("/pairings/{id}/end"));
    let req = a.signed_at("POST", &end, &reason("refused"), h.now_ms);
    assert_eq!(h.call(&req).status, 409);

    // Out of time, an ended session is an unknown one to both sides.
    let id = open_session(&mut h, &mut a, Some(msg_a));
    let end = h.vpath(&format!("/pairings/{id}/end"));
    let req = a.signed_at("POST", &end, &reason("refused"), h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    h.now_ms += 600_001;
    let path = h.vpath(&format!("/pairings/{id}/join/end"));
    let resp = h.call(&Client::unsigned("POST", &path, &leave(&proof)));
    assert_eq!(status_and_code(&resp), unknown);
    let told = h.vpath(&format!("/pairings/{id}/join-status?proof={proof}"));
    let resp = h.call(&Client::unsigned("GET", &told, b""));
    assert_eq!(status_and_code(&resp), unknown);
}

// Reason: one black-box scenario scripted start to finish (slot fetch, enrol, forgery, expiry), as above.
#[allow(
    clippy::too_many_lines,
    reason = "one black-box scenario scripted start to finish (slot fetch, enrol, forgery, expiry), as above"
)]
fn recovery_flow_slot_holder_enrols_nobody_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let devices_before = h.peek(|s, v| s.devices(&v).len());

    // Anyone holding the vault id can fetch the slot; that enrols nobody.
    let path = h.vpath("/slot");
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(resp.status, 200);
    assert_eq!(json(&resp)["slot"], b64(&[7u8; 104]));
    assert_eq!(json(&resp)["recovery_pub"], b64(&[8u8; 32]));
    assert_eq!(h.peek(|s, v| s.devices(&v).len()), devices_before);

    // Challenge + enrolment signature from the vault key's enrolment key.
    let mut recovered = Client::new(6);
    let path = h.vpath("/recovery-challenge");
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(resp.status, 200);
    let challenge = b64_decode(json(&resp)["challenge"].as_str().unwrap());
    let expires1 = json(&resp)["expires_at_ms"].as_i64().unwrap();
    let challenge: [u8; 32] = challenge.try_into().expect("32-byte challenge");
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
    let signature = sign_recover(
        &wrapping,
        h.vault_id,
        &challenge,
        &recovered.ed_pub,
        &recovered.x_pub,
        &[],
    )
    .unwrap();
    let body = serde_json::json!({
        "ed_pub": b64(&recovered.ed_pub),
        "x25519_pub": b64(&recovered.x_pub),
        "keep": [],
        "signature": b64(&signature),
        "expires_at_ms": expires1,
        "scope": "admin",
    })
    .to_string()
    .into_bytes();
    let path = h.vpath("/devices/recovery");
    let resp = h.call(&Client::unsigned("POST", &path, &body));
    assert_eq!(resp.status, 201);
    assert_eq!(
        json(&resp)["fingerprint"],
        device_fingerprint_text(&recovered.ed_pub)
    );

    // The recovered device can now make signed calls.
    let path = h.vpath("/devices");
    let req = recovered.signed_at("GET", &path, b"", h.now_ms);
    assert_eq!(h.call(&req).status, 200);

    // A signature from the wrong wrapping key fails, and junk attempts
    // consume nothing (M1): the same challenge still answers a good
    // signature afterwards, and only that success consumes it.
    h.now_ms += 1;
    let path = h.vpath("/recovery-challenge");
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    let challenge2 = b64_decode(json(&resp)["challenge"].as_str().unwrap());
    let expires2 = json(&resp)["expires_at_ms"].as_i64().unwrap();
    let mut stranger = Client::new(7);
    let challenge2: [u8; 32] = challenge2.try_into().expect("32-byte challenge");
    let wrong_wrapping = delu_crypt::recovery_wrapping_key(
        &delu_crypt::RecoveryKey::from_bytes([8; 16]),
        &(0u8..16).collect::<Vec<u8>>(),
        delu_crypt::SlotParams {
            memory_kib: 16 * 1024,
            iterations: 1,
            lanes: 1,
        },
    )
    .unwrap();
    let bad_sig = sign_recover(
        &wrong_wrapping,
        h.vault_id,
        &challenge2,
        &stranger.ed_pub,
        &stranger.x_pub,
        &[],
    )
    .unwrap();
    let body = serde_json::json!({
        "ed_pub": b64(&stranger.ed_pub),
        "x25519_pub": b64(&stranger.x_pub),
        "keep": [],
        "signature": b64(&bad_sig),
        "expires_at_ms": expires2,
    })
    .to_string()
    .into_bytes();
    let path = h.vpath("/devices/recovery");
    for _ in 0..2 {
        let resp = h.call(&Client::unsigned("POST", &path, &body));
        assert_eq!(
            (resp.status, error_code(&resp).as_str()),
            (401, "bad_signature")
        );
    }
    assert!({
        let fp = device_fingerprint(&stranger.ed_pub);
        h.peek(move |s, v| s.device(&v, &fp)).is_none()
    });
    let good_sig = sign_recover(
        &wrapping,
        h.vault_id,
        &challenge2,
        &stranger.ed_pub,
        &stranger.x_pub,
        &[],
    )
    .unwrap();
    let body = serde_json::json!({
        "ed_pub": b64(&stranger.ed_pub),
        "x25519_pub": b64(&stranger.x_pub),
        "keep": [],
        "signature": b64(&good_sig),
        "expires_at_ms": expires2,
    })
    .to_string()
    .into_bytes();
    let resp = h.call(&Client::unsigned("POST", &path, &body));
    assert_eq!(resp.status, 201);
    let resp = h.call(&Client::unsigned("POST", &path, &body));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (401, "challenge_expired")
    );

    // An expired challenge is refused as expired.
    let path = h.vpath("/recovery-challenge");
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    let challenge3 = b64_decode(json(&resp)["challenge"].as_str().unwrap());
    let expires3 = json(&resp)["expires_at_ms"].as_i64().unwrap();
    let challenge3: [u8; 32] = challenge3.try_into().expect("32-byte challenge");
    let sig3 = sign_recover(
        &wrapping,
        h.vault_id,
        &challenge3,
        &stranger.ed_pub,
        &stranger.x_pub,
        &[],
    )
    .unwrap();
    h.now_ms += 600_001;
    let body = serde_json::json!({
        "ed_pub": b64(&stranger.ed_pub),
        "x25519_pub": b64(&stranger.x_pub),
        "keep": [],
        "signature": b64(&sig3),
        "expires_at_ms": expires3,
    })
    .to_string()
    .into_bytes();
    let path = h.vpath("/devices/recovery");
    let resp = h.call(&Client::unsigned("POST", &path, &body));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (401, "challenge_expired")
    );
    let _ = &mut stranger;
}

fn clock_skew_answer_shape_and_order_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/devices");
    // Validly signed, but 400 s stale: clock_skew with the server time.
    let req = a.signed_at("GET", &path, b"", h.now_ms - 400_000);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (401, "clock_skew")
    );
    assert_eq!(json(&resp)["error"]["server_time_ms"], h.now_ms);
    // Stale AND badly signed: signature is checked first.
    let mut req = a.signed_at("GET", &path, b"", h.now_ms - 400_000);
    req.headers[3].1 = b64(&[0u8; 64]);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (401, "bad_signature")
    );
}

fn a_long_history_is_read_at_once_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([80; 16]);
    let sealed = h.seal_blob(blob, Kind::Manifest, b"one change");
    assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    // A new device reads every change there is: thousands of small blobs.
    for read in 0..6_000 {
        assert_eq!(h.get_blob(&mut a, blob).status, 200, "read {read}");
    }
    let resp = h.get_blob(&mut a, blob);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
}

/// A device reads the feed from its start to join and to remove a device, a
/// page at a time: 600 pages hold 300,000 rows.
fn a_long_feed_is_read_at_once_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/changes?since=0&limit=500");
    for read in 0..600 {
        let req = a.signed_at("GET", &path, b"", h.now_ms);
        assert_eq!(h.call(&req).status, 200, "read {read}");
    }
    let req = a.signed_at("GET", &path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
    assert!(resp.header("Retry-After").is_some());
}

fn reads_are_limited_by_their_bytes_too_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([81; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, &vec![7; 100_000]);
    assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    h.config.limits.get_blob_bytes_per_min = u32::try_from(sealed.len() * 2).unwrap();
    for _ in 0..2 {
        assert_eq!(h.get_blob(&mut a, blob).status, 200);
    }
    let resp = h.get_blob(&mut a, blob);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
    assert!(resp.header("Retry-After").is_some());
    // An id that is not there costs no bytes, and the next minute starts over.
    let missing = BlobId::from_bytes([82; 16]);
    assert_eq!(h.get_blob(&mut a, missing).status, 404);
    h.now_ms += 60_000;
    assert_eq!(h.get_blob(&mut a, blob).status, 200);
}

/// A batched reply taken apart: each id, with its bytes if the server has it.
fn blobs_in(resp: &Response) -> Vec<(BlobId, Option<Vec<u8>>)> {
    assert_eq!(resp.status, 200, "{}", String::from_utf8_lossy(&resp.body));
    let mut left = resp.body.as_slice();
    let mut out = Vec::new();
    while !left.is_empty() {
        let id = BlobId::from_bytes(left[..16].try_into().unwrap());
        let len = u32::from_le_bytes(left[16..20].try_into().unwrap());
        left = &left[20..];
        if len == u32::MAX {
            out.push((id, None));
        } else {
            out.push((id, Some(left[..len as usize].to_vec())));
            left = &left[len as usize..];
        }
    }
    out
}

/// The Worker's object wakes with nothing but its database, bytes and all.
#[test]
fn a_store_opened_anew_answers_a_batched_read_from_its_database() {
    let exec = RusqliteExec::new();
    let mut h = Harness::<SqlStore<RusqliteExec>>::new(CreationGate::Open);
    h.server = SqlStore::new(exec.clone());
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let (one, sealed) = stored(&mut h, &mut a, 105, Kind::DataBlob, 10);
    let missing = BlobId::from_bytes([106; 16]);
    h.server = SqlStore::new(exec);
    let resp = h.get_blobs(&mut a, &[one, missing]);
    assert_eq!(resp.status, 200);
    let mut expected = one.as_bytes().to_vec();
    expected.extend_from_slice(&u32::try_from(sealed.len()).unwrap().to_le_bytes());
    expected.extend_from_slice(&sealed);
    expected.extend_from_slice(&missing.as_bytes());
    expected.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(resp.body, expected);
}

/// Stores one blob of about `len` bytes and gives back its sealed bytes.
fn stored<S: TestServer>(
    h: &mut Harness<S>,
    client: &mut Client,
    n: u8,
    kind: Kind,
    len: usize,
) -> (BlobId, Vec<u8>) {
    let blob = BlobId::from_bytes([n; 16]);
    let sealed = h.seal_blob(blob, kind, &vec![n; len]);
    assert_eq!(h.put(client, blob, &sealed).status, 201);
    (blob, sealed)
}

fn several_blobs_come_in_one_reply_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let first = stored(&mut h, &mut a, 90, Kind::Manifest, 10);
    let second = stored(&mut h, &mut a, 91, Kind::DataBlob, 100_000);
    let missing = BlobId::from_bytes([92; 16]);
    let resp = h.get_blobs(&mut a, &[second.0, missing, first.0, second.0]);
    assert_eq!(
        blobs_in(&resp),
        [
            (second.0, Some(second.1.clone())),
            (missing, None),
            (first.0, Some(first.1)),
            (second.0, Some(second.1)),
        ]
    );
}

/// A reply stops before 8 MiB, but always holds its first blob: the caller
/// asks for the rest.
fn a_batched_reply_is_cut_at_its_cap_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let large = stored(&mut h, &mut a, 93, Kind::Manifest, 9 << 20);
    let small: Vec<BlobId> = (94..100)
        .map(|n| stored(&mut h, &mut a, n, Kind::DataBlob, 3 << 19).0)
        .collect();
    let mut ids = vec![large.0];
    ids.extend(&small);
    let got = blobs_in(&h.get_blobs(&mut a, &ids));
    assert_eq!(got, [(large.0, Some(large.1))]);
    let got = blobs_in(&h.get_blobs(&mut a, &small));
    assert_eq!(got.len(), 5, "five of 1.5 MiB pass under 8 MiB");
    assert!(got.iter().map(|(id, _)| *id).eq(small[..5].iter().copied()));
}

fn a_batched_read_counts_each_blob_and_byte_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blobs: Vec<(BlobId, Vec<u8>)> = (100..103)
        .map(|n| stored(&mut h, &mut a, n, Kind::DataBlob, 1000))
        .collect();
    let ids: Vec<BlobId> = blobs.iter().map(|(id, _)| *id).collect();

    h.config.limits.get_blob_per_min = 2;
    assert_eq!(blobs_in(&h.get_blobs(&mut a, &ids)).len(), 2);
    let resp = h.get_blobs(&mut a, &ids[2..]);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
    assert!(resp.header("Retry-After").is_some());

    h.now_ms += 60_000;
    h.config.limits.get_blob_per_min = 6_000;
    h.config.limits.get_blob_bytes_per_min = u32::try_from(blobs[0].1.len()).unwrap();
    assert_eq!(blobs_in(&h.get_blobs(&mut a, &ids)).len(), 1);
    assert_eq!(h.get_blob(&mut a, ids[0]).status, 429, "one allowance");
}

fn a_malformed_batched_read_is_refused_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let one = BlobId::from_bytes([104; 16]);
    assert_eq!(h.get_blobs(&mut a, &[one; 256]).status, 200);
    for body in [
        r#"{"ids":[]}"#.to_owned(),
        r#"{"ids":["nonsense"]}"#.to_owned(),
        r#"{"ids":7}"#.to_owned(),
        "ids".to_owned(),
        serde_json::json!({ "ids": vec![one.to_string(); 257] }).to_string(),
    ] {
        let resp = h.ask_blobs(&mut a, &body);
        assert_eq!(resp.status, 400, "{body}");
    }
    let mut stranger = Client::new(9);
    assert_eq!(h.get_blobs(&mut stranger, &[one]).status, 401);
}

fn rate_limit_and_oversize_codes_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    h.config.limits.put_per_min = 2;
    let mut a = Client::new(1);
    h.create_open(&mut a);
    for i in 0..2u8 {
        let blob = BlobId::from_bytes([50 + i; 16]);
        let sealed = h.seal_blob(blob, Kind::DataBlob, b"x");
        assert_eq!(h.put(&mut a, blob, &sealed).status, 201);
    }
    let blob = BlobId::from_bytes([52; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, b"x");
    let resp = h.put(&mut a, blob, &sealed);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
    assert!(resp.header("Retry-After").is_some());
    assert_eq!(count_stored_changes(&mut h), 2);

    // Oversize data envelope (over the 2 MiB data cap) is 413.
    let mut h2 = Harness::<S>::new(CreationGate::Open);
    let mut a2 = Client::new(1);
    h2.create_open(&mut a2);
    let mut big = vec![0u8; 2 * 1024 * 1024 + 1];
    big[1] = 1; // data kind
    let resp = h2.put(&mut a2, BlobId::from_bytes([60; 16]), &big);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (413, "too_large")
    );
    // The same size under a manifest kind byte is also over the smaller
    // configured manifest cap in this harness.
    h2.config.limits.manifest_envelope_max = 1024 * 1024;
    let mut manifestish = vec![0u8; 2 * 1024 * 1024];
    manifestish[1] = 2;
    let resp = h2.put(&mut a2, BlobId::from_bytes([61; 16]), &manifestish);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (413, "too_large")
    );
}

fn vault_delete_grace_cancel_and_purge_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([70; 16]);
    let sealed = h.seal_blob(blob, Kind::DataBlob, b"bye");
    assert_eq!(h.put(&mut a, blob, &sealed).status, 201);

    let path = h.vpath("");
    let req = a.signed_at("DELETE", &path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, json(&resp)["status"].as_str()),
        (200, Some("deleting"))
    );

    // A device's calls answer 410 during the grace, with the date and who can
    // cancel. The recovery key's way in stays open.
    let slot_path = h.vpath("/slot");
    let resp = h.call(&Client::unsigned("GET", &slot_path, b""));
    assert_eq!(resp.status, 200);
    let resp = h.get_blob(&mut a, blob);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (410, "vault_deleting")
    );

    assert_eq!(
        json(&resp)["error"]["purge_after_ms"],
        h.now_ms + 7 * 24 * 60 * 60 * 1000
    );
    assert_eq!(json(&resp)["error"]["by_key"], false);

    // Signed cancel inside the grace restores the vault.
    let cancel_path = h.vpath("/cancel-delete");
    let cancel_req = a.signed_at("POST", &cancel_path, b"", h.now_ms);
    let resp = h.call(&cancel_req);
    assert_eq!(
        (resp.status, json(&resp)["status"].as_str()),
        (200, Some("active"))
    );
    assert_eq!(h.get_blob(&mut a, blob).status, 200);

    // Delete again and let the grace lapse: the vault is purged.
    let req = a.signed_at("DELETE", &path, b"", h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    // Replaying the captured cancel inside the new grace is refused (M4).
    let resp = h.call(&cancel_req);
    assert_eq!((resp.status, error_code(&resp).as_str()), (401, "replay"));
    // The adapter entry point purges only once the grace has elapsed (M6).
    assert!(!{
        let now = h.now_ms;
        h.peek(move |s, v| delu_sync_server::purge_if_due(s, &v, now))
    });
    h.now_ms += 7 * 24 * 60 * 60 * 1000 + 1;
    assert!({
        let now = h.now_ms;
        h.peek(move |s, v| delu_sync_server::purge_if_due(s, &v, now))
    });
    let resp = h.call(&Client::unsigned("GET", &slot_path, b""));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (404, "vault_not_found")
    );
    assert!(h.peek(|s, v| s.vault(&v)).is_none());
    assert_eq!(count_stored_blobs(&mut h), 0);
}

fn unknown_and_later_endpoints_answer_not_found_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let blob = BlobId::from_bytes([80; 16]);
    let path = h.vpath(&format!("/blobs/{blob}"));
    let req = a.signed_at("DELETE", &path, b"", h.now_ms);
    assert_eq!(h.call(&req).status, 404);
    let path = h.vpath("");
    let req = a.signed_at("PATCH", &path, b"{}", h.now_ms);
    assert_eq!(h.call(&req).status, 404);
    let req = Client::unsigned("GET", "/v1/unknown", b"");
    assert_eq!(h.call(&req).status, 404);
    let req = Client::unsigned("GET", "/v1/vaults/nope/slot", b"");
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (400, "bad_request")
    );
}

fn recovery_challenges_outstanding_survive_junk_impl<S: TestServer>() {
    // Stateless challenges (verification N2): nothing stored server-side to
    // evict, junk attempts consume nothing, each challenge answers once.
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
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
    let get_challenge = |h: &mut Harness<S>| -> ([u8; 32], i64) {
        let path = h.vpath("/recovery-challenge");
        let resp = h.call(&Client::unsigned("GET", &path, b""));
        assert_eq!(resp.status, 200);
        (
            b64_decode(json(&resp)["challenge"].as_str().unwrap())
                .try_into()
                .expect("32-byte challenge"),
            json(&resp)["expires_at_ms"].as_i64().unwrap(),
        )
    };
    let (c1, e1) = get_challenge(&mut h);
    h.now_ms += 1;
    let (c2, e2) = get_challenge(&mut h);
    assert_ne!(c1, c2);
    let mut d1 = Client::new(6);
    let mut d2 = Client::new(7);
    let enrol = |h: &mut Harness<S>,
                 device: &Client,
                 challenge: &[u8; 32],
                 wrapping: &delu_crypt::RecoveryWrappingKey,
                 expires_at_ms: i64| {
        let sig = sign_recover(
            wrapping,
            h.vault_id,
            challenge,
            &device.ed_pub,
            &device.x_pub,
            &[],
        )
        .unwrap();
        let body = serde_json::json!({
            "ed_pub": b64(&device.ed_pub),
            "x25519_pub": b64(&device.x_pub),
            "keep": [],
            "signature": b64(&sig),
            "expires_at_ms": expires_at_ms,
        })
        .to_string()
        .into_bytes();
        let path = h.vpath("/devices/recovery");
        h.call(&Client::unsigned("POST", &path, &body))
    };
    let wrong_wrapping = delu_crypt::recovery_wrapping_key(
        &delu_crypt::RecoveryKey::from_bytes([8; 16]),
        &(0u8..16).collect::<Vec<u8>>(),
        delu_crypt::SlotParams {
            memory_kib: 16 * 1024,
            iterations: 1,
            lanes: 1,
        },
    )
    .unwrap();
    // Junk first: wrong-key signature over c1 consumes nothing.
    assert_eq!(enrol(&mut h, &d1, &c1, &wrong_wrapping, e1).status, 401);
    // Both outstanding challenges still answer, in either order.
    assert_eq!(enrol(&mut h, &d1, &c2, &wrapping, e2).status, 201);
    assert_eq!(enrol(&mut h, &d2, &c1, &wrapping, e1).status, 201);
    // And both are now consumed.
    assert_eq!(
        error_code(&enrol(&mut h, &d1, &c1, &wrapping, e1)).as_str(),
        "challenge_expired"
    );
    let _ = (&mut d1, &mut d2);
}

fn revoked_cannot_cancel_or_approve_and_wrong_state_approve_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let mut b = Client::new(2);
    enrol(&mut h, &mut a, &b);
    // Approve before any join is a state error, not a signature error.
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let pairing_id = json(&h.call(&req))["pairing_id"]
        .as_str()
        .unwrap()
        .to_string();
    let approve_path = h.vpath(&format!("/pairings/{pairing_id}/approve"));
    let body = serde_json::json!({ "sealed_wrap": b64(&[0u8; 347]) })
        .to_string()
        .into_bytes();
    let req = a.signed_at("POST", &approve_path, &body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "invalid_state")
    );
    // Revoke B, then B can neither cancel a deletion nor approve a pairing.
    let root = h.hold_root(&mut a, 200, 2);
    let path = h.vpath("/epochs");
    let req = a.signed_at("POST", &path, &epoch_body(2, &[&b], root), h.now_ms);
    assert_eq!(h.call(&req).status, 201);
    let vault_path = h.vpath("");
    let req = a.signed_at("DELETE", &vault_path, b"", h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    let cancel_path = h.vpath("/cancel-delete");
    let req = b.signed_at("POST", &cancel_path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!((resp.status, error_code(&resp).as_str()), (403, "revoked"));
    let req = a.signed_at("POST", &cancel_path, b"", h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    let req = b.signed_at("POST", &approve_path, &body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!((resp.status, error_code(&resp).as_str()), (403, "revoked"));
}

fn join_body_over_cap_is_too_large_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let pairing_id = json(&h.call(&req))["pairing_id"]
        .as_str()
        .unwrap()
        .to_string();
    let join_path = h.vpath(&format!("/pairings/{pairing_id}/join"));
    let body = serde_json::json!({ "sealed": b64(&vec![7u8; 2000]) })
        .to_string()
        .into_bytes();
    let resp = h.call(&Client::unsigned("POST", &join_path, &body));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (413, "too_large")
    );
}

fn join_status_poll_budget_is_per_session_impl<S: TestServer>() {
    // Verification N1: unauthenticated polls of made-up pairing ids must
    // not spend the vault's authenticated changes budget, and one session's
    // poll budget does not starve another session or the changes feed.
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    h.config.limits.changes_per_min = 2;
    h.config.limits.pairing_polls_per_min = 2;
    for i in 0..10u8 {
        let fake = delu_crypt::PairingId::from_bytes([100 + i; 16]);
        let path = h.vpath(&format!("/pairings/{fake}/join-status"));
        let resp = h.call(&Client::unsigned("GET", &path, b""));
        assert_eq!(resp.status, 404);
    }
    // The authenticated changes budget is untouched by the spam above.
    let path = h.vpath("/changes?since=0");
    let req = a.signed_at("GET", &path, b"", h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    // A real session gets its own budget: two polls pass, the third is 429.
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let pairing_id = json(&h.call(&req))["pairing_id"]
        .as_str()
        .unwrap()
        .to_string();
    let poll = h.vpath(&format!("/pairings/{pairing_id}/join-status"));
    assert_eq!(h.call(&Client::unsigned("GET", &poll, b"")).status, 200);
    assert_eq!(h.call(&Client::unsigned("GET", &poll, b"")).status, 200);
    let resp = h.call(&Client::unsigned("GET", &poll, b""));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
}

fn manual_hello_and_pake_msg_flow_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let pairing_id = json(&h.call(&req))["pairing_id"]
        .as_str()
        .unwrap()
        .to_string();
    let hello_path = h.vpath(&format!("/pairings/{pairing_id}/hello"));
    // Nothing stored yet: waiting. The approver uploads once (signed).
    let resp = h.call(&Client::unsigned("GET", &hello_path, b""));
    assert_eq!(json(&resp)["status"], "waiting");
    let body = serde_json::json!({ "hello": b64(b"hello-bytes") })
        .to_string()
        .into_bytes();
    let req = a.signed_at("POST", &hello_path, &body, h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    let req = a.signed_at("POST", &hello_path, &body, h.now_ms);
    let resp = h.call(&req);
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (409, "invalid_state")
    );
    // The joiner fetches it; a lost response retries the same read (the
    // hello is not consumed by reading, review M3).
    let resp = h.call(&Client::unsigned("GET", &hello_path, b""));
    assert_eq!(json(&resp)["status"], "ready");
    assert_eq!(json(&resp)["hello"], b64(b"hello-bytes"));
    let resp = h.call(&Client::unsigned("GET", &hello_path, b""));
    assert_eq!(json(&resp)["status"], "ready");
    assert_eq!(json(&resp)["hello"], b64(b"hello-bytes"));

    // Manual join: PAKE initiator message first, then the sealed join.
    let join_path = h.vpath(&format!("/pairings/{pairing_id}/join"));
    let body = serde_json::json!({ "pake_msg_a": b64(b"msg-a") })
        .to_string()
        .into_bytes();
    let resp = h.call(&Client::unsigned("POST", &join_path, &body));
    assert_eq!(json(&resp)["status"], "pake-started");
    // The hello is cleared once the PAKE message arrives (session moved on).
    let resp = h.call(&Client::unsigned("GET", &hello_path, b""));
    assert_eq!(json(&resp)["status"], "waiting");
    let resp = h.call(&Client::unsigned("POST", &join_path, &body));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (429, "rate_limited")
    );
    // The approver polls and sees the initiator message.
    let poll_path = h.vpath(&format!("/pairings/{pairing_id}"));
    let req = a.signed_at("GET", &poll_path, b"", h.now_ms);
    let resp = h.call(&req);
    assert_eq!(json(&resp)["status"], "pake-started");
    assert_eq!(json(&resp)["pake_msg_a"], b64(b"msg-a"));
    // Then the sealed join lands; a second sealed join is refused.
    let body = serde_json::json!({ "sealed": b64(b"sealed-join") })
        .to_string()
        .into_bytes();
    let resp = h.call(&Client::unsigned("POST", &join_path, &body));
    assert_eq!(json(&resp)["status"], "joined");
    let resp = h.call(&Client::unsigned("POST", &join_path, &body));
    assert_eq!(resp.status, 429);

    // An expired session answers 410 gone for the hello fetch too.
    let path = h.vpath("/pairings");
    let req = a.signed_at("POST", &path, b"{}", h.now_ms);
    let resp = h.call(&req);
    let pairing2 = json(&resp)["pairing_id"]
        .as_str()
        .unwrap_or_else(|| {
            panic!(
                "pairing create failed: {}",
                String::from_utf8_lossy(&resp.body)
            )
        })
        .to_string();
    h.now_ms += 600_001;
    let hello2 = h.vpath(&format!("/pairings/{pairing2}/hello"));
    let resp = h.call(&Client::unsigned("GET", &hello2, b""));
    assert_eq!((resp.status, error_code(&resp).as_str()), (410, "gone"));
}

fn b64_decode(text: &str) -> Vec<u8> {
    delu_crypt::b64_decode(text).expect("decode wire base64")
}

fn lower_case_vault_id_in_path_is_refused_impl<S: TestServer>() {
    // Canonical text form only: a lower-case spelling must not reach the
    // store as the same vault (Worker: it would name a second object).
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let lower = h.vault_id.to_string().to_lowercase();
    assert_ne!(lower, h.vault_id.to_string());
    let path = format!("/v1/vaults/{lower}/slot");
    let resp = h.call(&Client::unsigned("GET", &path, b""));
    assert_eq!(
        (resp.status, error_code(&resp).as_str()),
        (400, "bad_request")
    );
}

// Every scenario above runs against both stores: the in-memory store
// (the original suite) and SqlStore over SQLite (m5). The SqlStore
// run folds in the Worker's flush+commit step via TestServer.
/// Each scenario against each server.
/// A client tells an old server from a current one by this (§7.5), so a
/// success and a refusal alike carry it.
fn every_answer_names_the_server_version_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    let version = delu_sync_server::SERVER_VERSION.to_string();
    let header = delu_sync_server::VERSION_HEADER;
    let created = h.create(&mut a);
    assert_eq!(created.status, 201);
    assert_eq!(created.header(header), Some(version.as_str()));
    let refused = h.call(&Client::unsigned("GET", "/v1/nothing", b""));
    assert_eq!(refused.status, 404);
    assert_eq!(refused.header(header), Some(version.as_str()));
}

macro_rules! conformance {
    ($($scenario:ident: $run:ident,)*) => {$(
        mod $scenario {
            use super::*;

            #[test]
            fn memory() {
                $run::<MemoryStore>();
            }

            #[test]
            fn sql() {
                $run::<SqlStore<RusqliteExec>>();
            }

            #[cfg(feature = "axum")]
            #[test]
            fn served() {
                $run::<Served>();
            }
        }
    )*};
}

// Clearing old versions (docs/spec/sync-clearing.md section 3). Days and counts
// are written out: they are what the design promises.

const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;

fn unneeded<S: TestServer>(h: &mut Harness<S>, client: &mut Client, ids: &[BlobId]) -> Response {
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    let body = serde_json::json!({ "ids": ids }).to_string();
    let path = h.vpath("/unneeded");
    let req = client.signed_at("POST", &path, body.as_bytes(), h.now_ms);
    h.call(&req)
}

/// Names `ids`, and returns how many objects the request cleared.
fn name<S: TestServer>(h: &mut Harness<S>, client: &mut Client, ids: &[BlobId]) -> u64 {
    let resp = unneeded(h, client, ids);
    assert_eq!(resp.status, 200, "{}", String::from_utf8_lossy(&resp.body));
    json(&resp)["cleared"].as_u64().expect("cleared")
}

fn put_kind<S: TestServer>(h: &mut Harness<S>, client: &mut Client, id: u32, kind: Kind) -> BlobId {
    let mut bytes = [0xee; 16];
    bytes[..4].copy_from_slice(&id.to_be_bytes());
    let blob = BlobId::from_bytes(bytes);
    let sealed = h.seal_blob(blob, kind, &bytes);
    assert_eq!(h.put(client, blob, &sealed).status, 201);
    blob
}

fn file<S: TestServer>(h: &mut Harness<S>, client: &mut Client, id: u32) -> BlobId {
    put_kind(h, client, id, Kind::DataBlob)
}

fn list<S: TestServer>(h: &mut Harness<S>, client: &mut Client, id: u32) -> BlobId {
    put_kind(h, client, id, Kind::Manifest)
}

fn there<S: TestServer>(h: &mut Harness<S>, client: &mut Client, blob: BlobId) -> bool {
    h.get_blob(client, blob).status == 200
}

/// A library with its creator and `others` added to it.
fn library<S: TestServer>(others: u8) -> (Harness<S>, Client, Vec<Client>) {
    let mut h = Harness::<S>::new(CreationGate::Open);
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let others: Vec<Client> = (0..others).map(|n| Client::new(2 + n)).collect();
    for other in &others {
        enrol(&mut h, &mut a, other);
    }
    (h, a, others)
}

fn nothing_goes_until_every_device_named_it_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(2);
    let x = file(&mut h, &mut a, 1);
    let l = list(&mut h, &mut a, 2);
    list(&mut h, &mut a, 3);
    name(&mut h, &mut a, &[x, l]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 0);
    name(&mut h, &mut others[0], &[x, l]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 0, "the third has not said");
    assert!(there(&mut h, &mut a, x) && there(&mut h, &mut a, l));
    name(&mut h, &mut others[1], &[x, l]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 2);
    assert!(!there(&mut h, &mut a, x) && !there(&mut h, &mut a, l));
}

fn and_not_before_seven_days_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let x = file(&mut h, &mut a, 1);
    name(&mut h, &mut a, &[x]);
    h.now_ms += 5 * DAY;
    // The last to say so starts the seven days.
    name(&mut h, &mut others[0], &[x]);
    let last = h.now_ms;
    h.now_ms = last + 7 * DAY - 1;
    assert_eq!(name(&mut h, &mut a, &[]), 0);
    assert!(there(&mut h, &mut a, x));
    h.now_ms += HOUR;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
    assert!(!there(&mut h, &mut a, x));
}

fn naming_again_does_not_start_the_seven_days_again_impl<S: TestServer>() {
    let (mut h, mut a, _) = library::<S>(0);
    let x = file(&mut h, &mut a, 1);
    name(&mut h, &mut a, &[x]);
    h.now_ms += 6 * DAY;
    name(&mut h, &mut a, &[x]);
    h.now_ms += DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
}

fn content_does_not_wait_for_a_device_away_for_30_days_and_a_list_does_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let early = file(&mut h, &mut a, 1);
    // It has named something before, and is then not heard from.
    name(&mut h, &mut others[0], &[early]);
    let x = file(&mut h, &mut a, 2);
    let l = list(&mut h, &mut a, 3);
    list(&mut h, &mut a, 4);
    name(&mut h, &mut a, &[x, l]);
    h.now_ms += 29 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 0);
    assert!(there(&mut h, &mut a, x));
    h.now_ms += 2 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
    assert!(!there(&mut h, &mut a, x));
    assert!(there(&mut h, &mut a, l), "a list waits however long");
    assert!(
        there(&mut h, &mut a, early),
        "nobody but the absent one named it"
    );
}

fn a_device_that_reads_the_feed_is_waited_for_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let early = file(&mut h, &mut a, 1);
    name(&mut h, &mut others[0], &[early]);
    let x = file(&mut h, &mut a, 2);
    name(&mut h, &mut a, &[x]);
    h.now_ms += 20 * DAY;
    assert_eq!(h.changes(&mut others[0], "since=0").status, 200);
    h.now_ms += 20 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 0, "read 20 days ago");
    assert!(there(&mut h, &mut a, x));
    h.now_ms += 12 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1, "read 32 days ago");
}

fn a_device_that_never_named_anything_is_always_waited_for_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let x = file(&mut h, &mut a, 1);
    assert_eq!(h.changes(&mut others[0], "since=0").status, 200);
    name(&mut h, &mut a, &[x]);
    h.now_ms += 400 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 0);
    assert!(there(&mut h, &mut a, x));
    // One added after the names is one such.
    let late = Client::new(9);
    name(&mut h, &mut others[0], &[x]);
    enrol(&mut h, &mut a, &late);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 0);
    assert!(there(&mut h, &mut a, x));
}

fn a_removed_devices_names_are_forgotten_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let x = file(&mut h, &mut a, 1);
    let y = file(&mut h, &mut a, 2);
    name(&mut h, &mut a, &[x]);
    h.now_ms += 6 * DAY;
    // Its word would start the seven days again, and `y` waits for it.
    name(&mut h, &mut others[0], &[x]);
    name(&mut h, &mut a, &[y]);
    let root = h.hold_root(&mut a, 200, 2);
    let body = epoch_body(2, &[&others[0]], root);
    assert_eq!(remove(&mut h, &mut a, &body).0, 201);
    let refused = unneeded(&mut h, &mut others[0], &[y]);
    assert_eq!(
        (refused.status, error_code(&refused).as_str()),
        (403, "revoked")
    );
    h.now_ms += DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
    assert!(!there(&mut h, &mut a, x));
    h.now_ms += 6 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1, "it is not waited for");
    assert!(!there(&mut h, &mut a, y));
}

fn recover_forgets_what_a_thief_named_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let x = file(&mut h, &mut a, 1);
    let mut thief = others.remove(0);
    // The thief removes the person's device, then names what it needs.
    let root = h.hold_root(&mut thief, 200, 2);
    let body = epoch_body(2, &[&a], root);
    assert_eq!(remove(&mut h, &mut thief, &body).0, 201);
    name(&mut h, &mut thief, &[x]);
    h.now_ms += 6 * DAY;
    let mut fresh = Client::new(7);
    assert_eq!(recover(&mut h, &fresh).status, 201);
    h.now_ms += 2 * DAY;
    assert_eq!(name(&mut h, &mut fresh, &[]), 0);
    assert!(there(&mut h, &mut fresh, x));
    // Only this device's own word counts, from when it gives it.
    name(&mut h, &mut fresh, &[x]);
    h.now_ms += 6 * DAY;
    assert_eq!(name(&mut h, &mut fresh, &[]), 0);
    h.now_ms += DAY;
    assert_eq!(name(&mut h, &mut fresh, &[]), 1);
}

fn a_cleared_list_leaves_the_feed_and_the_last_row_seen_stays_impl<S: TestServer>() {
    let (mut h, mut a, _) = library::<S>(0);
    let x = file(&mut h, &mut a, 1);
    let old = list(&mut h, &mut a, 2);
    let newest = list(&mut h, &mut a, 3);
    name(&mut h, &mut a, &[x, old, newest]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 2);
    // A file keeps its number, a list does not, and the newest row stays
    // whatever was said about it: a device checks that it still shows.
    assert_eq!(feed(&mut h, &mut a), [x.to_string(), newest.to_string()]);
    let seen = json(&h.changes(&mut a, "since=2"));
    assert_eq!(seen["changes"][0]["seq"], 3);
    assert_eq!(seen["changes"][0]["blob_id"], newest.to_string());
    assert!(!there(&mut h, &mut a, x) && there(&mut h, &mut a, newest));
    // Numbers are not used again, and what is no longer newest can go.
    let next = list(&mut h, &mut a, 4);
    assert_eq!(json(&h.changes(&mut a, "since=3"))["changes"][0]["seq"], 4);
    h.now_ms += HOUR;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
    assert_eq!(feed(&mut h, &mut a), [x.to_string(), next.to_string()]);
}

fn only_files_and_lists_ever_go_impl<S: TestServer>() {
    let (mut h, mut a, _) = library::<S>(0);
    let bundle = put_kind(&mut h, &mut a, 1, Kind::SecretBundle);
    let snapshot = put_kind(&mut h, &mut a, 2, Kind::SnapshotManifest);
    let root = h.hold_root(&mut a, 200, 2);
    list(&mut h, &mut a, 3);
    let unknown = BlobId::from_bytes([123; 16]);
    name(&mut h, &mut a, &[bundle, snapshot, root, unknown]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
    assert!(
        there(&mut h, &mut a, bundle),
        "a kind the rule does not know"
    );
    assert!(!there(&mut h, &mut a, snapshot));
    // The held root is still there for its removal.
    let body = epoch_body(2, &[], root);
    assert_eq!(remove(&mut h, &mut a, &body).0, 201);
}

/// Puts a summary or a list sealed under the key of `epoch`.
fn sent_under<S: TestServer>(
    h: &mut Harness<S>,
    client: &mut Client,
    id: u8,
    kind: Kind,
    epoch: u16,
) -> BlobId {
    let (blob, _, resp) = put_at(h, client, id, kind, epoch);
    assert_eq!(resp.status, 201, "{}", error_code(&resp));
    blob
}

fn no_root_goes_and_older_histories_keep_each_senders_newest_summary_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let mut b = others.remove(0);
    let summary = Kind::SnapshotManifest;
    // The first history: two devices send summaries, then a removal.
    let first_a = sent_under(&mut h, &mut a, 1, summary, 1);
    let first_b = sent_under(&mut h, &mut b, 2, summary, 1);
    let second_a = sent_under(&mut h, &mut a, 3, summary, 1);
    let first_root = h.hold_root(&mut a, 201, 2);
    assert_eq!(
        remove(&mut h, &mut a, &epoch_body(2, &[], first_root)).0,
        201
    );
    // The second: one device, two summaries, then another removal.
    let old = sent_under(&mut h, &mut a, 4, summary, 2);
    let kept = sent_under(&mut h, &mut a, 5, summary, 2);
    let second_root = h.hold_root(&mut a, 202, 3);
    assert_eq!(
        remove(&mut h, &mut a, &epoch_body(3, &[], second_root)).0,
        201
    );
    // The current one.
    let early = sent_under(&mut h, &mut a, 6, summary, 3);
    let later = sent_under(&mut h, &mut a, 7, summary, 3);
    sent_under(&mut h, &mut a, 8, Kind::Manifest, 3);
    let all = [
        first_a,
        first_b,
        second_a,
        first_root,
        old,
        kept,
        second_root,
        early,
        later,
    ];
    name(&mut h, &mut a, &all);
    name(&mut h, &mut b, &all);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 4);
    for (blob, what) in [
        (first_root, "a root a newer one replaced"),
        (second_root, "the newest root"),
        (first_b, "the newest of the second device"),
        (second_a, "the newest of the first device"),
        (kept, "the newest of the second history"),
    ] {
        assert!(there(&mut h, &mut a, blob), "{what}");
    }
    for gone in [first_a, old, early, later] {
        assert!(!there(&mut h, &mut a, gone));
    }
}

fn clearing_stops_at_500_objects_and_runs_once_an_hour_impl<S: TestServer>() {
    let mut h = Harness::<S>::new(CreationGate::Open);
    h.config.limits.put_per_min = 10_000;
    let mut a = Client::new(1);
    h.create_open(&mut a);
    let files: Vec<BlobId> = (0..510).map(|n| file(&mut h, &mut a, n)).collect();
    name(&mut h, &mut a, &files);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 500);
    h.now_ms += HOUR - 1;
    assert_eq!(name(&mut h, &mut a, &[]), 0);
    h.now_ms += 1;
    assert_eq!(name(&mut h, &mut a, &[]), 10);
    assert!(files.iter().all(|x| !there(&mut h, &mut a, *x)));
}

fn a_clock_that_went_back_clears_nothing_impl<S: TestServer>() {
    let (mut h, mut a, _) = library::<S>(0);
    let x = file(&mut h, &mut a, 1);
    h.now_ms += 100 * DAY;
    name(&mut h, &mut a, &[x]);
    h.now_ms = NOW;
    assert_eq!(name(&mut h, &mut a, &[]), 0);
    assert!(there(&mut h, &mut a, x));
    // A run the clock was ahead for does not put off the next one for good.
    h.now_ms = NOW + 200 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
    h.now_ms = NOW + 10 * DAY;
    let y = file(&mut h, &mut a, 2);
    // The first request after it only notes the time, and waiting starts there.
    name(&mut h, &mut a, &[y]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[]), 1);
}

fn ids_of_another_library_name_nothing_impl<S: TestServer>() {
    let (mut h, mut a, _) = library::<S>(0);
    let mine = h.vault_id;
    h.vault_id = VaultId::from_bytes([2; 16]);
    let mut other = Client::new(8);
    h.create_open(&mut other);
    let theirs = file(&mut h, &mut other, 1);
    h.vault_id = mine;
    name(&mut h, &mut a, &[theirs]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[theirs]), 0);
    h.vault_id = VaultId::from_bytes([2; 16]);
    assert!(there(&mut h, &mut other, theirs));
    // Nor did that count as their own device's word.
    h.now_ms += HOUR;
    assert_eq!(name(&mut h, &mut other, &[]), 0);
}

fn a_malformed_or_unwelcome_naming_is_refused_impl<S: TestServer>() {
    let (mut h, mut a, _) = library::<S>(0);
    let x = file(&mut h, &mut a, 1);
    let many = |n: usize| vec![x; n];
    assert_eq!(unneeded(&mut h, &mut a, &many(2000)).status, 200);
    let over = unneeded(&mut h, &mut a, &many(2001));
    assert_eq!(
        (over.status, error_code(&over).as_str()),
        (400, "bad_request")
    );
    let path = h.vpath("/unneeded");
    for body in [&br#"{"ids":["nonsense"]}"#[..], b"{}", b"[]"] {
        let req = a.signed_at("POST", &path, body, h.now_ms);
        assert_eq!(h.call(&req).status, 400);
    }
    // Taken once.
    let req = a.signed_at("POST", &path, br#"{"ids":[]}"#, h.now_ms);
    assert_eq!(h.call(&req).status, 200);
    let again = h.call(&req);
    assert_eq!((again.status, error_code(&again).as_str()), (401, "replay"));
    // The recovery key writes nothing here.
    let mut key = key_client(&h, 9);
    let keyed = unneeded(&mut h, &mut key, &[x]);
    assert_eq!(
        (keyed.status, error_code(&keyed).as_str()),
        (403, "wrong_scope")
    );
    // Nothing is cleared while the library is being deleted.
    h.now_ms += 8 * DAY;
    assert_eq!(delete(&mut h, &mut a).status, 200);
    assert_eq!(unneeded(&mut h, &mut a, &[]).status, 410);
}

fn two_devices_at_the_same_moment_clear_each_object_once_impl<S: TestServer>() {
    let (mut h, mut a, mut others) = library::<S>(1);
    let x = file(&mut h, &mut a, 1);
    name(&mut h, &mut a, &[x]);
    name(&mut h, &mut others[0], &[x]);
    h.now_ms += 8 * DAY;
    assert_eq!(name(&mut h, &mut a, &[x]), 1);
    assert_eq!(name(&mut h, &mut others[0], &[x]), 0);
}

/// The same two, sent together to the server over HTTP.
#[cfg(feature = "axum")]
#[test]
fn two_requests_sent_together_clear_each_object_once() {
    let (mut h, mut a, mut others) = library::<Served>(1);
    let files: Vec<BlobId> = (0..20).map(|n| file(&mut h, &mut a, n)).collect();
    name(&mut h, &mut a, &files);
    name(&mut h, &mut others[0], &files);
    h.now_ms += 8 * DAY;
    h.server.clock.store(h.now_ms, Ordering::SeqCst);
    let addr = h.server.listening.as_ref().expect("listening").1;
    let path = h.vpath("/unneeded");
    let requests = [&mut a, &mut others[0]].map(|client| {
        let mut req = client.signed_at("POST", &path, br#"{"ids":[]}"#, h.now_ms);
        req.headers
            .push(("X-Forwarded-For".into(), "10.9.9.9".into()));
        req
    });
    let mut cleared: Vec<u64> = std::thread::scope(|scope| {
        let sent = requests
            .each_ref()
            .map(|req| scope.spawn(move || common::try_http(addr, req).expect("http")));
        sent.map(|thread| {
            let resp = thread.join().expect("thread");
            assert_eq!(resp.status, 200);
            json(&resp)["cleared"].as_u64().expect("cleared")
        })
        .to_vec()
    });
    cleared.sort_unstable();
    assert_eq!(cleared, [0, 20]);
}

conformance! {
    nothing_goes_until_every_device_named_it: nothing_goes_until_every_device_named_it_impl,
    and_not_before_seven_days: and_not_before_seven_days_impl,
    naming_again_does_not_start_the_seven_days_again: naming_again_does_not_start_the_seven_days_again_impl,
    content_does_not_wait_for_a_device_away_for_30_days_and_a_list_does: content_does_not_wait_for_a_device_away_for_30_days_and_a_list_does_impl,
    a_device_that_reads_the_feed_is_waited_for: a_device_that_reads_the_feed_is_waited_for_impl,
    a_device_that_never_named_anything_is_always_waited_for: a_device_that_never_named_anything_is_always_waited_for_impl,
    a_removed_devices_names_are_forgotten: a_removed_devices_names_are_forgotten_impl,
    no_root_goes_and_older_histories_keep_each_senders_newest_summary: no_root_goes_and_older_histories_keep_each_senders_newest_summary_impl,
    recover_forgets_what_a_thief_named: recover_forgets_what_a_thief_named_impl,
    a_cleared_list_leaves_the_feed_and_the_last_row_seen_stays: a_cleared_list_leaves_the_feed_and_the_last_row_seen_stays_impl,
    only_files_and_lists_ever_go: only_files_and_lists_ever_go_impl,
    clearing_stops_at_500_objects_and_runs_once_an_hour: clearing_stops_at_500_objects_and_runs_once_an_hour_impl,
    a_clock_that_went_back_clears_nothing: a_clock_that_went_back_clears_nothing_impl,
    ids_of_another_library_name_nothing: ids_of_another_library_name_nothing_impl,
    a_malformed_or_unwelcome_naming_is_refused: a_malformed_or_unwelcome_naming_is_refused_impl,
    two_devices_at_the_same_moment_clear_each_object_once: two_devices_at_the_same_moment_clear_each_object_once_impl,
    no_device_is_added_or_removed_while_a_recover_waits: no_device_is_added_or_removed_while_a_recover_waits_impl,
    a_later_recover_takes_over_the_wait: a_later_recover_takes_over_the_wait_impl,
    a_delete_is_not_held_by_a_waiting_recover: a_delete_is_not_held_by_a_waiting_recover_impl,
    a_recover_that_owes_no_change_holds_nobody: a_recover_that_owes_no_change_holds_nobody_impl,
    a_key_change_that_removes_nobody_is_taken: a_key_change_that_removes_nobody_is_taken_impl,
    create_vault_gate_and_duplicate: create_vault_gate_and_duplicate_impl,
    create_vault_bad_signature_writes_nothing: create_vault_bad_signature_writes_nothing_impl,
    put_get_roundtrip_and_feed: put_get_roundtrip_and_feed_impl,
    bad_signature_put_writes_no_bytes_and_no_rows: bad_signature_put_writes_no_bytes_and_no_rows_impl,
    idempotent_reput_and_conflict_on_different_bytes: idempotent_reput_and_conflict_on_different_bytes_impl,
    changes_cursor_paging: changes_cursor_paging_impl,
    concurrent_manifests_both_sequence: concurrent_manifests_both_sequence_impl,
    revoke_then_reads_and_writes_stop: revoke_then_reads_and_writes_stop_impl,
    a_new_epoch_removes_and_refuses_old_keys: a_new_epoch_removes_and_refuses_old_keys_impl,
    a_thief_sending_changes_does_not_delay_its_removal: a_thief_sending_changes_does_not_delay_its_removal_impl,
    a_device_not_named_goes_too: a_device_not_named_goes_too_impl,
    a_removal_that_leaves_the_caller_out_is_refused: a_removal_that_leaves_the_caller_out_is_refused_impl,
    a_change_from_a_device_that_stays_still_makes_it_stale: a_change_from_a_device_that_stays_still_makes_it_stale_impl,
    a_refused_removal_writes_no_row: a_refused_removal_writes_no_row_impl,
    removals_of_nobody_do_not_stop_the_delete: removals_of_nobody_do_not_stop_the_delete_impl,
    a_thief_spends_only_its_own_limit: a_thief_spends_only_its_own_limit_impl,
    changes_to_who_is_in_are_limited_per_device: changes_to_who_is_in_are_limited_per_device_impl,
    the_33rd_device_is_refused_and_recover_is_not: the_33rd_device_is_refused_and_recover_is_not_impl,
    a_removal_is_bounded_and_closes_open_invites: a_removal_is_bounded_and_closes_open_invites_impl,
    any_added_device_cancels: any_added_device_cancels_impl,
    a_root_is_held_back_until_the_removal_names_it: a_root_is_held_back_until_the_removal_names_it_impl,
    a_removal_naming_no_held_root_is_refused: a_removal_naming_no_held_root_is_refused_impl,
    of_two_removals_one_lands_and_the_other_root_is_dropped: of_two_removals_one_lands_and_the_other_root_is_dropped_impl,
    a_device_holds_one_root_at_a_time: a_device_holds_one_root_at_a_time_impl,
    key_records_come_a_page_at_a_time: key_records_come_a_page_at_a_time_impl,
    wrong_scope_device_is_refused: wrong_scope_device_is_refused_impl,
    pairing_happy_path_forged_wrap_and_wrong_secret: pairing_happy_path_forged_wrap_and_wrong_secret_impl,
    pairing_expires: pairing_expires_impl,
    either_side_ends_a_pairing_and_a_stranger_learns_nothing: either_side_ends_a_pairing_and_a_stranger_learns_nothing_impl,
    recovery_flow_slot_holder_enrols_nobody: recovery_flow_slot_holder_enrols_nobody_impl,
    clock_skew_answer_shape_and_order: clock_skew_answer_shape_and_order_impl,
    a_long_history_is_read_at_once: a_long_history_is_read_at_once_impl,
    reads_are_limited_by_their_bytes_too: reads_are_limited_by_their_bytes_too_impl,
    a_long_feed_is_read_at_once: a_long_feed_is_read_at_once_impl,
    several_blobs_come_in_one_reply: several_blobs_come_in_one_reply_impl,
    every_answer_names_the_server_version: every_answer_names_the_server_version_impl,
    a_batched_reply_is_cut_at_its_cap: a_batched_reply_is_cut_at_its_cap_impl,
    a_batched_read_counts_each_blob_and_byte: a_batched_read_counts_each_blob_and_byte_impl,
    a_malformed_batched_read_is_refused: a_malformed_batched_read_is_refused_impl,
    rate_limit_and_oversize_codes: rate_limit_and_oversize_codes_impl,
    vault_delete_grace_cancel_and_purge: vault_delete_grace_cancel_and_purge_impl,
    unknown_and_later_endpoints_answer_not_found: unknown_and_later_endpoints_answer_not_found_impl,
    recovery_challenges_outstanding_survive_junk: recovery_challenges_outstanding_survive_junk_impl,
    revoked_cannot_cancel_or_approve_and_wrong_state_approve: revoked_cannot_cancel_or_approve_and_wrong_state_approve_impl,
    join_body_over_cap_is_too_large: join_body_over_cap_is_too_large_impl,
    join_status_poll_budget_is_per_session: join_status_poll_budget_is_per_session_impl,
    manual_hello_and_pake_msg_flow: manual_hello_and_pake_msg_flow_impl,
    lower_case_vault_id_in_path_is_refused: lower_case_vault_id_in_path_is_refused_impl,
    pairing_creation_rate_cap_and_prune: pairing_creation_rate_cap_and_prune_impl,
    the_key_deletes_while_a_thief_deletes_or_holds: the_key_deletes_while_a_thief_deletes_or_holds_impl,
    a_delete_made_with_the_recovery_key_is_cancelled_by_no_device: a_delete_made_with_the_recovery_key_is_cancelled_by_no_device_impl,
    a_signature_to_add_a_device_does_not_delete: a_signature_to_add_a_device_does_not_delete_impl,
    the_recovery_key_reads_and_writes_nothing: the_recovery_key_reads_and_writes_nothing_impl,
    recover_leaves_one_device_whatever_was_added: recover_leaves_one_device_whatever_was_added_impl,
    recover_keeps_only_the_devices_named: recover_keeps_only_the_devices_named_impl,
    recover_stops_a_thiefs_delete: recover_stops_a_thiefs_delete_impl,
    recover_sent_twice_answers_the_same: recover_sent_twice_answers_the_same_impl,
    a_device_list_is_taken_only_under_the_current_key: a_device_list_is_taken_only_under_the_current_key_impl,
    the_recovery_key_keeps_a_copy_and_signs_nobody_out: the_recovery_key_keeps_a_copy_and_signs_nobody_out_impl,
}

#[test]
fn request_debug_redacts_secrets_and_body() {
    // C02-03 review: an adapter logging a rejected request with {:?}
    // must not write the creation secret, the request signature, or a
    // (possibly 16 MiB) body to the log in clear.
    let req = Request {
        method: "POST".into(),
        path: "/v1/vaults".into(),
        headers: vec![
            (
                "X-Delu-Creation-Secret".into(),
                b64(b"operator-secret-value"),
            ),
            ("x-delu-signature".into(), "signature-value-1234".into()),
            ("X-Delu-Device".into(), "fp-value".into()),
        ],
        body: b"body-bytes-here".to_vec(),
    };
    let shown = format!("{req:?}");
    assert!(!shown.contains("operator-secret-value"), "{shown}");
    assert!(!shown.contains("signature-value-1234"), "{shown}");
    assert!(!shown.contains("body-bytes-here"), "{shown}");
    assert!(shown.contains("REDACTED"), "{shown}");
    assert!(shown.contains("body_len: 15"), "{shown}");
    assert!(shown.contains("fp-value"), "{shown}");
}
