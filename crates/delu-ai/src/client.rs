//! Provider-agnostic client types.

use serde::{Deserialize, Serialize};

pub use crate::usage::Usage;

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
    /// Anthropic Messages API (API key).
    Anthropic,
    /// `OpenAI` API (API key, Responses).
    OpenAi,
    /// `OpenAI` through a `ChatGPT` plan ("Sign in with `ChatGPT`"); desktop only.
    OpenAiChatGpt,
    /// Google Gemini.
    Google,
    /// `OpenRouter`.
    OpenRouter,
    /// `OpenCode` Console pay-as-you-go (own `oc_sk_…` key; one option in Settings).
    OpenCode,
    /// `OpenCode` Go subscription (opt-in; native only).
    OpenCodeGo,
    /// Vercel AI Gateway (one key, `creator/model` ids; `OpenAI`- and Anthropic-compatible).
    VercelAiGateway,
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

/// How long a cache entry should live.
///
/// ```
/// use delu_ai::CacheTtl;
/// assert_eq!(CacheTtl::OneHour.as_str(), "1h");
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CacheTtl {
    /// The provider default (5 minutes on Anthropic).
    #[default]
    FiveMinutes,
    /// One hour (2x write price on Anthropic).
    OneHour,
}

impl CacheTtl {
    /// The wire name, `5m` or `1h`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FiveMinutes => "5m",
            Self::OneHour => "1h",
        }
    }
}

/// A piece of message text. A `cache` mark is a breakpoint: the provider may cache everything
/// up to and including this part.
///
/// ```
/// use delu_ai::{CacheTtl, Part};
/// let p = Part::cached("the note", CacheTtl::OneHour);
/// assert_eq!(p.cache, Some(CacheTtl::OneHour));
/// assert_eq!(Part::text("tail").cache, None);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// The text.
    pub text: String,
    /// Cache breakpoint after this part, with its TTL.
    pub cache: Option<CacheTtl>,
}

impl Part {
    /// A plain part.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            cache: None,
        }
    }

    /// A part followed by a cache breakpoint.
    pub fn cached(text: impl Into<String>, ttl: CacheTtl) -> Self {
        Self {
            text: text.into(),
            cache: Some(ttl),
        }
    }
}

/// One chat message: a role and its parts, in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Author.
    pub role: Role,
    /// Content parts.
    pub content: Vec<Part>,
}

impl Message {
    /// A message with one plain part.
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            content: vec![Part::text(text)],
        }
    }

    /// All parts joined.
    pub fn joined_text(&self) -> String {
        self.content.iter().map(|p| p.text.as_str()).collect()
    }
}

/// Why a [`SessionKey`] was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a session key is 1 to 64 characters from A-Z a-z 0-9 . _ : -")]
pub struct SessionKeyError;

/// A stable key for one note's conversation: it feeds provider cache affinity
/// (`prompt_cache_key`, `x-opencode-session`). It is never note text.
///
/// ```
/// use delu_ai::SessionKey;
/// let a = SessionKey::derive(&["vault-1", "note-9"]);
/// assert_eq!(a, SessionKey::derive(&["vault-1", "note-9"]));
/// assert_ne!(a, SessionKey::derive(&["vault-1", "note-8"]));
/// assert!(SessionKey::new("has space").is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionKey(String);

impl SessionKey {
    /// Validates a key.
    ///
    /// # Errors
    /// [`SessionKeyError`] when empty, over 64 characters or outside the allowed set.
    pub fn new(key: impl Into<String>) -> Result<Self, SessionKeyError> {
        let key = key.into();
        let ok = !key.is_empty()
            && key.len() <= 64
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'));
        if ok {
            Ok(Self(key))
        } else {
            Err(SessionKeyError)
        }
    }

    /// A key derived from ids (for example vault id and note id) by a stable hash.
    pub fn derive(parts: &[&str]) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for p in parts {
            for b in p.bytes().chain(std::iter::once(0)) {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        Self(format!("delu-{h:016x}"))
    }

    /// The key text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SessionKey {
    type Error = SessionKeyError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::new(s)
    }
}

impl From<SessionKey> for String {
    fn from(k: SessionKey) -> Self {
        k.0
    }
}

/// How hard the model should think.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Thinking {
    /// No extended thinking (the default: it is the biggest hidden cost).
    #[default]
    Off,
    /// Low effort.
    Low,
    /// Medium effort.
    Medium,
    /// High effort.
    High,
    /// Extra-high effort (the heavy tier). A provider that has no such level gets its top one.
    XHigh,
}

