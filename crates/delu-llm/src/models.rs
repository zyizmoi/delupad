//! The live model list (`GET /models`) each provider offers, for the model picker.
//!
//! One GET per picker open, to the provider the user already picked, with the key they
//! already entered: no note text is sent. The picker falls back to the bundled snapshot
//! (`delu_ai::bundled_catalogue`) when this fails. The ChatGPT subscription has no list
//! endpoint here and answers [`LlmError::Unsupported`].

use delu_ai::{LlmError, ProviderConfig, ProviderKind};
use delu_ports::{HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture};
use futures::StreamExt as _;
use serde_json::Value;

use crate::auth::Auth;

/// How long a model-list call may take.
const TIMEOUT_MS: u64 = 15_000;
/// The most ids one picker menu can usefully show from one feed.
const MAX_MODELS: usize = 200;
/// OpenRouter offers several hundred, newest first; the free ones must not fall off the end.
const MAX_OPENROUTER_MODELS: usize = 1_000;

/// Whether Anthropic refused this reply because the organization blocks
/// browser requests: a 401/403 whose message begins "CORS requests are not
/// allowed for this Organization" (platform.claude.com/docs/en/manage-claude/authentication,
/// "Browser-based applications"). The key may be valid; only a browser
/// sends Origin, so this body cannot reach a native caller.
fn anthropic_org_blocks_browsers(provider: &ProviderKind, response: &HttpResponse) -> bool {
    matches!(provider, ProviderKind::Anthropic)
        && (response.status == 401 || response.status == 403)
        && String::from_utf8_lossy(&response.body)
            .contains("CORS requests are not allowed for this Organization")
}

/// The models `config`'s provider lists right now, using `auth`'s credential and endpoint
/// override. `http` is the caller's transport (the app's no-user-content egress).
///
/// # Errors
/// [`LlmError::Auth`] when a keyed provider has no key in `auth`,
/// [`LlmError::Unsupported`] when the endpoint is refused or the provider has no list
/// endpoint, [`LlmError::Unavailable`] on a 5xx, [`LlmError::Network`] when the call
/// itself fails, and [`LlmError::InvalidResponse`] when the reply is not the expected
/// shape.
pub async fn list_models(
    http: &dyn HttpClient,
    config: &ProviderConfig,
    auth: &Auth,
) -> Result<Vec<String>, LlmError> {
    let provider = &config.provider;
    if matches!(provider, ProviderKind::OpenAiChatGpt) {
        return Err(LlmError::Unsupported(
            "the ChatGPT subscription has no model list endpoint".into(),
        ));
    }
    let base = auth
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map_or_else(|| config.base_url.as_deref(), Some);
    let keyed = !matches!(
        provider,
        ProviderKind::Ollama | ProviderKind::LmStudio | ProviderKind::OpenAiCompatible { .. }
    );
    let key = auth
        .api_key
        .as_ref()
        .or(auth.bearer.as_ref())
        .map(|s| s.expose().to_owned());
    if keyed && key.is_none() {
        return Err(LlmError::Auth);
    }
    let (url, parse_google) = list_endpoint(provider, base)?;
    if let Err(e) = crate::endpoint::check_endpoint(&url) {
        return Err(LlmError::Unsupported(e.to_string()));
    }
    let mut request = HttpRequest::new(HttpMethod::Get, url).timeout_ms(TIMEOUT_MS);
    match provider {
        ProviderKind::Anthropic => {
            if let Some(k) = &key {
                request = request
                    .header("x-api-key", k.as_str())
                    .header("anthropic-version", "2023-06-01");
                // A browser request is accepted only with Anthropic's
                // browser-access opt-in header, or the CORS preflight fails
                // before the API answers (Anthropic docs, "Browser-based
                // applications": platform.claude.com/docs/en/manage-claude/authentication).
                // The rule applies only to requests carrying an Origin header,
                // which only browsers send, so it is web-only here. This is the
                // key-check/model-list request only; inference keeps its own path.
                #[cfg(target_family = "wasm")]
                {
                    request = request.header("anthropic-dangerous-direct-browser-access", "true");
                }
            }
        }
        ProviderKind::Google => {
            if let Some(k) = &key {
                request = request.header("x-goog-api-key", k.as_str());
            }
        }
        _ => {
            if let Some(k) = &key {
                request = request.header("authorization", format!("Bearer {k}"));
            }
        }
    }
    for (name, value) in &auth.extra_headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let response = http
        .send(request)
        .await
        .map_err(|e| LlmError::Network(e.to_string()))?;
    // Some organizations block browser requests even with the browser-access
    // header (see `anthropic_org_blocks_browsers`): the key may be valid, so
    // the check reports unchecked, never a refusal.
    if anthropic_org_blocks_browsers(provider, &response) {
        return Err(LlmError::Network(
            "browser requests are not allowed for this organization".into(),
        ));
    }
    if response.status >= 500 {
        return Err(LlmError::Unavailable {
            status: response.status,
        });
    }
    if response.status == 401 || response.status == 403 {
        return Err(LlmError::KeyRefused);
    }
    if !response.is_success() {
        if matches!(provider, ProviderKind::Google)
            && crate::errors::google_bad_key(
                &String::from_utf8_lossy(&response.body).to_lowercase(),
            )
        {
            return Err(LlmError::KeyRefused);
        }
        return Err(LlmError::ProviderRefused {
            status: response.status,
        });
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|e| LlmError::InvalidResponse(e.to_string()))?;
    Ok(chat_ids(provider, parse_google, &value))
}

/// The ids one reply offers: unique, in its order, at most what a menu can use.
fn chat_ids(provider: &ProviderKind, parse_google: bool, value: &Value) -> Vec<String> {
    let ids = if parse_google {
        google_ids(value)
    } else if matches!(provider, ProviderKind::OpenCode) {
        chat_data_ids(value)
    } else if matches!(provider, ProviderKind::OpenRouter) {
        openrouter_ids(value)
    } else {
        data_ids(value)
    };
    let max = if matches!(provider, ProviderKind::OpenRouter) {
        MAX_OPENROUTER_MODELS
    } else {
        MAX_MODELS
    };
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
        if out.len() >= max {
            break;
        }
    }
    out
}

/// OpenRouter's models that can take the questions' request: we send a structured
/// output schema and a reasoning effort with `provider.require_parameters`, so a
/// model without both would be turned down at the first read
/// (openrouter.ai/docs/guides/routing/provider-selection). A row that does not list
/// its parameters is kept.
fn openrouter_ids(value: &Value) -> Vec<String> {
    value
        .get("data")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter(|m| {
                    m.get("supported_parameters")
                        .and_then(Value::as_array)
                        .is_none_or(|p| {
                            let has = |n: &str| p.iter().any(|v| v.as_str() == Some(n));
                            has("reasoning")
                                && (has("structured_outputs") || has("response_format"))
                        })
                })
                .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
}

/// Why a key check failed, classified for display: the four answers a person can act on
/// (fix the key, fix the connection, wait, or read the provider's own reason).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyCheckError {
    /// The provider refused the key (401/403).
    Refused,
    /// The provider answered but listed no models, so the key cannot be
    /// confirmed: an entitled key always lists at least one, and a workspace
    /// that cannot use this service lists none rather than refusing.
    Unconfirmed,
    /// The call never reached the provider: no network, DNS, TLS.
    NoNetwork,
    /// The call could not be checked: on the web a cross-origin refusal
    /// (401/403 without CORS headers) surfaces as an opaque transport
    /// failure, indistinguishable from being offline, so the check neither
    /// confirms nor blames the connection.
    Unchecked,
    /// The provider did not answer in time.
    TimedOut,
    /// The provider answered 5xx.
    Unavailable,
    /// Anything else, carrying the call's own short reason.
    Other(String),
}

impl std::fmt::Display for KeyCheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused => f.write_str("the key was refused"),
            Self::Unconfirmed => f.write_str("the service listed no models"),
            Self::NoNetwork => f.write_str("no internet connection"),
            Self::Unchecked => f.write_str("the key could not be checked"),
            Self::TimedOut => f.write_str("the check timed out"),
            Self::Unavailable => f.write_str("the service is unavailable"),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for KeyCheckError {}

impl From<LlmError> for KeyCheckError {
    fn from(err: LlmError) -> Self {
        match err {
            LlmError::Auth | LlmError::KeyRefused => Self::Refused,
            LlmError::Unavailable { .. } => Self::Unavailable,
            LlmError::Network(msg) => {
                if is_timeout(&msg) {
                    Self::TimedOut
                } else {
                    // On the web a transport failure may be an opaque refusal
                    // (no CORS headers on a 401/403): the browser says only
                    // that the call failed, so it was not checked, not
                    // necessarily offline. Native keeps the honest answer.
                    #[cfg(target_family = "wasm")]
                    {
                        Self::Unchecked
                    }
                    #[cfg(not(target_family = "wasm"))]
                    {
                        Self::NoNetwork
                    }
                }
            }
            other => Self::Other(other.to_string()),
        }
    }
}

