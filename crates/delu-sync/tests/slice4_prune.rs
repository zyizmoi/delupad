//! Prune root-cause tests (Delu Sync slice 4, third failed round):
//! every reachable graph shape that breaks manifest pruning behind a
//! snapshot — FC1–FC3 from REVIEW-slice4-final plus the future-arrival
//! shapes they imply — asserted as the post-fix behaviour. Every test carries
//! `#[ignore = "prune root cause"]` until that fix lands; run with
//! `--ignored` to see the current failure (each failure message names
//! the round and the shape).
//!
//! The harness below is the review probe's copy of
//! `tests/slice4_invariants.rs` (minus the dhat allocator and the
//! probe-only scenarios); helpers a prune test does not use are kept
//! verbatim so the copy does not drift from that file.
// Harness helpers not all used by the prune tests.
#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use delu_crypt::{
    BlobId, Kind, VaultId, canonical_request, content_hash, nonce_text, sign_request,
};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, MemorySecretStore,
    MemorySyncStateStore, MemoryVault, PortError, PortFuture, RandomSource, SecretStore,
    SyncStateStore, Vault, VaultPath,
};
use delu_sync::client::{Client, ClientConfig, DeviceIdentity, VaultSession};
use delu_sync::engine::{HistoryHook, RoundReport, SyncEngine};
use delu_sync_server::{CreationGate, Limits, MemoryStore, ServerConfig, Store, handle};

const ORIGIN: &str = "https://sync.example";
const NOW: i64 = 1_700_000_000_000;

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// dhat testing-mode profiler for the n9 stalled-fork leg (dev-dependency
// only; nothing here reaches a normal build), as in slice4_invariants.rs.
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

fn b64(bytes: &[u8]) -> String {
    delu_crypt::b64_encode(bytes)
}

struct FakeClock {
    now: Arc<Mutex<i64>>,
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.now.lock().unwrap()
    }
}

struct FakeServer {
    store: MemoryStore,
    config: ServerConfig,
    now: Arc<Mutex<i64>>,
    rng: LcgRandom,
    fail_manifest_put: Arc<AtomicBool>,
    fail_data_put_nth: Arc<AtomicI64>,
    fail_get_blob: Arc<Mutex<Option<String>>>,
    withhold_after_seq: Arc<Mutex<Option<u64>>>,
    cycle_cursor: Arc<AtomicBool>,
    changes_polls: Arc<AtomicUsize>,
    blob_gets: Arc<AtomicUsize>,
}

/// Deterministic xorshift RNG for tests (a cycling byte sequence repeats
/// blob ids over long flows and causes spurious 409s).
struct LcgRandom(u64);

impl LcgRandom {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
}

impl RandomSource for LcgRandom {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError> {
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
struct FakeHttp {
    server: Arc<Mutex<FakeServer>>,
}

fn internal_error() -> HttpResponse {
    HttpResponse {
        status: 500,
        headers: vec![],
        body: br#"{"error":{"code":"internal_error","message":"boom"}}"#.to_vec(),
    }
}

impl HttpClient for FakeHttp {
    // Reason: one harness transport carrying every fault switch.
    #[allow(clippy::too_many_lines, clippy::collapsible_if)]
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let server = self.server.clone();
        Box::pin(async move {
            let is_changes = request.url.contains("/changes?");
            // Cursor-cycle fault (RM11): synthetic pages whose next_cursor
            // alternates between two values, never advancing past the
            // request. A hard poll budget keeps a broken engine finite.
            {
                let guard = server.lock().unwrap();
                if guard.cycle_cursor.load(Ordering::SeqCst) && is_changes {
                    guard.changes_polls.fetch_add(1, Ordering::SeqCst);
                    let n = guard.changes_polls.load(Ordering::SeqCst);
                    if n > 25 {
                        return Ok(internal_error());
                    }
                    let since = request
                        .url
                        .split("since=")
                        .nth(1)
                        .and_then(|rest| rest.split('&').next())
                        .unwrap_or("0");
                    let next = if since == "111" { "222" } else { "111" };
                    let body = format!(
                        r#"{{"changes":[{{"seq":1,"blob_id":"AAAAAAAAAAAAAAAAAAAAAAAAAA","size":1,"kind":1}}],"next_cursor":"{next}","has_more":true,"epoch":1,"record":null}}"#
                    );
                    return Ok(HttpResponse {
                        status: 200,
                        headers: vec![("X-Delu-Sync-Version".into(), "1".into())],
                        body: body.into_bytes(),
                    });
                }
            }
            if is_changes {
                server
                    .lock()
                    .unwrap()
                    .changes_polls
                    .fetch_add(1, Ordering::SeqCst);
            }
            // Fault injection: fail the first manifest PUT once.
            {
                let guard = server.lock().unwrap();
                if guard.fail_manifest_put.load(Ordering::SeqCst)
                    && request.method == HttpMethod::Put
                    && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 2 || h.kind_byte == 3)
                {
                    guard.fail_manifest_put.store(false, Ordering::SeqCst);
                    return Ok(internal_error());
                }
            }
            // Fault injection: fail the nth data PUT (countdown to 1 = fail).
            {
                let guard = server.lock().unwrap();
                if request.method == HttpMethod::Put
                    && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 1)
                {
                    let n = guard.fail_data_put_nth.load(Ordering::SeqCst);
                    if n > 0 {
                        guard.fail_data_put_nth.store(n - 1, Ordering::SeqCst);
                        if n == 1 {
                            return Ok(internal_error());
                        }
                    }
                }
            }
            // GET faults: one named blob, and counting.
            if request.method == HttpMethod::Get && request.url.contains("/blobs/") {
                let guard = server.lock().unwrap();
                guard.blob_gets.fetch_add(1, Ordering::SeqCst);
                let mut fail = guard.fail_get_blob.lock().unwrap();
                if let Some(blob) = fail.as_ref()
                    && request.url.contains(blob.as_str())
                {
                    let _ = fail.take();
                    return Ok(internal_error());
                }
            }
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
            let withhold = *server.lock().unwrap().withhold_after_seq.lock().unwrap();
            let response = {
                let mut guard = server.lock().unwrap();
                let FakeServer {
                    store,
                    config,
                    now,
                    rng,
                    ..
                } = &mut *guard;
                let now = *now.lock().unwrap();
                handle(
                    store,
                    config,
                    delu_sync_server::Request {
                        method,
                        path: path.clone(),
                        headers: request.headers,
                        body: request.body,
                    },
                    now,
                    rng,
                )
            };
            let mut body = response.body;
            // Withholding fault (RI5): present a truncated feed.
            if is_changes
                && let Some(limit) = withhold
                && let Ok(mut page) = serde_json::from_slice::<serde_json::Value>(&body)
            {
                if let Some(changes) = page["changes"].as_array() {
                    let kept: Vec<serde_json::Value> = changes
                        .iter()
                        .filter(|c| c["seq"].as_u64().is_some_and(|s| s <= limit))
                        .cloned()
                        .collect();
                    let last = kept.last().and_then(|c| c["seq"].as_u64()).unwrap_or(0);
                    page["changes"] = serde_json::Value::Array(kept);
                    page["next_cursor"] = serde_json::Value::String(last.to_string());
                    page["has_more"] = serde_json::Value::Bool(false);
                    body = serde_json::to_vec(&page).unwrap_or_default();
                }
            }
            Ok(HttpResponse {
                status: response.status,
                headers: response.headers,
                body,
            })
        })
    }
}

struct Harness {
    server: Arc<Mutex<FakeServer>>,
    http: FakeHttp,
    clock: FakeClock,
}

impl Harness {
    fn new() -> Self {
        Self::with_limits(Limits::default())
    }
    fn with_limits(limits: Limits) -> Self {
        let now = Arc::new(Mutex::new(NOW));
        let server = Arc::new(Mutex::new(FakeServer {
            store: MemoryStore::new(),
            config: ServerConfig {
                origin: ORIGIN.into(),
                creation_gate: CreationGate::Open,
                limits,
                challenge_secret: [7u8; 32],
            },
            now: now.clone(),
            rng: LcgRandom::new(99),
            fail_manifest_put: Arc::new(AtomicBool::new(false)),
            fail_data_put_nth: Arc::new(AtomicI64::new(0)),
            fail_get_blob: Arc::new(Mutex::new(None)),
            withhold_after_seq: Arc::new(Mutex::new(None)),
            cycle_cursor: Arc::new(AtomicBool::new(false)),
            changes_polls: Arc::new(AtomicUsize::new(0)),
            blob_gets: Arc::new(AtomicUsize::new(0)),
        }));
        Self {
            http: FakeHttp {
                server: server.clone(),
            },
            server,
            clock: FakeClock { now },
        }
    }
    /// A second server holding what this one holds, with a clock of its own and no faults armed.
    fn fork(&self) -> Self {
        let from = self.server.lock().unwrap();
        let copy = Self::with_limits(from.config.limits.clone());
        {
            let mut to = copy.server.lock().unwrap();
            to.store = from.store.clone();
            to.rng = LcgRandom(from.rng.0);
            *to.now.lock().unwrap() = *from.now.lock().unwrap();
        }
        copy
    }

    fn client<'a, R: RandomSource + Send>(
        &'a self,
        secrets: &'a MemorySecretStore,
        rng: &'a mut R,
        device_name: &str,
    ) -> Client<'a, R> {
        Client::try_new(
            &self.http,
            secrets,
            &self.clock,
            ClientConfig {
                server_origin: ORIGIN.into(),
                device_name: device_name.into(),
                creation_secret: None,
            },
            rng,
        )
        .expect("valid test origin")
    }

    fn arm_manifest_failure(&self) {
        self.server
            .lock()
            .unwrap()
            .fail_manifest_put
            .store(true, Ordering::SeqCst);
    }

    fn arm_data_put_failure(&self, nth: i64) {
        self.server
            .lock()
            .unwrap()
            .fail_data_put_nth
            .store(nth, Ordering::SeqCst);
    }

    fn fail_next_get_of(&self, blob_text: &str) {
        *self.server.lock().unwrap().fail_get_blob.lock().unwrap() = Some(blob_text.to_string());
    }

    fn withhold_after(&self, seq: u64) {
        *self
            .server
            .lock()
            .unwrap()
            .withhold_after_seq
            .lock()
            .unwrap() = Some(seq);
    }

    fn set_cycle_cursor(&self, on: bool) {
        self.server
            .lock()
            .unwrap()
            .cycle_cursor
            .store(on, Ordering::SeqCst);
    }

    fn changes_polls(&self) -> usize {
        self.server
            .lock()
            .unwrap()
            .changes_polls
            .load(Ordering::SeqCst)
    }

    fn blob_gets(&self) -> usize {
        self.server.lock().unwrap().blob_gets.load(Ordering::SeqCst)
    }

    fn stored_blob(&self, vault_id: &VaultId, blob: &BlobId) -> Vec<u8> {
        self.server
            .lock()
            .unwrap()
            .store
            .get_blob(vault_id, blob)
            .expect("blob stored")
    }

    fn manifest_count(&self, vault_id: &VaultId) -> usize {
        let g = self.server.lock().unwrap();
        let (c, _) = g.store.changes(vault_id, 0, 100_000);
        c.iter().filter(|c| c.kind == 2 || c.kind == 3).count()
    }

    fn seq_of(&self, vault_id: &VaultId, blob: &BlobId) -> u64 {
        let g = self.server.lock().unwrap();
        let (c, _) = g.store.changes(vault_id, 0, 100_000);
        c.iter().find(|c| c.blob_id == *blob).map_or(0, |c| c.seq)
    }
}

type HookCalls = Vec<(String, String, Vec<u8>)>;

/// Records the exact bytes the hook was handed (kind, path, bytes).
#[derive(Clone, Default)]
struct RecordingHistory {
    calls: Arc<Mutex<HookCalls>>,
}

impl RecordingHistory {
    fn snapshot(&self) -> HookCalls {
        self.calls.lock().unwrap().clone()
    }
    fn for_path(&self, kind: &str, path: &str) -> Vec<Vec<u8>> {
        self.snapshot()
            .into_iter()
            .filter(|(k, p, _)| k == kind && p == path)
            .map(|(_, _, b)| b)
            .collect()
    }
    fn all_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (_, _, b) in self.snapshot() {
            out.extend_from_slice(&b);
        }
        out
    }
}

impl HistoryHook for RecordingHistory {
    fn before_overwrite(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap()
            .push(("overwrite".into(), path.to_string(), old_bytes.to_vec()));
        Ok(())
    }
    fn before_remove(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap()
            .push(("remove".into(), path.to_string(), old_bytes.to_vec()));
        Ok(())
    }
}

/// State store that counts writes, can fail the next `state/` put, and can
/// fail the nth next put to any key (kill at a chosen save point).
#[derive(Default)]
struct ProbeStore {
    inner: MemorySyncStateStore,
    fail_next_state_put: AtomicBool,
    fail_at: AtomicUsize,
    puts: AtomicUsize,
    bytes: AtomicUsize,
}

impl ProbeStore {
    fn arm_fail_at(&self, n: usize) {
        self.fail_at.store(n, Ordering::SeqCst);
    }
    fn reset_counters(&self) {
        self.puts.store(0, Ordering::SeqCst);
        self.bytes.store(0, Ordering::SeqCst);
    }
    fn total_puts(&self) -> usize {
        self.puts.load(Ordering::SeqCst)
    }
    fn total_bytes(&self) -> usize {
        self.bytes.load(Ordering::SeqCst)
    }
}

impl SyncStateStore for ProbeStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        self.inner.get(key)
    }
    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        if key.starts_with("state/") && self.fail_next_state_put.swap(false, Ordering::SeqCst) {
            return Box::pin(async { Err(PortError::Io("simulated kill at state save".into())) });
        }
        let fa = self.fail_at.load(Ordering::SeqCst);
        if fa > 0 {
            self.fail_at.store(fa - 1, Ordering::SeqCst);
            if fa == 1 {
                return Box::pin(async {
                    Err(PortError::Io("simulated kill at save point".into()))
                });
            }
        }
        self.puts.fetch_add(1, Ordering::SeqCst);
        self.bytes.fetch_add(bytes.len(), Ordering::SeqCst);
        self.inner.put(key, bytes)
    }
    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.delete(key)
    }
}

/// A vault that writes "typing" content itself on the armed conditional
/// write and reports the guard as changed (typing-during-a-round).
struct TypingVault {
    inner: MemoryVault,
    armed: Arc<AtomicBool>,
}

impl Vault for TypingVault {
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
        self.inner.rename(from, to)
    }
    fn stat<'a>(
        &'a self,
        path: &'a VaultPath,
    ) -> PortFuture<'a, Result<delu_ports::Meta, PortError>> {
        self.inner.stat(path)
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            if path.as_str() == "a.md" && self.armed.swap(false, Ordering::SeqCst) {
                self.inner.write(path, b"typing during round\n").await?;
                return Err(PortError::Changed(path.as_str().to_string()));
            }
            self.inner
                .write_if_unchanged(path, expected_hash, bytes)
                .await
        })
    }
}

/// A vault whose conditional writes refuse any conflict-copy path after
/// creating a file there (someone else got there first, RM10).
struct CopyRefusingVault {
    inner: MemoryVault,
}

impl Vault for CopyRefusingVault {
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
        self.inner.rename(from, to)
    }
    fn stat<'a>(
        &'a self,
        path: &'a VaultPath,
    ) -> PortFuture<'a, Result<delu_ports::Meta, PortError>> {
        self.inner.stat(path)
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            if path.as_str().contains("(conflict") {
                self.inner.write(path, b"someone was here\n").await?;
                return Err(PortError::Changed(path.as_str().to_string()));
            }
            self.inner
                .write_if_unchanged(path, expected_hash, bytes)
                .await
        })
    }
}

