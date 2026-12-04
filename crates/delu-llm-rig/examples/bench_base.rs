//! Baseline: the same HTTP floor (reqwest + tokio + rustls + delu-ai types) with no AI engine.
#![allow(clippy::disallowed_methods, clippy::pedantic, missing_docs)]
mod common;
use common::{auth, request, rss_kb, time_calls};
use delu_ai::{ProviderKind, encode_harness_request};

fn main() {
    let base = std::env::args().nth(1).expect("mock base url");
    let n: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    println!("rss_idle_kb={}", rss_kb());
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let client = reqwest::Client::new();
    for (name, kind, path) in [
        ("anthropic", ProviderKind::Anthropic, "v1/messages"),
        ("openai", ProviderKind::OpenAi, "responses"),
    ] {
        let a = auth(&base, &format!("bench_{name}"));
        let body = encode_harness_request(&request(kind), &a).unwrap();
        let url = format!("{}/{path}", a.base_url.as_deref().unwrap());
        time_calls(name, n, || {
            rt.block_on(async {
                let r = client
                    .post(&url)
                    .header("x-api-key", "test-key")
                    .header("content-type", "application/json")
                    .body(body.clone())
                    .send()
                    .await
                    .unwrap();
                let v: serde_json::Value = r.json().await.unwrap();
                assert!(v.is_object());
            });
        });
    }
}
