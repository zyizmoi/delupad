//! Two-device sync-engine harness (§7.4 acceptance, slice 4): simulated
//! devices with in-memory vaults and state stores converge through the
//! real engine over a fake `HttpClient` into the slice-2 in-memory server.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use delu_crypt::{BlobId, Kind, VaultId, canonical_request, nonce_text, sign_request};
use delu_ports::{
    Clock, HttpClient, HttpMethod, HttpRequest, HttpResponse, MemorySecretStore,
    MemorySyncStateStore, MemoryVault, PortError, PortFuture, RandomSource, SyncStateStore, Vault,
    VaultPath,
};
use delu_sync::client::{Client, ClientConfig, DeviceIdentity, VaultSession};
use delu_sync::engine::{HistoryHook, LibraryDevices, SyncEngine};
use delu_sync_server::{CreationGate, Limits, MemoryStore, ServerConfig, Store, handle};
use futures::FutureExt as _;

const ORIGIN: &str = "https://sync.example";
const NOW: i64 = 1_700_000_000_000;

fn b64(bytes: &[u8]) -> String {
    delu_crypt::b64_encode(bytes)
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "engine_harness/arrivals.rs"]
mod arrivals;
#[path = "engine_harness/clash_names.rs"]
mod clash_names;
#[cfg(not(target_arch = "wasm32"))]
#[path = "engine_harness/joining.rs"]
mod joining;
#[path = "engine_harness/one_name.rs"]
mod one_name;
#[cfg(not(target_arch = "wasm32"))]
#[path = "engine_harness/real_server.rs"]
mod real_server;
#[path = "engine_harness/removal_views.rs"]
mod removal_views;
#[path = "engine_harness/rotation.rs"]
mod rotation;
#[path = "engine_harness/second_folder.rs"]
mod second_folder;
#[path = "engine_harness/server_restore.rs"]
mod server_restore;

struct FakeClock {
    now: Arc<Mutex<i64>>,
}

impl Clock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.now.lock().unwrap()
    }
}

/// Something that happens on the server between two requests.
type Hook = Box<dyn FnOnce(&mut MemoryStore) + Send>;

#[allow(
    clippy::struct_excessive_bools,
    reason = "each switch of the fake server is set on its own by a scene"
)]
struct FakeServer {
    store: MemoryStore,
    config: ServerConfig,
    now: Arc<Mutex<i64>>,
    rng: LcgRandom,
    /// Which manifest from now on is refused, counted from 1; 0 for none.
    fail_manifest_put: Arc<AtomicUsize>,
    /// A server with no room left refuses every PUT with 507.
    full: Arc<AtomicBool>,
    /// Every request that reached the server.
    requests: usize,
    /// Files the server fails on, as one that is unwell does.
    broken: Vec<BlobId>,
    /// Summary manifests sent to the server.
    summaries: usize,
    /// How often the change feed was asked for from its start.
    feeds_from_start: usize,
    /// Reads of one blob by id, and reads of several in one reply.
    single_reads: usize,
    batch_reads: usize,
    /// A dishonest server: what it does to the reply to a batched read.
    bend: Option<Bend>,
    /// How long each request takes to arrive, for a measurement.
    delay: Option<std::time::Duration>,
    /// Manifest PUTs are answered with this status and code instead.
    refuse_manifests: Option<(u16, &'static str)>,
    /// Removals (`POST /epochs`) fail while set.
    refuse_removals: bool,
    /// Recover (`POST /devices/recovery`) fails while set.
    refuse_recovery: bool,
    /// The next recovery is carried out and its reply never arrives.
    lose_recovery_reply: bool,
    /// A dishonest server: this device is left out of the device listing.
    hidden_device: Option<String>,
    /// A dishonest server: this device is listed, enrolled or not.
    extra_device: Option<String>,
    /// A dishonest server: these are shown as the key records, whatever the
    /// store holds.
    shown_records: Option<Vec<Vec<u8>>>,
    /// A dishonest server: these are left out of the change feed, and still
    /// answered by id.
    hidden_rows: Vec<BlobId>,
    /// A dishonest server: what a read of one of these by id is answered with,
    /// `None` for not there.
    served: Vec<(BlobId, Option<Vec<u8>>)>,
    /// Run once on the store just before the next removal reaches it.
    before_removal: Option<Hook>,
    /// Run once on the store just after the next reply with key records.
    after_records: Option<Hook>,
    /// A server from before key records: its change feed names no key.
    old_server: bool,
    /// The next removal is carried out and its reply never arrives.
    lose_removal_reply: bool,
    /// The next manifest is stored and its reply never arrives.
    lose_manifest_reply: bool,
    /// The next manifest is stored and answered with a 500.
    fail_stored_manifest: bool,
    /// The next read of the change feed is answered with a 500.
    fail_feed_read: bool,
    /// The recovery public key a dishonest server says the vault was made
    /// with.
    shown_recovery: Option<[u8; 32]>,
    /// The wrap key a dishonest server says a device registered: the device's
    /// fingerprint, and the key.
    shown_wrap_key: Option<(String, [u8; 32])>,
    /// When set, requests go there over loopback instead: a real server
    /// over its data folder.
    real: Option<std::net::SocketAddr>,
    /// A dishonest server: each device reads a change feed of its own.
    views: Option<removal_views::Views>,
}

/// What a dishonest server does to the reply to a batched read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bend {
    /// The second entry is not there.
    LeaveOut,
    /// The first entry comes twice.
    Repeat,
    /// The first two entries change places.
    SwapEntries,
    /// The first two ids keep their places and get each other's bytes.
    SwapBytes,
    /// One more entry, for a blob that was not asked for.
    Add,
    /// An empty reply.
    Nothing,
    /// The last entry stops before its end.
    CutShort,
    /// One byte of every blob is not what was stored.
    Spoil,
    /// Every blob is said to be missing.
    AllAbsent,
    /// Honest, but never more than one entry: the client asks again each time.
    OneByOne,
    /// These two are said to be missing, and the rest is honest.
    Gone([BlobId; 2]),
}

