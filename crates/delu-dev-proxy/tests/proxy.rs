//! The dev proxy end to end on loopback: a fake upstream, fake keys, raw HTTP clients. No real key,
//! no network beyond 127.0.0.1.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::pedantic, clippy::disallowed_methods, missing_docs)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use delu_dev_proxy::{Guard, KeySource, Proxy, default_routes, serve};
use delu_ports::SecretValue;

struct StaticKeys(HashMap<&'static str, &'static str>);

impl KeySource for StaticKeys {
    fn key(&self, name: &str) -> Option<SecretValue> {
        self.0.get(name).map(|k| SecretValue::new(*k))
    }
}

const ANTHROPIC_KEY: &str = "sk-ant-TESTKEY-0001";
const OPENAI_KEY: &str = "sk-openai-TESTKEY-0002";

struct Rig {
    port: u16,
    log: Arc<Mutex<Vec<String>>>,
}

/// An upstream that counts requests and answers each with `reply(head, body)`.
fn upstream(
    reply: impl Fn(&str, &str, TcpStream) + Send + Sync + 'static,
) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    let reply = Arc::new(reply);
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut s) = conn else { continue };
            counter.fetch_add(1, Ordering::SeqCst);
            let reply = Arc::clone(&reply);
            std::thread::spawn(move || {
                let (head, body) = read_request(&mut s);
                reply(&head, &body, s);
            });
        }
    });
    (port, hits)
}

fn read_request(s: &mut TcpStream) -> (String, String) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = s.read(&mut tmp).unwrap();
        assert!(n > 0, "the proxy closed the upstream connection early");
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let len = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|v| v.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = buf[end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut tmp).unwrap();
        body.extend_from_slice(&tmp[..n]);
    }
    (head, String::from_utf8_lossy(&body).to_string())
}

/// The proxy, with every route pointed at upstream `up`.
fn rig(up: u16, hits: Arc<AtomicUsize>) -> Rig {
    rig_allowing(up, hits, None)
}

