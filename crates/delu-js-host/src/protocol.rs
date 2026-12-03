//! Wire format between this crate and the harness `run` entry point.
//!
//! Adapt to `packages/ai-harness/README.md` once that lands; only this module knows it.

use delu_ai::{
    CompletionRequest, CompletionResponse, LlmError, Message, ProviderKind, Role, Usage,
};
use serde::{Deserialize, Serialize};

use crate::client::Endpoint;

#[derive(Serialize)]
pub(crate) struct WireRequest<'a> {
    provider: WireProvider<'a>,
    model: &'a str,
    system: &'a str,
    messages: Vec<WireMessage<'a>>,
    #[serde(rename = "jsonSchema", skip_serializing_if = "Option::is_none")]
    json_schema: Option<&'a serde_json::Value>,
    #[serde(rename = "maxTokens")]
    max_tokens: u32,
    temperature: f32,
    stream: bool,
}

#[derive(Serialize)]
struct WireProvider<'a> {
    kind: &'static str,
    #[serde(rename = "baseURL", skip_serializing_if = "Option::is_none")]
    base_url: Option<&'a str>,
    #[serde(rename = "apiKey", skip_serializing_if = "Option::is_none")]
    api_key: Option<&'a str>,
}

#[derive(Serialize)]
struct WireMessage<'a> {
    role: &'static str,
    content: &'a str,
}

#[derive(Deserialize)]
struct WireResponse {
    text: String,
    #[serde(default)]
    usage: WireUsage,
}

#[derive(Default, Deserialize)]
struct WireUsage {
    #[serde(default)]
    input: u32,
    #[serde(default)]
    output: u32,
    #[serde(default, rename = "cachedInput")]
    cached_input: u32,
}

fn kind_name(kind: &ProviderKind) -> Result<&'static str, LlmError> {
    match kind {
        ProviderKind::Anthropic => Ok("anthropic"),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible { .. } => Ok("openai"),
        ProviderKind::OpenRouter => Ok("openrouter"),
        other => Err(LlmError::Unsupported(format!(
            "provider {other} in the js host"
        ))),
    }
}

/// Builds the request JSON for the harness.
pub(crate) fn encode(
    req: &CompletionRequest,
    endpoint: &Endpoint,
    stream: bool,
) -> Result<String, LlmError> {
    let wire = WireRequest {
        provider: WireProvider {
            kind: kind_name(&req.model.provider)?,
            base_url: endpoint.base_url.as_deref(),
            api_key: endpoint.api_key.as_deref(),
        },
        model: &req.model.model,
        system: &req.system,
        messages: req
            .messages
            .iter()
            .map(|Message { role, content }| WireMessage {
                role: match role {
                    Role::Assistant => "assistant",
                    _ => "user",
                },
                content,
            })
            .collect(),
        json_schema: req.json_schema.as_ref(),
        max_tokens: req.max_tokens,
        temperature: req.temperature,
        stream,
    };
    serde_json::to_string(&wire).map_err(|e| LlmError::InvalidResponse(e.to_string()))
}

/// Parses the harness response JSON.
pub(crate) fn decode(json: &str) -> Result<CompletionResponse, LlmError> {
    let w: WireResponse =
        serde_json::from_str(json).map_err(|e| LlmError::InvalidResponse(e.to_string()))?;
    Ok(CompletionResponse {
        text: w.text,
        usage: Usage {
            input: w.usage.input,
            output: w.usage.output,
            cached_input: w.usage.cached_input,
        },
    })
}
