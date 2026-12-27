//! The set-up against a fake Cloudflare on loopback. No test reaches beyond this computer.
#![cfg(not(target_arch = "wasm32"))]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use delu_cloudflare::{Cloudflare, Config, Ended, NotStarted, ServerFiles, Setup, State, Why};
use delu_ports::{HttpClient, HttpRequest, HttpResponse, PortError, PortFuture};
use futures::executor::block_on;
use serde_json::{Value, json};

const ACCOUNT: &str = "abababababababababababababababab";
const OTHER: &str = "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";

#[derive(Default)]
struct World {
    accounts: Vec<(&'static str, &'static str)>,
    workers: Vec<String>,
    name: Option<String>,
    /// Refuses this many workers.dev names as taken; with 403, every one.
    names_taken: u32,
    name_forbidden: bool,
    upload_status: Option<u16>,
    /// Takes the upload and closes without an answer.
    cut_upload: bool,
    /// Answers of the new address before the good ones, then these after the first good.
    early_404: u32,
    late_404: u32,
    never_ready: bool,
    good_answers: u32,
    secret: String,
    revoked: Vec<String>,
    log: Vec<String>,
}

#[derive(Clone)]
struct Fake {
    world: Arc<Mutex<World>>,
    base: String,
}

impl Fake {
    fn new(change: impl FnOnce(&mut World)) -> Self {
        let mut world = World {
            accounts: vec![(ACCOUNT, "Mine")],
            workers: vec!["personal-site".into()],
            name: Some("someone".into()),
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

    fn config(&self) -> Config {
        Config {
            client_id: "test-client".into(),
            dash: self.base.clone(),
            api: self.base.clone(),
            server: Some(self.base.clone()),
            ports: vec![0],
            browser_wait: Duration::from_secs(20),
            choice_wait: Duration::from_secs(20),
            ready_wait: Duration::from_secs(5),
            new_name_wait: Duration::from_secs(5),
            pause: Duration::from_millis(5),
        }
    }

    fn app(&self) -> Cloudflare {
        Cloudflare::new(self.config(), Some(files()))
    }

    fn log(&self) -> Vec<String> {
        self.world.lock().unwrap().log.clone()
    }

    fn asked(&self, start: &str) -> usize {
        self.log().iter().filter(|l| l.starts_with(start)).count()
    }

    fn workers(&self) -> Vec<String> {
        self.world.lock().unwrap().workers.clone()
    }

    fn given_back(&self) -> bool {
        self.world.lock().unwrap().revoked == ["refresh", "access"]
    }
}

fn start(app: &Cloudflare) -> Setup {
    app.start(Arc::new(Plain)).unwrap()
}

fn packed(bytes: &[u8]) -> &'static [u8] {
    miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6).leak()
}

