//! rig errors and replies to the delu-ai vocabulary.

use delu_ai::{CompletionResponse, LlmError, ProviderKind};
use rig::completion::FinishReason;
use rig::error::ProviderError;
use rig_core as rig;

use crate::usage::UsageSpec;

/// Words in an error body that mean "a plan or spending limit", the same list as the JS harness.
/// The SIWC `subscription_sharing_*` codes are handled by exact code in [`map`] first:
/// they are not all limits, and each carries its own recovery (errors-and-recovery guide).
const QUOTA: [&str; 6] = [
    "insufficient_quota",
    "usage limit",
    "usage_limit",
    "quota",
    "credit balance",
    "billing",
];

/// The SIWC plan-usage error a body carries, when it names one exactly.
fn siwc_code(body_lower: &str) -> Option<&'static str> {
    [
        "subscription_sharing_usage_limit_exceeded",
        "subscription_sharing_usage_unavailable",
        "subscription_sharing_user_unavailable",
        "subscription_sharing_user_not_eligible",
        "subscription_sharing_unsupported_capability",
        "subscription_sharing_route_not_supported",
        "subscription_sharing_invalid_user",
        "chatpass_v2_scope_not_authorized",
        "chatpass_v2_invalid_authorization_context",
    ]
    .into_iter()
    .find(|code| body_lower.contains(code))
}

/// The status a reply really stands for: OpenRouter reports a failure that came
/// after it started answering inside a 200 (or status-less stream event) body, as
/// `error.code`.
fn effective_status(status: u16, body_lower: &str) -> u16 {
    if status != 0 && status != 200 {
        return status;
    }
    serde_json::from_str::<serde_json::Value>(body_lower)
        .ok()
        .and_then(|v| v.get("error").unwrap_or(&v).get("code")?.as_u64())
        .and_then(|c| u16::try_from(c).ok())
        .filter(|c| (400..600).contains(c))
        .unwrap_or(status)
}

/// Whether a 403 is a content filter's answer (OpenRouter's moderation metadata).
fn moderated(body_lower: &str) -> bool {
    ["flagged_input", "moderation", "content_policy"]
        .iter()
        .any(|w| body_lower.contains(w))
}

/// Google's words for a key it does not know.
pub(crate) fn google_bad_key(body_lower: &str) -> bool {
    body_lower.contains("api_key_invalid") || body_lower.contains("api key not valid")
}

fn retry_after_ms(h: Option<&http::HeaderMap>) -> Option<u64> {
    let h = h?;
    if let Some(ms) = h
        .get("retry-after-ms")
        .and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok())
    {
        return Some(ms);
    }
    let s: f64 = h.get("retry-after")?.to_str().ok()?.trim().parse().ok()?;
    Some(secs_to_ms(s))
}

// Reason: seconds to whole milliseconds; the value is clamped to be non-negative first.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn secs_to_ms(s: f64) -> u64 {
    (s.max(0.0) * 1000.0).round() as u64
}

/// A transport failure's message from a server on this computer, with one case rewritten: a TLS
/// certificate that cannot be checked (a self-signed local server, an
/// untrusted chain) gets its own plain sentence instead of the raw
/// client wording, so the app can say exactly that and nothing vaguer.
/// Every other message passes through untouched.
pub(crate) fn network_message(msg: String) -> String {
    if msg.to_ascii_lowercase().contains("certificate") {
        log::debug!("a local server's certificate failed: {msg}");
        "the certificate could not be checked".to_owned()
    } else {
        msg
    }
}