/// Whether a transport failure's message means the call ran out of time. Native reqwest
/// says "timed out"; the browser fetch says "timeout"; both are matched loosely.
fn is_timeout(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("timed out") || m.contains("timeout") || m.contains("deadline")
}

/// The lightest authenticated call a key affords: the same `GET /models` as
/// [`list_models`], classified for the settings page. OpenRouter's list is public,
/// so its key is asked about first (`GET /api/v1/key`,
/// openrouter.ai/docs/api/reference/limits). Sends no note text and costs
/// no tokens. On success the model ids come back (the picker reuses them as its
/// live list).
///
/// An answered-but-empty list is [`KeyCheckError::Unconfirmed`], never a
/// success: no listed provider returns an empty list for a valid, entitled
/// key, while a key whose workspace cannot use the service can return one
/// (200 with no models) instead of a refusal.
///
/// # Errors
/// [`KeyCheckError`] by failure kind.
pub async fn check_key(
    http: &dyn HttpClient,
    config: &ProviderConfig,
    auth: &Auth,
) -> Result<Vec<String>, KeyCheckError> {
    if matches!(config.provider, ProviderKind::OpenRouter) {
        ask_about_key(http, config, auth)
            .await
            .map_err(KeyCheckError::from)?;
    }
    let ids = list_models(http, config, auth)
        .await
        .map_err(KeyCheckError::from)?;
    if ids.is_empty() {
        return Err(KeyCheckError::Unconfirmed);
    }
    Ok(ids)
}

/// Asks OpenRouter about the key itself: free, carries no text, and answers 401 to a
/// key it does not know.
async fn ask_about_key(
    http: &dyn HttpClient,
    config: &ProviderConfig,
    auth: &Auth,
) -> Result<(), LlmError> {
    let base = auth
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .or(config.base_url.as_deref());
    let key = auth.api_key.as_ref().ok_or(LlmError::Auth)?;
    let url = join(base, "https://openrouter.ai", "/api/v1/key");
    if let Err(e) = crate::endpoint::check_endpoint(&url) {
        return Err(LlmError::Unsupported(e.to_string()));
    }
    let request = HttpRequest::new(HttpMethod::Get, url)
        .timeout_ms(TIMEOUT_MS)
        .header("authorization", format!("Bearer {}", key.expose()));
    let response = http
        .send(request)
        .await
        .map_err(|e| LlmError::Network(e.to_string()))?;
    match response.status {
        401 | 403 => Err(LlmError::KeyRefused),
        s if s >= 500 => Err(LlmError::Unavailable { status: s }),
        _ if response.is_success() => Ok(()),
        status => Err(LlmError::ProviderRefused { status }),
    }
}

/// The list endpoint for `provider`: its URL under `base` (or the provider's default root),
/// and whether the reply uses Google's shape.
///
/// # Errors
/// [`LlmError::Unsupported`] when the provider has no list endpoint here.
fn list_endpoint(provider: &ProviderKind, base: Option<&str>) -> Result<(String, bool), LlmError> {
    Ok(match provider {
        ProviderKind::Anthropic => (join(base, "https://api.anthropic.com", "/v1/models"), false),
        ProviderKind::OpenAi => (join(base, "https://api.openai.com", "/v1/models"), false),
        ProviderKind::Google => (
            join(
                base,
                "https://generativelanguage.googleapis.com",
                "/v1beta/models",
            ),
            true,
        ),
        ProviderKind::OpenRouter => (join(base, "https://openrouter.ai", "/api/v1/models"), false),
        // Go's published list: GET https://opencode.ai/inference/go/v1/models
        // (opencode.ai/docs/console/go and /console/api/models, checked
        // 14 Dec 2026). Inference itself rides the per-model roots under
        // /inference/go/… (plan.rs); the list is the one canonical GET.
        ProviderKind::OpenCodeGo => (
            join(base, "https://opencode.ai/inference/go", "/v1/models"),
            false,
        ),
        ProviderKind::OpenCode => (
            join(base, "https://opencode.ai/inference", "/v1/models"),
            false,
        ),
        ProviderKind::VercelAiGateway => (
            join(base, "https://ai-gateway.vercel.sh/v1", "/models"),
            false,
        ),
        ProviderKind::Ollama => (join(base, "http://127.0.0.1:11434/v1", "/models"), false),
        ProviderKind::LmStudio => (join(base, "http://127.0.0.1:1234/v1", "/models"), false),
        ProviderKind::OpenAiCompatible { base_url } => {
            let root = base.unwrap_or(base_url.as_str());
            (format!("{}/models", root.trim_end_matches('/')), false)
        }
        _ => {
            return Err(LlmError::Unsupported(format!(
                "no model list for {provider}"
            )));
        }
    })
}

/// `root` (the override, trimmed) plus `suffix`, or the default base plus the suffix.
fn join(base: Option<&str>, default_root: &str, suffix: &str) -> String {
    format!(
        "{}{suffix}",
        base.unwrap_or(default_root).trim_end_matches('/')
    )
}

fn data_ids(value: &Value) -> Vec<String> {
    value
        .get("data")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
}

/// OpenCode's list: chat models only (`"type": "chat"`; decision, image and embedding
/// rows never read notes). Rows without a type still count, for older shapes.
fn chat_data_ids(value: &Value) -> Vec<String> {
    value
        .get("data")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter(|m| {
                    m.get("type")
                        .and_then(Value::as_str)
                        .is_none_or(|t| t == "chat")
                })
                .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
}

/// The Go-plan model ids at `https://opencode.ai/inference/go/v1/models`, with `auth`'s
/// key (no draft text). The picker reads the Console list and this list together: a chat
/// model only here rides a Go plan and, under a user's own key, may serve decision calls
/// only. Any failure is the caller's to treat as "no Go list".
///
/// # Errors
/// As [`list_models`].
pub async fn list_opencode_go_models(
    http: &dyn HttpClient,
    auth: &Auth,
) -> Result<Vec<String>, LlmError> {
    let url = "https://opencode.ai/inference/go/v1/models";
    if let Err(e) = crate::endpoint::check_endpoint(url) {
        return Err(LlmError::Unsupported(e.to_string()));
    }
    let mut request = HttpRequest::new(HttpMethod::Get, url).timeout_ms(TIMEOUT_MS);
    if let Some(k) = auth
        .api_key
        .as_ref()
        .or(auth.bearer.as_ref())
        .map(|s| s.expose().to_owned())
    {
        request = request.header("authorization", format!("Bearer {k}"));
    }
    for (name, value) in &auth.extra_headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let response = http
        .send(request)
        .await
        .map_err(|e| LlmError::Network(e.to_string()))?;
    if response.status >= 500 {
        return Err(LlmError::Unavailable {
            status: response.status,
        });
    }
    if response.status == 401 || response.status == 403 {
        return Err(LlmError::KeyRefused);
    }
    if !response.is_success() {
        return Err(LlmError::ProviderRefused {
            status: response.status,
        });
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|e| LlmError::InvalidResponse(e.to_string()))?;
    let mut out: Vec<String> = Vec::new();
    for id in chat_data_ids(&value) {
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
        if out.len() >= MAX_MODELS {
            break;
        }
    }
    Ok(out)
}

/// One model a server on this computer offers, with what the server itself says about
/// it. Nothing here is guessed. `context_length` is the window in use when the
/// server reports one (LM Studio's loaded instance, llama.cpp `/props`
/// `n_ctx`, a vLLM card's `max_model_len`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModelInfo {
    /// The model id, exactly as the server names it.
    pub id: String,
    /// Size on disk in bytes, when the server reports it.
    pub size_bytes: Option<u64>,
    /// The context window in use, in tokens, when the server reports it.
    pub context_length: Option<u32>,
    /// Whether the server says this model can chat: `Some(true)` when it
    /// reports a chat/completion ability (LM Studio `type: "llm"`, Ollama
    /// `capabilities` with `"completion"`), `Some(false)` when it reports only
    /// another ability (embedding, decision, no text output), `None` when it
    /// says nothing. Text output alone says nothing: a reranker has it too.
    /// Unknown stays offered; known non-chat is never offered as a choice.
    pub chat: Option<bool>,
}

