//! Turns a [`CompletionRequest`] plus credentials into a rig model and request.
//!
//! Only the explicit-key constructors of rig are used (`*Config::new` / `with_key`). rig's
//! `from_env` family, its `Catalog::connect` and its `providers::chatgpt` module read environment
//! variables or use the `backend-api/codex` route; the `no_env_and_no_rig_chatgpt` test below keeps
//! them out of this crate.

use std::sync::Arc;

use delu_ai::{CacheTtl, CompletionRequest as Ours, LlmError, ProviderKind, Role, Thinking};
use rig::DynModel;
use rig::completion::{CachePoint, CacheRetention, CompletionRequest, Effort, Message, Reasoning};
use rig::message::UserContent;
use rig::operation::Completion;
use rig::providers::anthropic::AnthropicConfig;
use rig::providers::ollama::OllamaConfig;
use rig::providers::openai::extension::OpenAiOptions;
use rig::providers::openai::wire::{
    Auth as RigAuth, Dialect, OPENCODE, OPENCODE_GO, OPENROUTER, OpenAIConfig, Route,
};
use rig_core as rig;

use crate::auth::Auth;
use crate::transport::Transport;
use crate::usage::UsageSpec;
use crate::wire::{Layout, Marks, Rewrite};

/// A custom OpenAI-compatible endpoint (Ollama, LM Studio, Gemini compat, a user's own server):
/// Chat Completions with an optional bearer key.
const COMPAT: Dialect = Dialect::gateway("openai-compatible", "http://127.0.0.1:11434/v1", "");

/// The Vercel AI Gateway: an OpenAI-compatible base URL. rig has no dialect of its own for it
/// (and refuses `reasoning` options for a gateway it does not know), so it borrows OpenRouter's
/// request shape under the gateway URL; the cache marks are written by our own body hook.
const VERCEL_GATEWAY_URL: &str = "https://ai-gateway.vercel.sh/v1";

/// Everything one call needs.
pub(crate) struct Built {
    /// The model, on a transport that stamps our headers and cache marks.
    pub(crate) model: DynModel<Completion>,
    /// The rig request.
    pub(crate) request: CompletionRequest,
    /// Whether to stream (the ChatGPT plan endpoint only speaks SSE).
    pub(crate) stream: bool,
    /// How to read the usage of the reply.
    pub(crate) usage: UsageSpec,
}

fn secret(auth: &Auth, plan: bool) -> Option<String> {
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
        Thinking::High => Effort::High,
        _ => Effort::XHigh,
    }
}

/// Models that take Anthropic-style `cache_control` marks through a router.
fn takes_block_marks(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    m.starts_with("anthropic/") || m.contains("claude")
}

/// True when OpenCode Go's model list offers `model` only over the Responses API (`"api":
/// {"responses": ...}` with no chat-completions entry, `recommended_api: "responses"`; checked
/// 13 Dec 2026 for `muse-ember-1.1-free`). Those models go over Responses; every other OpenCode
/// Go model keeps Chat Completions.
fn responses_only(model: &str) -> bool {
    model == delu_ai::GO_BUILTIN_KEY_MODEL
}

/// OpenCode Go's model: the ones its list offers only over Responses go over Responses, the
/// rest over Chat Completions. A session key is required either way.
fn opencode_go_model(
    req: &Ours,
    key: String,
    base: Option<&String>,
    http: Transport,
    model_id: String,
) -> Result<DynModel<Completion>, LlmError> {
    if req.session_key.is_none() {
        return Err(LlmError::Unsupported(
            "OpenCode Go needs a session key".into(),
        ));
    }
    let mut cfg = OpenAIConfig::with_key(&OPENCODE_GO, key);
    if let Some(b) = base {
        cfg = cfg.with_base_url(b);
    }
    Ok(if responses_only(&model_id) {
        cfg.with_route(Route::Responses)
            .connect(http)
            .responses(model_id)
            .into()
    } else {
        cfg.connect(http).chat(model_id).into()
    })
}

