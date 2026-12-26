//! Slice 4 root-cause invariants (§7.4 round transaction revision): every
//! scenario from REVIEW-slice4 (probe) and its re-review (reprobe) turned
//! into assertions about the invariant the fix round must hold. Tests that
//! fail on the engine at 6785d5fa carry `#[ignore = "slice4-rc: <RC>"]` so
//! the branch stays green.
//! Heap budgets are measured with dhat in testing mode (the
//! delu-annot/delu-graph pattern: no unsafe needed, the crate keeps its
//! forbid). All tests serialise on one lock: a dhat profiler counts
//! process-wide allocations, which is only meaningful when no sibling
//! test allocates concurrently.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use delu_crypt::{
    BlobId, Kind, VaultId, canonical_request, content_hash, nonce_text, sign_request,
};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, MemorySecretStore,
    MemorySyncStateStore, MemoryVault, PortError, PortFuture, RandomSource, SyncStateStore, Vault,
    VaultPath,
};
use delu_sync::client::{Client, ClientConfig, DeviceIdentity, RemovedDevice, VaultSession};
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

// dhat testing-mode profiler for the memory-budget tests (dev-dependency
// only; nothing here reaches a normal build).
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
    fn after_remove(&mut self, path: &str, old_bytes: &[u8]) {
        self.calls.lock().unwrap().push((
            "after_remove".into(),
            path.to_string(),
            old_bytes.to_vec(),
        ));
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
    gets: AtomicUsize,
}

impl ProbeStore {
    fn arm_fail_at(&self, n: usize) {
        self.fail_at.store(n, Ordering::SeqCst);
    }
    fn reset_counters(&self) {
        self.puts.store(0, Ordering::SeqCst);
        self.bytes.store(0, Ordering::SeqCst);
        self.gets.store(0, Ordering::SeqCst);
    }
    fn total_puts(&self) -> usize {
        self.puts.load(Ordering::SeqCst)
    }
    fn total_bytes(&self) -> usize {
        self.bytes.load(Ordering::SeqCst)
    }
    fn total_gets(&self) -> usize {
        self.gets.load(Ordering::SeqCst)
    }
}

impl SyncStateStore for ProbeStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        Box::pin(async move {
            let out = self.inner.get(key).await?;
            self.gets.fetch_add(1, Ordering::SeqCst);
            Ok(out)
        })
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

/// A vault whose `a.md` reads return typed content while armed,
/// simulating a change landing after the scan recorded its hash:
/// the apply-time hash check then refuses before the history hook
/// runs (RM7 reworked for FI1's §7.6 order).
struct TypedAfterScanVault {
    inner: MemoryVault,
    armed: Arc<AtomicBool>,
}

impl Vault for TypedAfterScanVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.inner.list(prefix)
    }
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        Box::pin(async move {
            if path.as_str() == "a.md" && self.armed.load(Ordering::SeqCst) {
                return Ok(b"typing during round\n".to_vec());
            }
            self.inner.read(path).await
        })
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
        self.inner.write_if_unchanged(path, expected_hash, bytes)
    }
    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.remove_if_unchanged(path, expected_hash)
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

/// A vault that deletes `x.md` on the second armed read and reports
/// `NotFound`: a file removed between the scan and a later read (FM10).
struct VanishVault {
    inner: MemoryVault,
    armed: Arc<AtomicBool>,
    reads_x: AtomicUsize,
}

impl Vault for VanishVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.inner.list(prefix)
    }
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        Box::pin(async move {
            if path.as_str() == "x.md" && self.armed.load(Ordering::SeqCst) {
                let n = self.reads_x.fetch_add(1, Ordering::SeqCst);
                if n >= 1 {
                    let _ = self.inner.remove(path).await;
                    return Err(PortError::NotFound(path.as_str().to_string()));
                }
            }
            self.inner.read(path).await
        })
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
        self.inner.write_if_unchanged(path, expected_hash, bytes)
    }
    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.remove_if_unchanged(path, expected_hash)
    }
}

/// A vault wrapper counting reads, optionally reporting clock mtimes
/// and refusing named paths/budgeted conditional writes (FI2/FI5/FM12).
struct CountingVault {
    inner: MemoryVault,
    reads: AtomicUsize,
    read_bytes: AtomicUsize,
    mtimes: Mutex<std::collections::HashMap<String, i64>>,
    clock: Option<Arc<Mutex<i64>>>,
    cond_writes_allowed: AtomicUsize,
    refuse: Mutex<Option<String>>,
}

impl CountingVault {
    fn new(clock: Option<Arc<Mutex<i64>>>) -> Self {
        Self {
            inner: MemoryVault::new(),
            reads: AtomicUsize::new(0),
            read_bytes: AtomicUsize::new(0),
            mtimes: Mutex::new(std::collections::HashMap::new()),
            clock,
            cond_writes_allowed: AtomicUsize::new(usize::MAX),
            refuse: Mutex::new(None),
        }
    }
    fn stamp(&self, path: &str) {
        if let Some(clock) = &self.clock {
            let t = *clock.lock().unwrap();
            self.mtimes.lock().unwrap().insert(path.to_string(), t);
        }
    }
    fn seed(&self, path: &str, bytes: &[u8]) {
        seed(&self.inner, path, bytes);
        self.stamp(path);
    }
    fn take(&self) -> (usize, usize) {
        (
            self.reads.swap(0, Ordering::SeqCst),
            self.read_bytes.swap(0, Ordering::SeqCst),
        )
    }
}

impl Vault for CountingVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        self.inner.list(prefix)
    }
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        Box::pin(async move {
            let bytes = self.inner.read(path).await?;
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.read_bytes.fetch_add(bytes.len(), Ordering::SeqCst);
            Ok(bytes)
        })
    }
    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            self.inner.write(path, bytes).await?;
            self.stamp(path.as_str());
            Ok(())
        })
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
        Box::pin(async move {
            let mut meta = self.inner.stat(path).await?;
            if self.clock.is_some() {
                meta.modified_ms = self
                    .mtimes
                    .lock()
                    .unwrap()
                    .get(path.as_str())
                    .copied()
                    .unwrap_or(0);
            }
            Ok(meta)
        })
    }
    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            if self.refuse.lock().unwrap().as_deref() == Some(path.as_str()) {
                return Err(PortError::Io(
                    "the file system refuses this file name".into(),
                ));
            }
            let left = self.cond_writes_allowed.load(Ordering::SeqCst);
            if left == 0 {
                return Err(PortError::Io("simulated full disk".into()));
            }
            if left != usize::MAX {
                self.cond_writes_allowed.store(left - 1, Ordering::SeqCst);
            }
            self.inner
                .write_if_unchanged(path, expected_hash, bytes)
                .await?;
            self.stamp(path.as_str());
            Ok(())
        })
    }
    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>> {
        self.inner.remove_if_unchanged(path, expected_hash)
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

fn clash_count(text: &str) -> usize {
    delu_sync::find_clashes(text).len()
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

/// Raw-signed removal (device revocation for FM7). Its key record is junk:
/// only the server's refusal of the removed device is looked at.
fn raw_remove(
    h: &Harness,
    identity: &DeviceIdentity,
    vault_id: VaultId,
    fingerprint: &str,
    now: i64,
) {
    // The server holds the root a removal names before it takes the removal.
    let root = BlobId::from_bytes([0xee; 16]);
    let mut sealed = vec![1, Kind::RootManifest.byte(), 0, 2];
    sealed.extend_from_slice(&[7; 60]);
    raw_put(h, identity, vault_id, root, &sealed, now);
    let path = format!("/v1/vaults/{vault_id}/epochs");
    let body = format!(
        r#"{{"epoch":2,"root":"{root}","remove":["{fingerprint}"],"record":"{}","keep":["{}"],"after":{}}}"#,
        b64(&[1; 40]),
        delu_crypt::device_fingerprint_text(&identity.ed_pub()),
        u64::MAX,
    )
    .into_bytes();
    let nonce = [9u8; 16];
    let fp = delu_crypt::device_fingerprint_text(&identity.ed_pub());
    let canonical = canonical_request("POST", ORIGIN, &path, &body, now, &nonce, &fp).unwrap();
    let signature = sign_request(&identity.signing, &canonical);
    let request = HttpRequest::new(HttpMethod::Post, format!("{ORIGIN}{path}"))
        .header("X-Delu-Device", fp)
        .header("X-Delu-Timestamp", now.to_string())
        .header("X-Delu-Nonce", nonce_text(&nonce))
        .header("X-Delu-Signature", b64(&signature))
        .body(body);
    let resp = futures::executor::block_on(h.http.send(request)).expect("send");
    assert!(resp.is_success(), "raw remove status {}", resp.status);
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
    let base: u64 = futures::executor::block_on(store.get(&format!("journal/{vault_id}/base")))
        .unwrap()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    let mut intents: Vec<serde_json::Value> = Vec::new();
    for seq in base..counter {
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

/// P1 (C1): a manifest PUT failure, then more editing before the retry.
/// Invariant: the resent manifest commits as pushed at round start; later
/// edits publish in their own manifest; nothing reverts or vanishes.
/// `entry`, as a writer sends it for the note `store`'s device has at `path`.
fn of_note(entry: &str, store: &dyn SyncStateStore, vault: VaultId, path: &str) -> String {
    let saved = futures::executor::block_on(store.get(&format!("state/{vault}")))
        .expect("state reads")
        .expect("state saved");
    let saved: serde_json::Value = serde_json::from_slice(&saved).expect("state parses");
    let id = &saved["snapshot"][path]["n"];
    assert!(id.is_array(), "no id for {path}");
    entry.replacen('{', &format!(r#"{{"n":{id},"#), 1)
}

#[test]
fn p1_resent_manifest_then_more_edits_no_loss() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let hist = RecordingHistory::default();
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        hist.clone(),
        "Laptop",
        created.session,
    );
    round(&mut ea);
    seed(&vault_a, "a.md", b"hello\n");
    h.arm_manifest_failure();
    assert!(
        try_round(&mut ea).is_err(),
        "manifest PUT failure aborts the round"
    );
    seed(&vault_a, "a.md", b"hello\nand an hour more of typing\n");
    seed(&vault_a, "b.md", b"a brand new note\n");
    for _ in 0..3 {
        let r = round(&mut ea);
        assert!(r.conflicts.is_empty(), "no conflict after resend: {r:?}");
    }
    assert_eq!(
        read_text(&vault_a, "a.md"),
        "hello\nand an hour more of typing\n"
    );
    assert_eq!(read_text(&vault_a, "b.md"), "a brand new note\n");
    assert_eq!(copy_paths(&vault_a), [] as [String; 0]);
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    assert_eq!(
        st["snapshot"]["a.md"]["h"],
        content_hash(b"hello\nand an hour more of typing\n").to_string()
    );
}

/// P1b (C1, spec-check change 1 stricter form): after a failed push the
/// person edits the same line again. Invariant: no self-conflict — the
/// resent text becomes the base before planning, so the newer local text
/// is a plain local change, not a foreign version.
#[test]
fn p1b_resend_then_same_line_edit_no_self_conflict() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"first draft of the line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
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
    round(&mut ea);
    seed(&vault_a, "a.md", b"second draft of the line\n");
    h.arm_manifest_failure();
    assert!(try_round(&mut ea).is_err());
    seed(&vault_a, "a.md", b"third draft of the line\n");
    for _ in 0..2 {
        let r = round(&mut ea);
        assert!(r.conflicts.is_empty(), "no self-conflict: {r:?}");
        assert!(!has_self_conflict(&read_text(&vault_a, "a.md")));
    }
    assert_eq!(read_text(&vault_a, "a.md"), "third draft of the line\n");
    assert_eq!(copy_paths(&vault_a), [] as [String; 0]);
}

/// P2 (C2): typing during the round. Invariant: the skipped path keeps its
/// previous base, is excluded from the publish, and merges next round;
/// the remote paragraph is never pushed over.
#[test]
fn p2_typing_during_round_skipped_path_merges_next_round() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_b = MemoryVault::new();
    let armed = Arc::new(AtomicBool::new(false));
    let vault_a = TypingVault {
        inner: MemoryVault::new(),
        armed: armed.clone(),
    };
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a.inner, "a.md", b"v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_b, "a.md", b"v1\nphone wrote this paragraph\n");
    round(&mut eb);
    armed.store(true, Ordering::SeqCst);
    let typing_report = round(&mut ea);
    assert!(
        typing_report.skipped_dirty.iter().any(|p| p == "a.md"),
        "typed path skipped: {typing_report:?}"
    );
    assert!(
        typing_report.published.is_none(),
        "skipped path not published over: {typing_report:?}"
    );
    round(&mut ea);
    round(&mut eb);
    for (name, v) in [("A", &vault_a.inner), ("B", &vault_b)] {
        let text = read_text(v, "a.md");
        assert!(
            text.contains("phone wrote this paragraph"),
            "{name} keeps phone text: {text:?}"
        );
        assert!(
            text.contains("typing during round"),
            "{name} keeps typed text: {text:?}"
        );
    }
}

/// Spec-check change 3: a skipped path, then an unrelated remote change in
/// the next round. Invariant: the unrelated change applies normally and
/// the skipped path still merges (its remote entry survived in the graph,
/// not rebuilt from the retained base).
#[test]
fn skipped_path_then_unrelated_remote_change() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_b = MemoryVault::new();
    let armed = Arc::new(AtomicBool::new(false));
    let vault_a = TypingVault {
        inner: MemoryVault::new(),
        armed: armed.clone(),
    };
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a.inner, "a.md", b"v1\n");
    seed(&vault_a.inner, "other.md", b"other v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_b, "a.md", b"v1\nphone paragraph\n");
    round(&mut eb);
    armed.store(true, Ordering::SeqCst);
    round(&mut ea);
    seed(&vault_b, "other.md", b"other v2 from phone\n");
    round(&mut eb);
    round(&mut ea);
    round(&mut eb);
    assert_eq!(
        read_text(&vault_a.inner, "other.md"),
        "other v2 from phone\n"
    );
    let text_a = read_text(&vault_a.inner, "a.md");
    assert!(
        text_a.contains("phone paragraph") && text_a.contains("typing during round"),
        "skipped path merged: {text_a:?}"
    );
    assert_converged(&[&vault_a.inner, &vault_b]);
}

/// P3 extended (RC1): sync must keep working for rounds after the first
/// snapshot, on two devices, with edits after the snapshot propagating.
#[test]
#[allow(clippy::too_many_lines)]
fn p3_sync_continues_after_first_snapshot_on_two_devices() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "keep.md", b"keep\n");
    seed(
        &vault_a,
        "gone.md",
        b"to be deleted in the snapshot round\n",
    );
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let mut created = created;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    let delta_count = |h: &Harness| {
        let g = h.server.lock().unwrap();
        let (c, _) = g.store.changes(&vault_id, 0, 100_000);
        c.iter().filter(|c| c.kind == 2).count()
    };
    let mut i = 0;
    while delta_count(&h) < 100 && i <= 130 {
        seed(
            &vault_a,
            "a.md",
            format!("line one\nedit {i}\nline three\n").as_bytes(),
        );
        tick(&h, 5_000);
        let r = try_round(&mut ea).unwrap_or_else(|e| panic!("edit round {i} failed: {e}"));
        assert!(r.conflicts.is_empty(), "edit round {i} conflicted: {r:?}");
        i += 1;
    }
    assert!(delta_count(&h) >= 100, "reached the snapshot trigger");
    seed(
        &vault_a,
        "a.md",
        b"line one\nthe snapshot round edit\nline three\n",
    );
    rm(&vault_a, "gone.md");
    tick(&h, 5_000);
    let snap_report = round(&mut ea);
    assert!(snap_report.published.is_some(), "snapshot round published");
    for n in 0..4 {
        tick(&h, 5_000);
        if n == 2 {
            seed(&vault_a, "keep.md", b"keep, edited after the snapshot\n");
        }
        let r =
            try_round(&mut ea).unwrap_or_else(|e| panic!("round +{n} after snapshot failed: {e}"));
        assert!(
            r.conflicts.is_empty(),
            "post-snapshot round {n} conflicted: {r:?}"
        );
        assert!(read(&vault_a, "gone.md").is_none(), "gone.md stays deleted");
        assert!(!has_self_conflict(&read_text(&vault_a, "a.md")));
    }
    round(&mut eb);
    round(&mut eb);
    assert_eq!(
        read_text(&vault_b, "keep.md"),
        "keep, edited after the snapshot\n"
    );
    assert!(read(&vault_b, "gone.md").is_none());
    assert_converged(&[&vault_a, &vault_b]);
}