/// Leaves only what a picker may offer: every model except known non-chat
/// ones. Unknown stays offered (older servers say nothing).
///
/// ```
/// use delu_llm::{LocalModelInfo, retain_chat_models};
/// let model = |id: &str, chat| LocalModelInfo {
///     id: id.to_owned(),
///     size_bytes: None,
///     context_length: None,
///     chat,
/// };
/// let mut models = vec![model("qwen", None), model("embed", Some(false))];
/// retain_chat_models(&mut models);
/// assert_eq!(models.len(), 1);
/// ```
pub fn retain_chat_models(models: &mut Vec<LocalModelInfo>) {
    models.retain(|m| m.chat != Some(false));
}

/// Which kind of server on this computer answered a probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalServerKind {
    /// Ollama (native `/api/tags`, or its OpenAI-compatible `/v1/models`).
    Ollama,
    /// LM Studio (OpenAI-compatible `/v1/models`).
    LmStudio,
    /// llama.cpp (`llama-server` / `llama serve`), identified by its
    /// `owned_by: "llamacpp"` model cards or its `/props` shape.
    LlamaCpp,
    /// vLLM, identified by `owned_by: "vllm"`.
    Vllm,
    /// `KoboldCpp`, identified by `owned_by: "koboldcpp"`.
    KoboldCpp,
    /// `GPT4All`, identified by `owned_by: "humanity"`.
    Gpt4All,
    /// Another server speaking the `OpenAI` API.
    Custom,
}

impl LocalServerKind {
    /// The app's own name, when what answered says which app it is.
    ///
    /// ```
    /// use delu_llm::LocalServerKind;
    /// assert_eq!(LocalServerKind::LlamaCpp.app_name(), Some("llama.cpp"));
    /// assert_eq!(LocalServerKind::Custom.app_name(), None);
    /// ```
    #[must_use]
    pub const fn app_name(self) -> Option<&'static str> {
        match self {
            Self::Ollama => Some("Ollama"),
            Self::LmStudio => Some("LM Studio"),
            Self::LlamaCpp => Some("llama.cpp"),
            Self::Vllm => Some("vLLM"),
            Self::KoboldCpp => Some("KoboldCpp"),
            Self::Gpt4All => Some("GPT4All"),
            Self::Custom => None,
        }
    }
}

/// What answered at one loopback root: the server kind, the root as probed, and its
/// models (possibly none: a server with no model installed still counts as found).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredLocalServer {
    /// Which server answered.
    pub kind: LocalServerKind,
    /// The root that was probed, without a trailing slash.
    pub root: String,
    /// The models it runs on this computer, in the server's order.
    pub models: Vec<LocalModelInfo>,
    /// Ids it lists that run online (Ollama's cloud models). Never in `models`: a send to
    /// one would leave this computer.
    pub online: Vec<String>,
}

/// Ollama's well-known loopback root.
pub const OLLAMA_ROOT: &str = "http://127.0.0.1:11434";
/// LM Studio's well-known loopback root.
pub const LMSTUDIO_ROOT: &str = "http://127.0.0.1:1234";
/// llama.cpp's server-port default (`llama-server --port`).
pub const LLAMACPP_ROOT: &str = "http://127.0.0.1:9931";
/// The port `llama serve` examples and Docker runs commonly use; `LocalAI` and MLX
/// default to it too.
pub const LLAMACPP_8080_ROOT: &str = "http://127.0.0.1:8080";

/// Every default address a server on this computer listens on, with the server expected
/// there, in the order they are offered. The ports are each project's documented default. Jan is left out: it answers nothing without
/// its key, so it is reached through a typed address.
pub const LOCAL_ROOTS: [(&str, LocalServerKind); 9] = [
    (OLLAMA_ROOT, LocalServerKind::Ollama),
    (LMSTUDIO_ROOT, LocalServerKind::LmStudio),
    (LLAMACPP_ROOT, LocalServerKind::LlamaCpp),
    (LLAMACPP_8080_ROOT, LocalServerKind::LlamaCpp),
    ("http://127.0.0.1:8000", LocalServerKind::Vllm),
    ("http://127.0.0.1:5001", LocalServerKind::KoboldCpp),
    // text-generation-webui.
    ("http://127.0.0.1:5000", LocalServerKind::Custom),
    ("http://127.0.0.1:4891", LocalServerKind::Gpt4All),
    // Docker Model Runner.
    ("http://127.0.0.1:12434/engines/v1", LocalServerKind::Custom),
];

/// The most `/api/show` or `/props` questions in flight at once.
const PARALLEL_DETAILS: usize = 8;

/// One deadline for a whole look: every request gets at most what is left of it, so a
/// server with many models, or one that never answers, cannot stretch the wait. (The
/// browser has no timer; each request's own limit is the bound there.)
struct Until<'a> {
    http: &'a dyn HttpClient,
    #[cfg(not(target_family = "wasm"))]
    deadline: tokio::time::Instant,
}

impl<'a> Until<'a> {
    fn new(http: &'a dyn HttpClient, timeout_ms: u64) -> Self {
        #[cfg(target_family = "wasm")]
        let _ = timeout_ms;
        Self {
            http,
            #[cfg(not(target_family = "wasm"))]
            deadline: tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms),
        }
    }
}

impl HttpClient for Until<'_> {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        #[cfg(not(target_family = "wasm"))]
        let request = {
            let left = self
                .deadline
                .saturating_duration_since(tokio::time::Instant::now());
            let left = u64::try_from(left.as_millis()).unwrap_or(u64::MAX);
            if left == 0 {
                return Box::pin(std::future::ready(Err(PortError::Io(
                    "the look ran out of time".into(),
                ))));
            }
            let limit = request.timeout_ms.map_or(left, |t| t.min(left));
            request.timeout_ms(limit)
        };
        self.http.send(request)
    }
}

/// GETs `url` as JSON through `http`, mapping failures as [`list_models`] does. No note
/// text is ever sent; `api_key` is the optional key of a server the person named.
async fn get_json(
    http: &dyn HttpClient,
    url: &str,
    api_key: Option<&str>,
    timeout_ms: u64,
) -> Result<Value, LlmError> {
    let mut request = HttpRequest::new(HttpMethod::Get, url).timeout_ms(timeout_ms);
    if let Some(k) = api_key.filter(|k| !k.is_empty()) {
        request = request.header("authorization", format!("Bearer {k}"));
    }
    send_json(http, request).await
}

/// POSTs `body` as JSON to `url` through `http`, mapping failures as [`get_json`].
/// Used for Ollama's `/api/show` (a model name, nothing else; it does not
/// load the model).
async fn post_json<H: HttpClient + ?Sized>(
    http: &H,
    url: &str,
    api_key: Option<&str>,
    timeout_ms: u64,
    body: &[u8],
) -> Result<Value, LlmError> {
    let mut request = HttpRequest::new(HttpMethod::Post, url)
        .timeout_ms(timeout_ms)
        .body(body.to_vec())
        .header("content-type", "application/json");
    if let Some(k) = api_key.filter(|k| !k.is_empty()) {
        request = request.header("authorization", format!("Bearer {k}"));
    }
    send_json(http, request).await
}

async fn send_json<H: HttpClient + ?Sized>(
    http: &H,
    request: HttpRequest,
) -> Result<Value, LlmError> {
    let response = http
        .send(request)
        .await
        .map_err(|e| LlmError::Network(crate::errors::network_message(e.to_string())))?;
    if response.status >= 500 {
        return Err(LlmError::Unavailable {
            status: response.status,
        });
    }
    if response.status == 401 || response.status == 403 {
        return Err(LlmError::KeyRefused);
    }
    if !response.is_success() {
        return Err(LlmError::ProviderRefused {
            status: response.status,
        });
    }
    serde_json::from_slice(&response.body).map_err(|e| LlmError::InvalidResponse(e.to_string()))
}

/// Asks Ollama what each listed model can do (`POST /api/show`, answered
/// from the manifest without loading the model): a `capabilities` list
/// holding `"completion"` chats; a non-empty list without it does not.
/// Any failure leaves the model unknown. One short call per model, a few at
/// a time.
async fn enrich_ollama_caps(
    http: &dyn HttpClient,
    bare: &str,
    models: &mut [LocalModelInfo],
    api_key: Option<&str>,
    timeout_ms: u64,
) -> Vec<String> {
    let url = format!("{bare}/api/show");
    let url = url.as_str();
    let asks = models
        .iter()
        .enumerate()
        .filter(|(_, m)| m.chat.is_none())
        .map(|(i, m)| {
            let body = serde_json::json!({ "model": m.id }).to_string();
            async move {
                let v = post_json(http, url, api_key, timeout_ms, body.as_bytes()).await;
                (i, v.ok())
            }
        });
    let answers: Vec<_> = futures::stream::iter(asks.collect::<Vec<_>>())
        .buffer_unordered(PARALLEL_DETAILS)
        .collect()
        .await;
    let mut online = Vec::new();
    for (i, v) in answers {
        let (Some(v), Some(m)) = (v, models.get_mut(i)) else {
            continue;
        };
        if marked_online(&v) {
            online.push(m.id.clone());
        }
        if let Some(caps) = v.get("capabilities").and_then(Value::as_array)
            && !caps.is_empty()
        {
            m.chat = Some(caps.iter().any(|c| c.as_str() == Some("completion")));
        }
    }
    online
}