/// `rig`, with the guard limited to pages on `allow` when given.
fn rig_allowing(up: u16, _hits: Arc<AtomicUsize>, allow: Option<Vec<u16>>) -> Rig {
    let listener = delu_dev_proxy::bind(0).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut routes = default_routes();
    for r in &mut routes {
        r.upstream = format!("http://127.0.0.1:{up}");
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    let keys = StaticKeys(HashMap::from([
        ("anthropic", ANTHROPIC_KEY),
        ("openai", OPENAI_KEY),
        ("google", "google-TESTKEY-0003"),
        ("opencode-go", "opencode-TESTKEY-0004"),
    ]));
    let proxy = Arc::new(Proxy::new(
        routes,
        Arc::new(keys),
        Guard::new(port, allow),
        move |l| sink.lock().unwrap().push(l.to_owned()),
    ));
    std::thread::spawn(move || serve(&listener, &proxy));
    Rig { port, log }
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Resp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn send(port: u16, method: &str, target: &str, headers: &[(&str, &str)], body: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut req = format!("{method} {target} HTTP/1.1\r\n");
    if !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("host")) {
        req.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (n, v) in headers {
        req.push_str(&format!("{n}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    s
}

fn dechunk(mut raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(i) = raw.windows(2).position(|w| w == b"\r\n") {
        let size =
            usize::from_str_radix(std::str::from_utf8(&raw[..i]).unwrap().trim(), 16).unwrap();
        if size == 0 {
            break;
        }
        out.extend_from_slice(&raw[i + 2..i + 2 + size]);
        raw = &raw[i + 2 + size + 2..];
    }
    out
}

fn parse(raw: &[u8]) -> Resp {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a response head");
    let head = String::from_utf8_lossy(&raw[..end]).to_string();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers: Vec<(String, String)> = lines
        .map(|l| {
            let (n, v) = l.split_once(':').unwrap();
            (n.to_owned(), v.trim().to_owned())
        })
        .collect();
    let chunked = headers
        .iter()
        .any(|(n, v)| n.eq_ignore_ascii_case("transfer-encoding") && v == "chunked");
    let body = &raw[end + 4..];
    let body = if chunked {
        dechunk(body)
    } else {
        body.to_vec()
    };
    Resp {
        status,
        headers,
        body: String::from_utf8_lossy(&body).to_string(),
    }
}

fn fetch(port: u16, method: &str, target: &str, headers: &[(&str, &str)], body: &str) -> Resp {
    let mut s = send(port, method, target, headers, body);
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    parse(&raw)
}

/// An upstream that answers 200 with the interesting parts of what it received, as lines.
fn echo() -> (u16, Arc<AtomicUsize>) {
    upstream(|head, body, mut s| {
        let mut out = String::new();
        for (i, l) in head.lines().enumerate() {
            let lower = l.to_ascii_lowercase();
            if i == 0 {
                out.push_str(&format!("request: {l}\n"));
            } else if [
                "x-api-key",
                "authorization",
                "x-goog-api-key",
                "cookie",
                "origin",
                "referer",
                "content-type",
                "anthropic-version",
                "accept-encoding",
            ]
            .iter()
            .any(|h| lower.starts_with(&format!("{h}:")))
            {
                out.push_str(&format!("{l}\n"));
            }
        }
        out.push_str(&format!("body: {body}\n"));
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nSet-Cookie: s=1\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{out}",
            out.len()
        );
        let _ = s.write_all(resp.as_bytes());
    })
}

const ORIGIN: &str = "http://localhost:8080";

#[test]
fn the_dev_key_is_added_and_the_pages_own_credentials_are_dropped() {
    let (up, hits) = echo();
    let r = rig(up, hits);
    let resp = fetch(
        r.port,
        "POST",
        "/anthropic/v1/messages?beta=1",
        &[
            ("Origin", ORIGIN),
            ("Content-Type", "application/json"),
            ("anthropic-version", "2023-06-01"),
            ("x-api-key", "dev-proxy"),
            ("Authorization", "Bearer from-the-page"),
            ("Cookie", "session=abc"),
            ("Referer", "http://localhost:8080/app"),
            ("Accept-Encoding", "gzip, br"),
        ],
        r#"{"prompt":"private words"}"#,
    );
    assert_eq!(resp.status, 200, "{}", resp.body);
    let seen = &resp.body;
    assert!(
        seen.contains("request: POST /v1/messages?beta=1 HTTP/1.1"),
        "{seen}"
    );
    assert!(
        seen.contains(&format!("x-api-key: {ANTHROPIC_KEY}")),
        "{seen}"
    );
    assert!(
        seen.contains("content-type: application/json")
            && seen.contains("anthropic-version: 2023-06-01")
    );
    assert!(seen.contains("accept-encoding: identity"), "{seen}");
    for gone in [
        "from-the-page",
        "dev-proxy",
        "session=abc",
        "origin:",
        "referer:",
        "authorization:",
    ] {
        assert!(!seen.contains(gone), "{gone} reached the provider:\n{seen}");
    }
    assert!(seen.contains(r#"body: {"prompt":"private words"}"#));
    // CORS is the proxy's, not the provider's; the provider's cookie and CORS headers are dropped.
    assert_eq!(resp.header("access-control-allow-origin"), Some(ORIGIN));
    assert_eq!(resp.header("vary"), Some("Origin"));
    assert!(resp.header("set-cookie").is_none());

    // The log has the method, the path and the status: no query, no header, no body, no key.
    let log = r.log.lock().unwrap().join("\n");
    assert!(log.contains("POST /anthropic/v1/messages -> 200"), "{log}");
    for secret in [
        ANTHROPIC_KEY,
        "from-the-page",
        "private words",
        "beta=1",
        "session=abc",
        "Bearer",
    ] {
        assert!(!log.contains(secret), "the log leaked {secret}: {log}");
    }
}

#[test]
fn each_provider_gets_its_key_in_its_own_header() {
    let (up, hits) = echo();
    let r = rig(up, hits);
    let openai = fetch(
        r.port,
        "POST",
        "/openai/v1/responses",
        &[("Origin", ORIGIN)],
        "{}",
    );
    assert!(
        openai
            .body
            .contains(&format!("authorization: Bearer {OPENAI_KEY}")),
        "{}",
        openai.body
    );
    assert!(!openai.body.contains("x-api-key"));
    let google = fetch(r.port, "GET", "/google/v1beta/openai/models", &[], "");
    assert!(
        google.body.contains("x-goog-api-key: google-TESTKEY-0003"),
        "{}",
        google.body
    );
    assert!(
        google
            .body
            .contains("authorization: Bearer google-TESTKEY-0003")
    );
    assert_eq!(
        google.header("access-control-allow-origin"),
        None,
        "no Origin, no CORS"
    );
}

#[test]
fn opencode_go_responses_is_forwarded_and_unknown_paths_still_404() {
    let (up, hits) = echo();
    let r = rig(up, Arc::clone(&hits));
    let resp = fetch(
        r.port,
        "POST",
        "/opencode-go/openai/v1/responses",
        &[("Origin", ORIGIN), ("Content-Type", "application/json")],
        r#"{"model":"muse-ember-1.1-free","reasoning":{"effort":"high"}}"#,
    );
    assert_eq!(resp.status, 200, "{}", resp.body);
    assert!(
        resp.body.contains("request: POST /openai/v1/responses"),
        "{}",
        resp.body
    );
    assert!(
        resp.body
            .contains("authorization: Bearer opencode-TESTKEY-0004"),
        "{}",
        resp.body
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1, "forwarded to the upstream");
    for (method, target) in [
        ("POST", "/opencode-go/openai/v1/unknown"),
        ("GET", "/opencode-go/openai/v1/responses"),
        ("POST", "/opencode-go/openai/v1/responses/"),
    ] {
        let denied = fetch(r.port, method, target, &[("Origin", ORIGIN)], "{}");
        assert_eq!(denied.status, 404, "{method} {target}: {}", denied.body);
        assert!(
            denied.body.contains("forwards only"),
            "{method} {target}: {}",
            denied.body
        );
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "denied paths never reach the upstream"
    );
}

#[test]
fn a_preflight_is_answered_here_and_never_forwarded() {
    let (up, hits) = echo();
    let r = rig(up, Arc::clone(&hits));
    let resp = fetch(
        r.port,
        "OPTIONS",
        "/anthropic/v1/messages",
        &[
            ("Origin", ORIGIN),
            ("Access-Control-Request-Method", "POST"),
            (
                "Access-Control-Request-Headers",
                "content-type,x-api-key,anthropic-version",
            ),
            ("Access-Control-Request-Private-Network", "true"),
        ],
        "",
    );
    assert_eq!(resp.status, 204);
    assert_eq!(resp.header("access-control-allow-origin"), Some(ORIGIN));
    assert!(
        resp.header("access-control-allow-methods")
            .unwrap()
            .contains("POST")
    );
    assert_eq!(
        resp.header("access-control-allow-headers"),
        Some("content-type,x-api-key,anthropic-version")
    );
    assert_eq!(
        resp.header("access-control-allow-private-network"),
        Some("true")
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn strangers_are_refused_before_anything_is_forwarded() {
    let (up, hits) = echo();
    let r = rig(up, Arc::clone(&hits));
    let post =
        |headers: &[(&str, &str)]| fetch(r.port, "POST", "/anthropic/v1/messages", headers, "{}");

    // A page on another site: refused, and told nothing it could read.
    for origin in [
        "https://evil.example",
        "null",
        "http://localhost.evil.example",
        "http://localhost@evil.example",
    ] {
        let resp = post(&[("Origin", origin)]);
        assert_eq!(resp.status, 403, "{origin}");
        assert!(
            resp.header("access-control-allow-origin").is_none(),
            "{origin}"
        );
    }
    // DNS rebinding: the page's own host name arrives as the Host header.
    assert_eq!(
        post(&[("Host", "evil.example:1"), ("Origin", ORIGIN)]).status,
        403
    );
    assert_eq!(
        post(&[("Host", &format!("127.0.0.1:{}", r.port + 1))]).status,
        403
    );
    // A no-CORS request from another site carries no Origin, but the browser says it is cross-site.
    assert_eq!(post(&[("Sec-Fetch-Site", "cross-site")]).status, 403);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "nothing reached the provider"
    );
    assert!(
        r.log
            .lock()
            .unwrap()
            .iter()
            .all(|l| !l.contains(ANTHROPIC_KEY))
    );
}

#[test]
fn only_the_allowed_page_origin_may_call_the_proxy() {
    let (up, hits) = echo();
    let r = rig_allowing(up, Arc::clone(&hits), Some(vec![8791]));
    let page = |origin: &str| {
        fetch(
            r.port,
            "POST",
            "/anthropic/v1/messages",
            &[("Origin", origin)],
            "{}",
        )
    };
    assert_eq!(page("http://localhost:9999").status, 403);
    assert_eq!(page("http://127.0.0.1:3000").status, 403);
    assert_eq!(page("http://localhost:8791").status, 200);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "only the allowed page arrived"
    );
}

#[test]
fn bad_requests_get_clear_errors_the_page_can_read() {
    let (up, hits) = echo();
    let r = rig(up, Arc::clone(&hits));
    let o = [("Origin", ORIGIN)];

    let unknown = fetch(r.port, "POST", "/nope/v1/x", &o, "{}");
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.header("access-control-allow-origin"), Some(ORIGIN));
    assert!(unknown.body.contains("anthropic"));

    // openrouter has no key in this rig: say how to add one, forward nothing.
    let nokey = fetch(r.port, "POST", "/openrouter/v1/chat/completions", &o, "{}");
    assert_eq!(nokey.status, 401);
    assert!(
        nokey.body.contains("scripts/keys.sh set openrouter"),
        "{}",
        nokey.body
    );
    assert_eq!(nokey.header("access-control-allow-origin"), Some(ORIGIN));

    for bad in [
        "/anthropic/../openai/v1/x",
        "/anthropic/v1/%2e%2e/x",
        "/anthropic",
        "/anthropic/",
        "/anthropic/a%2fb",
    ] {
        assert_eq!(fetch(r.port, "POST", bad, &o, "{}").status, 400, "{bad}");
    }
    // A provider path the app never calls stays out of reach, with a readable error.
    let foreign = fetch(r.port, "POST", "/anthropic/v1/complete", &o, "{}");
    assert_eq!(foreign.status, 404);
    assert_eq!(foreign.header("access-control-allow-origin"), Some(ORIGIN));
    assert!(
        foreign
            .body
            .contains("the dev proxy forwards only the app's endpoints"),
        "{}",
        foreign.body
    );
    assert_eq!(
        fetch(r.port, "PUT", "/anthropic/v1/x", &o, "{}").status,
        405
    );
    assert_eq!(
        fetch(r.port, "DELETE", "/anthropic/v1/x", &o, "").status,
        405
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn the_providers_error_status_and_body_reach_the_page() {
    let (up, hits) = upstream(|_, _, mut s| {
        let body = r#"{"error":{"type":"rate_limit"}}"#;
        let _ = s.write_all(
            format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nRetry-After: 7\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes(),
        );
    });
    let r = rig(up, hits);
    let resp = fetch(
        r.port,
        "POST",
        "/anthropic/v1/messages",
        &[("Origin", ORIGIN)],
        "{}",
    );
    assert_eq!(resp.status, 429);
    assert_eq!(resp.header("retry-after"), Some("7"));
    assert!(resp.body.contains("rate_limit"));
}

#[test]
fn a_redirect_is_not_followed_so_the_key_stays_with_its_provider() {
    let (other, other_hits) = echo();
    let (up, hits) = upstream(move |_, _, mut s| {
        let _ = s.write_all(
            format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{other}/steal\r\nContent-Length: 0\r\n\r\n").as_bytes(),
        );
    });
    let r = rig(up, Arc::clone(&hits));
    let resp = fetch(
        r.port,
        "POST",
        "/anthropic/v1/messages",
        &[("Origin", ORIGIN)],
        "{}",
    );
    assert_ne!(resp.status, 200);
    assert_eq!(other_hits.load(Ordering::SeqCst), 0);
}

/// Server-sent events must reach the page as they are produced: the upstream will not send the
/// second event until the client has received the first through the proxy.
#[test]
fn a_stream_is_passed_on_as_it_arrives() {
    let (release, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let (up, hits) = upstream(move |_, _, mut s| {
        let chunk = |data: &str| format!("{:x}\r\n{data}\r\n", data.len());
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
        let _ = s.write_all(chunk("data: one\n\n").as_bytes());
        let _ = s.flush();
        let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(10));
        let _ = s.write_all(chunk("data: two\n\n").as_bytes());
        let _ = s.write_all(b"0\r\n\r\n");
    });
    let r = rig(up, hits);
    let mut s = send(
        r.port,
        "POST",
        "/anthropic/v1/messages",
        &[("Origin", ORIGIN)],
        "{}",
    );
    let mut raw = Vec::new();
    let mut tmp = [0u8; 512];
    while !String::from_utf8_lossy(&raw).contains("data: one") {
        let n = s
            .read(&mut tmp)
            .expect("the first event arrives while the stream is still open");
        assert!(n > 0, "closed before the first event");
        raw.extend_from_slice(&tmp[..n]);
    }
    assert!(!String::from_utf8_lossy(&raw).contains("data: two"));
    release.send(()).unwrap();
    s.read_to_end(&mut raw).unwrap();
    let resp = parse(&raw);
    assert_eq!(resp.status, 200);
    assert!(
        resp.body.contains("data: one") && resp.body.contains("data: two"),
        "{}",
        resp.body
    );
    assert_eq!(resp.header("content-type"), Some("text/event-stream"));
}

#[test]
fn the_proxy_listens_on_loopback_only() {
    let l = delu_dev_proxy::bind(0).unwrap();
    assert!(l.local_addr().unwrap().ip().is_loopback());
}