impl Bend {
    fn apply(self, reply: &[u8]) -> Vec<u8> {
        let mut entries: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
        let mut left = reply;
        while !left.is_empty() {
            let (id, after) = left.split_at(16);
            let (length, after) = after.split_at(4);
            let length = u32::from_le_bytes(length.try_into().unwrap());
            let (bytes, after) = match length {
                u32::MAX => (None, after),
                n => {
                    let (bytes, after) = after.split_at(n as usize);
                    (Some(bytes.to_vec()), after)
                }
            };
            entries.push((id.to_vec(), bytes));
            left = after;
        }
        let two = entries.len() > 1;
        match self {
            Self::LeaveOut if two => drop(entries.remove(1)),
            Self::Repeat => entries.insert(0, entries[0].clone()),
            Self::SwapEntries if two => entries.swap(0, 1),
            Self::SwapBytes if two => {
                let (first, others) = entries.split_at_mut(1);
                std::mem::swap(&mut first[0].1, &mut others[0].1);
            }
            Self::Add => entries.push((vec![0xEE; 16], Some(b"extra".to_vec()))),
            Self::Nothing => entries.clear(),
            Self::Spoil => {
                for bytes in entries.iter_mut().filter_map(|e| e.1.as_mut()) {
                    *bytes.last_mut().unwrap() ^= 1;
                }
            }
            Self::AllAbsent => entries.iter_mut().for_each(|e| e.1 = None),
            Self::OneByOne => entries.truncate(1),
            Self::Gone(lost) => {
                for entry in &mut entries {
                    if lost.iter().any(|blob| entry.0 == blob.as_bytes()) {
                        entry.1 = None;
                    }
                }
            }
            _ => {}
        }
        let mut out = Vec::new();
        for (id, bytes) in entries {
            out.extend(id);
            let length = bytes
                .as_ref()
                .map_or(u32::MAX, |b| u32::try_from(b.len()).unwrap());
            out.extend(length.to_le_bytes());
            out.extend(bytes.unwrap_or_default());
        }
        if self == Self::CutShort {
            out.pop();
        }
        out
    }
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
    // Reason: the faults a test asks for, one after another.
    #[allow(clippy::too_many_lines)]
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let server = self.server.clone();
        Box::pin(async move {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let real = server.lock().unwrap().real;
                if let Some(addr) = real {
                    return real_server::send(addr, &request);
                }
            }
            // Fault injection for the kill-resume tests: fail one manifest
            // PUT, as if the process died mid-publish.
            {
                let guard = server.lock().unwrap();
                let left = guard.fail_manifest_put.load(Ordering::SeqCst);
                if left > 0
                    && request.method == HttpMethod::Put
                    && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 2 || h.kind_byte == 3)
                {
                    guard.fail_manifest_put.store(left - 1, Ordering::SeqCst);
                    if left == 1 {
                        return Ok(HttpResponse {
                            status: 500,
                            headers: vec![],
                            body: br#"{"error":{"code":"internal_error","message":"boom"}}"#
                                .to_vec(),
                        });
                    }
                }
            }
            // As a server with no room: the root of a removal is still taken.
            if request.method == HttpMethod::Put
                && server.lock().unwrap().full.load(Ordering::SeqCst)
                && !matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == Kind::RootManifest.byte())
            {
                return Ok(HttpResponse {
                    status: 507,
                    headers: vec![],
                    body: br#"{"error":{"code":"storage_full","message":"full"}}"#.to_vec(),
                });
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
            let delay = server.lock().unwrap().delay;
            if let Some(delay) = delay {
                std::thread::sleep(delay);
            }
            let mut guard = server.lock().unwrap();
            let bend = guard.bend;
            let shown = guard.shown_records.clone();
            let old_server = guard.old_server;
            let shown_recovery = guard.shown_recovery;
            let shown_wrap_key = guard.shown_wrap_key.clone();
            let method_is_removal = method == "POST" && path.ends_with("/epochs");
            if method == "GET"
                && path.contains("/epochs?")
                && let Some(records) = &shown
            {
                let rows: Vec<serde_json::Value> = (2u16..)
                    .zip(records)
                    .map(|(epoch, record)| {
                        serde_json::json!({ "epoch": epoch, "record": b64(record) })
                    })
                    .collect();
                return Ok(HttpResponse {
                    status: 200,
                    headers: vec![("X-Delu-Sync-Version".into(), "1".into())],
                    body: serde_json::json!({ "epoch": records.len() + 1, "records": rows })
                        .to_string()
                        .into_bytes(),
                });
            }
            if old_server && path.contains("/epochs") {
                return Ok(HttpResponse {
                    status: 404,
                    headers: vec![],
                    body: br#"{"error":{"code":"not_found","message":"Not found."}}"#.to_vec(),
                });
            }
            if guard.refuse_removals && method == "POST" && path.ends_with("/epochs") {
                return Ok(HttpResponse {
                    status: 500,
                    headers: vec![],
                    body: br#"{"error":{"code":"internal_error","message":"boom"}}"#.to_vec(),
                });
            }
            if guard.refuse_recovery && method == "POST" && path.ends_with("/devices/recovery") {
                return Ok(HttpResponse {
                    status: 500,
                    headers: vec![],
                    body: br#"{"error":{"code":"internal_error","message":"boom"}}"#.to_vec(),
                });
            }
            if method_is_removal && let Some(hook) = guard.before_removal.take() {
                hook(&mut guard.store);
            }
            if method == "GET"
                && guard
                    .broken
                    .iter()
                    .any(|blob| path.ends_with(&format!("/blobs/{blob}")))
            {
                return Ok(HttpResponse {
                    status: 500,
                    headers: vec![],
                    body: br#"{"error":{"code":"internal_error","message":"boom"}}"#.to_vec(),
                });
            }
            if method == "GET"
                && let Some((_, bytes)) = guard
                    .served
                    .iter()
                    .find(|(blob, _)| path.ends_with(&format!("/blobs/{blob}")))
            {
                return Ok(match bytes {
                    Some(bytes) => HttpResponse {
                        status: 200,
                        headers: vec![("X-Delu-Sync-Version".into(), "1".into())],
                        body: bytes.clone(),
                    },
                    None => HttpResponse {
                        status: 404,
                        headers: vec![],
                        body: br#"{"error":{"code":"not_found","message":"Not found."}}"#.to_vec(),
                    },
                });
            }
            let records_read = method == "GET" && path.contains("/epochs?");
            let device = request
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("x-delu-device"))
                .map_or_else(String::new, |(_, value)| value.clone());
            let hidden: Vec<String> = guard.hidden_rows.iter().map(ToString::to_string).collect();
            let method_is_listing = method == "GET" && path.ends_with("/devices");
            let FakeServer {
                store,
                config,
                now,
                rng,
                requests,
                summaries,
                feeds_from_start,
                single_reads,
                batch_reads,
                refuse_manifests,
                ..
            } = &mut *guard;
            *requests += 1;
            if method == "GET" && path.contains("/blobs/") {
                *single_reads += 1;
            }
            if path.ends_with("/blobs:get") {
                *batch_reads += 1;
            }
            if path.contains("/changes?since=0&") {
                *feeds_from_start += 1;
            }
            let now = *now.lock().unwrap();
            let refusal = refuse_manifests.filter(|_| {
                method == "PUT"
                    && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 2 || h.kind_byte == 3)
            });
            if let Some((status, code)) = refusal {
                return Ok(HttpResponse {
                    status,
                    headers: vec![],
                    body: format!(r#"{{"error":{{"code":"{code}","message":"no"}}}}"#).into_bytes(),
                });
            }
            let is_manifest_put = method == "PUT"
                && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 2 || h.kind_byte == 3);
            if method == "PUT"
                && matches!(delu_crypt::parse_header(&request.body), Ok(h) if h.kind_byte == 3 || h.kind_byte == 5)
            {
                *summaries += 1;
            }
            let response = handle(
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
            );
            if records_read && let Some(hook) = guard.after_records.take() {
                hook(&mut guard.store);
            }
            let lose_manifest = guard.lose_manifest_reply && is_manifest_put;
            if lose_manifest {
                guard.lose_manifest_reply = false;
                return Err(PortError::Io("the reply was lost".into()));
            }
            let is_feed_read = path.contains("/changes?") && path.ends_with("limit=500");
            if (is_manifest_put && std::mem::take(&mut guard.fail_stored_manifest))
                || (is_feed_read && std::mem::take(&mut guard.fail_feed_read))
            {
                return Ok(HttpResponse {
                    status: 500,
                    headers: vec![],
                    body: br#"{"error":{"code":"internal_error","message":"boom"}}"#.to_vec(),
                });
            }
            if method_is_removal && std::mem::take(&mut guard.lose_removal_reply) {
                return Err(PortError::Io("the reply was lost".into()));
            }
            if path.ends_with("/devices/recovery") && std::mem::take(&mut guard.lose_recovery_reply)
            {
                // A later challenge is another one: it is the server's time.
                *guard.now.lock().unwrap() += 1;
                return Err(PortError::Io("the reply was lost".into()));
            }
            let mut body = response.body;
            let FakeServer { store, views, .. } = &mut *guard;
            if response.status == 200
                && let Some(views) = views
            {
                body = views.page(store, &device, &path, body);
            }
            if let Some(bend) = bend
                && path.ends_with("/blobs:get")
                && response.status == 200
            {
                body = bend.apply(&body);
            }
            if path.ends_with("/slot")
                && let Some(lie) = shown_recovery
                && let Ok(mut reply) = serde_json::from_slice::<serde_json::Value>(&body)
                && let Some(fields) = reply.as_object_mut()
            {
                fields.insert("recovery_pub".into(), b64(&lie).into());
                body = reply.to_string().into_bytes();
            }
            if method_is_listing
                && let Some((device, lie)) = &shown_wrap_key
                && let Ok(mut reply) = serde_json::from_slice::<serde_json::Value>(&body)
                && let Some(rows) = reply["devices"].as_array_mut()
            {
                for row in rows
                    .iter_mut()
                    .filter(|row| row["fingerprint"] == device.as_str())
                {
                    row["x25519_pub"] = b64(lie).into();
                }
                body = reply.to_string().into_bytes();
            }
            if method_is_listing
                && (guard.hidden_device.is_some() || guard.extra_device.is_some())
                && let Ok(mut reply) = serde_json::from_slice::<serde_json::Value>(&body)
                && let Some(rows) = reply["devices"].as_array_mut()
            {
                if let Some(device) = &guard.hidden_device {
                    rows.retain(|row| row["fingerprint"] != device.as_str());
                }
                if let Some(device) = &guard.extra_device {
                    rows.push(serde_json::json!({ "fingerprint": device }));
                }
                body = reply.to_string().into_bytes();
            }
            if path.contains("/changes?")
                && !hidden.is_empty()
                && let Ok(mut page) = serde_json::from_slice::<serde_json::Value>(&body)
                && let Some(rows) = page["changes"].as_array_mut()
            {
                rows.retain(|row| !hidden.iter().any(|id| row["blob_id"] == id.as_str()));
                body = page.to_string().into_bytes();
            }
            if path.contains("/changes?")
                && (shown.is_some() || old_server)
                && let Ok(mut page) = serde_json::from_slice::<serde_json::Value>(&body)
                && let Some(fields) = page.as_object_mut()
            {
                if let Some(last) = shown.as_ref().and_then(|records| records.last()) {
                    fields.insert("record".into(), delu_crypt::sha256_hex(last).into());
                }
                if old_server {
                    fields.remove("epoch");
                    fields.remove("record");
                }
                body = page.to_string().into_bytes();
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
            fail_manifest_put: Arc::new(AtomicUsize::new(0)),
            full: Arc::new(AtomicBool::new(false)),
            requests: 0,
            feeds_from_start: 0,
            single_reads: 0,
            batch_reads: 0,
            bend: None,
            delay: None,
            refuse_manifests: None,
            refuse_removals: false,
            refuse_recovery: false,
            lose_recovery_reply: false,
            hidden_device: None,
            extra_device: None,
            shown_records: None,
            summaries: 0,
            broken: Vec::new(),
            hidden_rows: Vec::new(),
            served: Vec::new(),
            shown_recovery: None,
            shown_wrap_key: None,
            old_server: false,
            lose_removal_reply: false,
            lose_manifest_reply: false,
            fail_stored_manifest: false,
            fail_feed_read: false,
            before_removal: None,
            after_records: None,
            real: None,
            views: None,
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
        self.refuse_nth_manifest(1);
    }

    /// Refuses the `nth` manifest from now on, counted from 1. In a round that
    /// first sends a manifest left from before, the second is its merge.
    fn refuse_nth_manifest(&self, nth: usize) {
        self.server
            .lock()
            .unwrap()
            .fail_manifest_put
            .store(nth, Ordering::SeqCst);
    }

    fn disarm_manifest_failure(&self) {
        self.refuse_nth_manifest(0);
    }

    /// A copy of everything the server holds, as a backup of its folder is.
    fn backup(&self) -> MemoryStore {
        self.server.lock().unwrap().store.clone()
    }

    /// Puts an older copy back: the server has gone back in time.
    fn restore(&self, backup: &MemoryStore) {
        self.server.lock().unwrap().store = backup.clone();
    }

    fn set_full(&self, full: bool) {
        self.server
            .lock()
            .unwrap()
            .full
            .store(full, Ordering::SeqCst);
    }

    fn refuse_manifests(&self, answer: Option<(u16, &'static str)>) {
        self.server.lock().unwrap().refuse_manifests = answer;
    }

    fn requests(&self) -> usize {
        self.server.lock().unwrap().requests
    }

    fn feeds_from_start(&self) -> usize {
        self.server.lock().unwrap().feeds_from_start
    }

    /// Moves the clock on, so a long run of rounds stays under the
    /// server's per-minute limits.
    fn wait_a_minute(&self) {
        *self.clock.now.lock().unwrap() += 60_001;
    }

    fn changes(&self, vault_id: &VaultId) -> usize {
        self.server.lock().unwrap().store.change_count(vault_id)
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

/// One `after_clash_write` call: (what the note read, what it reads now, the devices).
type ClashWrite = (String, String, LibraryDevices);
/// A note holding this cannot have a version kept, as on a full disk.
const NO_VERSION: &str = "no version of this can be kept";

/// One `on_clash` call: (path, local bytes, remote bytes, other device).
type ClashCall = (String, Vec<u8>, Vec<u8>, String);
#[derive(Clone, Default)]
struct RecordingHistory {
    calls: Arc<Mutex<Vec<String>>>,
    /// What a note held before each write or removal: its version history.
    replaced: Arc<Mutex<Vec<String>>>,
    clashes: Arc<Mutex<Vec<ClashCall>>>,
    written: Arc<Mutex<Vec<ClashWrite>>>,
    /// Set where links follow a note given another name, as the library has them.
    links: Option<MemoryVault>,
    /// The disk whose file numbers answer which note each file is. Unset: a host that does
    /// not know.
    numbers: Option<MemoryVault>,
    /// Keeps [`Self::numbers`] unset: this device's host does not know.
    unknowing: bool,
    /// How often the engine asked which note each file is.
    asked: Arc<Mutex<usize>>,
    /// Done once, after the scan and before the next answer.
    meanwhile: Arc<Mutex<Option<Meanwhile>>>,
    /// The host's ids that are another now, as when the library changes a note's id.
    renamed_ids: Arc<Mutex<std::collections::BTreeMap<String, String>>>,
    /// Set: the host's whole answer, whatever the disk holds now.
    answers: Arc<Mutex<Option<std::collections::BTreeMap<String, String>>>>,
}

type Meanwhile = Box<dyn FnOnce() + Send>;

/// The memory disk under a test's vault, whose file numbers the test host answers with.
trait Disk {
    fn disk(&self) -> &MemoryVault;
}

impl Disk for MemoryVault {
    fn disk(&self) -> &MemoryVault {
        self
    }
}

impl HistoryHook for RecordingHistory {
    fn note_ids(&mut self) -> Result<Option<std::collections::BTreeMap<String, String>>, String> {
        *self.asked.lock().unwrap() += 1;
        if let Some(meanwhile) = self.meanwhile.lock().unwrap().take() {
            meanwhile();
        }
        if let Some(said) = self.answers.lock().unwrap().clone() {
            return Ok(Some(said));
        }
        let renamed = self.renamed_ids.lock().unwrap();
        Ok(self.numbers.as_ref().map(|vault| {
            let mut ids = vault.numbers();
            for id in ids.values_mut() {
                if let Some(now) = renamed.get(id) {
                    id.clone_from(now);
                }
            }
            ids
        }))
    }

    fn after_rename(&mut self, from: &str, to: &str, renamed: bool) {
        let Some(vault) = self.links.as_ref().filter(|_| renamed) else {
            return;
        };
        let link = |path: &str| {
            let name = path.rsplit('/').next().unwrap_or(path);
            format!("[[{}]]", name.trim_end_matches(".md"))
        };
        // A round is already running: nothing here may start another executor.
        let files = vault
            .list("")
            .now_or_never()
            .expect("in memory")
            .expect("lists");
        for path in files {
            let text = vault.get_string(path.as_str()).unwrap_or_default();
            if text.contains(&link(from)) {
                let linked = text.replace(&link(from), &link(to));
                vault.put(path.as_str(), &linked).expect("linked");
            }
        }
    }

    fn before_overwrite(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("overwrite {path}"));
        let old = String::from_utf8_lossy(old_bytes).into_owned();
        if old.contains(NO_VERSION) {
            return Err("no room for a version".to_owned());
        }
        self.replaced.lock().unwrap().push(old);
        Ok(())
    }

    fn before_remove(&mut self, path: &str, old_bytes: &[u8]) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("remove {path}"));
        let old = String::from_utf8_lossy(old_bytes).into_owned();
        self.replaced.lock().unwrap().push(old);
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

    fn after_clash_write(
        &mut self,
        _path: &str,
        old_bytes: &[u8],
        new_bytes: &[u8],
        devices: &LibraryDevices,
    ) {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        self.written
            .lock()
            .unwrap()
            .push((text(old_bytes), text(new_bytes), devices.clone()));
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
fn engine<'a, V: Vault + Sync + Disk, R: RandomSource + Send>(
    h: &'a Harness,
    secrets: &'a MemorySecretStore,
    vault: &'a V,
    state: &'a (dyn SyncStateStore + Send + Sync),
    rng: &'a mut R,
    history: RecordingHistory,
    name: &str,
    session: VaultSession,
) -> SyncEngine<'a, V, R, RecordingHistory> {
    let mut history = history;
    if !history.unknowing && history.numbers.is_none() {
        history.numbers = Some(vault.disk().clone());
    }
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
    let head = session_a.head_manifest_id.expect("head");
    pair_b_with_head(h, secrets_a, secrets_b, rng_a, rng_b, session_a, head)
}

