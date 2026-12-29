//! The data folder keeps what it promised: across a restart, a kill in the
//! middle of writes and a failing disk. The process tests run the built
//! binary on loopback; the rest reopen the folder in this process with an
//! injected clock.
#![cfg(all(feature = "axum", unix))]
#![allow(
    clippy::disallowed_methods,
    reason = "the served binary reads the wall clock, so its client signs with it"
)]

#[path = "common/mod.rs"]
mod common;

use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Read as _};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use delu_crypt::{
    BlobId, Kind, VaultId, b64_encode, canonical_request, device_fingerprint_text,
    generate_signing_key, nonce_text, seal, sign_request, signing_public_bytes,
};
use delu_ports::SequenceRandomSource;
use delu_sync_server::disk::{DataDir, DataError, Secret};
use delu_sync_server::http_axum::OsRandomSource;
use delu_sync_server::{CreationGate, Limits, Request, Response, ServerConfig};

const ORIGIN: &str = "https://sync.example";

fn wall_clock() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

struct Device {
    key: ed25519_dalek::SigningKey,
    public: [u8; 32],
    sent: u128,
}

impl Device {
    fn new(seed: u8) -> Self {
        let mut rng = SequenceRandomSource::new(vec![seed; 64]);
        let key = generate_signing_key(&mut rng).unwrap();
        Self {
            public: signing_public_bytes(&key),
            key,
            sent: 0,
        }
    }

    fn fingerprint(&self) -> String {
        device_fingerprint_text(&self.public)
    }

    fn keys(&self) -> serde_json::Value {
        serde_json::json!({ "ed_pub": b64_encode(&self.public), "x25519_pub": b64_encode(&[5; 32]) })
    }

    fn signed(&mut self, method: &str, path: &str, body: &[u8], at: i64) -> Request {
        self.sent += 1;
        let nonce = self.sent.to_be_bytes();
        let fingerprint = self.fingerprint();
        let canonical =
            canonical_request(method, ORIGIN, path, body, at, &nonce, &fingerprint).unwrap();
        Request {
            method: method.into(),
            path: path.into(),
            headers: vec![
                ("X-Delu-Device".into(), fingerprint),
                ("X-Delu-Timestamp".into(), at.to_string()),
                ("X-Delu-Nonce".into(), nonce_text(&nonce)),
                (
                    "X-Delu-Signature".into(),
                    b64_encode(&sign_request(&self.key, &canonical)),
                ),
            ],
            body: body.to_vec(),
        }
    }

    fn create(&mut self, secret: &str, at: i64) -> Request {
        let mut body = self.keys();
        body["vault_id"] = vault().to_string().into();
        body["slot"] = b64_encode(&[7; 104]).into();
        body["enrol_pub"] = b64_encode(&[3; 32]).into();
        body["recovery_pub"] = b64_encode(&[4; 32]).into();
        let mut request = self.signed("POST", "/v1/vaults", body.to_string().as_bytes(), at);
        request.headers.push((
            "X-Delu-Creation-Secret".into(),
            b64_encode(secret.as_bytes()),
        ));
        request
    }
}

fn vault() -> VaultId {
    VaultId::from_bytes([1; 16])
}

fn path(suffix: &str) -> String {
    format!("/v1/vaults/{}{suffix}", vault())
}

fn blob_path(id: u32) -> String {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&id.to_be_bytes());
    path(&format!("/blobs/{}", BlobId::from_bytes(bytes)))
}

fn blob_bytes(id: u32, len: usize) -> Vec<u8> {
    let mut out: Vec<u8> = (0..len)
        .map(|i| (i.to_le_bytes()[0]) ^ id.to_le_bytes()[0])
        .collect();
    out[1] = 1; // a data object
    out
}

/// The path and bytes of a root sealed for key epoch 2: at
/// epoch 1, a root the server holds back.
fn root_blob(id: u8) -> (String, Vec<u8>) {
    let blob = BlobId::from_bytes([id; 16]);
    let mut rng = SequenceRandomSource::new(vec![id; 24]);
    let kind = Kind::RootManifest;
    let sealed = seal(&mut rng, &[3; 32], kind, 2, vault(), blob, &[id; 100]).unwrap();
    (path(&format!("/blobs/{blob}")), sealed)
}

fn json(response: &Response) -> serde_json::Value {
    serde_json::from_slice(&response.body).unwrap_or(serde_json::Value::Null)
}

