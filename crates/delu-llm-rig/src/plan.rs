//! Turns a [`CompletionRequest`] plus credentials into a rig model and request.

use std::sync::Arc;

use delu_ai::{
    CacheTtl, CompletionRequest as Ours, HarnessAuth, LlmError, ProviderKind, Role, Thinking,
};
use rig::DynModel;
use rig::completion::{CachePoint, CacheRetention, CompletionRequest, Effort, Message, Reasoning};
use rig::message::UserContent;
use rig::operation::Completion;
use rig::providers::anthropic::AnthropicConfig;
use rig::providers::openai::extension::OpenAiOptions;
use rig::providers::openai::wire::{Auth, Dialect, OPENCODE_GO, OPENROUTER, OpenAIConfig, Route};
use rig_core as rig;

use crate::http::HeaderHttp;

/// A custom OpenAI-compatible endpoint (Vercel AI Gateway, Ollama, LM Studio, Gemini compat, a
/// user's own server): Chat Completions with an optional bearer key.
const COMPAT: Dialect = Dialect::gateway("openai-compatible", "http://localhost:11434/v1", "");

/// Everything one call needs.
pub struct Built {
    /// The model, on a transport that stamps our extra headers.
    pub model: DynModel<Completion>,
    /// The rig request.
    pub request: CompletionRequest,
    /// Whether to stream (the ChatGPT plan endpoint only speaks SSE).
    pub stream: bool,
    /// Whether the provider's own cost figure is trustworthy (OpenRouter).
    pub reports_cost: bool,
    /// The cache TTLs the request marked.
    pub breakpoints: Vec<CacheTtl>,
}