#[allow(clippy::too_many_arguments)]
fn p4_fork(tag: &str, del_id: [u8; 16], expect_survives: bool) {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "f.md", b"original\n");
    seed(&vault_a, "other.md", b"other\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
    let hist = RecordingHistory::default();
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        hist.clone(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let parent = r.head.expect("head").to_string();
    seed(&vault_a, "f.md", b"original\nA's important edit\n");
    let r = round(&mut ea);
    let h1 = r.head.expect("h1").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let del = BlobId::from_bytes(del_id).to_string();
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{}},"deletes":["f.md"]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        del_id,
        &body,
        3,
    );
    // Edit-beats-delete is told about exactly once, at the merge round.
    let merge_report = round(&mut ea);
    assert!(
        !merge_report.conflicts.is_empty(),
        "p4{tag} merge told about edit-vs-delete: {merge_report:?}"
    );
    seed(&vault_a, "other.md", b"other, edited\n");
    round(&mut ea);
    let third = round(&mut ea);
    assert!(
        third.conflicts.is_empty(),
        "p4{tag} no repeat conflict: {third:?}"
    );
    if expect_survives {
        assert_eq!(
            read_text(&vault_a, "f.md"),
            "original\nA's important edit\n",
            "p4{tag} edit survives on A"
        );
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
    if expect_survives {
        assert_eq!(
            read_text(&vault_b, "f.md"),
            "original\nA's important edit\n",
            "p4{tag} edit survives on B"
        );
    }
    let _ = (h1, del);
}

/// P4a (I1 remainder): the deleting head sorts first.
#[test]
fn p4a_fork_edit_vs_delete_delete_head_first() {
    let _g = serial();
    p4_fork("a", [0; 16], true);
}

/// P4b: the deleting head sorts last. Passes today; pins the other order.
#[test]
fn p4b_fork_edit_vs_delete_delete_head_last() {
    let _g = serial();
    p4_fork("b", [255; 16], true);
}

/// P5 (I6/RM1): a key-holder manifest names never-synced paths, including a
/// `.git` segment below the root. Invariant: none are ever written.
#[test]
fn p5_never_synced_paths_never_written() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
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
    let parent = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [43; 16],
        b"[core]\n\tsshCommand = planted\n",
        3,
    );
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{".git/config":{entry},"sub/.git/config":{entry},".delu/library/settings.json":{entry},".delu/library/.lock":{entry},"ok.md":{entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [44; 16],
        &body,
        4,
    );
    round(&mut ea);
    round(&mut ea);
    let files = ls(&vault_a);
    for banned in [
        ".git/config",
        "sub/.git/config",
        ".delu/library/settings.json",
        ".delu/library/.lock",
    ] {
        assert!(
            !files.iter().any(|f| f == banned),
            "{banned} never written; files={files:?}"
        );
    }
    assert_eq!(
        read_text(&vault_a, "ok.md"),
        "[core]\n\tsshCommand = planted\n"
    );
}

/// P6 (I3): clash applied, manifest PUT fails, retry. Invariant: one
/// clash pair and no copies, ever.
#[test]
fn p6_clash_then_failed_manifest_put_stays_single() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_a, "a.md", b"from laptop\n");
    seed(&vault_b, "a.md", b"from phone\n");
    round(&mut ea);
    h.arm_manifest_failure();
    assert!(try_round(&mut eb).is_err());
    round(&mut eb);
    round(&mut eb);
    assert_eq!(
        copy_paths(&vault_b).len(),
        0,
        "no copies for text on B: {:?}",
        ls(&vault_b)
    );
    assert_eq!(clash_count(&read_text(&vault_b, "a.md")), 1);
    round(&mut ea);
    assert_eq!(read_text(&vault_a, "a.md"), read_text(&vault_b, "a.md"));
    assert_eq!(copy_paths(&vault_a).len(), 0);
}

/// P6b (RI2): conflict applied, then the push fails at a data PUT.
/// Invariant: the retry does not repeat the conflict (the merged result
/// was committed as the base at the pull commit).
#[test]
fn p6b_clash_then_failed_data_put_stays_single() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_a, "a.md", b"from laptop\n");
    seed(&vault_b, "a.md", b"from phone\n");
    round(&mut ea);
    h.arm_data_put_failure(1);
    assert!(try_round(&mut eb).is_err());
    round(&mut eb);
    round(&mut eb);
    assert_eq!(
        copy_paths(&vault_b).len(),
        0,
        "no copies for text on B after retry: {:?}",
        ls(&vault_b)
    );
    assert_eq!(
        clash_count(&read_text(&vault_b, "a.md")),
        1,
        "one clash after retry"
    );
    let text = read_text(&vault_b, "a.md");
    assert!(text.contains("from laptop") && text.contains("from phone"));
    round(&mut ea);
    assert_eq!(read_text(&vault_a, "a.md"), text);
}

/// P7 (I4 stopped form): a stopped round stores no unpushed base text.
#[test]
fn p7_stopped_round_base_text_hashes_to_entry() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"shared base text\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [99; 16],
        r#"{"v":99,"parents":[],"key_epoch":1,"at":1,"device":"x","device_name":"x","upserts":{},"deletes":[]}"#,
        3,
    );
    seed(
        &vault_b,
        "a.md",
        b"shared base text\nphone paragraph, never pushed\n",
    );
    let r = round(&mut eb);
    assert!(r.stopped_unknown_version && r.published.is_none());
    let st = state_json(&state_b, &format!("state/{vault_id}"));
    let base_text = base_text_of(&state_b, &vault_id, "a.md");
    assert_eq!(
        content_hash(&base_text).to_string(),
        st["snapshot"]["a.md"]["h"].as_str().unwrap(),
        "stored base text hashes to its base entry"
    );
    assert_ne!(
        base_text,
        b"shared base text\nphone paragraph, never pushed\n"
    );
}

/// P9 (M4): an entry with an absurd `sz` costs one path, never the round,
/// and never panics.
#[test]
fn p9_bad_sz_skips_one_path_not_the_round() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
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
    let parent = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [43; 16],
        b"x\n",
        3,
    );
    let big = entry.replace(r#""sz":2"#, r#""sz":18446744073709551615"#);
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{"big.md":{big},"fine.md":{entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [44; 16],
        &body,
        4,
    );
    round(&mut ea);
    let report = round(&mut ea);
    assert_eq!(read_text(&vault_a, "fine.md"), "x\n");
    assert!(read(&vault_a, "big.md").is_none(), "bad-sz path skipped");
    assert!(
        report
            .skip_reasons
            .iter()
            .any(|r| r.path == "big.md" && r.reason == delu_sync::engine::SkipReason::BadEntry),
        "bad-sz skip carries the BadEntry reason: {report:?}"
    );
}

/// N1 (RC4 + RI5 anchor part): the history hook receives the current
/// on-disk bytes for an overwrite and a delete of files this device did
/// not touch (stat-skipped files).
#[test]
fn n1_history_hook_receives_current_bytes_on_unchanged_files() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"alpha, the text the phone holds\n");
    seed(&vault_a, "d.md", b"a note the laptop will delete\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    let hist_b = RecordingHistory::default();
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        hist_b.clone(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    tick(&h, 10_000);
    round(&mut eb);
    seed(&vault_a, "a.md", b"alpha, rewritten on the laptop\n");
    rm(&vault_a, "d.md");
    tick(&h, 10_000);
    round(&mut ea);
    tick(&h, 10_000);
    round(&mut eb);
    assert_eq!(
        hist_b.for_path("overwrite", "a.md"),
        vec![b"alpha, the text the phone holds\n".to_vec()],
        "overwrite hook got the current bytes"
    );
    assert_eq!(
        hist_b.for_path("remove", "d.md"),
        vec![b"a note the laptop will delete\n".to_vec()],
        "delete hook got the current bytes"
    );
    assert_eq!(
        read_text(&vault_b, "a.md"),
        "alpha, rewritten on the laptop\n"
    );
    assert!(read(&vault_b, "d.md").is_none());
}

/// N2 (RC2): a data PUT fails after one file uploaded; another device then
/// edits that file. Invariant: the unpushed text never becomes the merge
/// base; both paragraphs survive on both devices.
#[test]
fn n2_failed_data_put_never_stores_unpushed_base_text() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"one\n\ntwo\n\nthree\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(
        &vault_a,
        "a.md",
        b"one\n\nLAPTOP PARAGRAPH, never pushed\n\ntwo\n\nthree\n",
    );
    seed(&vault_a, "z.md", b"a second changed file\n");
    h.arm_data_put_failure(2);
    assert!(try_round(&mut ea).is_err());
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let base_text = base_text_of(&state_a, &vault_id, "a.md");
    assert_eq!(
        content_hash(&base_text).to_string(),
        st["snapshot"]["a.md"]["h"].as_str().unwrap(),
        "base text hashes to base entry after failed push"
    );
    seed(
        &vault_b,
        "a.md",
        b"one\n\ntwo\n\nthree\n\nPHONE PARAGRAPH\n",
    );
    round(&mut eb);
    let retry = round(&mut ea);
    assert!(
        retry.conflicts.is_empty(),
        "disjoint paragraphs merge clean: {retry:?}"
    );
    round(&mut eb);
    for (name, v) in [("A", &vault_a), ("B", &vault_b)] {
        let t = read_text(v, "a.md");
        assert!(
            t.contains("LAPTOP PARAGRAPH"),
            "{name} keeps laptop paragraph: {t:?}"
        );
        assert!(
            t.contains("PHONE PARAGRAPH"),
            "{name} keeps phone paragraph: {t:?}"
        );
    }
}

/// N3 (RC3): killed between a file write and its state commit; the other
/// device edits the file again. Invariant: the stale intent is dropped
/// (or committed only against the same remote entry) and never honoured
/// against a newer remote entry.
#[test]
fn n3_stale_apply_intent_never_honoured_against_new_remote() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let state_a = ProbeStore::default();
    let state_b = ProbeStore::default();
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "p.md", b"line one\n\nline two\n\nline three\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(
        &vault_a,
        "p.md",
        b"line one, FIRST laptop edit\n\nline two\n\nline three\n",
    );
    round(&mut ea);
    state_b.fail_next_state_put.store(true, Ordering::SeqCst);
    assert!(
        try_round(&mut eb).is_err(),
        "kill at the state save aborts the round"
    );
    round(&mut eb);
    let intents = journal_intents_of(&state_b, &vault_id);
    assert_eq!(
        intents.len(),
        0,
        "no intent survives a round that needed no plan for the path: {intents:?}"
    );
    seed(
        &vault_a,
        "p.md",
        b"line one, FIRST laptop edit\n\nline two\n\nline three, SECOND laptop edit\n",
    );
    round(&mut ea);
    round(&mut eb);
    round(&mut ea);
    let text_b = read_text(&vault_b, "p.md");
    assert!(
        text_b.contains("FIRST laptop edit") && text_b.contains("SECOND laptop edit"),
        "B holds both edits: {text_b:?}"
    );
    assert_eq!(read_text(&vault_a, "p.md"), text_b);
    assert!(
        copy_paths(&vault_b).is_empty(),
        "disjoint edits merged clean"
    );
}

/// N4 (RI1): identical files before the first sync enter the base.
/// Invariant: a path equal on both sides gets the remote entry as its
/// base even though the planner emits no plan for it.
#[test]
fn n4_identical_files_enter_base_before_edit() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"the same note on both devices\n");
    seed(&vault_b, "a.md", b"the same note on both devices\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    let st = state_json(&state_b, &format!("state/{vault_id}"));
    assert_eq!(
        st["snapshot"]["a.md"]["h"],
        content_hash(b"the same note on both devices\n").to_string(),
        "equal path entered B's base on the first round"
    );
    seed(
        &vault_b,
        "a.md",
        b"the same note on both devices\n\nand a new paragraph from the phone\n",
    );
    let r = round(&mut eb);
    assert!(r.conflicts.is_empty(), "no self-conflict after join: {r:?}");
    assert_eq!(copy_paths(&vault_b), [] as [String; 0]);
    round(&mut ea);
    assert_eq!(
        read_text(&vault_a, "a.md"),
        "the same note on both devices\n\nand a new paragraph from the phone\n"
    );
    assert_eq!(copy_paths(&vault_a), [] as [String; 0]);
}

