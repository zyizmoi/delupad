//! Builds the [`LlmClient`] the reader runs on from what the settings page holds.
//!
//! * Mock (the default): `MockLlm`, no network.
//! * Real providers: `delu-llm` (rig-core), the same code natively and in the browser (over fetch).
//! * ChatGPT: rig's plain OpenAI provider with the signed-in account's bearer token, kept fresh by
//!   `chatgpt::Bearer` (native only).
//! * Local fake server (dev only): the same path, pointed at `scripts/fake-llm-server.py`.
//!
//! The client is always held behind the `delu_ai::LlmClient` trait.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use delu_ai::{
    CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, MockLlm, ModelRef,
    ProviderConfig, ProviderKind,
};
use delu_llm::Auth as ProviderAuth;
use delu_ports::{MemorySecretStore, SecretStore, SecretValue};
use delu_reader::SharedLlm;

use crate::delu_settings::Provider;

/// Where the dev-only fake server listens (scripts/fake-llm-server.py).
pub(crate) const FAKE_ORIGIN: &str = "http://127.0.0.1:8819";
/// The key sent to the fake server. Not a secret.
const FAKE_KEY: &str = "sk-fake-local";
/// Where the dev proxy listens (scripts/dev-proxy). It adds the real key from the developer's keychain.
#[cfg(feature = "dev-proxy")]
pub(crate) const PROXY_ORIGIN: &str = "http://127.0.0.1:8830";
/// What the page sends in place of a key. The proxy discards it. Not a secret.
#[cfg(feature = "dev-proxy")]
const PROXY_KEY: &str = "dev-proxy";

/// A shared client. Native clients must be `Send` so a run can wait off the UI thread.
#[cfg(not(target_family = "wasm"))]
pub(crate) type Shared = SharedLlm<dyn LlmClient + Send + Sync>;
/// A shared client (the web build is single-threaded).
#[cfg(target_family = "wasm")]
pub(crate) type Shared = SharedLlm<dyn LlmClient>;

/// The built client, shared.
pub(crate) type SharedClient = SharedLlm<Llm>;

/// The one switch every remote client passes through: while the consent sheet is unanswered, the
/// client refuses without reaching the provider. UI paths open the sheet before they call; this
/// makes a path that forgets unable to send.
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

/// The session's client type: one concrete wrapper, so the session need not be generic over the
/// provider and can switch it at run time. The inner client is private: every call goes through
/// the hold check above.
#[derive(Clone)]
pub(crate) struct Llm {
    inner: Shared,
    hold: HoldFlag,
}

impl Llm {
    fn new(inner: Shared, hold: HoldFlag) -> Self {
        Self { inner, hold }
    }

    /// A gated client over a test double (the counting `MockLlm` the hold tests use).
    #[cfg(test)]
    pub(crate) fn test_client(inner: Shared, held: bool) -> Self {
        let hold = HoldFlag::new();
        hold.set(held);
        Self::new(inner, hold)
    }

    /// The gate of a test client, to flip it when the sheet is confirmed.
    #[cfg(test)]
    pub(crate) fn test_hold(&self) -> HoldFlag {
        self.hold.clone()
    }
}

impl LlmClient for Llm {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        if self.hold.held() {
            return Box::pin(futures::future::ready(Err(LlmError::Unsupported(
                "Delu is waiting for you to confirm where your draft goes".to_owned(),
            ))));
        }
        self.inner.complete(req)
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
        self.inner.complete_stream(req, sink)
    }
}

/// What the settings say the reader should run on. Equal choices build equal clients.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) provider: Provider,
    pub(crate) model: String,
    /// The API key from the secret store, if one is saved.
    pub(crate) key: Option<SecretValue>,
    /// Someone is signed in with ChatGPT (only asked for that provider).
    pub(crate) chatgpt: bool,
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Choice")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("key", &self.key.as_ref().map(|_| "<set>"))
            .field("chatgpt", &self.chatgpt)
            .finish()
    }
}

/// A built client.
pub(crate) struct Built {
    pub(crate) client: SharedLlm<Llm>,
    pub(crate) model: ModelRef,
    /// True for the mock model (no network; the UI pretends a little latency).
    pub(crate) mock: bool,
    /// Why this choice cannot run (no key, ...). Check me shows it; automatic runs stay calm.
    pub(crate) refusal: Option<String>,
    /// The consent gate every call of this client passes through.
    pub(crate) hold: HoldFlag,
}

/// The backend, its endpoint override and the credential for `c`. `None` for the mock.
pub(crate) struct Target {
    pub(crate) kind: ProviderKind,
    pub(crate) auth: ProviderAuth,
}

