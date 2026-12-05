//! The one egress for every remote send.
//!
//! `Egress` owns the raw LLM client and the raw HTTP client in private fields and checks the
//! consent hold before either can write to a socket. The reader, the relation checks, the voice
//! router and the Jev decision gate all send through it; a path that forgets the UI gate still
//! cannot send. This module is the only one in `apps/delu-pad/src` allowed to construct a raw
//! client (see the source scan in the tests).
//!
//! Nothing here is new network surface: the hosts and switches are the ones in
//! `docs/architecture/network.md`. `docs/plans/consent-egress.md` is the design.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use delu_ai::{
    CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, MockLlm, ModelRef,
    ProviderConfig, ProviderKind,
};
use delu_ports::{
    HttpClient, HttpRequest, HttpResponse, MemorySecretStore, PortError, PortFuture, SecretStore,
};
use delu_reader::SharedLlm;

use crate::delu_reader::provider::{Bearer, Choice, Target, target};
use crate::delu_settings::Provider;

/// Where a ChatGPT sign-in or token refresh sends. Native only.
#[cfg(not(target_family = "wasm"))]
pub(crate) type HttpArc = Arc<dyn HttpClient + Send + Sync>;
/// Where a ChatGPT sign-in or token refresh sends (never on the web).
#[cfg(target_family = "wasm")]
pub(crate) type HttpArc = Arc<dyn HttpClient>;

/// The HTTP client of a provider egress: built on the first send, so a mock or an LLM-only
/// session never builds reqwest (which needs a crypto provider in tests).
#[derive(Default)]
struct LazyFetch(std::sync::OnceLock<delu_llm::FetchHttp>);

impl HttpClient for LazyFetch {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        self.0.get_or_init(delu_llm::FetchHttp::new).send(request)
    }
}

fn lazy_http() -> HttpArc {
    Arc::new(LazyFetch::default())
}

/// A shared LLM client (the native one must cross threads for a run off the UI thread).
#[cfg(not(target_family = "wasm"))]
pub(crate) type Shared = SharedLlm<dyn LlmClient + Send + Sync>;
/// A shared LLM client (the web build is single-threaded).
#[cfg(target_family = "wasm")]
pub(crate) type Shared = SharedLlm<dyn LlmClient>;

/// The shared built client.
pub(crate) type SharedClient = SharedLlm<Egress>;

/// The consent gate. One atomic, shared by every clone of an `Egress` and by the UI.
#[derive(Clone, Default)]
pub(crate) struct HoldFlag(Arc<AtomicBool>);

impl HoldFlag {
    pub(crate) fn new() -> Self {
        Self::default()
    }
    pub(crate) fn set(&self, held: bool) {
        self.0.store(held, Ordering::Relaxed);
    }
    pub(crate) fn held(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// One remote send, gated. The inner clients are private: every completion and every HTTP send
/// passes the hold first.
pub(crate) struct Egress {
    hold: HoldFlag,
    llm: Shared,
    http: HttpArc,
}

impl Egress {
    fn new(hold: HoldFlag, llm: Shared, http: HttpArc) -> Self {
        Self { hold, llm, http }
    }

    /// A gated LLM and HTTP client over test doubles, for the Jev and title tests.
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(crate) fn with_fake_llm_http(
        inner: Shared,
        http: impl HttpClient + Send + Sync + 'static,
        held: bool,
    ) -> Self {
        let hold = HoldFlag::new();
        hold.set(held);
        Self::new(hold, inner, Arc::new(http))
    }

    /// A gated HTTP client over a counting test double, for the Jev path.
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(crate) fn with_fake_http(
        hold: HoldFlag,
        http: impl HttpClient + Send + Sync + 'static,
    ) -> Self {
        Self::new(hold, SharedLlm::new(MockLlm::new()), Arc::new(http))
    }

    /// The gate of a test client, to flip it when the sheet is confirmed.
    #[cfg(test)]
    pub(crate) fn test_hold(&self) -> HoldFlag {
        self.hold.clone()
    }
}

impl LlmClient for Egress {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        if self.hold.held() {
            return Box::pin(futures::future::ready(Err(LlmError::Unsupported(
                "Delu is waiting for you to confirm where your draft goes".to_owned(),
            ))));
        }
        self.llm.complete(req)
    }

    fn complete_stream<'a>(
        &'a self,
        req: CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        if self.hold.held() {
            return Box::pin(futures::future::ready(Err(LlmError::Unsupported(
                "Delu is waiting for you to confirm where your draft goes".to_owned(),
            ))));
        }
        self.llm.complete_stream(req, sink)
    }
}