pub(crate) fn map(e: &ProviderError) -> LlmError {
    match e {
        ProviderError::InvalidAuthentication(_) => LlmError::KeyRefused,
        ProviderError::ProviderResponse(r) => {
            let body = r.body.to_lowercase();
            let status = effective_status(r.status.map_or(0, |s| s.as_u16()), &body);
            // Before the quota words: a moderation body echoes the person's
            // own flagged text.
            if status == 403 && moderated(&body) {
                return LlmError::InvalidResponse(delu_ai::BLOCKED_BY_PROVIDER.into());
            }
            // Google answers a key it does not know with 400, not 401.
            if google_bad_key(&body) && (400..=403).contains(&status) {
                return LlmError::KeyRefused;
            }
            // Out of credit (OpenRouter and Google both say 402), a key's own
            // spending limit (OpenRouter, 403) and the day's free requests
            // (OpenRouter, 429): waiting a moment does not help any of them.
            if status == 402
                || (status == 403 && body.contains("limit exceeded"))
                || (status == 429 && body.contains("free-models-per-day"))
            {
                return LlmError::QuotaExceeded(r.body.chars().take(300).collect());
            }
            // Google's per-minute limit speaks of "quota" but is only "slow down".
            if status == 429 && body.contains("perminute") {
                return LlmError::RateLimited {
                    retry_after_ms: retry_after_ms(r.headers.as_ref()),
                };
            }
            if status == 404 && body.contains("data policy") {
                return LlmError::Unsupported(delu_ai::DATA_POLICY_REFUSED.into());
            }
            if status == 404 && body.contains("requested parameters") {
                return LlmError::Unsupported("no endpoint takes these parameters".into());
            }
            // SIWC codes first, each with its documented recovery (never a sign-in loop
            // for an ineligible account; credentials preserved on 503s for backoff).
            match siwc_code(&body) {
                Some("subscription_sharing_usage_limit_exceeded") => {
                    return LlmError::QuotaExceeded(r.body.chars().take(300).collect());
                }
                Some(
                    "subscription_sharing_usage_unavailable"
                    | "subscription_sharing_user_unavailable",
                ) => {
                    return LlmError::Unavailable { status };
                }
                Some(
                    "subscription_sharing_user_not_eligible"
                    | "chatpass_v2_scope_not_authorized"
                    | "chatpass_v2_invalid_authorization_context",
                ) => {
                    return LlmError::PlanRefused(siwc_code(&body).unwrap_or_default().to_owned());
                }
                Some(
                    "subscription_sharing_unsupported_capability"
                    | "subscription_sharing_route_not_supported",
                ) => {
                    return LlmError::Unsupported(r.body.chars().take(300).collect());
                }
                Some("subscription_sharing_invalid_user") => return LlmError::Auth,
                _ => {}
            }
            if status != 401 && QUOTA.iter().any(|q| body.contains(q)) {
                return LlmError::QuotaExceeded(r.body.chars().take(300).collect());
            }
            // A 400 naming the schema field is the server refusing the
            // structured-output schema itself, kept apart from a generic
            // request refusal so only this one may be retried schema-less.
            if status == 400 && (body.contains("response_format") || body.contains("json_schema")) {
                return LlmError::SchemaRefused;
            }
            if status == 400
                && (body.contains("reasoning_effort")
                    || (body.contains("reasoning")
                        && (body.contains("not supported")
                            || body.contains("unsupported")
                            || body.contains("unknown"))))
            {
                return LlmError::ReasoningRefused;
            }
            match status {
                401 | 403 => LlmError::KeyRefused,
                429 => LlmError::RateLimited {
                    retry_after_ms: retry_after_ms(r.headers.as_ref()),
                },
                408 | 500..=599 => LlmError::Unavailable { status },
                // Any other 4xx is the provider turning the request down, not a
                // malformed answer: keep it typed apart from InvalidResponse so
                // no copy blames the model for the refusal.
                400..=499 => LlmError::ProviderRefused { status },
                _ => LlmError::InvalidResponse(r.body.chars().take(300).collect()),
            }
        }
        ProviderError::Http(_) | ProviderError::Stalled(_) | ProviderError::Truncated => {
            LlmError::Network(e.to_string())
        }
        ProviderError::UnsupportedOption(o) => LlmError::Unsupported(o.to_string()),
        ProviderError::Request(_) | ProviderError::Url(_) => LlmError::Unsupported(e.to_string()),
        _ => LlmError::InvalidResponse(e.to_string()),
    }
}

/// True when the provider refused the named model itself (withdrawn, renamed, or not offered on
/// this endpoint): a 404 whose body names the requested `model`, or a 400/403 whose body carries
/// the provider's own not-found words (a model the body merely names is not gone: a 400 about a
/// parameter the model does not support names it too). A bare 404 (a proxy or path miss) never
/// qualifies, so it surfaces as the error it is instead of silently retrying elsewhere. Callers
/// retry such a call once on a fallback model; ordinary auth/quota errors never qualify.
pub(crate) fn model_unavailable(e: &ProviderError, model: &str) -> bool {
    let ProviderError::ProviderResponse(r) = e else {
        return false;
    };
    let status = r.status.map_or(0, |s| s.as_u16());
    let body = r.body.to_lowercase();
    let named = !model.is_empty() && body.contains(&model.to_lowercase());
    if status == 404 {
        return named;
    }
    if status != 400 && status != 403 {
        return false;
    }
    [
        "model_not_found",
        "model not found",
        "model-not-found",
        "unknown model",
        "no such model",
        "model_unavailable",
        "model unavailable",
        "model not available",
        "model is not available",
    ]
    .iter()
    .any(|w| body.contains(w))
        // A 403 that names the model and says it is not available (OpenCode
        // Go's refusal, quoted in the tests): the provider's words, with the
        // name. A 400 keeps the strict list above, so a parameter error that
        // names the model is never a gone model.
        || (status == 403 && named && body.contains("not available"))
}