/// A model `/api/show` did not answer about in time stays unknown and offered, except one
/// that is plainly an embedding model: its family in `list` is a BERT one (an encoder,
/// which cannot chat), or its name says "embed".
fn mark_embedders(list: &Value, models: &mut [LocalModelInfo]) {
    let items = list.get("models").and_then(Value::as_array);
    for m in models.iter_mut().filter(|m| m.chat.is_none()) {
        let family = items
            .into_iter()
            .flatten()
            .find(|item| item.get("name").and_then(Value::as_str) == Some(m.id.as_str()))
            .and_then(|item| item.get("details")?.get("family")?.as_str());
        if family.is_some_and(|f| f.ends_with("bert"))
            || m.id.to_ascii_lowercase().contains("embed")
        {
            m.chat = Some(false);
        }
    }
}

/// Whether Ollama marks this list row or `/api/show` answer as a model that runs elsewhere
/// (`remote_host`, `remote_model`: `server/model_list.go` in Ollama).
fn marked_online(model: &Value) -> bool {
    ["remote_host", "remote_model"].iter().any(|k| {
        model
            .get(k)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
    })
}

/// Ollama's tag for a cloud model (`name:cloud`, `name:120b-cloud`), for where no mark says.
fn cloud_name(id: &str) -> bool {
    id.rsplit_once(':')
        .is_some_and(|(_, tag)| tag == "cloud" || tag.ends_with("-cloud"))
}

/// The ids Ollama's native list marks as running online.
fn online_marks(list: &Value) -> Vec<String> {
    let items = list.get("models").and_then(Value::as_array);
    items
        .into_iter()
        .flatten()
        .filter(|m| marked_online(m))
        .filter_map(|m| m.get("name").or_else(|| m.get("model"))?.as_str())
        .map(str::to_owned)
        .collect()
}

/// Moves every model that runs online out of `models`: those the server marked (already
/// named in `online`) and, failing a mark, those with a cloud model's name.
fn set_aside_online(mut server: DiscoveredLocalServer) -> DiscoveredLocalServer {
    let marked = std::mem::take(&mut server.online);
    let (online, here): (Vec<_>, Vec<_>) = server
        .models
        .into_iter()
        .partition(|m| marked.contains(&m.id) || cloud_name(&m.id));
    server.models = here;
    server.online = online.into_iter().map(|m| m.id).collect();
    server
}

/// Asked right before a send to a server on this computer, so a model that runs online is
/// never sent to: by Ollama's mark when `ollama_root` names an Ollama to ask (`POST
/// /api/show`, a model name and nothing else), else by the cloud name.
///
/// # Errors
/// [`LlmError::ModelOnline`] for a model that runs online; [`get_json`]'s errors when
/// Ollama did not answer, so nothing is sent unchecked.
pub(crate) async fn ensure_runs_here<H: HttpClient + ?Sized>(
    http: &H,
    ollama_root: Option<&str>,
    model: &str,
    timeout_ms: u64,
) -> Result<(), LlmError> {
    let online = || LlmError::ModelOnline {
        model: model.to_owned(),
    };
    if cloud_name(model) {
        return Err(online());
    }
    let Some(root) = ollama_root else {
        return Ok(());
    };
    let root = root.trim().trim_end_matches('/');
    let bare = root.strip_suffix("/v1").unwrap_or(root);
    let body = serde_json::json!({ "model": model }).to_string();
    let url = format!("{bare}/api/show");
    match post_json(http, &url, None, timeout_ms, body.as_bytes()).await {
        Ok(v) if marked_online(&v) => Err(online()),
        // A model or a question this server does not have: the send itself says so.
        Ok(_) | Err(LlmError::ProviderRefused { .. }) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Ollama's native list (`GET /api/tags`): `{"models": [{"name": .., "size": bytes}]}`.
fn tags_infos(value: &Value) -> Vec<LocalModelInfo> {
    let Some(items) = value.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|m| {
            let id = m
                .get("name")
                .or_else(|| m.get("model"))
                .and_then(Value::as_str)?;
            Some(LocalModelInfo {
                id: id.to_owned(),
                size_bytes: m.get("size").and_then(Value::as_u64),
                context_length: m
                    .get("context_length")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                chat: None,
            })
        })
        .collect()
}

/// An OpenAI-compatible list (`{"data": [{"id": ..}]}`), keeping the window in use
/// the reply happens to carry (`context_length`, or a vLLM card's
/// `max_model_len`). A card whose `architecture.output_modalities` has no
/// `"text"` cannot chat; one with text may or may not (a reranker's has it too),
/// so only its `type` says.
fn data_infos(value: &Value) -> Vec<LocalModelInfo> {
    let Some(items) = value.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let chat_of = |m: &Value| {
        if let Some(mods) = m
            .pointer("/architecture/output_modalities")
            .and_then(Value::as_array)
            && !mods.iter().any(|x| x.as_str() == Some("text"))
        {
            return Some(false);
        }
        match m.get("type").and_then(Value::as_str) {
            Some("llm" | "vlm") => Some(true),
            Some("embedding" | "embeddings" | "decision" | "reranker" | "speech" | "image") => {
                Some(false)
            }
            _ => None,
        }
    };
    items
        .iter()
        .filter_map(|m| {
            Some(LocalModelInfo {
                id: m.get("id").and_then(Value::as_str)?.to_owned(),
                size_bytes: m
                    .get("size_bytes")
                    .or_else(|| m.get("size"))
                    .and_then(Value::as_u64),
                context_length: m
                    .get("context_length")
                    .or_else(|| m.get("max_model_len"))
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                chat: chat_of(m),
            })
        })
        .collect()
}

/// LM Studio's newer REST list (`GET /api/v1/models`): per model `key` and
/// `loaded_instances`[] whose first `config.context_length` is the window that
/// instance loaded with (empty list when not loaded).
fn lm_v1_infos(value: &Value) -> Vec<LocalModelInfo> {
    let Some(items) = value.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    let window = |m: &Value| {
        m.get("loaded_instances")
            .and_then(Value::as_array)
            .and_then(|list| list.first())
            .and_then(|one| one.pointer("/config/context_length"))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    let chat_of = |m: &Value| match m.get("type").and_then(Value::as_str) {
        Some("llm") => Some(true),
        Some("embedding" | "decision") => Some(false),
        _ => None,
    };
    items
        .iter()
        .filter_map(|m| {
            Some(LocalModelInfo {
                id: m.get("key").and_then(Value::as_str)?.to_owned(),
                size_bytes: m.get("size_bytes").and_then(Value::as_u64),
                context_length: window(m),
                chat: chat_of(m),
            })
        })
        .collect()
}

/// The models URL under one candidate base: a base already ending in
/// `/v1` (typed, or an `/engines/v1` prefix) takes `/models` directly,
/// any other base takes `/v1/models`.
fn models_url(base: &str) -> String {
    if base.ends_with("/v1") {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    }
}

/// Percent-encode a query value (model ids carry `/` and `:`).
fn url_encode(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// The window one llama.cpp `/props` reply reports, when it does:
/// `default_generation_settings.n_ctx` (there is no other spelling).
fn props_n_ctx(value: &Value) -> Option<u32> {
    value
        .pointer("/default_generation_settings/n_ctx")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
}

/// Fills in llama.cpp windows from `/props`, which a probe may ask without
/// loading anything: always `autoload=false` (router mode loads the model
/// for a bare `/props?model=…`). A single-model server answers `/props`
/// with no model parameter; router mode needs the model named, so each
/// listed model (bounded) is asked for once. Absence changes nothing.
async fn enrich_llama_props(
    http: &dyn HttpClient,
    bare: &str,
    models: &mut [LocalModelInfo],
    api_key: Option<&str>,
    timeout_ms: u64,
) {
    if models.len() == 1
        && models[0].context_length.is_none()
        && let Ok(v) = get_json(
            http,
            &format!("{bare}/props?autoload=false"),
            api_key,
            timeout_ms,
        )
        .await
        && let Some(n) = props_n_ctx(&v)
    {
        models[0].context_length = Some(n);
        return;
    }
    let asks = models
        .iter()
        .take(PARALLEL_DETAILS)
        .enumerate()
        .filter(|(_, m)| m.context_length.is_none())
        .map(|(i, m)| {
            let url = format!("{bare}/props?model={}&autoload=false", url_encode(&m.id));
            async move { (i, get_json(http, &url, api_key, timeout_ms).await.ok()) }
        });
    let answers = futures::future::join_all(asks.collect::<Vec<_>>()).await;
    for (i, v) in answers {
        if let Some(n) = v.as_ref().and_then(props_n_ctx)
            && let Some(m) = models.get_mut(i)
        {
            m.context_length = Some(n);
        }
    }
}

/// Whether a list reply is the `OpenAI` shape (`"object": "list"` of `"model"` cards),
/// which tells a model server from whatever else may hold a busy port.
fn is_model_list(value: &Value) -> bool {
    value.get("object").and_then(Value::as_str) == Some("list")
        && value
            .get("data")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items
                    .iter()
                    .all(|m| m.get("object").and_then(Value::as_str) == Some("model"))
            })
}

/// The app a list's cards name in `owned_by`, for the apps that sign them.
fn signed_by(value: &Value) -> Option<LocalServerKind> {
    let items = value.get("data").and_then(Value::as_array)?;
    items
        .iter()
        .find_map(|m| match m.get("owned_by").and_then(Value::as_str)? {
            "llamacpp" => Some(LocalServerKind::LlamaCpp),
            "vllm" => Some(LocalServerKind::Vllm),
            "koboldcpp" => Some(LocalServerKind::KoboldCpp),
            "humanity" => Some(LocalServerKind::Gpt4All),
            _ => None,
        })
}

/// Probes one loopback `root` as the server kind `hint` says. Ollama answers natively
/// first (`/api/tags`, which also reports sizes), then through its `/v1/models`; LM
/// Studio answers `/v1/models`, and its REST list (`/api/v0/models`, when it answers)
/// supplements context lengths. A custom root tries both shapes: one
/// answering with the native tags shape is Ollama on another port and
/// reports as [`LocalServerKind::Ollama`] (so it gets the native wire,
/// the only one that sizes its context); anything else answering the
/// OpenAI shape is named from its cards, or is [`LocalServerKind::Custom`].
/// Every other hint accepts only an `OpenAI` model list (or llama.cpp's own
/// signs), so something else on the port is left alone. An answered-but-empty
/// model list is a found server with no models, never an error.
///
/// `timeout_ms` is the limit for the whole look, not for each request.
///
/// # Errors
/// As [`list_models`], from the last shape tried.
#[allow(
    clippy::too_many_lines,
    reason = "one probe story per server kind, read top to bottom"
)]
pub async fn probe_local_server(
    http: &dyn HttpClient,
    root: &str,
    hint: LocalServerKind,
    api_key: Option<&str>,
    timeout_ms: u64,
) -> Result<DiscoveredLocalServer, LlmError> {
    probe(http, root, hint, api_key, timeout_ms, false)
        .await
        .map(set_aside_online)
}

