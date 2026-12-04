//! The Rust side of the AI harness contract (see `packages/ai-harness/README.md`).
//!
//! Every platform runs the same JavaScript module (the Vercel AI SDK harness): the web build
//! calls it through wasm-bindgen, native hosts through an embedded JS engine. This module only
//! encodes our [`CompletionRequest`] and credentials into the module's JSON, and decodes its
//! answer back into a [`CompletionResponse`] or an [`LlmError`]. The transport (how the JSON
//! string reaches the module) is a one-method trait the host implements.

use delu_ports::SecretValue;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::client::{
    CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, ProviderKind,
};
use crate::usage::Usage;

/// What the harness needs to sign the request. `Debug` never shows a secret.
#[derive(Clone, Debug, Default)]
pub struct HarnessAuth {
    /// API key (every provider except the ChatGPT plan).
    pub api_key: Option<SecretValue>,
    /// OAuth access token (the ChatGPT plan).
    pub bearer: Option<SecretValue>,
    /// Endpoint override.
    pub base_url: Option<String>,
    /// Extra HTTP headers.
    pub extra_headers: Vec<(String, String)>,
}

impl HarnessAuth {
    /// An API-key credential.
    pub fn api_key(key: impl Into<String>) -> Self {
        Self {
            api_key: Some(SecretValue::new(key)),
            ..Self::default()
        }
    }

    /// An OAuth bearer credential.
    pub fn bearer(token: impl Into<String>) -> Self {
        Self {
            bearer: Some(SecretValue::new(token)),
            ..Self::default()
        }
    }
}

/// Encodes the argument of the harness's `run` function.
///
/// # Errors
/// [`LlmError::Unsupported`] when the request cannot be serialised.
///
/// ```
/// use delu_ai::{CompletionRequest, HarnessAuth, Message, ModelRef, ProviderKind, Role, encode_harness_request};
/// let req = CompletionRequest::new(
///     ModelRef { provider: ProviderKind::Anthropic, model: "claude-haiku-5-5".into() },
///     "rules",
///     vec![Message::text(Role::User, "hi")],
/// );
/// let json = encode_harness_request(&req, &HarnessAuth::api_key("sk-x"))?;
/// assert!(json.contains("\"api_key\":\"sk-x\""));
/// assert!(json.contains("\"type\":\"anthropic\""));
/// # Ok::<(), delu_ai::LlmError>(())
/// ```
pub fn encode_harness_request(
    req: &CompletionRequest,
    auth: &HarnessAuth,
) -> Result<String, LlmError> {
    let request = serde_json::to_value(req).map_err(|e| LlmError::Unsupported(e.to_string()))?;
    let headers: serde_json::Map<String, Value> = auth
        .extra_headers
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    let env = json!({
        "request": request,
        "auth": {
            "api_key": auth.api_key.as_ref().map(SecretValue::expose),
            "bearer": auth.bearer.as_ref().map(SecretValue::expose),
            "base_url": auth.base_url,
            "extra_headers": headers,
        }
    });
    Ok(env.to_string())
}

#[derive(Deserialize)]
struct WireError {
    kind: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    retry_after_ms: Option<u64>,
}

#[derive(Deserialize)]
struct WireResponse {
    ok: bool,
    #[serde(default)]
    text: String,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    error: Option<WireError>,
}

/// Decodes the string the harness's `run` function resolved to.
///
/// # Errors
/// The matching [`LlmError`] for `{"ok":false}` answers, and
/// [`LlmError::InvalidResponse`] for anything unreadable.
///
/// ```
/// use delu_ai::{LlmError, decode_harness_response};
/// let ok = decode_harness_response(r#"{"ok":true,"text":"{}","usage":{"input":1,"cache_read":0,"cache_write":0,"cache_write_1h":0,"output":2,"reasoning":0,"reported_cost":null}}"#)?;
/// assert_eq!(ok.usage.output, 2);
/// let err = decode_harness_response(r#"{"ok":false,"error":{"kind":"rate_limited","message":"slow","status":429,"retry_after_ms":2000}}"#);
/// assert_eq!(err, Err(LlmError::RateLimited { retry_after_ms: Some(2000) }));
/// # Ok::<(), LlmError>(())
/// ```
pub fn decode_harness_response(json: &str) -> Result<CompletionResponse, LlmError> {
    let w: WireResponse = serde_json::from_str(json)
        .map_err(|e| LlmError::InvalidResponse(format!("harness reply: {e}")))?;
    if w.ok {
        return Ok(CompletionResponse {
            text: w.text,
            usage: w.usage.unwrap_or_default(),
        });
    }
    let Some(e) = w.error else {
        return Err(LlmError::InvalidResponse(
            "harness reply had no error detail".into(),
        ));
    };
    Err(match e.kind.as_str() {
        "network" => LlmError::Network(e.message),
        "auth" => LlmError::Auth,
        "rate_limited" => LlmError::RateLimited {
            retry_after_ms: e.retry_after_ms,
        },
        "unavailable" => LlmError::Unavailable {
            status: e.status.unwrap_or(0),
        },
        "quota_exceeded" => LlmError::QuotaExceeded(e.message),
        "truncated" => LlmError::Truncated,
        "unsupported" => LlmError::Unsupported(e.message),
        _ => LlmError::InvalidResponse(e.message),
    })
}