fn files() -> ServerFiles {
    ServerFiles {
        script: packed(b"export default {}"),
        wasm: packed(b"\0asm-test-module"),
    }
}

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
        return Some((
            200,
            json!({ "access_token": "access", "refresh_token": "refresh" }).to_string(),
        ));
    }
    if path == "/oauth2/revoke" {
        let body = String::from_utf8_lossy(body);
        let token = body.split('&').find_map(|kv| kv.strip_prefix("token="));
        world.revoked.push(token.unwrap_or_default().to_owned());
        return Some((200, String::new()));
    }
    if path == "/v1/creation" {
        if world.never_ready || world.early_404 > 0 {
            world.early_404 = world.early_404.saturating_sub(1);
            return Some((404, "<h1>Not found</h1>".into()));
        }
        if world.good_answers > 0 && world.late_404 > 0 {
            world.late_404 -= 1;
            return Some((404, "<h1>Not found</h1>".into()));
        }
        let wanted = format!(
            "x-delu-creation-secret: {}",
            URL_SAFE_NO_PAD.encode(&world.secret)
        );
        if head.lines().any(|l| l.eq_ignore_ascii_case(&wanted)) {
            world.good_answers += 1;
            return Some((204, String::new()));
        }
        return Some((
            403,
            json!({ "error": { "code": "creation_closed" } }).to_string(),
        ));
    }
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer access")
    );
    if path == "/client/v4/accounts?per_page=50" {
        return ok(world
            .accounts
            .iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect());
    }
    let (_, rest) = path.split_once("/workers/").expect("a Workers call");
    let worker = rest
        .strip_prefix("scripts/")
        .map(|w| w.split(['/', '?']).next().unwrap_or(w));
    match (method, rest, worker) {
        ("GET", "scripts", _) => ok(world.workers.iter().map(|w| json!({ "id": w })).collect()),
        ("GET", "subdomain", _) => match &world.name {
            Some(name) => ok(json!({ "subdomain": name })),
            None => no(404, 10007),
        },
        ("PUT", "subdomain", _) => {
            assert!(world.name.is_none(), "a name is never replaced");
            if world.name_forbidden {
                return no(403, 10000);
            }
            if world.names_taken > 0 {
                world.names_taken -= 1;
                return no(409, 10036);
            }
            let asked: Value = serde_json::from_slice(body).unwrap();
            let name = asked["subdomain"].as_str().unwrap().to_owned();
            world.name = Some(name.clone());
            ok(json!({ "subdomain": name }))
        }
        ("PUT", _, Some(name)) => {
            assert!(
                !world.workers.iter().any(|w| w == name),
                "never overwritten"
            );
            if let Some(status) = world.upload_status {
                return no(status, 10000);
            }
            let text = String::from_utf8_lossy(body);
            let metadata = text.split("application/json\r\n\r\n").nth(1).unwrap();
            let metadata: Value =
                serde_json::from_str(metadata.split("\r\n--").next().unwrap()).unwrap();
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
            assert_eq!(metadata["observability"]["enabled"], false);
            assert!(text.contains("\0asm-test-module"));
            world.workers.push(name.to_owned());
            if world.cut_upload {
                return None;
            }
            ok(json!({ "id": name }))
        }
        ("POST", _, Some(_)) if rest.ends_with("/subdomain") => ok(json!({ "enabled": true })),
        ("DELETE", _, Some(name)) => {
            assert_ne!(name, "personal-site");
            world.workers.retain(|w| w != name);
            ok(Value::Null)
        }
        _ => panic!("not a call of the set-up: {method} {path}"),
    }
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
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
            text.len()
        );
    }
}

/// The smallest HTTP client that can talk to the fake.
struct Plain;

impl HttpClient for Plain {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move { exchange(&request).ok_or_else(|| PortError::Io("lost".into())) })
    }
}

fn exchange(request: &HttpRequest) -> Option<HttpResponse> {
    let rest = request.url.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/')?;
    assert!(
        host.starts_with("127.0.0.1:"),
        "a test stays on this computer"
    );
    let mut stream = TcpStream::connect(host).ok()?;
    let mut head = format!(
        "{:?} /{path} HTTP/1.1\r\nhost: {host}\r\ncontent-length: {}\r\nconnection: close\r\n",
        request.method,
        request.body.len()
    )
    .replacen("Get", "GET", 1)
    .replacen("Put", "PUT", 1)
    .replacen("Post", "POST", 1)
    .replacen("Delete", "DELETE", 1);
    for (name, value) in &request.headers {
        head.extend([name, ": ", value, "\r\n"]);
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).ok()?;
    stream.write_all(&request.body).ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    let text = String::from_utf8_lossy(&answer);
    let (head, body) = text.split_once("\r\n\r\n")?;
    Some(HttpResponse {
        status: head.split_whitespace().nth(1)?.parse().ok()?,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    })
}

fn next(setup: &mut Setup) -> State {
    block_on(setup.next()).expect("a state")
}

/// The sign-in link's \`state\`, and the port it comes back to.
fn link(setup: &mut Setup) -> (u16, String) {
    let State::WaitingForBrowser { url } = next(setup) else {
        panic!("expected the link first")
    };
    for part in [
        "response_type=code",
        "client_id=test-client",
        "code_challenge_method=S256",
        "code_challenge=",
        "scope=workers-scripts.admin",
    ] {
        assert!(url.contains(part), "{part} in {url}");
    }
    let value = |key: &str| {
        let (_, rest) = url.split_once(key).unwrap();
        rest.split('&').next().unwrap().to_owned()
    };
    let redirect = value("redirect_uri=");
    let port = redirect
        .strip_prefix("http%3A%2F%2Flocalhost%3A")
        .and_then(|r| r.strip_suffix("%2Fcallback"))
        .unwrap()
        .parse()
        .unwrap();
    (port, value("state="))
}

/// What the browser does when Cloudflare sends it back.
fn back(port: u16, query: &str) -> String {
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

fn allow(setup: &mut Setup) -> u16 {
    let (port, state) = link(setup);
    let page = back(port, &format!("code=the-code&state={state}"));
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("Go back to Delupad"));
    port
}

/// Every state up to and with the last one.
fn rest(setup: &mut Setup) -> Vec<State> {
    let mut states = Vec::new();
    while let Some(state) = block_on(setup.next()) {
        states.push(state);
    }
    states
}

