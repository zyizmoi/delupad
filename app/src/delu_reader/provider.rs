//! Builds the [`LlmClient`] the reader runs on from what the settings page holds.
//!
//! * Mock (the default): `MockLlm`, no network.
//! * Native: the AI SDK harness inside QuickJS (`delu-js-host`), over reqwest.
//! * Web: the same harness bundle in the page (`web_harness.rs`), over the browser's fetch.
//! * Local fake server (dev only): the same two paths, pointed at `scripts/fake-llm-server.py`.
//!
//! The client is always held behind the `delu_ai::LlmClient` trait, so another implementation
//! (for example a Rust one) can replace the harness without touching the reader.

use std::fmt;
use std::sync::Arc;

use delu_ai::{
    CompletionRequest, CompletionResponse, HarnessAuth, LlmClient, LlmError, LlmFuture, MockLlm,
    ModelRef, ProviderKind,
};

use crate::delu_settings::Provider;

/// Where the dev-only fake server listens (scripts/fake-llm-server.py).
pub(crate) const FAKE_ORIGIN: &str = "http://127.0.0.1:8819";
/// The key sent to the fake server. Not a secret.
const FAKE_KEY: &str = "sk-fake-local";

/// A shared client. Native clients must be `Send` so a run can wait off the UI thread.
#[cfg(not(target_family = "wasm"))]
pub(crate) type Shared = Arc<dyn LlmClient + Send + Sync>;
/// A shared client (the web build is single-threaded).
#[cfg(target_family = "wasm")]
pub(crate) type Shared = Arc<dyn LlmClient>;

/// The session's client type: one concrete wrapper, so the session need not be generic over the
/// provider and can switch it at run time.
#[derive(Clone)]
pub(crate) struct Llm(pub(crate) Shared);

impl LlmClient for Llm {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        self.0.complete(req)
    }
}

/// What the settings say the reader should run on. Equal choices build equal clients.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) provider: Provider,
    pub(crate) model: String,
    /// The API key from the secret store, if one is saved.
    pub(crate) key: Option<String>,
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Choice")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("key", &self.key.as_ref().map(|_| "<set>"))
            .finish()
    }
}

/// A built client.
pub(crate) struct Built {
    pub(crate) client: Arc<Llm>,
    pub(crate) model: ModelRef,
    /// True for the mock model (no network; the UI pretends a little latency).
    pub(crate) mock: bool,
    /// Why this choice cannot run (no key, ...). Check me shows it; automatic runs stay quiet.
    pub(crate) refusal: Option<String>,
}

/// The backend, its endpoint override and the credential for `c`. `None` for the mock.
pub(crate) struct Target {
    pub(crate) kind: ProviderKind,
    pub(crate) auth: HarnessAuth,
}

/// The harness target of a choice, or why it cannot run.
pub(crate) fn target(c: &Choice) -> Result<Option<Target>, String> {
    let kind = match c.provider {
        Provider::Mock => return Ok(None),
        Provider::LocalFake => {
            // The model names the dialect the fake server speaks.
            return Ok(Some(if c.model.contains("openai") {
                let mut auth = HarnessAuth::api_key(FAKE_KEY);
                auth.base_url = Some(format!("{FAKE_ORIGIN}/v1"));
                Target {
                    kind: ProviderKind::OpenAiCompatible {
                        base_url: format!("{FAKE_ORIGIN}/v1"),
                    },
                    auth,
                }
            } else {
                let mut auth = HarnessAuth::api_key(FAKE_KEY);
                auth.base_url = Some(format!("{FAKE_ORIGIN}/anthropic/v1"));
                Target {
                    kind: ProviderKind::Anthropic,
                    auth,
                }
            }));
        }
        p => p
            .kind()
            .ok_or_else(|| "this provider is not available".to_owned())?,
    };
    let caps = kind.capabilities();
    if cfg!(target_family = "wasm") && !kind.available_on_web() {
        return Err(format!("{} cannot run in the browser", c.provider.name()));
    }
    let auth = match (caps.auth, c.key.as_deref().filter(|k| !k.is_empty())) {
        (delu_ai::AuthMethod::ApiKey, Some(k)) => HarnessAuth::api_key(k),
        (delu_ai::AuthMethod::ApiKey, None) => {
            return Err(format!(
                "Add your {} key in Settings, or pick Mock",
                c.provider.name()
            ));
        }
        (delu_ai::AuthMethod::ChatGptOAuth, _) => {
            return Err("Sign in with ChatGPT is not built yet".to_owned());
        }
        _ => HarnessAuth::default(),
    };
    Ok(Some(Target { kind, auth }))
}