#[allow(clippy::too_many_lines)]
fn n5_head_conflict(tag: &str, foreign_id: [u8; 16]) {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "f.md", b"shared line\n");
    seed(&vault_a, "img.bin", &[0u8, 159, 146, 150]);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
    let hist = RecordingHistory::default();
    let mut ea = eng(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        hist.clone(),
        "Laptop",
        created.session,
    );
    let r = round(&mut ea);
    let parent = r.head.expect("head").to_string();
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
    seed(&vault_a, "f.md", b"laptop version of the line\n");
    seed(&vault_a, "img.bin", &[1u8, 255, 254, 1]);
    round(&mut ea);
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let e_f = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [43; 16],
        b"tablet version of the line\n",
        3,
    );
    let e_i = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [45; 16],
        &[2u8, 255, 253, 2],
        5,
    );
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"f.md":{e_f},"img.bin":{e_i}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        foreign_id,
        &body,
        4,
    );
    round(&mut ea);
    round(&mut ea);
    round(&mut ea);
    round(&mut eb);
    let laptop_bin = vec![1u8, 255, 254, 1];
    let tablet_bin = vec![2u8, 255, 253, 2];
    for (name, v) in [("A", &vault_a), ("B", &vault_b)] {
        let mut contents: Vec<Vec<u8>> = ls(v)
            .iter()
            .map(|p| read(v, p).unwrap_or_default())
            .collect();
        assert!(
            contents.iter().any(|c| c == &laptop_bin),
            "n5{tag} {name} still holds the laptop binary somewhere: {:?}",
            ls(v)
        );
        assert!(
            contents.iter().any(|c| c == &tablet_bin),
            "n5{tag} {name} still holds the tablet binary somewhere"
        );
        let joined: Vec<u8> = contents.drain(..).flatten().collect();
        let joined = String::from_utf8_lossy(&joined).to_string();
        assert!(
            joined.contains("laptop version of the line"),
            "n5{tag} {name} holds laptop note version"
        );
        assert!(
            joined.contains("tablet version of the line"),
            "n5{tag} {name} holds tablet note version"
        );
    }
    assert_eq!(
        read(&vault_a, "img.bin"),
        read(&vault_b, "img.bin"),
        "n5{tag} img.bin converged"
    );
}

/// N5a (I1 remainder): head-conflict copies from the other head survive.
#[test]
fn n5a_head_conflict_copies_survive_foreign_first() {
    let _g = serial();
    n5_head_conflict("a", [0; 16]);
}

/// N5b: same, other head order.
#[test]
fn n5b_head_conflict_copies_survive_foreign_last() {
    let _g = serial();
    n5_head_conflict("b", [255; 16]);
}

/// N6 (RM2): an unknown data version on one path stops the push in the
/// same round, while the rest of the pull commits.
#[test]
fn n6_unknown_data_version_stops_push_same_round() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    seed(&vault_a, "v.md", b"versioned\n");
    let r = round(&mut ea);
    let head = r.head.expect("head").to_string();
    let st = state_json(&state_a, &format!("state/{vault_id}"));
    let good: BlobId = st["snapshot"]["v.md"]["b"][0]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let mut sealed99 = h.stored_blob(&vault_id, &good);
    sealed99[0] = 99;
    let bad = BlobId::from_bytes([42; 16]);
    raw_put(&h, &ea.session().identity, vault_id, bad, &sealed99, NOW);
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let body = format!(
        r#"{{"v":2,"parents":["{head}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"v.md":{{"b":["{bad}"],"sz":{},"h":{}}}}},"deletes":[]}}"#,
        NOW, st["snapshot"]["v.md"]["sz"], st["snapshot"]["v.md"]["h"]
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [44; 16],
        &body,
        4,
    );
    seed(&vault_b, "local.md", b"the phone's own new note\n");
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
    let manifests_before = h.manifest_count(&vault_id);
    // B has not synced v.md yet; sync the base state first via a round that
    // stops at the unknown version is the round under test. (B's session
    // predates v.md; the pull reaches the bad manifest.)
    let report = round(&mut eb);
    assert!(
        report.stopped_unknown_version,
        "unknown version reported: {report:?}"
    );
    assert!(
        report.published.is_none(),
        "nothing published while stopped: {report:?}"
    );
    assert_eq!(
        h.manifest_count(&vault_id),
        manifests_before,
        "no manifest added by the stopped round"
    );
    assert_eq!(
        read_text(&vault_b, "local.md"),
        "the phone's own new note\n",
        "local file untouched"
    );
}

/// N7 (RI3): a first pull larger than the per-minute GET limit makes
/// progress every round and completes in a bounded number of rounds.
#[test]
fn n7_first_pull_over_get_limit_makes_progress() {
    let _g = serial();
    let limits = Limits {
        get_blob_per_min: 30,
        put_per_min: 100_000,
        ..Limits::default()
    };
    let h = Harness::with_limits(limits);
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    for i in 0..40 {
        seed(
            &vault_a,
            &format!("note-{i:02}.md"),
            format!("note {i}\n").as_bytes(),
        );
    }
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    let mut prev = 0usize;
    let mut done_at = None;
    for n in 0..8 {
        tick(&h, 61_000);
        let _ = try_round(&mut eb);
        let count = ls(&vault_b).len();
        assert!(
            count >= prev,
            "round {n}: pull progress monotonic ({prev} -> {count})"
        );
        if n == 0 {
            assert!(
                count > 0,
                "first rate-limited round still applied files (got {count})"
            );
        }
        prev = count;
        if count == 40 {
            done_at = Some(n);
            break;
        }
    }
    assert!(
        done_at.is_some(),
        "first pull completed within 8 rounds (files={prev})"
    );
    for i in 0..40 {
        assert_eq!(
            read_text(&vault_b, &format!("note-{i:02}.md")),
            format!("note {i}\n")
        );
    }
}

/// N8 (RI4): state-store write budget for a first push, a first pull, and
/// an idle round. Budget at 500 notes: first sync <= 2 MB of state writes
/// in each direction, growth 250 -> 500 notes sub-quadratic (<= 3x), and
/// an idle round writes (almost) nothing. Reference-library (2,000-note)
/// numbers are this budget scaled x4; see the root-cause doc.
#[test]
#[allow(clippy::too_many_lines)]
fn n8_state_write_budget_first_sync_and_idle() {
    let _g = serial();
    let mut measured = Vec::new();
    for count in [250usize, 500] {
        let limits = Limits {
            get_blob_per_min: 1_000_000,
            put_per_min: 1_000_000,
            changes_per_min: 1_000_000,
            ..Limits::default()
        };
        let h = Harness::with_limits(limits);
        let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
        let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
        let vault_a = MemoryVault::new();
        let vault_b = CountingVault::new(None);
        let mut rng_a = LcgRandom::new(11);
        let mut rng_b = LcgRandom::new(22);
        for i in 0..count {
            seed(
                &vault_a,
                &format!("Notes/note-{i:04}.md"),
                format!("note {i}\n").as_bytes(),
            );
        }
        let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
        let mut created = create_sync(&mut client_a);
        let session_b = pair_device(
            &h,
            &secrets_a,
            &secrets_b,
            &mut rng_a,
            &mut rng_b,
            &mut created.session,
            "Phone",
        );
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
        state_a.reset_counters();
        round(&mut ea);
        let push_bytes = state_a.total_bytes();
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
        state_b.reset_counters();
        round(&mut eb);
        let pull_bytes = state_b.total_bytes();
        // Settle round (racy pulled files may rehash once), then the
        // measured idle round (FI2): no vault reads, constant gets.
        tick(&h, 10_000);
        round(&mut eb);
        state_b.reset_counters();
        let _ = vault_b.take();
        tick(&h, 10_000);
        round(&mut eb);
        let idle_bytes = state_b.total_bytes();
        let idle_puts = state_b.total_puts();
        let idle_gets = state_b.total_gets();
        let (idle_reads, idle_read_bytes) = vault_b.take();
        eprintln!(
            "N8 {count} notes: first push {push_bytes} B, first pull {pull_bytes} B, idle {idle_bytes} B in {idle_puts} puts, {idle_reads} vault reads ({idle_read_bytes} B), {idle_gets} store gets"
        );
        assert_eq!(
            idle_reads, 0,
            "idle round reads no vault files (got {idle_reads})"
        );
        assert!(
            idle_gets <= 16,
            "idle round store gets are constant (got {idle_gets})"
        );
        assert!(
            idle_puts <= 2 || count == 250,
            "idle round performs at most the unchanged-save puts (got {idle_puts})"
        );
        measured.push((count, push_bytes, pull_bytes, idle_bytes));
    }
    let (c1, push1, pull1, _) = measured[0];
    let (c2, push2, pull2, idle2) = measured[1];
    assert_eq!((c1, c2), (250, 500));
    assert!(
        push2 <= 2_000_000,
        "first push state writes at 500 notes <= 2 MB (got {push2})"
    );
    assert!(
        pull2 <= 2_000_000,
        "first pull state writes at 500 notes <= 2 MB (got {pull2})"
    );
    assert!(
        push2 <= push1 * 3,
        "first push grows sub-quadratically ({push1} -> {push2})"
    );
    assert!(
        pull2 <= pull1 * 3,
        "first pull grows sub-quadratically ({pull1} -> {pull2})"
    );
    assert!(
        idle2 <= 1024,
        "idle round writes almost nothing (got {idle2} B)"
    );
}

