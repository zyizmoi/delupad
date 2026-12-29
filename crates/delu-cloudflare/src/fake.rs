//! A fake Cloudflare on loopback, for tests: this crate's and the app's. No request it
//! serves reaches beyond this computer. Built only with the `fake` feature.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    missing_docs,
    reason = "a test double: a fault in it fails the test that uses it"
)]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

use crate::{Account, Cloudflare, Config, ServerFiles, Target};

pub const ACCOUNT: &str = "abababababababababababababababab";
pub const OTHER: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one fault of the fake"
)]
pub struct World {
    pub accounts: Vec<(&'static str, &'static str)>,
    pub workers: Vec<String>,
    pub name: Option<String>,
    /// Refuses this many workers.dev names as taken; with 403, every one.
    pub names_taken: u32,
    pub name_forbidden: bool,
    pub upload_status: Option<u16>,
    /// Takes the upload and closes without an answer.
    pub cut_upload: bool,
    /// Answers of the new address before the good ones, then these after the first good.
    pub early_404: u32,
    pub late_404: u32,
    pub never_ready: bool,
    pub good_answers: u32,
    pub secret: String,
    /// After a new password, this many answers still go by the one before.
    pub late_password: u32,
    pub secret_before: Option<String>,
    pub revoked: Vec<String>,
    pub log: Vec<String>,
    /// Somebody else makes a Worker of this name right after the list was read.
    pub made_meanwhile: Option<&'static str>,
    /// Our first write for a Worker is lost on the way, and somebody else has its name.
    pub lose_first_write: bool,
    /// Theirs: Workers that an upload of ours replaced.
    pub overwritten: Vec<String>,
    /// The read of the workers.dev name is a 404 that does not say there is none.
    pub odd_name_read: bool,
    /// The workers.dev name is made and the answer is a 500.
    pub name_answer_500: bool,
    /// This many requests for a workers.dev name are a 500 that makes none.
    pub name_fails: u32,
    /// The workers.dev name is made and the connection closed without an answer.
    pub cut_name: bool,
    /// The answer is a 500 and the next read still says none; the name is there after it.
    pub name_late: bool,
    pub late_name: Option<String>,
    /// The workers.dev names that were asked for.
    pub names_asked: Vec<String>,
    /// Questions to the new address that are closed without an answer.
    pub early_cut: u32,
    /// Takes the claim of a name and closes without an answer.
    pub cut_claim: bool,
    /// The e-mail is not confirmed: this call is refused with 10034.
    pub unconfirmed: Option<&'static str>,
    /// The account holds all the Workers it may: this call is refused with 10037.
    pub full: Option<&'static str>,
    /// The Workers this set-up claimed, with their tag.
    pub claimed: Vec<(String, String)>,
    /// The version the new address says on its own answers; `None`: not a Delupad server.
    pub version: Option<u32>,
    /// Ids of Workers that are not the ones their name makes: made anew under the name.
    pub other_ids: Vec<(String, String)>,
    /// How many Workers a page of the list holds (0: all).
    pub page_size: usize,
    /// The list of Workers does not say how many there are.
    pub no_total: bool,
    /// The sign-in also gives a refresh token; Cloudflare gives none for our permission.
    pub refresh_token: bool,
    /// This page of the list is answered with a 500.
    pub broken_page: Option<u64>,
    /// A change to a Worker that is there (update, password, delete) gets this status.
    pub write_status: Option<u16>,
    /// Such a change is lost on the way back, after it was made (`true`) or before.
    pub cut_write: Option<bool>,
    /// The updates made.
    pub updates: u32,
}

#[derive(Clone)]
pub struct Fake {
    pub world: Arc<Mutex<World>>,
    pub base: String,
}