fn code(response: &Response) -> String {
    json(response)["error"]["code"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

/// The built server, killed (never asked to stop) when dropped.
struct Server {
    child: Child,
    addr: SocketAddr,
    log: Arc<Mutex<String>>,
}

impl Server {
    fn command(data: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_delu-sync-server"));
        command
            .arg("--data")
            .arg(data)
            .args(["--addr", "127.0.0.1:0"])
            .env_remove("DELU_SYNC_CHALLENGE_SECRET")
            .env_remove("DELU_SYNC_CREATION_SECRET")
            .env_remove("DELU_SYNC_TRUSTED_PROXY")
            .env("DELU_SYNC_ORIGIN", ORIGIN)
            .stderr(Stdio::piped());
        command
    }

    fn start(data: &Path) -> Self {
        Self::spawn(&mut Self::command(data))
    }

    fn spawn(command: &mut Command) -> Self {
        let mut child = command
            .stderr(Stdio::piped())
            .spawn()
            .expect("server starts");
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let log = Arc::new(Mutex::new(String::new()));
        let addr = loop {
            let line = lines
                .next()
                .unwrap_or_else(|| panic!("server stopped: {}", log.lock().unwrap()))
                .unwrap();
            let _ = writeln!(log.lock().unwrap(), "{line}");
            if let Some((_, rest)) = line.split_once("listening on ") {
                break rest.split(';').next().unwrap().parse().unwrap();
            }
        };
        let rest = log.clone();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                let _ = writeln!(rest.lock().unwrap(), "{line}");
            }
        });
        Self { child, addr, log }
    }

    /// Why a server that must not start says it did not.
    fn refusal(data: &Path) -> String {
        let mut child = Self::command(data).spawn().expect("spawns");
        let mut said = String::new();
        for _ in 0..600 {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(!status.success());
                child
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut said)
                    .unwrap();
                return said;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("the server started");
    }

    fn send(&self, request: &Request) -> Response {
        common::try_http(self.addr, request).expect("answer")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // SIGKILL: nothing gets to tidy up.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn scratch() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("scratch folder");
    let data = folder.path().join("data");
    (folder, data)
}

fn secret_in(data: &Path) -> String {
    std::fs::read_to_string(data.join("creation-secret"))
        .unwrap()
        .trim()
        .to_owned()
}

fn get(server: &Server, device: &mut Device, path: &str) -> Response {
    server.send(&device.signed("GET", path, b"", wall_clock()))
}

