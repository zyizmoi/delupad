//! End to end with the real harness bundle (`packages/ai-harness`, built by `bun`) inside
//! QuickJS, the real AI SDK provider code, and a local mock server. No network, no keys.
//!
//! The bundle is built on demand; when `bun` is not installed the tests say so and pass, so a
//! machine without bun can still run the workspace tests (CI installs bun).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods, clippy::doc_markdown, clippy::pedantic)] // native-only test code

mod common;

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, OnceLock};

use common::MockServer;
use delu_ai::{
    CacheTtl, CompletionRequest, HarnessAuth, LlmClient, LlmError, Message, ModelRef, Part,
    ProviderKind, Role,
};
use delu_js_host::{HostConfig, JsHost, JsLlmClient, ReqwestClient};
use futures::executor::block_on;

fn bundle() -> Option<&'static str> {
    static B: OnceLock<Option<String>> = OnceLock::new();
    B.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/ai-harness");
        let out = dir.join("dist/ai-harness.iife.js");
        if !out.exists() {
            let ok = Command::new("bun")
                .args(["run", "build.ts"])
                .current_dir(&dir)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                eprintln!("SKIPPED: bun is not available to build packages/ai-harness");
                return None;
            }
        }
        std::fs::read_to_string(out).ok()
    })
    .as_deref()
}

fn client(auth: HarnessAuth) -> Option<JsLlmClient> {
    let js = bundle()?;
    let host = JsHost::start(HostConfig::new(js, Arc::new(ReqwestClient::new()))).expect("start");
    Some(JsLlmClient::new(host, auth))
}

fn auth(server: &MockServer, key: &str) -> HarnessAuth {
    let mut a = HarnessAuth::api_key(key);
    a.base_url = Some(server.base.clone());
    a
}

fn request(provider: ProviderKind, schema: bool) -> CompletionRequest {
    let mut r = CompletionRequest::new(
        ModelRef {
            provider,
            model: "test-model".into(),
        },
        "Be brief.",
        vec![Message {
            role: Role::User,
            content: vec![
                Part {
                    text: "<p id=\"b1\">the note</p>".into(),
                    cache: Some(CacheTtl::FiveMinutes),
                },
                Part {
                    text: "Return the JSON critique now.".into(),
                    cache: None,
                },
            ],
        }],
    );
    r.max_output_tokens = Some(64);
    r.json_schema = schema.then(|| {
        serde_json::json!({"type":"object","properties":{"mood":{"type":"string"},"score":{"type":"number"}},"required":["mood","score"],"additionalProperties":false})
    });
    r
}

#[test]
fn anthropic_text_usage_and_cache_markers() {
    let s = MockServer::start();
    let Some(c) = client(auth(&s, "test-key")) else {
        return;
    };
    let r = block_on(c.complete(request(ProviderKind::Anthropic, false))).expect("ok");
    assert_eq!(r.text, "Hello from Claude");
    assert_eq!((r.usage.input, r.usage.output), (11, 7));
    let seen = s.last();
    assert!(seen.path.ends_with("/messages"), "{}", seen.path);
    assert!(seen.body.contains("Be brief."));
    assert!(
        seen.body.contains("cache_control"),
        "breakpoint must reach the wire: {}",
        seen.body
    );
}

#[test]
fn anthropic_object_reply_is_returned_as_text() {
    let s = MockServer::start();
    let Some(c) = client(auth(&s, "test-key")) else {
        return;
    };
    let r = block_on(c.complete(request(ProviderKind::Anthropic, true)))
        .unwrap_or_else(|e| panic!("{e}; request was {}", s.last().body));
    let v: serde_json::Value = serde_json::from_str(&r.text).expect("json");
    assert_eq!(v["mood"], "calm");
}

#[test]
fn openai_responses_normalises_cached_tokens() {
    let s = MockServer::start();
    let Some(c) = client(auth(&s, "test-key")) else {
        return;
    };
    let r = block_on(c.complete(request(ProviderKind::OpenAi, true)))
        .unwrap_or_else(|e| panic!("{e}; request was {}", s.last().body));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&r.text).expect("json")["score"],
        3
    );
    // 50 prompt tokens of which 40 were cached: fresh input is 10.
    assert_eq!(
        (r.usage.input, r.usage.cache_read, r.usage.output),
        (10, 40, 3)
    );
    assert!(s.last().path.ends_with("/responses"));
}

#[test]
fn openrouter_uses_chat_completions() {
    let s = MockServer::start();
    let Some(c) = client(auth(&s, "test-key")) else {
        return;
    };
    let r = block_on(c.complete(request(ProviderKind::OpenRouter, false)))
        .unwrap_or_else(|e| panic!("{e}; request was {}", s.last().body));
    assert_eq!(r.text, "Hello from GPT");
    assert!(
        s.last().path.ends_with("/chat/completions"),
        "{}",
        s.last().path
    );
}

#[test]
fn bad_key_maps_to_auth_error() {
    let s = MockServer::start();
    let Some(c) = client(auth(&s, "wrong")) else {
        return;
    };
    let e = block_on(c.complete(request(ProviderKind::OpenAi, false))).expect_err("401");
    assert_eq!(e, LlmError::Auth, "{e:?}");
}

#[test]
fn unreachable_server_is_a_network_error() {
    let mut a = HarnessAuth::api_key("k");
    a.base_url = Some("http://127.0.0.1:1".into());
    let Some(c) = client(a) else { return };
    let e = block_on(c.complete(request(ProviderKind::Anthropic, false))).expect_err("refused");
    assert!(matches!(e, LlmError::Network(_)), "{e:?}");
}

#[test]
fn missing_key_is_reported_not_panicked() {
    let Some(c) = client(HarnessAuth::default()) else {
        return;
    };
    let e = block_on(c.complete(request(ProviderKind::Anthropic, false))).expect_err("no key");
    assert_eq!(e, LlmError::Auth, "{e:?}");
}

#[test]
fn bundle_uses_only_polyfilled_globals() {
    // Loading the bundle already evaluates all top-level code; this guards the entry point.
    let Some(js) = bundle() else { return };
    assert!(js.contains("deluAiHarness"));
    assert!(JsHost::start(HostConfig::new(js, Arc::new(ReqwestClient::new()))).is_ok());
}