fn secret(auth: &HarnessAuth, plan: bool) -> Option<String> {
    let pick = |s: &Option<delu_ports::SecretValue>| {
        s.as_ref()
            .map(|v| v.expose().trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    if plan {
        pick(&auth.bearer)
    } else {
        pick(&auth.api_key).or_else(|| pick(&auth.bearer))
    }
}

fn effort(t: Thinking) -> Effort {
    match t {
        Thinking::Off | Thinking::Low => Effort::Low,
        Thinking::Medium => Effort::Medium,
        _ => Effort::High,
    }
}

/// Builds the rig model and request. Never panics; bad input is an [`LlmError`].
///
/// # Errors
/// [`LlmError::Auth`] without a credential, [`LlmError::Unsupported`] for a request rig cannot
/// represent.
pub fn build(req: &Ours, auth: &HarnessAuth) -> Result<Built, LlmError> {
    let provider = &req.model.provider;
    let plan = matches!(provider, ProviderKind::OpenAiChatGpt);
    let key = secret(auth, plan);
    let local = matches!(
        provider,
        ProviderKind::Ollama | ProviderKind::LmStudio | ProviderKind::OpenAiCompatible { .. }
    );
    if key.is_none() && !local {
        return Err(LlmError::Auth);
    }
    let key = key.unwrap_or_default();
    #[cfg_attr(not(target_family = "wasm"), allow(unused_mut))]
    let mut extra = auth.extra_headers.clone();
    // The browser needs this opt-in header for direct Anthropic calls (the AI SDK harness adds it too).
    #[cfg(target_family = "wasm")]
    if matches!(provider, ProviderKind::Anthropic) {
        extra.push((
            "anthropic-dangerous-direct-browser-access".into(),
            "true".into(),
        ));
    }
    let http = HeaderHttp::new(&extra);
    let base = auth.base_url.clone().filter(|b| !b.trim().is_empty());
    let model_id = req.model.model.clone();

    let model: DynModel<Completion> = match provider {
        ProviderKind::Anthropic => {
            let mut cfg = AnthropicConfig::new(key);
            if let Some(b) = &base {
                cfg = cfg.with_base_url(b);
            }
            cfg.connect(http).completion(model_id).into()
        }
        ProviderKind::OpenAi | ProviderKind::OpenAiChatGpt => {
            let mut cfg = OpenAIConfig::new(key).with_route(Route::Responses);
            if let Some(b) = &base {
                cfg = cfg.with_base_url(b);
            }
            cfg.connect(http).responses(model_id).into()
        }
        ProviderKind::OpenRouter => {
            let mut cfg = OpenAIConfig::with_key(&OPENROUTER, key);
            if let Some(b) = &base {
                cfg = cfg.with_base_url(b);
            }
            cfg.connect(http).chat(model_id).into()
        }
        ProviderKind::OpenCodeGo => {
            if req.session_key.is_none() {
                return Err(LlmError::Unsupported(
                    "OpenCode Go needs a session key".into(),
                ));
            }
            let mut cfg = OpenAIConfig::with_key(&OPENCODE_GO, key);
            if let Some(b) = &base {
                cfg = cfg.with_base_url(b);
            }
            cfg.connect(http).chat(model_id).into()
        }
        ProviderKind::VercelAiGateway => {
            // Per-provider option mappings (cache, reasoning) are keyed by the dialect name, and rig
            // refuses them for an unknown gateway. The AI Gateway takes OpenRouter-style
            // `cache_control` on Anthropic models, so it borrows OpenRouter's dialect under its own URL.
            let mut d = OPENROUTER;
            d.base_url = "https://ai-gateway.vercel.sh/v1";
            let mut cfg = OpenAIConfig::with_key(&d, key);
            if let Some(b) = &base {
                cfg = cfg.with_base_url(b);
            }
            cfg.connect(http).chat(model_id).into()
        }
        other => {
            let default = match other {
                ProviderKind::Google => "https://generativelanguage.googleapis.com/v1beta/openai",
                ProviderKind::Ollama => "http://localhost:11434/v1",
                ProviderKind::LmStudio => "http://localhost:1234/v1",
                ProviderKind::OpenAiCompatible { base_url } => base_url.as_str(),
                _ => return Err(LlmError::Unsupported(other.to_string())),
            };
            let mut cfg = OpenAIConfig::with_key(&COMPAT, key)
                .with_auth(Auth::OptionalBearer)
                .with_base_url(base.as_deref().unwrap_or(default));
            cfg = cfg.with_route(Route::Chat);
            cfg.connect(http).chat(model_id).into()
        }
    };

    let (request, breakpoints) = request(req, plan)?;
    Ok(Built {
        model,
        request,
        stream: plan,
        reports_cost: matches!(provider, ProviderKind::OpenRouter),
        breakpoints,
    })
}

fn request(req: &Ours, plan: bool) -> Result<(CompletionRequest, Vec<CacheTtl>), LlmError> {
    let mut breakpoints = Vec::new();
    let mut points = Vec::new();
    let mut history: Vec<Arc<Message>> = Vec::new();
    if !req.system.is_empty() {
        history.push(Arc::new(Message::system(req.system.clone())));
        if let Some(t) = req.system_cache {
            breakpoints.push(t);
            points.push(CachePoint::System);
        }
    }
    for (i, m) in req.messages.iter().enumerate() {
        for (j, p) in m.content.iter().enumerate() {
            if let Some(t) = p.cache {
                breakpoints.push(t);
                points.push(CachePoint::Within {
                    message: i,
                    items: j + 1,
                });
            }
        }
        history.push(Arc::new(match m.role {
            Role::User => Message::User {
                content: m
                    .content
                    .iter()
                    .map(|p| UserContent::text(p.text.clone()))
                    .collect(),
            },
            _ => Message::assistant(m.joined_text()),
        }));
    }
    let mut r = CompletionRequest::new(Message::user(""));
    r.chat_history = history;
    r.cache_points = points;
    if !plan {
        r.max_tokens = req.max_output_tokens.map(u64::from);
        r.temperature = req.temperature.map(f64::from);
    }
    if !breakpoints.is_empty() {
        r = r.cache(if breakpoints.contains(&CacheTtl::OneHour) {
            CacheRetention::Long
        } else {
            CacheRetention::Short
        });
    }
    if let Some(k) = &req.session_key {
        r.options = std::mem::take(&mut r.options).cache_key(k.as_str());
    }
    match (&req.model.provider, req.thinking) {
        (ProviderKind::Anthropic, Thinking::Off) => r = r.reasoning(Reasoning::Off),
        (
            ProviderKind::Anthropic
            | ProviderKind::OpenAi
            | ProviderKind::OpenAiChatGpt
            | ProviderKind::OpenRouter,
            t,
        ) => r = r.reasoning(Reasoning::Effort(effort(t))),
        // Gateways: rig refuses the portable option ("no option mapping is known"), so an
        // asked-for effort goes in as the OpenAI-compatible field; Off sends nothing.
        (_, Thinking::Off) => {}
        (_, t) => {
            r = r.additional_params(serde_json::json!({ "reasoning_effort": effort(t).as_str() }));
        }
    }
    if plan {
        r = r.provider_option(OpenAiOptions::new().store(false));
    }
    if let Some(schema) = &req.json_schema {
        let s = rig::schemars::Schema::try_from(schema.clone())
            .map_err(|_| LlmError::Unsupported("json_schema must be an object".into()))?;
        r = r.output_schema(s);
    }
    Ok((r, breakpoints))
}

#[cfg(test)]
mod tests {
    use delu_ai::{CacheTtl, Message, ModelRef, Part, SessionKey};
    use rig::completion::CachePoint;

    use super::*;

    fn req(provider: ProviderKind) -> Ours {
        let mut r = Ours::new(
            ModelRef {
                provider,
                model: "m".into(),
            },
            "rules",
            vec![Message {
                role: Role::User,
                content: vec![Part::cached("note", CacheTtl::OneHour), Part::text("go")],
            }],
        );
        r.system_cache = Some(CacheTtl::OneHour);
        r
    }

    #[test]
    fn no_credential_is_auth_and_local_servers_need_none() {
        let none = HarnessAuth::default();
        assert!(matches!(
            build(&req(ProviderKind::Anthropic), &none),
            Err(LlmError::Auth)
        ));
        assert!(build(&req(ProviderKind::Ollama), &none).is_ok());
    }

    #[test]
    fn the_plan_provider_wants_a_bearer_not_an_api_key() {
        let key_only = HarnessAuth::api_key("k");
        assert!(matches!(
            build(&req(ProviderKind::OpenAiChatGpt), &key_only),
            Err(LlmError::Auth)
        ));
        let b = build(&req(ProviderKind::OpenAiChatGpt), &HarnessAuth::bearer("t")).unwrap();
        assert!(b.stream, "the plan endpoint only speaks SSE");
        assert_eq!(b.request.max_tokens, None);
    }

    #[test]
    fn opencode_go_needs_a_session_key() {
        let a = HarnessAuth::api_key("k");
        assert!(matches!(
            build(&req(ProviderKind::OpenCodeGo), &a),
            Err(LlmError::Unsupported(_))
        ));
        let mut r = req(ProviderKind::OpenCodeGo);
        r.session_key = SessionKey::new("s1").ok();
        assert!(build(&r, &a).is_ok());
    }

    #[test]
    fn breakpoints_become_cache_points_with_one_ttl() {
        let b = build(&req(ProviderKind::Anthropic), &HarnessAuth::api_key("k")).unwrap();
        assert_eq!(
            b.request.cache_points,
            vec![
                CachePoint::System,
                CachePoint::Within {
                    message: 0,
                    items: 1
                }
            ]
        );
        assert_eq!(b.breakpoints, vec![CacheTtl::OneHour, CacheTtl::OneHour]);
    }

    #[test]
    fn a_non_object_schema_is_refused_not_panicked() {
        let mut r = req(ProviderKind::Anthropic);
        r.json_schema = Some(serde_json::json!(42));
        assert!(matches!(
            build(&r, &HarnessAuth::api_key("k")),
            Err(LlmError::Unsupported(_))
        ));
    }
}