/// OpenCode Console's model (one `oc_sk_…` key): the Zen dialect at
/// `https://opencode.ai/inference`, per-model routes as the Go path decides them
/// (Responses-only models over Responses, the rest over Chat Completions). No session
/// key is required off the Go subscription.
fn opencode_model(
    key: String,
    base: Option<&String>,
    http: Transport,
    model_id: String,
) -> DynModel<Completion> {
    let mut cfg = OpenAIConfig::with_key(&OPENCODE, key);
    if let Some(b) = base {
        cfg = cfg.with_base_url(b);
    }
    if responses_only(&model_id) {
        cfg.with_route(Route::Responses)
            .connect(http)
            .responses(model_id)
            .into()
    } else {
        cfg.connect(http).chat(model_id).into()
    }
}

/// Builds the rig model and request. Never panics; bad input is an [`LlmError`].
///
/// # Errors
/// [`LlmError::Auth`] without a credential, [`LlmError::Unsupported`] for a request rig cannot
/// represent.
pub(crate) fn build(req: &Ours, auth: &Auth) -> Result<Built, LlmError> {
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
    let planned = request(req, plan)?;
    #[cfg_attr(not(target_family = "wasm"), allow(unused_mut))]
    let mut extra = auth.extra_headers.clone();
    // The browser needs this opt-in header for direct Anthropic calls.
    #[cfg(target_family = "wasm")]
    if matches!(provider, ProviderKind::Anthropic) {
        extra.push((
            "anthropic-dangerous-direct-browser-access".into(),
            "true".into(),
        ));
    }
    // OpenCode Go refuses a text request without `x-opencode-session`
    // (400 MissingSessionID; https://opencode.ai/docs/console/go, "Where can
    // I use it?", checked 14 Dec 2026: send a stable session id per
    // conversation, and the client's own user agent, which `client_for`
    // already stamps). rig's Go dialect sets the header from the cache key
    // on the wires it drives, but our stamp makes it unconditional on this
    // shared path: every route shape, every platform, and through the dev
    // proxy (which forwards it). Zen rides the same Console inference
    // gateway, so it gets the same stable id when the request carries one.
    // Decision and embedding calls are exempt upstream and never need it.
    if matches!(provider, ProviderKind::OpenCodeGo | ProviderKind::OpenCode)
        && let Some(k) = &req.session_key
    {
        extra.push(("x-opencode-session".into(), k.as_str().to_owned()));
    }
    let base = auth
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(str::to_owned);
    // A call whose effective endpoint is loopback rides the no-proxy transport: the
    // proxy from the environment or the system must never take a local server's
    // request (words and any key included) off this machine.
    let http = Transport::new_with(
        &extra,
        planned.rewrite,
        call_is_loopback(provider, base.as_deref()),
    );
    check_endpoint(provider, base.as_deref())?;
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
        ProviderKind::OpenCodeGo => opencode_go_model(req, key, base.as_ref(), http, model_id)?,
        ProviderKind::OpenCode => opencode_model(key, base.as_ref(), http, model_id),
        ProviderKind::VercelAiGateway => {
            let mut d = OPENROUTER;
            d.base_url = VERCEL_GATEWAY_URL;
            let mut cfg = OpenAIConfig::with_key(&d, key);
            if let Some(b) = &base {
                cfg = cfg.with_base_url(b);
            }
            cfg.connect(http).chat(model_id).into()
        }
        ProviderKind::Ollama => ollama_model(http, base.as_deref(), key, model_id),
        other => {
            let default = match other {
                ProviderKind::Google => "https://generativelanguage.googleapis.com/v1beta/openai",
                ProviderKind::LmStudio => "http://127.0.0.1:1234/v1",
                ProviderKind::OpenAiCompatible { base_url } => base_url.as_str(),
                _ => return Err(LlmError::Unsupported(other.to_string())),
            };
            let mut cfg = OpenAIConfig::with_key(&COMPAT, key)
                .with_auth(RigAuth::OptionalBearer)
                .with_base_url(base.as_deref().unwrap_or(default));
            cfg = cfg.with_route(Route::Chat);
            cfg.connect(http).chat(model_id).into()
        }
    };

    Ok(Built {
        model,
        request: planned.request,
        stream: plan,
        usage: UsageSpec {
            provider: provider.clone(),
            breakpoints: planned.breakpoints,
        },
    })
}

