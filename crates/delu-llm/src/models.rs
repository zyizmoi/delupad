//! The live model list (`GET /models`) each provider offers, for the model picker.
//!
//! One GET per picker open, to the provider the user already picked, with the key they
//! already entered: no note text is sent. The picker falls back to the bundled snapshot
//! (`delu_ai::bundled_catalogue`) when this fails. The ChatGPT subscription has no list
//! endpoint here and answers [`LlmError::Unsupported`].

use delu_ai::{LlmError, ProviderConfig, ProviderKind};
use delu_ports::{HttpClient, HttpMethod, HttpRequest, HttpResponse};
use serde_json::Value;

use crate::auth::Auth;

/// How long a model-list call may take.
const TIMEOUT_MS: u64 = 15_000;
/// The most ids one picker menu can usefully show from one feed.
const MAX_MODELS: usize = 200;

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
        return Err(LlmError::Auth);
    }
    if !response.is_success() {
        return Err(LlmError::ProviderRefused {
            status: response.status,
        });
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|e| LlmError::InvalidResponse(e.to_string()))?;
    let ids = if parse_google {
        google_ids(&value)
    } else if matches!(provider, ProviderKind::OpenCode) {
        chat_data_ids(&value)
    } else {
        data_ids(&value)
    };
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
        if out.len() >= MAX_MODELS {
            break;
        }
    }
    Ok(out)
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
            LlmError::Auth => Self::Refused,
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
/// [`list_models`], classified for the settings page. Sends no note text and costs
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
    let ids = list_models(http, config, auth)
        .await
        .map_err(KeyCheckError::from)?;
    if ids.is_empty() {
        return Err(KeyCheckError::Unconfirmed);
    }
    Ok(ids)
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
        ProviderKind::Ollama => (join(base, "http://localhost:11434/v1", "/models"), false),
        ProviderKind::LmStudio => (join(base, "http://localhost:1234/v1", "/models"), false),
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
        return Err(LlmError::Auth);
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
        assert_ne!(err, LlmError::Auth);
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
        assert_eq!(sent.url, "http://localhost:11434/v1/models");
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
        assert_eq!(err, LlmError::Auth);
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
}