/// [`pair_b`] with the head A signs into the wrap.
fn pair_b_with_head(
    h: &Harness,
    secrets_a: &MemorySecretStore,
    secrets_b: &MemorySecretStore,
    rng_a: &mut LcgRandom,
    rng_b: &mut LcgRandom,
    session_a: &mut VaultSession,
    head: BlobId,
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
    ea.set_allow_mass_delete(true); // deleting the only note is meant here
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

/// Everything two paired devices keep between rounds, owned by the test.
/// A new name travels with the next round, and the device that approved this one,
/// which still holds the old name, does not put it back.
#[test]
fn a_new_device_name_reaches_the_others_at_the_next_round() {
    let h = Harness::new();
    let (secrets_a, secrets_b) = (MemorySecretStore::new(), MemorySecretStore::new());
    let (state_a, state_b) = (MemorySyncStateStore::new(), MemorySyncStateStore::new());
    let (vault_a, vault_b) = (MemoryVault::new(), MemoryVault::new());
    let mut rng_a = LcgRandom::new(11);
    let mut rng_b = LcgRandom::new(22);
    seed(&vault_a, "a.md", b"the note\n");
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
    let vault_id = session_b.vault_id;
    let mut eb = engine(
        &h,
        &secrets_b,
        &vault_b,
        &state_b,
        &mut rng_b,
        RecordingHistory::default(),
        "Study phone",
        session_b,
    );
    let names = |state: &MemorySyncStateStore| {
        let mut names: Vec<String> =
            futures::executor::block_on(delu_sync::engine::listed_devices(state, vault_id))
                .expect("list")
                .into_iter()
                .map(|entry| entry.name)
                .collect();
        names.sort();
        names
    };
    assert!(round(&mut eb).published.is_some(), "the name alone is sent");
    round(&mut ea);
    assert_eq!(names(&state_a), ["Laptop", "Study phone"]);
    // A publishes its own change, and the name stays.
    seed(&vault_a, "b.md", b"another\n");
    round(&mut ea);
    assert!(round(&mut eb).published.is_none(), "nothing left to send");
    assert_eq!(names(&state_b), ["Laptop", "Study phone"]);
}

struct Stores {
    secrets_a: MemorySecretStore,
    secrets_b: MemorySecretStore,
    state_a: MemorySyncStateStore,
    state_b: MemorySyncStateStore,
    vault_a: MemoryVault,
    vault_b: MemoryVault,
    rng_a: LcgRandom,
    rng_b: LcgRandom,
}

impl Stores {
    fn new() -> Self {
        Self {
            secrets_a: MemorySecretStore::new(),
            secrets_b: MemorySecretStore::new(),
            state_a: MemorySyncStateStore::new(),
            state_b: MemorySyncStateStore::new(),
            vault_a: MemoryVault::new(),
            vault_b: MemoryVault::new(),
            rng_a: LcgRandom::new(11),
            rng_b: LcgRandom::new(22),
        }
    }
}

type Device<'a> = SyncEngine<'a, MemoryVault, LcgRandom, RecordingHistory>;

struct Pair<'a> {
    a: Device<'a>,
    b: Device<'a>,
    vault_a: &'a MemoryVault,
    vault_b: &'a MemoryVault,
}