/// The Ollama model on its native wire, not the OpenAI-compatible one: Ollama's docs
/// say the `/v1` endpoint has no way to set the context size, while `/api/chat`
/// honours `options.num_ctx` (and top-level `keep_alive`). Our body hook writes
/// both (see `ollama_num_ctx`).
fn ollama_model(
    http: Transport,
    base: Option<&str>,
    key: String,
    model_id: String,
) -> DynModel<Completion> {
    let mut cfg = OllamaConfig::new();
    // Always the literal, never rig's name default: a name could resolve away
    // from this machine after the probe found the server (see `check_provider_endpoint`).
    cfg = cfg.with_base_url(native_root(base.unwrap_or("http://127.0.0.1:11434")));
    if !key.is_empty() {
        cfg = cfg.with_api_key(key);
    }
    cfg.connect(http).native_completion(model_id).into()
}

/// The daemon root for Ollama's native wire: an override saved with the old
/// OpenAI-compatible `/v1` suffix loses it, so the path is `/api/chat`, not
/// `/v1/api/chat`.
fn native_root(base: &str) -> String {
    let trimmed = base.trim_end_matches('/');
    trimmed.strip_suffix("/v1").unwrap_or(trimmed).to_owned()
}

/// True when the call `provider` with endpoint override `base` really goes to a loopback
/// address: the override when there is one, else the provider's own default root (a local
/// server's loopback address, or a custom endpoint's URL). Cloud defaults are https hosts,
/// so they read false. Name-based only; name resolution is the settings page's check
/// before it saves a typed loopback name.
pub(crate) fn call_is_loopback(provider: &ProviderKind, base: Option<&str>) -> bool {
    let url: &str = match base {
        Some(b) => b,
        None => match provider {
            ProviderKind::Ollama => "http://127.0.0.1:11434",
            ProviderKind::LmStudio => "http://127.0.0.1:1234/v1",
            ProviderKind::OpenAiCompatible { base_url } => base_url.as_str(),
            _ => return false,
        },
    };
    crate::endpoint::is_loopback_candidate(url)
}

/// Refuses an endpoint that is not https or a local plain-http server. The endpoint that will really
/// be called is the override, else a custom provider's own URL; every other default is a fixed
/// https address (or a local server's loopback address).
fn check_endpoint(provider: &ProviderKind, base: Option<&str>) -> Result<(), LlmError> {
    match crate::endpoint::check_provider_endpoint(provider, base) {
        Err(e) => Err(LlmError::Unsupported(e.to_string())),
        Ok(_) => Ok(()),
    }
}

struct Planned {
    request: CompletionRequest,
    breakpoints: Vec<CacheTtl>,
    rewrite: Rewrite,
}

fn rewrite_for(
    req: &Ours,
    system: Option<CacheTtl>,
    parts: Vec<(usize, usize, CacheTtl)>,
) -> Rewrite {
    let marks = |layout, mark_blocks| {
        Some(Marks {
            layout,
            mark_blocks,
            system,
            parts,
        })
    };
    match req.model.provider {
        ProviderKind::Anthropic => Rewrite {
            marks: marks(Layout::Messages, true),
            require_parameters: false,
            ollama_num_ctx: None,
        },
        ProviderKind::OpenRouter => Rewrite {
            marks: marks(Layout::Chat, takes_block_marks(&req.model.model)),
            require_parameters: true,
            ollama_num_ctx: None,
        },
        ProviderKind::VercelAiGateway => Rewrite {
            marks: marks(Layout::Chat, takes_block_marks(&req.model.model)),
            require_parameters: false,
            ollama_num_ctx: None,
        },
        ProviderKind::Ollama => Rewrite {
            marks: None,
            require_parameters: false,
            ollama_num_ctx: Some(ollama_num_ctx(req)),
        },
        _ => Rewrite::default(),
    }
}