/// N9 (RI4 fold part): folding a 2,000-file snapshot plus 99 one-file
/// deltas (the reference library shape) peaks within budget: one running
/// map per chain/head/ancestor, not one map per manifest.
#[test]
fn n9_fold_memory_budget_at_reference_size() {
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
    let mut files = BTreeMap::new();
    for i in 0..2000usize {
        let folder = i % 20;
        files.insert(format!("Notes/Folder {folder}/note-{i:04}.md"), entry(i));
    }
    let mut graph: BTreeMap<String, GraphManifest> = BTreeMap::new();
    let snap = SnapshotManifest {
        v: 2,
        key_epoch: 1,
        at: 0,
        device: "d".into(),
        device_name: "Laptop".into(),
        parents: vec![],
        parent_hashes: BTreeMap::new(),
        files,
        roster: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    graph.insert(format!("{:026}", 0), GraphManifest::from_snapshot(snap));
    for n in 1..100usize {
        let parent_n = n - 1;
        let at = i64::try_from(n).unwrap_or(0);
        let delta = DeltaManifest {
            v: 2,
            parents: vec![format!("{parent_n:026}")],
            parent_hashes: BTreeMap::new(),
            key_epoch: 1,
            at,
            device: "d".into(),
            device_name: "Laptop".into(),
            upserts: BTreeMap::from([(format!("Notes/Folder 0/note-{n:04}.md"), entry(5000 + n))]),
            deletes: vec![],
            left_out: delu_sync::manifest::LeftOut::new(),
            extra: serde_json::Map::new(),
        };
        graph.insert(format!("{n:026}"), GraphManifest::from_delta(delta));
    }
    let (folded, peak) = {
        let _profiler = dhat::Profiler::builder().testing().build();
        let folded = fold(&graph).unwrap();
        let peak = dhat::HeapStats::get().max_bytes;
        (folded, peak)
    };
    eprintln!("N9 fold peak extra heap = {} KiB", peak / 1024);
    assert_eq!(folded.heads.len(), 1);
    assert!(
        folded.files.len() >= 2000,
        "snapshot files survive the fold (got {})",
        folded.files.len()
    );
    assert!(
        peak <= 8 * 1024 * 1024,
        "fold peak <= 8 MiB at reference size (got {} KiB)",
        peak / 1024
    );
}

/// Shared setup for the N10 pair: two paired devices, A holding 100 binary
/// files of 200 KiB (~20 MiB), nothing synced yet.
struct BinaryVault {
    h: Harness,
    secrets_a: MemorySecretStore,
    secrets_b: MemorySecretStore,
    state_a: ProbeStore,
    state_b: ProbeStore,
    vault_a: MemoryVault,
    vault_b: MemoryVault,
    rng_a: LcgRandom,
    rng_b: LcgRandom,
    session_a: VaultSession,
    session_b: VaultSession,
}

impl BinaryVault {
    fn fresh() -> Self {
        let limits = Limits {
            get_blob_per_min: 1_000_000,
            put_per_min: 1_000_000,
            changes_per_min: 1_000_000,
            ..Limits::default()
        };
        let h = Harness::with_limits(limits);
        let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
        let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
        let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
        let mut rng_a = LcgRandom::new(11);
        let mut rng_b = LcgRandom::new(22);
        for i in 0..100usize {
            let mut body = vec![0u8; 200 * 1024];
            for (n, b) in body.iter_mut().enumerate() {
                *b = u8::try_from((n * 31 + i * 7) % 251).unwrap_or(0);
            }
            seed(&vault_a, &format!("assets/img-{i:03}.bin"), &body);
        }
        let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
        let mut created = create_sync(&mut client_a);
        let session_b = pair_device(
            &h,
            &secrets_a,
            &secrets_b,
            &mut rng_a,
            &mut rng_b,
            &mut created.session,
            "Phone",
        );
        Self {
            h,
            secrets_a,
            secrets_b,
            state_a,
            state_b,
            vault_a,
            vault_b,
            rng_a,
            rng_b,
            session_a: created.session,
            session_b,
        }
    }
}

/// N10 push (RI4): a first push of ~20 MiB peaks within budget (the vault
/// must not be held whole, let alone twice).
#[test]
fn n10_first_push_memory_budget() {
    let _g = serial();
    let mut s = BinaryVault::fresh();
    let mut ea = eng(
        &s.h,
        &s.secrets_a,
        &s.vault_a,
        &s.state_a,
        &mut s.rng_a,
        RecordingHistory::default(),
        "Laptop",
        s.session_a,
    );
    let peak = {
        let _profiler = dhat::Profiler::builder().testing().build();
        round(&mut ea);
        dhat::HeapStats::get().max_bytes
    };
    eprintln!("N10 first push peak extra = {} MiB", peak / 1_048_576);
    assert!(
        peak <= 32 * 1024 * 1024,
        "first push peak <= 32 MiB for a 20 MiB vault (got {} MiB)",
        peak / 1_048_576
    );
}

/// N10 pull (RI4): a first pull of ~20 MiB peaks within budget, and no
/// base copies are retained for binary files (only `.md` merges read a
/// base text).
#[test]
fn n10_first_pull_memory_budget_and_no_binary_base_copies() {
    let _g = serial();
    let mut s = BinaryVault::fresh();
    {
        let mut ea = eng(
            &s.h,
            &s.secrets_a,
            &s.vault_a,
            &s.state_a,
            &mut s.rng_a,
            RecordingHistory::default(),
            "Laptop",
            s.session_a,
        );
        round(&mut ea);
    }
    let mut eb = eng(
        &s.h,
        &s.secrets_b,
        &s.vault_b,
        &s.state_b,
        &mut s.rng_b,
        RecordingHistory::default(),
        "Phone",
        s.session_b,
    );
    let peak = {
        let _profiler = dhat::Profiler::builder().testing().build();
        round(&mut eb);
        dhat::HeapStats::get().max_bytes
    };
    eprintln!("N10 first pull peak extra = {} MiB", peak / 1_048_576);
    let vault_id = eb.session().vault_id;
    let mut base_bytes = 0usize;
    for i in 0..100usize {
        base_bytes += base_text_of(&s.state_b, &vault_id, &format!("assets/img-{i:03}.bin")).len();
    }
    eprintln!(
        "N10 binary base copies on B = {} MiB",
        base_bytes / 1_048_576
    );
    assert!(
        peak <= 32 * 1024 * 1024,
        "first pull peak <= 32 MiB for a 20 MiB vault (got {} MiB)",
        peak / 1_048_576
    );
    assert_eq!(base_bytes, 0, "no base copies retained for binary files");
    assert_converged(&[&s.vault_a, &s.vault_b]);
}

/// RM3 + spec-check change 4: two devices merge the same fork
/// independently (skewed clocks), producing two merge heads with the same
/// parent set. Invariant: settled devices publish nothing on idle rounds;
/// empty merges are not traded forever, and both versions survive.
#[test]
#[allow(clippy::too_many_lines)]
fn rm3_two_devices_merge_same_fork_no_empty_merge_trade() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "f.md", b"shared line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    let r0 = round(&mut ea);
    let parent = r0.head.expect("head").to_string();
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
    seed(&vault_a, "f.md", b"laptop version of the line\n");
    let ra = round(&mut ea);
    let h_a = ra.head.expect("hA").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let e_f = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [43; 16],
        b"phone version of the line\n",
        3,
    );
    // The same note there: its entry carries the id it was shared with.
    let e_f = of_note(&e_f, &state_a, vault_id, "f.md");
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{"f.md":{e_f}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [44; 16],
        &body,
        4,
    );
    let _ = h_a;
    // A merges the fork; its merge-manifest PUT fails, so the fork is
    // still presented whole to B. B merges it independently (clock skewed
    // by hours) and publishes its own merge manifest.
    h.arm_manifest_failure();
    assert!(try_round(&mut ea).is_err(), "A merge publish fails once");
    tick(&h, 3_600_000);
    let rb = round(&mut eb);
    assert!(rb.published.is_some(), "B published its independent merge");
    tick(&h, 7_200_000);
    // A's retry resends its merge manifest — exactly one new manifest.
    // After that the heads' snapshots are equal and neither device has
    // anything to publish, so no empty merge may be published (RM3: the
    // settled-check in the engine can never be true today).
    let count_before = h.manifest_count(&vault_id);
    round(&mut ea);
    assert_eq!(
        h.manifest_count(&vault_id),
        count_before + 1,
        "resend adds its own manifest only, no empty merge on top"
    );
    for _ in 0..2 {
        let ra = round(&mut ea);
        let rb = round(&mut eb);
        assert!(
            ra.published.is_none() && rb.published.is_none(),
            "settled devices publish nothing: A={ra:?} B={rb:?}"
        );
    }
    assert_eq!(
        h.manifest_count(&vault_id),
        count_before + 1,
        "no further manifests traded"
    );
    assert_eq!(
        read_text(&vault_a, "f.md"),
        read_text(&vault_b, "f.md"),
        "merged text identical on both devices"
    );
    let text = read_text(&vault_a, "f.md");
    assert!(
        text.contains("laptop version") && text.contains("phone version"),
        "both versions in merged note: {text:?}"
    );
}

/// RM4: the ceremony helper must not publish snapshots after creation.
/// Invariant (§7.4, RC8): the creation snapshot is the only ceremony
/// snapshot — `Client::publish_roster_snapshot` no longer exists, so no
/// ceremony call can publish a partial map at all. B's first engine
/// round after pairing pulls the full folded map and publishes
/// nothing; both files survive on both devices.
#[test]
fn rm4_roster_snapshot_ceremony_cannot_publish_partial_map() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let vault_a = MemoryVault::new();
    let vault_b = MemoryVault::new();
    let state_b = ProbeStore::default();
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"a\n");
    seed(&vault_a, "b.md", b"b\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
    let state_a = ProbeStore::default();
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
    round(&mut ea);
    let before = h.manifest_count(&vault_id);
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
    let report_b = round(&mut eb);
    assert!(
        report_b.published.is_none(),
        "B's first round publishes no partial snapshot: {report_b:?}"
    );
    assert_eq!(
        h.manifest_count(&vault_id),
        before,
        "nothing published on B's first round"
    );
    assert_eq!(read_text(&vault_b, "a.md"), "a\n");
    assert_eq!(read_text(&vault_b, "b.md"), "b\n");
    assert_eq!(read_text(&vault_a, "a.md"), "a\n");
    assert_eq!(read_text(&vault_a, "b.md"), "b\n");
}

/// RM5: entry bytes are checked against `sz` as they stream in and the
/// chunk count is capped before fetching. Invariant: a lying entry costs
/// its path only, with bounded fetches, and no allocation sized from `sz`.
#[test]
#[allow(clippy::too_many_lines)]
fn rm5_chunk_list_checked_against_sz_as_it_streams() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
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
    let parent = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let id_of = |n: u32| {
        let mut id = [0u8; 16];
        id[12..16].copy_from_slice(&n.to_le_bytes());
        id
    };
    // many.md: 50 chunks of "x\n" but sz=2.
    let mut many_blobs = Vec::new();
    for i in 0..50u32 {
        let blob = BlobId::from_bytes(id_of(1000 + i));
        many_blobs.push(format!("\"{blob}\""));
        let _ = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            id_of(1000 + i),
            b"x\n",
            3 + u64::from(i),
        );
    }
    let many_entry = format!(
        r#"{{"b":[{}],"sz":2,"h":"{}"}}"#,
        many_blobs.join(","),
        content_hash(b"x\n")
    );
    let ok_entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [43; 16],
        b"ok\n",
        9,
    );
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{"many.md":{many_entry},"ok.md":{ok_entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [44; 16],
        &body,
        4,
    );
    let gets_before = h.blob_gets();
    round(&mut ea);
    let gets = h.blob_gets() - gets_before;
    eprintln!("RM5 many.md round blob GETs = {gets}");
    assert!(
        gets <= 3,
        "fetching stops once the running length passes sz (GETs={gets})"
    );
    assert!(read(&vault_a, "many.md").is_none(), "lying entry skipped");
    assert_eq!(read_text(&vault_a, "ok.md"), "ok\n");
    // capped.md: 1030 one-byte chunks, sz honest. The chunk cap (1024)
    // refuses the entry before fetching all of it.
    let mut capped_blobs = Vec::new();
    for i in 0..1030u32 {
        // Setup only: advance the fake clock so the 1,030 setup PUTs do
        // not trip the server's per-minute PUT limit (assertions below
        // are unchanged and measure only the engine round).
        if i > 0 && i % 50 == 0 {
            tick(&h, 61_000);
        }
        let blob = BlobId::from_bytes(id_of(5000 + i));
        capped_blobs.push(format!("\"{blob}\""));
        let _ = put_data(
            &h,
            &ea.session().identity,
            &key,
            epoch,
            vault_id,
            id_of(5000 + i),
            b"x",
            3 + u64::from(i),
        );
    }
    let capped_entry = format!(
        r#"{{"b":[{}],"sz":1030,"h":"{}"}}"#,
        capped_blobs.join(","),
        content_hash(&vec![b'x'; 1030])
    );
    let m1 = BlobId::from_bytes([44; 16]).to_string();
    let body2 = format!(
        r#"{{"v":2,"parents":["{m1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{"capped.md":{capped_entry}}},"deletes":[]}}"#,
        NOW + 2
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [45; 16],
        &body2,
        4,
    );
    let gets_before = h.blob_gets();
    round(&mut ea);
    let gets = h.blob_gets() - gets_before;
    eprintln!("RM5 capped.md round blob GETs = {gets}");
    assert!(gets <= 1026, "chunk-count cap bounds fetches (GETs={gets})");
    assert!(
        read(&vault_a, "capped.md").is_none(),
        "over-cap entry skipped"
    );
}

/// RM6: a resend the server refuses blocks the push, not the pull.
/// Invariant: the round still pulls and applies the remote edit
/// (pull-committed), publishes nothing, and the pending manifest is not
/// lost.
#[test]
fn rm6_failed_resend_still_pulls() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"one\n\ntwo\n\nthree\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_a, "a.md", b"one\n\nLAPTOP PARA\n\ntwo\n\nthree\n");
    h.arm_manifest_failure();
    assert!(
        try_round(&mut ea).is_err(),
        "first publish fails, manifest pending"
    );
    seed(&vault_b, "a.md", b"one\n\ntwo\n\nthree\n\nPHONE PARA\n");
    round(&mut eb);
    h.arm_manifest_failure();
    let report = try_round(&mut ea).expect("a refused resend must not block the pull");
    assert!(
        report.published.is_none(),
        "push blocked while resend refused: {report:?}"
    );
    let text_a = read_text(&vault_a, "a.md");
    assert!(
        text_a.contains("LAPTOP PARA") && text_a.contains("PHONE PARA"),
        "pull applied B's edit alongside A's pending text: {text_a:?}"
    );
    // Recovery: the next clean round publishes and both devices converge.
    round(&mut ea);
    round(&mut eb);
    assert_eq!(read_text(&vault_b, "a.md"), read_text(&vault_a, "a.md"));
}

/// FI4/X5: a refused resend lets the pull commit a remote change; a
/// later successful resend applies only its own delta to the current
/// base — no false conflict over a plain edit of the synced version.
#[test]
fn x5_resend_commit_after_intervening_pull_commit() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"one\n\ntwo\n\nthree\n");
    seed(&vault_a, "x.md", b"x line, version 1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_a, "a.md", b"one\n\nLAPTOP PARA\n\ntwo\n\nthree\n");
    h.arm_manifest_failure();
    assert!(
        try_round(&mut ea).is_err(),
        "first publish fails, manifest pending"
    );
    seed(&vault_b, "x.md", b"x line, version 2 from the phone\n");
    round(&mut eb);
    h.arm_manifest_failure();
    tick(&h, 5_000);
    let refused = try_round(&mut ea).expect("refused resend still pulls");
    assert!(
        refused.pending_push && refused.published.is_none(),
        "{refused:?}"
    );
    assert_eq!(
        read_text(&vault_a, "x.md"),
        "x line, version 2 from the phone\n"
    );
    seed(
        &vault_a,
        "x.md",
        b"x line, version 2 from the phone, then tweaked on the laptop\n",
    );
    for _ in 0..3 {
        tick(&h, 5_000);
        let report = round(&mut ea);
        assert!(
            report.conflicts.is_empty(),
            "no false conflict after resend commit: {report:?}"
        );
        assert_eq!(
            read_text(&vault_a, "x.md"),
            "x line, version 2 from the phone, then tweaked on the laptop\n"
        );
        assert!(
            copy_paths(&vault_a).is_empty(),
            "no conflict copy: {:?}",
            ls(&vault_a)
        );
        assert!(read_text(&vault_a, "a.md").contains("LAPTOP PARA"));
    }
    tick(&h, 5_000);
    round(&mut eb);
    assert_eq!(
        read_text(&vault_b, "x.md"),
        "x line, version 2 from the phone, then tweaked on the laptop\n"
    );
    assert_eq!(copy_paths(&vault_b).len(), 0);
}

/// An HTTP wrapper that lets a manifest PUT land and loses the reply.
struct LossyHttp<'a> {
    inner: &'a FakeHttp,
    drop_manifest_ack: AtomicBool,
}

impl HttpClient for LossyHttp<'_> {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let is_manifest_put = request.method == HttpMethod::Put
            && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 2 || h.kind_byte == 3);
        Box::pin(async move {
            let response = self.inner.send(request).await?;
            if is_manifest_put && self.drop_manifest_ack.swap(false, Ordering::SeqCst) {
                return Ok(internal_error());
            }
            Ok(response)
        })
    }
}