/// Two devices that have both synced `files`, seeded on A.
fn synced_pair<'a>(h: &'a Harness, s: &'a mut Stores, files: &[&str]) -> Pair<'a> {
    for path in files {
        seed(&s.vault_a, path, format!("the note {path}\n").as_bytes());
    }
    let mut pair = paired(h, s);
    round(&mut pair.b);
    pair
}

/// A has synced what its vault holds; B is enrolled and has not had a round.
fn paired<'a>(h: &'a Harness, s: &'a mut Stores) -> Pair<'a> {
    let mut client_a = h.client(&s.secrets_a, &mut s.rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        h,
        &s.secrets_a,
        &s.secrets_b,
        &mut s.rng_a,
        &mut s.rng_b,
        &mut created.session,
    );
    let mut a = engine(
        h,
        &s.secrets_a,
        &s.vault_a,
        &s.state_a,
        &mut s.rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    round(&mut a);
    let b = engine(
        h,
        &s.secrets_b,
        &s.vault_b,
        &s.state_b,
        &mut s.rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    Pair {
        a,
        b,
        vault_a: &s.vault_a,
        vault_b: &s.vault_b,
    }
}

/// Android keeps the app's settings folder, and so the sync state, inside the library
/// (`<library>/.delu/library/`), as `DELU_HOME` does: none of it travels, and a round that
/// only rewrote it sends nothing.
#[test]
fn the_apps_own_state_in_the_library_is_never_uploaded() {
    let own = [
        ".delu/library/delu-sync.json",
        ".delu/library/delu-sync-state/state/01VAULT",
        ".delu/library/delu-sync-state/journal/01VAULT/seq",
        ".delu/library/preferences.json",
        ".delu/library/shortcuts.json",
        ".delu/library/graph/lib/vectors.bin",
        ".delu/identity.jsonl",
        ".delu/pending/01ABC.txt",
    ];
    let h = Harness::new();
    let mut s = Stores::new();
    for path in own {
        seed(&s.vault_a, path, b"this device's");
    }
    let mut pair = synced_pair(&h, &mut s, &["a.md"]);
    for path in own {
        assert_eq!(read(pair.vault_b, path), None, "{path} travelled");
        seed(pair.vault_a, path, b"rewritten by the last round");
    }
    assert_eq!(round(&mut pair.a).published, None);
}

/// A round says how far it has got after every file it moves, sending or taking.
#[test]
fn a_round_counts_the_files_it_moves_up_and_down() {
    let up = Mutex::new(Vec::new());
    let down = Mutex::new(Vec::new());
    let on_up = |p: delu_sync::engine::FileProgress| up.lock().unwrap().push((p.done, p.total));
    let on_down = |p: delu_sync::engine::FileProgress| down.lock().unwrap().push((p.done, p.total));
    let h = Harness::new();
    let mut s = Stores::new();
    let mut pair = synced_pair(&h, &mut s, &["a.md"]);
    for path in &notes(3) {
        seed(pair.vault_a, path, format!("the note {path}\n").as_bytes());
    }
    pair.a.set_on_progress(&on_up);
    pair.b.set_on_progress(&on_down);
    h.wait_a_minute();
    round(&mut pair.a);
    round(&mut pair.b);
    let all = vec![(0, 3), (1, 3), (2, 3), (3, 3)];
    assert_eq!(*up.lock().unwrap(), all);
    assert_eq!(*down.lock().unwrap(), all);
}

/// A first upload larger than the server's per-minute limit: being told to slow
/// down is a wait with a count that goes on, not a failed round.
#[test]
fn an_upload_past_the_servers_rate_waits_and_counts_on() {
    let h = Harness::new();
    let mut s = Stores::new();
    let mut pair = synced_pair(&h, &mut s, &["a.md"]);
    let names = notes(10);
    for path in &names {
        seed(pair.vault_a, path, format!("the note {path}\n").as_bytes());
    }
    h.wait_a_minute();
    h.server.lock().unwrap().config.limits.put_per_min = 4;
    let mut done = 0;
    let mut waits = 0;
    loop {
        let report = round(&mut pair.a);
        let upload = report.upload.expect("files to send");
        assert_eq!(upload.total, names.len(), "the total stays");
        if !report.pending_push {
            assert_eq!(upload.done, names.len());
            break;
        }
        let refusal = report.refusal.expect("why it waits");
        assert_eq!(refusal.status, 429);
        assert!(refusal.retry_after_secs.is_some());
        assert!(upload.done > done, "no progress: {upload:?}");
        done = upload.done;
        waits += 1;
        h.wait_a_minute();
    }
    assert!(waits >= 2, "the limit never ran out");
    round(&mut pair.b);
    for path in &names {
        assert_eq!(read(pair.vault_b, path), read(pair.vault_a, path), "{path}");
    }
}

fn remove(vault: &MemoryVault, path: &str) {
    futures::executor::block_on(vault.remove(&VaultPath::new(path).unwrap())).expect("remove");
}

fn notes(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("note{i:02}.md")).collect()
}

/// Syncs `count` notes to two devices, removes the first `gone` of them on A
/// and reports the pause, if A's next round paused.
fn pause_after_removing(count: usize, gone: usize) -> Option<(usize, usize)> {
    let h = Harness::new();
    let mut stores = Stores::new();
    let names = notes(count);
    let files: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut pair = synced_pair(&h, &mut stores, &files);
    for path in files.iter().take(gone) {
        remove(pair.vault_a, path);
    }
    match futures::executor::block_on(pair.a.sync_round()) {
        Err(delu_sync::engine::EngineError::MassDeletePaused { deletes, base }) => {
            // Nothing left this device: the other one keeps every note.
            round(&mut pair.b);
            for path in &files {
                assert!(read(pair.vault_b, path).is_some(), "{path} kept on B");
            }
            Some((deletes, base))
        }
        Ok(_) => None,
        Err(error) => panic!("round: {error}"),
    }
}

/// A round that would remove every synced note pauses, whatever the count.
#[test]
fn removing_every_note_pauses_at_any_count() {
    for count in [1, 2, 8, 9] {
        assert_eq!(
            pause_after_removing(count, count),
            Some((count, count)),
            "{count} notes"
        );
    }
}

/// Most notes going at once pauses too; a few going is an ordinary delete.
#[test]
fn removing_most_notes_pauses() {
    assert_eq!(pause_after_removing(30, 29), Some((29, 30)));
    assert_eq!(pause_after_removing(10, 6), Some((6, 10)));
    assert_eq!(pause_after_removing(4, 3), Some((3, 4)));
    assert_eq!(pause_after_removing(10, 5), None, "half is not most");
    assert_eq!(pause_after_removing(3, 2), None, "two notes are not most");
    assert_eq!(pause_after_removing(9, 1), None);
}

/// The person who really deletes their only note says so, and it syncs.
#[test]
fn a_confirmed_delete_of_the_only_note_syncs() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &["only.md"]);
    remove(pair.vault_a, "only.md");
    futures::executor::block_on(pair.a.sync_round()).expect_err("pauses first");
    pair.a.set_allow_mass_delete(true);
    round(&mut pair.a);
    round(&mut pair.b);
    assert!(read(pair.vault_b, "only.md").is_none());
}

