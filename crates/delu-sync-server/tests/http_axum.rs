//! Axum adapter tests: request translation into the core handler, the
//! per-source throttle on unauthenticated routes, and the adapter body
//! cap. The full protocol flows stay in the conformance suite (handler
//! level, store-agnostic); these tests pin the adapter-only duties.
#![cfg(feature = "axum")]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use delu_sync_server::adapter_support::{ADAPTER_BODY_CAP, SMALL_BODY_CAP};
use delu_sync_server::http_axum::{AxumState, router};
use delu_sync_server::{CreationGate, Limits, ServerConfig};
use tower::ServiceExt;

use base64::Engine as _;
use delu_crypt::{
    canonical_request, device_fingerprint_text, generate_signing_key, generate_wrap_secret,
    nonce_text, sign_request, signing_public_bytes, wrap_public_bytes,
};
use delu_ports::SequenceRandomSource;
use ed25519_dalek::SigningKey;

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Minimal signing client for adapter tests that need a real vault.
struct TestClient {
    signing: SigningKey,
    ed_pub: [u8; 32],
    x_pub: [u8; 32],
    counter: u128,
}

impl TestClient {
    fn new(seed: u8) -> Self {
        let mut rng = SequenceRandomSource::new(vec![seed; 64]);
        let signing = generate_signing_key(&mut rng).unwrap();
        let x_secret = generate_wrap_secret(&mut rng).unwrap();
        Self {
            ed_pub: signing_public_bytes(&signing),
            x_pub: wrap_public_bytes(&x_secret),
            signing,
            counter: 0,
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "test signer: wall clock is the input, mirroring the adapter"
    )]
    fn signed(&mut self, method: &str, path: &str, body: &[u8]) -> Request<Body> {
        self.counter += 1;
        let nonce = self.counter.to_be_bytes();
        let fingerprint = device_fingerprint_text(&self.ed_pub);
        // The adapter stamps requests with the wall clock (the handler
        // rejects skew beyond 5 minutes), unlike the injected-time
        // conformance harness.
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        let canonical = canonical_request(
            method,
            "http://127.0.0.1:8787",
            path,
            body,
            now_ms,
            &nonce,
            &fingerprint,
        )
        .unwrap();
        let signature = sign_request(&self.signing, &canonical);
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("x-delu-device", fingerprint)
            .header("x-delu-timestamp", now_ms.to_string())
            .header("x-delu-nonce", nonce_text(&nonce))
            .header("x-delu-signature", b64url(&signature));
        if method != "GET" {
            builder = builder.header("content-type", "application/json");
        }
        builder.body(Body::from(body.to_vec())).unwrap()
    }
}
fn app() -> axum::Router {
    router(AxumState::in_memory(ServerConfig {
        origin: "http://127.0.0.1:8787".into(),
        creation_gate: CreationGate::Open,
        limits: Limits::default(),
        challenge_secret: [7u8; 32],
    }))
}

async fn call(app: &axum::Router, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    call_with_ip(app, request, "127.0.0.1:4000".parse().unwrap()).await
}

/// Like `call`, but the peer address is explicit (the throttle keys on it).
async fn call_with_ip(
    app: &axum::Router,
    mut request: Request<Body>,
    peer: std::net::SocketAddr,
) -> (StatusCode, Vec<u8>) {
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(peer));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes)
}

/// Well-formed (not valid) signature headers: passes the adapter shape
/// check so the request reaches body reading / the core.
fn shape(builder: axum::http::request::Builder) -> axum::http::request::Builder {
    builder
        .header(
            "x-delu-device",
            delu_crypt::device_fingerprint_text(&[1u8; 32]),
        )
        .header("x-delu-timestamp", "1700000000000")
        .header("x-delu-nonce", delu_crypt::nonce_text(&[2u8; 16]))
        .header("x-delu-signature", "A".repeat(86))
}
fn vault_text() -> String {
    delu_crypt::VaultId::from_bytes([1; 16]).to_string()
}

