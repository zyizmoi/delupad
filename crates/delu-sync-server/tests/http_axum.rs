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
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes)
}
fn vault_text() -> String {
    delu_crypt::VaultId::from_bytes([1; 16]).to_string()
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
        Request::builder()
            .method("POST")
            .uri("/v1/vaults")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    // Handler-level rejection (bad slot shape), never an adapter 404.
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