/// A new note does not make up for every synced one going.
#[test]
fn a_new_note_does_not_hide_a_wiped_library() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let mut pair = synced_pair(&h, &mut stores, &["a.md", "b.md"]);
    remove(pair.vault_a, "a.md");
    remove(pair.vault_a, "b.md");
    seed(pair.vault_a, "new.md", b"new\n");
    let paused = futures::executor::block_on(pair.a.sync_round()).expect_err("pauses");
    assert!(
        matches!(
            paused,
            delu_sync::engine::EngineError::MassDeletePaused {
                deletes: 2,
                base: 2
            }
        ),
        "{paused:?}"
    );
}

/// Every note removed in a file manager leaves the hidden folders behind (comments, pictures).
/// They do not make up for the notes.
#[test]
fn hidden_files_left_behind_do_not_hide_a_wiped_library() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let files = [
        "a.md",
        "b.md",
        ".delu/annotations/a.jsonl",
        ".delu/annotations/b.jsonl",
        ".delu/library/format.json",
        ".assets/one.png",
        ".assets/two.png",
    ];
    let mut pair = synced_pair(&h, &mut stores, &files);
    remove(pair.vault_a, "a.md");
    remove(pair.vault_a, "b.md");
    let paused = futures::executor::block_on(pair.a.sync_round()).expect_err("pauses");
    assert!(
        matches!(
            paused,
            delu_sync::engine::EngineError::MassDeletePaused {
                deletes: 2,
                base: 2
            }
        ),
        "{paused:?}"
    );
}

/// Moving a folder keeps every note's text, so it is not a delete.
#[test]
fn a_renamed_folder_is_not_a_mass_delete() {
    let h = Harness::new();
    let mut stores = Stores::new();
    let files = ["old/a.md", "old/b.md", "old/c.md", "old/d.md"];
    let mut pair = synced_pair(&h, &mut stores, &files);
    for path in files {
        let bytes = read(pair.vault_a, path).unwrap();
        remove(pair.vault_a, path);
        seed(pair.vault_a, &path.replace("old/", "new/"), &bytes);
    }
    round(&mut pair.a);
    round(&mut pair.b);
    for path in files {
        assert!(read(pair.vault_b, path).is_none(), "{path}");
        assert!(read(pair.vault_b, &path.replace("old/", "new/")).is_some());
    }
}