impl Fake {
    pub fn new(change: impl FnOnce(&mut World)) -> Self {
        let mut world = World {
            accounts: vec![(ACCOUNT, "Mine")],
            workers: vec!["personal-site".into()],
            name: Some("someone".into()),
            version: Some(crate::SERVER_VERSION),
            ..World::default()
        };
        change(&mut world);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let world = Arc::new(Mutex::new(world));
        let shared = world.clone();
        std::thread::Builder::new()
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    serve(stream, &shared);
                }
            })
            .unwrap();
        Self { world, base }
    }

    pub fn config(&self) -> Config {
        Config {
            client_id: "test-client".into(),
            dash: self.base.clone(),
            api: self.base.clone(),
            server: Some(self.base.clone()),
            ports: vec![0],
            browser_wait: Duration::from_secs(20),
            choice_wait: Duration::from_secs(20),
            ready_wait: Duration::from_secs(5),
            slow_after: Duration::from_secs(5),
            pause: Duration::from_millis(5),
        }
    }

    pub fn app(&self) -> Cloudflare {
        Cloudflare::new(self.config(), Some(files()))
    }

    pub fn log(&self) -> Vec<String> {
        self.world.lock().unwrap().log.clone()
    }

    pub fn asked(&self, start: &str) -> usize {
        self.log().iter().filter(|l| l.starts_with(start)).count()
    }

    pub fn workers(&self) -> Vec<String> {
        self.world.lock().unwrap().workers.clone()
    }

    /// A server of an earlier set-up, as the app knows it: the Worker `worker` with its
    /// password, in [`ACCOUNT`].
    pub fn has_server(&self, worker: &str, password: &str) -> Target {
        let mut world = self.world.lock().unwrap();
        world.workers.push(worker.to_owned());
        password.clone_into(&mut world.secret);
        let id = id_of(&world, worker);
        let account = Account {
            id: ACCOUNT.to_owned(),
            name: "Mine".to_owned(),
        };
        Target::new(account, worker, &id).unwrap()
    }

    pub fn given_back(&self) -> bool {
        let world = self.world.lock().unwrap();
        if world.refresh_token {
            world.revoked == ["refresh", "access"]
        } else {
            world.revoked == ["access"]
        }
    }
}

/// The finished server as a build carries it, made of nothing.
#[must_use]
pub fn files() -> ServerFiles {
    ServerFiles {
        script: packed(b"export default {}"),
        wasm: packed(b"\0asm-test-module"),
    }
}

fn packed(bytes: &[u8]) -> &'static [u8] {
    miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6).leak()
}

/// What the browser does when Cloudflare sends it back to `port`: the page it is shown.
#[must_use]
pub fn back(port: u16, query: &str) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    write!(
        stream,
        "GET /callback?{query} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
    )
    .unwrap();
    let mut page = String::new();
    let _ = stream.read_to_string(&mut page);
    page
}

/// The port and the `state` of a sign-in link.
#[must_use]
pub fn link_parts(url: &str) -> (u16, String) {
    let value = |key: &str| {
        let (_, rest) = url.split_once(key).unwrap();
        rest.split('&').next().unwrap().to_owned()
    };
    let port = value("redirect_uri=")
        .strip_prefix("http%3A%2F%2Flocalhost%3A")
        .and_then(|r| r.strip_suffix("%2Fcallback"))
        .unwrap()
        .parse()
        .unwrap();
    (port, value("state="))
}

/// What the address of a Worker answers while Cloudflare does not serve it yet, on and off.
pub const NOT_SERVED_YET: &str = "error code: 1042\n";

/// What Cloudflare says about a list next to one page of it.
fn result_info(count: usize, page: u64, per_page: usize, total: usize) -> Value {
    json!({ "count": count, "page": page, "per_page": per_page, "total_count": total })
}