#[test]
fn everything_is_there_after_a_kill() {
    let (_folder, data) = scratch();
    let mut owner = Device::new(1);
    let mut second = Device::new(2);
    let server = Server::start(&data);
    let secret = secret_in(&data);
    assert_eq!(
        server.send(&owner.create(&secret, wall_clock())).status,
        201
    );
    let enrol = owner.signed(
        "POST",
        &path("/devices"),
        second.keys().to_string().as_bytes(),
        wall_clock(),
    );
    assert_eq!(server.send(&enrol).status, 201);
    let bytes = blob_bytes(1, 1 << 20);
    let put = owner.signed("PUT", &blob_path(1), &bytes, wall_clock());
    assert_eq!(server.send(&put).status, 201);
    let (root, sealed) = root_blob(2);
    let held = owner.signed("PUT", &root, &sealed, wall_clock());
    assert_eq!(server.send(&held).status, 201);
    let body = serde_json::json!({
        "epoch": 2,
        "remove": [second.fingerprint()],
        "keep": [owner.fingerprint()],
        "after": u64::MAX,
        "record": b64_encode(&[9; 40]),
        "root": root.rsplit('/').next(),
    })
    .to_string();
    let revoke = owner.signed("POST", &path("/epochs"), body.as_bytes(), wall_clock());
    assert_eq!(server.send(&revoke).status, 201);
    let opened = server.send(&owner.signed("POST", &path("/pairings"), b"{}", wall_clock()));
    let pairing = json(&opened)["pairing_id"].as_str().unwrap().to_owned();
    let log = server.log.clone();
    drop(server);

    let server = Server::start(&data);
    assert_eq!(secret_in(&data), secret);
    let slot = server.send(&Request {
        method: "GET".into(),
        path: path("/slot"),
        headers: vec![],
        body: vec![],
    });
    assert_eq!(json(&slot)["slot"], b64_encode(&[7; 104]));
    let read = get(&server, &mut owner, &blob_path(1));
    assert_eq!((read.status, read.body == bytes), (200, true));
    let changes = get(&server, &mut owner, &path("/changes?since=0"));
    assert_eq!(json(&changes)["changes"][0]["seq"], 1);
    let devices = get(&server, &mut owner, &path("/devices"));
    assert_eq!(json(&devices)["devices"].as_array().unwrap().len(), 1);
    let refused = get(&server, &mut second, &path("/changes"));
    assert_eq!(code(&refused), "revoked");
    let records = get(&server, &mut owner, &path("/epochs?since=1"));
    assert_eq!(json(&records)["records"][0]["record"], b64_encode(&[9; 40]));
    assert_eq!(code(&server.send(&revoke)), "replay");
    let session = get(&server, &mut owner, &path(&format!("/pairings/{pairing}")));
    assert_eq!(json(&session)["status"], "waiting");

    // Neither secret is ever printed.
    let challenge = std::fs::read_to_string(data.join("challenge-secret")).unwrap();
    let said = format!("{}{}", log.lock().unwrap(), server.log.lock().unwrap());
    assert!(!said.contains(&secret) && !said.contains(challenge.trim()));
    // Private folders and files.
    let vault_dir = data.join("vaults").join(vault().to_string());
    for dir in [data.clone(), vault_dir.clone(), vault_dir.join("blobs")] {
        assert_eq!(mode(&dir), 0o700, "{}", dir.display());
    }
    let blob = std::fs::read_dir(vault_dir.join("blobs")).unwrap().next();
    for file in [
        data.join("challenge-secret"),
        data.join("creation-secret"),
        data.join("format"),
        vault_dir.join("vault.db"),
        blob.unwrap().unwrap().path(),
    ] {
        assert_eq!(mode(&file), 0o600, "{}", file.display());
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Kill while uploads are running: whatever was acknowledged is there, whole,
/// and the change list names nothing that cannot be read.
#[test]
fn a_kill_in_the_middle_of_writes_loses_nothing_acknowledged() {
    const LEN: usize = 300 * 1024;
    let (_folder, data) = scratch();
    let mut owner = Device::new(1);
    let server = Server::start(&data);
    assert_eq!(
        server
            .send(&owner.create(&secret_in(&data), wall_clock()))
            .status,
        201
    );
    drop(server);
    let mut acknowledged = Vec::new();
    let mut next = 0u32;
    for round in 0..8u64 {
        let server = Server::start(&data);
        let addr = server.addr;
        let done = Arc::new(Mutex::new(Vec::new()));
        let writer = std::thread::spawn({
            let done = done.clone();
            let mut owner = Device::new(1);
            owner.sent = u128::from(round + 1) << 32;
            move || loop {
                next += 1;
                let request = owner.signed(
                    "PUT",
                    &blob_path(next),
                    &blob_bytes(next, LEN),
                    wall_clock(),
                );
                match common::try_http(addr, &request) {
                    Ok(response) if response.status == 201 => done.lock().unwrap().push(next),
                    Ok(response) if response.status == 429 => return next,
                    Ok(response) => panic!("{}", String::from_utf8_lossy(&response.body)),
                    Err(_) => return next,
                }
            }
        });
        // Let some land, then kill at a different point each round.
        while done.lock().unwrap().len() < 2 && !writer.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_micros(round * 2_700));
        drop(server);
        next = writer.join().unwrap();
        acknowledged.append(&mut done.lock().unwrap());
    }

    assert_ne!(acknowledged, [] as [u32; 0]);
    let server = Server::start(&data);
    owner.sent = 1 << 64;
    let feed = get(&server, &mut owner, &path("/changes?since=0"));
    let rows = json(&feed)["changes"].as_array().unwrap().clone();
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row["seq"], index + 1);
    }
    assert!(rows.len() >= acknowledged.len());
    for id in &acknowledged {
        let read = get(&server, &mut owner, &blob_path(*id));
        assert_eq!(read.status, 200, "blob {id}");
        assert!(read.body == blob_bytes(*id, LEN), "blob {id} differs");
    }
    for row in &rows {
        let id = row["blob_id"].as_str().unwrap();
        let read = get(&server, &mut owner, &path(&format!("/blobs/{id}")));
        assert_eq!((read.status, read.body.len()), (200, LEN));
    }
    let blobs = data.join("vaults").join(vault().to_string()).join("blobs");
    for entry in std::fs::read_dir(blobs).unwrap() {
        assert_eq!(entry.unwrap().path().extension(), None);
    }
}