/// The harness target of a choice, or why it cannot run.
pub(crate) fn target(c: &Choice) -> Result<Option<Target>, String> {
    let kind = match c.provider {
        Provider::Mock => return Ok(None),
        Provider::LocalFake => {
            // The model names the dialect the fake server speaks.
            return Ok(Some(if c.model.contains("openai") {
                let mut auth = ProviderAuth::api_key(FAKE_KEY);
                auth.base_url = Some(format!("{FAKE_ORIGIN}/v1"));
                Target {
                    kind: ProviderKind::OpenAiCompatible {
                        base_url: format!("{FAKE_ORIGIN}/v1"),
                    },
                    auth,
                }
            } else {
                let mut auth = ProviderAuth::api_key(FAKE_KEY);
                auth.base_url = Some(format!("{FAKE_ORIGIN}/anthropic/v1"));
                Target {
                    kind: ProviderKind::Anthropic,
                    auth,
                }
            }));
        }
        #[cfg(feature = "dev-proxy")]
        p if p.is_dev_proxy() => {
            // The same client as the real provider, pointed at the proxy's route for it.
            let (kind, route) = match p {
                Provider::ProxyAnthropic => (ProviderKind::Anthropic, "anthropic"),
                Provider::ProxyOpenAi => (ProviderKind::OpenAi, "openai"),
                Provider::ProxyOpenRouter => (ProviderKind::OpenRouter, "openrouter"),
                Provider::ProxyOpenCodeGo => (ProviderKind::OpenCodeGo, "opencode-go"),
                _ => (ProviderKind::VercelAiGateway, "vercel-ai-gateway"),
            };
            let mut auth = ProviderAuth::api_key(PROXY_KEY);
            // OpenCode Go's base is the account root; its client adds `/openai/v1` itself.
            auth.base_url = Some(if route == "opencode-go" {
                format!("{PROXY_ORIGIN}/{route}")
            } else {
                format!("{PROXY_ORIGIN}/{route}/v1")
            });
            return Ok(Some(Target { kind, auth }));
        }
        p => p
            .kind()
            .ok_or_else(|| "this provider is not available".to_owned())?,
    };
    let caps = kind.capabilities();
    if cfg!(target_family = "wasm") && !kind.available_on_web() {
        return Err(format!("{} cannot run in the browser", c.provider.name()));
    }
    let auth = match (caps.auth, c.key.as_ref().filter(|k| !k.expose().is_empty())) {
        (delu_ai::AuthMethod::ApiKey, Some(k)) => ProviderAuth {
            api_key: Some(k.clone()),
            ..ProviderAuth::default()
        },
        (delu_ai::AuthMethod::ApiKey, None) => {
            return Err(format!(
                "Add your {} key in Settings, or pick Mock",
                c.provider.name()
            ));
        }
        (delu_ai::AuthMethod::ChatGptOAuth, _) if !c.chatgpt => {
            return Err("Sign in with ChatGPT in Settings, or pick Mock".to_owned());
        }
        // The token itself is asked for on every call (`chatgpt::Bearer`).
        (delu_ai::AuthMethod::ChatGptOAuth, _) => ProviderAuth::default(),
        _ => ProviderAuth::default(),
    };
    Ok(Some(Target { kind, auth }))
}

/// Where a ChatGPT call gets its (refreshed) token. Native only: the web build cannot sign in.
#[cfg(not(target_family = "wasm"))]
pub(crate) type Bearer = delu_llm::SharedBearer;
/// Where a ChatGPT call gets its token (never on the web).
#[cfg(target_family = "wasm")]
pub(crate) type Bearer = ();