/// How a host reaches the harness module: hand it the request JSON, get the answer JSON.
/// The web build implements this with a wasm-bindgen call; native hosts with an embedded engine.
pub trait HarnessTransport {
    /// Calls `run(requestJson, host)` and resolves to its string result.
    ///
    /// # Errors
    /// [`LlmError::Network`] when the module could not be called at all (the module itself
    /// reports failures inside its JSON).
    fn run(&self, request_json: String) -> LlmFuture<'_, Result<String, LlmError>>;
}

/// An [`LlmClient`] that runs requests through the harness module.
///
/// ```
/// use delu_ai::*;
/// use futures::executor::block_on;
/// struct Canned;
/// impl HarnessTransport for Canned {
///     fn run(&self, _json: String) -> LlmFuture<'_, Result<String, LlmError>> {
///         Box::pin(async { Ok(r#"{"ok":true,"text":"{}","usage":{"input":3,"cache_read":0,"cache_write":0,"cache_write_1h":0,"output":1,"reasoning":0,"reported_cost":null}}"#.to_owned()) })
///     }
/// }
/// let client = HarnessClient::new(Canned, HarnessAuth::api_key("k"));
/// let req = CompletionRequest::new(
///     ModelRef { provider: ProviderKind::OpenAi, model: "gpt-6.1-terra".into() },
///     "rules",
///     vec![Message::text(Role::User, "hi")],
/// );
/// assert_eq!(block_on(client.complete(req)).unwrap().usage.input, 3);
/// ```
#[derive(Debug)]
pub struct HarnessClient<T> {
    transport: T,
    auth: HarnessAuth,
}

impl<T: HarnessTransport> HarnessClient<T> {
    /// A client over `transport` that signs every request with `auth`.
    pub fn new(transport: T, auth: HarnessAuth) -> Self {
        Self { transport, auth }
    }

    /// Replaces the credential (after an OAuth refresh).
    pub fn set_auth(&mut self, auth: HarnessAuth) {
        self.auth = auth;
    }
}

impl<T: HarnessTransport> LlmClient for HarnessClient<T> {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        let json = match encode_harness_request(&req, &self.auth) {
            Ok(j) => j,
            Err(e) => return Box::pin(std::future::ready(Err(e))),
        };
        let call = self.transport.run(json);
        Box::pin(async move { decode_harness_response(&call.await?) })
    }
}