/// The Ollama context size for one request (BRIEF §3.2): 8,192 unless the prompt and note
/// estimate past it, then the estimate rounded up to a whole thousand-and-more block, capped
/// at 16,384. The estimate is a quarter of the request's characters (the mock's counting)
/// plus the output budget.
fn ollama_num_ctx(req: &Ours) -> u32 {
    let chars = req.system.len()
        + req
            .messages
            .iter()
            .flat_map(|m| m.content.iter())
            .map(|p| p.text.len())
            .sum::<usize>();
    let estimate =
        chars / 4 + usize::try_from(req.max_output_tokens.unwrap_or(1024)).unwrap_or(1024);
    if estimate <= 8192 {
        return 8192;
    }
    u32::try_from(
        estimate
            .div_ceil(1024)
            .saturating_mul(1024)
            .min(usize::try_from(crate::OLLAMA_MAX_NUM_CTX).unwrap_or(16384)),
    )
    .unwrap_or(crate::OLLAMA_MAX_NUM_CTX)
}

/// What one provider kind's dialect carries of the options a request may set
/// (cache marks and retention, a session cache key, a structured-output
/// schema). The one place this is decided: an option a kind does not support
/// is left out in `request`, never sent to be refused. Local kinds support no
/// cache (nothing bills it; two of the three dialects refuse the option) and
/// the openai-compatible gateway refuses schema and session options as
/// unmapped; native Ollama and LM Studio (OpenAI dialect) take a schema.
/// Reasoning effort is decided with the same table's match in `request`.
struct KindSupport {
    cache: bool,
    schema: bool,
    session_key: bool,
}

