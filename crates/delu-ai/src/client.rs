//! Provider-agnostic client types.

use serde::{Deserialize, Serialize};

/// Future returned by [`LlmClient::complete`]. `Send` on native, local on wasm32.
#[cfg(not(target_arch = "wasm32"))]
pub type LlmFuture<'a, T> = futures::future::BoxFuture<'a, T>;
/// Future returned by [`LlmClient::complete`]. `Send` on native, local on wasm32.
#[cfg(target_arch = "wasm32")]
pub type LlmFuture<'a, T> = futures::future::LocalBoxFuture<'a, T>;

/// Which backend serves a model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProviderKind {
    /// Anthropic Messages API.
    Anthropic,
    /// `OpenAI`.
    OpenAi,
    /// Google Gemini.
    Google,
    /// `OpenRouter`.
    OpenRouter,
    /// Local Ollama server.
    Ollama,
    /// Local LM Studio server.
    LmStudio,
    /// Any OpenAI-compatible endpoint.
    OpenAiCompatible {
        /// Base URL of the endpoint.
        base_url: String,
    },
}

/// A provider plus a model name.
///
/// ```
/// use delu_ai::{ModelRef, ProviderKind};
/// let m = ModelRef { provider: ProviderKind::Ollama, model: "llama3".into() };
/// assert_eq!(m.to_string(), "ollama/llama3");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    /// Backend.
    pub provider: ProviderKind,
    /// Model identifier as the provider names it.
    pub model: String,
}

/// Message author.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Role {
    /// The user turn.
    User,
    /// A model turn.
    Assistant,
}

/// One chat message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Author.
    pub role: Role,
    /// Plain text content.
    pub content: String,
}

/// A completion request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompletionRequest {
    /// Target model.
    pub model: ModelRef,
    /// System prompt (static rules and settings).
    pub system: String,
    /// Conversation messages.
    pub messages: Vec<Message>,
    /// JSON schema the reply must follow, if any.
    pub json_schema: Option<serde_json::Value>,
    /// Output token limit.
    pub max_tokens: u32,
    /// Sampling temperature.
    pub temperature: f32,
    /// Indices into `messages`: cache everything up to and including that
    /// message (the system prompt always precedes them).
    pub cache_breakpoints: Vec<usize>,
}

/// Token usage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Input tokens billed.
    pub input: u32,
    /// Output tokens billed.
    pub output: u32,
    /// Input tokens served from the prompt cache.
    pub cached_input: u32,
}

/// A completion result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionResponse {
    /// Raw model text (JSON when a schema was given).
    pub text: String,
    /// Token usage.
    pub usage: Usage,
}

/// Errors from an LLM provider.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LlmError {
    /// Transport failure.
    #[error("network error: {0}")]
    Network(String),
    /// Missing or rejected credentials.
    #[error("authentication failed")]
    Auth,
    /// Provider asked us to slow down.
    #[error("rate limited (retry after {retry_after_ms:?} ms)")]
    RateLimited {
        /// Suggested wait, if the provider gave one.
        retry_after_ms: Option<u64>,
    },
    /// The reply could not be used.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    /// The provider or request shape is not supported.
    #[error("unsupported: {0}")]
    Unsupported(String),
}

/// An LLM backend.
pub trait LlmClient {
    /// Run one completion.
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>>;
}

impl std::fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Anthropic => f.write_str("anthropic"),
            Self::OpenAi => f.write_str("openai"),
            Self::Google => f.write_str("google"),
            Self::OpenRouter => f.write_str("openrouter"),
            Self::Ollama => f.write_str("ollama"),
            Self::LmStudio => f.write_str("lmstudio"),
            Self::OpenAiCompatible { base_url } => write!(f, "openai-compatible({base_url})"),
        }
    }
}

impl std::fmt::Display for ModelRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.provider, self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_serde_is_tagged() {
        let p = ProviderKind::OpenAiCompatible {
            base_url: "http://x".into(),
        };
        let j = serde_json::to_value(&p).unwrap();
        assert_eq!(j["type"], "open_ai_compatible");
        assert_eq!(serde_json::from_value::<ProviderKind>(j).unwrap(), p);
        assert_eq!(
            serde_json::to_value(ProviderKind::LmStudio).unwrap()["type"],
            "lm_studio"
        );
    }

    #[test]
    fn display_and_errors() {
        let m = ModelRef {
            provider: ProviderKind::Anthropic,
            model: "m".into(),
        };
        assert_eq!(m.to_string(), "anthropic/m");
        assert!(LlmError::Auth.to_string().contains("authentication"));
        assert!(
            LlmError::RateLimited {
                retry_after_ms: Some(5)
            }
            .to_string()
            .contains('5')
        );
    }
}
