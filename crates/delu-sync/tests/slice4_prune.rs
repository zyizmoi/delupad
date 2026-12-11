//! Prune root-cause tests (Delu Sync slice 4, third failed round):
//! every reachable graph shape that breaks manifest pruning behind a
//! snapshot — FC1–FC3 from REVIEW-slice4-final plus the future-arrival
//! shapes they imply — asserted as the post-fix behaviour specified in
//! `docs/plans/delu-sync-prune-rootcause.md`. Every test carries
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
    MemorySyncStateStore, MemoryVault, PortError, PortFuture, RandomSource, SyncStateStore, Vault,
    VaultPath,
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

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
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
                        r#"{{"changes":[{{"seq":1,"blob_id":"AAAAAAAAAAAAAAAAAAAAAAAAAA","size":1,"kind":1}}],"next_cursor":"{next}","has_more":true}}"#
                    );
                    return Ok(HttpResponse {
                        status: 200,
                        headers: vec![],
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
                    &delu_sync_server::Request {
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

    fn client<'a, R: RandomSource>(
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

fn round<V: Vault + Sync, R: RandomSource>(
    engine: &mut SyncEngine<'_, V, R, RecordingHistory>,
) -> RoundReport {
    futures::executor::block_on(engine.sync_round()).expect("round")
}

fn try_round<V: Vault + Sync, R: RandomSource>(
    e: &mut SyncEngine<'_, V, R, RecordingHistory>,
) -> Result<RoundReport, String> {
    futures::executor::block_on(e.sync_round()).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn eng<'a, V: Vault + Sync, R: RandomSource>(
    h: &'a Harness,
    secrets: &'a MemorySecretStore,
    vault: &'a V,
    state: &'a dyn SyncStateStore,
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
fn create_sync<R: RandomSource>(a: &mut Client<'_, R>) -> delu_sync::client::PreparedVault {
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
fn eng_ro<'a, V: Vault + Sync, R: RandomSource>(
    h: &'a Harness,
    secrets: &'a MemorySecretStore,
    vault: &'a V,
    state: &'a dyn SyncStateStore,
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
fn must_round<V: Vault + Sync, R: RandomSource>(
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

/// FC1 (probe X1): a snapshot K and a delta P2 fork from the same parent
/// D1; a merge M (delta) joins them, so every head descends from K and
/// the heads-only prune drops D1 behind K. P2 stays and names D1.
/// Post-fix: no manifest a kept delta names is dropped (K excepted),
/// the prune falls back or waits, and every device keeps syncing.
#[test]
#[ignore = "prune root cause"]
fn x1_prune_behind_snapshot_with_sibling_delta() {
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
        r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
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
        r#"{{"v":1,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry}}},"deletes":[]}}"#,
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
    assert_converged(&[&vault_a, &vault_b]);
}

/// FC2 (probe X2): two snapshots S1, S2 fork from D1 (two devices whose
/// snapshot rounds overlapped at the 100-delta mark). S2 edits a.md and
/// deletes del.md. A merge M joins them; the next prune drops D1 behind
/// one snapshot. Post-fix: M folds against D1's real snapshot (kept, or
/// refetched when its absence is detected — never an empty base), so
/// the edit stands and the delete stays deleted on every device.
#[test]
#[ignore = "prune root cause"]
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
            r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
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
}

/// FC3 (probe X3): B's pin is two manifests behind a snapshot; two heads
/// follow the snapshot, so the pull commit does not advance the pin
/// (it moves only with one head); B's push fails in the round that
/// prunes. Post-fix: the prune either keeps the pin reachable or moves
/// the pin to the snapshot in the same state save, and B syncs on.
#[test]
#[ignore = "prune root cause"]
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
        r#"{{"v":1,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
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
        r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{}"],"files":{},"roster":{roster}}}"#,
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
            r#"{{"v":1,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{name}":{entry}}},"deletes":[]}}"#,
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
    let st_b = state_json(&state_b, &format!("state/{vault_id}"));
    assert!(!st_b["head"].is_null(), "X3/FC3 B pin was lost entirely");
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(&mut ea, &format!("X3/FC3 A round {n} after B recovered"));
    }
    assert_converged(&[&vault_a, &vault_b]);
}

/// FC3 by the read-only trigger: same pin-behind-snapshot shape as X3,
/// but B is a read-only device, so no round ever push-commits and the
/// pin can only be saved by the pull commit that prunes. Post-fix:
/// the pin moves to the snapshot in that same save (or stays reachable
/// because its chain is kept), and B pulls forever without `Rollback`.
#[test]
#[ignore = "prune root cause"]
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
        r#"{{"v":1,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"x.md":{x_entry}}},"deletes":[]}}"#,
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
        r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","parents":["{}"],"files":{},"roster":{roster}}}"#,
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
            r#"{{"v":1,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Laptop","upserts":{{"{name}":{entry}}},"deletes":[]}}"#,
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
    let st_b = state_json(&state_b, &format!("state/{vault_id}"));
    assert!(!st_b["head"].is_null(), "X3b B pin was lost entirely");
    for n in 0..3 {
        tick(&h, 5_000);
        must_round(&mut ea, &format!("X3b A round {n}"));
    }
    for n in 0..2 {
        tick(&h, 5_000);
        must_round(&mut eb, &format!("X3b B (read-only) settled round {n}"));
    }
    assert_converged(&[&vault_a, &vault_b]);
}

/// FC1-future: the prune behind K is legitimate while the stored graph
/// is a straight chain (every kept manifest is K or behind it). A
/// lagging device then publishes a delta whose parent D1 is already
/// pruned. Post-fix: the missing parent is refetched by id and folded
/// (never `MissingParent` for good), and both devices converge.
/// A present-tense-only prune rule cannot pass this.
#[test]
#[ignore = "prune root cause"]
fn x4_late_sibling_delta_arrives_after_prune() {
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
    k_files.insert("k.md".into(), serde_json::from_str(&k_entry).unwrap());
    let k_body = format!(
        r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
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
        r#"{{"v":1,"parents":["{d1}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry}}},"deletes":[]}}"#,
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
        assert_eq!(read_text(vault, "a.md"), "a v1\n");
    }
    assert_converged(&[&vault_a, &vault_b]);
}

/// FC2-future: prune behind K on a straight chain, then two snapshots
/// forked from the pruned D1 arrive and are merged. Their common
/// ancestor is absent locally. Post-fix: the absent ancestor is
/// refetched by id (never substituted with an empty base), so the
/// S2 edit stands and its delete stays deleted everywhere.
#[test]
#[ignore = "prune root cause"]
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
        r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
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
            r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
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
}

/// FC1 with the dropped parent a snapshot: K1 is a snapshot, K2 builds
/// on it, and a kept delta P also builds on K1. The merge joins K2 and
/// P; the prune behind K2 drops K1 (its map is "carried" by K2).
/// Post-fix: K1 is not dropped while P names it — K2's map is not K1's
/// map, so P cannot replay without it.
#[test]
#[ignore = "prune root cause"]
fn x6_pruned_snapshot_is_parent_of_kept_delta() {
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
    let mut k1_files = base_files.clone();
    k1_files.insert("k1.md".into(), serde_json::from_str(&k1_entry).unwrap());
    let k1_body = format!(
        r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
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
    let k2_body = format!(
        r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{}"],"files":{},"roster":{roster}}}"#,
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
        r#"{{"v":1,"parents":["{}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p.md":{p_entry}}},"deletes":[]}}"#,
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
        assert_eq!(read_text(vault, "a.md"), "a v1\n");
        assert_eq!(read_text(vault, "k1.md"), "k1 file\n");
        assert_eq!(read_text(vault, "x.md"), "x file\n");
        assert_eq!(read_text(vault, "p.md"), "p file\n");
    }
    assert_converged(&[&vault_a, &vault_b]);
}

/// FC2 with three concurrent snapshots: S1, S2, S3 fork from D1; S2
/// alone edits a.md and deletes del.md, S3 alone edits keep.md. The
/// merge has three parents; the prune drops D1 behind one snapshot.
/// Post-fix: the three-way entry-merge runs against D1's real snapshot.
#[test]
#[ignore = "prune root cause"]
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
            r#"{{"v":1,"key_epoch":{epoch},"at":{},"device":"x","device_name":"Phone","parents":["{d1}"],"files":{},"roster":{roster}}}"#,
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
}

/// Property leg for the prune invariant: randomised appends, syncs and
/// failed data PUTs across two devices, extended past the 100-delta
/// snapshot trigger (the leg in `slice4_invariants.rs` runs 90 steps
/// with ~18 syncs and never reaches one snapshot), with a rotating
/// raw-sealed injection every few rounds: a snapshot forked with a
/// sibling delta (FC1), two concurrent snapshots (FC2), and a late
/// delta parented on a pre-snapshot head (FC1-future). Raw sealing
/// stands in for a second device whose pull-and-seal window overlapped
/// the first device's snapshot PUT — the only way concurrent snapshots
/// arise, since a sequential round always pulls first.
///
/// Asserted at quiescence (and after every round, via `must_round`):
/// snapshots were actually reached and a prune actually dropped
/// manifests (the leg cannot pass vacuously), both vaults converge,
/// every appended token survives in a final file or a history
/// recording (appends are never person-deleted, so no exemption), and
/// no note holds a self-conflict callout.
#[test]
#[ignore = "prune root cause"]
#[allow(clippy::too_many_lines)]
fn property_forks_across_snapshots_reach_prune_and_converge() {
    let _g = serial();
    for seed_idx in 0..4u64 {
        two_devices!(
            h, secrets_a, secrets_b, state_a, state_b, rng_a, rng_b, created, session_b, vault_id
        );
        let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
        seed(&vault_a, "a.md", b"header\n\npara\n");
        seed(&vault_a, "keep.md", b"keep header\n");
        seed(&vault_a, "del.md", b"del v1\n");
        let hist_a = RecordingHistory::default();
        let hist_b = RecordingHistory::default();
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
        let mut tokens: Vec<String> = Vec::new();
        let mut token_counter = 0usize;
        let mut head_history: Vec<String> = Vec::new();
        let mut snapshots_seen = false;
        let mut pruned_seen = false;
        macro_rules! note_progress {
            () => {{
                let (deltas, snapshots) = feed_counts(&h, &vault_id);
                snapshots_seen |= snapshots > 1;
                pruned_seen |= manifest_ids_of(&state_a, &vault_id).len() < deltas + snapshots
                    || manifest_ids_of(&state_b, &vault_id).len() < deltas + snapshots;
            }};
        }
        macro_rules! sync_a {
            ($label:expr) => {{
                tick(&h, 2_000);
                let r = must_round(&mut ea, $label);
                if let Some(hd) = r.head {
                    head_history.push(hd.to_string());
                }
                note_progress!();
                r
            }};
        }
        macro_rules! sync_b {
            ($label:expr) => {{
                tick(&h, 2_000);
                let r = must_round(&mut eb, $label);
                if let Some(hd) = r.head {
                    head_history.push(hd.to_string());
                }
                note_progress!();
                r
            }};
        }
        macro_rules! append_token {
            ($vault:expr, $file:expr) => {{
                token_counter += 1;
                let token = format!("PR{seed_idx}-{token_counter:04}");
                let cur = read_text($vault, $file);
                seed($vault, $file, format!("{cur}{token} appended\n").as_bytes());
                tokens.push(token);
            }};
        }
        sync_a!("prune-property seed {seed_idx} A initial round");
        sync_b!("prune-property seed {seed_idx} B initial round");
        // Phase 1: straight chain past the 100-delta snapshot trigger.
        // Each append is synced on BOTH devices before the next, so every
        // round is one-sided (no content merge): two devices appending to
        // the same note between syncs would nest conflict callouts and
        // grow the note quadratically — that shape is the deterministic
        // tests' job, not this leg's.
        for iter in 0..115usize {
            let file = if next(10) < 8 { "a.md" } else { "keep.md" };
            if next(2) == 0 {
                append_token!(&vault_a, file);
                if iter % 37 == 16 {
                    h.arm_data_put_failure(1);
                    let _ = try_round(&mut ea);
                    h.arm_data_put_failure(0);
                }
                sync_a!(&format!("prune-property seed {seed_idx} iter {iter} A"));
                sync_b!(&format!("prune-property seed {seed_idx} iter {iter} B"));
            } else {
                append_token!(&vault_b, file);
                if iter % 41 == 20 {
                    h.arm_data_put_failure(1);
                    let _ = try_round(&mut eb);
                    h.arm_data_put_failure(0);
                }
                sync_b!(&format!("prune-property seed {seed_idx} iter {iter} B"));
                sync_a!(&format!("prune-property seed {seed_idx} iter {iter} A"));
            }
        }
        let (_, snapshot_total) = feed_counts(&h, &vault_id);
        assert!(
            snapshot_total >= 2,
            "prune-property seed {seed_idx}: phase 1 must reach a non-creation snapshot (feed snapshots={snapshot_total})"
        );
        // Phase 2: rotating fork-across-snapshot injections.
        for inj in 0..6u64 {
            sync_a!(&format!(
                "prune-property seed {seed_idx} inj {inj} settle A"
            ));
            sync_b!(&format!(
                "prune-property seed {seed_idx} inj {inj} settle B"
            ));
            let head = head_history.last().expect("a head was recorded").clone();
            let (key, epoch) = (
                ea.session().vault_key.as_bytes().to_vec(),
                ea.session().epoch,
            );
            let st = state_json(&state_a, &format!("state/{vault_id}"));
            let roster = st["roster"].to_string();
            let base_files = st["snapshot"].as_object().unwrap().clone();
            let at = now(&h) + i64::try_from(inj).unwrap_or(0);
            match inj % 3 {
                0 => {
                    let k_entry = put_data(
                        &h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("k{inj} file\n").as_bytes(),
                        100 + inj,
                    );
                    let p_entry = put_data(
                        &h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("p{inj} file\n").as_bytes(),
                        200 + inj,
                    );
                    let mut files = base_files.clone();
                    files.insert(
                        format!("k{inj}.md"),
                        serde_json::from_str(&k_entry).unwrap(),
                    );
                    let k_body = format!(
                        r#"{{"v":1,"key_epoch":{epoch},"at":{at},"device":"x","device_name":"Phone","parents":["{head}"],"files":{},"roster":{roster}}}"#,
                        serde_json::Value::Object(files)
                    );
                    put_snapshot(
                        &h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        &k_body,
                        300 + inj,
                    );
                    let p_body = format!(
                        r#"{{"v":1,"parents":["{head}"],"key_epoch":{epoch},"at":{},"device":"x","device_name":"Tablet","upserts":{{"p{inj}.md":{p_entry}}},"deletes":[]}}"#,
                        at + 1
                    );
                    put_manifest(
                        &h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        &p_body,
                        400 + inj,
                    );
                }
                1 => {
                    token_counter += 1;
                    let token = format!("PR{seed_idx}-{token_counter:04}");
                    let a2_text = format!("{}{token} appended\n", read_text(&vault_a, "a.md"));
                    tokens.push(token);
                    let s1_entry = put_data(
                        &h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("s{inj} file\n").as_bytes(),
                        100 + inj,
                    );
                    let a2_entry = put_data(
                        &h,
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
                            r#"{{"v":1,"key_epoch":{epoch},"at":{at},"device":"x","device_name":"Phone","parents":["{head}"],"files":{},"roster":{roster}}}"#,
                            serde_json::Value::Object(files)
                        );
                        put_snapshot(
                            &h,
                            &ea.session().identity,
                            &key,
                            epoch,
                            vault_id,
                            next_id(),
                            &body,
                            300 + inj,
                        );
                    }
                }
                _ => {
                    let old_head = head_history[1].clone();
                    let p_entry = put_data(
                        &h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        format!("late{inj} file\n").as_bytes(),
                        100 + inj,
                    );
                    let p_body = format!(
                        r#"{{"v":1,"parents":["{old_head}"],"key_epoch":{epoch},"at":{at},"device":"x","device_name":"Tablet","upserts":{{"late{inj}.md":{p_entry}}},"deletes":[]}}"#,
                    );
                    put_manifest(
                        &h,
                        &ea.session().identity,
                        &key,
                        epoch,
                        vault_id,
                        next_id(),
                        &p_body,
                        200 + inj,
                    );
                }
            }
            sync_a!(&format!("prune-property seed {seed_idx} inj {inj} merge A"));
            sync_b!(&format!("prune-property seed {seed_idx} inj {inj} merge B"));
            sync_a!(&format!(
                "prune-property seed {seed_idx} inj {inj} post-prune A"
            ));
            sync_b!(&format!(
                "prune-property seed {seed_idx} inj {inj} post-prune B"
            ));
            for extra in 0..2usize {
                let file = if next(10) < 8 { "a.md" } else { "keep.md" };
                if next(2) == 0 {
                    append_token!(&vault_a, file);
                    sync_a!(&format!(
                        "prune-property seed {seed_idx} inj {inj} extra {extra} A"
                    ));
                    sync_b!(&format!(
                        "prune-property seed {seed_idx} inj {inj} extra {extra} B"
                    ));
                } else {
                    append_token!(&vault_b, file);
                    sync_b!(&format!(
                        "prune-property seed {seed_idx} inj {inj} extra {extra} B"
                    ));
                    sync_a!(&format!(
                        "prune-property seed {seed_idx} inj {inj} extra {extra} A"
                    ));
                }
            }
        }
        for n in 0..4 {
            sync_a!(&format!(
                "prune-property seed {seed_idx} quiesce A round {n}"
            ));
            sync_b!(&format!(
                "prune-property seed {seed_idx} quiesce B round {n}"
            ));
        }
        let (deltas, snapshots) = feed_counts(&h, &vault_id);
        assert!(
            snapshots_seen && snapshots >= 3,
            "prune-property seed {seed_idx}: snapshots not reached (feed snapshots={snapshots})"
        );
        assert!(
            pruned_seen,
            "prune-property seed {seed_idx}: no prune ever dropped a manifest (feed deltas={deltas} snapshots={snapshots})"
        );
        assert_converged(&[&vault_a, &vault_b]);
        for vault in [&vault_a, &vault_b] {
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
        let mut haystack: Vec<u8> = Vec::new();
        for vault in [&vault_a, &vault_b] {
            for p in ls(vault) {
                haystack.extend_from_slice(&read(vault, &p).unwrap_or_default());
            }
        }
        haystack.extend_from_slice(&hist_a.all_bytes());
        haystack.extend_from_slice(&hist_b.all_bytes());
        for token in &tokens {
            assert!(
                haystack.windows(token.len()).any(|w| w == token.as_bytes()),
                "prune-property seed {seed_idx}: lost text: {token} is in no final file and no history recording"
            );
        }
    }
}