fn ended(states: &[State]) -> &Ended {
    match states.last() {
        Some(State::Ended(ended)) => ended,
        other => panic!("expected no server: {other:?}"),
    }
}

/// Runs a set-up that the person allows.
fn run(fake: &Fake) -> Vec<State> {
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    rest(&mut setup)
}

#[test]
fn an_empty_client_id_or_no_server_file_is_not_available() {
    let no_client = Cloudflare::new(Config::default(), Some(files()));
    let fake = Fake::new(|_| {});
    let no_server = Cloudflare::new(fake.config(), None);
    for app in [no_client, no_server] {
        assert!(!app.available());
        assert_eq!(
            app.start(Arc::new(Plain)).unwrap_err(),
            NotStarted::NotAvailable
        );
    }
    assert!(
        delu_cloudflare::CLIENT_ID.is_empty(),
        "no public client yet"
    );
}

#[test]
fn a_server_is_made_and_the_permission_given_back() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = start(&app);
    let port = allow(&mut setup);
    let states = rest(&mut setup);
    let State::Done(server) = states.last().unwrap() else {
        panic!("{states:?}")
    };
    assert_eq!(states.first(), Some(&State::SettingUp));
    assert_eq!(server.address, fake.base);
    assert_eq!(server.password.expose(), fake.world.lock().unwrap().secret);
    assert_eq!(server.password.expose().len(), 32);
    assert_eq!(server.existing, [""; 0]);
    assert_eq!(fake.workers(), ["personal-site", "delupad-sync"]);
    assert_eq!(fake.asked("PUT "), 1, "no workers.dev name was made");
    assert!(fake.given_back());
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(),
        "closed"
    );
}

#[test]
fn refused_asks_cloudflare_nothing() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = start(&app);
    let (port, state) = link(&mut setup);
    let page = back(port, &format!("error=access_denied&state={state}"));
    assert!(page.contains("Nothing was allowed"));
    assert_eq!(ended(&rest(&mut setup)).why, Why::Refused);
    assert_eq!(fake.log(), [""; 0]);
}

#[test]
fn a_wrong_state_is_left_alone_and_cancel_ends_the_wait() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut setup = start(&app);
    let (port, state) = link(&mut setup);
    for wrong in ["x".repeat(state.len()), "short".into()] {
        let page = back(port, &format!("code=the-code&state={wrong}"));
        assert!(page.starts_with("HTTP/1.1 400"), "{page}");
    }
    setup.cancel();
    assert_eq!(ended(&rest(&mut setup)).why, Why::Cancelled);
    assert_eq!(fake.log(), [""; 0], "no code was swapped");
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err(),
        "closed"
    );
}

#[test]
fn pressed_twice_runs_once_and_can_start_again() {
    let fake = Fake::new(|_| {});
    let app = fake.app();
    let mut first = start(&app);
    assert_eq!(
        app.start(Arc::new(Plain)).unwrap_err(),
        NotStarted::AlreadyRunning
    );
    link(&mut first);
    first.cancel();
    rest(&mut first);
    let mut again = start(&app);
    link(&mut again);
}

#[test]
fn a_browser_that_never_returns_times_out() {
    let fake = Fake::new(|_| {});
    let mut config = fake.config();
    config.browser_wait = Duration::from_millis(50);
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    link(&mut setup);
    assert_eq!(ended(&rest(&mut setup)).why, Why::TimedOut);
}

#[test]
fn the_first_free_port_is_taken_and_all_busy_says_so() {
    let fake = Fake::new(|_| {});
    let holder = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let held = holder.local_addr().unwrap().port();

    let mut config = fake.config();
    config.ports = vec![held, 0];
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    assert_ne!(link(&mut setup).0, held);

    let mut config = fake.config();
    config.ports = vec![held];
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    assert_eq!(ended(&rest(&mut setup)).why, Why::PortBusy);
}

#[test]
fn several_accounts_come_back_as_a_choice() {
    let fake = Fake::new(|w| w.accounts.push((OTHER, "Work")));
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    assert_eq!(next(&mut setup), State::SettingUp);
    let State::ChooseAccount(accounts) = next(&mut setup) else {
        panic!("expected a choice")
    };
    assert_eq!(
        accounts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["Mine", "Work"]
    );
    setup.choose("not-one-of-them");
    setup.choose(OTHER);
    assert!(matches!(rest(&mut setup).last(), Some(State::Done(_))));
    let in_work = format!("/client/v4/accounts/{OTHER}/");
    assert!(
        fake.log()
            .iter()
            .filter(|l| l.contains("/workers/"))
            .all(|l| l.contains(&in_work))
    );
}

