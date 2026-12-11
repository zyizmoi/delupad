//! Axum adapter tests: request translation into the core handler, the
//! per-source throttle on unauthenticated routes, and the adapter body
//! cap. The full protocol flows stay in the conformance suite (handler
//! level, store-agnostic); these tests pin the adapter-only duties.
#![cfg(feature = "axum")]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use delu_sync_server::adapter_support::ADAPTER_BODY_CAP;
use delu_sync_server::http_axum::{AxumState, router};
use delu_sync_server::{CreationGate, Limits, ServerConfig};
use tower::ServiceExt;

fn app() -> axum::Router {
    router(AxumState::new(ServerConfig {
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
        router(delu_sync_server::http_axum::AxumState::with_trusted_proxy(
            ServerConfig {
                origin: "http://127.0.0.1:8787".into(),
                creation_gate: CreationGate::Open,
                limits: Limits::default(),
                challenge_secret: [7u8; 32],
            },
            trusted,
        ))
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