/// True when an OpenCode (one Console key) call was refused for the named model
/// itself: the entitlement answer Settings turns into its Not available state
/// (spec §4.3). Decided from the HTTP status and the model name in the body —
/// the same facts [`model_unavailable`] uses — never from friendly text, and
/// never for a bare 401 (a wrong key) or a 5xx (a busy provider).
pub(crate) fn model_refused(e: &ProviderError, provider: &ProviderKind, model: &str) -> bool {
    matches!(provider, ProviderKind::OpenCode) && model_unavailable(e, model)
}

/// Whether an error says the server was still loading its model. Native only:
/// the loading wait that reads it runs where timers exist.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn is_still_loading(e: &LlmError) -> bool {
    matches!(e, LlmError::ModelLoading)
}

/// Whether a provider error is the quoted loading refusal: HTTP 503
/// whose body says "Loading model" (llama.cpp `/health` and its router
/// answer exactly this while a model loads).
fn is_loading_503(e: &ProviderError) -> bool {
    matches!(e, ProviderError::ProviderResponse(r)
        if r.status.map_or(0, |s| s.as_u16()) == 503 && r.body.contains("Loading model"))
}

/// Whether a refusal body is a server saying the prompt does not fit its
/// context window. The wordings are quoted from the servers themselves: llama.cpp `server-context.cpp`
/// "exceeds the available context size"; Ollama `llm/llama_server.go`
/// "the prompt is longer than the context length currently available" and
/// `server/routes.go` "input after truncation exceeds maximum context
/// length"; vLLM `renderers/params.py` "This model's maximum context length
/// is". The conjunction after them is only a fallback classification, never
/// quoted as a server's words.
fn too_long(body_lower: &str) -> bool {
    body_lower.contains("exceeds the available context size")
        || body_lower.contains("longer than the context length")
        || body_lower.contains("input after truncation exceeds maximum context length")
        || body_lower.contains("this model's maximum context length is")
        || (body_lower.contains("context")
            && (body_lower.contains("exceed") || body_lower.contains("too long")))
}

/// [`map`] for one provider: a local server's too-long refusal becomes the
/// shared [`delu_ai::PROMPT_TOO_LONG`] invalid response, so the reader can
/// settle the run as too long with its plain line instead of failing it;
/// a local schema or reasoning refusal (400/422, field-naming bodies)
/// becomes the typed refusal the client retries without that field.
/// Every other reply maps exactly as [`map`] does (cloud kinds included,
/// byte for byte: nothing here fires off a loopback row).
pub(crate) fn map_for(e: &ProviderError, provider: &ProviderKind) -> LlmError {
    if !provider.is_local() {
        return map(e);
    }
    if is_loading_503(e) {
        return LlmError::ModelLoading;
    }
    if let ProviderError::ProviderResponse(r) = e {
        let status = r.status.map_or(0, |s| s.as_u16());
        if status == 400 || status == 422 {
            let body = r.body.to_lowercase();
            // Too long first: a context refusal must never read as a
            // schema refusal (the retry would resend the same prompt).
            if too_long(&body) {
                return LlmError::InvalidResponse(delu_ai::PROMPT_TOO_LONG.into());
            }
            if schema_refused_body(&body) {
                return LlmError::SchemaRefused;
            }
            if reasoning_refused_body(&body) {
                return LlmError::ReasoningRefused;
            }
        }
    }
    match map(e) {
        LlmError::Network(message) => LlmError::Network(network_message(message)),
        other => other,
    }
}