#[test]
fn a_folder_that_cannot_be_used_is_refused_plainly() {
    let (folder, data) = scratch();
    let server = Server::start(&data);
    let mut owner = Device::new(1);
    let created = server.send(&owner.create(&secret_in(&data), wall_clock()));
    assert_eq!(created.status, 201);
    assert!(Server::refusal(&data).contains("already in use by another server"));
    drop(server);

    std::fs::write(data.join("format"), "3\n").unwrap();
    assert!(Server::refusal(&data).contains("made by a newer version"));
    std::fs::write(data.join("format"), "2\n").unwrap();

    for name in ["challenge-secret", "creation-secret"] {
        let kept = std::fs::read(data.join(name)).unwrap();
        std::fs::remove_file(data.join(name)).unwrap();
        let said = Server::refusal(&data);
        assert!(
            said.contains(&format!("{name} is missing")),
            "{name}: {said}"
        );
        assert!(!data.join(name).exists(), "made a new {name} over old data");
        // A link is not followed or replaced.
        std::os::unix::fs::symlink("/dev/null", data.join(name)).unwrap();
        assert!(Server::refusal(&data).contains("not a usable secret file"));
        std::fs::remove_file(data.join(name)).unwrap();
        std::fs::write(data.join(name), kept).unwrap();
    }

    let read_only = |dir: &Path, yes: bool| {
        let mode = if yes { 0o500 } else { 0o700 };
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let locked = folder.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    read_only(&locked, true);
    assert!(Server::refusal(&locked.join("data")).contains("cannot write to the data folder"));
    read_only(&locked, false);

    let other = folder.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("letter.txt"), "mine").unwrap();
    let before = mode(&other);
    assert!(Server::refusal(&other).contains("not a Delu Sync data folder"));
    assert_eq!(
        (mode(&other), std::fs::read_dir(&other).unwrap().count()),
        (before, 1)
    );
}

/// One database is open at a time, so the number of vaults does not count
/// against the open-file limit.
#[test]
fn many_vaults_fit_under_a_small_open_file_limit() {
    let (_folder, data) = scratch();
    drop(Server::start(&data));
    let server = Server::spawn(
        Command::new("sh")
            .args(["-c", "ulimit -n 32 && exec \"$0\" \"$@\""])
            .arg(env!("CARGO_BIN_EXE_delu-sync-server"))
            .arg("--data")
            .arg(&data)
            .args(["--addr", "127.0.0.1:0"])
            .env("DELU_SYNC_ORIGIN", ORIGIN),
    );
    let secret = secret_in(&data);
    for n in 0..100u8 {
        let mut owner = Device::new(1);
        let id = VaultId::from_bytes([n; 16]).to_string();
        let mut body = owner.keys();
        body["vault_id"] = id.into();
        body["slot"] = b64_encode(&[7; 104]).into();
        body["enrol_pub"] = b64_encode(&[3; 32]).into();
        body["recovery_pub"] = b64_encode(&[4; 32]).into();
        let mut request = owner.signed(
            "POST",
            "/v1/vaults",
            body.to_string().as_bytes(),
            wall_clock(),
        );
        request.headers.push((
            "X-Delu-Creation-Secret".into(),
            b64_encode(secret.as_bytes()),
        ));
        // The throttle counts creation attempts per source, 120 a minute.
        assert_eq!(server.send(&request).status, 201, "vault {n}");
    }
}

fn config(secret: &str) -> ServerConfig {
    ServerConfig {
        origin: ORIGIN.into(),
        creation_gate: CreationGate::Secret(secret.into()),
        limits: Limits::default(),
        challenge_secret: [7; 32],
    }
}

const NOW: i64 = 1_700_000_000_000;

fn ask(data: &mut DataDir, request: Request, now: i64) -> Response {
    let source = Some("10.0.0.1");
    data.handle(&config("s"), request, source, now, &mut OsRandomSource)
}

fn created(folder: &Path, owner: &mut Device) -> DataDir {
    let mut data = DataDir::open(folder).unwrap();
    let response = ask(&mut data, owner.create("s", NOW), NOW);
    assert_eq!(response.status, 201);
    data
}