fn kind_support(provider: &ProviderKind) -> KindSupport {
    match provider {
        ProviderKind::Anthropic
        | ProviderKind::OpenAi
        | ProviderKind::OpenAiChatGpt
        | ProviderKind::OpenRouter
        | ProviderKind::VercelAiGateway => KindSupport {
            cache: true,
            schema: true,
            session_key: true,
        },
        ProviderKind::OpenCodeGo | ProviderKind::OpenCode => KindSupport {
            cache: false,
            schema: true,
            session_key: true,
        },
        // The compatible gateway takes a schema where the server offers it
        // (Ollama's and LM Studio's /v1 both do); a server that refuses it
        // gets one schema-less retry, remembered (see `RigClient::complete`).
        ProviderKind::Ollama | ProviderKind::LmStudio | ProviderKind::OpenAiCompatible { .. } => {
            KindSupport {
                cache: false,
                schema: true,
                session_key: false,
            }
        }
        // Any kind added later supports nothing until its dialect is known.
        _ => KindSupport {
            cache: false,
            schema: false,
            session_key: false,
        },
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one request plan in wire order: history, cache marks, thinking, schema"
)]
fn request(req: &Ours, plan: bool) -> Result<Planned, LlmError> {
    let mut breakpoints = Vec::new();
    let mut points = Vec::new();
    let mut parts = Vec::new();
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
                parts.push((i, j, t));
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
    // Option support is decided in one place (`kind_support`): an option the
    // kind's dialect refuses is left out here, before rig's builder sees it,
    // never sent to fail the read. OpenCode Go caches prefixes by itself and
    // rig has no cache mapping for it; a server on this computer bills no
    // cache reads to mark, and rig's Ollama builder rejects the `cache`
    // option outright ("Ollama has no prompt cache retention") while the
    // openai-compatible gateway dialect refuses it as unmapped. Ollama's
    // warmth is keep_alive, written by the body rewrite below.
    let support = kind_support(&req.model.provider);
    if !support.cache {
        points.clear();
        breakpoints.clear();
    }
    let mut r = CompletionRequest::new(Message::user(""));
    r.chat_history = history;
    r.cache_points = points;
    if !plan {
        r.max_tokens = req.max_output_tokens.map(u64::from);
        r.temperature = req.temperature.map(f64::from);
    }
    // rig takes one lifetime for the whole request; the real per-breakpoint TTLs are written by
    // the body hook (see `wire`). Asking for the long one keeps rig's own mapping honest on
    // providers where the hook does nothing (OpenAI: retention).
    if !breakpoints.is_empty() {
        r = r.cache(if breakpoints.contains(&CacheTtl::OneHour) {
            CacheRetention::Long
        } else {
            CacheRetention::Short
        });
    }
    if support.session_key
        && let Some(k) = &req.session_key
    {
        r.options = std::mem::take(&mut r.options).cache_key(k.as_str());
    }
    match (&req.model.provider, req.thinking) {
        (ProviderKind::Anthropic, Thinking::Off) | (ProviderKind::Ollama, _) => {
            r = r.reasoning(Reasoning::Off);
        }
        (
            ProviderKind::Anthropic
            | ProviderKind::OpenAi
            | ProviderKind::OpenAiChatGpt
            | ProviderKind::OpenRouter,
            t,
        ) => r = r.reasoning(Reasoning::Effort(effort(t))),
        // OpenCode Go models offered only over Responses: rig has no Responses option mapping
        // for this dialect, so the effort goes in as extra params, nested as the Responses API
        // takes it (`reasoning.effort`), never the chat-only field. Off sends nothing.
        (ProviderKind::OpenCodeGo, t) if responses_only(&req.model.model) => {
            if let Some(e) = delu_ai::wire_effort(&req.model.model, t) {
                r = r.additional_params(serde_json::json!({ "reasoning": { "effort": e } }));
            }
        }
        (ProviderKind::OpenCode, t) if responses_only(&req.model.model) => {
            if let Some(e) = delu_ai::wire_effort(&req.model.model, t) {
                r = r.additional_params(serde_json::json!({ "reasoning": { "effort": e } }));
            }
        }
        // Gateways: rig refuses the portable option ("no option mapping is known"), so an
        // asked-for effort goes in as the OpenAI-compatible field; Off sends nothing.
        // On this computer, thinking is switched off per request instead: Ollama
        // takes `think: false` (rig's Off; the daemon resolves it to the lowest
        // level for models that cannot disable it), and the /v1 servers take
        // `reasoning_effort: "none"` (Ollama's OpenAI surface maps "none" to
        // `think: false`; LM Studio's REST reasoning setting is "off"). A
        // server that refuses the field is remembered by the client and asked
        // again without it, so it can never fail a local read.
        (ProviderKind::LmStudio, _) => {
            if !req.no_reasoning_effort {
                r = r.additional_params(serde_json::json!({ "reasoning_effort": "none" }));
            }
        }
        (ProviderKind::OpenAiCompatible { .. }, _) if req.model.provider.is_local() => {
            if !req.no_reasoning_effort {
                r = r.additional_params(serde_json::json!({ "reasoning_effort": "none" }));
            }
        }
        (_, Thinking::Off) => {}
        // OpenCode Go: the effort names each model lists (see `delu_ai::wire_effort`).
        (ProviderKind::OpenCodeGo | ProviderKind::OpenCode, t) => {
            if let Some(e) = delu_ai::wire_effort(&req.model.model, t) {
                r = r.additional_params(serde_json::json!({ "reasoning_effort": e }));
            }
        }
        (_, t) => {
            r = r.additional_params(serde_json::json!({ "reasoning_effort": effort(t).as_str() }));
        }
    }
    if plan {
        r = r.provider_option(OpenAiOptions::new().store(false));
    }
    // Schema support is per kind (`kind_support`): where the dialect refuses
    // the option, the prompt's own JSON demand stands alone (every app parse
    // reads JSON out of text either way).
    if support.schema
        && let Some(schema) = &req.json_schema
    {
        let s = rig::schemars::Schema::try_from(schema.clone())
            .map_err(|_| LlmError::Unsupported("json_schema must be an object".into()))?;
        r = r.output_schema(s);
    }
    let rewrite = rewrite_for(
        req,
        req.system_cache.filter(|_| !req.system.is_empty()),
        parts,
    );
    Ok(Planned {
        request: r,
        breakpoints,
        rewrite,
    })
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
    fn plain_http_endpoints_are_refused_unless_local() {
        let with = |provider: ProviderKind, url: &str| {
            let auth = Auth {
                base_url: Some(url.to_owned()),
                ..Auth::api_key("k")
            };
            build(&req(provider), &auth)
        };
        for (p, url) in [
            (ProviderKind::Anthropic, "http://api.example.com/v1"),
            (ProviderKind::OpenAi, "http://127.0.0.1@evil.example/v1"),
            (ProviderKind::OpenRouter, "http://10.0.0.1.nip.io"),
            (ProviderKind::Ollama, "http://my-server.example:11434/v1"),
            (ProviderKind::LmStudio, "ftp://localhost:1234"),
            (ProviderKind::LmStudio, " http://192.168.1.5:1234/v1 "),
            (ProviderKind::Ollama, "https://192.168.1.9:11434/v1"),
            (
                ProviderKind::OpenAiCompatible {
                    base_url: "https://x.example/v1".into(),
                },
                "http://8.8.8.8/v1",
            ),
        ] {
            assert!(
                matches!(with(p, url), Err(LlmError::Unsupported(_))),
                "{url}"
            );
        }
        // A custom provider's own URL is checked when there is no override.
        let custom = ProviderKind::OpenAiCompatible {
            base_url: "http://api.example.com/v1".into(),
        };
        assert!(matches!(
            build(&req(custom), &Auth::api_key("k")),
            Err(LlmError::Unsupported(m))
                if m == "That address is on another computer. Delupad only connects to AI on this one."
        ));
        for (p, url) in [
            (ProviderKind::Ollama, "http://localhost:11434/v1"),
            (
                ProviderKind::OpenAiCompatible {
                    base_url: "https://x.example/v1".into(),
                },
                "http://[::1]:8080/v1",
            ),
            (ProviderKind::Anthropic, "https://proxy.example/v1"),
        ] {
            assert!(with(p, url).is_ok(), "{url}");
        }
        // The defaults stand, and a blank override is no override.
        assert!(build(&req(ProviderKind::Ollama), &Auth::default()).is_ok());
        assert!(with(ProviderKind::Anthropic, "  ").is_ok());
    }

    #[test]
    fn no_credential_is_auth_and_local_servers_need_none() {
        let none = Auth::default();
        assert!(matches!(
            build(&req(ProviderKind::Anthropic), &none),
            Err(LlmError::Auth)
        ));
        assert!(build(&req(ProviderKind::Ollama), &none).is_ok());
        assert!(build(&req(ProviderKind::LmStudio), &none).is_ok());
    }
    #[test]
    fn ollama_requests_carry_a_num_ctx_sized_to_the_prompt() {
        let small = request(&req(ProviderKind::Ollama), false).expect("planned");
        assert_eq!(small.rewrite.ollama_num_ctx, Some(8192));
        assert_eq!(
            request(&req(ProviderKind::LmStudio), false)
                .expect("planned")
                .rewrite
                .ollama_num_ctx,
            None,
            "only Ollama gets the tuning"
        );
        let big = |chars: usize| {
            let mut r = req(ProviderKind::Ollama);
            r.system = "x".repeat(chars);
            request(&r, false).expect("planned").rewrite.ollama_num_ctx
        };
        // 40,000 chars ~ 10,000 tokens + 1,024 output -> 11,264.
        assert_eq!(big(40_000), Some(11264));
        assert_eq!(big(400_000), Some(16384), "capped");
    }

    #[test]
    fn the_plan_provider_wants_a_bearer_not_an_api_key() {
        let key_only = Auth::api_key("k");
        assert!(matches!(
            build(&req(ProviderKind::OpenAiChatGpt), &key_only),
            Err(LlmError::Auth)
        ));

        let b = build(&req(ProviderKind::OpenAiChatGpt), &Auth::bearer("t")).unwrap();
        assert!(b.stream, "the plan endpoint only speaks SSE");
        assert_eq!(b.request.max_tokens, None);
    }

    #[test]
    fn opencode_go_needs_a_session_key() {
        let a = Auth::api_key("k");
        assert!(matches!(
            build(&req(ProviderKind::OpenCodeGo), &a),
            Err(LlmError::Unsupported(_))
        ));
        let mut r = req(ProviderKind::OpenCodeGo);
        r.session_key = SessionKey::new("s1").ok();
        assert!(build(&r, &a).is_ok());
    }

    #[test]
    fn opencode_needs_no_session_key_and_sends_no_breakpoints() {
        // One Console key: no Go session requirement; the Zen gateway caches prefixes
        // itself, so no cache breakpoints are sent (as on Go).
        let a = Auth::api_key("oc_sk_test");
        let b = build(&req(ProviderKind::OpenCode), &a).unwrap();
        assert_eq!(b.request.cache_points.len(), 0);
        assert_eq!(b.usage.breakpoints.len(), 0);
        // Without a key it is refused before any call.
        assert!(matches!(
            build(&req(ProviderKind::OpenCode), &Auth::default()),
            Err(LlmError::Auth)
        ));
    }

    #[test]
    fn breakpoints_are_recorded_with_their_own_ttl() {
        let mut r = req(ProviderKind::Anthropic);
        r.messages[0].content[0].cache = Some(CacheTtl::FiveMinutes);
        let b = build(&r, &Auth::api_key("k")).unwrap();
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
        assert_eq!(
            b.usage.breakpoints,
            vec![CacheTtl::OneHour, CacheTtl::FiveMinutes]
        );
    }

    #[test]
    fn anthropic_style_wires_and_ollama_get_a_body_rewrite() {
        // Ollama's rewrite is not cache marks: it writes `num_ctx` and `keep_alive`.
        for (p, expect) in [
            (ProviderKind::Anthropic, true),
            (ProviderKind::OpenRouter, true),
            (ProviderKind::VercelAiGateway, true),
            (ProviderKind::OpenAi, false),
            (ProviderKind::Ollama, true),
            (ProviderKind::OpenCodeGo, false),
            (ProviderKind::OpenCode, false),
        ] {
            let planned = request(&req(p.clone()), false).unwrap();
            assert_eq!(!planned.rewrite.is_noop(), expect, "{p}");
        }
        // A local server gets no cache marks and no cache option: rig's Ollama
        // builder rejects `cache` before any HTTP call. Checked through `build`,
        // where the effective endpoint (the loopback clear's condition) is known.
        for p in [
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::OpenAiCompatible {
                base_url: "http://127.0.0.1:8080/v1".into(),
            },
        ] {
            let built = build(&req(p.clone()), &Auth::api_key("k")).unwrap();
            assert!(
                built.request.cache_points.is_empty(),
                "no cache marks for {p}"
            );
        }
        // The gateway dialect refuses the cache option outright, remote or
        // not, so a compatible endpoint's marks are left out too; a native
        // OpenAI endpoint keeps its marks and its bytes.
        let remote = ProviderKind::OpenAiCompatible {
            base_url: "https://compat.example/v1".into(),
        };
        let built = build(&req(remote), &Auth::api_key("k")).unwrap();
        assert!(
            built.request.cache_points.is_empty(),
            "the gateway dialect refuses cache marks, remote or not"
        );
        let native = build(&req(ProviderKind::OpenAi), &Auth::api_key("k")).unwrap();
        assert!(
            !native.request.cache_points.is_empty(),
            "a native OpenAI endpoint keeps its cache marks"
        );
    }

    #[test]
    fn router_models_that_are_not_anthropic_get_no_block_marks() {
        let mut r = req(ProviderKind::OpenRouter);
        r.model.model = "openai/gpt-6.1-terra".into();
        let planned = request(&r, false).unwrap();
        assert!(planned.rewrite.marks.is_some_and(|m| !m.mark_blocks));
        assert!(takes_block_marks("anthropic/claude-haiku-5-5"));
        assert!(!takes_block_marks("deepseek/deepseek-v4"));
    }

    #[test]
    fn a_non_object_schema_is_refused_not_panicked() {
        let mut r = req(ProviderKind::Anthropic);
        r.json_schema = Some(serde_json::json!(42));
        assert!(matches!(
            build(&r, &Auth::api_key("k")),
            Err(LlmError::Unsupported(_))
        ));
    }

    /// The audit: nothing in this crate may reach rig's environment-reading constructors or its
    /// `providers::chatgpt` module (the discouraged `backend-api/codex` route).
    #[test]
    fn no_env_and_no_rig_chatgpt() {
        let forbidden = [
            ["from", "_env"].concat(),
            ["Catalog", "::"].concat(),
            ["providers::", "chatgpt"].concat(),
            ["std::", "env"].concat(),
            ["env::", "var"].concat(),
            ["go_", "new"].concat(),
            ["OPENCODE_API", "_KEY"].concat(),
        ];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            // The audit lists above are built from pieces, so this file cannot match itself.
            for word in &forbidden {
                for (n, line) in text.lines().enumerate() {
                    let doc = line.trim_start().starts_with("//");
                    assert!(
                        doc || !line.contains(word.as_str()),
                        "{path:?}:{} uses {word}",
                        n + 1
                    );
                }
            }
        }
    }
}