/// A vault that fails the nth next engine mutation when armed (kill at a
/// chosen write). Person edits in tests go through `.inner` directly.
struct KillVault {
    inner: MemoryVault,
    fail_left: AtomicUsize,
}

impl KillVault {
    fn new() -> Self {
        Self {
            inner: MemoryVault::new(),
            fail_left: AtomicUsize::new(0),
        }
    }
    fn arm(&self, nth_mutation: usize) {
        self.fail_left.store(nth_mutation, Ordering::SeqCst);
    }
    fn mutation_killed(&self) -> bool {
        let n = self.fail_left.load(Ordering::SeqCst);
        if n > 0 {
            self.fail_left.store(n - 1, Ordering::SeqCst);
            n == 1
        } else {
            false
        }
    }
}

impl Vault for KillVault {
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
        self.inner.rename(from, to)
    }
    fn stat<'a>(
        &'a self,
        path: &'a VaultPath,
    ) -> PortFuture<'a, Result<delu_ports::Meta, PortError>> {
        self.inner.stat(path)
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            if self.mutation_killed() {
                return Err(PortError::Io("simulated kill at write".into()));
            }
            self.inner
                .write_if_unchanged(path, expected_hash, bytes)
                .await
        })
    }
    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            if self.mutation_killed() {
                return Err(PortError::Io("simulated kill at delete".into()));
            }
            self.inner.remove_if_unchanged(path, expected_hash).await
        })
    }
}

fn seed(vault: &MemoryVault, path: &str, bytes: &[u8]) {
    futures::executor::block_on(vault.write(&VaultPath::new(path).unwrap(), bytes)).unwrap();
}

fn read(vault: &MemoryVault, path: &str) -> Option<Vec<u8>> {
    futures::executor::block_on(vault.read(&VaultPath::new(path).unwrap())).ok()
}

fn read_text(vault: &MemoryVault, path: &str) -> String {
    String::from_utf8(read(vault, path).unwrap_or_default()).unwrap_or_default()
}

fn ls(vault: &MemoryVault) -> Vec<String> {
    futures::executor::block_on(vault.list(""))
        .unwrap()
        .iter()
        .map(|p| p.as_str().to_string())
        // Each device's own mark, which is not synced.
        .filter(|p| !p.starts_with(".delu/library/sync-mark-"))
        .collect()
}

fn rm(vault: &MemoryVault, path: &str) {
    futures::executor::block_on(vault.remove(&VaultPath::new(path).unwrap())).unwrap();
}

fn copy_paths(vault: &MemoryVault) -> Vec<String> {
    ls(vault)
        .into_iter()
        .filter(|p| p.contains("(conflict"))
        .collect()
}

fn callout_count(text: &str) -> usize {
    text.matches("[!conflict]").count()
}

/// True when a callout's two versions are identical (self-conflict).
fn has_self_conflict(text: &str) -> bool {
    let strip = |s: &str| -> String {
        s.lines()
            .map(|l| {
                l.strip_prefix("> ")
                    .or_else(|| l.strip_prefix('>'))
                    .unwrap_or(l)
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    };
    let Some(start) = text.find("> **This device**") else {
        return false;
    };
    let Some(mid) = text[start..].find("> **Other device**") else {
        return false;
    };
    let ours = strip(&text[start..start + mid]);
    let theirs = strip(&text[start + mid..]);
    !ours.is_empty() && ours == theirs
}

fn assert_converged(vaults: &[&MemoryVault]) {
    let Some(first) = vaults.first() else { return };
    let want_files = ls(first);
    for v in &vaults[1..] {
        assert_eq!(ls(v), want_files, "listings converged");
        for p in &want_files {
            assert_eq!(read(v, p), read(first, p), "content of {p} converged");
        }
    }
}

fn round<V: Vault + Sync, R: RandomSource + Send>(
    engine: &mut SyncEngine<'_, V, R, RecordingHistory>,
) -> RoundReport {
    futures::executor::block_on(engine.sync_round()).expect("round")
}

fn try_round<V: Vault + Sync, R: RandomSource + Send>(
    e: &mut SyncEngine<'_, V, R, RecordingHistory>,
) -> Result<RoundReport, String> {
    futures::executor::block_on(e.sync_round()).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn eng<'a, V: Vault + Sync, R: RandomSource + Send>(
    h: &'a Harness,
    secrets: &'a MemorySecretStore,
    vault: &'a V,
    state: &'a (dyn SyncStateStore + Send + Sync),
    rng: &'a mut R,
    history: RecordingHistory,
    name: &str,
    session: VaultSession,
) -> SyncEngine<'a, V, R, RecordingHistory> {
    SyncEngine::new(
        &h.http,
        secrets,
        vault,
        state,
        &h.clock,
        rng,
        history,
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: name.into(),
            creation_secret: None,
        },
        session,
        false,
    )
}

/// Pairs a new device to A's vault over the real QR ceremony.
#[allow(clippy::too_many_arguments)]
fn pair_device(
    h: &Harness,
    secrets_a: &MemorySecretStore,
    secrets_x: &MemorySecretStore,
    rng_a: &mut LcgRandom,
    rng_x: &mut LcgRandom,
    session_a: &mut VaultSession,
    name: &str,
) -> VaultSession {
    let mut a = h.client(secrets_a, rng_a, "Laptop");
    let invite = futures::executor::block_on(a.open_pairing(session_a)).expect("open pairing");
    let identity_x = futures::executor::block_on(DeviceIdentity::load_or_create(
        secrets_x,
        rng_x,
        session_a.vault_id,
    ))
    .expect("identity x");
    let mut x = h.client(secrets_x, rng_x, name);
    let progress =
        futures::executor::block_on(x.join_pairing(&invite, &identity_x, name)).expect("join");
    let payload =
        futures::executor::block_on(a.poll_pairing_join(session_a, &invite)).expect("poll");
    let head = session_a.head_manifest_id.expect("head");
    futures::executor::block_on(a.approve_pairing(session_a, &invite, &payload, head))
        .expect("approve");
    futures::executor::block_on(x.collect_pairing(&progress, &identity_x)).expect("collect")
}

/// prepare + commit, returning the prepared vault (session head pinned).
fn create_sync<R: RandomSource + Send>(a: &mut Client<'_, R>) -> delu_sync::client::PreparedVault {
    let mut prepared = futures::executor::block_on(a.prepare_vault()).expect("prepare");
    futures::executor::block_on(a.commit_create(&mut prepared)).expect("commit");
    prepared
}

/// Raw-signed PUT of a prepared envelope (foreign-manifest injection).
fn raw_put(
    h: &Harness,
    identity: &DeviceIdentity,
    vault_id: VaultId,
    blob: BlobId,
    sealed: &[u8],
    now: i64,
) {
    let path = format!("/v1/vaults/{vault_id}/blobs/{blob}");
    let nonce = [5u8; 16];
    let fp = delu_crypt::device_fingerprint_text(&identity.ed_pub());
    let canonical = canonical_request("PUT", ORIGIN, &path, sealed, now, &nonce, &fp).unwrap();
    let signature = sign_request(&identity.signing, &canonical);
    let request = HttpRequest::new(HttpMethod::Put, format!("{ORIGIN}{path}"))
        .header("X-Delu-Device", fp)
        .header("X-Delu-Timestamp", now.to_string())
        .header("X-Delu-Nonce", nonce_text(&nonce))
        .header("X-Delu-Signature", b64(&signature))
        .body(sealed.to_vec());
    let resp = futures::executor::block_on(h.http.send(request)).expect("send");
    assert!(resp.is_success(), "raw put status {}", resp.status);
}

fn tick(h: &Harness, ms: i64) {
    *h.clock.now.lock().unwrap() += ms;
}
fn now(h: &Harness) -> i64 {
    *h.clock.now.lock().unwrap()
}
fn state_json(store: &dyn SyncStateStore, key: &str) -> serde_json::Value {
    match futures::executor::block_on(store.get(key)).unwrap() {
        Some(b) => serde_json::from_slice(&b).unwrap_or(serde_json::Value::Null),
        None => serde_json::Value::Null,
    }
}
fn base_text_of(store: &dyn SyncStateStore, vault_id: &VaultId, path: &str) -> Vec<u8> {
    // RC2 keying: base texts live under their entry's content hash, so
    // read the path's current base entry hash from the stored state.
    let state = state_json(store, &format!("state/{vault_id}"));
    let Some(hash) = state["snapshot"][path]["h"].as_str() else {
        return Vec::new();
    };
    let key = format!("base/{vault_id}/{hash}");
    futures::executor::block_on(store.get(&key))
        .unwrap()
        .unwrap_or_default()
}

/// Replays the append-only journal (RC6) and returns its live apply
/// intents as JSON values (Intent replaces by path, Commit marks,
/// `DropIntent` removes — the engine's replay semantics).
fn journal_intents_of(store: &dyn SyncStateStore, vault_id: &VaultId) -> Vec<serde_json::Value> {
    let counter: u64 = futures::executor::block_on(store.get(&format!("journal/{vault_id}/seq")))
        .unwrap()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    let mut intents: Vec<serde_json::Value> = Vec::new();
    for seq in 0..counter {
        let key = format!("journal/{vault_id}/log/{seq:020}");
        let Some(bytes) = futures::executor::block_on(store.get(&key)).unwrap() else {
            continue;
        };
        let record: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        if let Some(intent) = record.get("Intent") {
            let path = intent["path"].as_str().unwrap_or_default().to_string();
            intents.retain(|i| i["path"].as_str() != Some(path.as_str()));
            intents.push(intent.clone());
        } else if let Some(drop) = record.get("DropIntent") {
            let path = drop["path"].as_str().unwrap_or_default();
            intents.retain(|i| i["path"].as_str() != Some(path));
        }
    }
    intents
}
#[allow(clippy::too_many_arguments)]
fn put_data(
    h: &Harness,
    identity: &DeviceIdentity,
    key: &[u8],
    epoch: u16,
    vault_id: VaultId,
    id: [u8; 16],
    payload: &[u8],
    seed: u64,
) -> String {
    let blob = BlobId::from_bytes(id);
    let mut rng = LcgRandom::new(seed);
    let key32: &[u8; 32] = key.try_into().unwrap();
    let sealed = delu_crypt::seal(
        &mut rng,
        key32,
        Kind::DataBlob,
        epoch,
        vault_id,
        blob,
        payload,
    )
    .unwrap();
    raw_put(h, identity, vault_id, blob, &sealed, now(h));
    format!(
        r#"{{"b":["{blob}"],"sz":{},"h":"{}"}}"#,
        payload.len(),
        content_hash(payload)
    )
}
#[allow(clippy::too_many_arguments)]
fn put_manifest(
    h: &Harness,
    identity: &DeviceIdentity,
    key: &[u8],
    epoch: u16,
    vault_id: VaultId,
    id: [u8; 16],
    body: &str,
    seed: u64,
) {
    let blob = BlobId::from_bytes(id);
    let mut rng = LcgRandom::new(seed);
    let key32: &[u8; 32] = key.try_into().unwrap();
    let sealed = delu_crypt::seal(
        &mut rng,
        key32,
        Kind::Manifest,
        epoch,
        vault_id,
        blob,
        body.as_bytes(),
    )
    .unwrap();
    let (sealed, _) = delu_crypt::sign_change(&identity.signing, vault_id, blob, sealed).unwrap();
    raw_put(h, identity, vault_id, blob, &sealed, now(h));
}

fn xor_next(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

// ======================= prune root-cause shapes =======================

fn big_limits() -> Limits {
    Limits {
        get_blob_per_min: 1_000_000,
        put_per_min: 1_000_000,
        changes_per_min: 1_000_000,
        ..Limits::default()
    }
}

macro_rules! two_devices {
    ($h:ident, $sa:ident, $sb:ident, $sta:ident, $stb:ident, $ra:ident, $rb:ident, $created:ident, $session_b:ident, $vault_id:ident) => {
        let $h = Harness::with_limits(big_limits());
        let ($sa, $sb) = (MemorySecretStore::new(), MemorySecretStore::new());
        let ($sta, $stb) = (ProbeStore::default(), ProbeStore::default());
        let mut $ra = LcgRandom::new(11);
        let mut $rb = LcgRandom::new(22);
        let mut client_a = $h.client(&$sa, &mut $ra, "Laptop");
        let mut $created = create_sync(&mut client_a);
        let $vault_id = $created.session.vault_id;
        let $session_b = pair_device(
            &$h,
            &$sa,
            &$sb,
            &mut $ra,
            &mut $rb,
            &mut $created.session,
            "Phone",
        );
    };
}

#[allow(clippy::too_many_arguments)]
fn put_snapshot(
    h: &Harness,
    identity: &DeviceIdentity,
    key: &[u8],
    epoch: u16,
    vault_id: VaultId,
    id: [u8; 16],
    body: &str,
    seed: u64,
) {
    let blob = BlobId::from_bytes(id);
    let mut rng = LcgRandom::new(seed);
    let key32: &[u8; 32] = key.try_into().unwrap();
    let sealed = delu_crypt::seal(
        &mut rng,
        key32,
        Kind::SnapshotManifest,
        epoch,
        vault_id,
        blob,
        body.as_bytes(),
    )
    .unwrap();
    let (sealed, _) = delu_crypt::sign_change(&identity.signing, vault_id, blob, sealed).unwrap();
    raw_put(h, identity, vault_id, blob, &sealed, now(h));
}

fn brief(r: &Result<RoundReport, String>) -> String {
    match r {
        Ok(r) => format!(
            "Ok published={} conflicts={:?} skipped={:?} stopped={} pending_push={} pulled={}",
            r.published.is_some(),
            r.conflicts
                .iter()
                .map(|c| (c.path.clone(), format!("{:?}", c.kind), c.copy_path.clone()))
                .collect::<Vec<_>>(),
            r.skipped_dirty,
            r.stopped_unknown_version,
            r.pending_push,
            r.pulled
        ),
        Err(e) => format!("ERR {e}"),
    }
}

fn mids(store: &dyn SyncStateStore, vault_id: &VaultId) -> String {
    let st = state_json(store, &format!("state/{vault_id}"));
    format!("head={} manifest_ids={}", st["head"], st["manifest_ids"])
}

/// Like `eng`, but for a read-only (§2 data-epoch) device: it pulls and
/// pull-commits every round and never push-commits.
#[allow(clippy::too_many_arguments)]
fn eng_ro<'a, V: Vault + Sync, R: RandomSource + Send>(
    h: &'a Harness,
    secrets: &'a MemorySecretStore,
    vault: &'a V,
    state: &'a (dyn SyncStateStore + Send + Sync),
    rng: &'a mut R,
    history: RecordingHistory,
    name: &str,
    session: VaultSession,
) -> SyncEngine<'a, V, R, RecordingHistory> {
    SyncEngine::new(
        &h.http,
        secrets,
        vault,
        state,
        &h.clock,
        rng,
        history,
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: name.into(),
            creation_secret: None,
        },
        session,
        true,
    )
}

/// A round that must succeed; the label names the shape and round so an
/// `--ignored` failure points at the broken prune obligation.
fn must_round<V: Vault + Sync, R: RandomSource + Send>(
    e: &mut SyncEngine<'_, V, R, RecordingHistory>,
    label: &str,
) -> RoundReport {
    match try_round(e) {
        Ok(r) => r,
        Err(err) => panic!("{label}: sync round failed: {err}"),
    }
}

fn manifest_ids_of(store: &dyn SyncStateStore, vault_id: &VaultId) -> Vec<String> {
    let st = state_json(store, &format!("state/{vault_id}"));
    st["manifest_ids"].as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect()
    })
}

