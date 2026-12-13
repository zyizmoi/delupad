//! Two-device sync-engine harness (§7.4 acceptance, slice 4): simulated
//! devices with in-memory vaults and state stores converge through the
//! real engine over a fake `HttpClient` into the slice-2 in-memory server.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use delu_crypt::{BlobId, Kind, VaultId, canonical_request, nonce_text, sign_request};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, MemorySecretStore,
    MemorySyncStateStore, MemoryVault, PortError, PortFuture, RandomSource, SyncStateStore, Vault,
    VaultPath,
};
use delu_sync::client::{Client, ClientConfig, DeviceIdentity, VaultSession};
use delu_sync::engine::{HistoryHook, SyncEngine};
use delu_sync_server::{CreationGate, Limits, MemoryStore, ServerConfig, Store, handle};

const ORIGIN: &str = "https://sync.example";
const NOW: i64 = 1_700_000_000_000;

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

impl HttpClient for FakeHttp {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let server = self.server.clone();
        Box::pin(async move {
            // Fault injection for the kill-resume test: fail the first
            // manifest PUT once, as if the process died mid-publish.
            {
                let guard = server.lock().unwrap();
                if guard.fail_manifest_put.load(Ordering::SeqCst)
                    && request.method == HttpMethod::Put
                    && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 2 || h.kind_byte == 3)
                {
                    guard.fail_manifest_put.store(false, Ordering::SeqCst);
                    return Ok(HttpResponse {
                        status: 500,
                        headers: vec![],
                        body: br#"{"error":{"code":"internal_error","message":"boom"}}"#.to_vec(),
                    });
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
            let mut guard = server.lock().unwrap();
            let FakeServer {
                store,
                config,
                now,
                rng,
                ..
            } = &mut *guard;
            let now = *now.lock().unwrap();
            let response = handle(
                store,
                config,
                delu_sync_server::Request {
                    method,
                    path,
                    headers: request.headers,
                    body: request.body,
                },
                now,
                rng,
            );
            Ok(HttpResponse {
                status: response.status,
                headers: response.headers,
                body: response.body,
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
        let now = Arc::new(Mutex::new(NOW));
        let server = Arc::new(Mutex::new(FakeServer {
            store: MemoryStore::new(),
            config: ServerConfig {
                origin: ORIGIN.into(),
                creation_gate: CreationGate::Open,
                limits: Limits::default(),
                challenge_secret: [7u8; 32],
            },
            now: now.clone(),
            rng: LcgRandom::new(99),
            fail_manifest_put: Arc::new(AtomicBool::new(false)),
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

    fn stored_blob(&self, vault_id: &VaultId, blob: &BlobId) -> Vec<u8> {
        self.server
            .lock()
            .unwrap()
            .store
            .get_blob(vault_id, blob)
            .expect("blob stored")
    }
}

/// One `on_clash` call: (path, local bytes, remote bytes, other device).
type ClashCall = (String, Vec<u8>, Vec<u8>, String);
#[derive(Clone, Default)]
struct RecordingHistory {
    calls: Arc<Mutex<Vec<String>>>,
    clashes: Arc<Mutex<Vec<ClashCall>>>,
}

impl HistoryHook for RecordingHistory {
    fn before_overwrite(&mut self, path: &str, _old_bytes: &[u8]) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("overwrite {path}"));
        Ok(())
    }

    fn before_remove(&mut self, path: &str, _old_bytes: &[u8]) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("remove {path}"));
        Ok(())
    }

    fn on_clash(
        &mut self,
        path: &str,
        local_bytes: &[u8],
        remote_bytes: &[u8],
        other_device: &str,
    ) {
        self.clashes.lock().unwrap().push((
            path.to_string(),
            local_bytes.to_vec(),
            remote_bytes.to_vec(),
            other_device.to_string(),
        ));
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
fn has_conflict_copy(vault: &MemoryVault) -> bool {
    futures::executor::block_on(vault.list(""))
        .unwrap()
        .iter()
        .any(|p| p.as_str().contains("conflict"))
}

fn round<V: Vault + Sync, R: RandomSource + Send>(
    engine: &mut SyncEngine<'_, V, R, RecordingHistory>,
) -> delu_sync::engine::RoundReport {
    futures::executor::block_on(engine.sync_round()).expect("round")
}
#[allow(clippy::too_many_arguments)]
fn engine<'a, R: RandomSource + Send>(
    h: &'a Harness,
    secrets: &'a MemorySecretStore,
    vault: &'a MemoryVault,
    state: &'a MemorySyncStateStore,
    rng: &'a mut R,
    history: RecordingHistory,
    name: &str,
    session: VaultSession,
) -> SyncEngine<'a, MemoryVault, R, RecordingHistory> {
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

/// Pairs B to A's vault over the real QR ceremony, returning B's session.
fn pair_b(
    h: &Harness,
    secrets_a: &MemorySecretStore,
    secrets_b: &MemorySecretStore,
    rng_a: &mut LcgRandom,
    rng_b: &mut LcgRandom,
    session_a: &mut VaultSession,
) -> VaultSession {
    let mut a = h.client(secrets_a, rng_a, "Laptop");
    let invite = futures::executor::block_on(a.open_pairing(session_a)).expect("open pairing");
    let identity_b = futures::executor::block_on(DeviceIdentity::load_or_create(
        secrets_b,
        rng_b,
        session_a.vault_id,
    ))
    .expect("identity b");
    let mut b = h.client(secrets_b, rng_b, "Phone");
    let progress =
        futures::executor::block_on(b.join_pairing(&invite, &identity_b, "Phone")).expect("join");
    let payload =
        futures::executor::block_on(a.poll_pairing_join(session_a, &invite)).expect("poll");
    let head = session_a.head_manifest_id.expect("head");
    futures::executor::block_on(a.approve_pairing(session_a, &invite, &payload, head))
        .expect("approve");
    futures::executor::block_on(b.collect_pairing(&progress, &identity_b)).expect("collect")
}
/// prepare + commit, returning the prepared vault (session head pinned).
fn create_sync<R: RandomSource + Send>(a: &mut Client<'_, R>) -> delu_sync::client::PreparedVault {
    let mut prepared = futures::executor::block_on(a.prepare_vault()).expect("prepare");
    futures::executor::block_on(a.commit_create(&mut prepared)).expect("commit");
    prepared
}

#[test]
fn offline_edits_converge_and_clean_merge() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"start\nmid\nend\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let report = round(&mut ea);
    assert!(
        report.published.is_some(),
        "first round uploads the library"
    );
    let mut eb = engine(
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
    assert_eq!(read_text(&vault_b, "a.md"), "start\nmid\nend\n");
    // Offline edits on both sides, different paragraphs: clean merge.
    seed(&vault_a, "a.md", b"A-TOP\nmid\nend\n");
    seed(&vault_b, "a.md", b"start\nmid\nB-END\n");
    seed(&vault_b, "b.md", b"new from phone\n");
    round(&mut ea);
    round(&mut eb);
    round(&mut ea);
    assert_eq!(read_text(&vault_a, "a.md"), "A-TOP\nmid\nB-END\n");
    assert_eq!(read_text(&vault_a, "b.md"), "new from phone\n");
    assert_eq!(read_text(&vault_b, "a.md"), "A-TOP\nmid\nB-END\n");
}

#[test]
fn concurrent_same_line_clash_at_path() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let hist_a = RecordingHistory::default();
    let hist_b = RecordingHistory::default();
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    seed(&vault_b, "a.md", b"from phone\n");
    round(&mut ea);
    let report_b = round(&mut eb);
    assert!(
        report_b
            .clashes
            .iter()
            .any(|c| c.path == "a.md" && c.first == "from laptop" && c.second == "from phone"),
        "{report_b:?}"
    );
    // The history hook got both whole sides at merge time, byte-exact,
    // with the other device named (the pair snapshot source, §7).
    assert_eq!(
        hist_b.clashes.lock().unwrap().as_slice(),
        [(
            "a.md".to_string(),
            b"from phone\n".to_vec(),
            b"from laptop\n".to_vec(),
            "Laptop".to_string(),
        )],
        "clash hook pair"
    );
    assert!(
        hist_a.clashes.lock().unwrap().is_empty(),
        "the pushing side merged nothing"
    );
    let merged_b = read_text(&vault_b, "a.md");
    assert!(
        merged_b.contains("from laptop") && merged_b.contains("from phone"),
        "{merged_b}"
    );
    assert!(!has_conflict_copy(&vault_b));
    round(&mut ea);
    assert!(!has_conflict_copy(&vault_a));
    assert_eq!(read_text(&vault_a, "a.md"), merged_b);
}

#[test]
fn clash_hook_pair_in_the_other_orientation() {
    // Phone pushes first; Laptop receives. The hook pair must still map
    // local/remote to the right devices, whatever the name order.
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let hist_a = RecordingHistory::default();
    let hist_b = RecordingHistory::default();
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"line\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    seed(&vault_b, "a.md", b"from phone\n");
    round(&mut eb);
    let report_a = round(&mut ea);
    assert!(
        report_a
            .clashes
            .iter()
            .any(|c| c.path == "a.md" && c.first == "from laptop" && c.second == "from phone"),
        "{report_a:?}"
    );
    assert_eq!(
        hist_a.clashes.lock().unwrap().as_slice(),
        [(
            "a.md".to_string(),
            b"from laptop\n".to_vec(),
            b"from phone\n".to_vec(),
            "Phone".to_string(),
        )],
        "clash hook pair, receiving orientation"
    );
    assert!(
        hist_b.clashes.lock().unwrap().is_empty(),
        "the pushing side merged nothing"
    );
    round(&mut eb);
    assert_eq!(read_text(&vault_a, "a.md"), read_text(&vault_b, "a.md"));
}

#[test]
fn edit_beats_delete() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"keep me\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    futures::executor::block_on(vault_a.remove(&VaultPath::new("a.md").unwrap())).unwrap();
    seed(&vault_b, "a.md", b"edited instead\n");
    round(&mut ea);
    let report_b = round(&mut eb);
    assert!(
        report_b
            .conflicts
            .iter()
            .any(|c| c.kind == delu_sync::planner::PlannedConflict::EditedAndDeleted)
    );
    round(&mut ea);
    assert_eq!(read_text(&vault_a, "a.md"), "edited instead\n");
    assert_eq!(read_text(&vault_b, "a.md"), "edited instead\n");
}

/// H2: an emptied local folder (unmounted share, cloud rebuild) must never
/// publish mass deletes. The round refuses, the other device keeps its
/// copies, restore brings the synced copies back, and an explicit override
/// lets one round of deletes through.
#[test]
fn mass_delete_round_is_refused_until_intended_or_restored() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    for i in 0..30 {
        seed(
            &vault_a,
            &format!("note{i:02}.md"),
            format!("note {i}\n").as_bytes(),
        );
    }
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    let empty_a = |vault: &MemoryVault| {
        for i in 0..30 {
            futures::executor::block_on(
                vault.remove(&VaultPath::new(format!("note{i:02}.md")).unwrap()),
            )
            .expect("remove");
        }
    };
    // A's folder comes up empty: the round must refuse, not publish 30 deletes.
    empty_a(&vault_a);
    let refused = futures::executor::block_on(ea.sync_round()).expect_err("emptied folder refuses");
    assert!(
        matches!(
            refused,
            delu_sync::engine::EngineError::MassDeletePaused {
                deletes: 30,
                base: 30
            }
        ),
        "{refused:?}"
    );
    round(&mut eb);
    assert_eq!(read_text(&vault_b, "note00.md"), "note 0\n");
    // Restore discards the local deletions: the synced copies come back.
    let restored = futures::executor::block_on(ea.restore_from_base()).expect("restore");
    assert_eq!(restored, 30);
    assert_eq!(read_text(&vault_a, "note07.md"), "note 7\n");
    round(&mut ea);
    round(&mut eb);
    assert_eq!(read_text(&vault_b, "note29.md"), "note 29\n");
    // Emptied again, with intent this time: one overridden round publishes.
    empty_a(&vault_a);
    assert!(futures::executor::block_on(ea.sync_round()).is_err());
    ea.set_allow_mass_delete(true);
    round(&mut ea);
    round(&mut eb);
    assert!(
        read(&vault_b, "note00.md").is_none(),
        "intended deletes arrived"
    );
}

/// Spec §4 #12 / D2: the empty-scan mass-delete guard's floor is 8 synced
/// paths: at the floor, deleting everything proceeds; past it, an empty
/// scan pauses.
#[test]
fn mass_delete_guard_floor_boundary() {
    fn emptied_round_pauses(notes: usize) -> bool {
        let h = Harness::new();
        let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
        let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
        let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
        let mut rng_a = LcgRandom::new(11);
        let mut rng_b = LcgRandom::new(22);
        for i in 0..notes {
            seed(
                &vault_a,
                &format!("note{i:02}.md"),
                format!("note {i}\n").as_bytes(),
            );
        }
        let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
        let mut created = create_sync(&mut client_a);
        let session_b = pair_b(
            &h,
            &secrets_a,
            &secrets_b,
            &mut rng_a,
            &mut rng_b,
            &mut created.session,
        );
        let mut ea = engine(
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
        let mut eb = engine(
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
        for i in 0..notes {
            futures::executor::block_on(
                vault_a.remove(&VaultPath::new(format!("note{i:02}.md")).unwrap()),
            )
            .expect("remove");
        }
        matches!(
            futures::executor::block_on(ea.sync_round()),
            Err(delu_sync::engine::EngineError::MassDeletePaused { .. })
        )
    }
    assert!(!emptied_round_pauses(8), "at the floor, emptying proceeds");
    assert!(
        emptied_round_pauses(9),
        "past the floor, an empty scan pauses"
    );
}

#[test]
fn jsonl_union_preserves_unknown_event() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let log = ".delu/annotations/note1.jsonl";
    seed(
        &vault_a,
        log,
        b"{\"event_id\":\"a\",\"type\":\"created\",\"at\":1}\n",
    );
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    let unknown = "{\"event_id\":\"z\",\"type\":\"future_thing\",\"weird\":1,\"at\":9}\n";
    seed(&vault_a, log, format!("{{\"event_id\":\"a\",\"type\":\"created\",\"at\":1}}\n{{\"event_id\":\"b\",\"type\":\"replied\",\"at\":2}}\n{unknown}").as_bytes());
    seed(&vault_b, log, b"{\"event_id\":\"a\",\"type\":\"created\",\"at\":1}\n{\"event_id\":\"c\",\"type\":\"edited\",\"at\":3}\n");
    round(&mut ea);
    round(&mut eb);
    round(&mut ea);
    let merged = read_text(&vault_a, log);
    assert!(
        merged.contains("\"a\"") && merged.contains("\"b\"") && merged.contains("\"c\""),
        "{merged}"
    );
    assert!(
        merged.contains(unknown.trim()),
        "unknown event preserved byte-for-byte: {merged}"
    );
    assert_eq!(read_text(&vault_b, log), merged);
}

/// A vault that, once armed, writes "typing" content itself and reports
/// the conditional write as changed — the typing-during-a-round case.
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

#[test]
fn typing_during_round_is_skipped_then_uploads() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let vault_b = MemoryVault::new();
    let vault_a_inner = MemoryVault::new();
    let armed = Arc::new(AtomicBool::new(false));
    let vault_a = TypingVault {
        inner: vault_a_inner,
        armed: armed.clone(),
    };
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a.inner, "a.md", b"v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = SyncEngine::new(
        &h.http,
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
    futures::executor::block_on(ea.sync_round()).expect("round a1");
    let mut eb = engine(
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
    // B edits and publishes; A types locally at the same time.
    seed(&vault_b, "a.md", b"v2 from phone\n");
    round(&mut eb);
    seed(&vault_a.inner, "a.md", b"v3 local typing\n");
    armed.store(true, Ordering::SeqCst);
    let report = futures::executor::block_on(ea.sync_round()).expect("round with typing");
    assert!(
        report.skipped_dirty.contains(&"a.md".to_string()),
        "{report:?}"
    );
    assert_eq!(read_text(&vault_a.inner, "a.md"), "typing during round\n");
    // Next round (disarmed) merges and uploads the typing.
    let report2 = futures::executor::block_on(ea.sync_round()).expect("round 2");
    assert_eq!(report2.skipped_dirty, Vec::<String>::new());
    round(&mut eb);
    let merged = read_text(&vault_b, "a.md");
    assert!(merged.contains("typing during round"), "{merged}");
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

#[test]
fn unknown_manifest_version_stops_push_and_rollback_is_refused() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    // A foreign v99 manifest lands on the server.
    let foreign_blob = BlobId::from_bytes([99; 16]);
    let mut seal_rng = LcgRandom::new(3);
    let foreign = delu_crypt::seal(
        &mut seal_rng,
        ea.session().vault_key.as_bytes(),
        Kind::Manifest,
        1,
        vault_id,
        foreign_blob,
        br#"{"v":99,"parents":[],"key_epoch":1,"at":1,"device":"x","device_name":"x","upserts":{},"deletes":[]}"#,
    )
    .unwrap();
    raw_put(
        &h,
        &ea.session().identity,
        vault_id,
        foreign_blob,
        &foreign,
        NOW,
    );
    seed(&vault_b, "mine.md", b"mine\n");
    let report = round(&mut eb);
    assert!(report.stopped_unknown_version, "{report:?}");
    assert!(report.published.is_none());
    assert_eq!(read_text(&vault_b, "mine.md"), "mine\n", "local edit kept");
    // Rollback: pin a head the presented history does not contain.
    let bad = delu_sync::engine::SyncState {
        head: Some(BlobId::from_bytes([77; 16]).to_string()),
        ..Default::default()
    };
    let bytes = serde_json::to_vec(&bad).unwrap();
    futures::executor::block_on(state_b.put(&format!("state/{vault_id}"), &bytes)).unwrap();
    drop(eb);
    let mut reload = h.client(&secrets_b, &mut rng_b, "Phone");
    let session_b2 = futures::executor::block_on(reload.load_session(vault_id))
        .expect("load")
        .expect("stored session");
    let mut eb2 = engine(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b2,
    );
    assert!(matches!(
        futures::executor::block_on(eb2.sync_round()),
        Err(delu_sync::engine::EngineError::Rollback)
    ));
}

#[test]
fn unknown_manifest_field_survives_next_publish() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let head = ea.session().head_manifest_id.expect("head");
    // A uploads u.md with a data blob, then a delta carrying future fields.
    let u_blob = BlobId::from_bytes([21; 16]);
    let mut seal_rng = LcgRandom::new(4);
    let u_sealed = delu_crypt::seal(
        &mut seal_rng,
        ea.session().vault_key.as_bytes(),
        Kind::DataBlob,
        1,
        vault_id,
        u_blob,
        b"u\n",
    )
    .unwrap();
    raw_put(&h, &ea.session().identity, vault_id, u_blob, &u_sealed, NOW);
    let entry = delu_sync::manifest::ManifestEntry::from_chunks(&[u_blob], b"u\n");
    let mut entry_with_future = entry.clone();
    entry_with_future
        .extra
        .insert("future_entry".into(), serde_json::json!(7));
    let mut delta = delu_sync::manifest::DeltaManifest {
        v: 1,
        parents: vec![head.to_string()],
        key_epoch: 1,
        at: NOW,
        device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
        device_name: "Laptop".into(),
        upserts: std::collections::BTreeMap::from([("u.md".to_string(), entry_with_future)]),
        deletes: vec![],
        extra: serde_json::Map::new(),
    };
    delta
        .extra
        .insert("future_field".into(), serde_json::json!({"x": 1}));
    let m_blob = BlobId::from_bytes([22; 16]);
    let m_sealed = delu_crypt::seal(
        &mut seal_rng,
        ea.session().vault_key.as_bytes(),
        Kind::Manifest,
        1,
        vault_id,
        m_blob,
        &delta.encode(),
    )
    .unwrap();
    raw_put(&h, &ea.session().identity, vault_id, m_blob, &m_sealed, NOW);
    let mut eb = engine(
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
    assert_eq!(read_text(&vault_b, "u.md"), "u\n");
    seed(&vault_b, "b.md", b"b\n");
    let report = round(&mut eb);
    let published = report.published.expect("b publishes");
    let bytes = h.stored_blob(&vault_id, &published);
    let opened = delu_crypt::open(
        ea.session().vault_key.as_bytes(),
        Kind::Manifest,
        vault_id,
        published,
        &bytes,
    )
    .unwrap();
    let decoded = delu_sync::manifest::DeltaManifest::decode(&opened.plaintext).unwrap();
    assert_eq!(decoded.extra["future_field"]["x"], 1);
}

#[test]
fn kill_resume_resends_sealed_manifest_once() {
    let h = Harness::new();
    let secrets_a = MemorySecretStore::new();
    let state_a = MemorySyncStateStore::new();
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let mut ea = engine(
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
    seed(&vault_a, "a.md", b"hello\n");
    h.arm_manifest_failure();
    assert!(futures::executor::block_on(ea.sync_round()).is_err());
    let manifests_after_fail = h
        .server
        .lock()
        .unwrap()
        .store
        .changes(&vault_id, 0, 500)
        .0
        .iter()
        .filter(|c| c.kind == 2)
        .count();
    let report = round(&mut ea);
    assert!(report.published.is_some());
    let manifests_after = h
        .server
        .lock()
        .unwrap()
        .store
        .changes(&vault_id, 0, 500)
        .0
        .iter()
        .filter(|c| c.kind == 2)
        .count();
    assert_eq!(
        manifests_after,
        manifests_after_fail + 1,
        "sealed manifest sent exactly once"
    );
}

#[test]
fn rename_duplicate_id_and_epoch_max() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "note.md", b"---\nid: abc\n---\nbody\n");
    seed(&vault_a, ".delu/format.json", b"{\"epoch\":5}\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    // A renames note.md -> renamed.md (same id line); B edits note.md.
    futures::executor::block_on(vault_a.rename(
        &VaultPath::new("note.md").unwrap(),
        &VaultPath::new("renamed.md").unwrap(),
    ))
    .unwrap();
    seed(
        &vault_b,
        "note.md",
        b"---\nid: abc\n---\nbody edited by phone\n",
    );
    seed(&vault_b, ".delu/format.json", b"{\"epoch\":9}\n");
    round(&mut ea);
    round(&mut eb);
    round(&mut ea);
    // Both paths exist afterwards with the same id (the known rename case).
    assert!(read(&vault_a, "renamed.md").is_some());
    assert_eq!(
        read_text(&vault_a, "note.md"),
        "---\nid: abc\n---\nbody edited by phone\n"
    );
    assert_eq!(read_text(&vault_a, ".delu/format.json"), "{\"epoch\":9}\n");
}

#[test]
fn both_added_identical_no_conflict_copy() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let mut eb = engine(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    seed(&vault_a, "same.md", b"same bytes\n");
    seed(&vault_b, "same.md", b"same bytes\n");
    round(&mut ea);
    round(&mut eb);
    round(&mut ea);
    assert!(!has_conflict_copy(&vault_a) && !has_conflict_copy(&vault_b));
    assert_eq!(read_text(&vault_a, "same.md"), "same bytes\n");
    assert_eq!(read_text(&vault_b, "same.md"), "same bytes\n");
}

#[test]
// Reason: one harness scenario scripted start to finish.
#[allow(clippy::too_many_lines)]
fn bad_sz_skips_one_path_not_the_round() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let vault_id = created.session.vault_id;
    let mut ea = engine(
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
    seed(&vault_a, "ok.md", b"ok\n");
    seed(&vault_a, "big.md", b"small actually\n");
    round(&mut ea);
    // Rewrite big.md's entry on the server with an oversized sz (foreign delta).
    let a_state: delu_sync::engine::SyncState = serde_json::from_slice(
        &futures::executor::block_on(state_a.get(&format!("state/{vault_id}")))
            .unwrap()
            .expect("a state saved"),
    )
    .unwrap();
    let head: BlobId = a_state.head.expect("a head").parse().unwrap();
    let mut delta = delu_sync::manifest::DeltaManifest {
        v: 1,
        parents: vec![head.to_string()],
        key_epoch: 1,
        at: NOW,
        device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
        device_name: "Laptop".into(),
        upserts: std::collections::BTreeMap::new(),
        deletes: vec![],
        extra: serde_json::Map::new(),
    };
    let bad = delta
        .upserts
        .entry("big.md".to_string())
        .or_insert_with(|| {
            delu_sync::manifest::ManifestEntry::from_chunks(
                &[BlobId::from_bytes([31; 16])],
                b"small actually\n",
            )
        });
    bad.sz = 2 * 1024 * 1024 * 1024;
    let mut seal_rng = LcgRandom::new(5);
    let small_blob = BlobId::from_bytes([31; 16]);
    let small_sealed = delu_crypt::seal(
        &mut seal_rng,
        ea.session().vault_key.as_bytes(),
        Kind::DataBlob,
        1,
        vault_id,
        small_blob,
        b"small actually\n",
    )
    .unwrap();
    raw_put(
        &h,
        &ea.session().identity,
        vault_id,
        small_blob,
        &small_sealed,
        NOW,
    );
    let m_blob = BlobId::from_bytes([32; 16]);
    let m_sealed = delu_crypt::seal(
        &mut seal_rng,
        ea.session().vault_key.as_bytes(),
        Kind::Manifest,
        1,
        vault_id,
        m_blob,
        &delta.encode(),
    )
    .unwrap();
    raw_put(&h, &ea.session().identity, vault_id, m_blob, &m_sealed, NOW);
    let mut eb = engine(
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
    assert_eq!(read_text(&vault_b, "ok.md"), "ok\n");
    assert!(
        read(&vault_b, "big.md").is_none(),
        "oversized entry must not materialize"
    );
    let report = round(&mut eb);
    assert!(
        report.skipped_dirty.iter().any(|p| p == "big.md"),
        "{report:?}"
    );
}

#[test]
fn unknown_data_version_skips_path_stops_push() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let vault_id = created.session.vault_id;
    let mut ea = engine(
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
    // A uploads v.md normally, then a foreign delta repoints it at a
    // version-99 envelope (header byte flipped; precheck must skip it).
    seed(&vault_a, "v.md", b"versioned\n");
    seed(&vault_a, "ok.md", b"ok\n");
    round(&mut ea);
    let a_state: delu_sync::engine::SyncState = serde_json::from_slice(
        &futures::executor::block_on(state_a.get(&format!("state/{vault_id}")))
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let head: BlobId = a_state.head.expect("a head").parse().unwrap();
    let entry = a_state.snapshot.get("v.md").expect("v entry").clone();
    let good_blob: BlobId = entry.b[0].parse().unwrap();
    let mut sealed99 = h.stored_blob(&vault_id, &good_blob);
    sealed99[0] = 99;
    let bad_blob = BlobId::from_bytes([42; 16]);
    raw_put(
        &h,
        &ea.session().identity,
        vault_id,
        bad_blob,
        &sealed99,
        NOW,
    );
    let mut bad_entry = entry.clone();
    bad_entry.b = vec![bad_blob.to_string()];
    let delta = delu_sync::manifest::DeltaManifest {
        v: 1,
        parents: vec![head.to_string()],
        key_epoch: 1,
        at: NOW,
        device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
        device_name: "Laptop".into(),
        upserts: std::collections::BTreeMap::from([("v.md".to_string(), bad_entry)]),
        deletes: vec![],
        extra: serde_json::Map::new(),
    };
    let mut seal_rng = LcgRandom::new(6);
    let m_blob = BlobId::from_bytes([43; 16]);
    let m_sealed = delu_crypt::seal(
        &mut seal_rng,
        ea.session().vault_key.as_bytes(),
        Kind::Manifest,
        1,
        vault_id,
        m_blob,
        &delta.encode(),
    )
    .unwrap();
    raw_put(&h, &ea.session().identity, vault_id, m_blob, &m_sealed, NOW);
    let mut eb = engine(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    let report = round(&mut eb);
    assert!(report.stopped_unknown_version, "{report:?}");
    assert!(report.published.is_none(), "push stopped: {report:?}");
    assert!(
        report.skipped_dirty.iter().any(|p| p == "v.md"),
        "{report:?}"
    );
    assert_eq!(read_text(&vault_b, "ok.md"), "ok\n");
    assert!(read(&vault_b, "v.md").is_none());
}

#[test]
fn resend_then_local_edit_merges_without_self_conflict() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "n.md", b"top\nmid\nend\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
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
    let mut eb = engine(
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
    seed(&vault_a, "n.md", b"TOP-A\nmid\nend\n");
    h.arm_manifest_failure();
    assert!(futures::executor::block_on(ea.sync_round()).is_err());
    // Edit again (disjoint line) before the retry round.
    seed(&vault_a, "n.md", b"TOP-A\nmid\nEND-A2\n");
    let report = round(&mut ea);
    assert!(
        report.conflicts.is_empty(),
        "no self-conflict after resend: {report:?}"
    );
    assert_eq!(read_text(&vault_a, "n.md"), "TOP-A\nmid\nEND-A2\n");
    round(&mut eb);
    assert_eq!(read_text(&vault_b, "n.md"), "TOP-A\nmid\nEND-A2\n");
    assert!(!has_conflict_copy(&vault_a) && !has_conflict_copy(&vault_b));
}

#[test]
fn two_devices_merge_same_fork_converge() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "n.md", b"one\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = engine(
        &h,
        &secrets_a,
        &vault_a,
        &state_a,
        &mut rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    let mut eb = engine(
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
    // Both fork from the same head in the same round window.
    seed(&vault_a, "n.md", b"one\nA line\n");
    seed(&vault_b, "n.md", b"one\nB line\n");
    let ra = round(&mut ea);
    let rb = round(&mut eb);
    let _ = (ra, rb);
    round(&mut ea);
    round(&mut eb);
    round(&mut ea);
    assert_eq!(read_text(&vault_a, "n.md"), read_text(&vault_b, "n.md"));
}

/// A vault that fails one armed write with an IO error (kill mid-apply).
struct FailOnceVault {
    inner: MemoryVault,
    armed: Arc<AtomicBool>,
    target: String,
}

impl Vault for FailOnceVault {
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
            if path.as_str() == self.target && self.armed.swap(false, Ordering::SeqCst) {
                return Err(PortError::Io("simulated kill mid-apply".into()));
            }
            self.inner
                .write_if_unchanged(path, expected_hash, bytes)
                .await
        })
    }
}

#[test]
// Reason: one harness scenario scripted start to finish.
#[allow(clippy::too_many_lines)]
fn kill_mid_apply_never_doubles_clash() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let vault_b = MemoryVault::new();
    let vault_a_inner = MemoryVault::new();
    let armed = Arc::new(AtomicBool::new(false));
    let vault_a = FailOnceVault {
        inner: vault_a_inner,
        armed: armed.clone(),
        target: "a.md".into(),
    };
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a.inner, "a.md", b"v1\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let session_b = pair_b(
        &h,
        &secrets_a,
        &secrets_b,
        &mut rng_a,
        &mut rng_b,
        &mut created.session,
    );
    let mut ea = SyncEngine::new(
        &h.http,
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
    futures::executor::block_on(ea.sync_round()).expect("round a1");
    let mut eb = engine(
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
    // Both edit the same line: B publishes, A rounds with a kill on the write.
    seed(&vault_a.inner, "a.md", b"from laptop\n");
    seed(&vault_b, "a.md", b"from phone\n");
    round(&mut eb);
    armed.store(true, Ordering::SeqCst);
    let killed = futures::executor::block_on(ea.sync_round())
        .expect("IO kill mid-apply skips dirty instead of aborting (FI5)");
    assert!(
        killed
            .skip_reasons
            .iter()
            .any(|r| r.path == "a.md" && r.reason == delu_sync::engine::SkipReason::UnwritablePath),
        "a.md skipped as unwritable after the kill: {killed:?}"
    );
    // Restart (fresh engine over the same stores/vault): the intent for
    // a.md is still journaled; the retry must not double the conflict copy.
    drop(ea);
    let mut client_a2 = h.client(&secrets_a, &mut rng_a, "Laptop");
    let loaded = futures::executor::block_on(client_a2.load_session(vault_id))
        .expect("load")
        .expect("session survives kill");
    let mut ea2 = SyncEngine::new(
        &h.http,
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
        loaded,
        false,
    );
    let report = round(&mut ea2);
    assert!(report.published.is_some(), "{report:?}");
    round(&mut eb);
    let copies_a = futures::executor::block_on(vault_a.inner.list(""))
        .unwrap()
        .iter()
        .filter(|p| p.as_str().contains("conflict"))
        .count();
    assert_eq!(
        copies_a,
        0,
        "no conflict copies for text after kill-resume; files={:?}",
        futures::executor::block_on(vault_a.inner.list(""))
            .unwrap()
            .iter()
            .map(|p| p.as_str().to_string())
            .collect::<Vec<_>>()
    );
    assert!(
        report.clashes.iter().any(|c| c.path == "a.md"),
        "clash recorded on the resume round: {report:?}"
    );
    assert_eq!(
        read_text(&vault_a.inner, "a.md"),
        read_text(&vault_b, "a.md")
    );
}

#[test]
fn snapshot_publish_prunes_sealed_ancestors() {
    let h = Harness::new();
    let (secrets_a, _secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, _state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let vault_a = MemoryVault::new();
    let mut rng_a = LcgRandom::new(11);
    seed(&vault_a, "a.md", b"v0\n");
    let mut client_a = h.client(&secrets_a, &mut rng_a, "Laptop");
    let created = create_sync(&mut client_a);
    let vault_id = created.session.vault_id;
    let creator_head = created.session.head_manifest_id.expect("creator head");
    let mut ea = engine(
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
    let mut seal_rng = LcgRandom::new(77);
    // Craft a 100-delta chain on the server so the next publish snapshots.
    let mut parent: BlobId = {
        let st: delu_sync::engine::SyncState = serde_json::from_slice(
            &futures::executor::block_on(state_a.get(&format!("state/{vault_id}")))
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        st.head.expect("a head").parse().unwrap()
    };
    for i in 0..100u8 {
        let delta = delu_sync::manifest::DeltaManifest {
            v: 1,
            parents: vec![parent.to_string()],
            key_epoch: 1,
            at: NOW + i64::from(i),
            device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
            device_name: "Laptop".into(),
            upserts: std::collections::BTreeMap::new(),
            deletes: vec![],
            extra: serde_json::Map::new(),
        };
        let m_blob = BlobId::from_bytes([60u8.wrapping_add(i); 16]);
        let m_sealed = delu_crypt::seal(
            &mut seal_rng,
            ea.session().vault_key.as_bytes(),
            Kind::Manifest,
            1,
            vault_id,
            m_blob,
            &delta.encode(),
        )
        .unwrap();
        raw_put(&h, &ea.session().identity, vault_id, m_blob, &m_sealed, NOW);
        parent = m_blob;
    }
    seed(&vault_a, "a.md", b"v1\n");
    let report = round(&mut ea);
    let published = report.published.expect("snapshot published");
    let bytes = h.stored_blob(&vault_id, &published);
    let opened = delu_crypt::open(
        ea.session().vault_key.as_bytes(),
        Kind::SnapshotManifest,
        vault_id,
        published,
        &bytes,
    )
    .expect("snapshot opens");
    let snap = delu_sync::manifest::SnapshotManifest::decode(&opened.plaintext).unwrap();
    assert!(!snap.parents.is_empty(), "snapshot names its parents");
    round(&mut ea);
    // The creator snapshot's sealed bytes are pruned from local state.
    assert!(
        futures::executor::block_on(state_a.get(&format!("sealed/{vault_id}/{creator_head}")))
            .unwrap()
            .is_none()
    );
}