#[test]
fn a_disk_error_never_answers_success_and_leaves_nothing() {
    let (_folder, folder) = scratch();
    let mut owner = Device::new(1);
    let mut data = created(&folder, &mut owner);
    let vault_dir = folder.join("vaults").join(vault().to_string());
    let first = owner.signed("PUT", &blob_path(1), &blob_bytes(1, 100), NOW);
    assert_eq!(ask(&mut data, first, NOW).status, 201);
    let set = |dir: &Path, mode: u32| {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
    };

    // The blob file cannot be written, then the database cannot.
    for (broken, mode, restored) in [
        (vault_dir.join("blobs"), 0o500, 0o700),
        (vault_dir.join("vault.db"), 0o400, 0o600),
    ] {
        set(&broken, mode);
        let put = owner.signed("PUT", &blob_path(2), &blob_bytes(2, 100), NOW);
        let response = ask(&mut data, put, NOW);
        assert_eq!(
            (response.status, code(&response).as_str()),
            (500, "internal_error")
        );
        set(&broken, restored);
        let read = owner.signed("GET", &blob_path(2), b"", NOW);
        assert_eq!(ask(&mut data, read, NOW).status, 404);
        assert_eq!(
            std::fs::read_dir(vault_dir.join("blobs")).unwrap().count(),
            1
        );
    }

    // Bytes gone or cut short from under a row are an error, not an answer.
    let blob = std::fs::read_dir(vault_dir.join("blobs")).unwrap().next();
    std::fs::write(blob.unwrap().unwrap().path(), b"cut").unwrap();
    let read = owner.signed("GET", &blob_path(1), b"", NOW);
    assert_eq!(ask(&mut data, read, NOW).status, 500);

    let retry = owner.signed("PUT", &blob_path(2), &blob_bytes(2, 100), NOW);
    assert_eq!(json(&ask(&mut data, retry, NOW))["seq"], 2);
}

/// A removal is one transaction: a failure partway through it, as a kill is,
/// leaves every device enrolled and the key unchanged.
#[test]
fn a_removal_cut_off_partway_changes_nothing() {
    let (_folder, folder) = scratch();
    let mut owner = Device::new(1);
    let mut second = Device::new(2);
    let mut data = created(&folder, &mut owner);
    let keys = second.keys().to_string();
    let enrol = owner.signed("POST", &path("/devices"), keys.as_bytes(), NOW);
    assert_eq!(ask(&mut data, enrol, NOW).status, 201);
    let database = folder
        .join("vaults")
        .join(vault().to_string())
        .join("vault.db");
    let sql = |statement: &str| {
        rusqlite::Connection::open(&database)
            .unwrap()
            .execute_batch(statement)
            .unwrap();
    };
    // The record is the last thing written, after the device is dropped.
    sql("CREATE TRIGGER cut BEFORE INSERT ON key_records BEGIN SELECT RAISE(ABORT, 'cut'); END");
    let (root, sealed) = root_blob(2);
    let put = owner.signed("PUT", &root, &sealed, NOW);
    assert_eq!(ask(&mut data, put, NOW).status, 201);
    let body = serde_json::json!({
        "epoch": 2,
        "remove": [second.fingerprint()],
        "keep": [owner.fingerprint()],
        "after": 0,
        "record": b64_encode(&[9; 40]),
        "root": root.rsplit('/').next(),
    })
    .to_string();
    let cut = owner.signed("POST", &path("/epochs"), body.as_bytes(), NOW);
    assert_eq!(ask(&mut data, cut, NOW).status, 500);
    drop(data);

    // A server another test is starting holds the lock for the instant
    // between its fork and its exec.
    let mut data = loop {
        match DataDir::open(&folder) {
            Err(DataError::InUse) => std::thread::sleep(Duration::from_millis(5)),
            opened => break opened.unwrap(),
        }
    };
    let still = second.signed("GET", &path("/changes"), b"", NOW);
    let reply = ask(&mut data, still, NOW);
    assert_eq!(reply.status, 200, "still enrolled");
    assert_eq!(json(&reply)["epoch"], 1);
    assert_eq!(json(&reply)["changes"], serde_json::json!([]));
    let read = owner.signed("GET", &root, b"", NOW);
    assert_eq!(ask(&mut data, read, NOW).status, 404, "still held back");
    sql("DROP TRIGGER cut");
    let again = owner.signed("POST", &path("/epochs"), body.as_bytes(), NOW);
    assert_eq!(ask(&mut data, again, NOW).status, 201);
    let read = owner.signed("GET", &root, b"", NOW);
    let reply = ask(&mut data, read, NOW);
    assert_eq!((reply.status, reply.body), (200, sealed));
}