/// (delta, snapshot) manifest counts in the server feed for this vault.
fn feed_counts(h: &Harness, vault_id: &VaultId) -> (usize, usize) {
    let g = h.server.lock().unwrap();
    let (c, _) = g.store.changes(vault_id, 0, 100_000);
    (
        c.iter().filter(|c| c.kind == 2).count(),
        c.iter().filter(|c| c.kind == 3).count(),
    )
}

/// Two idle rounds on both devices must fetch no blob and write no
/// state (n8 idle budget on a fork shape). This is what kills the
/// refetch-only design A0, which refetches the dropped ancestor on
/// every round while appearing to converge.
fn assert_idle_rounds<V: Vault + Sync, R: RandomSource + Send>(
    h: &Harness,
    ea: &mut SyncEngine<'_, V, R, RecordingHistory>,
    eb: &mut SyncEngine<'_, V, R, RecordingHistory>,
    state_a: &ProbeStore,
    state_b: &ProbeStore,
    label: &str,
) {
    state_a.reset_counters();
    state_b.reset_counters();
    let gets0 = h.blob_gets();
    for n in 0..2 {
        tick(h, 5_000);
        let ra = must_round(ea, &format!("{label} idle A round {n}"));
        assert!(
            ra.conflicts.is_empty(),
            "{label} idle A round {n} conflicted: {ra:?}"
        );
        let rb = must_round(eb, &format!("{label} idle B round {n}"));
        assert!(
            rb.conflicts.is_empty(),
            "{label} idle B round {n} conflicted: {rb:?}"
        );
    }
    assert_eq!(
        h.blob_gets(),
        gets0,
        "{label}: idle rounds fetched blobs (refetch per round — design A0?)"
    );
    assert_eq!(state_a.total_puts(), 0, "{label}: idle A round wrote state");
    assert_eq!(state_b.total_puts(), 0, "{label}: idle B round wrote state");
}

/// P0 reference: a fresh third device folds the full server log and
/// must converge with A and B exactly. A device whose stored-graph
/// fold silently diverged (empty-base merge, pruned ancestor) fails
/// here even if A and B happen to agree with each other.
#[allow(clippy::too_many_arguments)]
fn assert_fresh_joiner_converges(
    h: &Harness,
    secrets_a: &MemorySecretStore,
    vault_id: &VaultId,
    vault_a: &MemoryVault,
    vault_b: &MemoryVault,
    label: &str,
) {
    // The approver side uses its own RNG: the calling test's rng_a is
    // borrowed by its still-live engine ea.
    let mut rng_approver = LcgRandom::new(55);
    let secrets_c = MemorySecretStore::new();
    let mut rng_c = LcgRandom::new(77);
    let mut session_a = {
        let mut c = h.client(secrets_a, &mut rng_approver, "Laptop");
        futures::executor::block_on(c.load_session(*vault_id))
            .expect("reload approver session")
            .expect("approver session stored")
    };
    let session_c = pair_device(
        h,
        secrets_a,
        &secrets_c,
        &mut rng_approver,
        &mut rng_c,
        &mut session_a,
        "Tablet",
    );
    let state_c = ProbeStore::default();
    let vault_c = MemoryVault::new();
    let mut ec = eng(
        h,
        &secrets_c,
        &vault_c,
        &state_c,
        &mut rng_c,
        RecordingHistory::default(),
        "Tablet",
        session_c,
    );
    for n in 0..2 {
        tick(h, 5_000);
        let r = must_round(&mut ec, &format!("{label} fresh joiner round {n}"));
        assert!(
            r.conflicts.is_empty(),
            "{label} fresh joiner round {n} conflicted: {r:?}"
        );
    }
    assert_converged(&[vault_a, vault_b, &vault_c]);
}

fn pin_of(store: &dyn SyncStateStore, vault_id: &VaultId) -> String {
    state_json(store, &format!("state/{vault_id}"))["head"]
        .as_str()
        .expect("pin present")
        .to_string()
}

/// The pin must be a stored manifest, not merely non-null (spec-check
/// item 10): a named-but-dropped pin is one absent leaf away from
/// permanent `Rollback`.
fn assert_pin_stored(store: &dyn SyncStateStore, vault_id: &VaultId, label: &str) {
    let pin = pin_of(store, vault_id);
    assert!(
        manifest_ids_of(store, vault_id).contains(&pin),
        "{label}: pin {pin} is not in manifest_ids: {}",
        mids(store, vault_id)
    );
}

/// FC1 (probe X1): a snapshot K and a delta P2 fork from the same parent
/// D1; a merge M (delta) joins them, so every head descends from K and
/// the heads-only prune drops D1 behind K. P2 stays and names D1.
/// Post-fix: no manifest a kept delta names is dropped (K excepted),
/// the prune falls back or waits, and every device keeps syncing.
#[test]
#[allow(clippy::too_many_lines)]
fn x1_prune_behind_snapshot_with_sibling_delta() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "del.md", b"del v1\n");
    seed(&vault_a, "keep.md", b"keep v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let mut k_files = st["snapshot"].as_object().unwrap().clone();
    let k_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"from the snapshot writer\n",
        3,
    );
    let p_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"from the slow uploader\n",
        4,
    );
    let a_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"a edited by the slow uploader\n",
        7,
    );
    // The witness entry: K (below) deletes keep.md, P2 re-upserts it
    // with D1's exact entry. Correct merge: absent (delete vs
    // unchanged). An "absent parent = empty map" fold resurrects it.
    let keep_entry = st["snapshot"]["keep.md"].to_string();
    k_files.remove("keep.md");
    k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
    let k_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
        NOW + 1,
        serde_json::Value::Object(k_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [0; 16],
        &k_body,
        5,
    );
    let p_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry},"a.md":{a_entry},"keep.md":{keep_entry}}},"deletes":["del.md"]}}"#,
        NOW + 2
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [255; 16],
        &p_body,
        6,
    );
    for n in 0..5 {
        tick(&h, 5_000);
        if n == 3 {
            seed(&vault_a, "a.md", b"a v2, edited after the merge\n");
        }
        let r = must_round(
            &mut ea,
            &format!("X1/FC1 A round {n} after merge over snapshot+sibling"),
        );
        assert!(
            r.conflicts.is_empty(),
            "X1/FC1 A round {n} conflicted: {r:?}"
        );
    }
    assert_eq!(read_text(&vault_a, "k.md"), "from the snapshot writer\n");
    assert_eq!(read_text(&vault_a, "p.md"), "from the slow uploader\n");
    assert_eq!(
        read_text(&vault_a, "a.md"),
        "a v2, edited after the merge\n"
    );
    assert!(
        read(&vault_a, "del.md").is_none(),
        "X1/FC1 A del.md restored (sibling delete lost)"
    );
    assert!(
        read(&vault_a, "keep.md").is_none(),
        "X1/FC1 A keep.md restored (empty-parent fallback witness)"
    );
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(
            &mut eb,
            &format!("X1/FC1 B round {n} after merge over snapshot+sibling"),
        );
        assert!(
            r.conflicts.is_empty(),
            "X1/FC1 B round {n} conflicted: {r:?}"
        );
    }
    assert_eq!(read_text(&vault_b, "k.md"), "from the snapshot writer\n");
    assert_eq!(read_text(&vault_b, "p.md"), "from the slow uploader\n");
    assert_eq!(
        read_text(&vault_b, "a.md"),
        "a v2, edited after the merge\n"
    );
    assert!(
        read(&vault_b, "del.md").is_none(),
        "X1/FC1 B del.md restored (sibling delete lost)"
    );
    assert!(
        read(&vault_b, "keep.md").is_none(),
        "X1/FC1 B keep.md restored (empty-parent fallback witness)"
    );
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, "X1/FC1");
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X1/FC1");
}

/// FC2 (probe X2): two snapshots S1, S2 fork from D1 (two devices whose
/// snapshot rounds overlapped at the 100-delta mark). S2 edits a.md and
/// deletes del.md. A merge M joins them; the next prune drops D1 behind
/// one snapshot. Post-fix: M folds against D1's real snapshot (kept, or
/// refetched when its absence is detected — never an empty base), so
/// the edit stands and the delete stays deleted on every device.
#[test]
#[allow(clippy::too_many_lines)]
fn x2_prune_two_snapshot_heads_then_merge() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(
        &vault_a,
        "del.md",
        b"deleted by the second snapshot writer\n",
    );
    seed(&vault_a, "keep.md", b"keep\n");
    let hist_a = RecordingHistory::default();
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        hist_a.clone(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let base_files = st["snapshot"].as_object().unwrap().clone();
    let s1_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"s1 file\n",
        3,
    );
    let a2_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"a v2, the edit made in the second snapshot round\n",
        4,
    );
    let mut s1_files = base_files.clone();
    s1_files.insert("s1.md".into(), serde_json::from_str(&s1_entry).unwrap());
    let mut s2_files = base_files.clone();
    s2_files.insert("a.md".into(), serde_json::from_str(&a2_entry).unwrap());
    s2_files.remove("del.md");
    for (id, files, at, seed_n) in [
        ([0u8; 16], s1_files, 1, 5u64),
        ([255u8; 16], s2_files, 2, 6u64),
    ] {
        let body = format!(
            r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
            NOW + at,
            serde_json::Value::Object(files)
        );
        put_snapshot(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            id,
            &body,
            seed_n,
        );
    }
    for n in 0..5 {
        tick(&h, 5_000);
        let r = must_round(
            &mut ea,
            &format!("X2/FC2 A round {n} after two-snapshot merge + prune"),
        );
        assert!(
            r.conflicts.is_empty(),
            "X2/FC2 A round {n} conflicted: {r:?}"
        );
    }
    assert_eq!(
        read_text(&vault_a, "a.md"),
        "a v2, the edit made in the second snapshot round\n",
        "X2/FC2 A a.md edit reverted by the empty-base fold"
    );
    assert!(
        read(&vault_a, "del.md").is_none(),
        "X2/FC2 A del.md restored by the empty-base fold"
    );
    assert!(
        read(&vault_a, "s1.md").is_some(),
        "X2/FC2 A s1.md missing: {:?}",
        ls(&vault_a)
    );
    assert!(
        !hist_a.snapshot().iter().any(|(k, p, b)| k == "overwrite"
            && p == "a.md"
            && b == b"a v2, the edit made in the second snapshot round\n"),
        "X2/FC2 A history hook records overwriting the v2 edit (silent revert)"
    );
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(
            &mut eb,
            &format!("X2/FC2 B round {n} after two-snapshot merge + prune"),
        );
        assert!(
            r.conflicts.is_empty(),
            "X2/FC2 B round {n} conflicted: {r:?}"
        );
    }
    assert_eq!(
        read_text(&vault_b, "a.md"),
        "a v2, the edit made in the second snapshot round\n",
        "X2/FC2 B a.md edit reverted by the empty-base fold"
    );
    assert!(
        read(&vault_b, "del.md").is_none(),
        "X2/FC2 B del.md restored by the empty-base fold"
    );
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, "X2/FC2");
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X2/FC2");
}

/// FC3 (probe X3): B's pin is two manifests behind a snapshot; two heads
/// follow the snapshot, so the pull commit does not advance the pin
/// (it moves only with one head); B's push fails in the round that
/// prunes. Post-fix: the prune either keeps the pin reachable or moves
/// the pin to the snapshot in the same state save, and B syncs on.
#[test]
#[allow(clippy::too_many_lines)]
fn x3_pin_two_behind_pruned_snapshot_two_heads_failed_push() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    let r = must_round(&mut eb, "X3/FC3 B first round (pin = D1)");
    assert!(r.pulled > 0, "B pulled D1 in its first round");
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let x_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"x\n",
        3,
    );
    let h1_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"h1\n",
        4,
    );
    let h2_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"h2\n",
        5,
    );
    let id = |n: u8| BlobId::from_bytes([n; 16]).to_string();
    let d2_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [10; 16],
        &d2_body,
        6,
    );
    let mut s_files = st["snapshot"].as_object().unwrap().clone();
    s_files.insert("x.md".into(), serde_json::from_str(&x_entry).unwrap());
    let s_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{}"],"files":{},"roster":{roster}}}"#,
        NOW + 2,
        id(10),
        serde_json::Value::Object(s_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [20; 16],
        &s_body,
        7,
    );
    for (n, entry, name, seed_n) in [
        (30u8, &h1_entry, "h1.md", 8u64),
        (40u8, &h2_entry, "h2.md", 9u64),
    ] {
        let body = format!(
            r#"{{"v":2,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{name}":{entry}}},"deletes":[]}}"#,
            id(20),
            NOW + 3
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [n; 16],
            &body,
            seed_n,
        );
    }
    seed(
        &vault_b,
        "b-local.md",
        b"written on the phone, not yet pushed\n",
    );
    h.arm_data_put_failure(1);
    tick(&h, 5_000);
    let failed = try_round(&mut eb);
    assert!(
        failed.is_err(),
        "X3/FC3 B round with the armed data-PUT failure must fail (the pull commit still landed): {}",
        brief(&failed)
    );
    h.arm_data_put_failure(0);
    for n in 0..3 {
        tick(&h, 61_000);
        let r = must_round(
            &mut eb,
            &format!("X3/FC3 B retry round {n} after failed push"),
        );
        assert!(
            r.conflicts.is_empty(),
            "X3/FC3 B retry round {n} conflicted: {r:?}"
        );
    }
    for path in ["a.md", "x.md", "h1.md", "h2.md", "b-local.md"] {
        assert!(
            read(&vault_b, path).is_some(),
            "X3/FC3 B is missing {path}: {:?}",
            ls(&vault_b)
        );
    }
    assert_pin_stored(&state_b, &vault_id, "X3/FC3 B after retry rounds");
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(&mut ea, &format!("X3/FC3 A round {n} after B recovered"));
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X3/FC3");
}

/// FC3 by the read-only trigger: same pin-behind-snapshot shape as X3,
/// but B is a read-only device, so no round ever push-commits and the
/// pin can only be saved by the pull commit that prunes. Post-fix:
/// the pin moves to the snapshot in that same save (or stays reachable
/// because its chain is kept), and B pulls forever without `Rollback`.
#[test]
#[allow(clippy::too_many_lines)]
fn x3b_read_only_pin_behind_pruned_snapshot_never_rolls_back() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let mut eb = eng_ro(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    must_round(&mut eb, "X3b B (read-only) first round (pin = D1)");
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let x_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"x\n",
        3,
    );
    let h1_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"h1\n",
        4,
    );
    let h2_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"h2\n",
        5,
    );
    let id = |n: u8| BlobId::from_bytes([n; 16]).to_string();
    let d2_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [10; 16],
        &d2_body,
        6,
    );
    let mut s_files = st["snapshot"].as_object().unwrap().clone();
    s_files.insert("x.md".into(), serde_json::from_str(&x_entry).unwrap());
    let s_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{}"],"files":{},"roster":{roster}}}"#,
        NOW + 2,
        id(10),
        serde_json::Value::Object(s_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [20; 16],
        &s_body,
        7,
    );
    for (n, entry, name, seed_n) in [
        (30u8, &h1_entry, "h1.md", 8u64),
        (40u8, &h2_entry, "h2.md", 9u64),
    ] {
        let body = format!(
            r#"{{"v":2,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{name}":{entry}}},"deletes":[]}}"#,
            id(20),
            NOW + 3
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [n; 16],
            &body,
            seed_n,
        );
    }
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(
            &mut eb,
            &format!("X3b B (read-only) round {n} after prune behind snapshot"),
        );
        assert!(r.conflicts.is_empty(), "X3b B round {n} conflicted: {r:?}");
    }
    for path in ["a.md", "x.md", "h1.md", "h2.md"] {
        assert!(
            read(&vault_b, path).is_some(),
            "X3b B is missing {path}: {:?}",
            ls(&vault_b)
        );
    }
    assert_pin_stored(&state_b, &vault_id, "X3b B (read-only) after prune rounds");
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(&mut ea, &format!("X3b A round {n}"));
    }
    for n in 0..2 {
        tick(&h, 5_000);
        must_round(&mut eb, &format!("X3b B (read-only) settled round {n}"));
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X3b");
}