/// Providers that cannot be offered without credentials of a particular shape.
pub fn needs_bearer(provider: &ProviderKind) -> bool {
    matches!(provider, ProviderKind::OpenAiChatGpt)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use futures::executor::block_on;

    use super::*;
    use crate::client::{Message, ModelRef, Role};

    const CONTRACT: &str = include_str!("../../../packages/ai-harness/fixtures/request.json");

    fn req(p: ProviderKind) -> CompletionRequest {
        CompletionRequest::new(
            ModelRef {
                provider: p,
                model: "m".into(),
            },
            "rules",
            vec![Message::text(Role::User, "hi")],
        )
    }

    #[test]
    fn the_contract_fixture_round_trips_through_our_types() {
        let parsed: CompletionRequest = serde_json::from_str(CONTRACT).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            serde_json::from_str::<Value>(CONTRACT).unwrap()
        );
        assert_eq!(parsed.breakpoint_count(), 2);
        assert_eq!(
            parsed.session_key.as_ref().map(crate::SessionKey::as_str),
            Some("delu-0123456789abcdef")
        );
    }

    #[test]
    fn provider_tags_match_the_module_names() {
        for (p, tag) in [
            (ProviderKind::Anthropic, "anthropic"),
            (ProviderKind::OpenAi, "open_ai"),
            (ProviderKind::OpenAiChatGpt, "open_ai_chat_gpt"),
            (ProviderKind::OpenRouter, "open_router"),
            (ProviderKind::OpenCodeGo, "open_code_go"),
            (ProviderKind::VercelAiGateway, "vercel_ai_gateway"),
            (ProviderKind::Google, "google"),
            (ProviderKind::Ollama, "ollama"),
            (ProviderKind::LmStudio, "lm_studio"),
            (
                ProviderKind::OpenAiCompatible {
                    base_url: "http://x".into(),
                },
                "open_ai_compatible",
            ),
        ] {
            let v: Value = serde_json::from_str(
                &encode_harness_request(&req(p), &HarnessAuth::default()).unwrap(),
            )
            .unwrap();
            assert_eq!(v["request"]["model"]["provider"]["type"], tag);
        }
    }

    #[test]
    fn encodes_credentials_and_cache_marks() {
        let mut r = req(ProviderKind::Anthropic);
        r.system_cache = Some(crate::CacheTtl::OneHour);
        let auth = HarnessAuth {
            base_url: Some("https://proxy".into()),
            extra_headers: vec![("x-a".into(), "1".into())],
            ..HarnessAuth::api_key("sk-1")
        };
        let v: Value = serde_json::from_str(&encode_harness_request(&r, &auth).unwrap()).unwrap();
        assert_eq!(v["auth"]["api_key"], "sk-1");
        assert_eq!(v["auth"]["bearer"], Value::Null);
        assert_eq!(v["auth"]["base_url"], "https://proxy");
        assert_eq!(v["auth"]["extra_headers"]["x-a"], "1");
        assert_eq!(v["request"]["system_cache"], "one_hour");
        assert_eq!(v["request"]["temperature"], Value::Null);
        assert_eq!(v["request"]["thinking"], "off");
    }

    #[test]
    fn auth_debug_hides_secrets() {
        let d = format!("{:?}", HarnessAuth::bearer("tok-secret"));
        assert!(!d.contains("tok-secret"));
    }

    #[test]
    fn decodes_every_error_kind() {
        let err = |kind: &str| {
            decode_harness_response(&format!(
                r#"{{"ok":false,"error":{{"kind":"{kind}","message":"m","status":529,"retry_after_ms":7}}}}"#
            ))
            .unwrap_err()
        };
        assert_eq!(err("network"), LlmError::Network("m".into()));
        assert_eq!(err("auth"), LlmError::Auth);
        assert_eq!(
            err("rate_limited"),
            LlmError::RateLimited {
                retry_after_ms: Some(7)
            }
        );
        assert_eq!(err("unavailable"), LlmError::Unavailable { status: 529 });
        assert_eq!(err("quota_exceeded"), LlmError::QuotaExceeded("m".into()));
        assert_eq!(err("truncated"), LlmError::Truncated);
        assert_eq!(err("unsupported"), LlmError::Unsupported("m".into()));
        assert_eq!(
            err("invalid_response"),
            LlmError::InvalidResponse("m".into())
        );
        assert_eq!(
            err("from_the_future"),
            LlmError::InvalidResponse("m".into())
        );
    }

    #[test]
    fn rejects_unreadable_replies() {
        for bad in ["", "null", "{}", "[]", r#"{"ok":false}"#, "not json"] {
            assert!(
                matches!(
                    decode_harness_response(bad),
                    Err(LlmError::InvalidResponse(_))
                ),
                "{bad:?}"
            );
        }
        let ok = decode_harness_response(r#"{"ok":true,"text":"t"}"#).unwrap();
        assert_eq!((ok.text.as_str(), ok.usage), ("t", Usage::default()));
    }

    #[test]
    fn decodes_usage_with_reported_cost() {
        let r = decode_harness_response(
            r#"{"ok":true,"text":"{}","usage":{"input":1,"cache_read":2,"cache_write":3,"cache_write_1h":1,"output":4,"reasoning":1,"reported_cost":530}}"#,
        )
        .unwrap();
        assert_eq!(r.usage.cache_write_1h, 1);
        assert_eq!(r.usage.reported_cost, Some(crate::MicroUsd(530)));
    }

    struct Spy(Mutex<Vec<String>>, String);
    impl HarnessTransport for Spy {
        fn run(&self, json: String) -> LlmFuture<'_, Result<String, LlmError>> {
            self.0.lock().unwrap().push(json);
            let out = self.1.clone();
            Box::pin(async move {
                if out.is_empty() {
                    Err(LlmError::Network("no engine".into()))
                } else {
                    Ok(out)
                }
            })
        }
    }

    #[test]
    fn client_encodes_calls_and_decodes() {
        let spy = Spy(Mutex::default(), r#"{"ok":true,"text":"hello","usage":{"input":1,"cache_read":0,"cache_write":0,"cache_write_1h":0,"output":1,"reasoning":0,"reported_cost":null}}"#.into());
        let mut c = HarnessClient::new(spy, HarnessAuth::api_key("k1"));
        assert_eq!(
            block_on(c.complete(req(ProviderKind::OpenAi)))
                .unwrap()
                .text,
            "hello"
        );
        c.set_auth(HarnessAuth::bearer("t2"));
        block_on(c.complete(req(ProviderKind::OpenAiChatGpt))).unwrap();
        let sent = c.transport.0.lock().unwrap().clone();
        assert!(sent[0].contains("\"api_key\":\"k1\""));
        assert!(sent[1].contains("\"bearer\":\"t2\""));
        assert!(needs_bearer(&ProviderKind::OpenAiChatGpt) && !needs_bearer(&ProviderKind::OpenAi));
    }

    #[test]
    fn transport_failure_is_returned() {
        let c = HarnessClient::new(Spy(Mutex::default(), String::new()), HarnessAuth::default());
        assert_eq!(
            block_on(c.complete(req(ProviderKind::Ollama))),
            Err(LlmError::Network("no engine".into()))
        );
    }
}