/// Whether a refusal body names the structured-output machinery itself.
/// Field names are server vocabulary, not invented sentences: the
/// OpenAI `response_format`/`json_schema` pair, vLLM's
/// `structured_outputs` extras, and a bare `format`/`grammar` only when
/// the body also says it is not supported.
fn schema_refused_body(body_lower: &str) -> bool {
    body_lower.contains("response_format")
        || body_lower.contains("json_schema")
        || body_lower.contains("structured_outputs")
        || body_lower.contains("guided_json")
        || body_lower.contains("guided_grammar")
        || ((body_lower.contains("format") || body_lower.contains("grammar"))
            && (body_lower.contains("not supported")
                || body_lower.contains("unsupported")
                || body_lower.contains("not be supported")
                || body_lower.contains("invalid")))
}

/// Whether a refusal body names the local reasoning-off field itself.
fn reasoning_refused_body(body_lower: &str) -> bool {
    body_lower.contains("reasoning_effort")
        || (body_lower.contains("reasoning")
            && (body_lower.contains("not supported")
                || body_lower.contains("unsupported")
                || body_lower.contains("unknown")
                || body_lower.contains("rejected")))
}

/// True when the provider answered that the model itself is gone (retired or
/// withdrawn), from the status and body alone. What each provider really
/// sends, from its documentation (quoted in the tests below):
/// - OpenCode Zen/Go: HTTP 410, body "Model <id> has been deprecated. Use
///   <successor>…" (observed on the live Zen API); 410 is its retired-model
///   status, so on OpenCode kinds 410 alone decides.
/// - OpenAI: HTTP 404 with `error.code` `model_not_found`.
/// - Anthropic: HTTP 404 `not_found_error` ("The requested resource was
///   not found"), the body naming the model.
/// - Google: HTTP 404, "model is not found for API version …".
/// - OpenRouter: HTTP 404, "No endpoints found for model …" (no
///   primary-docs page quoted for the body wording; the
///   status-plus-named-model rule covers it).
///
/// A bare 404/410 that never names a model (a proxy or path miss) does not
/// qualify outside the OpenCode kinds.
pub(crate) fn model_gone(e: &ProviderError, provider: &ProviderKind, model: &str) -> bool {
    let ProviderError::ProviderResponse(r) = e else {
        return false;
    };
    let status = r.status.map_or(0, |s| s.as_u16());
    let body = r.body.to_lowercase();
    if status == 410 {
        // OpenCode's retired-model status decides on its own. Elsewhere a 410
        // must name the model and say it is gone: a proxy page that only says
        // "Gone" (the status's own name) is a path miss, not a withdrawn model.
        if matches!(provider, ProviderKind::OpenCode | ProviderKind::OpenCodeGo) {
            return true;
        }
        let named = !model.is_empty() && body.contains(&model.to_lowercase());
        let words = ["deprecat", "gone", "retired", "unavailable", "no longer"]
            .iter()
            .any(|w| body.contains(w));
        return named && words;
    }
    // OpenRouter names no model in this phrase's own words beyond the id it
    // follows; the named check in `model_unavailable` covers its 404.
    // OpenRouter's "no endpoints" for the person's data policy or for our
    // parameters is not a withdrawn model ([`map`] names both).
    if status == 404 && (body.contains("data policy") || body.contains("requested parameters")) {
        return false;
    }
    if status == 404 && (body.contains("no endpoints found") || body.contains("model_not_found")) {
        return true;
    }
    model_unavailable(e, model)
}

/// [`map`] with the refused/gone-model signals kept typed: an OpenCode
/// refusal becomes [`LlmError::ModelRefused`], a retired model on any
/// provider becomes [`LlmError::ModelGone`], instead of the generic errors
/// those statuses map to.
pub(crate) fn map_model(e: &ProviderError, provider: &ProviderKind, model: &str) -> LlmError {
    // A 400 refusing the schema or the reasoning setting keeps its typed
    // retryable meaning ([`map`]): its body names the model too, but the
    // model exists. These checks mirror `map`'s, in the same order.
    if let ProviderError::ProviderResponse(r) = e {
        let status = r.status.map_or(0, |s| s.as_u16());
        let body = r.body.to_lowercase();
        if status == 400
            && (body.contains("response_format")
                || body.contains("json_schema")
                || body.contains("reasoning_effort")
                || (body.contains("reasoning")
                    && (body.contains("not supported")
                        || body.contains("unsupported")
                        || body.contains("unknown"))))
        {
            return map_for(e, provider);
        }
    }
    if model_refused(e, provider, model) {
        LlmError::ModelRefused {
            model: model.to_owned(),
        }
    } else if model_gone(e, provider, model) {
        LlmError::ModelGone {
            model: model.to_owned(),
            provider: provider.display_name().to_owned(),
        }
    } else {
        map_for(e, provider)
    }
}