/// A completion request.
///
/// ```
/// use delu_ai::{CompletionRequest, Message, ModelRef, ProviderKind, Role, Thinking};
/// let req = CompletionRequest::new(
///     ModelRef { provider: ProviderKind::Anthropic, model: "claude-haiku-5-5".into() },
///     "rules",
///     vec![Message::text(Role::User, "hi")],
/// );
/// assert_eq!(req.temperature, None);
/// assert_eq!(req.thinking, Thinking::Off);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompletionRequest {
    /// Target model.
    pub model: ModelRef,
    /// System prompt (static rules and settings).
    pub system: String,
    /// Cache breakpoint after the system prompt, with its TTL.
    pub system_cache: Option<CacheTtl>,
    /// Conversation messages.
    pub messages: Vec<Message>,
    /// JSON schema the reply must follow, if any.
    pub json_schema: Option<serde_json::Value>,
    /// Output token cap (`None`: provider default).
    pub max_output_tokens: Option<u32>,
    /// Ceiling for the one raised retry after a reply truncated at
    /// `max_output_tokens` (the client retries with the cap doubled, clamped
    /// here). The tier/budget decision sets it per task: manual Check me and
    /// Argue back opt in, the gate, voice titles and relation checks never do
    /// (`None`). Both attempts' usage is summed into the reply, so the retry
    /// is counted like any other billed call (CONSTITUTION Article 3).
    #[serde(default)]
    pub truncated_retry_ceiling: Option<u32>,
    /// Sampling temperature. `None` by default: new models reject non-default sampling.
    pub temperature: Option<f32>,
    /// Thinking or reasoning effort.
    pub thinking: Thinking,
    /// This endpoint refused a local reasoning-off field before: send none
    /// (set by the client from its per-address memory, like the schema-less
    /// retry; callers leave it `false`).
    #[serde(default)]
    pub no_reasoning_effort: bool,
    /// Stable per-note key for cache affinity.
    pub session_key: Option<SessionKey>,
}

impl CompletionRequest {
    /// A request with no schema, no cache marks and every option at its default.
    pub fn new(model: ModelRef, system: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model,
            system: system.into(),
            system_cache: None,
            messages,
            json_schema: None,
            max_output_tokens: None,
            truncated_retry_ceiling: None,
            temperature: None,
            thinking: Thinking::Off,
            no_reasoning_effort: false,
            session_key: None,
        }
    }

    /// The number of cache breakpoints (system plus marked parts).
    pub fn breakpoint_count(&self) -> usize {
        usize::from(self.system_cache.is_some())
            + self
                .messages
                .iter()
                .flat_map(|m| &m.content)
                .filter(|p| p.cache.is_some())
                .count()
    }
}

/// A completion result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionResponse {
    /// Raw model text (JSON when a schema was given).
    pub text: String,
    /// Token usage.
    pub usage: Usage,
    /// The model id that actually answered, when the client knows it: a fallback
    /// retry answers under the fallback's id, so the margin card, the spend ledger
    /// and the usage log can name the model that ran, never the one that was refused.
    /// Empty when the client does not say (older cassettes, test doubles).
    #[serde(default)]
    pub model: String,
}

impl CompletionResponse {
    /// The model that answered: [`CompletionResponse::model`] when the client named
    /// it, else the `requested` id the caller sent.
    ///
    /// ```
    /// use delu_ai::{CompletionResponse, Usage};
    /// let mut r = CompletionResponse { text: "x".into(), usage: Usage::default(), model: String::new() };
    /// assert_eq!(r.served_model("picked"), "picked");
    /// r.model = "fallback".into();
    /// assert_eq!(r.served_model("picked"), "fallback");
    /// ```
    #[must_use]
    pub fn served_model<'a>(&'a self, requested: &'a str) -> &'a str {
        if self.model.is_empty() {
            requested
        } else {
            &self.model
        }
    }
}

/// The `InvalidResponse` text for a local server that refused a prompt as
/// longer than its context window. One shared string: `delu-llm` writes
/// it when it maps such a refusal, and `delu-reader` recognises it to
/// settle the run as too long (the same outcome as a run the reader
/// itself declined to send) instead of failing it.
pub const PROMPT_TOO_LONG: &str = "prompt too long for this model";

/// The `InvalidResponse` text for a request or answer the provider's content
/// filter blocked, so the words can say so.
pub const BLOCKED_BY_PROVIDER: &str = "blocked by the provider";

/// The `Unsupported` text for a model the person's own `OpenRouter` privacy
/// settings rule out (an HTTP 404 about their data policy).
pub const DATA_POLICY_REFUSED: &str = "refused by the account's data policy";