/// A root that is replaced, or passed over by another device's removal, takes
/// its file with it: nothing held back piles up.
#[test]
fn a_dropped_root_leaves_no_file() {
    let (_folder, folder) = scratch();
    let mut owner = Device::new(1);
    let mut second = Device::new(2);
    let mut data = created(&folder, &mut owner);
    let keys = second.keys().to_string();
    let enrol = owner.signed("POST", &path("/devices"), keys.as_bytes(), NOW);
    assert_eq!(ask(&mut data, enrol, NOW).status, 201);
    let on_disk = |route: &str| {
        folder
            .join("vaults")
            .join(vault().to_string())
            .join("blobs")
            .join(route.rsplit('/').next().unwrap())
            .exists()
    };
    let [first, next, other] = [1, 2, 3].map(root_blob);
    for (device, (route, sealed)) in [(&mut owner, &first), (&mut second, &other)] {
        let put = device.signed("PUT", route, sealed, NOW);
        assert_eq!(ask(&mut data, put, NOW).status, 201);
        assert!(on_disk(route));
    }
    let put = owner.signed("PUT", &next.0, &next.1, NOW);
    assert_eq!(ask(&mut data, put, NOW).status, 201);
    assert!(!on_disk(&first.0), "replaced");
    let body = serde_json::json!({
        "epoch": 2,
        "remove": [second.fingerprint()],
        "keep": [owner.fingerprint()],
        "after": 0,
        "record": b64_encode(&[9; 40]),
        "root": next.0.rsplit('/').next(),
    })
    .to_string();
    let removal = owner.signed("POST", &path("/epochs"), body.as_bytes(), NOW);
    assert_eq!(ask(&mut data, removal, NOW).status, 201);
    assert!(!on_disk(&other.0), "passed over");
    assert!(on_disk(&next.0));
}

#[test]
fn a_refused_request_makes_no_vault_folder() {
    let (_folder, folder) = scratch();
    let mut data = DataDir::open(&folder).unwrap();
    let mut owner = Device::new(1);
    let wrong = owner.create("wrong", NOW);
    assert_eq!(ask(&mut data, wrong, NOW).status, 403);
    let unknown = owner.signed("GET", &path("/changes"), b"", NOW);
    assert_eq!(ask(&mut data, unknown, NOW).status, 404);
    assert_eq!(std::fs::read_dir(folder.join("vaults")).unwrap().count(), 0);
}

#[test]
fn busy_rate_windows_and_bad_signatures_survive_a_restart() {
    let (_folder, folder) = scratch();
    let mut owner = Device::new(1);
    let mut data = created(&folder, &mut owner);
    let changes = |owner: &mut Device| owner.signed("GET", &path("/changes"), b"", NOW);
    for _ in 0..Limits::default().changes_per_min {
        assert_eq!(ask(&mut data, changes(&mut owner), NOW).status, 200);
    }
    let forged = |owner: &mut Device| {
        let mut request = owner.signed("GET", &path("/devices"), b"", NOW);
        request.headers[3].1 = b64_encode(&[0; 64]);
        request
    };
    for _ in 0..60 {
        assert_eq!(ask(&mut data, forged(&mut owner), NOW).status, 401);
    }
    drop(data);

    // The counts are written in steps of a tenth of the limit, so a restart
    // gives back less than one step (6 of 60), never the whole window.
    let mut data = DataDir::open(&folder).unwrap();
    let through = (0..60)
        .take_while(|_| ask(&mut data, forged(&mut owner), NOW).status == 401)
        .count();
    assert!(through < 6, "{through} forgeries got through");
    assert_eq!(ask(&mut data, forged(&mut owner), NOW).status, 429);
    // Another source is not refused for that, but the vault's window holds,
    // to within one step of its own limit.
    let step = Limits::default().changes_per_min / 10;
    let through = (0..Limits::default().changes_per_min)
        .take_while(|_| {
            let request = changes(&mut owner);
            let source = Some("10.0.0.2");
            data.handle(&config("s"), request, source, NOW, &mut OsRandomSource)
                .status
                == 200
        })
        .count();
    assert!(
        through < usize::try_from(step).unwrap(),
        "{through} polls got through"
    );
}

