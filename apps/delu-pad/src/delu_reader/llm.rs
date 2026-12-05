//! The AI provider layer for the reader: rig-core through `delu-llm`, the same code on desktop and
//! in the browser (where it runs over `fetch`). Keys come from the secret store, never the environment.

#[cfg(all(target_family = "wasm", feature = "debug-api"))]
use delu_ai::{ConfigError, ProviderConfig};
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
use delu_llm::SharedSecrets;

/// The client for one configured provider (see `delu_llm::client_for`).
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
pub(crate) fn client(
    config: &ProviderConfig,
    secrets: SharedSecrets,
) -> Result<delu_llm::BoxedClient, ConfigError> {
    delu_llm::client_for(config, secrets, &crate::buildinfo::user_agent())
}

/// A one-off call for the web debug API: stores `key` in a session-only store, sends one request
/// with both cache breakpoints and a JSON schema to `base_url`, returns the reply or the error as JSON.
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
pub(crate) async fn probe(provider: &str, base_url: &str, key: &str) -> String {
    use std::sync::Arc;

    use delu_ai::{CacheTtl, CompletionRequest, Message, Part, ProviderKind, Role, SessionKey};
    use delu_ports::{MemorySecretStore, SecretStore, SecretValue};

    let kind = match provider {
        "openai" => ProviderKind::OpenAi,
        "openrouter" => ProviderKind::OpenRouter,
        _ => ProviderKind::Anthropic,
    };
    let model = if matches!(kind, ProviderKind::OpenRouter) {
        "anthropic/claude-haiku-5-5"
    } else {
        "claude-haiku-5-5"
    };
    let mut config = ProviderConfig::new(kind.clone(), model);
    config.base_url = Some(base_url.to_owned());
    let secrets = Arc::new(MemorySecretStore::new());
    let id = format!("provider/{}", delu_llm::credential_id(&kind));
    if secrets.set(&id, SecretValue::new(key)).await.is_err() {
        return "{\"error\":\"secret store\"}".into();
    }
    let client = match client(&config, secrets) {
        Ok(c) => c,
        Err(e) => return serde_json::json!({ "error": e.to_string() }).to_string(),
    };
    let mut req = CompletionRequest::new(
        config.model_ref(),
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
    req.session_key = SessionKey::new("delu-web-probe").ok();
    req.json_schema = Some(
        serde_json::json!({"type":"object","properties":{"mood":{"type":"string"},"score":{"type":"number"}},"required":["mood","score"],"additionalProperties":false}),
    );
    match client.complete(req).await {
        Ok(r) => serde_json::json!({ "text": r.text, "usage": r.usage }).to_string(),
        Err(e) => serde_json::json!({ "error": format!("{e:?}") }).to_string(),
    }
}
