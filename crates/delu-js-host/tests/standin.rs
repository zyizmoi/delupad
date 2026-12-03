//! End to end: stand-in AI SDK bundle in QuickJS, real provider code, local mock server.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods, clippy::doc_markdown, clippy::pedantic)] // native-only test/bench code: threads and wall clocks are fine here

mod common;

use std::sync::Arc;

use common::MockServer;
use delu_ai::{
    CompletionRequest, LlmClient, LlmError, Message, ModelRef, ProviderKind, Role, Usage,
};
use delu_js_host::{Endpoint, HostConfig, JsHost, JsLlmClient, ReqwestClient};
use futures::executor::block_on;

const HARNESS: &str = include_str!("fixtures/standin-harness.js");

fn client(server: &MockServer, key: &str, stream: bool) -> JsLlmClient {
    let cfg = HostConfig::new(HARNESS, Arc::new(ReqwestClient::new()));
    let host = JsHost::start(cfg).expect("start");
    JsLlmClient::new(
        host,
        Endpoint {
            base_url: Some(server.base.clone()),
            api_key: Some(key.into()),
        },
    )
    .streaming(stream)
}

fn request(provider: ProviderKind, schema: bool) -> CompletionRequest {
    CompletionRequest {
        model: ModelRef { provider, model: "test-model".into() },
        system: "Be brief.".into(),
        messages: vec![Message { role: Role::User, content: "Say hi".into() }],
        json_schema: schema.then(|| {
            serde_json::json!({"type":"object","properties":{"mood":{"type":"string"},"score":{"type":"number"}},"required":["mood","score"],"additionalProperties":false})
        }),
        max_tokens: 64,
        temperature: 0.0,
        cache_breakpoints: vec![],
    }
}

#[test]
fn anthropic_text_with_usage() {
    let s = MockServer::start();
    let r =
        block_on(client(&s, "test-key", false).complete(request(ProviderKind::Anthropic, false)))
            .expect("ok");
    assert_eq!(r.text, "Hello from Claude");
    assert_eq!(
        r.usage,
        Usage {
            input: 11,
            output: 7,
            cached_input: 0
        }
    );
    let seen = s.last();
    assert!(seen.path.ends_with("/messages"), "{}", seen.path);
    assert!(seen.body.contains("Be brief."));
}

#[test]
fn anthropic_streamed() {
    let s = MockServer::start();
    let r =
        block_on(client(&s, "test-key", true).complete(request(ProviderKind::Anthropic, false)))
            .expect("ok");
    assert_eq!(r.text, "Hello from Claude");
    assert_eq!(r.usage.output, 7);
    assert!(s.last().body.contains("\"stream\":true"));
}

#[test]
fn openai_text_and_stream() {
    let s = MockServer::start();
    let r = block_on(client(&s, "test-key", false).complete(request(ProviderKind::OpenAi, false)))
        .expect("ok");
    assert_eq!(r.text, "Hello from GPT");
    assert_eq!(
        r.usage,
        Usage {
            input: 5,
            output: 3,
            cached_input: 0
        }
    );
    let r = block_on(client(&s, "test-key", true).complete(request(ProviderKind::OpenAi, false)))
        .expect("ok");
    assert_eq!(r.text, "Hello from GPT");
    assert_eq!(r.usage.input, 5);
}

#[test]
fn openai_object_parsed_by_sdk() {
    let s = MockServer::start();
    let r = block_on(client(&s, "test-key", false).complete(request(ProviderKind::OpenAi, true)))
        .expect("ok");
    let v: serde_json::Value = serde_json::from_str(&r.text).expect("json");
    assert_eq!(v["mood"], "calm");
    assert_eq!(v["score"], 3);
}

#[test]
fn anthropic_object_parsed_by_sdk() {
    let s = MockServer::start();
    let r =
        block_on(client(&s, "test-key", false).complete(request(ProviderKind::Anthropic, true)));
    let r = r.unwrap_or_else(|e| panic!("{e}; request was {}", s.last().body));
    let v: serde_json::Value = serde_json::from_str(&r.text).expect("json");
    assert_eq!(v["mood"], "calm");
}

#[test]
fn bad_key_is_an_error_not_a_panic() {
    let s = MockServer::start();
    let e = block_on(client(&s, "wrong", false).complete(request(ProviderKind::OpenAi, false)))
        .expect_err("401");
    assert!(
        matches!(e, LlmError::InvalidResponse(ref m) if m.contains("bad key")),
        "{e:?}"
    );
}

#[test]
fn unreachable_server_is_an_error() {
    let s = MockServer::start();
    let _ = &s;
    let c = JsLlmClient::new(
        JsHost::start(HostConfig::new(HARNESS, Arc::new(ReqwestClient::new()))).expect("start"),
        Endpoint {
            base_url: Some("http://127.0.0.1:1".into()),
            api_key: Some("k".into()),
        },
    );
    let e = block_on(c.complete(request(ProviderKind::Anthropic, false))).expect_err("refused");
    assert!(matches!(e, LlmError::InvalidResponse(_)), "{e:?}");
}

#[test]
fn unsupported_provider_is_reported() {
    let s = MockServer::start();
    let e = block_on(client(&s, "k", false).complete(request(ProviderKind::Ollama, false)))
        .expect_err("unsupported");
    assert!(matches!(e, LlmError::Unsupported(_)));
}

#[test]
fn mock_provider_needs_no_network() {
    // The harness's own MockLanguageModel path: proves the engine and polyfills load and run.
    let host =
        JsHost::start(HostConfig::new(HARNESS, Arc::new(ReqwestClient::new()))).expect("start");
    let out = block_on(host.run(r#"{"provider":{"kind":"mock"},"model":"m","messages":[{"role":"user","content":"hi"}]}"#.into())).expect("run");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v["text"], "mock hello");
}

#[test]
fn bad_harness_reports_load_error() {
    let cfg = HostConfig::new("throw new Error('boom')", Arc::new(ReqwestClient::new()));
    let e = JsHost::start(cfg).expect_err("load");
    assert!(e.to_string().contains("boom"), "{e}");
    let cfg = HostConfig::new("var x = 1;", Arc::new(ReqwestClient::new()));
    assert!(JsHost::start(cfg).is_err());
}

#[test]
fn script_error_surfaces() {
    let cfg = HostConfig::new(
        "globalThis.run = async () => { throw new Error('nope'); };",
        Arc::new(ReqwestClient::new()),
    );
    let host = JsHost::start(cfg).expect("start");
    let e = block_on(host.run("{}".into())).expect_err("script");
    assert!(e.to_string().contains("nope"), "{e}");
}