#[allow(clippy::too_many_lines, reason = "one arm for each call of the set-up")]
fn answer(
    world: &mut World,
    method: &str,
    path: &str,
    head: &str,
    body: &[u8],
) -> Option<(u16, String)> {
    let ok = |result: Value| {
        Some((
            200,
            json!({ "success": true, "result": result }).to_string(),
        ))
    };
    let no = |status, code: u32| {
        Some((
            status,
            json!({ "success": false, "errors": [{ "code": code }] }).to_string(),
        ))
    };
    if path == "/oauth2/token" {
        let mut token = json!({
            "access_token": "access",
            "expires_in": 3600,
            "scope": "workers-scripts.admin",
            "token_type": "bearer",
        });
        if world.refresh_token {
            token["refresh_token"] = json!("refresh");
        }
        return Some((200, token.to_string()));
    }
    if path == "/oauth2/revoke" {
        let body = String::from_utf8_lossy(body);
        let token = body.split('&').find_map(|kv| kv.strip_prefix("token="));
        world.revoked.push(token.unwrap_or_default().to_owned());
        return Some((200, String::new()));
    }
    // After good answers the page comes back on every route of the server.
    if path.starts_with("/v1/") && world.good_answers > 0 && world.late_404 > 0 {
        world.late_404 -= 1;
        return Some((404, NOT_SERVED_YET.into()));
    }
    if path == "/v1/creation" {
        if world.early_cut > 0 {
            world.early_cut -= 1;
            return None;
        }
        if world.never_ready || world.early_404 > 0 {
            world.early_404 = world.early_404.saturating_sub(1);
            return Some((404, NOT_SERVED_YET.into()));
        }
        let secret = match &world.secret_before {
            Some(before) if world.late_password > 0 => {
                world.late_password -= 1;
                before
            }
            _ => &world.secret,
        };
        let wanted = format!("x-delu-creation-secret: {}", URL_SAFE_NO_PAD.encode(secret));
        if head.lines().any(|l| l.eq_ignore_ascii_case(&wanted)) {
            world.good_answers += 1;
            return Some((204, String::new()));
        }
        if world.version.is_none() {
            return Some((404, "<h1>Not found</h1>".into()));
        }
        return Some((
            403,
            json!({ "error": { "code": "creation_closed" } }).to_string(),
        ));
    }
    // The server's other routes: this one holds no library.
    if path.starts_with("/v1/") {
        return Some((404, json!({ "error": { "code": "not_found" } }).to_string()));
    }
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer access")
    );
    if path == "/client/v4/accounts?per_page=50" {
        let listed: Vec<Value> = world
            .accounts
            .iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect();
        let info = result_info(listed.len(), 1, 50, listed.len());
        return Some((
            200,
            json!({ "success": true, "result": listed, "result_info": info }).to_string(),
        ));
    }
    let (_, rest) = path.split_once("/workers/").expect("a Workers call");
    if world.unconfirmed == Some(format!("{method} {rest}").as_str()) {
        return no(403, 10034);
    }
    if world.full == Some(format!("{method} {rest}").as_str()) {
        return no(403, 10037);
    }
    let worker = rest
        .strip_prefix("scripts/")
        .map(|w| w.split(['/', '?']).next().unwrap_or(w));
    match (method, rest, worker) {
        ("GET", one, _) if one.starts_with("workers?page=") => {
            let page: u64 = one["workers?page=".len()..]
                .split('&')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            if world.broken_page == Some(page) {
                return no(500, 10002);
            }
            let size = match world.page_size {
                0 => world.workers.len().max(1),
                n => n,
            };
            let listed: Vec<Value> = world
                .workers
                .iter()
                .skip((usize::try_from(page).unwrap() - 1) * size)
                .take(size)
                .map(|w| json!({ "id": id_of(world, w), "name": w }))
                .collect();
            let mut info = result_info(listed.len(), page, size, world.workers.len());
            if world.no_total {
                info.as_object_mut().unwrap().remove("total_count");
            }
            let answer = json!({ "success": true, "result": listed, "result_info": info });
            Some((200, answer.to_string()))
        }
        ("PUT", one, Some(_)) if one.ends_with("/secrets") => {
            let asked: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(asked["name"], "DELU_SYNC_CREATION_SECRET");
            assert_eq!(asked["type"], "secret_text");
            if let Some(status) = world.write_status {
                return no(status, 10000);
            }
            if world.cut_write != Some(false) {
                let new = asked["text"].as_str().unwrap().to_owned();
                world.secret_before = Some(std::mem::replace(&mut world.secret, new));
            }
            if world.cut_write.is_some() {
                return None;
            }
            ok(json!({ "name": asked["name"], "type": "secret_text" }))
        }
        ("GET", "scripts", _) => {
            let listed = world.workers.iter().map(|w| json!({ "id": w })).collect();
            if let Some(name) = world.made_meanwhile.take() {
                world.workers.push(name.to_owned());
            }
            ok(listed)
        }
        ("POST", "workers", _) => {
            let asked: Value = serde_json::from_slice(body).unwrap();
            let name = asked["name"].as_str().unwrap().to_owned();
            if std::mem::take(&mut world.lose_first_write) {
                world.workers.push(name);
                return None;
            }
            if world.workers.contains(&name) {
                return no(409, 10040);
            }
            let tag = asked["tags"][0].as_str().unwrap().to_owned();
            world.workers.push(name.clone());
            world.claimed.push((name.clone(), tag));
            if world.cut_claim {
                return None;
            }
            let tags = [&asked["tags"][0]];
            ok(json!({ "id": id_of(world, &name), "name": name, "tags": tags }))
        }
        ("GET", one, _) if one.starts_with("workers/") => {
            let name = one.trim_start_matches("workers/").to_owned();
            if !world.workers.contains(&name) {
                return no(404, 10007);
            }
            let tags: Vec<&String> = world
                .claimed
                .iter()
                .filter(|(n, _)| *n == name)
                .map(|(_, t)| t)
                .collect();
            ok(json!({ "id": id_of(world, &name), "name": name, "tags": tags }))
        }
        ("DELETE", one, _) if one.starts_with("workers/") => {
            let id = one.trim_start_matches("workers/");
            let id = id.split('?').next().unwrap();
            if let Some(status) = world.write_status {
                return no(status, 10000);
            }
            if world.cut_write == Some(false) {
                return None;
            }
            let gone: Vec<String> = world
                .workers
                .iter()
                .filter(|w| id_of(world, w) == id)
                .cloned()
                .collect();
            assert!(!gone.iter().any(|w| w == "personal-site"));
            world.workers.retain(|w| !gone.contains(w));
            if std::mem::take(&mut world.cut_write) == Some(true) {
                return None;
            }
            if gone.is_empty() {
                return no(404, 10007);
            }
            ok(Value::Null)
        }
        ("GET", "subdomain", _) if world.odd_name_read => no(404, 7003),
        ("GET", "subdomain", _) => {
            if let Some(name) = &world.name {
                ok(json!({ "subdomain": name }))
            } else {
                // Made late: it is there for the read after this one.
                world.name = world.late_name.take();
                no(404, 10007)
            }
        }
        ("PUT", "subdomain", _) => {
            let asked: Value = serde_json::from_slice(body).unwrap();
            let name = asked["subdomain"].as_str().unwrap().to_owned();
            assert!(
                world.name.as_ref().is_none_or(|there| *there == name),
                "a name is never replaced"
            );
            world.names_asked.push(name.clone());
            if world.name_forbidden {
                return no(403, 10000);
            }
            if world.names_taken > 0 {
                world.names_taken -= 1;
                return no(409, 10036);
            }
            if world.name_fails > 0 {
                world.name_fails -= 1;
                return no(500, 10013);
            }
            if std::mem::take(&mut world.name_late) {
                world.late_name = Some(name);
                return no(500, 10013);
            }
            world.name = Some(name.clone());
            if world.cut_name {
                return None;
            }
            if world.name_answer_500 {
                return no(500, 10002);
            }
            ok(json!({ "subdomain": name }))
        }
        ("PUT", _, Some(name)) => {
            let text = String::from_utf8_lossy(body);
            let metadata = text.split("application/json\r\n\r\n").nth(1).unwrap();
            let metadata: Value =
                serde_json::from_str(metadata.split("\r\n--").next().unwrap()).unwrap();
            assert_eq!(metadata["observability"]["enabled"], false);
            assert!(text.contains("\0asm-test-module"));
            if metadata.get("keep_bindings").is_some() {
                // An update: no password goes out, none is dropped, the storage stays.
                assert_eq!(metadata["keep_bindings"], json!(["secret_text"]));
                assert!(metadata.get("migrations").is_none());
                let kinds: Vec<&str> = metadata["bindings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|b| b["type"].as_str().unwrap())
                    .collect();
                assert_eq!(
                    kinds,
                    [
                        "durable_object_namespace",
                        "ratelimit",
                        "ratelimit",
                        "ratelimit"
                    ]
                );
                assert!(!text.contains(&world.secret));
                if let Some(status) = world.write_status {
                    return no(status, 10000);
                }
                if world.cut_write != Some(false) {
                    world.updates += 1;
                    world.version = Some(crate::SERVER_VERSION);
                }
                if world.cut_write.is_some() {
                    return None;
                }
                return ok(json!({ "id": name }));
            }
            if !world.claimed.iter().any(|(n, _)| n == name) {
                world.overwritten.push(name.to_owned());
            }
            if let Some(status) = world.upload_status {
                return no(status, 10000);
            }
            let secret = metadata["bindings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["type"] == "secret_text")
                .unwrap();
            secret["text"]
                .as_str()
                .unwrap()
                .clone_into(&mut world.secret);
            if world.cut_upload {
                return None;
            }
            ok(json!({ "id": name }))
        }
        ("POST", _, Some(_)) if rest.ends_with("/subdomain") => {
            ok(json!({ "enabled": true, "previews_enabled": false }))
        }
        _ => panic!("not a call of the set-up: {method} {path}"),
    }
}

fn id_of(world: &World, name: &str) -> String {
    if let Some((_, id)) = world.other_ids.iter().find(|(other, _)| other == name) {
        return id.clone();
    }
    let hex = name
        .bytes()
        .fold(String::new(), |hex, b| hex + &format!("{b:02x}"));
    format!("{hex:0>32}")
}

/// One request off a socket: the head and the body its length names.
fn read_request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
            let length = head
                .lines()
                .find_map(|l| {
                    let (name, value) = l.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            if buf.len() >= end + 4 + length {
                return Some((head, buf[end + 4..].to_vec()));
            }
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

fn serve(mut stream: TcpStream, world: &Mutex<World>) {
    let Some((head, body)) = read_request(&mut stream) else {
        return;
    };
    let mut first = head.split_whitespace();
    let (method, path) = (first.next().unwrap(), first.next().unwrap());
    let mut world = world.lock().unwrap();
    world.log.push(format!("{method} {path}"));
    if let Some((status, text)) = answer(&mut world, method, path, &head, &body) {
        // Our server says its version on every answer; Cloudflare's own pages none.
        let version = world
            .version
            .filter(|_| path == "/v1/creation" && status != 404)
            .map_or(String::new(), |v| format!("x-delu-sync-version: {v}\r\n"));
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\n{version}content-length: {}\r\nconnection: close\r\n\r\n{text}",
            text.len()
        );
    }
}