/// FC1-future: the prune behind K is legitimate while the stored graph
/// is a straight chain (every kept manifest is K or behind it). A
/// lagging device then publishes a delta whose parent D1 is already
/// pruned. Post-fix: the missing parent is refetched by id and folded
/// (never `MissingParent` for good), and both devices converge.
/// A present-tense-only prune rule cannot pass this.
#[test]
#[allow(clippy::too_many_lines)]
fn x4_late_sibling_delta_arrives_after_prune() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "del.md", b"del v1\n");
    seed(&vault_a, "keep.md", b"keep v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let mut k_files = st["snapshot"].as_object().unwrap().clone();
    let k_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"from the snapshot writer\n",
        3,
    );
    let keep_entry = st["snapshot"]["keep.md"].to_string();
    let a_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"a edited by the late sibling\n",
        7,
    );
    k_files.remove("keep.md");
    k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
    let k_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
        NOW + 1,
        serde_json::Value::Object(k_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [7; 16],
        &k_body,
        5,
    );
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(
            &mut ea,
            &format!("X4 A straight-chain round {n} (prune behind K)"),
        );
    }
    assert!(
        !manifest_ids_of(&state_a, &vault_id).contains(&d1),
        "X4 setup: straight-chain prune must have dropped D1 before the late sibling arrives; ids={}",
        mids(&state_a, &vault_id)
    );
    let p_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"late sibling\n",
        4,
    );
    let p_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry},"a.md":{a_entry},"keep.md":{keep_entry}}},"deletes":["del.md"]}}"#,
        NOW + 2
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [99; 16],
        &p_body,
        6,
    );
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(
            &mut ea,
            &format!("X4 A round {n} after late sibling arrival"),
        );
        assert!(r.conflicts.is_empty(), "X4 A round {n} conflicted: {r:?}");
    }
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(
            &mut eb,
            &format!("X4 B round {n} after late sibling arrival"),
        );
        assert!(r.conflicts.is_empty(), "X4 B round {n} conflicted: {r:?}");
    }
    for vault in [&vault_a, &vault_b] {
        assert_eq!(read_text(vault, "k.md"), "from the snapshot writer\n");
        assert_eq!(read_text(vault, "p.md"), "late sibling\n");
        assert_eq!(read_text(vault, "a.md"), "a edited by the late sibling\n");
        assert!(
            read(vault, "del.md").is_none(),
            "X4 del.md restored (late delete lost): {:?}",
            ls(vault)
        );
        assert!(
            read(vault, "keep.md").is_none(),
            "X4 keep.md restored (empty-parent fallback witness): {:?}",
            ls(vault)
        );
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, "X4");
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X4");
}

/// FC2-future: prune behind K on a straight chain, then two snapshots
/// forked from the pruned D1 arrive and are merged. Their common
/// ancestor is absent locally. Post-fix: the absent ancestor is
/// refetched by id (never substituted with an empty base), so the
/// S2 edit stands and its delete stays deleted everywhere.
#[test]
#[allow(clippy::too_many_lines)]
fn x5_future_snapshot_fork_merges_against_refetched_base() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(
        &vault_a,
        "del.md",
        b"deleted by the second snapshot writer\n",
    );
    seed(&vault_a, "keep.md", b"keep\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let base_files = st["snapshot"].as_object().unwrap().clone();
    let k_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"k file\n",
        3,
    );
    let mut k_files = base_files.clone();
    k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
    let k_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
        NOW + 1,
        serde_json::Value::Object(k_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [7; 16],
        &k_body,
        4,
    );
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(
            &mut ea,
            &format!("X5 A straight-chain round {n} (prune behind K)"),
        );
    }
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(
            &mut eb,
            &format!("X5 B straight-chain round {n} (prune behind K)"),
        );
    }
    assert!(
        !manifest_ids_of(&state_a, &vault_id).contains(&d1),
        "X5 setup: straight-chain prune must have dropped D1 before the fork arrives; ids={}",
        mids(&state_a, &vault_id)
    );
    let s1_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"s1 file\n",
        5,
    );
    let a2_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"a v2, the edit made in the second snapshot round\n",
        6,
    );
    let mut s1_files = base_files.clone();
    s1_files.insert("s1.md".into(), serde_json::from_str(&s1_entry).unwrap());
    let mut s2_files = base_files.clone();
    s2_files.insert("a.md".into(), serde_json::from_str(&a2_entry).unwrap());
    s2_files.remove("del.md");
    for (id, files, at, seed_n) in [
        ([0u8; 16], s1_files, 2, 7u64),
        ([255u8; 16], s2_files, 3, 8u64),
    ] {
        let body = format!(
            r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
            NOW + at,
            serde_json::Value::Object(files)
        );
        put_snapshot(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            id,
            &body,
            seed_n,
        );
    }
    for n in 0..5 {
        tick(&h, 5_000);
        let r = must_round(
            &mut ea,
            &format!("X5 A round {n} after future snapshot fork"),
        );
        assert!(r.conflicts.is_empty(), "X5 A round {n} conflicted: {r:?}");
    }
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(
            &mut eb,
            &format!("X5 B round {n} after future snapshot fork"),
        );
        assert!(r.conflicts.is_empty(), "X5 B round {n} conflicted: {r:?}");
    }
    for vault in [&vault_a, &vault_b] {
        assert_eq!(
            read_text(vault, "a.md"),
            "a v2, the edit made in the second snapshot round\n",
            "X5 a.md edit reverted by the empty-base fold"
        );
        assert!(
            read(vault, "del.md").is_none(),
            "X5 del.md restored by the empty-base fold"
        );
        assert!(
            read(vault, "s1.md").is_some(),
            "X5 s1.md missing: {:?}",
            ls(vault)
        );
        assert!(
            read(vault, "k.md").is_some(),
            "X5 k.md missing: {:?}",
            ls(vault)
        );
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, "X5");
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X5");
}

/// FC1 with the dropped parent a snapshot: K1 is a snapshot, K2 builds
/// on it, and a kept delta P also builds on K1. The merge joins K2 and
/// P; the prune behind K2 drops K1 (its map is "carried" by K2).
/// Post-fix: K1 is not dropped while P names it — K2's map is not K1's
/// map, so P cannot replay without it.
#[test]
#[allow(clippy::too_many_lines)]
fn x6_pruned_snapshot_is_parent_of_kept_delta() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "del.md", b"del v1\n");
    seed(&vault_a, "keep.md", b"keep v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let base_files = st["snapshot"].as_object().unwrap().clone();
    let kid = |n: u8| BlobId::from_bytes([n; 16]).to_string();
    let k1_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"k1 file\n",
        3,
    );
    let x_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"x file\n",
        4,
    );
    let p_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"p file\n",
        5,
    );
    let a_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [64; 16],
        b"a edited by P\n",
        9,
    );
    let keep_entry = base_files["keep.md"].to_string();
    let mut k1_files = base_files.clone();
    k1_files.insert("k1.md".into(), serde_json::from_str(&k1_entry).unwrap());
    let k1_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
        NOW + 1,
        serde_json::Value::Object(k1_files.clone())
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [11; 16],
        &k1_body,
        6,
    );
    let mut k2_files = k1_files;
    k2_files.insert("x.md".into(), serde_json::from_str(&x_entry).unwrap());
    k2_files.remove("keep.md");
    let k2_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{}"],"files":{},"roster":{roster}}}"#,
        NOW + 2,
        kid(11),
        serde_json::Value::Object(k2_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [22; 16],
        &k2_body,
        7,
    );
    let p_body = format!(
        r#"{{"v":2,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry},"a.md":{a_entry},"keep.md":{keep_entry}}},"deletes":["del.md"]}}"#,
        kid(11),
        NOW + 3
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [33; 16],
        &p_body,
        8,
    );
    for n in 0..5 {
        tick(&h, 5_000);
        let r = must_round(
            &mut ea,
            &format!("X6 A round {n} after merge over K2+P (P names pruned K1)"),
        );
        assert!(r.conflicts.is_empty(), "X6 A round {n} conflicted: {r:?}");
    }
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(&mut eb, &format!("X6 B round {n} after merge over K2+P"));
        assert!(r.conflicts.is_empty(), "X6 B round {n} conflicted: {r:?}");
    }
    for vault in [&vault_a, &vault_b] {
        assert_eq!(read_text(vault, "a.md"), "a edited by P\n");
        assert_eq!(read_text(vault, "k1.md"), "k1 file\n");
        assert_eq!(read_text(vault, "x.md"), "x file\n");
        assert_eq!(read_text(vault, "p.md"), "p file\n");
        assert!(
            read(vault, "del.md").is_none(),
            "X6 del.md restored (P delete lost): {:?}",
            ls(vault)
        );
        assert!(
            read(vault, "keep.md").is_none(),
            "X6 keep.md restored (empty-parent fallback witness): {:?}",
            ls(vault)
        );
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, "X6");
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X6");
}

/// FC2 with three concurrent snapshots: S1, S2, S3 fork from D1; S2
/// alone edits a.md and deletes del.md, S3 alone edits keep.md. The
/// merge has three parents; the prune drops D1 behind one snapshot.
/// Post-fix: the three-way entry-merge runs against D1's real snapshot.
#[test]
#[allow(clippy::too_many_lines)]
fn x7_three_snapshot_fork_merges_against_real_base() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(
        &vault_a,
        "del.md",
        b"deleted by the second snapshot writer\n",
    );
    seed(&vault_a, "keep.md", b"keep v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let base_files = st["snapshot"].as_object().unwrap().clone();
    let s1_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"s1 file\n",
        3,
    );
    let a2_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"a v2, the edit made in the second snapshot round\n",
        4,
    );
    let s3_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"s3 file\n",
        5,
    );
    let keep3_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [64; 16],
        b"keep v3, the edit made in the third snapshot round\n",
        6,
    );
    let mut s1_files = base_files.clone();
    s1_files.insert("s1.md".into(), serde_json::from_str(&s1_entry).unwrap());
    let mut s2_files = base_files.clone();
    s2_files.insert("a.md".into(), serde_json::from_str(&a2_entry).unwrap());
    s2_files.remove("del.md");
    let mut s3_files = base_files.clone();
    s3_files.insert("s3.md".into(), serde_json::from_str(&s3_entry).unwrap());
    s3_files.insert(
        "keep.md".into(),
        serde_json::from_str(&keep3_entry).unwrap(),
    );
    for (id, files, at, seed_n) in [
        ([0u8; 16], s1_files, 1, 7u64),
        ([128u8; 16], s2_files, 2, 8u64),
        ([255u8; 16], s3_files, 3, 9u64),
    ] {
        let body = format!(
            r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
            NOW + at,
            serde_json::Value::Object(files)
        );
        put_snapshot(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            id,
            &body,
            seed_n,
        );
    }
    for n in 0..5 {
        tick(&h, 5_000);
        let r = must_round(
            &mut ea,
            &format!("X7 A round {n} after three-snapshot merge + prune"),
        );
        assert!(r.conflicts.is_empty(), "X7 A round {n} conflicted: {r:?}");
    }
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(
            &mut eb,
            &format!("X7 B round {n} after three-snapshot merge + prune"),
        );
        assert!(r.conflicts.is_empty(), "X7 B round {n} conflicted: {r:?}");
    }
    for vault in [&vault_a, &vault_b] {
        assert_eq!(
            read_text(vault, "a.md"),
            "a v2, the edit made in the second snapshot round\n",
            "X7 a.md edit lost against the empty base"
        );
        assert!(
            read(vault, "del.md").is_none(),
            "X7 del.md restored against the empty base"
        );
        assert_eq!(
            read_text(vault, "keep.md"),
            "keep v3, the edit made in the third snapshot round\n",
            "X7 keep.md edit lost against the empty base"
        );
        assert!(
            read(vault, "s1.md").is_some(),
            "X7 s1.md missing: {:?}",
            ls(vault)
        );
        assert!(
            read(vault, "s3.md").is_some(),
            "X7 s3.md missing: {:?}",
            ls(vault)
        );
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, "X7");
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X7");
}

/// What both devices of the prune property work on: the server, their folders, states and keys.
struct Pair {
    h: Harness,
    secrets_a: MemorySecretStore,
    secrets_b: MemorySecretStore,
    state_a: ProbeStore,
    state_b: ProbeStore,
    vault_a: MemoryVault,
    vault_b: MemoryVault,
    vault_id: VaultId,
}

impl Pair {
    /// A copy that shares nothing with this one.
    fn fork(&self) -> Self {
        Self {
            h: self.h.fork(),
            secrets_a: fork_secrets(&self.secrets_a),
            secrets_b: fork_secrets(&self.secrets_b),
            state_a: ProbeStore {
                inner: self.state_a.inner.fork(),
                ..ProbeStore::default()
            },
            state_b: ProbeStore {
                inner: self.state_b.inner.fork(),
                ..ProbeStore::default()
            },
            vault_a: self.vault_a.fork(),
            vault_b: self.vault_b.fork(),
            vault_id: self.vault_id,
        }
    }
}

fn fork_secrets(from: &MemorySecretStore) -> MemorySecretStore {
    let copy = MemorySecretStore::new();
    for key in from.keys().expect("secret keys") {
        let value = futures::executor::block_on(from.get(&key))
            .expect("read a secret")
            .expect("a listed secret");
        futures::executor::block_on(copy.set(&key, value)).expect("copy a secret");
    }
    copy
}

/// What the rounds so far have shown, carried from the chain into each seed.
#[derive(Clone, Default)]
struct Progress {
    /// The exact live files both devices must end with.
    model: std::collections::BTreeMap<String, String>,
    tokens: Vec<String>,
    head_history: Vec<String>,
    seen_a: std::collections::BTreeSet<String>,
    seen_b: std::collections::BTreeSet<String>,
    token_counter: usize,
    snapshots_seen: bool,
    pruned_seen: bool,
}

type PruneEngine<'a> = SyncEngine<'a, MemoryVault, LcgRandom, RecordingHistory>;

impl Progress {
    fn token(&mut self, tag: &str) -> String {
        self.token_counter += 1;
        let token = format!("PR{tag}-{:04}", self.token_counter);
        self.tokens.push(token.clone());
        token
    }

    fn append(&mut self, tag: &str, vault: &MemoryVault, file: &str) {
        let token = self.token(tag);
        let new_text = format!("{}{token} appended\n", read_text(vault, file));
        seed(vault, file, new_text.as_bytes());
        self.model.insert(file.to_string(), new_text);
    }