/// Builds the client for `c`. `bearer` serves the ChatGPT provider.
pub(crate) fn build(c: &Choice, bearer: Option<&Bearer>) -> Built {
    let mock_model = ModelRef {
        provider: ProviderKind::Ollama,
        model: "mock".into(),
    };
    let mock = |refusal: Option<String>| {
        let hold = HoldFlag::new();
        Built {
            client: SharedLlm::new(Llm::new(SharedLlm::new(MockLlm::new()), hold.clone())),
            model: mock_model.clone(),
            mock: true,
            refusal,
            hold,
        }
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
                Ok(client) => {
                    let hold = HoldFlag::new();
                    Built {
                        client: SharedLlm::new(Llm::new(client, hold.clone())),
                        model,
                        mock: false,
                        refusal: None,
                        hold,
                    }
                }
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
            super::bridge::drive(store.set(&id, key.clone()));
        }
        // The dev proxy entries may reach providers the web build does not offer (OpenCode Go).
        #[cfg(feature = "dev-proxy")]
        if t.auth
            .api_key
            .as_ref()
            .is_some_and(|k| k.expose() == PROXY_KEY)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_client_gate_blocks_every_completion_while_held() {
        let mock = Arc::new(MockLlm::new());
        let shared: Arc<dyn LlmClient + Send + Sync> = mock.clone();
        let hold = HoldFlag::new();
        hold.set(true);
        let client = Llm::new(shared, hold.clone());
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

    fn choice(provider: Provider, key: Option<&str>) -> Choice {
        Choice {
            provider,
            model: provider.models().first().copied().unwrap_or("").to_owned(),
            key: key.map(SecretValue::new),
            chatgpt: false,
        }
    }

    #[cfg(feature = "dev-proxy")]
    #[test]
    fn a_dev_proxy_entry_calls_the_proxy_with_a_placeholder_and_no_real_key() {
        let t = target(&choice(Provider::ProxyAnthropic, None))
            .unwrap()
            .unwrap();
        assert_eq!(t.kind, ProviderKind::Anthropic);
        assert_eq!(
            t.auth.base_url.as_deref(),
            Some("http://127.0.0.1:8830/anthropic/v1")
        );
        assert_eq!(
            t.auth.api_key.as_ref().map(SecretValue::expose),
            Some("dev-proxy")
        );
        let g = target(&choice(Provider::ProxyVercelGateway, None))
            .unwrap()
            .unwrap();
        assert_eq!(g.kind, ProviderKind::VercelAiGateway);
        assert_eq!(
            g.auth.base_url.as_deref(),
            Some("http://127.0.0.1:8830/vercel-ai-gateway/v1")
        );
        assert!(!build(&choice(Provider::ProxyOpenAi, None), None).mock);
    }

    #[test]
    fn mock_is_the_default_and_needs_nothing() {
        let c = choice(Provider::default(), None);
        assert_eq!(c.provider, Provider::Mock);
        let b = build(&c, None);
        assert!(b.mock && b.refusal.is_none());
    }

    #[test]
    fn a_real_provider_without_a_key_is_refused_and_says_what_to_do() {
        let b = build(&choice(Provider::Anthropic, None), None);
        assert!(
            b.refusal
                .as_deref()
                .is_some_and(|m| m.contains("Anthropic key"))
        );
        assert!(b.mock, "nothing real is ever called without a key");
    }

    #[test]
    fn a_key_picks_the_provider_kind_and_goes_into_the_credential_only() {
        let t = target(&choice(Provider::OpenAi, Some("sk-test")))
            .unwrap()
            .unwrap();
        assert_eq!(t.kind, ProviderKind::OpenAi);
        assert!(
            !format!("{:?}", choice(Provider::OpenAi, Some("sk-test"))).contains("sk-test"),
            "Debug hides the key"
        );
        assert!(!format!("{:?}", t.auth).contains("sk-test"));
    }

    #[test]
    fn the_fake_server_speaks_both_dialects_on_loopback() {
        let a = target(&Choice {
            provider: Provider::LocalFake,
            model: "fake-anthropic".into(),
            key: None,
            chatgpt: false,
        })
        .unwrap()
        .unwrap();
        assert_eq!(a.kind, ProviderKind::Anthropic);
        assert_eq!(
            a.auth.base_url.as_deref(),
            Some("http://127.0.0.1:8819/anthropic/v1")
        );
        let o = target(&Choice {
            provider: Provider::LocalFake,
            model: "fake-openai-compatible".into(),
            key: None,
            chatgpt: false,
        })
        .unwrap()
        .unwrap();
        assert!(matches!(o.kind, ProviderKind::OpenAiCompatible { .. }));
        assert_eq!(o.auth.base_url.as_deref(), Some("http://127.0.0.1:8819/v1"));
    }

    #[test]
    fn chatgpt_needs_a_sign_in_and_then_runs_on_the_bearer() {
        assert!(target(&choice(Provider::ChatGpt, None)).is_err());
        let signed_in = Choice {
            chatgpt: true,
            ..choice(Provider::ChatGpt, None)
        };
        let t = target(&signed_in).unwrap().unwrap();
        assert_eq!(t.kind, ProviderKind::OpenAiChatGpt);
        assert!(t.auth.api_key.is_none());
    }

    #[test]
    fn local_servers_need_no_key() {
        let t = target(&choice(Provider::Ollama, None)).unwrap().unwrap();
        assert_eq!(t.kind, ProviderKind::Ollama);
    }
}