/// FI4/X6: the manifest PUT lands but the reply is lost; the resend is
/// then refused once. The feed row for our own sealed manifest is the
/// acknowledgement — no self-conflict over the person's second edit.
#[test]
fn x6_lost_ack_then_refused_resend_no_self_conflict() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"line one\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let lossy = LossyHttp {
        inner: &h.http,
        drop_manifest_ack: AtomicBool::new(false),
    };
    let mut ea = SyncEngine::new(
        &lossy,
        &secrets_a,
        &vault_a,
        &state_a,
        &h.clock,
        &mut rng_a,
        RecordingHistory::default(),
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Laptop".into(),
            creation_secret: None,
        },
        created.session,
        false,
    );
    round(&mut ea);
    seed(&vault_a, "a.md", b"line one, first edit\n");
    lossy.drop_manifest_ack.store(true, Ordering::SeqCst);
    tick(&h, 5_000);
    assert!(try_round(&mut ea).is_err(), "publish lands, reply lost");
    seed(&vault_a, "a.md", b"line one, first edit, second edit\n");
    h.arm_manifest_failure();
    tick(&h, 5_000);
    let report = try_round(&mut ea).expect("refused resend still pulls and acks via feed");
    assert!(
        report.pending_push,
        "push blocked while resend refused: {report:?}"
    );
    assert!(
        report.published.is_some(),
        "feed ack commits the resent manifest: {report:?}"
    );
    assert!(
        report.conflicts.is_empty(),
        "no self-conflict over the second edit: {report:?}"
    );
    assert_eq!(
        read_text(&vault_a, "a.md"),
        "line one, first edit, second edit\n"
    );
    assert!(
        copy_paths(&vault_a).is_empty(),
        "no conflict copy: {:?}",
        ls(&vault_a)
    );
    for _ in 0..2 {
        tick(&h, 5_000);
        let report = round(&mut ea);
        assert!(report.conflicts.is_empty(), "{report:?}");
        assert_eq!(
            read_text(&vault_a, "a.md"),
            "line one, first edit, second edit\n"
        );
        assert_eq!(copy_paths(&vault_a).len(), 0);
    }
}

/// FM7: a permanently refused resend (403 after revocation) surfaces
/// as an error instead of `pending_push` forever.
#[test]
fn fm7_permanent_resend_refusal_surfaces() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, _state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
    let _ = session_b;
    let identity_a = ea_identity(&secrets_a, &mut rng_a, vault_id);
    let identity_b = ea_identity(&secrets_b, &mut rng_b, vault_id);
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
    round(&mut ea);
    seed(&vault_a, "a.md", b"a, pending edit\n");
    h.arm_manifest_failure();
    assert!(
        try_round(&mut ea).is_err(),
        "publish fails, manifest pending"
    );
    let fp_a = delu_crypt::device_fingerprint_text(&identity_a.ed_pub());
    raw_remove(&h, &identity_b, vault_id, &fp_a, now(&h));
    assert!(
        try_round(&mut ea).is_err(),
        "403 on resend surfaces instead of pending forever"
    );
}

/// Loads the device identity a session was enrolled with (test helper
/// for FM7's raw revocation).
fn ea_identity(
    secrets: &MemorySecretStore,
    rng: &mut LcgRandom,
    vault_id: VaultId,
) -> DeviceIdentity {
    futures::executor::block_on(DeviceIdentity::load_or_create(secrets, rng, vault_id))
        .expect("identity loads")
}

/// FM2/X12: an unparseable journal record (and a bad counter) are
/// dropped and replanned, never a permanent malformed-state loop.
#[test]
fn x12_unparseable_journal_record_is_dropped() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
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
    round(&mut ea);
    futures::executor::block_on(state_a.put(
        &format!("journal/{vault_id}/log/{:020}", 0),
        b"{\"Intent\":{\"pa",
    ))
    .unwrap();
    futures::executor::block_on(state_a.put(&format!("journal/{vault_id}/seq"), b"1")).unwrap();
    seed(&vault_a, "a.md", b"a, edited after the torn record\n");
    for n in 0..3 {
        tick(&h, 5_000);
        let report = try_round(&mut ea).expect("torn journal record tolerated");
        if n == 0 {
            assert!(
                report.published.is_some(),
                "round still publishes: {report:?}"
            );
        }
    }
    futures::executor::block_on(state_a.put(&format!("journal/{vault_id}/seq"), b"garbage"))
        .unwrap();
    seed(&vault_a, "a.md", b"a, edited after the bad counter\n");
    tick(&h, 5_000);
    let report = try_round(&mut ea).expect("bad journal counter tolerated");
    assert!(report.published.is_some(), "{report:?}");
    assert_eq!(
        read_text(&vault_a, "a.md"),
        "a, edited after the bad counter\n"
    );
}

/// FM9: a state record from a newer build (version > current) is
/// refused, never overwritten by this older build.
#[test]
fn fm9_future_state_version_is_refused() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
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
    round(&mut ea);
    let future = delu_sync::engine::SyncState {
        version: delu_sync::engine::STATE_VERSION + 1,
        ..Default::default()
    };
    let bytes = serde_json::to_vec(&future).unwrap();
    futures::executor::block_on(state_a.put(&format!("state/{vault_id}"), &bytes)).unwrap();
    assert!(try_round(&mut ea).is_err(), "future state version refused");
    let stored = futures::executor::block_on(state_a.get(&format!("state/{vault_id}")))
        .unwrap()
        .expect("state record still present");
    assert_eq!(stored, bytes, "newer build's state left untouched");
}

/// FM2: missing sealed bytes for a pending manifest drop the pending
/// reference and republish fresh instead of failing every round.
#[test]
fn missing_sealed_bytes_drop_pending_and_republish() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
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
    round(&mut ea);
    seed(&vault_a, "a.md", b"a, first edit\n");
    h.arm_manifest_failure();
    assert!(
        try_round(&mut ea).is_err(),
        "publish fails, manifest pending"
    );
    // Lose the sealed bytes (damage below the counter).
    let counter: u64 = futures::executor::block_on(state_a.get(&format!("journal/{vault_id}/seq")))
        .unwrap()
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    for seq in 0..counter {
        let key = format!("journal/{vault_id}/log/{seq:020}");
        let record: serde_json::Value = serde_json::from_slice(
            &futures::executor::block_on(state_a.get(&key))
                .unwrap()
                .unwrap_or_default(),
        )
        .unwrap_or_default();
        if let Some(blob) = record.get("Sealed").and_then(|s| s["blob"].as_str()) {
            futures::executor::block_on(state_a.delete(&format!("sealed/{vault_id}/{blob}")))
                .unwrap();
        }
    }
    seed(&vault_a, "a.md", b"a, first edit, second edit\n");
    for _ in 0..3 {
        tick(&h, 5_000);
        let report = try_round(&mut ea).expect("missing sealed bytes tolerated");
        assert!(report.conflicts.is_empty(), "{report:?}");
    }
    assert_eq!(read_text(&vault_a, "a.md"), "a, first edit, second edit\n");
    assert_eq!(copy_paths(&vault_a).len(), 0);
}

/// FM3: a crash inside compaction must not lose the pending sealed
/// manifest. Phase 0 simulates the crash after live records were
/// re-appended but before the start marker moved; phase 1 after the
/// marker moved but before old keys were deleted. Both recover by
/// resending the sealed manifest.
#[test]
fn fm3_crash_in_compaction_preserves_pending_sealed() {
    let _g = serial();
    for phase in [0u64, 1u64] {
        let h = Harness::new();
        let secrets_a = MemorySecretStore::new();
        let state_a = ProbeStore::default();
        let vault_a = MemoryVault::new();
        let mut rng_a = LcgRandom::new(11);
        seed(&vault_a, "a.md", b"a\n");
        let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
        let created = create_sync(&mut client_a);
        let vault_id = created.session.vault_id;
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
        round(&mut ea);
        seed(&vault_a, "a.md", b"a, pending edit\n");
        h.arm_manifest_failure();
        assert!(
            try_round(&mut ea).is_err(),
            "publish fails, manifest pending"
        );
        // Locate the Sealed record and simulate compaction's append phase.
        let counter: u64 =
            futures::executor::block_on(state_a.get(&format!("journal/{vault_id}/seq")))
                .unwrap()
                .and_then(|b| String::from_utf8(b).ok())
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
        let mut sealed_record: Option<Vec<u8>> = None;
        for seq in 0..counter {
            let key = format!("journal/{vault_id}/log/{seq:020}");
            let bytes = futures::executor::block_on(state_a.get(&key))
                .unwrap()
                .unwrap_or_default();
            let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
            if value.pointer("/record/Sealed").is_some() {
                sealed_record = Some(bytes);
            }
        }
        let sealed_record = sealed_record.expect("sealed record present");
        futures::executor::block_on(state_a.put(
            &format!("journal/{vault_id}/log/{counter:020}"),
            &sealed_record,
        ))
        .unwrap();
        futures::executor::block_on(state_a.put(
            &format!("journal/{vault_id}/seq"),
            (counter + 1).to_string().as_bytes(),
        ))
        .unwrap();
        if phase == 1 {
            // Marker moved past the old range; old keys not yet deleted.
            futures::executor::block_on(state_a.put(
                &format!("journal/{vault_id}/base"),
                counter.to_string().as_bytes(),
            ))
            .unwrap();
        }
        tick(&h, 5_000);
        let report = round(&mut ea);
        assert!(
            report.published.is_some(),
            "phase {phase}: pending sealed manifest survived compaction crash: {report:?}"
        );
        assert!(report.conflicts.is_empty(), "phase {phase}: {report:?}");
        assert_eq!(read_text(&vault_a, "a.md"), "a, pending edit\n");
    }
}

/// RM7 (M1 remainder, FI1 order): the engine hash-checks the current
/// bytes before the history hook, so a change landing between the
/// scan and apply refuses at the check and records no version. (A
/// change between the check and the conditional write may leave one
/// extra version — harmless next to a destroyed unrecorded one.)
#[test]
fn rm7_hook_not_called_when_guard_refuses_write() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_b = MemoryVault::new();
    let armed = Arc::new(AtomicBool::new(false));
    let vault_a = TypedAfterScanVault {
        inner: MemoryVault::new(),
        armed: armed.clone(),
    };
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a.inner, "a.md", b"v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_b, "a.md", b"v1\nphone paragraph\n");
    round(&mut eb);
    armed.store(true, Ordering::SeqCst);
    let report = round(&mut ea);
    assert!(report.skipped_dirty.iter().any(|p| p == "a.md"));
    assert!(
        report
            .skip_reasons
            .iter()
            .any(|r| r.path == "a.md"
                && r.reason == delu_sync::engine::SkipReason::ChangedDuringRound),
        "skip reason is changed-during-round: {report:?}"
    );
    assert!(
        hist_a.for_path("overwrite", "a.md").is_empty(),
        "no version recorded for a refused write: {:?}",
        hist_a.snapshot()
    );
    assert_eq!(
        read_text(&vault_a.inner, "a.md"),
        "v1\n",
        "file untouched by the refused write"
    );
}

/// FM10: a file removed between the scan and a later read skips the
/// path dirty instead of failing the round.
#[test]
fn fm10_vanished_file_skips_path_dirty() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let armed = Arc::new(AtomicBool::new(false));
    let vault_b = VanishVault {
        inner: MemoryVault::new(),
        armed: armed.clone(),
        reads_x: AtomicUsize::new(0),
    };
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "x.md", b"shared\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    // B joins with an identical local x.md: the scan reads it (first
    // armed read), then it vanishes before the equal-paths read.
    seed(&vault_b.inner, "x.md", b"shared\n");
    armed.store(true, Ordering::SeqCst);
    let report = try_round(&mut eb).expect("vanished file skips dirty, round continues");
    assert!(
        report
            .skip_reasons
            .iter()
            .any(|r| r.path == "x.md"
                && r.reason == delu_sync::engine::SkipReason::ChangedDuringRound),
        "x.md skipped dirty with reason: {report:?}"
    );
    assert!(report.published.is_none(), "{report:?}");
}

/// A hook that always refuses (the version store cannot save).
struct RefusingHistory;

impl HistoryHook for RefusingHistory {
    fn before_overwrite(&mut self, _path: &str, _old_bytes: &[u8]) -> Result<(), String> {
        Err("version store is full".into())
    }
    fn before_remove(&mut self, _path: &str, _old_bytes: &[u8]) -> Result<(), String> {
        Err("version store is full".into())
    }
}

/// FI1: a refusing hook runs before the conditional write, so the
/// file bytes are untouched with no undo involved — for both an
/// overwrite and a delete.
#[test]
fn refusing_hook_leaves_files_untouched() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"a v1\n");
    seed(&vault_a, "d.md", b"d v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    let mut eb = SyncEngine::new(
        &h.http,
        &secrets_b,
        &vault_b,
        &state_b,
        &h.clock,
        &mut rng_b,
        RefusingHistory,
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Phone".into(),
            creation_secret: None,
        },
        session_b,
        false,
    );
    let first = futures::executor::block_on(eb.sync_round())
        .expect("first pull writes new files, no hook needed");
    assert!(first.published.is_none());
    seed(&vault_a, "a.md", b"a v2 from the laptop\n");
    rm(&vault_a, "d.md");
    tick(&h, 5_000);
    round(&mut ea);
    tick(&h, 5_000);
    let report = futures::executor::block_on(eb.sync_round())
        .expect("refused hook skips, never errors the round");
    assert_eq!(
        read_text(&vault_b, "a.md"),
        "a v1\n",
        "overwrite refused before any write"
    );
    assert_eq!(
        read_text(&vault_b, "d.md"),
        "d v1\n",
        "delete refused before any write"
    );
    assert!(
        report.skipped_dirty.iter().any(|p| p == "a.md")
            && report.skipped_dirty.iter().any(|p| p == "d.md"),
        "both paths skipped dirty: {report:?}"
    );
    assert!(
        report
            .skip_reasons
            .iter()
            .all(|r| r.reason == delu_sync::engine::SkipReason::HistoryRefused),
        "a refusing hook is named HistoryRefused, not ChangedDuringRound (L2): {report:?}"
    );
    assert!(
        report.published.is_none(),
        "nothing published over the remote: {report:?}"
    );
}

/// R3-B1: `after_remove` fires exactly once when the conditional
/// delete lands, with the bytes `before_remove` saw — it is the
/// landed-remove signal the post-round pass triggers on. (The
/// refused-delete side is covered by
/// `refusing_hook_leaves_files_untouched`: no hook runs there.)
#[test]
fn after_remove_fires_once_when_the_delete_lands() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "d.md", b"d v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    let hist_b = RecordingHistory::default();
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        hist_b.clone(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    assert_eq!(read_text(&vault_b, "d.md"), "d v1\n");
    rm(&vault_a, "d.md");
    tick(&h, 5_000);
    ea.set_allow_mass_delete(true); // deleting the only note is meant here
    round(&mut ea);
    tick(&h, 5_000);
    round(&mut eb);
    assert!(
        !ls(&vault_b).iter().any(|p| p == "d.md"),
        "the delete landed on B"
    );
    assert_eq!(
        hist_b.for_path("remove", "d.md"),
        vec![b"d v1\n".to_vec()],
        "before_remove ran once with the verified bytes"
    );
    assert_eq!(
        hist_b.for_path("after_remove", "d.md"),
        vec![b"d v1\n".to_vec()],
        "after_remove fires once, with the same bytes"
    );
}