/// Builds the client for `c`.
pub(crate) fn build(c: &Choice) -> Built {
    let mock_model = ModelRef {
        provider: ProviderKind::Ollama,
        model: "mock".into(),
    };
    let mock = |refusal: Option<String>| Built {
        client: Arc::new(Llm(Arc::new(MockLlm::new()))),
        model: mock_model.clone(),
        mock: true,
        refusal,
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
            match new_client(&t) {
                Ok(client) => Built {
                    client: Arc::new(Llm(client)),
                    model,
                    mock: false,
                    refusal: None,
                },
                Err(e) => Built {
                    refusal: Some(e),
                    ..mock(None)
                },
            }
        }
    }
}

/// THE constructor of a real provider client: the one place that knows what runs behind
/// `delu_ai::LlmClient`. Today that is the AI SDK harness (web: the page's bundle; desktop:
/// QuickJS). The planned `delu-llm` (rig) constructor replaces the two bodies below with a single
/// call, `delu_llm::client(&t.kind, &t.auth)`; nothing else in the app changes.
#[cfg(target_family = "wasm")]
fn new_client(t: &Target) -> Result<Shared, String> {
    Ok(Arc::new(delu_ai::HarnessClient::new(
        super::web_harness::WebHarness,
        t.auth.clone(),
    )))
}

/// See the web version.
#[cfg(not(target_family = "wasm"))]
fn new_client(t: &Target) -> Result<Shared, String> {
    if HARNESS_JS.is_empty() {
        return Err("This build has no AI harness (packages/ai-harness was not built; install bun and rebuild)".to_owned());
    }
    Ok(Arc::new(native::LazyJs::new(t.auth.clone())))
}

/// The bundle that `build.rs` wrote: empty when it could not be built.
#[cfg(not(target_family = "wasm"))]
const HARNESS_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/ai-harness.js"));

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::sync::{Arc, Mutex, PoisonError};

    use delu_ai::{
        CompletionRequest, CompletionResponse, HarnessAuth, LlmClient, LlmError, LlmFuture,
    };
    use delu_js_host::{HostConfig, JsHost, JsLlmClient, ReqwestClient};

    /// A harness client that starts its QuickJS thread on the first request, not at start-up.
    pub(super) struct LazyJs {
        auth: HarnessAuth,
        client: Mutex<Option<Arc<JsLlmClient>>>,
    }

    impl LazyJs {
        pub(super) fn new(auth: HarnessAuth) -> Self {
            Self {
                auth,
                client: Mutex::new(None),
            }
        }

        fn get(&self) -> Result<Arc<JsLlmClient>, LlmError> {
            let mut slot = self.client.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(c) = slot.as_ref() {
                return Ok(Arc::clone(c));
            }
            let host = JsHost::start(HostConfig::new(
                super::HARNESS_JS,
                Arc::new(ReqwestClient::new()),
            ))
            .map_err(|e| LlmError::Network(e.to_string()))?;
            let c = Arc::new(JsLlmClient::new(host, self.auth.clone()));
            *slot = Some(Arc::clone(&c));
            Ok(c)
        }
    }

    impl LlmClient for LazyJs {
        fn complete(
            &self,
            req: CompletionRequest,
        ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
            Box::pin(async move {
                let c = self.get()?;
                c.complete(req).await
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(provider: Provider, key: Option<&str>) -> Choice {
        Choice {
            provider,
            model: provider.models().first().copied().unwrap_or("").to_owned(),
            key: key.map(str::to_owned),
        }
    }

    #[test]
    fn mock_is_the_default_and_needs_nothing() {
        let c = choice(Provider::default(), None);
        assert_eq!(c.provider, Provider::Mock);
        let b = build(&c);
        assert!(b.mock && b.refusal.is_none());
    }

    #[test]
    fn a_real_provider_without_a_key_is_refused_and_says_what_to_do() {
        let b = build(&choice(Provider::Anthropic, None));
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
        })
        .unwrap()
        .unwrap();
        assert!(matches!(o.kind, ProviderKind::OpenAiCompatible { .. }));
        assert_eq!(o.auth.base_url.as_deref(), Some("http://127.0.0.1:8819/v1"));
    }

    #[test]
    fn chatgpt_sign_in_is_not_built_yet() {
        assert!(target(&choice(Provider::ChatGpt, None)).is_err());
    }

    #[test]
    fn local_servers_need_no_key() {
        let t = target(&choice(Provider::Ollama, None)).unwrap().unwrap();
        assert_eq!(t.kind, ProviderKind::Ollama);
    }
}
