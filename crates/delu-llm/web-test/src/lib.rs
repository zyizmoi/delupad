//! Browser run of the delu-llm scenarios: the same requests and checks as `tests/scenarios.rs`,
//! sent through the rig client compiled to wasm32 (reqwest over `fetch`) to the mock server.
#![allow(clippy::disallowed_methods, clippy::pedantic, missing_docs)]

#[path = "../../scenarios/mod.rs"]
mod scenarios;

use delu_ai::LlmClient;
use delu_llm::RigClient;
use scenarios::{Outcome, Seen, scenarios};
use wasm_bindgen::prelude::*;

async fn seen(base: &str, name: &str) -> Option<Seen> {
    let text = reqwest::get(format!("{base}/__seen/{name}"))
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    Seen::from_json(&serde_json::from_str(&text).ok()?)
}

/// Runs every scenario against the mock at `base` (it must allow CORS). Resolves to a JSON string:
/// `{"scenarios": n, "checks": n, "failed": ["scenario | check", ...]}`.
#[wasm_bindgen]
pub async fn run_all(base: String) -> String {
    let (mut scenarios_n, mut checks, mut failed) = (0usize, 0usize, Vec::new());
    for s in scenarios() {
        scenarios_n += 1;
        let result = RigClient::new(s.auth(&base)).complete(s.request()).await;
        let o = Outcome {
            result,
            seen: seen(&base, &s.name).await,
        };
        for (name, f) in &s.checks {
            checks += 1;
            if !f(&o) {
                failed.push(format!("{} | {name}", s.name));
            }
        }
    }
    serde_json::json!({ "scenarios": scenarios_n, "checks": checks, "failed": failed }).to_string()
}