/// A vault whose listing fails once armed: a folder that cannot be read.
struct UnreadableVault {
    inner: MemoryVault,
    unreadable: AtomicBool,
}

impl Vault for UnreadableVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        if self.unreadable.load(Ordering::SeqCst) {
            return Box::pin(async { Err(PortError::Io("cannot read the folder".into())) });
        }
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
}

/// A folder that cannot be read is an error, never a delete.
#[test]
fn an_unreadable_folder_never_deletes() {
    let h = Harness::new();
    let (secrets, state) = (MemorySecretStore::new(), MemorySyncStateStore::new());
    let vault = UnreadableVault {
        inner: MemoryVault::new(),
        unreadable: AtomicBool::new(false),
    };
    seed(&vault.inner, "a.md", b"kept\n");
    let mut rng = LcgRandom::new(11);
    let mut client = h.client(&secrets, &mut rng, "Laptop");
    let created = create_sync(&mut client);
    let mut device = SyncEngine::new(
        &h.http,
        &secrets,
        &vault,
        &state,
        &h.clock,
        &mut rng,
        RecordingHistory::default(),
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: "Laptop".into(),
            creation_secret: None,
        },
        created.session,
        false,
    );
    futures::executor::block_on(device.sync_round()).expect("first round");
    vault.unreadable.store(true, Ordering::SeqCst);
    device.set_allow_mass_delete(true);
    let failed = futures::executor::block_on(device.sync_round()).expect_err("unreadable");
    assert!(
        matches!(
            failed,
            delu_sync::engine::EngineError::Port(PortError::Io(_))
        ),
        "{failed:?}"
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
    let status = raw_put_status(h, identity, vault_id, blob, sealed, now);
    assert!((200..300).contains(&status), "raw put status {status}");
}

/// [`raw_put`] for one the server may refuse: the status it answers.
fn raw_put_status(
    h: &Harness,
    identity: &DeviceIdentity,
    vault_id: VaultId,
    blob: BlobId,
    sealed: &[u8],
    now: i64,
) -> u16 {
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
    resp.status
}

#[test]
// Reason: one stopped round, then the same state with the pin gone.
#[allow(clippy::too_many_lines)]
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
    let (foreign, _) = delu_crypt::sign_change(
        &ea.session().identity.signing,
        vault_id,
        foreign_blob,
        foreign,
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
    let key = format!("state/{vault_id}");
    let stored = futures::executor::block_on(state_b.get(&key))
        .unwrap()
        .unwrap();
    let mut bad: delu_sync::engine::SyncState = serde_json::from_slice(&stored).unwrap();
    bad.head = Some(BlobId::from_bytes([77; 16]).to_string());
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
    // Behind a change this app cannot read the pin may still be there: the
    // round asks for the update, and sends nothing.
    let report = futures::executor::block_on(eb2.sync_round()).expect("stops");
    assert!(report.stopped_unknown_version, "{report:?}");
    assert!(report.published.is_none());
    assert_eq!(read_text(&vault_b, "mine.md"), "mine\n", "local edit kept");
    // With everything read and the pin nowhere, the server has gone back.
    h.server.lock().unwrap().hidden_rows.push(foreign_blob);
    assert!(matches!(
        futures::executor::block_on(eb2.sync_round()),
        Err(delu_sync::engine::EngineError::Rollback)
    ));
}