    /// One round of one device, which must be clean, and what it left.
    fn sync(
        &mut self,
        pair: &Pair,
        engine: &mut PruneEngine<'_>,
        vault: &MemoryVault,
        label: &str,
    ) {
        tick(&pair.h, 2_000);
        let r = must_round(engine, label);
        assert!(
            r.conflicts.is_empty(),
            "{label}: a sync round conflicted: {r:?}"
        );
        assert!(
            copy_paths(vault).is_empty(),
            "{label}: a sync round left a conflict copy: {:?}",
            copy_paths(vault)
        );
        if let Some(hd) = r.head {
            self.head_history.push(hd.to_string());
        }
        let (_, snapshots) = feed_counts(&pair.h, &pair.vault_id);
        self.snapshots_seen |= snapshots > 1;
        // Recorded-id prune detection: the flag fires only when an id this device previously
        // stored is now gone. (The old length-vs-feed comparison was vacuous: a device that has
        // not pulled yet is shorter than the feed.)
        for (state, seen) in [
            (&pair.state_a, &mut self.seen_a),
            (&pair.state_b, &mut self.seen_b),
        ] {
            let ids: std::collections::BTreeSet<String> =
                manifest_ids_of(state, &pair.vault_id).into_iter().collect();
            self.pruned_seen |= !seen.is_subset(&ids);
            seen.extend(ids);
        }
    }
}

/// Phase 1 of the prune property, the same for every seed and so built once: a straight chain
/// past the 100-delta snapshot trigger. Returns it with the two devices' random states.
fn prune_chain() -> (Pair, Progress, u64, u64) {
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut progress = Progress::default();
    for (path, text) in [
        ("a.md", "header\n\npara\n"),
        ("del.md", "del v1\n"),
        ("keep.md", "keep header\n"),
        ("w.md", "w v1\n"),
    ] {
        seed(&vault_a, path, text.as_bytes());
        progress.model.insert(path.to_string(), text.to_string());
    }
    let pair = Pair {
        h,
        secrets_a,
        secrets_b,
        state_a,
        state_b,
        vault_a,
        vault_b,
        vault_id,
    };
    {
        let mut ea = eng(
            &pair.h,
            &pair.secrets_a,
            &pair.vault_a,
            &pair.state_a,
            &mut rng_a,
            RecordingHistory::default(),
            "Laptop",
            created.session,
        );
        let mut eb = eng(
            &pair.h,
            &pair.secrets_b,
            &pair.vault_b,
            &pair.state_b,
            &mut rng_b,
            RecordingHistory::default(),
            "Phone",
            session_b,
        );
        let mut op_rng: u64 = 0x5eed_1234_9876_5432;
        let mut next = move |modulus: u64| -> usize {
            usize::try_from(xor_next(&mut op_rng) % modulus).unwrap_or(0)
        };
        let label = "prune-property chain";
        progress.sync(&pair, &mut ea, &pair.vault_a, label);
        progress.sync(&pair, &mut eb, &pair.vault_b, label);
        // Each append is synced on BOTH devices before the next, so every round is one-sided
        // (no content merge): two devices appending to the same note between syncs would nest
        // conflict callouts and grow the note quadratically — that shape is the deterministic
        // tests' job, not this leg's.
        for iter in 0..115usize {
            let label = format!("prune-property chain iter {iter}");
            let file = if next(10) < 8 { "a.md" } else { "keep.md" };
            if next(2) == 0 {
                progress.append("chain", &pair.vault_a, file);
                if iter % 37 == 16 {
                    pair.h.arm_data_put_failure(1);
                    let _ = try_round(&mut ea);
                    pair.h.arm_data_put_failure(0);
                }
                progress.sync(&pair, &mut ea, &pair.vault_a, &label);
                progress.sync(&pair, &mut eb, &pair.vault_b, &label);
            } else {
                progress.append("chain", &pair.vault_b, file);
                if iter % 41 == 20 {
                    pair.h.arm_data_put_failure(1);
                    let _ = try_round(&mut eb);
                    pair.h.arm_data_put_failure(0);
                }
                progress.sync(&pair, &mut eb, &pair.vault_b, &label);
                progress.sync(&pair, &mut ea, &pair.vault_a, &label);
            }
        }
    }
    let (_, snapshot_total) = feed_counts(&pair.h, &pair.vault_id);
    assert!(
        snapshot_total >= 2,
        "prune-property chain must reach a non-creation snapshot (feed snapshots={snapshot_total})"
    );
    (pair, progress, rng_a.0, rng_b.0)
}

/// Property leg for the prune invariant: randomised appends, syncs and
/// failed data PUTs across two devices, extended past the 100-delta
/// snapshot trigger (the leg in `slice4_invariants.rs` runs 90 steps
/// with ~18 syncs and never reaches one snapshot), then six
/// raw-sealed injections, two of each kind, in an order drawn from the seed: a snapshot forked with a
/// sibling delta (FC1), two concurrent snapshots (FC2), and a late
/// delta parented on a pre-snapshot head (FC1-future). Raw sealing
/// stands in for a second device whose pull-and-seal window overlapped
/// the first device's snapshot PUT — the only way concurrent snapshots
/// arise, since a sequential round always pulls first.
///
/// The chain is built once and copied for each seed (`Pair::fork`); the engines restart from
/// what is stored, and the seed draws the order of the forks, how old a head the late delta hangs
/// on, and which device appends to which note.
///
/// Asserted at quiescence (and after every round, via `must_round`
/// plus per-round conflict/copy asserts in the sync macros):
/// snapshots were actually reached, a prune actually dropped a
/// previously stored id (recorded per device — comparing lengths
/// against the feed is vacuous for a device that has not pulled yet),
/// both stored sets stay under a stated bound, and both vaults match
/// a model of the exact file set and contents — live files only, no
/// history-recording haystack (a reverted edit hides in the hook
/// recording, so the oracle must not count it). A fresh joiner must
/// also converge (P0 reference).
#[test]
#[allow(clippy::too_many_lines)]
fn property_forks_across_snapshots_reach_prune_and_converge() {
    let _g = serial();
    // Seed count: default 4 for CI; run locally with
    // DELU_SYNC_PRUNE_PROPERTY_SEEDS=2000 (or more) for the full sweep;
    // DELU_SYNC_PRUNE_PROPERTY_START offsets it for chunked runs.
    let seed_count: u64 = std::env::var("DELU_SYNC_PRUNE_PROPERTY_SEEDS")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(4)
        .max(1);
    let seed_start: u64 = std::env::var("DELU_SYNC_PRUNE_PROPERTY_START")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    let (chain, chain_progress, chain_rng_a, chain_rng_b) = prune_chain();
    for seed_idx in seed_start..seed_start + seed_count {
        let pair = chain.fork();
        let mut progress = chain_progress.clone();
        let (mut rng_a, mut rng_b) = (LcgRandom(chain_rng_a), LcgRandom(chain_rng_b));
        let session_a = reload_session(
            &pair.h,
            &pair.secrets_a,
            &mut rng_a,
            &pair.vault_id,
            "Laptop",
        );
        let session_b = reload_session(
            &pair.h,
            &pair.secrets_b,
            &mut rng_b,
            &pair.vault_id,
            "Phone",
        );
        let mut ea = eng(
            &pair.h,
            &pair.secrets_a,
            &pair.vault_a,
            &pair.state_a,
            &mut rng_a,
            RecordingHistory::default(),
            "Laptop",
            session_a,
        );
        let mut eb = eng(
            &pair.h,
            &pair.secrets_b,
            &pair.vault_b,
            &pair.state_b,
            &mut rng_b,
            RecordingHistory::default(),
            "Phone",
            session_b,
        );
        let vault_id = pair.vault_id;
        let mut op_rng: u64 =
            0x5eed_1234_9876_5432u64.wrapping_add(seed_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut next = move |modulus: u64| -> usize {
            usize::try_from(xor_next(&mut op_rng) % modulus).unwrap_or(0)
        };
        let mut inj_n = 0u64;
        let mut next_id = move || -> [u8; 16] {
            inj_n += 1;
            let n = seed_idx * 1_000_000 + inj_n;
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&n.to_be_bytes());
            b[15] = 0xA5;
            b
        };
        let tag = seed_idx.to_string();
        // Phase 2: fork-across-snapshot injections, two of each kind, shuffled.
        let mut kinds = [0u8, 0, 1, 1, 2, 2];
        for i in (1..kinds.len()).rev() {
            kinds.swap(i, next(i as u64 + 1));
        }
        // The last injection of kind 0, whose files the next one leans on.
        let mut earlier: Option<u64> = None;
        for (inj, kind) in (0u64..).zip(kinds) {
            let label = format!("prune-property seed {seed_idx} inj {inj} (kinds {kinds:?})");
            progress.sync(&pair, &mut ea, &pair.vault_a, &label);
            progress.sync(&pair, &mut eb, &pair.vault_b, &label);
            let head = progress
                .head_history
                .last()
                .expect("a head was recorded")
                .clone();
            let (key, epoch) = (
                ea.session().vault_key.as_bytes().to_vec(),
                ea.session().epoch,
            );
            let st = state_json(&pair.state_a, &format!("state/{vault_id}"));
            let roster = st["roster"].to_string();
            let base_files = st["snapshot"].as_object().unwrap().clone();
            let at = now(&pair.h) + i64::try_from(inj).unwrap_or(0);
            match kind {
                0 => {
                    // Sibling snapshot K deletes the witness file, sibling
                    // delta P re-upserts it unchanged (empty-parent
                    // fallback witness), edits keep.md, adds p{inj}.md.
                    // The second time, the witness is the first's p file,
                    // and its k file is deleted.
                    let token = progress.token(&tag);
                    let keep_new = format!("{}{token} appended\n", progress.model["keep.md"]);
                    let witness =
                        earlier.map_or_else(|| "w.md".to_string(), |j| format!("p{j}.md"));
                    let witness_entry = base_files[witness.as_str()].to_string();
                    let k_entry = put_data(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("k{inj} file\n").as_bytes(),
                        100 + inj,
                    );
                    let p_entry = put_data(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("p{inj} file\n").as_bytes(),
                        200 + inj,
                    );
                    let keep_entry = put_data(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        keep_new.as_bytes(),
                        500 + inj,
                    );
                    let mut files = base_files.clone();
                    files.insert(
                        format!("k{inj}.md"),
                        serde_json::from_str(&k_entry).unwrap(),
                    );
                    files.remove(witness.as_str());
                    let k_body = format!(
                        r#"{{"v":2,"key_epoch":{epoch},"at":{at},"device":"x","device_name":"Phone","parents":["{head}"],"files":{},"roster":{roster}}}"#,
                        serde_json::Value::Object(files)
                    );
                    put_snapshot(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        &k_body,
                        300 + inj,
                    );
                    let deletes_json =
                        earlier.map_or_else(|| "[]".to_string(), |j| format!(r#"["k{j}.md"]"#));
                    let p_body = format!(
                        r#"{{"v":2,"parents":["{head}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p{inj}.md":{p_entry},"keep.md":{keep_entry},"{witness}":{witness_entry}}},"deletes":{deletes_json}}}"#,
                        at + 1
                    );
                    put_manifest(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        &p_body,
                        400 + inj,
                    );
                    progress
                        .model
                        .insert(format!("k{inj}.md"), format!("k{inj} file\n"));
                    progress
                        .model
                        .insert(format!("p{inj}.md"), format!("p{inj} file\n"));
                    progress.model.insert("keep.md".to_string(), keep_new);
                    progress.model.remove(witness.as_str());
                    if let Some(j) = earlier.replace(inj) {
                        progress.model.remove(&format!("k{j}.md"));
                    }
                }
                1 => {
                    let token = progress.token(&tag);
                    let a2_text = format!("{}{token} appended\n", read_text(&pair.vault_a, "a.md"));
                    let s1_entry = put_data(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("s{inj} file\n").as_bytes(),
                        100 + inj,
                    );
                    let a2_entry = put_data(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        a2_text.as_bytes(),
                        200 + inj,
                    );
                    let mut s1_files = base_files.clone();
                    s1_files.insert(
                        format!("s{inj}.md"),
                        serde_json::from_str(&s1_entry).unwrap(),
                    );
                    let mut s2_files = base_files.clone();
                    s2_files.insert("a.md".into(), serde_json::from_str(&a2_entry).unwrap());
                    s2_files.remove("del.md");
                    for files in [s1_files, s2_files] {
                        let body = format!(
                            r#"{{"v":2,"key_epoch":{epoch},"at":{at},"device":"x","device_name":"Phone","parents":["{head}"],"files":{},"roster":{roster}}}"#,
                            serde_json::Value::Object(files)
                        );
                        put_snapshot(
                            &pair.h,
                            &ea.session().identity,
                            &key,
                            epoch,
                            vault_id,
                            next_id(),
                            &body,
                            300 + inj,
                        );
                    }
                    progress
                        .model
                        .insert(format!("s{inj}.md"), format!("s{inj} file\n"));
                    progress.model.insert("a.md".to_string(), a2_text);
                    progress.model.remove("del.md");
                }
                _ => {
                    // Late delta on the pre-snapshot head: adds late{inj}.md
                    // (carrying the inj token), deletes del.md, and does
                    // not touch keep.md — the main line's version stands
                    // via the merge-base refetch, model-exactly. (Editing
                    // keep.md here would land in the same post-header
                    // chunk as the main line's appends against the ancient
                    // base, and same-chunk inserts conflict.)
                    // One of the chain's first heads, long before its snapshot.
                    let old_head = progress.head_history[1 + next(40)].clone();
                    let token = progress.token(&tag);
                    let p_entry = put_data(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("late{inj} file {token}\n").as_bytes(),
                        100 + inj,
                    );
                    let p_body = format!(
                        r#"{{"v":2,"parents":["{old_head}"],"key_epoch":{epoch},"at":{at},"device":"x","device_name":"Tablet","upserts":{{"late{inj}.md":{p_entry}}},"deletes":["del.md"]}}"#,
                    );
                    put_manifest(
                        &pair.h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        &p_body,
                        200 + inj,
                    );
                    progress
                        .model
                        .insert(format!("late{inj}.md"), format!("late{inj} file {token}\n"));
                    progress.model.remove("del.md");
                }
            }
            // The merge, then the round after the prune.
            for _ in 0..2 {
                progress.sync(&pair, &mut ea, &pair.vault_a, &label);
                progress.sync(&pair, &mut eb, &pair.vault_b, &label);
            }
            for _ in 0..2 {
                let file = if next(10) < 8 { "a.md" } else { "keep.md" };
                if next(2) == 0 {
                    progress.append(&tag, &pair.vault_a, file);
                    progress.sync(&pair, &mut ea, &pair.vault_a, &label);
                    progress.sync(&pair, &mut eb, &pair.vault_b, &label);
                } else {
                    progress.append(&tag, &pair.vault_b, file);
                    progress.sync(&pair, &mut eb, &pair.vault_b, &label);
                    progress.sync(&pair, &mut ea, &pair.vault_a, &label);
                }
            }
        }
        let (deltas, snapshots) = feed_counts(&pair.h, &vault_id);
        assert!(
            progress.snapshots_seen && snapshots >= 3,
            "prune-property seed {seed_idx}: snapshots not reached (feed snapshots={snapshots})"
        );
        assert!(
            progress.pruned_seen,
            "prune-property seed {seed_idx}: no stored id was ever pruned (feed deltas={deltas} snapshots={snapshots})"
        );
        // Stated stored-set bound: by quiescence each device must have
        // dropped at least 50 manifests relative to the feed (phase 1's
        // snapshot prune alone drops ~100). A never-prune fix fails here.
        let feed_total = deltas + snapshots;
        assert!(
            manifest_ids_of(&pair.state_a, &vault_id).len() + 50 < feed_total,
            "prune-property seed {seed_idx}: A stored set not bounded ({} stored, feed {feed_total})",
            manifest_ids_of(&pair.state_a, &vault_id).len()
        );
        assert!(
            manifest_ids_of(&pair.state_b, &vault_id).len() + 50 < feed_total,
            "prune-property seed {seed_idx}: B stored set not bounded ({} stored, feed {feed_total})",
            manifest_ids_of(&pair.state_b, &vault_id).len()
        );
        assert_converged(&[&pair.vault_a, &pair.vault_b]);
        // Model-exact oracle (live files only): exact file set and exact
        // contents on both devices. No history-recording haystack — a
        // reverted edit would otherwise hide in the hook recording.
        let expected_files: Vec<String> = progress.model.keys().cloned().collect();
        for vault in [&pair.vault_a, &pair.vault_b] {
            let mut got = ls(vault);
            got.sort();
            assert_eq!(
                got, expected_files,
                "prune-property seed {seed_idx}: file set diverges from model"
            );
            for (path, text) in &progress.model {
                assert_eq!(
                    &read_text(vault, path),
                    text,
                    "prune-property seed {seed_idx}: {path} content diverges from model"
                );
            }
            assert!(
                copy_paths(vault).is_empty(),
                "prune-property seed {seed_idx}: conflict copy present: {:?}",
                copy_paths(vault)
            );
            for p in ls(vault) {
                if std::path::Path::new(&p)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
                {
                    assert!(
                        !has_self_conflict(&read_text(vault, &p)),
                        "prune-property seed {seed_idx}: self-conflict callout in {p}"
                    );
                }
            }
        }
        // Every token in a live file on BOTH devices.
        for token in &progress.tokens {
            for vault in [&pair.vault_a, &pair.vault_b] {
                let mut live: Vec<u8> = Vec::new();
                for p in ls(vault) {
                    live.extend_from_slice(&read(vault, &p).unwrap_or_default());
                }
                assert!(
                    live.windows(token.len()).any(|w| w == token.as_bytes()),
                    "prune-property seed {seed_idx}: lost live text: {token} is in no live file"
                );
            }
        }
        assert_fresh_joiner_converges(
            &pair.h,
            &pair.secrets_a,
            &vault_id,
            &pair.vault_a,
            &pair.vault_b,
            &format!("prune-property seed {seed_idx}"),
        );
    }
}

fn reload_session(
    h: &Harness,
    secrets: &MemorySecretStore,
    rng: &mut LcgRandom,
    vault_id: &VaultId,
    name: &str,
) -> VaultSession {
    let mut c = h.client(secrets, rng, name);
    futures::executor::block_on(c.load_session(*vault_id))
        .expect("reload session")
        .expect("session stored")
}

#[allow(clippy::too_many_lines)]
fn x8_x9_run(late_is_snapshot: bool, label: &str) {
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "del.md", b"deleted by the late writer\n");
    seed(&vault_a, "keep.md", b"keep\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let base_files = st["snapshot"].as_object().unwrap().clone();
    let id = |n: u8| BlobId::from_bytes([n; 16]).to_string();
    let x_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"x\n",
        3,
    );
    let k_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"k\n",
        4,
    );
    let late_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"late file\n",
        5,
    );
    // D2 (delta on D1), then K (snapshot on D2): the fork point D1 is
    // K's grandparent — the depth-2 form x4/x5 do not cover.
    let d2_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [10; 16],
        &d2_body,
        6,
    );
    let mut k_files = base_files.clone();
    k_files.insert("x.md".into(), serde_json::from_str(&x_entry).unwrap());
    k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
    let k_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{}"],"files":{},"roster":{roster}}}"#,
        NOW + 2,
        id(10),
        serde_json::Value::Object(k_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [20; 16],
        &k_body,
        7,
    );
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..3 {
        tick(&h, 5_000);
        if n == 1 {
            seed(&vault_a, "a.md", b"a v3, edited on the main line after K\n");
        }
        let r = must_round(&mut ea, &format!("{label} A straight round {n}"));
        assert!(
            r.conflicts.is_empty(),
            "{label} A straight round {n} conflicted: {r:?}"
        );
    }
    for n in 0..3 {
        tick(&h, 5_000);
        let r = must_round(&mut eb, &format!("{label} B straight round {n}"));
        assert!(
            r.conflicts.is_empty(),
            "{label} B straight round {n} conflicted: {r:?}"
        );
    }
    assert!(
        !manifest_ids_of(&state_a, &vault_id).contains(&d1)
            && !manifest_ids_of(&state_a, &vault_id).contains(&id(10)),
        "{label} setup: straight-chain prune must have dropped D1 and D2 behind K; ids={}",
        mids(&state_a, &vault_id)
    );
    // The late writer sealed against D1 before K existed.
    if late_is_snapshot {
        let mut late_files = base_files.clone();
        late_files.remove("del.md");
        late_files.insert("late.md".into(), serde_json::from_str(&late_entry).unwrap());
        let body = format!(
            r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
            NOW + 3,
            serde_json::Value::Object(late_files)
        );
        put_snapshot(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [99; 16],
            &body,
            8,
        );
    } else {
        let body = format!(
            r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"late.md":{late_entry}}},"deletes":["del.md"]}}"#,
            NOW + 3
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [99; 16],
            &body,
            8,
        );
    }
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(&mut ea, &format!("{label} A round {n} after late arrival"));
        assert!(
            r.conflicts.is_empty(),
            "{label} A round {n} conflicted: {r:?}"
        );
    }
    for n in 0..3 {
        tick(&h, 5_000);
        let r = must_round(&mut eb, &format!("{label} B round {n} after late arrival"));
        assert!(
            r.conflicts.is_empty(),
            "{label} B round {n} conflicted: {r:?}"
        );
    }
    for vault in [&vault_a, &vault_b] {
        assert_eq!(
            read_text(vault, "a.md"),
            "a v3, edited on the main line after K\n",
            "{label} a.md is not the main-line v3"
        );
        assert!(read(vault, "del.md").is_none(), "{label} del.md restored");
        assert_eq!(read_text(vault, "late.md"), "late file\n");
        assert_eq!(read_text(vault, "x.md"), "x\n");
        assert_eq!(read_text(vault, "k.md"), "k\n");
        assert!(
            copy_paths(vault).is_empty(),
            "{label} conflict copy present: {:?}",
            ls(vault)
        );
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, label);
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, label);
}