/// Errors from an LLM provider.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LlmError {
    /// Transport failure.
    #[error("network error: {0}")]
    Network(String),
    /// No credential to send, or a sign-in that cannot be used (nobody is signed in, the
    /// refresh was refused). A key the provider turned down is [`LlmError::KeyRefused`].
    #[error("authentication failed")]
    Auth,
    /// The provider answered the key with a 401 or 403: it looked at the key and refused it.
    /// Distinct from [`LlmError::Auth`], where there was nothing to send, so the words can say
    /// which of the two happened.
    #[error("the provider refused the key")]
    KeyRefused,
    /// The provider is overloaded or failing (HTTP 5xx, 529); retrying later may help.
    #[error("provider unavailable (status {status})")]
    Unavailable {
        /// HTTP status, 0 if unknown.
        status: u16,
    },
    /// A plan or spending limit was reached; retrying will not help.
    #[error("quota exceeded: {0}")]
    QuotaExceeded(String),
    /// The reply was cut off at the output cap, so it was dropped.
    #[error("reply truncated at the output limit")]
    Truncated,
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
    /// The provider refused the named model for this key or endpoint (an HTTP
    /// 403/404 naming the model, decided from the status and body in `delu-llm`,
    /// never from user-facing text). Distinct from [`LlmError::Auth`]: the key may
    /// be fine while this model is not offered to it.
    #[error("model refused: {model}")]
    ModelRefused {
        /// The model id the provider refused.
        model: String,
    },
    /// The provider turned the request down (an HTTP 4xx that is not auth, quota
    /// or rate limiting): the request itself was refused, so the model's answer
    /// is not at fault and retrying unchanged rarely helps.
    #[error("provider refused the request (status {status})")]
    ProviderRefused {
        /// HTTP status, 0 if unknown.
        status: u16,
    },
    /// The model itself is gone at the provider (retired or withdrawn: an
    /// HTTP 410, or a 404/400/403 whose body names the model as unknown or
    /// unavailable, decided from the status and body in `delu-llm`, never
    /// from user-facing text). Retrying the same model can never help:
    /// callers stop sending to it until another model is picked.
    #[error("model gone: {model} at {provider}")]
    ModelGone {
        /// The model id the provider no longer offers.
        model: String,
        /// The provider's display name ("OpenCode Go", "OpenAI", ...).
        provider: String,
    },
    /// The provider refused the structured-output schema itself (a 400
    /// naming `response_format` or `json_schema`): the same request without
    /// the schema is a different request, unlike a generic refusal.
    #[error("provider refused the structured output schema")]
    SchemaRefused,
    /// A local server refused the reasoning-off field itself (a 400 naming
    /// `reasoning_effort`/`reasoning`): the same request without that field
    /// is a different request.
    #[error("provider refused the reasoning setting")]
    ReasoningRefused,
    /// The model named runs online, although its server is on this computer (an Ollama
    /// cloud model): nothing was sent to it.
    #[error("model runs online: {model}")]
    ModelOnline {
        /// The model id that was asked for.
        model: String,
    },
    /// A server on this computer was still loading its model when the call's time limit
    /// ran out: it is there and answering, so this is never reported as unreachable.
    #[error("the model was still loading")]
    ModelLoading,
    /// ChatGPT plan usage was refused for this account, workspace or grant (the SIWC
    /// `subscription_sharing_user_not_eligible` and `chatpass_v2_*` codes): explain the
    /// restriction; do not loop through sign-in or retry the same request.
    #[error("ChatGPT plan usage unavailable: {0}")]
    PlanRefused(String),
    /// The saved key could not be read from the device's key store (the person denied the
    /// system prompt, or the store was locked or did not answer). The key itself is fine:
    /// asking again may work, so this is neither a rejected key nor a retry for the machine.
    #[error("the saved key could not be opened")]
    KeyUnreachable,
}

/// Progress of a streamed completion, as it arrives.
///
/// Reasoning text is never passed on (only its size): it is the model's scratch work, not for the
/// note or the margin.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StreamEvent {
    /// The model is thinking: this many more characters of reasoning arrived.
    Reasoning {
        /// Characters of reasoning in this fragment.
        chars: usize,
    },
    /// A fragment of the visible reply.
    Text(String),
    /// The server reported it is still loading the model (a 503
    /// "Loading model" refusal) and the call is waiting within its
    /// existing time limit instead of failing. No reply text has
    /// arrived; a header may say the model is loading while this shows.
    Loading,
    /// The requested model was refused at the model level before anything streamed,
    /// and this call is retrying on the named fallback model. Emitted before the
    /// retry's first fragment, so a streaming caller can label what follows with
    /// the model that is actually answering.
    Model(String),
}

/// Where a streamed completion reports its progress. `Send` on native, as the call may run on a
/// worker thread.
#[cfg(not(target_arch = "wasm32"))]
pub type StreamSink<'a> = dyn FnMut(StreamEvent) + Send + 'a;
/// Where a streamed completion reports its progress. `Send` on native, as the call may run on a
/// worker thread.
#[cfg(target_arch = "wasm32")]
pub type StreamSink<'a> = dyn FnMut(StreamEvent) + 'a;

/// An LLM backend.
pub trait LlmClient {
    /// Run one completion.
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>>;

    /// Run one completion and report progress to `sink` while the reply arrives. The result is
    /// the same as [`LlmClient::complete`]. A backend that cannot stream (the default) reports
    /// nothing and returns the whole reply at the end.
    fn complete_stream<'a>(
        &'a self,
        req: CompletionRequest,
        sink: &'a mut StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        let _ = sink;
        self.complete(req)
    }
}

impl std::fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Anthropic => f.write_str("anthropic"),
            Self::OpenAi => f.write_str("openai"),
            Self::OpenAiChatGpt => f.write_str("chatgpt"),
            Self::OpenCode => f.write_str("opencode"),
            Self::OpenCodeGo => f.write_str("opencode-go"),
            Self::VercelAiGateway => f.write_str("vercel-ai-gateway"),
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