/// Spec §4 #12 (D2): an empty local scan over a synced base pauses before
/// applying anything; the override round then proceeds and the deletes sync.
#[test]
fn mass_delete_guard_pauses_and_override_proceeds() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    for i in 0..9 {
        seed(
            &vault_a,
            &format!("n{i}.md"),
            format!("note {i}\n").as_bytes(),
        );
    }
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    assert_eq!(ls(&vault_b).len(), 9);
    // B's vault empties (wiped/unmounted): the round must pause.
    for i in 0..9 {
        rm(&vault_b, &format!("n{i}.md"));
    }
    let err = futures::executor::block_on(eb.sync_round())
        .expect_err("empty scan over a large base pauses");
    assert!(
        matches!(
            err,
            delu_sync::engine::EngineError::MassDeletePaused {
                deletes: 9,
                base: 9
            }
        ),
        "{err:?}"
    );
    assert_eq!(ls(&vault_a).len(), 9, "nothing was applied anywhere");
    // Override: the confirmed mass delete proceeds and syncs.
    eb.set_allow_mass_delete(true);
    round(&mut eb);
    tick(&h, 5_000);
    round(&mut ea);
    assert!(ls(&vault_a).is_empty(), "the deletes landed on A too");
}

/// FI1 kill case: a kill between the history hook and the conditional
/// write records one version (harmless), leaves the file at its old
/// bytes, and the retry converges with exactly one clash and no copies.
#[test]
fn kill_between_hook_and_write_records_version_and_converges() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let vault_b = KillVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    let hist_b = RecordingHistory::default();
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        hist_b.clone(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    seed(&vault_a, "a.md", b"from laptop\n");
    seed(&vault_b.inner, "a.md", b"from phone\n");
    round(&mut ea);
    // The clash note write (after the hook) is the first vault mutation.
    vault_b.arm(1);
    tick(&h, 5_000);
    let killed = try_round(&mut eb).expect("IO kill between hook and write skips dirty (FI5)");
    assert!(
        killed
            .skip_reasons
            .iter()
            .any(|r| r.path == "a.md" && r.reason == delu_sync::engine::SkipReason::UnwritablePath),
        "note write refused as unwritable: {killed:?}"
    );
    vault_b.arm(0);
    assert_eq!(
        hist_b.for_path("overwrite", "a.md"),
        vec![b"from phone\n".to_vec()],
        "hook recorded the exact local bytes before the kill"
    );
    assert_eq!(
        read_text(&vault_b.inner, "a.md"),
        "from phone\n",
        "note write never landed"
    );
    assert_eq!(
        copy_paths(&vault_b.inner).len(),
        0,
        "no copy write landed before the kill"
    );
    for _ in 0..3 {
        tick(&h, 5_000);
        round(&mut eb);
    }
    tick(&h, 5_000);
    round(&mut ea);
    assert_eq!(copy_paths(&vault_b.inner).len(), 0, "no copies after retry");
    assert_eq!(clash_count(&read_text(&vault_b.inner, "a.md")), 1);
    assert_eq!(
        read_text(&vault_a, "a.md"),
        read_text(&vault_b.inner, "a.md")
    );
}

/// FI3 deterministic hook coverage: a clean merged overwrite calls
/// the hook with the exact local (pre-merge) bytes.
#[test]
fn hook_on_merged_overwrite_gets_local_bytes() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"one\n\ntwo\n\nthree\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    let hist_b = RecordingHistory::default();
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        hist_b.clone(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    seed(&vault_a, "a.md", b"ONE laptop\n\ntwo\n\nthree\n");
    round(&mut ea);
    seed(&vault_b, "a.md", b"one\n\ntwo\n\nTHREE phone\n");
    let report = round(&mut eb);
    assert!(
        report.conflicts.is_empty(),
        "disjoint edits merge clean: {report:?}"
    );
    assert_eq!(
        hist_b.for_path("overwrite", "a.md"),
        vec![b"one\n\ntwo\n\nTHREE phone\n".to_vec()],
        "merged overwrite hook got the exact local bytes"
    );
    let text = read_text(&vault_b, "a.md");
    assert!(
        text.contains("ONE laptop") && text.contains("THREE phone"),
        "both edits kept: {text:?}"
    );
    assert!(copy_paths(&vault_b).is_empty(), "clean merge needs no copy");
}

/// FI3 deterministic hook coverage: a clash overwrite calls the hook with
/// the exact local bytes.
#[test]
fn hook_on_clash_overwrite_gets_local_bytes() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    let hist_b = RecordingHistory::default();
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        hist_b.clone(),
        "Phone",
        session_b,
    );
    round(&mut eb);
    seed(&vault_a, "a.md", b"from laptop\n");
    round(&mut ea);
    seed(&vault_b, "a.md", b"from phone\n");
    let report = round(&mut eb);
    assert!(
        !report.clashes.is_empty(),
        "same-line edits clash: {report:?}"
    );
    assert_eq!(
        hist_b.for_path("overwrite", "a.md"),
        vec![b"from phone\n".to_vec()],
        "clash overwrite hook got the exact local bytes"
    );
    assert_eq!(clash_count(&read_text(&vault_b, "a.md")), 1);
    assert_eq!(copy_paths(&vault_b).len(), 0);
}

/// RM8: merge parents are taken in id order by every reader, whatever
/// order the writer listed them in.
#[test]
fn rm8_merge_parents_taken_in_id_order() {
    use delu_sync::graph::{GraphManifest, fold};
    use delu_sync::manifest::{DeltaManifest, ManifestEntry, SnapshotManifest};
    use std::collections::BTreeMap;
    let _g = serial();
    let entry = |i: usize| ManifestEntry {
        b: vec![format!("{i:026}")],
        sz: 3,
        h: format!("{i:064x}"),
        n: std::collections::BTreeSet::new(),
        extra: serde_json::Map::new(),
    };
    let id = |n: usize| format!("{n:026}");
    let files = |f_hash: usize| {
        BTreeMap::from([
            ("f.md".to_string(), entry(f_hash)),
            ("keep.md".to_string(), entry(99)),
        ])
    };
    let snap = |parents: Vec<String>, f: BTreeMap<String, ManifestEntry>| SnapshotManifest {
        v: 2,
        key_epoch: 1,
        at: 0,
        device: "d".into(),
        device_name: "D".into(),
        parents,
        parent_hashes: BTreeMap::new(),
        files: f,
        roster: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    let mut graph: BTreeMap<String, GraphManifest> = BTreeMap::new();
    graph.insert(id(0), GraphManifest::from_snapshot(snap(vec![], files(7))));
    graph.insert(
        id(1),
        GraphManifest::from_snapshot(snap(vec![id(0)], files(1))),
    );
    graph.insert(
        id(2),
        GraphManifest::from_snapshot(snap(vec![id(0)], files(2))),
    );
    // Merge manifest lists parents in reverse id order, empty delta.
    let merge = DeltaManifest {
        v: 2,
        parents: vec![id(2), id(1)],
        parent_hashes: BTreeMap::new(),
        key_epoch: 1,
        at: 5,
        device: "d".into(),
        device_name: "D".into(),
        upserts: BTreeMap::new(),
        deletes: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    graph.insert(id(3), GraphManifest::from_delta(merge));
    let folded = fold(&graph).unwrap();
    assert_eq!(folded.heads, vec![id(3)]);
    assert_eq!(
        folded.files["f.md"].h,
        format!("{:064x}", 1),
        "pre-delta entry-merge carries the first parent in id order"
    );
    // Same graph with parents listed sorted folds identically.
    let mut sorted = graph.clone();
    if let Some(GraphManifest { delta: Some(d), .. }) = sorted.get_mut(&id(3)) {
        d.parents = vec![id(1), id(2)];
    }
    let folded2 = fold(&sorted).unwrap();
    assert_eq!(
        folded.files, folded2.files,
        "parent listing order never changes the fold"
    );
}

/// RM9: a failed fetch during head resolution must not silently degrade
/// the resolution to keep-both. Invariant: nothing is published from a
/// degraded resolution; the retry merges cleanly.
#[test]
fn rm9_failed_fetch_during_head_resolution_does_not_degrade_merge() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "f.md", b"one\n\ntwo\n\nthree\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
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
    let r0 = round(&mut ea);
    let parent = r0.head.expect("head").to_string();
    seed(&vault_a, "f.md", b"ONE-A\n\ntwo\n\nthree\n");
    round(&mut ea);
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let foreign_blob = BlobId::from_bytes([43; 16]);
    let e_f = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [43; 16],
        b"one\n\ntwo\n\nTHREE-TABLET\n",
        3,
    );
    // The same note there: its entry carries the id it was shared with.
    let e_f = of_note(&e_f, &state_a, vault_id, "f.md");
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"f.md":{e_f}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [44; 16],
        &body,
        4,
    );
    h.fail_next_get_of(&foreign_blob.to_string());
    let first = try_round(&mut ea);
    let degraded_published = matches!(&first, Ok(r) if r.published.is_some());
    assert!(!degraded_published, "no publish from a degraded resolution");
    assert!(
        copy_paths(&vault_a).is_empty(),
        "no keep-both copy from a failed fetch: {:?}",
        ls(&vault_a)
    );
    assert_eq!(
        read_text(&vault_a, "f.md"),
        "ONE-A\n\ntwo\n\nthree\n",
        "note untouched by the failed round"
    );
    let retry = round(&mut ea);
    assert!(retry.published.is_some());
    let text = read_text(&vault_a, "f.md");
    assert!(
        text.contains("ONE-A") && text.contains("THREE-TABLET"),
        "clean merge after retry: {text:?}"
    );
    assert!(
        copy_paths(&vault_a).is_empty(),
        "disjoint edits need no copy"
    );
}

/// RM10: a refused conflict-copy write skips the whole conflict plan
/// (note + copy are one unit; here a binary file, whose bytes cannot merge);
/// the note is never pushed over the remote.
#[test]
fn rm10_refused_conflict_copy_write_skips_note() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = CopyRefusingVault {
        inner: MemoryVault::new(),
    };
    let vault_b = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a.inner, "a.bin", b"\xff\xfev1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_a.inner, "a.bin", b"\xff\xfev2 laptop\n");
    seed(&vault_b, "a.bin", b"\xff\xfev2 phone\n");
    round(&mut eb);
    let report = round(&mut ea);
    assert!(
        report.skipped_dirty.iter().any(|p| p == "a.bin"),
        "note itself skipped when its copy write is refused: {report:?}"
    );
    assert!(
        report.published.is_none(),
        "nothing pushed over the remote version: {report:?}"
    );
    round(&mut eb);
    assert_eq!(
        read(&vault_b, "a.bin"),
        Some(b"\xff\xfev2 phone\n".to_vec()),
        "phone bytes survive on B"
    );
}

/// FI5/X8: a manifest entry whose path the vault port refuses
/// (`sub/../up.md` from a key holder) is filtered with the synced set;
/// rounds keep working and other files sync.
#[test]
fn x8_invalid_remote_path_skipped_rounds_continue() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
    let _ = (state_b, session_b);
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
    let parent = r.head.expect("head").to_string();
    let (key, epoch) = (
        ea.session().vault_key.as_bytes().to_vec(),
        ea.session().epoch,
    );
    let entry = put_data(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [43; 16],
        b"payload\n",
        3,
    );
    let body = format!(
        r#"{{"v":2,"parents":["{parent}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","upserts":{{"sub/../up.md":{entry},"zz-ok.md":{entry}}},"deletes":[]}}"#,
        NOW + 1
    );
    put_manifest(
        &h,
        &ea.session().identity,
        &key,
        epoch,
        vault_id,
        [44; 16],
        &body,
        4,
    );
    for n in 0..3 {
        tick(&h, 5_000);
        if n == 1 {
            seed(
                &vault_a,
                "a.md",
                b"a, edited locally and waiting to be pushed\n",
            );
        }
        let report = try_round(&mut ea).expect("invalid remote path does not fail the round");
        if n == 1 {
            assert!(
                report.published.is_some(),
                "local edit still pushes: {report:?}"
            );
        }
    }
    assert_eq!(read_text(&vault_a, "zz-ok.md"), "payload\n");
    assert!(
        !ls(&vault_a).iter().any(|p| p.contains("up.md")),
        "invalid path never written: {:?}",
        ls(&vault_a)
    );
}

/// FI5/X16: a remote path this device's filesystem refuses (I/O error
/// on write) skips that path with a reason; other paths still sync in
/// both directions.
#[test]
fn x16_unwritable_remote_file_name_skips_path_only() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let vault_b = CountingVault::new(None);
    *vault_b.refuse.lock().unwrap() = Some("what is this?.md".to_string());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"a\n");
    seed(&vault_a, "what is this?.md", b"fine on the laptop\n");
    seed(&vault_a, "zz.md", b"zz\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    let mut first_report = None;
    for n in 0..3 {
        tick(&h, 5_000);
        if n == 1 {
            vault_b.seed("phone-note.md", b"written on the phone, never uploaded\n");
        }
        let report = try_round(&mut eb).expect("unwritable path does not fail the round");
        if n == 0 {
            first_report = Some(report);
        }
    }
    let report = first_report.expect("first B report");
    assert!(
        report
            .skip_reasons
            .iter()
            .any(|r| r.path == "what is this?.md"
                && r.reason == delu_sync::engine::SkipReason::UnwritablePath),
        "unwritable path skipped with reason: {report:?}"
    );
    let files_b = ls(&vault_b.inner);
    assert!(
        files_b.iter().any(|p| p == "zz.md"),
        "zz.md arrived: {files_b:?}"
    );
    assert!(
        files_b.iter().any(|p| p == "phone-note.md"),
        "phone note present: {files_b:?}"
    );
    assert!(
        !files_b.iter().any(|p| p == "what is this?.md"),
        "refused name never written: {files_b:?}"
    );
    tick(&h, 5_000);
    round(&mut ea);
    assert_eq!(
        read_text(&vault_a, "phone-note.md"),
        "written on the phone, never uploaded\n",
        "B's local note uploads despite the refused path"
    );
}