#[test]
fn no_ticked_account_makes_nothing() {
    let fake = Fake::new(|w| w.accounts.clear());
    assert_eq!(ended(&run(&fake)).why, Why::NoAccount);
    assert_eq!(fake.asked("PUT "), 0);
    assert!(fake.given_back());
}

#[test]
fn a_name_taken_is_never_touched() {
    let fake = Fake::new(|w| w.workers.push("delupad-sync".into()));
    let states = run(&fake);
    let Some(State::Done(server)) = states.last() else {
        panic!("{states:?}")
    };
    assert_eq!(server.existing, ["delupad-sync"]);
    assert_eq!(
        fake.workers(),
        ["personal-site", "delupad-sync", "delupad-sync-2"]
    );
    assert!(
        !fake
            .log()
            .iter()
            .any(|l| l.ends_with("/scripts/delupad-sync"))
    );
}

#[test]
fn every_name_taken_says_so_with_the_names() {
    let fake = Fake::new(|w| {
        w.workers.push("delupad-sync".into());
        w.workers
            .extend((2..=9).map(|n| format!("delupad-sync-{n}")));
        w.name = None;
    });
    let states = run(&fake);
    assert_eq!(ended(&states).why, Why::NameTaken);
    assert_eq!(ended(&states).existing.len(), 9);
    assert_eq!(fake.asked("PUT "), 0, "not even a workers.dev name");
    assert!(fake.given_back());
}

#[test]
fn an_account_without_a_name_gets_a_neutral_one() {
    let fake = Fake::new(|w| {
        w.name = None;
        w.names_taken = 2;
    });
    assert!(matches!(run(&fake).last(), Some(State::Done(_))));
    let name = fake.world.lock().unwrap().name.clone().unwrap();
    let tail = name.strip_prefix("notes-").unwrap();
    assert_eq!(tail.len(), 8);
    assert!(
        tail.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    );
}

#[test]
fn a_name_cloudflare_will_not_give_ends_with_nothing_made() {
    for (forbidden, taken, tries) in [(true, 0, 1), (false, 9, 5)] {
        let fake = Fake::new(|w| {
            w.name = None;
            w.name_forbidden = forbidden;
            w.names_taken = taken;
        });
        assert_eq!(ended(&run(&fake)).why, Why::NoWorkersName);
        assert_eq!(fake.asked("PUT "), tries);
        assert_eq!(fake.workers(), ["personal-site"]);
        assert!(fake.given_back());
    }
}

#[test]
fn an_upload_cut_off_half_way_is_removed() {
    let fake = Fake::new(|w| w.cut_upload = true);
    let states = run(&fake);
    assert_eq!(ended(&states).why, Why::Offline);
    assert_eq!(ended(&states).left_behind, None);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn a_refused_upload_deletes_nothing() {
    let fake = Fake::new(|w| w.upload_status = Some(403));
    assert_eq!(ended(&run(&fake)).why, Why::Failed);
    assert_eq!(fake.asked("DELETE "), 0);
    assert!(fake.given_back());
}

#[test]
fn a_404_after_a_good_answer_is_asked_again() {
    let fake = Fake::new(|w| {
        w.early_404 = 2;
        w.late_404 = 1;
    });
    let states = run(&fake);
    assert!(states.contains(&State::NotReadyYet));
    assert!(matches!(states.last(), Some(State::Done(_))));
    assert_eq!(fake.asked("GET /v1/creation"), 2 + 1 + 1 + 3);
}

#[test]
fn an_address_that_never_answers_is_removed() {
    let fake = Fake::new(|w| w.never_ready = true);
    let mut config = fake.config();
    config.ready_wait = Duration::from_millis(50);
    let app = Cloudflare::new(config, Some(files()));
    let mut setup = start(&app);
    allow(&mut setup);
    assert_eq!(ended(&rest(&mut setup)).why, Why::NeverAnswered);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}

#[test]
fn cancelled_after_the_upload_leaves_nothing() {
    let fake = Fake::new(|w| w.never_ready = true);
    let app = fake.app();
    let mut setup = start(&app);
    allow(&mut setup);
    while next(&mut setup) != State::NotReadyYet {}
    setup.cancel();
    assert_eq!(ended(&rest(&mut setup)).why, Why::Cancelled);
    assert_eq!(fake.workers(), ["personal-site"]);
    assert!(fake.given_back());
}