/// S2d (G1): one late snapshot forked from K's grandparent. No shared
/// id is ever named by the pruned fold, so no round errors today — the
/// merge silently runs against the empty base.
#[test]
#[allow(clippy::too_many_lines)]
fn x8_single_late_snapshot_forked_behind_the_horizon() {
    let _g = serial();
    x8_x9_run(true, "X8/S2d");
}

/// S1d (G1): same deep fork, late manifest is a delta on D1.
#[test]
#[allow(clippy::too_many_lines)]
fn x9_late_delta_forked_behind_the_horizon() {
    let _g = serial();
    x8_x9_run(false, "X9/S1d");
}

/// S5 (G2): A's sealed delta (parent D1) is refused while A pulls B's
/// D2+snapshot K over several rounds. The pending manifest counts as
/// stored, so D1 must survive those pull-commit prunes.
#[test]
#[allow(clippy::too_many_lines)]
fn x10_pending_resend_parent_pruned() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let base_files = st["snapshot"].as_object().unwrap().clone();
    let id = |n: u8| BlobId::from_bytes([n; 16]).to_string();
    // A seals a delta on D1 (adds a2.md); the manifest PUT fails.
    seed(&vault_a, "a2.md", b"a2 from A, sealed then refused\n");
    h.arm_manifest_failure();
    tick(&h, 5_000);
    let failed = try_round(&mut ea);
    assert!(
        failed.is_err(),
        "X10 A sealing round must fail at the manifest PUT: {}",
        brief(&failed)
    );
    // B publishes D2 (delta on D1) and snapshot K (on D2).
    let x_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"x\n",
        3,
    );
    let k_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"k\n",
        4,
    );
    let d2_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [10; 16],
        &d2_body,
        6,
    );
    let mut k_files = base_files.clone();
    k_files.insert("x.md".into(), serde_json::from_str(&x_entry).unwrap());
    k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
    let k_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{}"],"files":{},"roster":{roster}}}"#,
        NOW + 2,
        id(10),
        serde_json::Value::Object(k_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [20; 16],
        &k_body,
        7,
    );
    // Every manifest keeps being refused (re-armed: the fake consumes one
    // failure per arm). Round 0 pulls K while the delta on D1 waits. That one
    // does not build on K and the feed does not have it, so round 1 makes a
    // new one on K, and round 2 finds that one waiting.
    for n in 0..3 {
        h.arm_manifest_failure();
        tick(&h, 5_000);
        match try_round(&mut ea) {
            Ok(r) => {
                assert!(n != 1, "X10 A round 1 must fail at the new manifest: {r:?}");
                assert!(
                    r.pending_push,
                    "X10 A round {n} must report pending_push while resend refused: {r:?}"
                );
                assert!(r.conflicts.is_empty(), "X10 A round {n} conflicted: {r:?}");
            }
            Err(error) => assert!(n == 1, "X10 A round {n}: {error}"),
        }
        if n == 0 {
            assert!(
                manifest_ids_of(&state_a, &vault_id).contains(&d1),
                "X10: D1 (parent of the pending sealed manifest) was pruned while the resend was pending; ids={}",
                mids(&state_a, &vault_id)
            );
        }
    }
    // The failure arm was consumed by the last refused round; the
    // resend now lands.
    for n in 0..4 {
        tick(&h, 5_000);
        let r = must_round(&mut ea, &format!("X10 A round {n} after resend lands"));
        assert!(r.conflicts.is_empty(), "X10 A round {n} conflicted: {r:?}");
    }
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..3 {
        tick(&h, 5_000);
        let r = must_round(&mut eb, &format!("X10 B round {n} after resend lands"));
        assert!(r.conflicts.is_empty(), "X10 B round {n} conflicted: {r:?}");
    }
    for vault in [&vault_a, &vault_b] {
        assert_eq!(
            read_text(vault, "a2.md"),
            "a2 from A, sealed then refused\n"
        );
        assert_eq!(read_text(vault, "x.md"), "x\n");
        assert_eq!(read_text(vault, "k.md"), "k\n");
        assert_eq!(read_text(vault, "a.md"), "a v1\n");
    }
    assert_converged(&[&vault_a, &vault_b]);
    assert_fresh_joiner_converges(&h, &secrets_a, &vault_id, &vault_a, &vault_b, "X10");
}

/// S6: after FC1's fork merges, a snapshot K′ on the merged head
/// dominates everything stored, so the prune resumes (D1/P2/K gone on
/// both devices) and idle rounds are free.
#[test]
#[allow(clippy::too_many_lines)]
fn x11_prune_resumes_after_the_fork_is_merged() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let mut k_files = st["snapshot"].as_object().unwrap().clone();
    let k_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"from the snapshot writer\n",
        3,
    );
    let p_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"from the slow uploader\n",
        4,
    );
    k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
    let k_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
        NOW + 1,
        serde_json::Value::Object(k_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [0; 16],
        &k_body,
        5,
    );
    let p_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry}}},"deletes":[]}}"#,
        NOW + 2
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [255; 16],
        &p_body,
        6,
    );
    for n in 0..3 {
        tick(&h, 5_000);
        let r = must_round(&mut ea, &format!("X11 A merge round {n}"));
        assert!(r.conflicts.is_empty(), "X11 A round {n} conflicted: {r:?}");
    }
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    for n in 0..2 {
        tick(&h, 5_000);
        must_round(&mut eb, &format!("X11 B merge round {n}"));
    }
    // K′ on the merged head dominates D1, P2, and K.
    let merged_head = pin_of(&state_a, &vault_id);
    let st2 = state_json(&state_a, &format!("state/{vault_id}"));
    let mut merged_files = st2["snapshot"].as_object().unwrap().clone();
    let merged_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [64; 16],
        b"k2 file\n",
        7,
    );
    merged_files.insert("k2.md".into(), serde_json::from_str(&merged_entry).unwrap());
    let merged_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{merged_head}"],"files":{},"roster":{roster}}}"#,
        NOW + 3,
        serde_json::Value::Object(merged_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [55; 16],
        &merged_body,
        8,
    );
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(&mut ea, &format!("X11 A round {n} after K'"));
    }
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(&mut eb, &format!("X11 B round {n} after K'"));
    }
    let k_id = BlobId::from_bytes([0u8; 16]).to_string();
    let p_id = BlobId::from_bytes([255u8; 16]).to_string();
    for (label, store) in [("A", &state_a), ("B", &state_b)] {
        let ids = manifest_ids_of(store, &vault_id);
        for gone in [&d1, &p_id, &k_id] {
            assert!(
                !ids.contains(gone),
                "X11 {label}: {gone} still stored after K' prune (prune never resumed): {}",
                mids(store, &vault_id)
            );
        }
    }
    assert_eq!(read_text(&vault_a, "k2.md"), "k2 file\n");
    assert_eq!(read_text(&vault_b, "k2.md"), "k2 file\n");
    assert_converged(&[&vault_a, &vault_b]);
    assert_idle_rounds(&h, &mut ea, &mut eb, &state_a, &state_b, "X11");
}

#[allow(clippy::too_many_lines)]
fn x12_pin_attempt(n: usize) -> bool {
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let completed = {
        let mut eb = eng(
            &h,
            &secrets_b,
            &vault_b,
            &state_b,
            &mut rng_b,
            RecordingHistory::default(),
            "Phone",
            session_b,
        );
        must_round(&mut eb, "X12-pin B initial round (pin = D1)");
        let x_entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [61; 16],
            b"x\n",
            3,
        );
        let h1_entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [62; 16],
            b"h1\n",
            4,
        );
        let h2_entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [63; 16],
            b"h2\n",
            5,
        );
        let id = |m: u8| BlobId::from_bytes([m; 16]).to_string();
        let d2_body = format!(
            r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
            NOW + 1
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [10; 16],
            &d2_body,
            6,
        );
        let mut s_files = st["snapshot"].as_object().unwrap().clone();
        s_files.insert("x.md".into(), serde_json::from_str(&x_entry).unwrap());
        let s_body = format!(
            r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{}"],"files":{},"roster":{roster}}}"#,
            NOW + 2,
            id(10),
            serde_json::Value::Object(s_files)
        );
        put_snapshot(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [20; 16],
            &s_body,
            7,
        );
        for (m, entry, name, seed_n) in [
            (30u8, &h1_entry, "h1.md", 8u64),
            (40u8, &h2_entry, "h2.md", 9u64),
        ] {
            let body = format!(
                r#"{{"v":2,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{name}":{entry}}},"deletes":[]}}"#,
                id(20),
                NOW + 3
            );
            put_manifest(
                &h,
                &ea.session().identity,
                &key,
                epoch,
                vault_id,
                [m; 16],
                &body,
                seed_n,
            );
        }
        seed(
            &vault_b,
            "b-local.md",
            b"written on the phone, not yet pushed\n",
        );
        state_b.arm_fail_at(n);
        tick(&h, 5_000);
        let res = try_round(&mut eb);
        state_b.arm_fail_at(0);
        res.is_ok()
    };
    let session_b2 = reload_session(&h, &secrets_b, &mut rng_b, &vault_id, "Phone");
    let mut eb2 = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b2,
    );
    for m in 0..3 {
        tick(&h, 5_000);
        must_round(
            &mut eb2,
            &format!("X12-pin restart round {m} (kill at put {n})"),
        );
    }
    assert_pin_stored(
        &state_b,
        &vault_id,
        &format!("X12-pin after restart (kill at put {n})"),
    );
    for path in ["x.md", "h1.md", "h2.md", "b-local.md"] {
        assert!(
            read(&vault_b, path).is_some(),
            "X12-pin B missing {path} after restart: {:?}",
            ls(&vault_b)
        );
    }
    completed
}