fn create_body(client: &TestClient, vault_id: &str) -> Vec<u8> {
    serde_json::json!({
        "vault_id": vault_id,
        "ed_pub": b64url(&client.ed_pub),
        "x25519_pub": b64url(&client.x_pub),
        "slot": b64url(&[7u8; 104]),
        "enrol_pub": b64url(&[3u8; 32]),
        "recovery_pub": b64url(&[4u8; 32]),
    })
    .to_string()
    .into_bytes()
}
#[tokio::test]
async fn unknown_vault_slot_answers_core_404() {
    let (status, body) = call(
        &app(),
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["error"]["code"], "vault_not_found");
}

#[tokio::test]
async fn unauthenticated_slot_route_throttles_per_source() {
    let app = app();
    for _ in 0..60 {
        let (status, _) = call(
            &app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/slot", vault_text()))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, body) = call(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["error"]["code"], "rate_limited");
}

#[tokio::test]
async fn oversized_declared_body_is_refused_before_the_store() {
    let (status, body) = call(
        &app(),
        Request::builder()
            .method("PUT")
            .uri(format!(
                "/v1/vaults/{}/blobs/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                vault_text()
            ))
            .header("content-length", (ADAPTER_BODY_CAP + 1).to_string())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["error"]["code"], "body_too_large");
}

/// Asking whether creation would be let in spends the budget creation
/// spends: it is no faster a way to guess the server's secret.
#[tokio::test]
async fn the_creation_check_and_creation_share_one_throttle() {
    let app = app();
    let check = || {
        Request::builder()
            .method("GET")
            .uri("/v1/creation")
            .body(Body::empty())
            .unwrap()
    };
    for _ in 0..120 {
        let (status, _) = call(&app, check()).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (status, _) = call(&app, check()).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let attempt = shape(Request::builder().method("POST").uri("/v1/vaults"))
        .body(Body::from("{}"))
        .unwrap();
    let (status, _) = call(&app, attempt).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn garbage_creation_body_reaches_the_core_handler() {
    let (status, _) = call(
        &app(),
        shape(
            Request::builder()
                .method("POST")
                .uri("/v1/vaults")
                .header("content-type", "application/json"),
        )
        .body(Body::from("{}"))
        .unwrap(),
    )
    .await;
    // Handler-level rejection (bad slot shape), never an adapter 404.
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn unsigned_calls_on_a_signed_route_are_refused_before_the_store_and_throttled() {
    // No signature headers at all: the adapter answers 401 without the
    // store (even for an unknown vault, where the core would say 404), and
    // repeated unsigned calls from one source throttle like any other
    // unauthenticated traffic.
    let app = app();
    let mut saw_throttle = false;
    for i in 0..140 {
        let (status, body) = call(
            &app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/changes?since=0", vault_text()))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        if i == 0 {
            assert_eq!(status, StatusCode::UNAUTHORIZED);
            let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(value["error"]["code"], "bad_signature");
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            saw_throttle = true;
            break;
        }
    }
    assert!(
        saw_throttle,
        "unsigned signed-route calls from one source must throttle"
    );
}

/// An unsigned blob upload of two chunks, and how many of them were read.
async fn refused_upload(app: &axum::Router, length: usize) -> (StatusCode, usize) {
    use futures::StreamExt as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let read = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = read.clone();
    let chunks = [vec![b'x'; length / 2], vec![b'x'; length - length / 2]];
    let body = Body::from_stream(futures::stream::iter(chunks).map(move |chunk| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok::<_, std::io::Error>(chunk)
    }));
    let (status, _) = call(
        app,
        Request::builder()
            .method("PUT")
            .uri(format!("/v1/vaults/{}/blobs/x", vault_text()))
            .header("content-length", length.to_string())
            .body(body)
            .unwrap(),
    )
    .await;
    (status, read.load(Ordering::SeqCst))
}

#[tokio::test]
async fn a_refusal_reads_the_short_body_so_the_answer_is_not_lost() {
    // A connection closed with unread bytes is reset, and the caller sees
    // a broken connection instead of the refusal.
    let app = app();
    let mut last = StatusCode::OK;
    while last != StatusCode::TOO_MANY_REQUESTS {
        let (status, read) = refused_upload(&app, 100).await;
        assert!(
            status == StatusCode::UNAUTHORIZED || status == StatusCode::TOO_MANY_REQUESTS,
            "{status}"
        );
        assert_eq!(read, 2, "{status} left the body unread");
        last = status;
    }
}

#[tokio::test]
async fn a_refusal_does_not_read_a_long_body() {
    assert_eq!(
        refused_upload(&app(), SMALL_BODY_CAP + 1).await,
        (StatusCode::UNAUTHORIZED, 0)
    );
}

#[tokio::test]
async fn ipv6_sources_share_a_slash64_bucket() {
    let app = app();
    for i in 0..60u16 {
        let peer: std::net::SocketAddr = format!("[2001:db8:1:2::{i:x}]:4000").parse().unwrap();
        let (status, _) = call_with_ip(
            &app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/slot", vault_text()))
                .body(Body::empty())
                .unwrap(),
            peer,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "request {i}");
    }
    let peer: std::net::SocketAddr = "[2001:db8:1:2::ffff]:4000".parse().unwrap();
    let (status, _) = call_with_ip(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .body(Body::empty())
            .unwrap(),
        peer,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn lower_case_vault_id_is_refused() {
    let lower = vault_text().to_lowercase();
    assert_ne!(lower, vault_text());
    let (status, body) = call(
        &app(),
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{lower}/slot"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["error"]["code"], "bad_request");
}

#[tokio::test]
async fn oversized_body_without_declared_length_is_refused_at_the_route_cap() {
    // Creation bodies are small: a 70 KiB undeclared body must be refused
    // at the 64 KiB route cap, not buffered whole and handed to the core.
    let (status, body) = call(
        &app(),
        Request::builder()
            .method("POST")
            .uri("/v1/vaults")
            .body(Body::from(vec![b'x'; 70 * 1024]))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["error"]["code"], "body_too_large");
}

#[tokio::test]
async fn broken_body_stream_is_refused_not_passed_on_empty() {
    // A stream that fails mid-body must surface as an adapter error, never
    // as an empty body handed to the core (which would answer 401 here).
    let chunks: Vec<Result<bytes::Bytes, std::io::Error>> = vec![
        Ok(bytes::Bytes::from(vec![b'x'; 1024])),
        Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "stream broke",
        )),
    ];
    let body = Body::from_stream(futures::stream::iter(chunks));
    let (status, resp_body) = call(
        &app(),
        shape(Request::builder().method("PUT").uri(format!(
            "/v1/vaults/{}/blobs/{}",
            vault_text(),
            delu_crypt::BlobId::from_bytes([2; 16])
        )))
        .body(body)
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let value: serde_json::Value = serde_json::from_slice(&resp_body).unwrap();
    assert_eq!(value["error"]["code"], "bad_request");
}

#[tokio::test]
async fn missing_connect_info_is_refused() {
    // No peer address (a bare oneshot without ConnectInfo): refuse instead
    // of sharing one "unknown" throttle bucket for every caller.
    let response = app()
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/slot", vault_text()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn forwarded_for_counts_only_behind_the_trusted_proxy() {
    fn slot_app(trusted: Option<std::net::IpAddr>) -> axum::Router {
        router(
            delu_sync_server::http_axum::AxumState::in_memory(ServerConfig {
                origin: "http://127.0.0.1:8787".into(),
                creation_gate: CreationGate::Open,
                limits: Limits::default(),
                challenge_secret: [7u8; 32],
            })
            .with_trusted_proxy(trusted),
        )
    }
    async fn slot(app: &axum::Router, forwarded: &str) -> StatusCode {
        call(
            app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/slot", vault_text()))
                .header("x-forwarded-for", forwarded)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .0
    }
    let app = slot_app(None);
    for i in 0..60 {
        assert_eq!(
            slot(&app, &format!("198.51.100.{i}")).await,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        slot(&app, "198.51.100.250").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    let app = slot_app(Some("127.0.0.1".parse().unwrap()));
    for _ in 0..60 {
        assert_eq!(slot(&app, "198.51.100.1").await, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        slot(&app, "198.51.100.1").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(slot(&app, "198.51.100.2").await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_stranger_cannot_spend_the_recovery_limit() {
    // No limit is shared by all sources of a library: 120 reads of the slot in
    // a minute from others, and the person's challenge still answers.
    let app = app();
    let vault = vault_text();
    let mut owner = TestClient::new(1);
    let body = create_body(&owner, &vault);
    let (status, _) = call(&app, owner.signed("POST", "/v1/vaults", &body)).await;
    assert_eq!(status, StatusCode::CREATED);
    let get = |path: &str| {
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{vault}{path}"))
            .body(Body::empty())
            .unwrap()
    };
    for source in ["198.51.100.1:4000", "198.51.100.2:4000"] {
        let source = source.parse().unwrap();
        for _ in 0..60 {
            let (status, _) = call_with_ip(&app, get("/slot"), source).await;
            assert_eq!(status, StatusCode::OK);
        }
        let (status, _) = call_with_ip(&app, get("/slot"), source).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    }
    let person = "198.51.100.3:4000".parse().unwrap();
    let (status, _) = call_with_ip(&app, get("/recovery-challenge"), person).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn bad_signatures_do_not_lock_the_owner_out() {
    // V1: 600 well-formed bad signatures from one source: the first
    // 60 answer 401, the source is then refused 429 before the
    // handler runs, and the owner's valid poll still passes.
    let app = app();
    let vault = vault_text();
    let mut owner = TestClient::new(1);
    let body = create_body(&owner, &vault);
    let (status, _) = call(&app, owner.signed("POST", "/v1/vaults", &body)).await;
    assert_eq!(status, StatusCode::CREATED);
    let attacker: std::net::SocketAddr = "198.51.100.50:4000".parse().unwrap();
    let mut forged = TestClient::new(2);
    let mut unauthorized = 0;
    let mut throttled = 0;
    for _ in 0..600 {
        let path = format!("/v1/vaults/{vault}/changes?since=0");
        let mut req = forged.signed("GET", &path, b"");
        // Corrupt the signature (shape stays well-formed).
        let bad_sig = b64url(&[9u8; 64]);
        req.headers_mut()
            .insert("x-delu-signature", bad_sig.parse().unwrap());
        let (status, _) = call_with_ip(&app, req, attacker).await;
        match status {
            StatusCode::UNAUTHORIZED => unauthorized += 1,
            StatusCode::TOO_MANY_REQUESTS => throttled += 1,
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!(unauthorized, 60, "source refused after 60 bad signatures");
    assert_eq!(throttled, 540);
    let owner_ip: std::net::SocketAddr = "198.51.100.99:4000".parse().unwrap();
    let path = format!("/v1/vaults/{vault}/changes?since=0");
    let (status, _) = call_with_ip(&app, owner.signed("GET", &path, b""), owner_ip).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "owner must not be locked out by bad signatures"
    );
}

#[tokio::test]
async fn junk_segment_flood_does_not_lock_new_sources_out() {
    // N3: an unsigned flood with ever-new path segments comes from one
    // source; a new source's slot fetch still works afterwards.
    let app = app();
    let attacker: std::net::SocketAddr = "198.51.100.1:4000".parse().unwrap();
    for i in 0..300 {
        let (status, _) = call_with_ip(
            &app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/junkseg{i}/changes?since=0"))
                .body(Body::empty())
                .unwrap(),
            attacker,
        )
        .await;
        assert!(
            status == StatusCode::UNAUTHORIZED || status == StatusCode::TOO_MANY_REQUESTS,
            "flood request {i}: {status}"
        );
    }
    let fresh: std::net::SocketAddr = "203.0.113.7:4000".parse().unwrap();
    let (status, _) = call_with_ip(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .body(Body::empty())
            .unwrap(),
        fresh,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "new source must not be refused"
    );
}

#[tokio::test]
async fn ipv4_mapped_sources_get_separate_buckets() {
    // m1: ::ffff:a.b.c.d folds to a.b.c.d, not to the shared "::" /64.
    let app = app();
    let first: std::net::SocketAddr = "[::ffff:198.51.100.1]:4000".parse().unwrap();
    for _ in 0..60 {
        let (status, _) = call_with_ip(
            &app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/slot", vault_text()))
                .body(Body::empty())
                .unwrap(),
            first,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let second: std::net::SocketAddr = "[::ffff:203.0.113.9]:4000".parse().unwrap();
    let (status, _) = call_with_ip(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .body(Body::empty())
            .unwrap(),
        second,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "mapped peer must have its own bucket"
    );
}

#[tokio::test]
async fn trusted_proxy_matches_ipv4_mapped_peer() {
    // m1: on a dual-stack listener the peer is ::ffff:127.0.0.1; a
    // configured 127.0.0.1 trusted proxy must still match.
    let app = router(
        AxumState::in_memory(ServerConfig {
            origin: "http://127.0.0.1:8787".into(),
            creation_gate: CreationGate::Open,
            limits: Limits::default(),
            challenge_secret: [7u8; 32],
        })
        .with_trusted_proxy(Some("127.0.0.1".parse().unwrap())),
    );
    let peer: std::net::SocketAddr = "[::ffff:127.0.0.1]:4000".parse().unwrap();
    for _ in 0..60 {
        let (status, _) = call_with_ip(
            &app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/slot", vault_text()))
                .header("x-forwarded-for", "198.51.100.7")
                .body(Body::empty())
                .unwrap(),
            peer,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, _) = call_with_ip(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .header("x-forwarded-for", "198.51.100.7")
            .body(Body::empty())
            .unwrap(),
        peer,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "forwarded source must throttle"
    );
    let (status, _) = call_with_ip(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .header("x-forwarded-for", "198.51.100.8")
            .body(Body::empty())
            .unwrap(),
        peer,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a different forwarded source passes"
    );
}

#[tokio::test]
async fn forwarded_for_last_entry_is_the_source() {
    // v2: a client behind an appending proxy cannot spoof the first
    // entry; the last entry (appended by the trusted proxy) keys.
    let app = router(
        AxumState::in_memory(ServerConfig {
            origin: "http://127.0.0.1:8787".into(),
            creation_gate: CreationGate::Open,
            limits: Limits::default(),
            challenge_secret: [7u8; 32],
        })
        .with_trusted_proxy(Some("127.0.0.1".parse().unwrap())),
    );
    let peer: std::net::SocketAddr = "127.0.0.1:4000".parse().unwrap();
    for i in 0..60 {
        let (status, _) = call_with_ip(
            &app,
            Request::builder()
                .method("GET")
                .uri(format!("/v1/vaults/{}/slot", vault_text()))
                .header("x-forwarded-for", format!("198.51.100.{i}, 198.51.100.7"))
                .body(Body::empty())
                .unwrap(),
            peer,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, _) = call_with_ip(
        &app,
        Request::builder()
            .method("GET")
            .uri(format!("/v1/vaults/{}/slot", vault_text()))
            .header("x-forwarded-for", "203.0.113.1, 198.51.100.7")
            .body(Body::empty())
            .unwrap(),
        peer,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "last entry must key the bucket"
    );
}