#[test]
// Reason: one device's forged publish, then the other's, read back.
#[allow(clippy::too_many_lines)]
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
        v: delu_sync::manifest::MANIFEST_VERSION,
        parents: vec![head.to_string()],
        parent_hashes: std::collections::BTreeMap::new(),
        key_epoch: 1,
        at: NOW,
        device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
        device_name: "Laptop".into(),
        upserts: std::collections::BTreeMap::from([("u.md".to_string(), entry_with_future)]),
        deletes: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
        extra: serde_json::Map::new(),
    };
    delta
        .extra
        .insert("future_field".into(), serde_json::json!({"x": 1}));
    // First of all heads in id order: a merge keeps the unknown fields of that
    // parent alone.
    let m_blob = BlobId::from_bytes([0; 16]);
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
    let (m_sealed, _) =
        delu_crypt::sign_change(&ea.session().identity.signing, vault_id, m_blob, m_sealed)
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
        delu_crypt::verify_change(&bytes, vault_id, published)
            .unwrap()
            .envelope,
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
    // A person gets one note, renamed.md, with the phone's edit in it, and no note.md.
    assert!(read(&vault_a, "note.md").is_none());
    assert_eq!(
        read_text(&vault_a, "renamed.md"),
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
        v: delu_sync::manifest::MANIFEST_VERSION,
        parents: vec![head.to_string()],
        parent_hashes: std::collections::BTreeMap::new(),
        key_epoch: 1,
        at: NOW,
        device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
        device_name: "Laptop".into(),
        upserts: std::collections::BTreeMap::new(),
        deletes: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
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
    let (m_sealed, _) =
        delu_crypt::sign_change(&ea.session().identity.signing, vault_id, m_blob, m_sealed)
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
// Reason: one scene, its manifest written out by hand.
#[allow(clippy::too_many_lines)]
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
        v: delu_sync::manifest::MANIFEST_VERSION,
        parents: vec![head.to_string()],
        parent_hashes: std::collections::BTreeMap::new(),
        key_epoch: 1,
        at: NOW,
        device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
        device_name: "Laptop".into(),
        upserts: std::collections::BTreeMap::from([("v.md".to_string(), bad_entry)]),
        deletes: vec![],
        left_out: delu_sync::manifest::LeftOut::new(),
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
    let (m_sealed, _) =
        delu_crypt::sign_change(&ea.session().identity.signing, vault_id, m_blob, m_sealed)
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
            v: delu_sync::manifest::MANIFEST_VERSION,
            parents: vec![parent.to_string()],
            parent_hashes: std::collections::BTreeMap::new(),
            key_epoch: 1,
            at: NOW + i64::from(i),
            device: delu_crypt::device_fingerprint_text(&ea.session().identity.ed_pub()),
            device_name: "Laptop".into(),
            upserts: std::collections::BTreeMap::new(),
            deletes: vec![],
            left_out: delu_sync::manifest::LeftOut::new(),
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
        let (m_sealed, _) =
            delu_crypt::sign_change(&ea.session().identity.signing, vault_id, m_blob, m_sealed)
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
        delu_crypt::verify_change(&bytes, vault_id, published)
            .unwrap()
            .envelope,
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

fn files_in(vault: &MemoryVault) -> Vec<String> {
    futures::executor::block_on(vault.list(""))
        .unwrap()
        .iter()
        .map(|p| p.as_str().to_owned())
        // Each device's own mark, which is not synced.
        .filter(|p| !p.starts_with(".delu/library/sync-mark-"))
        .collect()
}

/// A device that joins with notes already in its folder: identical ones are
/// left alone, a differing note keeps both versions inside the one note, and
/// Delupad's own files stay readable.
#[test]
fn joining_with_notes_keeps_both_inside_and_damages_nothing() {
    let marker = |id: &str| format!(r#"{{"format":6,"id":"{id}"}}"#);
    let h = Harness::new();
    let mut s = Stores::new();
    let synced = [
        ("same.md", "one text\n".to_owned()),
        (
            "differs.md",
            "# Parking\n\nFree, says the laptop.\n\nShops need it.\n".to_owned(),
        ),
        ("data.csv", "a,b\n1,2\n".to_owned()),
        (".delu/library/format.json", marker("synced")),
        (".delu/folder-order", "a\nb\n".to_owned()),
    ];
    for (path, text) in &synced {
        seed(&s.vault_a, path, text.as_bytes());
    }
    seed(&s.vault_b, "same.md", b"one text\n");
    seed(
        &s.vault_b,
        "differs.md",
        b"# Parking\n\nFree, says the phone.\n\nShops need it.\n",
    );
    seed(&s.vault_b, "mine.md", b"only here\n");
    seed(
        &s.vault_b,
        ".delu/library/format.json",
        marker("local").as_bytes(),
    );
    seed(&s.vault_b, ".delu/folder-order", b"b\na\n");
    let mut pair = paired(&h, &mut s);
    let before: Vec<_> = files_in(pair.vault_b)
        .iter()
        .map(|p| (p.clone(), read(pair.vault_b, p)))
        .collect();
    let preview = futures::executor::block_on(pair.b.join_preview()).expect("preview");
    assert_eq!(
        preview,
        delu_sync::engine::JoinPreview {
            same: 1,
            differ: 1,
            only_here: 1,
            only_there: 0,
            signed_out: 0,
        },
        "notes only"
    );
    assert_eq!(files_in(pair.vault_b).len(), before.len());
    for (path, bytes) in before {
        assert_eq!(read(pair.vault_b, &path), bytes, "{path} untouched");
    }
    round(&mut pair.b);
    round(&mut pair.a);

    for vault in [pair.vault_a, pair.vault_b] {
        assert_eq!(read_text(vault, "same.md"), "one text\n");
        assert_eq!(read_text(vault, "mine.md"), "only here\n");
        assert_eq!(
            read_text(vault, "differs.md"),
            "# Parking\n\n<!-- delu-clash -->\nFree, says the laptop.\n<!-- delu-clash-also -->\n\
             Free, says the phone.\n<!-- /delu-clash -->\n\nShops need it.\n"
        );
        assert_eq!(
            read_text(vault, ".delu/library/format.json"),
            marker("synced")
        );
        // Delupad's own files are never glued together and get no second file.
        assert_eq!(read_text(vault, ".delu/folder-order"), "a\nb\n");
        assert!(
            !files_in(vault).iter().any(|p| p.contains("conflict")),
            "{:?}",
            files_in(vault)
        );
    }
}

/// The newer layout's marker wins, whichever device has it.
#[test]
fn joining_keeps_the_newer_library_marker() {
    let h = Harness::new();
    let mut s = Stores::new();
    seed(
        &s.vault_a,
        ".delu/library/format.json",
        br#"{"format":5,"id":"synced"}"#,
    );
    seed(
        &s.vault_b,
        ".delu/library/format.json",
        br#"{"format":6,"id":"local"}"#,
    );
    let mut pair = paired(&h, &mut s);
    round(&mut pair.b);
    round(&mut pair.a);
    for vault in [pair.vault_a, pair.vault_b] {
        assert_eq!(
            read_text(vault, ".delu/library/format.json"),
            r#"{"format":6,"id":"local"}"#
        );
    }
}

/// Something a person, or a device, does between two looks at the invariant.
#[derive(Debug, Clone)]
enum Act {
    Edit { device: usize, note: usize },
    Delete { device: usize, note: usize },
    Rename { device: usize, note: usize },
    Create { device: usize, name: usize },
    Round { device: usize, confirm: bool },
}

fn act() -> impl proptest::strategy::Strategy<Value = Act> {
    use proptest::prelude::*;
    let device = 0..2usize;
    prop_oneof![
        1 => (device.clone(), 0..8usize).prop_map(|(device, note)| Act::Edit { device, note }),
        1 => (device.clone(), 0..8usize).prop_map(|(device, note)| Act::Delete { device, note }),
        1 => (device.clone(), 0..8usize).prop_map(|(device, note)| Act::Rename { device, note }),
        1 => (device.clone(), 0..3usize).prop_map(|(device, name)| Act::Create { device, name }),
        3 => (device, any::<bool>()).prop_map(|(device, confirm)| Act::Round { device, confirm }),
    ]
}

/// Runs a round; a mass-delete pause is a fine answer, any other error is not.
fn round_or_pause(device: &mut Device<'_>, confirm: bool) -> bool {
    device.set_allow_mass_delete(confirm);
    match futures::executor::block_on(device.sync_round()) {
        Ok(_) => true,
        Err(delu_sync::engine::EngineError::MassDeletePaused { .. }) => false,
        Err(error) => panic!("round: {error}"),
    }
}

/// What the joining device already holds under a synced note's name.
#[derive(Debug, Clone, Copy)]
enum Held {
    Nothing,
    Same,
    Different,
}

fn held() -> impl proptest::strategy::Strategy<Value = Held> {
    use proptest::prelude::*;
    prop_oneof![Just(Held::Nothing), Just(Held::Same), Just(Held::Different)]
}

/// What one device did to one note since both last had it.
#[derive(Debug, Clone, Copy)]
enum Since {
    Left,
    Wrote(u8),
    Deleted,
}

fn since() -> impl proptest::strategy::Strategy<Value = Since> {
    use proptest::prelude::*;
    prop_oneof![
        Just(Since::Left),
        (0u8..3).prop_map(Since::Wrote),
        Just(Since::Deleted),
    ]
}

/// A device that joins again, after both sides wrote and deleted as they liked:
/// the join sheet's four counts put every note on either side in exactly one.
fn join_counts(ops: &[(Since, Since)]) {
    let h = Harness::new();
    let mut s = Stores::new();
    // Four notes nobody touches keep the deletions under the mass-delete guard.
    // Then pairs of names: some both devices have had, some new since.
    let anchors = ["a0.md", "a1.md", "a2.md", "a3.md"];
    let pool: Vec<String> = (0..ops.len()).map(|i| format!("p{i}.md")).collect();
    let mut first: Vec<&str> = anchors.to_vec();
    first.extend(pool.iter().step_by(2).map(String::as_str));
    let mut pair = synced_pair(&h, &mut s, &first);
    seed(pair.vault_a, "picture.png", b"not a note");
    for (path, (on_a, on_b)) in pool.iter().zip(ops) {
        for (vault, did) in [(pair.vault_a, on_a), (pair.vault_b, on_b)] {
            match did {
                Since::Left => {}
                Since::Wrote(text) => seed(vault, path, format!("text {text}\n").as_bytes()),
                Since::Deleted => {
                    if read(vault, path).is_some() {
                        remove(vault, path);
                    }
                }
            }
        }
    }
    round(&mut pair.a);
    let preview = futures::executor::block_on(pair.b.join_preview()).expect("preview");
    let mut expected = delu_sync::engine::JoinPreview::default();
    for path in anchors
        .iter()
        .copied()
        .chain(pool.iter().map(String::as_str))
    {
        match (read(pair.vault_b, path), read(pair.vault_a, path)) {
            (Some(here), Some(there)) if here == there => expected.same += 1,
            (Some(_), Some(_)) => expected.differ += 1,
            (Some(_), None) => expected.only_here += 1,
            (None, Some(_)) => expected.only_there += 1,
            (None, None) => {}
        }
    }
    assert_eq!(preview, expected, "{ops:?}");
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

    #[test]
    fn the_join_counts_put_every_note_in_one_group(
        ops in proptest::collection::vec((since(), since()), 1..7),
    ) {
        join_counts(&ops);
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]

    /// A round never alters, renames or removes a note that nobody changed on
    /// any device: whatever else is edited, deleted, moved or added around it,
    /// and whatever the joining device already held, its bytes stay at its path.
    #[test]
    fn a_round_never_touches_a_note_nobody_changed(
        held in proptest::collection::vec(held(), 1..=8),
        acts in proptest::collection::vec(act(), 0..24),
    ) {
        let h = Harness::new();
        let mut s = Stores::new();
        let names: Vec<String> = (0..held.len())
            .map(|i| if i % 3 == 2 { format!("dir/n{i}.md") } else { format!("n{i}.md") })
            .collect();
        let original = |name: &str| format!("# {name}\n\nFirst paragraph.\n\nSecond one.\n").into_bytes();
        let mut changed = std::collections::BTreeSet::new();
        for (name, held) in names.iter().zip(&held) {
            seed(&s.vault_a, name, &original(name));
            match held {
                Held::Nothing => {}
                Held::Same => seed(&s.vault_b, name, &original(name)),
                Held::Different => {
                    seed(&s.vault_b, name, b"# Mine\n\nWritten before joining.\n");
                    changed.insert(name.clone());
                }
            }
        }
        let Pair { a, b, vault_a, vault_b } = paired(&h, &mut s);
        let mut devices = [a, b];
        let vaults = [vault_a, vault_b];
        // A has had its first round; B holds the synced notes only after its own.
        let mut synced = [true, false];
        let mut edits = 0;
        let check = |synced: [bool; 2], changed: &std::collections::BTreeSet<String>| {
            for (device, vault) in vaults.iter().enumerate() {
                for name in names.iter().filter(|n| synced[device] && !changed.contains(*n)) {
                    assert_eq!(
                        read(vault, name),
                        Some(original(name)),
                        "{name} on device {device}"
                    );
                }
            }
        };
        for act in &acts {
            match *act {
                Act::Edit { device, note } => {
                    let name = &names[note % names.len()];
                    edits += 1;
                    seed(vaults[device], name, format!("# Edited {edits}\n").as_bytes());
                    changed.insert(name.clone());
                }
                Act::Delete { device, note } => {
                    let name = &names[note % names.len()];
                    if read(vaults[device], name).is_some() {
                        remove(vaults[device], name);
                        changed.insert(name.clone());
                    }
                }
                Act::Rename { device, note } => {
                    let name = &names[note % names.len()];
                    if let Some(bytes) = read(vaults[device], name) {
                        edits += 1;
                        remove(vaults[device], name);
                        seed(vaults[device], &format!("moved{edits}.md"), &bytes);
                        changed.insert(name.clone());
                    }
                }
                Act::Create { device, name } => {
                    edits += 1;
                    seed(vaults[device], &format!("new{name}.md"), format!("new {edits}\n").as_bytes());
                }
                Act::Round { device, confirm } => {
                    synced[device] |= round_or_pause(&mut devices[device], confirm);
                    check(synced, &changed);
                }
            }
        }
        for device in [0, 1, 0, 1] {
            synced[device] |= round_or_pause(&mut devices[device], true);
            check(synced, &changed);
        }
        proptest::prop_assert_eq!(synced, [true, true]);
    }
}

/// A device syncs ten notes from one folder, then opens the same copy in a second folder with
/// its key, as "Use key…" there does: the app has one state store per device, keyed by the
/// Library ID. `kept` is how many of the notes the second folder holds; the first of them is
/// an older text. Returns that folder's round and what the other device holds after it.
fn open_in_a_second_folder(
    kept: usize,
    fresh_state: bool,
) -> (Result<(), String>, Vec<(String, String)>) {
    let h = Harness::new();
    let mut s = Stores::new();
    let names = notes(10);
    for path in &names {
        seed(&s.vault_a, path, format!("the note {path}\n").as_bytes());
    }
    let mut client_a = h.client(&s.secrets_a, &mut s.rng_a, "Laptop");
    let mut created = create_sync(&mut client_a);
    let session_b = pair_b(
        &h,
        &s.secrets_a,
        &s.secrets_b,
        &mut s.rng_a,
        &mut s.rng_b,
        &mut created.session,
    );
    let vault_id = created.session.vault_id;
    let mut a = engine(
        &h,
        &s.secrets_a,
        &s.vault_a,
        &s.state_a,
        &mut s.rng_a,
        RecordingHistory::default(),
        "Laptop",
        created.session,
    );
    round(&mut a);
    let mut other = engine(
        &h,
        &s.secrets_b,
        &s.vault_b,
        &s.state_b,
        &mut s.rng_b,
        RecordingHistory::default(),
        "Phone",
        session_b,
    );
    round(&mut other);
    h.wait_a_minute();

    let second = MemoryVault::new();
    for (i, path) in names.iter().take(kept).enumerate() {
        let old = if i == 0 { "an older " } else { "the " };
        seed(&second, path, format!("{old}note {path}\n").as_bytes());
    }
    let mut rng = LcgRandom::new(33);
    let mut client = h.client(&s.secrets_a, &mut rng, "Laptop");
    // Every device stays ticked, so that the other one carries on.
    let found =
        futures::executor::block_on(client.look(vault_id, &created.recovery_key)).expect("looks");
    let stays: Vec<_> = found
        .devices
        .into_iter()
        .flatten()
        .filter_map(|device| device.entry)
        .collect();
    let session =
        futures::executor::block_on(client.recover(vault_id, &created.recovery_key, &stays))
            .expect("key");
    let empty = MemorySyncStateStore::new();
    let state = if fresh_state { &empty } else { &s.state_a };
    let mut moved = engine(
        &h,
        &s.secrets_a,
        &second,
        state,
        &mut rng,
        RecordingHistory::default(),
        "Laptop",
        session,
    );
    let result = futures::executor::block_on(moved.sync_round())
        // The key change the Recover owes is made, so the round also sends.
        .map(|report| assert_eq!(report.key_owed, None))
        .map_err(|e| format!("{e:?}"));
    round(&mut other);
    let held = names
        .iter()
        .map(|path| (path.clone(), read_text(&s.vault_b, path)))
        .collect();
    (result, held)
}

fn assert_the_other_device_lost_nothing(held: &[(String, String)]) {
    let gone: Vec<&str> = held
        .iter()
        .filter(|(path, text)| !text.contains(&format!("the note {path}")))
        .map(|(path, _)| path.as_str())
        .collect();
    assert!(
        gone.is_empty(),
        "lost or replaced on the other device: {gone:?}"
    );
}

/// The control: a device that starts with nothing remembered keeps every note everywhere.
#[test]
fn review_a_first_round_with_nothing_remembered_loses_nothing() {
    let (result, held) = open_in_a_second_folder(6, true);
    assert_eq!(result, Ok(()));
    assert_the_other_device_lost_nothing(&held);
}

#[test]
fn review_a_second_folder_with_some_of_the_notes_deletes_none() {
    let (result, held) = open_in_a_second_folder(6, false);
    assert_eq!(result, Ok(()));
    assert_the_other_device_lost_nothing(&held);
}

#[test]
fn review_an_empty_second_folder_is_not_a_mass_delete() {
    let (result, held) = open_in_a_second_folder(0, false);
    assert_eq!(result, Ok(()));
    assert_the_other_device_lost_nothing(&held);
}
