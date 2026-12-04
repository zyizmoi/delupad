//! Browser probe: one rig call (through the same `RigClient` the native spike uses) over `fetch`.
#![forbid(unsafe_code)]

use delu_ai::{
    CacheTtl, CompletionRequest, HarnessAuth, LlmClient, Message, ModelRef, Part, ProviderKind,
    Role, SessionKey,
};
use delu_llm_rig::RigClient;
use wasm_bindgen::prelude::*;

/// Runs one Anthropic call (1h cache breakpoints and a JSON schema) against `base_url`
/// and returns `text|input|cache_read|cache_write|output` or the error text.
#[wasm_bindgen]
pub async fn rig_call(base_url: String, key: String) -> String {
    let mut auth = HarnessAuth::api_key(key);
    auth.base_url = Some(base_url);
    let mut req = CompletionRequest::new(
        ModelRef { provider: ProviderKind::Anthropic, model: "claude-haiku-5-5".into() },
        "You critique notes.",
        vec![Message {
            role: Role::User,
            content: vec![
                Part::cached("<p id=\"b1\">the note</p>", CacheTtl::OneHour),
                Part::text("Return the JSON critique now."),
            ],
        }],
    );
    req.system_cache = Some(CacheTtl::OneHour);
    req.max_output_tokens = Some(64);
    req.session_key = SessionKey::new("delu-wasm").ok();
    req.json_schema = Some(serde_json::json!({"type":"object","properties":{"mood":{"type":"string"}},"required":["mood"],"additionalProperties":false}));
    match RigClient::new(auth).complete(req).await {
        Ok(r) => format!(
            "{}|{}|{}|{}|{}",
            r.text, r.usage.input, r.usage.cache_read, r.usage.cache_write, r.usage.output
        ),
        Err(e) => format!("ERR {e:?}"),
    }
}