#[allow(clippy::too_many_lines)]
fn x12_refetch_attempt(n: usize) -> bool {
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "del.md", b"del v1\n");
    seed(&vault_a, "keep.md", b"keep v1\n");
    let completed = {
        let mut ea = eng(
            &h,
            &secrets_a,
            &vault_a,
            &state_a,
            &mut rng_a,
            RecordingHistory::default(),
            "Laptop",
            created.session,
        );
        let r = round(&mut ea);
        let d1 = r.head.expect("head").to_string();
        let (key, epoch) = (
            ea.session().vault_key.as_bytes().to_vec(),
            ea.session().epoch,
        );
        let st = state_json(&state_a, &format!("state/{vault_id}"));
        let roster = st["roster"].to_string();
        let mut k_files = st["snapshot"].as_object().unwrap().clone();
        let k_entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [61; 16],
            b"from the snapshot writer\n",
            3,
        );
        k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
        let k_body = format!(
            r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
            NOW + 1,
            serde_json::Value::Object(k_files)
        );
        put_snapshot(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [7; 16],
            &k_body,
            5,
        );
        for m in 0..3 {
            tick(&h, 5_000);
            must_round(&mut ea, &format!("X12-refetch straight round {m}"));
        }
        assert!(
            !manifest_ids_of(&state_a, &vault_id).contains(&d1),
            "X12-refetch setup: straight-chain prune must have dropped D1"
        );
        let p_entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [62; 16],
            b"late sibling\n",
            4,
        );
        let p_body = format!(
            r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry}}},"deletes":["del.md"]}}"#,
            NOW + 2
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [99; 16],
            &p_body,
            6,
        );
        state_a.arm_fail_at(n);
        tick(&h, 5_000);
        let res = try_round(&mut ea);
        state_a.arm_fail_at(0);
        res.is_ok()
    };
    let session_a2 = reload_session(&h, &secrets_a, &mut rng_a, &vault_id, "Laptop");
    let mut ea2 = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        session_a2,
    );
    for m in 0..3 {
        tick(&h, 5_000);
        must_round(
            &mut ea2,
            &format!("X12-refetch restart round {m} (kill at put {n})"),
        );
    }
    assert_pin_stored(
        &state_a,
        &vault_id,
        &format!("X12-refetch after restart (kill at put {n})"),
    );
    assert_eq!(read_text(&vault_a, "p.md"), "late sibling\n");
    assert!(
        read(&vault_a, "del.md").is_none(),
        "X12-refetch del.md restored after restart"
    );
    let _ = (&vault_b, &state_b);
    let _ = session_b;
    completed
}

/// S7 (P5): kill at each enumerated state put in a pruning round —
/// the pin-move shape (x3) and the refetch shape (x4) — restart, and
/// require clean rounds with the pin stored. A fix that saves the pin
/// in a second put fails here while passing x3/x4.
#[test]
#[allow(clippy::too_many_lines)]
fn x12_kill_at_each_state_put_in_a_pruning_round() {
    let _g = serial();
    let mut n = 1usize;
    loop {
        assert!(
            n <= 40,
            "X12-pin: pruning round never completed without a kill (n={n})"
        );
        if x12_pin_attempt(n) {
            break;
        }
        n += 1;
    }
    let mut n = 1usize;
    loop {
        assert!(
            n <= 40,
            "X12-refetch: refetch round never completed without a kill (n={n})"
        );
        if x12_refetch_attempt(n) {
            break;
        }
        n += 1;
    }
}

/// S8 (P3): after the pin has moved to the snapshot behind which the
/// prune ran, a truncated history that no longer reaches the pin must
/// still be refused with `Rollback`.
#[test]
#[allow(clippy::too_many_lines)]
fn x13_rollback_still_detected_after_the_pin_moved() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let mut eb = eng_ro(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    must_round(&mut eb, "X13 B (read-only) first round (pin = D1)");
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let x_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [61; 16],
        b"x\n",
        3,
    );
    let h1_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [62; 16],
        b"h1\n",
        4,
    );
    let h2_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [63; 16],
        b"h2\n",
        5,
    );
    let id = |m: u8| BlobId::from_bytes([m; 16]).to_string();
    let d2_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [10; 16],
        &d2_body,
        6,
    );
    let mut s_files = st["snapshot"].as_object().unwrap().clone();
    s_files.insert("x.md".into(), serde_json::from_str(&x_entry).unwrap());
    let s_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{}"],"files":{},"roster":{roster}}}"#,
        NOW + 2,
        id(10),
        serde_json::Value::Object(s_files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [20; 16],
        &s_body,
        7,
    );
    for (m, entry, name, seed_n) in [
        (30u8, &h1_entry, "h1.md", 8u64),
        (40u8, &h2_entry, "h2.md", 9u64),
    ] {
        let body = format!(
            r#"{{"v":2,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{name}":{entry}}},"deletes":[]}}"#,
            id(20),
            NOW + 3
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            [m; 16],
            &body,
            seed_n,
        );
    }
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(&mut eb, &format!("X13 B (read-only) settle round {n}"));
    }
    assert_pin_stored(&state_b, &vault_id, "X13 B after pin move");
    assert_eq!(
        pin_of(&state_b, &vault_id),
        id(20),
        "X13: pin must have moved to the pruning snapshot S"
    );
    // Same device, sealed store wiped (state record survives with an
    // empty manifest list and cursor 0), server history truncated at
    // D2: the presented history no longer reaches the pin.
    let state_c = ProbeStore::default();
    let mut record = state_json(&state_b, &format!("state/{vault_id}"));
    record["manifest_ids"] = serde_json::json!([]);
    record["cursor"] = serde_json::json!("0");
    let bytes = serde_json::to_vec(&record).unwrap();
    futures::executor::block_on(state_c.put(&format!("state/{vault_id}"), &bytes)).unwrap();
    // And the name of its mark in the folder, without which the record is no folder's.
    let name = futures::executor::block_on(state_b.get("folder-mark-name"))
        .unwrap()
        .expect("a mark name");
    futures::executor::block_on(state_c.put("folder-mark-name", &name)).unwrap();
    h.withhold_after(h.seq_of(&vault_id, &BlobId::from_bytes([10; 16])));
    drop(eb);
    let session_c = reload_session(&h, &secrets_b, &mut rng_b, &vault_id, "Phone");
    let mut ec = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_c,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_c,
    );
    tick(&h, 5_000);
    let res = try_round(&mut ec);
    let err = res.expect_err("X13: truncated history past the moved pin must be refused");
    assert!(
        err.contains("older than what this device last saw"),
        "X13: expected a Rollback refusal, got: {err}"
    );
}

/// I2/PA-shaped: an ordinary fork above a pruned window merges as a
/// DELTA, not a snapshot. The stall mitigation must not fire when
/// the stored set is inside the window bound (snapshot + ~100
/// deltas): here the newest snapshot's drop set is empty because its
/// ancestors were already pruned, which the pre-fix trigger mistook
/// for a stall on every fork.
#[test]
#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
fn ordinary_fork_merge_publishes_delta_not_snapshot() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "b.md", b"b v1\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let bid = |tag: u8, i: u32| {
        let mut b = [0u8; 16];
        b[0] = tag;
        b[1] = (i >> 8) as u8;
        b[2] = i as u8;
        b
    };
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let mut files = st["snapshot"].as_object().unwrap().clone();
    let mut prev = d1.clone();
    for i in 0..100u32 {
        let fname = format!("f{}.md", i % 10);
        let entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            bid(0xA1, i),
            format!("file {i}\n").as_bytes(),
            1000 + u64::from(i),
        );
        files.insert(fname.clone(), serde_json::from_str(&entry).unwrap());
        let body = format!(
            r#"{{"v":2,"parents":["{prev}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{fname}":{entry}}},"deletes":[]}}"#,
            NOW + i64::from(i)
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            bid(0xA2, i),
            &body,
            2000 + u64::from(i),
        );
        prev = BlobId::from_bytes(bid(0xA2, i)).to_string();
    }
    let snap_body = format!(
        r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{prev}"],"files":{},"roster":{roster}}}"#,
        NOW + 500,
        serde_json::Value::Object(files)
    );
    put_snapshot(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        bid(0xA3, 0),
        &snap_body,
        3000,
    );
    let snap_id = BlobId::from_bytes(bid(0xA3, 0)).to_string();
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    round(&mut ea);
    round(&mut eb);
    assert!(
        manifest_ids_of(&state_b, &vault_id).len() < 50,
        "B pruned behind the snapshot: {}",
        manifest_ids_of(&state_b, &vault_id).len()
    );
    seed(&vault_a, "a.md", b"a v2 from the laptop\n");
    tick(&h, 5_000);
    round(&mut ea);
    let b_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        bid(0xA1, 900),
        b"b v2 from the tablet\n",
        4000,
    );
    let tablet_body = format!(
        r#"{{"v":2,"parents":["{snap_id}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"b.md":{b_entry}}},"deletes":[]}}"#,
        NOW + 600
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        bid(0xA4, 901),
        &tablet_body,
        4001,
    );
    tick(&h, 5_000);
    let report = round(&mut eb);
    let published = report.published.expect("merge published");
    let sealed = h.stored_blob(&vault_id, &published);
    let header = delu_crypt::parse_header(&sealed).expect("sealed header");
    assert_eq!(
        header.kind_byte, 2,
        "ordinary fork merge publishes a delta, not a snapshot"
    );
    assert!(report.conflicts.is_empty(), "{report:?}");
    assert_eq!(read_text(&vault_b, "a.md"), "a v2 from the laptop\n");
    assert_eq!(read_text(&vault_b, "b.md"), "b v2 from the tablet\n");
    tick(&h, 5_000);
    round(&mut ea);
    assert_converged(&[&vault_a, &vault_b]);
}

/// Same-anchor leg (inj5 follow-up coverage): a late delta and the
/// main line edit the SAME first line of keep.md from the same fork
/// point. Resolution must produce exactly one conflict copy holding
/// the other head's exact text, one callout containing both versions,
/// and the late delete standing — model-exact, on both devices.
#[test]
#[allow(clippy::too_many_lines)]
fn x14_late_delta_same_anchor_edit_clash_exact() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "keep.md", b"keep\n");
    seed(&vault_a, "del.md", b"deleted by the late writer\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    let main_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [201; 16],
        b"main edit\n",
        3,
    );
    let late_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [202; 16],
        b"late edit\n",
        4,
    );
    let main_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"keep.md":{main_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [211; 16],
        &main_body,
        5,
    );
    let late_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"keep.md":{late_entry}}},"deletes":["del.md"]}}"#,
        NOW + 2
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [212; 16],
        &late_body,
        6,
    );
    tick(&h, 5_000);
    let report = round(&mut ea);
    assert!(
        report
            .clashes
            .iter()
            .any(|c| c.path == "keep.md" && c.first == "main edit" && c.second == "late edit"),
        "same-anchor clash recorded with both versions: {report:?}"
    );
    assert_eq!(copy_paths(&vault_a).len(), 0, "no copies for text");
    let note = read_text(&vault_a, "keep.md");
    assert_eq!(
        delu_sync::find_clashes(&note).len(),
        1,
        "one clash: {note:?}"
    );
    assert!(
        note.contains("main edit") && note.contains("late edit"),
        "both versions in the clash: {note:?}"
    );
    assert!(
        read(&vault_a, "del.md").is_none(),
        "late delete stands on A"
    );
    tick(&h, 5_000);
    round(&mut eb);
    tick(&h, 5_000);
    round(&mut eb);
    assert_eq!(copy_paths(&vault_b).len(), 0, "B converged with no copies");
    assert!(
        read(&vault_b, "del.md").is_none(),
        "late delete stands on B"
    );
    assert_converged(&[&vault_a, &vault_b]);
}

/// I3/PD-shaped walk budget: a late delta forked 300 manifests behind
/// the horizon walks the frontier back to its fork point in one
/// round. Fetched ids persist in ONE batched save (plus the round's
/// normal saves), never one full-state save per fetched manifest
/// (the pre-fix shape added a state save per fetch on top of the
/// inherent ~16 KiB sealed-envelope put per fetched manifest).
#[test]
#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
fn frontier_walk_batches_saves_within_budget() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "del.md", b"deleted by the late writer\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let bid = |tag: u8, i: u32| {
        let mut b = [0u8; 16];
        b[0] = tag;
        b[1] = (i >> 8) as u8;
        b[2] = i as u8;
        b
    };
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let mut files = st["snapshot"].as_object().unwrap().clone();
    let mut prev = d1.clone();
    for i in 1..=300u32 {
        let fname = format!("f{}.md", i % 10);
        let entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            bid(0xB1, i),
            format!("file {i}\n").as_bytes(),
            1000 + u64::from(i),
        );
        files.insert(fname.clone(), serde_json::from_str(&entry).unwrap());
        let body = format!(
            r#"{{"v":2,"parents":["{prev}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{fname}":{entry}}},"deletes":[]}}"#,
            NOW + i64::from(i)
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            bid(0xB2, i),
            &body,
            2000 + u64::from(i),
        );
        prev = BlobId::from_bytes(bid(0xB2, i)).to_string();
        if i % 100 == 0 {
            let snap_body = format!(
                r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{prev}"],"files":{},"roster":{roster}}}"#,
                NOW + 500 + i64::from(i),
                serde_json::Value::Object(files.clone())
            );
            put_snapshot(
                &h,
                &ea.session().identity,
                &key,
                epoch,
                vault_id,
                bid(0xB3, i / 100),
                &snap_body,
                3000 + u64::from(i),
            );
            prev = BlobId::from_bytes(bid(0xB3, i / 100)).to_string();
        }
    }
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    assert!(
        manifest_ids_of(&state_b, &vault_id).len() < 50,
        "B pruned behind the newest snapshot: {}",
        manifest_ids_of(&state_b, &vault_id).len()
    );
    let late_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        bid(0xB1, 900),
        b"late file\n",
        4000,
    );
    let late_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"late300.md":{late_entry}}},"deletes":["del.md"]}}"#,
        NOW + 600
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        bid(0xB2, 900),
        &late_body,
        4001,
    );
    state_b.reset_counters();
    let gets0 = h.blob_gets();
    tick(&h, 5_000);
    let report = round(&mut eb);
    let walk_puts = state_b.total_puts();
    let walk_bytes = state_b.total_bytes();
    let walk_gets = h.blob_gets() - gets0;
    eprintln!("PD walk: puts={walk_puts} bytes={walk_bytes} gets={walk_gets}");
    assert!(report.conflicts.is_empty(), "walk round clean: {report:?}");
    assert!(
        walk_puts <= 400,
        "walk persists batched, not per manifest (puts={walk_puts})"
    );
    assert!(
        walk_bytes <= 6 * 1024 * 1024,
        "walk writes bounded (bytes={walk_bytes}; sealed envelope puts are ~16 KiB per fetched manifest inherent, per-fetch state saves are gone)"
    );
    assert!(
        walk_gets <= 750,
        "walk GETs within spec bound (gets={walk_gets})"
    );
    assert_eq!(read_text(&vault_b, "late300.md"), "late file\n");
    assert!(read(&vault_b, "del.md").is_none(), "late delete stands");
    tick(&h, 5_000);
    round(&mut ea);
    assert_converged(&[&vault_a, &vault_b]);
}