impl HttpClient for Egress {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        if self.hold.held() {
            return Box::pin(futures::future::ready(Err(PortError::Unsupported(
                "Delu is waiting for you to confirm where your draft goes".to_owned(),
            ))));
        }
        self.http.send(request)
    }
}

/// A built client and the flag the UI flips.
pub(crate) struct Built {
    pub(crate) client: SharedClient,
    pub(crate) model: ModelRef,
    /// True for the mock model (no network; the UI pretends a little latency).
    pub(crate) mock: bool,
    /// Why this choice cannot run (no key, ...). Check me shows it; automatic runs stay calm.
    pub(crate) refusal: Option<String>,
    /// The consent gate every call of this client passes through.
    pub(crate) hold: HoldFlag,
}

/// Builds the egress for `c`. `bearer` serves the ChatGPT provider.
pub(crate) fn build(c: &Choice, bearer: Option<&Bearer>, hold: HoldFlag) -> Built {
    let mock_model = ModelRef {
        provider: ProviderKind::Ollama,
        model: "mock".into(),
    };
    let mock = |refusal: Option<String>| Built {
        client: SharedLlm::new(Egress::new(
            hold.clone(),
            SharedLlm::new(MockLlm::new()),
            lazy_http(),
        )),
        model: mock_model.clone(),
        mock: true,
        refusal,
        hold: hold.clone(),
    };
    match target(c) {
        Ok(None) => mock(None),
        Err(e) => mock(Some(e)),
        Ok(Some(t)) => {
            let model = ModelRef {
                provider: t.kind.clone(),
                model: if c.provider == Provider::LocalFake {
                    "claude-haiku-5-5".into()
                } else {
                    c.model.clone()
                },
            };
            match new_client(&t, &model.model, bearer) {
                Ok(client) => Built {
                    client: SharedLlm::new(Egress::new(hold.clone(), client, lazy_http())),
                    model,
                    mock: false,
                    refusal: None,
                    hold,
                },
                Err(e) => Built {
                    refusal: Some(e),
                    ..mock(None)
                },
            }
        }
    }
}

/// THE constructor of a real provider client: one call into `delu-llm`, which reads the key from a
/// secret store on every call. Here the key of the choice goes into a session-only store.
fn new_client(t: &Target, model: &str, bearer: Option<&Bearer>) -> Result<Shared, String> {
    let mut config = ProviderConfig::new(t.kind.clone(), model);
    config.base_url.clone_from(&t.auth.base_url);
    // The settings page shows the provider's warning and asks before it can be chosen at all.
    config.accepted_warning = true;
    let client = if matches!(t.kind, ProviderKind::OpenAiChatGpt) {
        new_chatgpt(&config, bearer)?
    } else {
        let store = MemorySecretStore::new();
        if let Some(key) = &t.auth.api_key {
            let id = format!("provider/{}", delu_llm::credential_id(&t.kind));
            crate::delu_reader::bridge::drive(store.set(&id, key.clone()));
        }
        // The dev proxy entries may reach providers the web build does not offer (OpenCode Go).
        #[cfg(feature = "dev-proxy")]
        if t.auth
            .api_key
            .as_ref()
            .is_some_and(|k| k.expose() == crate::delu_reader::provider::PROXY_KEY)
        {
            return delu_llm::client_for_dev_proxy(
                &config,
                Arc::new(store),
                &crate::buildinfo::user_agent(),
            )
            .map(SharedLlm::from)
            .map_err(|e| e.to_string());
        }
        delu_llm::client_for(&config, Arc::new(store), &crate::buildinfo::user_agent())
            .map_err(|e| e.to_string())?
    };
    Ok(SharedLlm::from(client))
}