#[test]
fn an_idle_deleted_vault_is_swept_after_its_grace() {
    let (_folder, folder) = scratch();
    let mut owner = Device::new(1);
    let mut data = created(&folder, &mut owner);
    let put = owner.signed("PUT", &blob_path(1), &blob_bytes(1, 100), NOW);
    assert_eq!(ask(&mut data, put, NOW).status, 201);
    let delete = owner.signed("DELETE", &path(""), b"", NOW);
    assert_eq!(ask(&mut data, delete, NOW).status, 200);
    let day = 24 * 60 * 60 * 1000;
    let vault_dir = folder.join("vaults").join(vault().to_string());
    data.sweep(NOW + 6 * day);
    assert!(vault_dir.exists());
    data.sweep(NOW + 8 * day);
    assert_eq!(std::fs::read_dir(folder.join("vaults")).unwrap().count(), 0);
}

#[test]
fn a_held_folder_is_refused_and_vaults_pin_the_secrets() {
    let (_folder, folder) = scratch();
    let data = DataDir::open(&folder).unwrap();
    assert!(matches!(DataDir::open(&folder), Err(DataError::InUse)));
    let first = data.secret(Secret::Challenge, &mut OsRandomSource).unwrap();
    assert_eq!(first.len(), 64);
    assert_eq!(
        data.secret(Secret::Challenge, &mut OsRandomSource).unwrap(),
        first
    );
}

/// The files of cleared objects go only once the rows are gone for good: a
/// clearing cut off partway, as a kill cuts it, keeps every one.
#[test]
fn clearing_takes_the_files_with_it_or_nothing() {
    let (_folder, folder) = scratch();
    let mut owner = Device::new(1);
    let mut data = created(&folder, &mut owner);
    let vault_dir = folder.join("vaults").join(vault().to_string());
    let mut ids = Vec::new();
    // Three files, and a list that stays.
    for (n, kind) in [(1u32, 1u8), (2, 1), (3, 1), (4, 2)] {
        let mut bytes = blob_bytes(n, 100);
        // Sealed for the first key, as a list has to be.
        bytes[..4].copy_from_slice(&[1, kind, 0, 1]);
        let put = owner.signed("PUT", &blob_path(n), &bytes, NOW);
        assert_eq!(ask(&mut data, put, NOW).status, 201);
        ids.push(blob_path(n).rsplit('/').next().unwrap().to_owned());
    }
    let body = serde_json::json!({ "ids": ids }).to_string();
    let req = owner.signed("POST", &path("/unneeded"), body.as_bytes(), NOW);
    assert_eq!(ask(&mut data, req, NOW).status, 200);
    let database = vault_dir.join("vault.db");
    let sql = |statement: &str| {
        rusqlite::Connection::open(&database)
            .unwrap()
            .execute_batch(statement)
            .unwrap();
    };
    let files = || std::fs::read_dir(vault_dir.join("blobs")).unwrap().count();
    let later = NOW + 8 * 24 * 60 * 60 * 1000;
    // Cut at the second file's row, with the first already gone.
    sql(
        "CREATE TRIGGER cut BEFORE DELETE ON blobs WHEN (SELECT COUNT(*) FROM blobs) < 4 \
         BEGIN SELECT RAISE(ABORT, 'cut'); END",
    );
    let req = owner.signed("POST", &path("/unneeded"), br#"{"ids":[]}"#, later);
    assert_eq!(ask(&mut data, req, later).status, 500);
    assert_eq!(files(), 4);
    let read = owner.signed("GET", &blob_path(1), b"", later);
    assert_eq!(ask(&mut data, read, later).status, 200);

    sql("DROP TRIGGER cut");
    let req = owner.signed("POST", &path("/unneeded"), br#"{"ids":[]}"#, later);
    let response = ask(&mut data, req, later);
    assert_eq!(json(&response)["cleared"], 3, "{}", response.status);
    assert_eq!(files(), 1);
    let read = owner.signed("GET", &blob_path(1), b"", later);
    assert_eq!(ask(&mut data, read, later).status, 404);
}