/// Budget leg for the stalled-prune window (spec-check section 3):
/// the FC2 graph shape at reference size — base snapshot, two forked
/// snapshots, their merge, then 99 deltas (the stall lasts until the
/// next snapshot after the merge). n9 measures one snapshot + 99
/// deltas at 2,036 KiB; this leg states the stalled bound.
#[test]
#[allow(clippy::too_many_lines)]
fn n9_stalled_fork_fold_memory_budget() {
    use delu_sync::graph::{GraphManifest, fold};
    use delu_sync::manifest::{DeltaManifest, ManifestEntry, SnapshotManifest};
    use std::collections::BTreeMap;
    let _g = serial();
    let entry = |i: usize| ManifestEntry {
        b: vec![format!("{i:026}")],
        sz: 8_000,
        h: format!("{i:064x}"),
        n: std::collections::BTreeSet::new(),
        extra: serde_json::Map::new(),
    };
    let path = |i: usize| format!("Notes/Folder {}/note-{:04}.md", i % 20, i);
    let mut base = BTreeMap::new();
    for i in 0..2_000usize {
        base.insert(path(i), entry(i));
    }
    let gid = |n: usize| format!("{n:026}");
    let mut graph: BTreeMap<String, GraphManifest> = BTreeMap::new();
    let snap0 = SnapshotManifest {
        v: 2,
        key_epoch: 1,
        at: 0,
        device: "d".into(),
        device_name: "Laptop".into(),
        parents: vec![],
        parent_hashes: BTreeMap::new(),
        files: base.clone(),
        roster: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    graph.insert(gid(0), GraphManifest::from_snapshot(snap0));
    let d1 = DeltaManifest {
        v: 2,
        parents: vec![gid(0)],
        parent_hashes: BTreeMap::new(),
        key_epoch: 1,
        at: 1,
        device: "d".into(),
        device_name: "Laptop".into(),
        upserts: BTreeMap::from([(path(0), entry(9_000))]),
        deletes: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    graph.insert(gid(1), GraphManifest::from_delta(d1));
    let mut s1_files = base.clone();
    s1_files.insert(path(0), entry(9_000));
    s1_files.insert("Notes/s1.md".to_string(), entry(9_001));
    let s1 = SnapshotManifest {
        v: 2,
        key_epoch: 1,
        at: 2,
        device: "d".into(),
        device_name: "Laptop".into(),
        parents: vec![gid(1)],
        parent_hashes: BTreeMap::new(),
        files: s1_files,
        roster: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    graph.insert(gid(1001), GraphManifest::from_snapshot(s1));
    let mut s2_files = base.clone();
    s2_files.insert(path(0), entry(9_000));
    s2_files.remove(&path(1));
    let s2 = SnapshotManifest {
        v: 2,
        key_epoch: 1,
        at: 3,
        device: "d".into(),
        device_name: "Laptop".into(),
        parents: vec![gid(1)],
        parent_hashes: BTreeMap::new(),
        files: s2_files,
        roster: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    graph.insert(gid(1002), GraphManifest::from_snapshot(s2));
    let merge = DeltaManifest {
        v: 2,
        parents: vec![gid(1001), gid(1002)],
        parent_hashes: BTreeMap::new(),
        key_epoch: 1,
        at: 4,
        device: "d".into(),
        device_name: "Laptop".into(),
        upserts: BTreeMap::new(),
        deletes: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    graph.insert(gid(1003), GraphManifest::from_delta(merge));
    for n in 0..99usize {
        let idn = 1004 + n;
        let delta = DeltaManifest {
            v: 2,
            parents: vec![gid(idn - 1)],
            parent_hashes: BTreeMap::new(),
            key_epoch: 1,
            at: i64::try_from(idn).unwrap_or(0),
            device: "d".into(),
            device_name: "Laptop".into(),
            upserts: BTreeMap::from([(path(n + 2), entry(10_000 + n))]),
            deletes: vec![],
            left_out: delu_sync::manifest::LeftOut::new(),
            extra: serde_json::Map::new(),
        };
        graph.insert(gid(idn), GraphManifest::from_delta(delta));
    }
    let (folded, peak) = {
        let _profiler = dhat::Profiler::builder().testing().build();
        let folded = fold(&graph).unwrap();
        let peak = dhat::HeapStats::get().max_bytes;
        (folded, peak)
    };
    eprintln!("N9-stalled fold peak extra heap = {} KiB", peak / 1024);
    assert_eq!(folded.heads.len(), 1);
    assert!(
        !folded.files.contains_key(&path(1)),
        "stalled merge lost the one-sided delete of {}",
        path(1)
    );
    assert!(
        folded.files.contains_key("Notes/s1.md"),
        "stalled merge lost s1.md"
    );
    assert!(
        peak <= 8 * 1024 * 1024,
        "stalled-fork fold peak <= 8 MiB (got {} KiB)",
        peak / 1024
    );
}

/// C1 joiner budget (probe PB shape): a fresh device's first round
/// over a 1,200-manifest history. The pre-fix prune built one
/// reachable set per stored node (O(n²) heap and time: probe PB
/// measured 8,546 KiB / 1.64 s at n=300, 22,708 KiB / 5.53 s at
/// n=600, 68,417 KiB / 18.78 s at n=1200, debug build), so a joiner
/// could never finish joining. Post-fix the prune is O(snapshots x
/// n); the joiner round still decodes the whole history (linear
/// ~19 KiB/manifest retained, bounded at 24 MiB below), and its
/// time stays superlinear in manifest count until window-loading
/// (FM5 follow-up) lands.
#[test]
fn joiner_first_round_over_1200_manifests_within_memory_budget() {
    let _g = serial();
    let h = Harness::with_limits(big_limits());
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let mut rng_a = LcgRandom::new(11);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let vault_a = MemoryVault::new();
    seed(&vault_a, "a.md", b"a v0\n");
    let n: usize = std::env::var("JOINER_N")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(1200);
    {
        let mut ea = eng(
            &h,
            &secrets_a,
            &vault_a,
            &state_a,
            &mut rng_a,
            RecordingHistory::default(),
            "Laptop",
            created.session,
        );
        for i in 0..n {
            seed(&vault_a, "a.md", format!("a v{}\n", i + 1).as_bytes());
            tick(&h, 2_000);
            must_round(&mut ea, "grow history");
        }
    }
    let mut rng_approver = LcgRandom::new(55);
    let secrets_c = MemorySecretStore::new();
    let mut rng_c = LcgRandom::new(77);
    let mut session_a = {
        let mut c = h.client(&secrets_a, &mut rng_approver, "Laptop");
        futures::executor::block_on(c.load_session(vault_id))
            .expect("reload")
            .expect("session stored")
    };
    let session_c = pair_device(
        &h,
        &secrets_a,
        &secrets_c,
        &mut rng_approver,
        &mut rng_c,
        &mut session_a,
        "Tablet",
    );
    let state_c = ProbeStore::default();
    let vault_c = MemoryVault::new();
    let mut ec = eng(
        &h,
        &secrets_c,
        &vault_c,
        &state_c,
        &mut rng_c,
        RecordingHistory::default(),
        "Tablet",
        session_c,
    );
    tick(&h, 5_000);
    let peak = {
        let _profiler = dhat::Profiler::builder().testing().build();
        let report = must_round(&mut ec, "joiner first round");
        assert!(report.conflicts.is_empty(), "{report:?}");
        dhat::HeapStats::get().max_bytes
    };
    eprintln!("C1 joiner peak heap = {} KiB", peak / 1024);
    // Linear retention: ~19 KiB per manifest (decoded graph + sealed
    // store + dhat overhead) — the pre-fix O(n²) reachable-set map
    // measured 68 MiB at n=1200 (probe PB); window-loading would cut
    // the linear term but is separate FM5 work. 24 MiB at 1,200
    // manifests is within the CONSTITUTION idle envelope (< 150 MB
    // at 5k notes) while the old code's quadratic term was not.
    assert!(
        peak <= 24 * 1024 * 1024,
        "joiner first round over 1200 manifests linear (got {} KiB)",
        peak / 1024
    );
    assert_eq!(read_text(&vault_c, "a.md"), format!("a v{n}\n"));
    assert_converged(&[&vault_a, &vault_c]);
}

/// I3 cap leg: a frontier walk needing more than the per-round cap
/// (512 fetches) falls back to the gap refold (repull from since=0)
/// and still converges IN that round, with progress kept — the next
/// round is idle (no re-walk). Discriminator: the cap path repulls,
/// so the round's pulled count is the whole feed (>512 rows), where
/// an uncapped walk pulls only the late delta's few rows.
#[test]
#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
fn frontier_walk_cap_falls_back_to_refold_and_converges() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "del.md", b"deleted by the late writer\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let bid = |tag: u8, i: u32| {
        let mut b = [0u8; 16];
        b[0] = tag;
        b[1] = (i >> 8) as u8;
        b[2] = i as u8;
        b
    };
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let roster = st["roster"].to_string();
    let mut files = st["snapshot"].as_object().unwrap().clone();
    let mut prev = d1.clone();
    for i in 1..=600u32 {
        let fname = format!("f{}.md", i % 10);
        let entry = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            bid(0xC1, i),
            format!("file {i}\n").as_bytes(),
            1000 + u64::from(i),
        );
        files.insert(fname.clone(), serde_json::from_str(&entry).unwrap());
        let body = format!(
            r#"{{"v":2,"parents":["{prev}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{fname}":{entry}}},"deletes":[]}}"#,
            NOW + i64::from(i)
        );
        put_manifest(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            bid(0xC2, i),
            &body,
            2000 + u64::from(i),
        );
        prev = BlobId::from_bytes(bid(0xC2, i)).to_string();
        if i % 100 == 0 {
            let snap_body = format!(
                r#"{{"v":2,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{prev}"],"files":{},"roster":{roster}}}"#,
                NOW + 500 + i64::from(i),
                serde_json::Value::Object(files.clone())
            );
            put_snapshot(
                &h,
                &ea.session().identity,
                &key,
                epoch,
                vault_id,
                bid(0xC3, i / 100),
                &snap_body,
                3000 + u64::from(i),
            );
            prev = BlobId::from_bytes(bid(0xC3, i / 100)).to_string();
        }
    }
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    assert!(
        manifest_ids_of(&state_b, &vault_id).len() < 50,
        "B pruned behind the newest snapshot: {}",
        manifest_ids_of(&state_b, &vault_id).len()
    );
    let late_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        bid(0xC1, 900),
        b"late file\n",
        4000,
    );
    let late_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"late600.md":{late_entry}}},"deletes":["del.md"]}}"#,
        NOW + 600
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        bid(0xC2, 900),
        &late_body,
        4001,
    );
    tick(&h, 5_000);
    let report = round(&mut eb);
    assert!(
        report.pulled > 512,
        "cap path repulled the feed this round (pulled={})",
        report.pulled
    );
    assert!(report.conflicts.is_empty(), "cap round clean: {report:?}");
    assert_eq!(read_text(&vault_b, "late600.md"), "late file\n");
    assert!(read(&vault_b, "del.md").is_none(), "late delete stands");
    // Progress kept: the next round does not re-walk (0 blob GETs).
    let gets0 = h.blob_gets();
    tick(&h, 5_000);
    let idle = round(&mut eb);
    assert!(idle.conflicts.is_empty(), "{idle:?}");
    assert_eq!(
        h.blob_gets(),
        gets0,
        "idle round after cap makes no refetch GETs"
    );
    tick(&h, 5_000);
    round(&mut ea);
    assert_converged(&[&vault_a, &vault_b]);
}

/// H1 (review): two observer devices with different names fold the same two
/// heads and must land on identical bytes. The fold names `acc` by the device
/// of the head it came from, never by the folder's own device name.
#[test]
#[allow(clippy::too_many_lines)]
fn h1_observers_fold_same_heads_to_same_bytes() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let _ = &session_b;
    let _ = &state_b;
    let (secrets_c, secrets_0) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_c, state_0) = (ProbeStore::default(), ProbeStore::default());
    let mut rng_c = LcgRandom::new(33);
    let mut rng_0 = LcgRandom::new(44);
    let session_c = pair_device(
        &h,
        &secrets_a,
        &secrets_c,
        &mut rng_a,
        &mut rng_c,
        &mut created.session,
        "C-device",
    );
    let session_0 = pair_device(
        &h,
        &secrets_a,
        &secrets_0,
        &mut rng_a,
        &mut rng_0,
        &mut created.session,
        "0-device",
    );
    let vault_a = MemoryVault::new();
    seed(&vault_a, "keep.md", b"keep\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let main_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [221; 16],
        b"main edit\n",
        7,
    );
    let late_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [222; 16],
        b"late edit\n",
        8,
    );
    let main_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"A-device","upserts":{{"keep.md":{main_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [231; 16],
        &main_body,
        9,
    );
    let late_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"B-device","upserts":{{"keep.md":{late_entry}}},"deletes":[]}}"#,
        NOW + 2
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [232; 16],
        &late_body,
        10,
    );
    tick(&h, 5_000);
    let vault_c = MemoryVault::new();
    let vault_0 = MemoryVault::new();
    let mut ec = eng(
        &h,
        &secrets_c,
        &vault_c,
        &state_c,
        &mut rng_c,
        RecordingHistory::default(),
        "C-device",
        session_c,
    );
    let mut e0 = eng(
        &h,
        &secrets_0,
        &vault_0,
        &state_0,
        &mut rng_0,
        RecordingHistory::default(),
        "0-device",
        session_0,
    );
    round(&mut ec);
    round(&mut e0);
    let text_c = read_text(&vault_c, "keep.md");
    assert_eq!(read_text(&vault_0, "keep.md"), text_c, "observers converge");
    let found = delu_sync::find_clashes(&text_c);
    assert_eq!(found.len(), 1, "{text_c}");
    assert_eq!(found[0].first, "main edit");
    assert_eq!(found[0].second, "late edit");
}

/// Step 7 fold form: one head carries no device name (legacy manifest). Both
/// observers must still fold to identical bytes (head-id fallback naming).
#[test]
#[allow(clippy::too_many_lines)]
fn h1_unknown_head_name_observers_converge() {
    let _g = serial();
    two_devices!(
        h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
    );
    let _ = &session_b;
    let _ = &state_b;
    let (secrets_c, secrets_0) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_c, state_0) = (ProbeStore::default(), ProbeStore::default());
    let mut rng_c = LcgRandom::new(55);
    let mut rng_0 = LcgRandom::new(66);
    let session_c = pair_device(
        &h,
        &secrets_a,
        &secrets_c,
        &mut rng_a,
        &mut rng_c,
        &mut created.session,
        "C-device",
    );
    let session_0 = pair_device(
        &h,
        &secrets_a,
        &secrets_0,
        &mut rng_a,
        &mut rng_0,
        &mut created.session,
        "0-device",
    );
    let vault_a = MemoryVault::new();
    seed(&vault_a, "keep.md", b"keep\n");
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let d1 = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let main_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [221; 16],
        b"main edit\n",
        7,
    );
    let late_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [222; 16],
        b"late edit\n",
        8,
    );
    let main_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"","upserts":{{"keep.md":{main_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [231; 16],
        &main_body,
        9,
    );
    let late_body = format!(
        r#"{{"v":2,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"B-device","upserts":{{"keep.md":{late_entry}}},"deletes":[]}}"#,
        NOW + 2
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [232; 16],
        &late_body,
        10,
    );
    tick(&h, 5_000);
    let vault_c = MemoryVault::new();
    let vault_0 = MemoryVault::new();
    let mut ec = eng(
        &h,
        &secrets_c,
        &vault_c,
        &state_c,
        &mut rng_c,
        RecordingHistory::default(),
        "C-device",
        session_c,
    );
    let mut e0 = eng(
        &h,
        &secrets_0,
        &vault_0,
        &state_0,
        &mut rng_0,
        RecordingHistory::default(),
        "0-device",
        session_0,
    );
    round(&mut ec);
    round(&mut e0);
    let text_c = read_text(&vault_c, "keep.md");
    assert_eq!(read_text(&vault_0, "keep.md"), text_c, "observers converge");
    assert_eq!(delu_sync::find_clashes(&text_c).len(), 1, "{text_c}");
}