/// [`probe_local_server`]. With `own_answer`, a port's app is named only when its own
/// answer says so: Ollama its native list, LM Studio its REST list. A discovery uses this,
/// since anything can listen on a well-known port; a saved choice keeps its kind.
#[allow(
    clippy::too_many_lines,
    reason = "one branch per server kind, read side by side"
)]
async fn probe(
    http: &dyn HttpClient,
    root: &str,
    hint: LocalServerKind,
    api_key: Option<&str>,
    timeout_ms: u64,
    own_answer: bool,
) -> Result<DiscoveredLocalServer, LlmError> {
    let look = Until::new(http, timeout_ms);
    let http: &dyn HttpClient = &look;
    let root = root.trim().trim_end_matches('/').to_owned();
    let bare = root.strip_suffix("/v1").unwrap_or(root.as_str()).to_owned();
    let found = |kind, models: Vec<LocalModelInfo>| DiscoveredLocalServer {
        kind,
        root: root.clone(),
        models,
        online: Vec::new(),
    };
    match hint {
        LocalServerKind::Ollama => {
            if let Ok(v) = get_json(http, &format!("{bare}/api/tags"), None, timeout_ms).await
                && v.get("models").is_some()
            {
                let mut models = tags_infos(&v);
                let mut online = online_marks(&v);
                online.extend(enrich_ollama_caps(http, &bare, &mut models, None, timeout_ms).await);
                mark_embedders(&v, &mut models);
                return Ok(DiscoveredLocalServer {
                    online,
                    ..found(LocalServerKind::Ollama, models)
                });
            }
            if own_answer {
                return listed(http, &root, LocalServerKind::Custom, timeout_ms).await;
            }
            let v = get_json(http, &format!("{bare}/v1/models"), None, timeout_ms).await?;
            let mut models = data_infos(&v);
            let online = enrich_ollama_caps(http, &bare, &mut models, None, timeout_ms).await;
            mark_embedders(&v, &mut models);
            Ok(DiscoveredLocalServer {
                online,
                ..found(LocalServerKind::Ollama, models)
            })
        }
        LocalServerKind::LmStudio => {
            let v = get_json(http, &format!("{bare}/v1/models"), api_key, timeout_ms).await?;
            let mut models = data_infos(&v);
            // The newer REST list (`/api/v1/models`) carries the window each loaded
            // instance actually loaded with, beside its maximum; the maximum is
            // display-only and never fills the window. The older v0 list (maximum
            // only) is the fallback when v1 does not answer.
            let mut supplemented = false;
            if let Ok(rest) =
                get_json(http, &format!("{bare}/api/v1/models"), api_key, timeout_ms).await
                && rest.get("models").is_some()
            {
                supplemented = true;
                for extra in lm_v1_infos(&rest) {
                    if let Some(m) = models.iter_mut().find(|m| m.id == extra.id) {
                        if m.context_length.is_none() {
                            m.context_length = extra.context_length;
                        }
                        if m.size_bytes.is_none() {
                            m.size_bytes = extra.size_bytes;
                        }
                        if m.chat.is_none() {
                            m.chat = extra.chat;
                        }
                    }
                }
            }
            if !supplemented
                && let Ok(rest) =
                    get_json(http, &format!("{bare}/api/v0/models"), api_key, timeout_ms).await
            {
                supplemented = rest.get("data").is_some();
                for extra in data_infos(&rest) {
                    if let Some(m) = models.iter_mut().find(|m| m.id == extra.id) {
                        if m.size_bytes.is_none() {
                            m.size_bytes = extra.size_bytes;
                        }
                        if m.chat.is_none() {
                            m.chat = extra.chat;
                        }
                    }
                }
            }
            if own_answer && !supplemented {
                if v.get("data").is_none() {
                    return Err(LlmError::Unsupported("not a model server".into()));
                }
                let kind = signed_by(&v).unwrap_or(LocalServerKind::Custom);
                return Ok(found(kind, models));
            }
            Ok(found(LocalServerKind::LmStudio, models))
        }
        LocalServerKind::LlamaCpp
        | LocalServerKind::Vllm
        | LocalServerKind::KoboldCpp
        | LocalServerKind::Gpt4All => listed(http, &root, hint, timeout_ms).await,
        LocalServerKind::Custom => {
            // Candidate roots in order: as typed, with a trailing `/v1`
            // removed (the typed root may carry it), then `/engines/v1`
            // under the stripped root (Docker Model Runner's OpenAI
            // surface lives there while its Ollama surface is at the
            // root). The root that answered is the root reported, so
            // the caller saves and calls exactly what worked.
            let mut bases = vec![root.clone()];
            if bare != root {
                bases.push(bare.clone());
            }
            for b in &bases {
                if let Ok(v) = get_json(http, &format!("{b}/api/tags"), api_key, timeout_ms).await
                    && v.get("models").is_some()
                {
                    let mut models = tags_infos(&v);
                    let mut online = online_marks(&v);
                    online.extend(
                        enrich_ollama_caps(http, b, &mut models, api_key, timeout_ms).await,
                    );
                    mark_embedders(&v, &mut models);
                    return Ok(DiscoveredLocalServer {
                        kind: LocalServerKind::Ollama,
                        root: b.clone(),
                        models,
                        online,
                    });
                }
            }
            bases.push(format!("{bare}/engines/v1"));
            // `x` and `x/v1` name the same list: ask each list once.
            let mut asked = Vec::new();
            bases.retain(|b| {
                let url = models_url(b);
                let new = !asked.contains(&url);
                asked.push(url);
                new
            });
            let mut last_err: Option<LlmError> = None;
            for b in &bases {
                match get_json(http, &models_url(b), api_key, timeout_ms).await {
                    Ok(v) => {
                        let mut models = data_infos(&v);
                        // A llama.cpp-shaped server reports its window at
                        // `/props`; asking never loads a model.
                        enrich_llama_props(http, &bare, &mut models, api_key, timeout_ms).await;
                        return Ok(DiscoveredLocalServer {
                            kind: signed_by(&v).unwrap_or(LocalServerKind::Custom),
                            root: b.clone(),
                            models,
                            online: Vec::new(),
                        });
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            Err(last_err.unwrap_or_else(|| LlmError::Network("no address tried".into())))
        }
    }
}

/// The look at a default port for a server that only speaks the `OpenAI` API: no key,
/// and only a model list or llama.cpp's own signs count.
async fn listed(
    http: &dyn HttpClient,
    root: &str,
    hint: LocalServerKind,
    timeout_ms: u64,
) -> Result<DiscoveredLocalServer, LlmError> {
    let bare = root.strip_suffix("/v1").unwrap_or(root);
    let v = get_json(http, &models_url(root), None, timeout_ms).await?;
    let mut models = data_infos(&v);
    let found = |kind, models| DiscoveredLocalServer {
        kind,
        root: root.to_owned(),
        models,
        online: Vec::new(),
    };
    let signed = signed_by(&v);
    if signed == Some(LocalServerKind::LlamaCpp) {
        enrich_llama_props(http, bare, &mut models, None, timeout_ms).await;
        return Ok(found(LocalServerKind::LlamaCpp, models));
    }
    // An unsigned list on a llama.cpp port may still be llama.cpp.
    if signed.is_none() && hint == LocalServerKind::LlamaCpp {
        let url = format!("{bare}/props?autoload=false");
        if let Ok(props) = get_json(http, &url, None, timeout_ms).await
            && props.get("default_generation_settings").is_some()
        {
            if let Some(n) = props_n_ctx(&props)
                && let [only] = models.as_mut_slice()
            {
                only.context_length = Some(n);
            }
            return Ok(found(LocalServerKind::LlamaCpp, models));
        }
    }
    if is_model_list(&v) {
        return Ok(found(signed.unwrap_or(LocalServerKind::Custom), models));
    }
    Err(LlmError::Unsupported("not a model server".into()))
}

/// The models at a loopback root whose server kind is already known (the settings
/// picker's refresh after discovery). See [`probe_local_server`].
///
/// # Errors
/// As [`probe_local_server`].
pub async fn list_local_models(
    http: &dyn HttpClient,
    root: &str,
    kind: LocalServerKind,
    api_key: Option<&str>,
    timeout_ms: u64,
) -> Result<Vec<LocalModelInfo>, LlmError> {
    Ok(probe_local_server(http, root, kind, api_key, timeout_ms)
        .await?
        .models)
}

/// Looks at every `(root, kind)` at once, all under one limit of `timeout_ms`, and returns
/// every server that answered, in the roots' order: no key, no note text, no model loaded
/// (llama.cpp identification never autoloads). The roots are the caller's to choose: the
/// app passes [`LOCAL_ROOTS`], tests pass fake servers on free ports. A root hinted
/// [`LocalServerKind::Custom`] is held to the same rule as the other default ports: only
/// a model list counts.
pub async fn discover_local_servers(
    http: &dyn HttpClient,
    roots: &[(String, LocalServerKind)],
    timeout_ms: u64,
) -> Vec<DiscoveredLocalServer> {
    let probes = roots.iter().map(|(root, kind)| async move {
        let root = root.trim_end_matches('/');
        match kind {
            LocalServerKind::Ollama | LocalServerKind::LmStudio => {
                probe(http, root, *kind, None, timeout_ms, true).await
            }
            _ => listed(&Until::new(http, timeout_ms), root, *kind, timeout_ms).await,
        }
    });
    futures::future::join_all(probes)
        .await
        .into_iter()
        .filter_map(Result::ok)
        .map(set_aside_online)
        .collect()
}

/// Google's list: `{"models": [{"name": "models/<id>", ...}]}` (chat models only).
fn google_ids(value: &Value) -> Vec<String> {
    let Some(items) = value.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|m| {
            m.get("supportedContentGenerationMethods")
                .and_then(Value::as_array)
                .is_none_or(|methods| {
                    methods
                        .iter()
                        .any(|x| x.as_str() == Some("generateContent"))
                })
        })
        .filter_map(|m| m.get("name").and_then(Value::as_str))
        .map(|name| name.strip_prefix("models/").unwrap_or(name).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use delu_ports::{HttpResponse, PortError, PortFuture};

    use super::*;

    /// A transport that answers one canned response and records the request.
    #[derive(Clone, Default)]
    struct Stub {
        seen: Arc<Mutex<Option<HttpRequest>>>,
        status: u16,
        body: String,
        fail: Option<String>,
    }

    impl Stub {
        fn ok(body: &str) -> Self {
            Self {
                status: 200,
                body: body.to_owned(),
                ..Self::default()
            }
        }
    }

    impl HttpClient for Stub {
        fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            *self.seen.lock().expect("lock") = Some(request);
            if let Some(msg) = &self.fail {
                let msg = msg.clone();
                return Box::pin(async move { Err(PortError::Io(msg)) });
            }
            let response = HttpResponse {
                status: self.status,
                headers: Vec::new(),
                body: self.body.clone().into_bytes(),
            };
            Box::pin(async move { Ok(response) })
        }

        fn send_with_progress(
            &self,
            request: HttpRequest,
            _reporter: delu_ports::ProgressReporter,
        ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            self.send(request)
        }
    }

    fn config(provider: ProviderKind) -> ProviderConfig {
        ProviderConfig::new(provider, "m")
    }

    #[test]
    fn openai_shape_and_bearer_header() {
        let stub = Stub::ok(r#"{"data":[{"id":"gpt-x"},{"id":"gpt-y"},{"id":"gpt-x"}]}"#);
        let out = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::OpenAi),
            &Auth::api_key("sk-test"),
        ))
        .expect("listed");
        assert_eq!(out, ["gpt-x", "gpt-y"], "deduped, order kept");
        let sent = stub.seen.lock().expect("lock").clone().expect("sent");
        assert_eq!(sent.url, "https://api.openai.com/v1/models");
        assert_eq!(sent.header_value("authorization"), Some("Bearer sk-test"));
    }

    #[test]
    fn anthropic_uses_its_key_headers() {
        let stub = Stub::ok(r#"{"data":[{"id":"claude-x"}]}"#);
        let out = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::Anthropic),
            &Auth::api_key("sk-ant"),
        ))
        .expect("listed");
        assert_eq!(out, ["claude-x"]);
        let sent = stub.seen.lock().expect("lock").clone().expect("sent");
        assert_eq!(sent.url, "https://api.anthropic.com/v1/models");
        assert_eq!(sent.header_value("x-api-key"), Some("sk-ant"));
        assert!(sent.header_value("anthropic-version").is_some());
        // Browsers must opt in explicitly or Anthropic's CORS preflight
        // refuses the request before the API answers (beta.2 QA 2).
        #[cfg(target_family = "wasm")]
        assert_eq!(
            sent.header_value("anthropic-dangerous-direct-browser-access"),
            Some("true")
        );
    }

    #[test]
    fn anthropic_browser_blocked_org_is_unchecked_not_refused() {
        // An organization that blocks browser requests answers 401 with this
        // message even for a valid key; the check reports it as a
        // network-shaped failure (unchecked on the web), never a refusal.
        let stub = Stub {
            status: 401,
            body: r#"{"type":"error","error":{"type":"authentication_error","message":"CORS requests are not allowed for this Organization. Please use the API directly."}}"#
                .to_owned(),
            ..Stub::default()
        };
        let err = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::Anthropic),
            &Auth::api_key("sk-ant-valid"),
        ))
        .expect_err("blocked organization");
        assert!(matches!(err, LlmError::Network(_)), "{err:?}");
        assert_ne!(err, LlmError::KeyRefused);
    }

    #[test]
    fn google_strips_the_prefix_and_keeps_chat_models() {
        let stub = Stub::ok(
            r#"{"models":[
                {"name":"models/gemini-x","supportedContentGenerationMethods":["generateContent"]},
                {"name":"models/embed-y","supportedContentGenerationMethods":["embedContent"]}]}"#,
        );
        let out = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::Google),
            &Auth::api_key("gk"),
        ))
        .expect("listed");
        assert_eq!(out, ["gemini-x"]);
        let sent = stub.seen.lock().expect("lock").clone().expect("sent");
        assert_eq!(sent.header_value("x-goog-api-key"), Some("gk"));
    }

    #[test]
    fn ollama_needs_no_key_and_lists_locally() {
        let stub = Stub::ok(r#"{"data":[{"id":"llama3.1:8b"}]}"#);
        let out = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::Ollama),
            &Auth::default(),
        ))
        .expect("listed");
        assert_eq!(out, ["llama3.1:8b"]);
        let sent = stub.seen.lock().expect("lock").clone().expect("sent");
        assert_eq!(sent.url, "http://127.0.0.1:11434/v1/models");
    }

    #[test]
    fn a_keyed_provider_without_a_key_is_auth_and_chatgpt_is_unsupported() {
        let stub = Stub::ok("{}");
        let err = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::OpenAi),
            &Auth::default(),
        ))
        .expect_err("no key");
        assert_eq!(err, LlmError::Auth);
        let err = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::OpenAiChatGpt),
            &Auth::bearer("tok"),
        ))
        .expect_err("no list endpoint");
        assert!(matches!(err, LlmError::Unsupported(_)), "{err:?}");
    }

    #[test]
    fn http_failures_map_to_errors() {
        let stub = Stub {
            status: 503,
            ..Stub::ok("{}")
        };
        let err = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::OpenAi),
            &Auth::api_key("k"),
        ))
        .expect_err("5xx");
        assert_eq!(err, LlmError::Unavailable { status: 503 });
        let stub = Stub {
            status: 401,
            ..Stub::ok("{}")
        };
        let err = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::OpenAi),
            &Auth::api_key("bad"),
        ))
        .expect_err("401");
        assert_eq!(err, LlmError::KeyRefused);
    }

    #[test]
    fn a_remote_http_endpoint_is_refused_before_any_call() {
        let stub = Stub::ok(r#"{"data":[{"id":"x"}]}"#);
        let mut auth = Auth::api_key("k");
        auth.base_url = Some("http://api.example.com/v1".to_owned());
        let err =
            futures::executor::block_on(list_models(&stub, &config(ProviderKind::OpenAi), &auth))
                .expect_err("plain http to a remote host");
        assert!(matches!(err, LlmError::Unsupported(_)), "{err:?}");
        assert!(
            stub.seen.lock().expect("lock").is_none(),
            "nothing was sent"
        );
    }

    #[test]
    fn opencode_lists_chat_models_from_the_console_endpoint() {
        let stub = Stub::ok(
            r#"{"data":[
                {"id":"muse-ember-1.1-free","type":"chat"},
                {"id":"jev-1.14","type":"decision"},
                {"id":"gpt-image-x","type":"image"},
                {"id":"deepseek-v4.1-flash","type":"chat"}]}"#,
        );
        let out = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::OpenCode),
            &Auth::api_key("oc_sk_test"),
        ))
        .expect("listed");
        assert_eq!(out, ["muse-ember-1.1-free", "deepseek-v4.1-flash"]);
        let sent = stub.seen.lock().expect("lock").clone().expect("sent");
        assert_eq!(sent.url, "https://opencode.ai/inference/v1/models");
        assert_eq!(
            sent.header_value("authorization"),
            Some("Bearer oc_sk_test")
        );
    }

    #[test]
    fn opencode_go_list_reads_the_go_endpoint() {
        let stub = Stub::ok(
            r#"{"data":[{"id":"hy4-flash","type":"chat"},{"id":"jev-1.14","type":"decision"}]}"#,
        );
        let out = futures::executor::block_on(list_opencode_go_models(
            &stub,
            &Auth::api_key("oc_sk_test"),
        ))
        .expect("listed");
        assert_eq!(out, ["hy4-flash"]);
        let sent = stub.seen.lock().expect("lock").clone().expect("sent");
        assert_eq!(sent.url, "https://opencode.ai/inference/go/v1/models");
    }

    fn check(stub: &Stub, provider: ProviderKind) -> Result<Vec<String>, KeyCheckError> {
        futures::executor::block_on(check_key(
            stub,
            &config(provider),
            &Auth::api_key("sk-test"),
        ))
    }

    fn url(stub: &Stub) -> String {
        stub.seen
            .lock()
            .expect("lock")
            .as_ref()
            .expect("a request")
            .url
            .clone()
    }

    /// OpenRouter's model list is public, so only `/key` can turn a key down.
    #[test]
    fn openrouter_key_is_asked_about_before_the_public_list() {
        let refused = Stub {
            status: 401,
            ..Stub::default()
        };
        assert_eq!(
            check(&refused, ProviderKind::OpenRouter),
            Err(KeyCheckError::Refused)
        );
        assert_eq!(url(&refused), "https://openrouter.ai/api/v1/key");
        let works = Stub::ok(r#"{"data":[{"id":"a/b"}]}"#);
        assert_eq!(
            check(&works, ProviderKind::OpenRouter),
            Ok(vec!["a/b".to_owned()])
        );
        assert_eq!(url(&works), "https://openrouter.ai/api/v1/models");
    }

    #[test]
    fn openrouter_lists_only_models_that_take_the_request() {
        let stub = Stub::ok(
            r#"{"data":[
                {"id":"a/full:free","supported_parameters":["reasoning","structured_outputs"]},
                {"id":"a/json","supported_parameters":["reasoning","response_format"]},
                {"id":"a/no-schema","supported_parameters":["reasoning"]},
                {"id":"a/no-reasoning","supported_parameters":["structured_outputs"]},
                {"id":"a/unsaid"}]}"#,
        );
        assert_eq!(
            check(&stub, ProviderKind::OpenRouter),
            Ok(["a/full:free", "a/json", "a/unsaid"]
                .map(str::to_owned)
                .to_vec())
        );
    }

    #[test]
    fn google_refuses_an_unknown_key_with_a_400() {
        let stub = Stub {
            status: 400,
            body: r#"{"error":{"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}"#.to_owned(),
            ..Stub::default()
        };
        assert_eq!(
            check(&stub, ProviderKind::Google),
            Err(KeyCheckError::Refused)
        );
    }

    #[test]
    fn check_key_works_returns_the_models() {
        let stub = Stub::ok(r#"{"data":[{"id":"gpt-x"}]}"#);
        assert_eq!(
            check(&stub, ProviderKind::OpenAi),
            Ok(vec!["gpt-x".to_owned()])
        );
    }

    #[test]
    fn check_key_refused_is_the_refused_key_answer() {
        // Native sees the status itself: 401 and 403 both refuse the key,
        // for every keyed provider (spec section 4.2).
        for (provider, status) in [
            (ProviderKind::Anthropic, 401),
            (ProviderKind::OpenAi, 401),
            (ProviderKind::OpenAi, 403),
            (ProviderKind::OpenCodeGo, 403),
        ] {
            let stub = Stub {
                status,
                ..Stub::default()
            };
            assert_eq!(
                check(&stub, provider.clone()),
                Err(KeyCheckError::Refused),
                "{provider:?} {status}"
            );
        }
        // Any other 4xx is the provider turning the check down, not a refusal
        // of the key and not a malformed answer.
        let stub = Stub {
            status: 400,
            ..Stub::default()
        };
        assert!(matches!(
            check(&stub, ProviderKind::OpenAi),
            Err(KeyCheckError::Other(_))
        ));
    }

    #[test]
    fn check_key_no_network_and_timeout_are_distinct() {
        let down = Stub {
            fail: Some("dns failure: name not resolved".into()),
            ..Stub::default()
        };
        assert_eq!(
            check(&down, ProviderKind::OpenAi),
            Err(KeyCheckError::NoNetwork)
        );
        let slow = Stub {
            fail: Some("operation timed out".into()),
            ..Stub::default()
        };
        assert_eq!(
            check(&slow, ProviderKind::OpenAi),
            Err(KeyCheckError::TimedOut)
        );
    }

    #[test]
    fn opencode_go_list_uses_the_published_go_endpoint() {
        let stub = Stub::ok(r#"{"data":[{"id":"deepseek-v4.1-flash"}]}"#);
        let out = futures::executor::block_on(list_models(
            &stub,
            &config(ProviderKind::OpenCodeGo),
            &Auth::api_key("oc_sk_test"),
        ))
        .expect("listed");
        assert_eq!(out, ["deepseek-v4.1-flash"]);
        let sent = stub.seen.lock().expect("lock").clone().expect("sent");
        assert_eq!(sent.url, "https://opencode.ai/inference/go/v1/models");
        assert_eq!(
            sent.header_value("authorization"),
            Some("Bearer oc_sk_test")
        );
    }

    #[test]
    fn check_key_empty_list_is_unconfirmed_not_works() {
        // 200 + empty data: not a confirmation, and not a refusal either —
        // the key is saved but cannot be confirmed (a workspace that cannot
        // use the service lists no models).
        let stub = Stub::ok(r#"{"data":[]}"#);
        assert_eq!(
            check(&stub, ProviderKind::OpenAi),
            Err(KeyCheckError::Unconfirmed)
        );
        assert_eq!(
            check(&stub, ProviderKind::OpenCodeGo),
            Err(KeyCheckError::Unconfirmed)
        );
        // Google's shape empties the same way.
        let google = Stub::ok(r#"{"models":[]}"#);
        assert_eq!(
            check(&google, ProviderKind::Google),
            Err(KeyCheckError::Unconfirmed)
        );
    }

    #[test]
    fn check_key_unavailable_on_a_server_error() {
        let stub = Stub {
            status: 503,
            ..Stub::default()
        };
        assert_eq!(
            check(&stub, ProviderKind::OpenAi),
            Err(KeyCheckError::Unavailable)
        );
    }

    /// Answers by URL shape: (needle, status, body) routes, first match wins; 404 rest.
    #[derive(Default)]
    struct Router {
        seen: Arc<Mutex<Vec<String>>>,
        routes: Vec<(&'static str, u16, &'static str)>,
    }

    impl Router {
        fn new(routes: Vec<(&'static str, u16, &'static str)>) -> Self {
            Self {
                routes,
                ..Self::default()
            }
        }
    }

    impl HttpClient for Router {
        fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            self.seen.lock().expect("lock").push(request.url.clone());
            let (status, body) = self
                .routes
                .iter()
                .find(|(needle, _, _)| request.url.contains(needle))
                .map_or((404, "{}"), |(_, s, b)| (*s, *b));
            Box::pin(async move {
                Ok(HttpResponse {
                    status,
                    headers: Vec::new(),
                    body: body.as_bytes().to_vec(),
                })
            })
        }

        fn send_with_progress(
            &self,
            request: HttpRequest,
            _reporter: delu_ports::ProgressReporter,
        ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            self.send(request)
        }
    }

    #[test]
    fn ollama_probe_reads_ids_and_sizes_from_tags() {
        let http = Router::new(vec![(
            "/api/tags",
            200,
            r#"{"models":[{"name":"llama3.1:8b","size":4661222400},{"name":"qwen2.5:7b","size":4683074250}]}"#,
        )]);
        let found = futures::executor::block_on(probe_local_server(
            &http,
            OLLAMA_ROOT,
            LocalServerKind::Ollama,
            None,
            1_500,
        ))
        .expect("found");
        assert_eq!(found.kind, LocalServerKind::Ollama);
        assert_eq!(
            found.models,
            [
                LocalModelInfo {
                    id: "llama3.1:8b".into(),
                    size_bytes: Some(4_661_222_400),
                    context_length: None,
                    chat: None,
                },
                LocalModelInfo {
                    id: "qwen2.5:7b".into(),
                    size_bytes: Some(4_683_074_250),
                    context_length: None,
                    chat: None,
                },
            ]
        );
    }

    #[test]
    fn an_answered_empty_list_is_found_with_no_models() {
        let http = Router::new(vec![("/api/tags", 200, r#"{"models":[]}"#)]);
        let found = futures::executor::block_on(probe_local_server(
            &http,
            OLLAMA_ROOT,
            LocalServerKind::Ollama,
            None,
            1_500,
        ))
        .expect("found");
        assert_eq!(found.models, Vec::<LocalModelInfo>::new());
    }

    #[test]
    fn lmstudio_probe_merges_the_loaded_window_not_the_maximum() {
        // The v1 REST list comes first (first match wins): the loaded
        // instance's window (8192) is the window in use, never the maximum
        // (32768) beside it.
        let http = Router::new(vec![
            (
                "/api/v1/models",
                200,
                r#"{"models":[{"type":"llm","key":"qwen2.5-7b","size_bytes":4683074250,"loaded_instances":[{"id":"qwen2.5-7b","config":{"context_length":8192}}],"max_context_length":32768}]}"#,
            ),
            (
                "/v1/models",
                200,
                r#"{"data":[{"id":"qwen2.5-7b"},{"id":"llama-3.1-8b"}]}"#,
            ),
        ]);
        let http = Arc::new(http);
        let found = futures::executor::block_on(probe_local_server(
            &*http,
            LMSTUDIO_ROOT,
            LocalServerKind::LmStudio,
            None,
            1_500,
        ))
        .expect("found");
        assert_eq!(found.kind, LocalServerKind::LmStudio);
        assert_eq!(found.models.len(), 2);
        assert_eq!(found.models[0].context_length, Some(8_192), "loaded window");
        assert_eq!(found.models[1].context_length, None);
    }

    #[test]
    fn lmstudio_probe_falls_back_to_the_v0_maximum_only() {
        // No v1 list: the v0 maximum must not become the window in use.
        let http = Router::new(vec![
            (
                "/api/v0/models",
                200,
                r#"{"data":[{"id":"qwen2.5-7b","max_context_length":32768}]}"#,
            ),
            ("/v1/models", 200, r#"{"data":[{"id":"qwen2.5-7b"}]}"#),
        ]);
        let http = Arc::new(http);
        let found = futures::executor::block_on(probe_local_server(
            &*http,
            LMSTUDIO_ROOT,
            LocalServerKind::LmStudio,
            None,
            1_500,
        ))
        .expect("found");
        assert_eq!(
            found.models[0].context_length, None,
            "maximum is not the window"
        );
    }

    /// H2: text among the outputs is not proof of chat (a reranker has it too); no
    /// text output is proof of none.
    #[test]
    fn only_what_the_server_says_decides_whether_a_model_chats() {
        let cards = serde_json::json!({"data": [
            {"id": "plain", "architecture": {"output_modalities": ["text"]}},
            {"id": "ranker", "type": "reranker", "architecture": {"output_modalities": ["text"]}},
            {"id": "vectors", "architecture": {"output_modalities": ["embeddings"]}},
            {"id": "chat", "type": "llm"},
        ]});
        let models = data_infos(&cards);
        let said: Vec<Option<bool>> = models.iter().map(|m| m.chat).collect();
        assert_eq!(said, [None, Some(false), Some(false), Some(true)]);
        let mut offered = models;
        retain_chat_models(&mut offered);
        let ids: Vec<&str> = offered.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["plain", "chat"]);
    }

    #[test]
    fn custom_probe_falls_back_to_the_openai_shape() {
        let http = Router::new(vec![(
            "/v1/models",
            200,
            r#"{"data":[{"id":"local-model"}]}"#,
        )]);
        let found = futures::executor::block_on(probe_local_server(
            &http,
            "http://127.0.0.1:8080/v1",
            LocalServerKind::Custom,
            None,
            1_500,
        ))
        .expect("found");
        assert_eq!(found.kind, LocalServerKind::Custom);
        assert_eq!(found.models[0].id, "local-model");
        // Candidate order (F7): the address as typed first, then with
        // `/v1` removed; the models list is read under the typed root.
        let seen = http.seen.lock().expect("lock");
        assert_eq!(seen[0], "http://127.0.0.1:8080/v1/api/tags");
        assert_eq!(seen[1], "http://127.0.0.1:8080/api/tags");
        assert_eq!(seen[2], "http://127.0.0.1:8080/v1/models");
    }

    #[test]
    fn discovery_asks_every_default_port_and_finds_nothing_there() {
        let http = Router::new(vec![]);
        let roots: Vec<(String, LocalServerKind)> = LOCAL_ROOTS
            .iter()
            .map(|(root, kind)| ((*root).to_owned(), *kind))
            .collect();
        let found = futures::executor::block_on(discover_local_servers(&http, &roots, 200));
        assert_eq!(found, Vec::new());
        let seen = http.seen.lock().expect("lock");
        for port in [
            "11434", "1234", "9931", "8080", "8000", "5001", "5000", "4891", "12434",
        ] {
            assert!(
                seen.iter()
                    .any(|u| u.contains(&format!("127.0.0.1:{port}/"))),
                "{port} was not asked: {seen:?}"
            );
        }
    }

    #[test]
    fn a_redirect_answer_is_not_a_found_server() {
        // The probe client never follows redirects (NativeHttp), so a 302 here is a
        // refused shape, never a pass-through to another host.
        let http = Router::new(vec![("/api/tags", 302, "")]);
        let err = futures::executor::block_on(probe_local_server(
            &http,
            OLLAMA_ROOT,
            LocalServerKind::Ollama,
            None,
            1_500,
        ));
        assert!(err.is_err(), "{err:?}");
    }
}