#[cfg(not(target_family = "wasm"))]
fn new_chatgpt(
    config: &ProviderConfig,
    bearer: Option<&Bearer>,
) -> Result<delu_llm::BoxedClient, String> {
    let source = bearer.ok_or_else(|| "Sign in with ChatGPT in Settings".to_owned())?;
    delu_llm::client_with_bearer(config, Arc::clone(source), &crate::buildinfo::user_agent())
        .map_err(|e| e.to_string())
}

#[cfg(target_family = "wasm")]
fn new_chatgpt(_: &ProviderConfig, _: Option<&Bearer>) -> Result<delu_llm::BoxedClient, String> {
    Err("ChatGPT cannot run in the browser".to_owned())
}

/// The one HTTP client for a ChatGPT sign-in or token refresh.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn oauth_http() -> HttpArc {
    Arc::new(delu_llm::NativeHttp::new())
}

/// The one HTTP client for the pinned embedding-model download.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn model_http() -> HttpArc {
    Arc::new(delu_llm::NativeHttp::following_https_redirects())
}

/// The web debug probe (`__delu.ai`): one rig call with fixed text, through the one egress module.
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
pub(crate) async fn probe(provider: &str, base_url: &str, key: &str) -> String {
    use delu_ai::{CacheTtl, Message, Part, Role, SessionKey};
    use delu_ports::SecretValue;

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
    let client = match delu_llm::client_for(&config, secrets, &crate::buildinfo::user_agent()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_gate_blocks_every_completion_while_held() {
        let mock = Arc::new(MockLlm::new());
        let shared: Arc<dyn LlmClient + Send + Sync> = mock.clone();
        let hold = HoldFlag::new();
        hold.set(true);
        let client = Egress::new(hold.clone(), shared, lazy_http());
        let req = || {
            CompletionRequest::new(
                ModelRef {
                    provider: ProviderKind::Anthropic,
                    model: "claude-haiku-5-5".into(),
                },
                "",
                Vec::new(),
            )
        };
        let blocked = futures::executor::block_on(client.complete(req())).unwrap_err();
        assert!(
            blocked
                .to_string()
                .contains("confirm where your draft goes")
        );
        assert_eq!(mock.calls(), 0, "the gate reached the provider");
        hold.set(false);
        let _ = futures::executor::block_on(client.complete(req())).unwrap();
        assert_eq!(mock.calls(), 1);
    }

    #[test]
    fn the_http_gate_blocks_every_send_while_held() {
        let http = delu_ports::ReplayHttp::new();
        let hold = HoldFlag::new();
        hold.set(true);
        let egress = Egress::with_fake_http(hold.clone(), http.clone());
        let req = || HttpRequest::new(delu_ports::HttpMethod::Post, "https://example.test");
        let blocked = futures::executor::block_on(egress.send(req())).unwrap_err();
        assert!(matches!(blocked, PortError::Unsupported(_)));
        assert!(http.seen().is_empty());
        hold.set(false);
        let _ = futures::executor::block_on(egress.send(req()));
        assert_eq!(http.seen().len(), 1);
    }

    /// The one allowlisted file. Everything else in `src` must reach the network through it.
    #[test]
    fn only_egress_builds_raw_clients() {
        const BANNED: [&str; 10] = [
            "FetchHttp::new",
            "FetchHttp::default",
            "NativeHttp::new",
            "NativeHttp::following_https_redirects",
            "client_for(",
            "client_for_dev_proxy(",
            "client_with_bearer(",
            "delu_llm::FetchHttp",
            "delu_llm::NativeHttp",
            "delu_llm::client_for*",
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root.clone()];
        let mut found = Vec::new();
        while let Some(dir) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in read.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                if path.file_name().and_then(|n| n.to_str()) == Some("delu_egress.rs") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for (n, line) in text.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or("");
                    for token in BANNED {
                        if code.contains(token) {
                            let rel = path.strip_prefix(&root).unwrap_or(&path);
                            found.push(format!("{}:{}: {token}", rel.display(), n + 1));
                        }
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "raw clients outside delu_egress.rs: {found:?}"
        );
    }
}