/// FM6: two paths with identical content share one hash-keyed base
/// text; deleting one path from the base must not delete the other's.
#[test]
fn fm6_shared_base_text_survives_sibling_delete() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "x.md", b"one\n\ntwo\n\nthree\n");
    seed(&vault_a, "y.md", b"one\n\ntwo\n\nthree\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    assert_eq!(
        base_text_of(&state_b, &vault_id, "y.md"),
        b"one\n\ntwo\n\nthree\n".to_vec()
    );
    rm(&vault_a, "x.md");
    tick(&h, 5_000);
    round(&mut ea);
    tick(&h, 5_000);
    round(&mut eb);
    assert!(read(&vault_b, "x.md").is_none(), "x deleted on B");
    assert_eq!(
        base_text_of(&state_b, &vault_id, "y.md"),
        b"one\n\ntwo\n\nthree\n".to_vec(),
        "shared base text survives x leaving the base"
    );
    seed(&vault_a, "y.md", b"ONE laptop\n\ntwo\n\nthree\n");
    tick(&h, 5_000);
    round(&mut ea);
    seed(&vault_b, "y.md", b"one\n\ntwo\n\nTHREE phone\n");
    tick(&h, 5_000);
    let report = round(&mut eb);
    assert!(
        report.conflicts.is_empty(),
        "clean merge on intact base: {report:?}"
    );
    let text = read_text(&vault_b, "y.md");
    assert!(
        text.contains("ONE laptop") && text.contains("THREE phone"),
        "{text:?}"
    );
}

/// RM11: a feed cursor that cycles between two values stops the round
/// promptly instead of holding it open.
#[test]
fn rm11_cycling_cursor_stops_round() {
    let _g = serial();
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"a\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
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
    round(&mut ea);
    h.set_cycle_cursor(true);
    let polls_before = h.changes_polls();
    let result = try_round(&mut ea);
    let polls = h.changes_polls() - polls_before;
    assert!(result.is_err(), "cycling cursor fails the round");
    assert!(
        polls <= 5,
        "round stops promptly on a cycling cursor (polls={polls})"
    );
}

/// RM12 (M6 remainder): a stored sealed manifest that no longer decodes
/// is refetched by id; the round recovers instead of failing forever.
#[test]
fn rm12_undecodable_stored_manifest_is_refetched() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    let head = r.head.expect("head").to_string();
    let sealed_key = format!("sealed/{vault_id}/{head}");
    let mut garbage = futures::executor::block_on(state_a.get(&sealed_key))
        .unwrap()
        .expect("sealed stored");
    for b in garbage.iter_mut().skip(28).take(16) {
        *b ^= 0xFF;
    }
    futures::executor::block_on(state_a.put(&sealed_key, &garbage)).unwrap();
    seed(&vault_a, "a.md", b"v2, edited after the corruption\n");
    let report = try_round(&mut ea).expect("round recovers by refetching the stored manifest");
    assert!(report.published.is_some());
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
    assert_eq!(
        read_text(&vault_b, "a.md"),
        "v2, edited after the corruption\n"
    );
}

/// RI5 (I5 remainder): the pairing anchor is persisted at enrolment and
/// survives a restart (`load_session`), for creator and joiner alike.
#[test]
fn ri5_pairing_anchor_survives_restart() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let creator_anchor = created.session.head_manifest_id.expect("creator anchor");
    let loaded_a = futures::executor::block_on(client_a.load_session(vault_id))
        .expect("load a")
        .expect("creator session");
    assert_eq!(
        loaded_a.head_manifest_id,
        Some(creator_anchor),
        "creator anchor persisted"
    );
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
    let joiner_anchor = session_b.head_manifest_id.expect("joiner anchor");
    let mut client_b = h.client(&secrets_b, &mut rng_b, "Phone");
    let loaded_b = futures::executor::block_on(client_b.load_session(vault_id))
        .expect("load b")
        .expect("joiner session");
    assert_eq!(
        loaded_b.head_manifest_id,
        Some(joiner_anchor),
        "joiner anchor persisted at enrolment"
    );
}

/// RI5 consequence: a joiner restarted before its first round, against a
/// server presenting truncated history, refuses (Rollback) and applies
/// nothing.
#[test]
fn ri5_restarted_joiner_rejects_truncated_history() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    drop(client_a);
    let vault_id = created.session.vault_id;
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
    let r1 = round(&mut ea);
    let head1 = r1.head.expect("head1");
    seed(&vault_a, "a.md", b"v2, the newest\n");
    let r2 = round(&mut ea);
    let head2 = r2.head.expect("head2");
    // Pair B now, with the approver head at head2 (the signed wrap anchor).
    drop(ea);
    let mut client_a2 = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut session_a2 = futures::executor::block_on(client_a2.load_session(vault_id))
        .expect("load a")
        .expect("creator session");
    session_a2.head_manifest_id = Some(head2);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut session_a2,
        "Phone",
    );
    assert_eq!(session_b.head_manifest_id, Some(head2));
    // Restart B: reload the session from its secret store.
    let mut client_b = h.client(&secrets_b, &mut rng_b, "Phone");
    let loaded_b = futures::executor::block_on(client_b.load_session(vault_id))
        .expect("load b")
        .expect("joiner session");
    // The server now withholds everything after head1's sequence row.
    h.withhold_after(h.seq_of(&vault_id, &head1));
    let mut eb = eng(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        loaded_b,
    );
    let result = try_round(&mut eb);
    assert!(
        result.is_err(),
        "truncated history refused after restart, got {result:?}"
    );
    assert!(
        ls(&vault_b).is_empty(),
        "nothing applied from truncated history: {:?}",
        ls(&vault_b)
    );
}

/// Spec-check change 2: a kill at each save point during a clash apply.
/// For every enumerated put of B's clash round, fail that put, then run
/// clean rounds. Invariant (all points): no copies, exactly one clash
/// pair, both versions present, devices converged.
#[test]
#[allow(clippy::too_many_lines)]
fn fault_at_each_save_point_never_doubles_conflict() {
    let _g = serial();
    for kill_at in 1..=10usize {
        let h = Harness::new();
        let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
        let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
        let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
        let mut rng_a = LcgRandom::new(11);
        let mut rng_b = LcgRandom::new(22);
        seed(&vault_a, "a.md", b"line\n");
        let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
        let mut created = create_sync(&mut client_a);
        let session_b = pair_device(
            &h,
            &secrets_a,
            &secrets_b,
            &mut rng_a,
            &mut rng_b,
            &mut created.session,
            "Phone",
        );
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
        round(&mut ea);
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
        seed(&vault_a, "a.md", b"from laptop\n");
        seed(&vault_b, "a.md", b"from phone\n");
        round(&mut ea);
        state_b.arm_fail_at(kill_at);
        let killed = try_round(&mut eb);
        // Disarm whatever remains and converge with clean rounds.
        state_b.arm_fail_at(0);
        for _ in 0..3 {
            if try_round(&mut eb).is_err() {
                continue;
            }
            round(&mut ea);
        }
        let _ = killed;
        assert_eq!(
            copy_paths(&vault_b).len(),
            0,
            "kill_at={kill_at}: no copies on B, files={:?}",
            ls(&vault_b)
        );
        assert_eq!(
            clash_count(&read_text(&vault_b, "a.md")),
            1,
            "kill_at={kill_at}: exactly one clash"
        );
        let text_b = read_text(&vault_b, "a.md");
        assert!(
            text_b.contains("from laptop") && text_b.contains("from phone"),
            "kill_at={kill_at}: both versions present"
        );
        assert_eq!(
            read_text(&vault_a, "a.md"),
            text_b,
            "kill_at={kill_at}: devices converged"
        );
    }
}

/// FM1/X9: a kill at the batched state save (intent + commit records
/// journaled), then a local edit of the same line — the replayed
/// commit entry restores the base, so the edit is a plain local change.
#[test]
fn x9_kill_before_batched_save_then_local_edit() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line one\n\npara\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(
        &vault_a,
        "a.md",
        b"line one, edited on the laptop\n\npara\n",
    );
    round(&mut ea);
    state_b.fail_next_state_put.store(true, Ordering::SeqCst);
    tick(&h, 5_000);
    assert!(try_round(&mut eb).is_err(), "killed at the state save");
    assert_eq!(
        read_text(&vault_b, "a.md"),
        "line one, edited on the laptop\n\npara\n"
    );
    seed(
        &vault_b,
        "a.md",
        b"line one, edited on the laptop, then on the phone\n\npara\n",
    );
    for _ in 0..2 {
        tick(&h, 5_000);
        let report = round(&mut eb);
        assert!(
            report.conflicts.is_empty(),
            "no false conflict after replayed commit: {report:?}"
        );
        assert_eq!(
            read_text(&vault_b, "a.md"),
            "line one, edited on the laptop, then on the phone\n\npara\n"
        );
        assert_eq!(copy_paths(&vault_b).len(), 0);
    }
}

/// FM12/X11b: pulled files are rehashed on the first idle round, then
/// the persisted scan time lets later idle rounds stat-skip them.
#[test]
fn fm12_pulled_files_settle_after_one_idle_round() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let vault_b = CountingVault::new(Some(h.clock.now.clone()));
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    for i in 0..30u8 {
        seed(&vault_a, &format!("img-{i:02}.bin"), &vec![i; 4096]);
    }
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
    tick(&h, 5_000);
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
    let mut idle_reads = Vec::new();
    for _ in 0..4 {
        tick(&h, 600_000);
        let _ = vault_b.take();
        round(&mut eb);
        let (reads, _) = vault_b.take();
        idle_reads.push(reads);
    }
    assert_eq!(
        idle_reads[2], 0,
        "third idle round reads nothing: {idle_reads:?}"
    );
    assert_eq!(
        idle_reads[3], 0,
        "fourth idle round reads nothing: {idle_reads:?}"
    );
}

/// FC4/X15 (binary): a stale take-theirs intent with no copy must not
/// suppress the keep-both copy when the next plan is keep-both.
#[test]
fn x15_stale_intent_without_copy_does_not_suppress_binary_keep_both() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let vault_b = KillVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "img.bin", &[0xff; 64]);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    seed(&vault_a, "img.bin", &[0xfe; 64]);
    tick(&h, 5_000);
    round(&mut ea);
    // B's take-theirs round stops at the chunk fetch: intent journaled, round aborts.
    let v2_blob = state_json(&state_a, &format!("state/{vault_id}"))["snapshot"]["img.bin"]["b"][0]
        .as_str()
        .expect("img blob id")
        .to_string();
    h.fail_next_get_of(&v2_blob);
    tick(&h, 5_000);
    let kill_report = try_round(&mut eb);
    assert!(
        kill_report.is_err(),
        "fetch kill leaves the intent journaled"
    );
    seed(&vault_b.inner, "img.bin", &[0xfd; 64]);
    tick(&h, 5_000);
    let report = round(&mut eb);
    assert!(
        report
            .conflicts
            .iter()
            .any(|c| c.path == "img.bin" && c.copy_path.is_some()),
        "keep-both reported with its copy: {report:?}"
    );
    tick(&h, 5_000);
    round(&mut eb);
    tick(&h, 5_000);
    round(&mut ea);
    tick(&h, 5_000);
    round(&mut ea);
    for vault in [&vault_a, &vault_b.inner] {
        assert_eq!(read(vault, "img.bin"), Some(vec![0xfd; 64]), "ours kept");
        let copies = copy_paths(vault);
        assert_eq!(copies.len(), 1, "exactly one conflict copy: {copies:?}");
        assert_eq!(
            read(vault, &copies[0]),
            Some(vec![0xfe; 64]),
            "copy holds the other device's v2"
        );
    }
}

/// FC4/X15 (note): same stale-intent shape, but a markdown clash: the clash
/// pair must land in the note even though the interrupted round journaled an intent.
#[test]
fn x15_stale_intent_without_copy_does_not_suppress_note_clash() {
    let _g = serial();
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (ProbeStore::default(), ProbeStore::default());
    let vault_a = MemoryVault::new();
    let vault_b = KillVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line one\n\npara\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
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
    round(&mut ea);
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
    // Both sides replace the word outright: insert-shaped edits would now compose
    // cleanly under §3.3 instead of exercising the keep-both copy path.
    seed(&vault_a, "a.md", b"line one\n\nlaptop\n");
    tick(&h, 5_000);
    round(&mut ea);
    let v2_blob = state_json(&state_a, &format!("state/{vault_id}"))["snapshot"]["a.md"]["b"][0]
        .as_str()
        .expect("a.md blob id")
        .to_string();
    h.fail_next_get_of(&v2_blob);
    tick(&h, 5_000);
    assert!(
        try_round(&mut eb).is_err(),
        "fetch kill leaves the intent journaled"
    );
    seed(&vault_b.inner, "a.md", b"line one\n\nphone\n");
    tick(&h, 5_000);
    let report = round(&mut eb);
    assert!(
        report
            .clashes
            .iter()
            .any(|c| c.path == "a.md" && c.first.contains("laptop") && c.second.contains("phone")),
        "clash recorded for the note: {report:?}"
    );
    tick(&h, 5_000);
    round(&mut eb);
    tick(&h, 5_000);
    round(&mut ea);
    for vault in [&vault_a, &vault_b.inner] {
        let copies = copy_paths(vault);
        assert_eq!(copies.len(), 0, "no copies for text: {copies:?}");
        let text = read_text(vault, "a.md");
        assert_eq!(clash_count(&text), 1, "one clash: {text:?}");
        assert!(
            text.contains("phone") && text.contains("laptop"),
            "both versions in the note: {text:?}"
        );
        assert!(!has_self_conflict(&text), "no self-conflict: {text:?}");
    }
}

/// One device in the property test: a fresh engine is built per round from
/// the reloaded session (a restart), over the same vault/state/history.
struct PropDevice {
    secrets: MemorySecretStore,
    state: ProbeStore,
    vault: KillVault,
    rng: LcgRandom,
    vault_id: VaultId,
    history: RecordingHistory,
    name: &'static str,
}