/// Folds a rig reply into ours. The error carries the reply's usage either
/// way: a truncated attempt was billed for every token it generated, and the
/// caller that retries with a raised cap sums both attempts into the reply
/// it returns, so the spend ledger and the usage log count the retry too.
pub(crate) fn finish(
    reply: &rig::completion::CompletionResponse,
    spec: &UsageSpec,
) -> Result<CompletionResponse, (LlmError, delu_ai::Usage)> {
    let usage = crate::usage::map(reply, spec);
    match reply.finish_reason() {
        Some(FinishReason::Length) => return Err((LlmError::Truncated, usage)),
        Some(FinishReason::ContentFilter) => {
            return Err((
                LlmError::InvalidResponse(delu_ai::BLOCKED_BY_PROVIDER.into()),
                usage,
            ));
        }
        _ => {}
    }
    let text = reply.text();
    if text.trim().is_empty() {
        return Err((
            LlmError::InvalidResponse("the model returned no text".into()),
            usage,
        ));
    }
    Ok(CompletionResponse {
        text,
        usage,
        // The caller (`RigClient`) stamps the model that was actually sent.
        model: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderMap, HeaderValue, StatusCode};
    use rig_core::ProviderResponseError;

    fn resp(status: u16, body: &str, retry: Option<(&'static str, &'static str)>) -> ProviderError {
        let mut r = ProviderResponseError::new(StatusCode::from_u16(status).unwrap(), body);
        if let Some((k, v)) = retry {
            let mut h = HeaderMap::new();
            h.insert(k, HeaderValue::from_static(v));
            r.headers = Some(h);
        }
        ProviderError::ProviderResponse(r)
    }

    /// The failures OpenRouter and Google word their own way
    /// (openrouter.ai/docs/api_reference/errors-and-debugging,
    /// ai.google.dev/gemini-api/docs/troubleshooting).
    #[test]
    fn openrouter_and_google_failures_keep_their_meaning() {
        let quota = |e: LlmError| matches!(e, LlmError::QuotaExceeded(_));
        assert!(quota(map(&resp(
            402,
            r#"{"error":{"code":402,"message":"Insufficient credits"}}"#,
            None
        ))));
        assert!(quota(map(&resp(403, "Key limit exceeded", None))));
        assert!(quota(map(&resp(
            429,
            "Rate limit exceeded: free-models-per-day",
            None
        ))));
        // A failure inside a 200 reply is read by its own code.
        assert!(quota(map(&resp(
            200,
            r#"{"error":{"code":402,"message":"Insufficient credits"}}"#,
            None
        ))));
        assert_eq!(
            map(&resp(
                429,
                r#"{"error":{"message":"You exceeded your current quota","details":[{"quotaId":"GenerateRequestsPerMinutePerProject"}]}}"#,
                None
            )),
            LlmError::RateLimited {
                retry_after_ms: None
            }
        );
        assert_eq!(
            map(&resp(
                403,
                r#"{"error":{"code":403,"metadata":{"flagged_input":"my quota"}}}"#,
                None
            )),
            LlmError::InvalidResponse(delu_ai::BLOCKED_BY_PROVIDER.into())
        );
        assert_eq!(
            map(&resp(
                400,
                "API key not valid. Please pass a valid API key.",
                None
            )),
            LlmError::KeyRefused
        );
        let policy = resp(404, "No endpoints found matching your data policy", None);
        assert_eq!(
            map_model(&policy, &ProviderKind::OpenRouter, "a/b:free"),
            LlmError::Unsupported(delu_ai::DATA_POLICY_REFUSED.into())
        );
        let params = resp(
            404,
            "No endpoints found that can handle the requested parameters",
            None,
        );
        assert!(matches!(
            map_model(&params, &ProviderKind::OpenRouter, "a/b"),
            LlmError::Unsupported(_)
        ));
    }

    #[test]
    fn status_classes_map_like_the_js_harness() {
        assert_eq!(map(&resp(401, "no", None)), LlmError::KeyRefused);
        assert_eq!(map(&resp(403, "no", None)), LlmError::KeyRefused);
        assert_eq!(
            map(&resp(503, "busy", None)),
            LlmError::Unavailable { status: 503 }
        );
        assert_eq!(
            map(&resp(529, "busy", None)),
            LlmError::Unavailable { status: 529 }
        );
        // A plain 4xx is the provider turning the request down, never a
        // malformed answer: it must not read as InvalidResponse.
        assert_eq!(
            map(&resp(400, "bad", None)),
            LlmError::ProviderRefused { status: 400 }
        );
        assert_eq!(
            map(&resp(404, "no such route", None)),
            LlmError::ProviderRefused { status: 404 }
        );
        assert_eq!(
            map(&resp(422, "unprocessable", None)),
            LlmError::ProviderRefused { status: 422 }
        );
    }

    #[test]
    fn retry_after_is_read_in_ms_or_seconds() {
        let ms = map(&resp(429, "slow", Some(("retry-after-ms", "1500"))));
        assert_eq!(
            ms,
            LlmError::RateLimited {
                retry_after_ms: Some(1500)
            }
        );
        let s = map(&resp(429, "slow", Some(("retry-after", "2"))));
        assert_eq!(
            s,
            LlmError::RateLimited {
                retry_after_ms: Some(2000)
            }
        );
        assert_eq!(
            map(&resp(429, "slow", None)),
            LlmError::RateLimited {
                retry_after_ms: None
            }
        );
    }

    #[test]
    fn siwc_codes_map_to_their_documented_recoveries() {
        // 429 usage limit: quota (the caller pauses plan requests and offers Manage usage).
        assert!(matches!(
            map(&resp(
                429,
                r#"{"error":{"code":"subscription_sharing_usage_limit_exceeded"}}"#,
                None
            )),
            LlmError::QuotaExceeded(_)
        ));
        // 503 availability problems: retry later, credentials preserved.
        for code in [
            "subscription_sharing_usage_unavailable",
            "subscription_sharing_user_unavailable",
        ] {
            assert_eq!(
                map(&resp(
                    503,
                    &format!(r#"{{"error":{{"code":"{code}"}}}}"#),
                    None
                )),
                LlmError::Unavailable { status: 503 },
                "{code}"
            );
        }
        // Not eligible / bad grant context: explained, never an Auth sign-in loop.
        for (status, code) in [
            (403, "subscription_sharing_user_not_eligible"),
            (403, "chatpass_v2_scope_not_authorized"),
            (403, "chatpass_v2_invalid_authorization_context"),
        ] {
            assert_eq!(
                map(&resp(
                    status,
                    &format!(r#"{{"error":{{"code":"{code}"}}}}"#),
                    None
                )),
                LlmError::PlanRefused(code.into()),
                "{code}"
            );
        }
        // Unsupported capability / route: fix the body or route, do not retry as-is.
        for (status, code) in [
            (400, "subscription_sharing_unsupported_capability"),
            (403, "subscription_sharing_route_not_supported"),
        ] {
            assert!(
                matches!(
                    map(&resp(
                        status,
                        &format!(r#"{{"error":{{"code":"{code}"}}}}"#),
                        None
                    )),
                    LlmError::Unsupported(_)
                ),
                "{code}"
            );
        }
        // Invalid user: sign in again.
        assert_eq!(
            map(&resp(
                401,
                r#"{"error":{"code":"subscription_sharing_invalid_user"}}"#,
                None
            )),
            LlmError::Auth
        );
    }

    #[test]
    fn quota_wins_over_rate_limit_but_not_over_a_401() {
        assert!(matches!(
            map(&resp(429, "insufficient_quota: check billing", None)),
            LlmError::QuotaExceeded(_)
        ));
        assert_eq!(map(&resp(401, "billing page", None)), LlmError::KeyRefused);
    }

    /// A 400 or 403 that merely names the model is not a withdrawn model: a
    /// parameter the model does not support names it too. Only the provider's
    /// own not-found words decide, and a 410 outside OpenCode needs the name.
    #[test]
    fn a_named_model_in_an_ordinary_400_is_not_gone() {
        let m = "muse-ember-1.1-free";
        let param = resp(
            400,
            r#"{"error":{"message":"model muse-ember-1.1-free does not support tool_choice"}}"#,
            None,
        );
        assert!(!model_unavailable(&param, m), "the name alone is no sign");
        assert!(!model_gone(&param, &ProviderKind::OpenAi, m));
        assert!(!matches!(
            map_model(&param, &ProviderKind::OpenAi, m),
            LlmError::ModelGone { .. }
        ));
        // The provider's own gone words still count on 400.
        assert!(model_gone(
            &resp(
                400,
                r#"{"error":{"code":"model_not_found","message":"muse-ember-1.1-free"}}"#,
                None
            ),
            &ProviderKind::OpenAi,
            m
        ));
        // A 410 saying only "Gone" names no model: a path miss, kept generic.
        assert!(!model_gone(
            &resp(410, "Gone", None),
            &ProviderKind::OpenAi,
            m
        ));
    }

    #[test]
    fn a_withdrawn_model_is_recognised_but_auth_and_quota_are_not() {
        let m = "muse-ember-1.1-free";
        // A 404 counts only when the body names the requested model.
        assert!(model_unavailable(
            &resp(404, "model muse-ember-1.1-free not found", None),
            m
        ));
        assert!(
            !model_unavailable(&resp(404, "missing", None), m),
            "a bare 404 names no model"
        );
        assert!(
            !model_unavailable(
                &resp(
                    404,
                    r#"{"error":{"message":"the dev proxy forwards only the app's endpoints"}}"#,
                    None
                ),
                m
            ),
            "a proxy/path 404 must surface, not fall back"
        );
        assert!(model_unavailable(
            &resp(400, r#"{"error":{"code":"model_not_found"}}"#, None),
            m
        ));
        assert!(model_unavailable(
            &resp(403, "this model is not available for your region", None),
            m
        ));
        assert!(!model_unavailable(&resp(401, "bad key", None), m));
        assert!(!model_unavailable(&resp(403, "bad key", None), m));
        assert!(!model_unavailable(
            &resp(429, "model_not_found slow down", None),
            m
        ));
        assert!(!model_unavailable(&ProviderError::Truncated, m));
    }

    #[test]
    fn opencode_refusal_is_typed_and_only_for_the_named_free_model() {
        let m = "muse-ember-1.1-free";
        let oc = ProviderKind::OpenCode;
        // 403 naming the model: refused for this key, typed.
        assert_eq!(
            map_model(
                &resp(
                    403,
                    r#"{"error":"muse-ember-1.1-free is not available with this key"}"#,
                    None
                ),
                &oc,
                m
            ),
            LlmError::ModelRefused { model: m.into() }
        );
        // 404 naming the model: refused too (a Go-plan model under a key without Go).
        assert!(matches!(
            map_model(
                &resp(404, "model muse-ember-1.1-free not found", None),
                &oc,
                m
            ),
            LlmError::ModelRefused { .. }
        ));
        // A wrong key (401), a bare 403 and a busy 503 are not a model refusal.
        assert_eq!(
            map_model(&resp(401, "bad key", None), &oc, m),
            LlmError::KeyRefused
        );
        assert_eq!(
            map_model(&resp(403, "bad key", None), &oc, m),
            LlmError::KeyRefused
        );
        assert_eq!(
            map_model(&resp(503, "busy", None), &oc, m),
            LlmError::Unavailable { status: 503 }
        );
        // A refusal naming another model is not this pick's refusal.
        assert_eq!(
            map_model(
                &resp(403, "deepseek-v4.1-flash-free not for you", None),
                &oc,
                m
            ),
            LlmError::KeyRefused
        );
        // On Go the same 403 naming the model as unavailable is the gone
        // kind (below), not the generic auth error.
        assert_eq!(
            map_model(
                &resp(403, "muse-ember-1.1-free not available", None),
                &ProviderKind::OpenCodeGo,
                m
            ),
            LlmError::ModelGone {
                model: m.into(),
                provider: "OpenCode Go".into()
            }
        );
    }

    /// A withdrawn model, typed from the status and body alone. Bodies quoted
    /// from each provider's documentation (docs pages, Dec 2026):
    /// OpenCode Zen/Go answers a retired model 410: "Model <id> has been
    /// deprecated. Use <successor>…" (observed on the live Zen API).
    /// OpenAI documents 404 with `error.code` `model_not_found`.
    /// Anthropic documents 404 `not_found_error`, "The requested resource was
    /// not found", the body naming the model; its Claude Code error list
    /// carries "Model … is not a recognized model id".
    /// Google documents 404 "model is not found for API version …".
    /// OpenRouter answers 404 "No endpoints found for model …" (no primary
    /// docs page quoted for the wording; status plus named model decides).
    #[test]
    fn a_gone_model_is_typed_per_provider_body() {
        let m = "muse-ember-1.1-free";
        // Zen/Go 410 naming the model and its successor.
        assert_eq!(
            map_model(
                &resp(
                    410,
                    "Model muse-ember-1.1-free has been deprecated. Use muse-ember-1.1 instead.",
                    None
                ),
                &ProviderKind::OpenCodeGo,
                m
            ),
            LlmError::ModelGone {
                model: m.into(),
                provider: "OpenCode Go".into()
            }
        );
        // OpenAI 404 model_not_found.
        assert!(matches!(
            map_model(
                &resp(
                    404,
                    r#"{"error":{"code":"model_not_found","message":"model 'muse-ember-1.1-free' does not exist"}}"#,
                    None
                ),
                &ProviderKind::OpenAi,
                m
            ),
            LlmError::ModelGone { .. }
        ));
        // Anthropic 404 not_found_error naming the model.
        assert!(matches!(
            map_model(
                &resp(
                    404,
                    r#"{"type":"error","error":{"type":"not_found_error","message":"model: muse-ember-1.1-free"}}"#,
                    None
                ),
                &ProviderKind::Anthropic,
                m
            ),
            LlmError::ModelGone { .. }
        ));
        // Google 404 "is not found for API version".
        assert!(matches!(
            map_model(
                &resp(
                    404,
                    "models/muse-ember-1.1-free is not found for API version v1beta",
                    None
                ),
                &ProviderKind::Google,
                m
            ),
            LlmError::ModelGone { .. }
        ));
        // OpenRouter 404 "No endpoints found for model".
        assert!(matches!(
            map_model(
                &resp(
                    404,
                    "No endpoints found for model muse-ember-1.1-free",
                    None
                ),
                &ProviderKind::OpenRouter,
                m
            ),
            LlmError::ModelGone { .. }
        ));
        // A bare 404 (a path miss) and a bare 410 naming nothing never qualify.
        assert_eq!(
            map_model(
                &resp(404, "nothing at this path", None),
                &ProviderKind::OpenAi,
                m
            ),
            LlmError::ProviderRefused { status: 404 }
        );
        assert_eq!(
            map_model(&resp(410, "no such route", None), &ProviderKind::OpenAi, m),
            LlmError::ProviderRefused { status: 410 }
        );
    }

    #[test]
    fn transport_and_encode_errors_do_not_panic() {
        assert!(matches!(
            map(&ProviderError::Truncated),
            LlmError::Network(_)
        ));
        assert!(matches!(
            map(&ProviderError::Response("junk".into())),
            LlmError::InvalidResponse(_)
        ));
    }

    #[test]
    fn a_certificate_failure_gets_its_own_sentence() {
        assert_eq!(
            network_message(
                "error sending request: invalid peer certificate: UnknownIssuer".into()
            ),
            "the certificate could not be checked"
        );
        assert_eq!(
            network_message("client error (Connect): tcp connect error".into()),
            "client error (Connect): tcp connect error"
        );
    }

    #[test]
    fn local_refusal_wordings_map_typed_and_cloud_stays_put() {
        let local = ProviderKind::OpenAiCompatible {
            base_url: "http://127.0.0.1:8080/v1".into(),
        };
        let cloud = ProviderKind::Anthropic;
        // Schema refused in other words (422, bare "format"): typed local,
        // untampered cloud.
        let body = r#"{"error":{"message":"format is not supported by this server"}}"#;
        assert_eq!(
            map_for(&resp(422, body, None), &local),
            LlmError::SchemaRefused
        );
        assert_eq!(
            map_for(&resp(422, body, None), &cloud),
            LlmError::ProviderRefused { status: 422 }
        );
        // field-naming bodies type the same at 400.
        assert_eq!(
            map_for(
                &resp(
                    400,
                    r#"{"error":{"message":"structured_outputsgrammar unsupported"}}"#,
                    None
                ),
                &local
            ),
            LlmError::SchemaRefused
        );
        // Too long is never a schema refusal, even beside schema words.
        let long = r#"{"error":{"message":"request (9999 tokens) exceeds the available context size (8192 tokens)"}}"#;
        assert_eq!(
            map_for(&resp(400, long, None), &local),
            LlmError::InvalidResponse(delu_ai::PROMPT_TOO_LONG.into())
        );
        // Reasoning refusal in llama.cpp's rejected wording.
        assert_eq!(
            map_for(
                &resp(
                    400,
                    r#"{"error":{"message":"reasoning_effort rejected by this template"}}"#,
                    None
                ),
                &local
            ),
            LlmError::ReasoningRefused
        );
        // A generic local 400 stays a plain refusal (no retry bait).
        assert_eq!(
            map_for(&resp(400, "bad request", None), &local),
            LlmError::ProviderRefused { status: 400 }
        );
    }
}