fn prop_sync(h: &Harness, d: &mut PropDevice) -> Result<RoundReport, String> {
    let session = {
        let mut client = h.client(&d.secrets, &mut d.rng, d.name);
        futures::executor::block_on(client.load_session(d.vault_id))
            .ok()
            .flatten()
            .expect("device session reloads")
    };
    let mut engine = eng(
        h,
        &d.secrets,
        &d.vault,
        &d.state,
        &mut d.rng,
        d.history.clone(),
        d.name,
        session,
    );
    try_round(&mut engine)
}

fn xor_next(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// Property test (§7.4 acceptance): random interleavings of edits,
/// deletes, recreates, kills at enumerated save points, and failed data /
/// manifest PUTs across three devices. Invariants at quiescence:
/// convergence (identical listings and contents), no lost text (every
/// token ever written is in a final file or a history-hook recording,
/// unless the person themselves deleted or overwrote the file holding
/// it), and no self-conflicts (no callout whose two versions agree).
/// One property run over `seed_count` seeds (FI3): with `tight`, a
/// person overwrite/delete exempts a token only when no other
/// device's vault holds it at that moment; with `with_history=false`
/// the oracle's history clause is removed (self-check leg).
#[allow(clippy::too_many_lines)]
fn prop_run(seed_count: u64, tight: bool, with_history: bool) -> Result<(), String> {
    let limits = Limits {
        get_blob_per_min: 1_000_000,
        put_per_min: 1_000_000,
        changes_per_min: 1_000_000,
        ..Limits::default()
    };
    for seed_idx in 0..seed_count {
        let h = Harness::with_limits(limits.clone());
        let mut op_rng: u64 =
            0x5eed_1234_9876_5432u64.wrapping_add(seed_idx.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut next = move |modulus: u64| -> usize {
            usize::try_from(xor_next(&mut op_rng) % modulus).unwrap_or(0)
        };
        // Build three devices: A creates, B and C pair.
        let mut devices: Vec<PropDevice> = Vec::new();
        let make = |seed_rng: u64, name: &'static str, vault_id: VaultId| PropDevice {
            secrets: MemorySecretStore::new(),
            state: ProbeStore::default(),
            vault: KillVault::new(),
            rng: LcgRandom::new(seed_rng),
            vault_id,
            history: RecordingHistory::default(),
            name,
        };
        let (mut rng_a0, secrets_a0) = (LcgRandom::new(11), MemorySecretStore::new());
        let vault_a0 = MemoryVault::new();
        seed(&vault_a0, "a.md", b"header\n\npara one\n\npara two\n");
        seed(&vault_a0, "b.md", b"b header\n\nb para\n");
        seed(&vault_a0, "img.bin", &[9u8, 9, 9, 9]);
        let mut client_a = h.client(&secrets_a0, &mut rng_a0, "Laptop");
        let mut created = create_sync(&mut client_a);
        let vault_id = created.session.vault_id;
        let mut dev_a = make(11, "Laptop", vault_id);
        dev_a.secrets = secrets_a0;
        dev_a.vault.inner = vault_a0;
        dev_a.rng = rng_a0;
        let secrets_phone = MemorySecretStore::new();
        let mut rng_phone = LcgRandom::new(22);
        let session_phone = pair_device(
            &h,
            &dev_a.secrets,
            &secrets_phone,
            &mut dev_a.rng,
            &mut rng_phone,
            &mut created.session,
            "Phone",
        );
        let _ = session_phone;
        let mut dev_phone = make(22, "Phone", vault_id);
        dev_phone.secrets = secrets_phone;
        dev_phone.rng = rng_phone;
        let secrets_tablet = MemorySecretStore::new();
        let mut rng_tablet = LcgRandom::new(33);
        let session_tablet = pair_device(
            &h,
            &dev_a.secrets,
            &secrets_tablet,
            &mut dev_a.rng,
            &mut rng_tablet,
            &mut created.session,
            "Tablet",
        );
        let _ = session_tablet;
        let mut dev_tablet = make(33, "Tablet", vault_id);
        dev_tablet.secrets = secrets_tablet;
        dev_tablet.rng = rng_tablet;
        devices.push(dev_a);
        devices.push(dev_phone);
        devices.push(dev_tablet);
        drop(created);
        // NOTE: pair_device enrolled B/C identities into the *passed* secret
        // stores; PropDevice reloads sessions from its own copies above.
        for d in &mut devices {
            tick(&h, 2_000);
            let _ = prop_sync(&h, d);
        }
        let mut tokens: Vec<String> = Vec::new();
        let mut person_deleted: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut token_counter = 0usize;
        let mut sync_counter = 0usize;
        for _step in 0..90 {
            let dev_idx = next(3);
            let op = next(100);
            // Tight oracle (FI3): snapshot what the other devices hold
            // before this step, for exemption decisions below.
            let mut others_blob: Vec<u8> = Vec::new();
            for (oi, od) in devices.iter().enumerate() {
                if oi != dev_idx {
                    for p in ls(&od.vault.inner) {
                        others_blob
                            .extend_from_slice(&read(&od.vault.inner, &p).unwrap_or_default());
                        others_blob.push(b'\n');
                    }
                }
            }
            let others_hold = |t: &str| others_blob.windows(t.len()).any(|w| w == t.as_bytes());
            let d = &mut devices[dev_idx];
            if op < 55 {
                // Person edit: append a unique token, or rewrite the first line.
                let file = if next(10) < 8 { "a.md" } else { "b.md" };
                token_counter += 1;
                let token = format!("TOK{token_counter:04}");
                let cur = read_text(&d.vault.inner, file);
                let new_text = if next(2) == 0 {
                    format!("{cur}{token} appended by {}\n", d.name)
                } else {
                    let rest = cur.split_once('\n').map_or("", |(_, r)| r);
                    format!("{token} first line by {}\n{rest}", d.name)
                };
                // Person overwrite (first-line rewrite) exemption: tokens
                // in this device's pre-edit content that the person's
                // own new content no longer holds were destroyed by the
                // person, not by sync — exempt exactly those.
                for t in &tokens {
                    if cur.contains(t.as_str())
                        && !new_text.contains(t.as_str())
                        && (!tight || !others_hold(t.as_str()))
                    {
                        person_deleted.insert(t.clone());
                    }
                }
                tokens.push(token);
                seed(&d.vault.inner, file, new_text.as_bytes());
            } else if op < 65 {
                // Person delete: tokens only in this file are exempt below.
                let file = if next(2) == 0 { "a.md" } else { "b.md" };
                if let Some(cur) = read(&d.vault.inner, file) {
                    let text = String::from_utf8_lossy(&cur).to_string();
                    for t in &tokens {
                        if text.contains(t.as_str()) {
                            person_deleted.insert(t.clone());
                        }
                    }
                    rm(&d.vault.inner, file);
                }
            } else if op < 72 {
                // Person recreate with a fresh token.
                let file = if next(2) == 0 { "a.md" } else { "b.md" };
                token_counter += 1;
                let token = format!("TOK{token_counter:04}");
                let fresh = format!("{token} fresh file\n");
                // Person overwrite exemption (recreate): tokens in this
                // device's pre-edit content absent from the fresh file
                // were destroyed by the person — exempt exactly those.
                let old = read_text(&d.vault.inner, file);
                for t in &tokens {
                    if old.contains(t.as_str())
                        && !fresh.contains(t.as_str())
                        && (!tight || !others_hold(t.as_str()))
                    {
                        person_deleted.insert(t.clone());
                    }
                }
                tokens.push(token.clone());
                seed(&d.vault.inner, file, fresh.as_bytes());
            } else if op < 80 {
                // Person binary edit (convergence only; tokens are text).
                token_counter += 1;
                let byte = u8::try_from(token_counter % 250).unwrap_or(0) + 1;
                seed(&d.vault.inner, "img.bin", &[byte; 24]);
            } else {
                // Sync a device, sometimes under a fault at an enumerated
                // save point (state/journal puts, vault mutations, PUTs).
                let target = next(3);
                let fault = sync_counter % 6;
                sync_counter += 1;
                match fault {
                    1 => h.arm_data_put_failure(1 + i64::try_from(sync_counter % 2).unwrap_or(0)),
                    2 => h.arm_manifest_failure(),
                    3 => devices[target].state.arm_fail_at(1 + sync_counter % 6),
                    4 => devices[target].vault.arm(1 + sync_counter % 3),
                    5 => devices[target]
                        .state
                        .fail_next_state_put
                        .store(true, Ordering::SeqCst),
                    _ => {}
                }
                tick(&h, 1_000 + i64::try_from(next(5_000)).unwrap_or(0));
                let _ = prop_sync(&h, &mut devices[target]);
            }
        }
        // Quiesce: disarm everything and round until settled.
        for d in &mut devices {
            d.state.arm_fail_at(0);
            d.vault.arm(0);
            d.state.fail_next_state_put.store(false, Ordering::SeqCst);
        }
        h.arm_data_put_failure(0);
        h.server
            .lock()
            .unwrap()
            .fail_manifest_put
            .store(false, Ordering::SeqCst);
        let mut last_reports: Vec<RoundReport> = Vec::new();
        for _ in 0..10 {
            last_reports.clear();
            for d in &mut devices {
                tick(&h, 2_000);
                match prop_sync(&h, d) {
                    Ok(r) => last_reports.push(r),
                    Err(e) => {
                        return Err(format!("seed {seed_idx}: convergence round failed: {e}"));
                    }
                }
            }
        }
        // One more round each must report no conflicts.
        for d in &mut devices {
            tick(&h, 2_000);
            let r = prop_sync(&h, d).expect("settled round");
            if !r.conflicts.is_empty() {
                return Err(format!(
                    "seed {seed_idx}: settled round reports no conflicts: {r:?}"
                ));
            }
        }
        let vaults: Vec<&MemoryVault> = devices.iter().map(|d| &d.vault.inner).collect();
        {
            let want_files = ls(vaults[0]);
            for vault in &vaults[1..] {
                if ls(vault) != want_files
                    || want_files
                        .iter()
                        .any(|p| read(vault, p) != read(vaults[0], p))
                {
                    return Err(format!("seed {seed_idx}: devices did not converge"));
                }
            }
        }
        // No self-conflicts anywhere.
        for v in &vaults {
            for p in ls(v) {
                if std::path::Path::new(&p)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
                {
                    let t = read_text(v, &p);
                    if has_self_conflict(&t) {
                        return Err(format!("seed {seed_idx}: self-conflict callout in {p}"));
                    }
                }
            }
        }
        // No lost text.
        let mut haystack: Vec<u8> = Vec::new();
        for v in &vaults {
            for p in ls(v) {
                haystack.extend_from_slice(&read(v, &p).unwrap_or_default());
            }
        }
        if with_history {
            for d in &devices {
                haystack.extend_from_slice(&d.history.all_bytes());
            }
        }
        for token in &tokens {
            if person_deleted.contains(token) {
                continue;
            }
            if !haystack.windows(token.len()).any(|w| w == token.as_bytes()) {
                return Err(format!(
                    "seed {seed_idx}: lost text: {token} is in no final file and no history recording"
                ));
            }
        }
    }
    Ok(())
}

/// Property test (§7.4 acceptance) with the tightened oracle (FI3).
#[test]
fn property_random_interleavings_converge_no_lost_text_no_self_conflict() {
    let _g = serial();
    let seed_count: u64 = std::env::var("DELU_SYNC_PROPERTY_SEEDS")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(4)
        .max(1);
    if let Err(error) = prop_run(seed_count, true, true) {
        panic!("{error}");
    }
}

/// FI3 self-check: the same tightened oracle without history
/// recordings must fail — it keeps the history clause alive if the
/// oracle changes again (probe X13: tight + ignored failed at seed 11).
#[test]
fn property_oracle_self_check_history_clause_bites() {
    let _g = serial();
    let error =
        prop_run(24, true, false).expect_err("tight oracle without hook recordings must fail");
    assert!(
        error.contains("lost text"),
        "self-check fails on lost text, got: {error}"
    );
}

/// N11: the copy a removal publishes for 10,000 notes stays well under the
/// server's manifest cap, and building it under the memory budget.
#[test]
fn n11_a_removal_at_ten_thousand_notes_budget() {
    let _g = serial();
    let h = Harness::with_limits(Limits {
        put_per_min: u32::MAX,
        ..Limits::default()
    });
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let state_a = ProbeStore::default();
    let vault_a = MemoryVault::new();
    let (mut rng_a, mut rng_b) = (LcgRandom::new(11), LcgRandom::new(22));
    for n in 0..10_000 {
        // Paths as long as a note's in a folder usually is.
        let path = format!("projects/area {}/meeting notes {n:05}.md", n % 40);
        seed(&vault_a, &path, format!("note {n}\n").as_bytes());
    }
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_device(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
        "Phone",
    );
    let gone = RemovedDevice {
        fingerprint: delu_crypt::device_fingerprint_text(&session_b.identity.ed_pub()),
        name: "Phone".into(),
    };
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
    round(&mut ea);
    let peak = {
        let _profiler = dhat::Profiler::builder().testing().build();
        futures::executor::block_on(ea.remove_devices(&[gone])).expect("removed");
        dhat::HeapStats::get().max_bytes
    };
    let server = h.server.lock().unwrap();
    let root = server
        .store
        .changes(&vault_id, 0, 100_000)
        .0
        .iter()
        .filter_map(|row| server.store.get_blob(&vault_id, &row.blob_id))
        .find(|bytes| {
            delu_crypt::parse_header(bytes).is_ok_and(|h| h.kind_byte == Kind::RootManifest.byte())
        })
        .expect("a root");
    eprintln!(
        "N11 root = {} KiB, removal peak extra = {} MiB",
        root.len() / 1024,
        peak / 1_048_576
    );
    assert!(root.len() <= 4 * 1024 * 1024, "{} bytes", root.len());
    assert!(
        peak <= 64 * 1024 * 1024,
        "removal peak <= 64 MiB at 10,000 notes (got {} MiB)",
        peak / 1_048_576
    );
}
