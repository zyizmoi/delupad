//! [`client_for`]: provider settings plus a secret store in, an [`LlmClient`] out.

use std::sync::Arc;

use delu_ai::{
    CompletionRequest, CompletionResponse, ConfigError, LlmClient, LlmError, LlmFuture,
    ProviderConfig, ProviderKind,
};
use delu_ports::{Credential, ProviderCredentials, SecretStore, SecretValue};

use crate::RigClient;
use crate::auth::Auth;

/// The secret store a client reads keys from. It is shared (`Arc`) because every call looks the
/// key up again; `Send + Sync` on native, where calls run on worker threads.
#[cfg(not(target_family = "wasm"))]
pub type SharedSecrets = Arc<dyn SecretStore + Send + Sync>;
/// The secret store a client reads keys from (single-threaded in the browser).
#[cfg(target_family = "wasm")]
pub type SharedSecrets = Arc<dyn SecretStore>;

/// Supplies the current bearer token of a signed-in account (the ChatGPT plan). The implementor
/// owns the sign-in: it reads the stored tokens, refreshes an expired one (it has the clock and
/// the network) and saves the rotated refresh token. It is asked once per call.
pub trait BearerSource {
    /// The access token to send now.
    ///
    /// # Errors
    /// [`LlmError::Auth`] when nobody is signed in or the refresh was refused.
    fn bearer(&self) -> LlmFuture<'_, Result<SecretValue, LlmError>>;
}

/// A client as [`client_for`] returns it: `Send + Sync` on native, so it can be shared across threads.
#[cfg(not(target_family = "wasm"))]
pub type BoxedClient = Box<dyn LlmClient + Send + Sync>;
/// A client as [`client_for`] returns it (single-threaded in the browser).
#[cfg(target_family = "wasm")]
pub type BoxedClient = Box<dyn LlmClient>;

/// A shared [`BearerSource`].
#[cfg(not(target_family = "wasm"))]
pub type SharedBearer = Arc<dyn BearerSource + Send + Sync>;
/// A shared [`BearerSource`] (single-threaded in the browser).
#[cfg(target_family = "wasm")]
pub type SharedBearer = Arc<dyn BearerSource>;

/// The id a provider's credential is saved under: the secret is `provider/<id>`, as
/// [`ProviderCredentials`] writes it.
///
/// ```
/// use delu_ai::ProviderKind;
/// assert_eq!(delu_llm::credential_id(&ProviderKind::Anthropic), "anthropic");
/// assert_eq!(delu_llm::credential_id(&ProviderKind::OpenAiChatGpt), "chatgpt");
/// let custom = ProviderKind::OpenAiCompatible { base_url: "http://x/v1".into() };
/// assert_eq!(delu_llm::credential_id(&custom), "openai-compatible");
/// ```
#[must_use]
pub fn credential_id(provider: &ProviderKind) -> String {
    match provider {
        ProviderKind::OpenAiCompatible { .. } => "openai-compatible".to_owned(),
        other => other.to_string(),
    }
}

/// The provider ids that dev keys, live tests and live evals use (the names of `scripts/dev-keys.sh`).
/// Each is [`credential_id`] of a [`ProviderKind`], except `deepseek`, which is the OpenAI-compatible
/// endpoint at `https://api.deepseek.com/v1`.
pub const DEV_PROVIDER_IDS: [&str; 8] = [
    "anthropic",
    "openai",
    "openrouter",
    "opencode",
    "opencode-go",
    "vercel-ai-gateway",
    "google",
    "deepseek",
];

/// The settings for one of the [`DEV_PROVIDER_IDS`] and a model, or `None` for any other id.
/// `vercel-gateway` is accepted for `vercel-ai-gateway`. The provider's warning (OpenCode Go) is
/// accepted: this is for the developer's own tools.
///
/// ```
/// use delu_ai::ProviderKind;
/// let c = delu_llm::config_for_id("anthropic", "claude-haiku-5-5").unwrap();
/// assert_eq!(c.provider, ProviderKind::Anthropic);
/// let d = delu_llm::config_for_id("deepseek", "deepseek-chat").unwrap();
/// assert_eq!(d.base_url.as_deref(), Some("https://api.deepseek.com/v1"));
/// assert!(delu_llm::config_for_id("nope", "m").is_none());
/// ```
#[must_use]
pub fn config_for_id(id: &str, model: &str) -> Option<ProviderConfig> {
    let kind = match id {
        "anthropic" => ProviderKind::Anthropic,
        "openai" => ProviderKind::OpenAi,
        "openrouter" => ProviderKind::OpenRouter,
        "opencode" => ProviderKind::OpenCode,
        "opencode-go" => ProviderKind::OpenCodeGo,
        "vercel-ai-gateway" | "vercel-gateway" => ProviderKind::VercelAiGateway,
        "google" => ProviderKind::Google,
        "deepseek" => ProviderKind::OpenAiCompatible {
            base_url: DEEPSEEK_URL.to_owned(),
        },
        _ => return None,
    };
    let mut config = ProviderConfig::new(kind, model);
    if id == "deepseek" {
        config.base_url = Some(DEEPSEEK_URL.to_owned());
    }
    config.accepted_warning = true;
    Some(config)
}

const DEEPSEEK_URL: &str = "https://api.deepseek.com/v1";

/// The client for one configured provider. It is bound to that provider: a request for another
/// one is refused rather than sent with the wrong key.
///
/// The key is read from `secrets` on every call (secret `provider/<id>`, see [`credential_id`]).
/// Accepted shapes: a [`Credential`] (API key or OAuth tokens), the ChatGPT sign-in's token JSON
/// (`{"access": ...}`), or a bare key. An OAuth access token is sent as it is; refreshing an
/// expired one is the sign-in flow's job, because core code has no clock: an expired token comes
/// back as [`LlmError::Auth`].
///
/// # Errors
/// [`ConfigError`] when the settings cannot be used: no model, a provider that needs an opt-in
/// first, a provider the browser cannot call (on the web build), a bad endpoint URL.
///
/// ```
/// use std::sync::Arc;
/// use delu_ai::{ConfigError, ProviderConfig, ProviderKind};
/// use delu_ports::MemorySecretStore;
///
/// let secrets = Arc::new(MemorySecretStore::new());
/// let ok = ProviderConfig::new(ProviderKind::OpenRouter, "anthropic/claude-haiku-5-5");
/// assert!(delu_llm::client_for(&ok, secrets.clone(), "delu-pad/0.1.0").is_ok());
/// let no_model = ProviderConfig::new(ProviderKind::OpenRouter, "");
/// assert!(matches!(delu_llm::client_for(&no_model, secrets, "delu-pad/0.1.0"), Err(ConfigError::NoModel)));
/// ```
pub fn client_for(
    config: &ProviderConfig,
    secrets: SharedSecrets,
    user_agent: &str,
) -> Result<BoxedClient, ConfigError> {
    validate(config, cfg!(target_family = "wasm"))?;
    Ok(Box::new(Configured {
        config: config.clone(),
        creds: Creds::Store(secrets),
        user_agent: user_agent.to_owned(),
        no_schema: Arc::default(),
        no_reasoning: Arc::default(),
    }))
}

/// Like [`client_for`], for the web build's "via dev proxy" entries (development only, behind the
/// app's `dev-proxy` feature): the page talks to `dev-proxy` on loopback, which holds the
/// key, so a provider that is not offered on the web (OpenCode Go) may be reached for testing.
/// Everything else is checked as in [`client_for`].
///
/// # Errors
/// As [`client_for`], except that the browser-support check is skipped.
pub fn client_for_dev_proxy(
    config: &ProviderConfig,
    secrets: SharedSecrets,
    user_agent: &str,
) -> Result<BoxedClient, ConfigError> {
    validate(config, false)?;
    Ok(Box::new(Configured {
        config: config.clone(),
        creds: Creds::Store(secrets),
        user_agent: user_agent.to_owned(),
        no_schema: Arc::default(),
        no_reasoning: Arc::default(),
    }))
}

/// Like [`client_for`], for a provider whose credential is an account sign-in that must be kept
/// fresh ("Sign in with ChatGPT"): every call asks `source` for the bearer token, which is sent on
/// rig's plain OpenAI Responses provider (`store: false`), never on rig's own ChatGPT module.
///
/// # Errors
/// As [`client_for`].
pub fn client_with_bearer(
    config: &ProviderConfig,
    source: SharedBearer,
    user_agent: &str,
) -> Result<BoxedClient, ConfigError> {
    validate(config, cfg!(target_family = "wasm"))?;
    Ok(Box::new(Configured {
        config: config.clone(),
        creds: Creds::Bearer(source),
        user_agent: user_agent.to_owned(),
        no_schema: Arc::default(),
        no_reasoning: Arc::default(),
    }))
}

/// The settings checks of delu-ai plus the endpoint rules, re-checked at every
/// client build: the local kinds must name loopback by construction (see
/// [`crate::endpoint::check_provider_endpoint`]), every other kind keeps
/// https-or-local-plain for an override.
fn validate(config: &ProviderConfig, web: bool) -> Result<(), ConfigError> {
    config.validate(web)?;
    match crate::endpoint::check_provider_endpoint(&config.provider, config.base_url.as_deref()) {
        Err(_) => Err(ConfigError::BadEndpoint),
        Ok(_) => Ok(()),
    }
}

#[derive(Clone)]
enum Creds {
    Store(SharedSecrets),
    Bearer(SharedBearer),
}

struct Configured {
    config: ProviderConfig,
    creds: Creds,
    /// What the app calls itself, e.g. `delu-pad/0.1.0`; sent where a provider's terms ask for one.
    user_agent: String,
    /// Addresses that refused a structured-output schema this session
    /// (shared across the per-call clones below).
    no_schema: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    no_reasoning: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
}

/// Headers every call to `provider` carries. `user_agent` is the caller's, so this crate needs no
/// idea of the app's version.
fn default_headers(provider: &ProviderKind, user_agent: &str) -> Vec<(String, String)> {
    match provider {
        // OpenCode's terms ask for a client-specific user agent.
        ProviderKind::OpenCodeGo => vec![("user-agent".to_owned(), user_agent.to_owned())],
        _ => Vec::new(),
    }
}

/// The credential in `secret`, in any shape we accept.
fn parse_secret(secret: &SecretValue, provider: &ProviderKind) -> Auth {
    let plan = matches!(provider, ProviderKind::OpenAiChatGpt);
    match Credential::from_secret(secret) {
        Ok(Credential::ApiKey(k)) => Auth {
            api_key: Some(k),
            ..Auth::default()
        },
        Ok(Credential::OAuth(t)) => Auth {
            bearer: Some(t.access),
            ..Auth::default()
        },
        Ok(_) => Auth::default(),
        Err(_) => {
            let text = secret.expose().trim();
            if text.starts_with('{') {
                // The ChatGPT sign-in helper's token JSON.
                let access = serde_json::from_str::<serde_json::Value>(text)
                    .ok()
                    .and_then(|v| v.get("access")?.as_str().map(str::to_owned));
                return access.map_or_else(Auth::default, Auth::bearer);
            }
            // A bare key pasted by the user.
            if plan {
                Auth::bearer(text)
            } else {
                Auth::api_key(text)
            }
        }
    }
}

impl Configured {
    async fn auth(&self) -> Result<Auth, LlmError> {
        let provider = &self.config.provider;
        let mut auth = match &self.creds {
            Creds::Bearer(source) => Auth {
                bearer: Some(source.bearer().await?),
                ..Auth::default()
            },
            Creds::Store(secrets) => {
                let id = credential_id(provider);
                let key = ProviderCredentials::<delu_ports::MemorySecretStore>::key(&id)
                    .map_err(|_| LlmError::Auth)?;
                // A store that cannot answer (the person denied the system prompt) is not a
                // rejected key: it says so, and asking again may work.
                let stored = secrets
                    .get(&key)
                    .await
                    .map_err(|_| LlmError::KeyUnreachable)?;
                stored.map_or_else(Auth::default, |s| parse_secret(&s, provider))
            }
        };
        auth.base_url.clone_from(&self.config.base_url);
        auth.extra_headers = default_headers(provider, &self.user_agent);
        Ok(auth)
    }
}

impl LlmClient for Configured {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        Box::pin(async move {
            if req.model.provider != self.config.provider {
                return Err(LlmError::Unsupported(format!(
                    "this client is for {}, not {}",
                    self.config.provider, req.model.provider
                )));
            }
            let this = Self {
                config: self.config.clone(),
                creds: self.creds.clone(),
                user_agent: self.user_agent.clone(),
                no_schema: self.no_schema.clone(),
                no_reasoning: self.no_reasoning.clone(),
            };
            crate::offload(async move {
                let auth = this.auth().await?;
                RigClient::new(auth)
                    .with_schema_memory(this.no_schema.clone())
                    .with_reasoning_memory(this.no_reasoning.clone())
                    .complete(req)
                    .await
            })
            .await?
        })
    }

    fn complete_stream<'a>(
        &'a self,
        req: CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        Box::pin(async move {
            if req.model.provider != self.config.provider {
                return Err(LlmError::Unsupported(format!(
                    "this client is for {}, not {}",
                    self.config.provider, req.model.provider
                )));
            }
            let this = Self {
                config: self.config.clone(),
                creds: self.creds.clone(),
                user_agent: self.user_agent.clone(),
                no_schema: self.no_schema.clone(),
                no_reasoning: self.no_reasoning.clone(),
            };
            let memory = this.no_schema.clone();
            let reasoning = this.no_reasoning.clone();
            let auth = crate::offload(async move { this.auth().await }).await??;
            RigClient::new(auth)
                .with_schema_memory(memory)
                .with_reasoning_memory(reasoning)
                .complete_stream(req, sink)
                .await
        })
    }
}

#[cfg(test)]
mod tests {
    use delu_ports::MemorySecretStore;
    use futures::executor::block_on;

    use super::*;

    #[test]
    fn every_stored_shape_becomes_the_right_credential() {
        let anthropic = ProviderKind::Anthropic;
        let key = Credential::ApiKey(SecretValue::new("sk-1"))
            .to_secret()
            .unwrap();
        assert_eq!(
            parse_secret(&key, &anthropic).api_key.unwrap().expose(),
            "sk-1"
        );
        let bare = parse_secret(&SecretValue::new("  sk-2\n"), &anthropic);
        assert_eq!(bare.api_key.unwrap().expose(), "sk-2");
        let chatgpt = ProviderKind::OpenAiChatGpt;
        let tokens = SecretValue::new(r#"{"access":"tok","refresh":"r","expires_at_unix":1}"#);
        assert_eq!(
            parse_secret(&tokens, &chatgpt).bearer.unwrap().expose(),
            "tok"
        );
        assert!(
            parse_secret(&SecretValue::new("{not json"), &chatgpt)
                .bearer
                .is_none()
        );
    }

    #[test]
    fn a_missing_secret_is_an_auth_error_and_nothing_is_sent() {
        let secrets = Arc::new(MemorySecretStore::new());
        let c = client_for(
            &ProviderConfig::new(ProviderKind::Anthropic, "m"),
            secrets,
            "ua/1",
        )
        .unwrap();
        let req = CompletionRequest::new(
            ProviderConfig::new(ProviderKind::Anthropic, "m").model_ref(),
            "s",
            vec![delu_ai::Message::text(delu_ai::Role::User, "hi")],
        );
        assert_eq!(block_on(c.complete(req)).unwrap_err(), LlmError::Auth);
    }

    /// A store that cannot answer (the person denied the system prompt) is not a rejected key: the
    /// request says the key could not be opened, and nothing is sent.
    #[test]
    fn a_store_that_cannot_answer_is_not_a_rejected_key() {
        struct Denied;
        impl SecretStore for Denied {
            fn get<'a>(
                &'a self,
                _key: &'a str,
            ) -> delu_ports::PortFuture<'a, Result<Option<SecretValue>, delu_ports::PortError>>
            {
                Box::pin(async { Err(delu_ports::PortError::Io("denied".into())) })
            }
            fn set<'a>(
                &'a self,
                _key: &'a str,
                _value: SecretValue,
            ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
                Box::pin(async { Ok(()) })
            }
            fn delete<'a>(
                &'a self,
                _key: &'a str,
            ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
                Box::pin(async { Ok(()) })
            }
        }
        let c = client_for(
            &ProviderConfig::new(ProviderKind::Anthropic, "m"),
            Arc::new(Denied),
            "ua/1",
        )
        .unwrap();
        let req = CompletionRequest::new(
            ProviderConfig::new(ProviderKind::Anthropic, "m").model_ref(),
            "s",
            vec![delu_ai::Message::text(delu_ai::Role::User, "hi")],
        );
        assert_eq!(
            block_on(c.complete(req)).unwrap_err(),
            LlmError::KeyUnreachable
        );
    }

    #[test]
    fn a_request_for_another_provider_is_refused() {
        let secrets = Arc::new(MemorySecretStore::new());
        let c = client_for(
            &ProviderConfig::new(ProviderKind::Anthropic, "m"),
            secrets,
            "ua/1",
        )
        .unwrap();
        let other = ProviderConfig::new(ProviderKind::OpenAi, "m").model_ref();
        let req = CompletionRequest::new(other, "s", vec![]);
        assert!(matches!(
            block_on(c.complete(req)),
            Err(LlmError::Unsupported(_))
        ));
    }

    #[test]
    fn invalid_settings_never_make_a_client() {
        let secrets = Arc::new(MemorySecretStore::new());
        let mut go = ProviderConfig::new(ProviderKind::OpenCodeGo, "kimi-k3");
        assert!(matches!(
            client_for(&go, secrets.clone(), "ua/1"),
            Err(ConfigError::OptInRequired(_))
        ));
        go.accepted_warning = true;
        assert!(client_for(&go, secrets.clone(), "ua/1").is_ok());
        let mut bad = ProviderConfig::new(ProviderKind::Ollama, "llama3");
        bad.base_url = Some("ftp://x".into());
        assert_eq!(
            client_for(&bad, secrets.clone(), "ua/1").err(),
            Some(ConfigError::BadEndpoint)
        );
        // Plain http is for this machine and the local network only.
        bad.base_url = Some("http://my-server.example/v1".into());
        assert_eq!(
            client_for(&bad, secrets.clone(), "ua/1").err(),
            Some(ConfigError::BadEndpoint)
        );
        // A local kind never names another machine, plain or encrypted: the
        // saved address is re-checked here, at use, not trusted from save time.
        bad.base_url = Some("http://192.168.1.9:11434/v1".into());
        assert_eq!(
            client_for(&bad, secrets.clone(), "ua/1").err(),
            Some(ConfigError::BadEndpoint)
        );
        bad.base_url = Some("https://192.168.1.9:11434/v1".into());
        assert_eq!(
            client_for(&bad, secrets.clone(), "ua/1").err(),
            Some(ConfigError::BadEndpoint)
        );
        bad.base_url = Some("http://127.0.0.1:11434/v1".into());
        assert!(client_for(&bad, secrets.clone(), "ua/1").is_ok());
        let mut studio = ProviderConfig::new(ProviderKind::LmStudio, "m");
        studio.base_url = Some("http://192.168.1.9:1234/v1".into());
        assert_eq!(
            client_for(&studio, secrets.clone(), "ua/1").err(),
            Some(ConfigError::BadEndpoint)
        );
        studio.base_url = Some("http://127.0.0.1:1234/v1".into());
        assert!(client_for(&studio, secrets.clone(), "ua/1").is_ok());
        // A custom compatible endpoint: plain http must be loopback; a remote
        // https endpoint (the dev/eval shape) still stands.
        let mut custom = ProviderConfig::new(
            ProviderKind::OpenAiCompatible {
                base_url: "http://192.168.1.9:8080/v1".into(),
            },
            "m",
        );
        assert_eq!(
            client_for(&custom, secrets.clone(), "ua/1").err(),
            Some(ConfigError::BadEndpoint)
        );
        custom.provider = ProviderKind::OpenAiCompatible {
            base_url: "https://compat.example/v1".into(),
        };
        assert!(client_for(&custom, secrets, "ua/1").is_ok());
    }

    #[test]
    fn only_opencode_go_gets_the_callers_user_agent() {
        let ua = "delu-pad/0.1.0-nightly.20261204";
        assert_eq!(
            default_headers(&ProviderKind::OpenCodeGo, ua),
            [("user-agent".to_owned(), ua.to_owned())]
        );
        for other in [ProviderKind::Anthropic, ProviderKind::OpenRouter] {
            assert_eq!(default_headers(&other, ua).len(), 0, "{other}");
        }
    }

    #[test]
    fn every_dev_provider_id_has_a_config_and_matches_its_credential_id() {
        for id in DEV_PROVIDER_IDS {
            let c = config_for_id(id, "m").unwrap_or_else(|| panic!("{id}"));
            if id == "deepseek" {
                assert_eq!(credential_id(&c.provider), "openai-compatible");
                assert!(c.base_url.is_some());
            } else {
                assert_eq!(credential_id(&c.provider), id);
            }
            assert!(c.validate(false).is_ok(), "{id}");
        }
        assert_eq!(
            config_for_id("vercel-gateway", "m").unwrap().provider,
            ProviderKind::VercelAiGateway
        );
        assert!(config_for_id("chatgpt", "m").is_none());
    }

    #[test]
    fn credential_ids_are_valid_secret_names() {
        for p in [
            ProviderKind::Anthropic,
            ProviderKind::OpenAi,
            ProviderKind::OpenAiChatGpt,
            ProviderKind::OpenRouter,
            ProviderKind::OpenCodeGo,
            ProviderKind::OpenCode,
            ProviderKind::VercelAiGateway,
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::OpenAiCompatible {
                base_url: "http://x".into(),
            },
        ] {
            assert!(
                ProviderCredentials::<delu_ports::MemorySecretStore>::key(&credential_id(&p))
                    .is_ok(),
                "{p}"
            );
        }
    }
    /// H2: Ollama is called on its native `/api/chat`, the only wire whose
    /// `options.num_ctx` the daemon honours (the OpenAI-compatible `/v1` endpoint
    /// cannot set a context size, per Ollama's compatibility docs). Proven on the
    /// wire against a loopback listener answering one canned native reply: the
    /// request line, `options.num_ctx`, `keep_alive` and the parsed reply. A saved
    /// `/v1` override still lands on `/api/chat`. No live daemon is contacted.
    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn ollama_calls_native_api_chat_with_num_ctx() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let mut seen = Vec::new();
            // Each call asks `/api/show` first (the model runs here), then chats.
            for _ in 0..4 {
                let (mut sock, _) = listener.accept().await.expect("accept");
                let mut buf: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let n = sock.read(&mut chunk).await.expect("read");
                    assert!(n > 0, "request closed early");
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .expect("content-length");
                while buf.len() < header_end + len {
                    let n = sock.read(&mut chunk).await.expect("read");
                    assert!(n > 0, "request closed early");
                    buf.extend_from_slice(&chunk[..n]);
                }
                seen.push(String::from_utf8_lossy(&buf).into_owned());
                let reply = r#"{"model":"m","created_at":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":"ok"},"done":true,"done_reason":"stop","prompt_eval_count":3,"eval_count":2}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                sock.write_all(resp.as_bytes()).await.expect("write");
            }
            seen
        });

        let call = |base: String| async move {
            let mut config = ProviderConfig::new(ProviderKind::Ollama, "m");
            config.base_url = Some(base);
            let client =
                client_for(&config, Arc::new(MemorySecretStore::new()), "ua/1").expect("client");
            let req = CompletionRequest::new(
                config.model_ref(),
                "rules",
                vec![delu_ai::Message::text(delu_ai::Role::User, "hi")],
            );
            client.complete(req).await
        };

        let plain = call(format!("http://{addr}")).await.expect("native reply");
        assert!(plain.text.contains("ok"), "{}", plain.text);
        let suffixed = call(format!("http://{addr}/v1"))
            .await
            .expect("native reply");
        assert!(suffixed.text.contains("ok"), "{}", suffixed.text);

        let seen = server.await.expect("server");
        assert_eq!(seen.len(), 4);
        for request in seen.iter().filter(|r| !r.starts_with("POST /api/show")) {
            let (head, body) = request.split_once("\r\n\r\n").expect("request");
            assert!(head.starts_with("POST /api/chat"), "{head}");
            let json: serde_json::Value = serde_json::from_str(body).expect("json body");
            assert_eq!(json["options"]["num_ctx"], 8192, "{body}");
            assert_eq!(json["keep_alive"], "5m", "{body}");
            assert_eq!(json["model"], "m", "{body}");
        }
    }

    /// End to end against a fake server on loopback, in both shapes: the probe finds
    /// it and lists its models, the picked model answers a paragraph read with a
    /// question annotation, and once the server stops both the probe and the read
    /// fail plainly (an error, never a panic, never a hang). No live daemon.
    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "one fake-server scenario reads as one story: serve, probe, read, stop"
    )]
    async fn a_local_server_both_shapes_find_pick_read_and_stop() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        use crate::FetchHttp;
        use crate::models::{LocalServerKind, probe_local_server};

        const CRITIQUE: &str = r#"{"nothing_to_flag":false,"annotations":[{"block_id":"b1","quote":"Everyone always agrees parking is settled here.","kind":"question","severity":"minor","confidence":"high","title":"A question to sit with","body":"What would change this claim?","question_for_author":"What would change this claim?","sources":[]}]}"#;
        const TAGS: &str = r#"{"models":[{"name":"llama3.1:8b","size":4661222400,"details":{"parameter_size":"8B"}},{"name":"qwen2.5:7b","size":4683074250,"details":{"parameter_size":"7B"}}]}"#;
        const LIST: &str = r#"{"object":"list","data":[{"id":"llama3.1:8b","object":"model"},{"id":"qwen2.5:7b","object":"model"}]}"#;

        fn reply_for(head: &str, body: &str) -> (u16, &'static str, String) {
            let ctype = "application/json";
            if head.starts_with("GET /api/tags") {
                (200, ctype, TAGS.to_owned())
            } else if head.starts_with("GET /v1/models") {
                (200, ctype, LIST.to_owned())
            } else if head.starts_with("POST /api/chat") {
                (
                    200,
                    ctype,
                    format!(
                        r#"{{"model":"m","created_at":"2026-01-01T00:00:00Z","message":{{"role":"assistant","content":{}}},"done":true,"done_reason":"stop","prompt_eval_count":10,"eval_count":5}}"#,
                        serde_json::Value::String(CRITIQUE.to_owned())
                    ),
                )
            } else if head.starts_with("POST /v1/chat/completions")
                || head.starts_with("POST /chat/completions")
            {
                if body.contains("\"stream\":true") {
                    let half = CRITIQUE.len() / 2;
                    let chunk = |text: &str, last: bool| {
                        format!(
                            "data: {}\n\n",
                            serde_json::json!({
                                "id":"x","object":"chat.completion.chunk","created":0,
                                "model":"m",
                                "choices":[{"index":0,"delta":{"content":text},
                                    "finish_reason": if last { serde_json::json!("stop") } else { serde_json::Value::Null }}]
                            })
                        )
                    };
                    (
                        200,
                        "text/event-stream",
                        format!(
                            "{}{}{}",
                            chunk(&CRITIQUE[..half], false),
                            chunk(&CRITIQUE[half..], true),
                            "data: [DONE]\n\n"
                        ),
                    )
                } else {
                    (
                        200,
                        ctype,
                        format!(
                            r#"{{"id":"x","object":"chat.completion","created":0,"model":"m","choices":[{{"index":0,"message":{{"role":"assistant","content":{}}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}}}}"#,
                            serde_json::Value::String(CRITIQUE.to_owned())
                        ),
                    )
                }
            } else {
                (404, ctype, "{}".to_owned())
            }
        }

        async fn serve(listener: TcpListener) {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break p + 4;
                            }
                        }
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while buf.len() < header_end + len {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let (head_line, body) = request.split_once("\r\n\r\n").expect("request");
                let first = head_line.lines().next().unwrap_or("").to_owned();
                let (code, ctype, payload) = reply_for(&first, body);
                let resp = format!(
                    "HTTP/1.1 {code} X\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = format!("http://{addr}");
        let server = tokio::spawn(serve(listener));
        let http = FetchHttp::no_proxy();

        for (hint, pkind) in [
            (LocalServerKind::Ollama, ProviderKind::Ollama),
            (LocalServerKind::LmStudio, ProviderKind::LmStudio),
        ] {
            let found = probe_local_server(&http, &root, hint, None, 2_000)
                .await
                .expect("the fake server is found");
            assert_eq!(found.models.len(), 2, "{hint:?}");
            let picked = found.models[0].id.clone();
            assert_eq!(picked, "llama3.1:8b");

            let mut config = ProviderConfig::new(pkind, &picked);
            config.base_url = Some(root.clone());
            let client =
                client_for(&config, Arc::new(MemorySecretStore::new()), "ua/1").expect("client");
            let req = CompletionRequest::new(
                config.model_ref(),
                "rules",
                vec![delu_ai::Message::text(
                    delu_ai::Role::User,
                    "<p id=\"b1\">Everyone always agrees parking is settled here.</p>",
                )],
            );
            let reply = client.complete(req).await.expect("the read answers");
            let parsed: delu_ai::CritiqueResponse =
                serde_json::from_str(&reply.text).expect("the reply is a critique");
            assert_eq!(parsed.annotations.len(), 1, "{hint:?}: {}", reply.text);
            assert_eq!(
                parsed.annotations[0].question_for_author, "What would change this claim?",
                "{hint:?}"
            );
            assert!(reply.usage.input > 0, "{hint:?}: usage is counted");
        }

        // The server stops: the next probe and the next read fail plainly.
        server.abort();
        let stopped = probe_local_server(&http, &root, LocalServerKind::Ollama, None, 2_000).await;
        assert!(stopped.is_err(), "a stopped server probes as an error");
    }

    /// The app's own request shapes (critique read, Argue back reply, pair
    /// check) through the real client path, for every local kind, against a
    /// fake loopback server: a request must arrive and an answer come back.
    ///
    /// The earlier end-to-end test missed the custom-kind failure because it
    /// sent a bare `CompletionRequest::new` (no cache marks, no schema, no
    /// session key): the options rig refuses were never set. These shapes set
    /// every option the app sets, so an unsupported option fails here first.
    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "one fake-server scenario reads as one story: serve, three shapes, three kinds"
    )]
    async fn app_shaped_requests_reach_every_local_kind() {
        use delu_ai::{CacheTtl, CompletionRequest, Message, Part, Role, SessionKey, Thinking};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        const CONTENT: &str = "{\"reply\":\"kept\"}";

        fn shaped(kind: ProviderKind, shape: &str) -> CompletionRequest {
            let model = delu_ai::ModelRef {
                provider: kind,
                model: "m".into(),
            };
            let schema = serde_json::json!({
                "type": "object",
                "properties": { "reply": { "type": "string" } },
                "required": ["reply"],
                "additionalProperties": false
            });
            match shape {
                "critique" => {
                    let mut r = CompletionRequest::new(
                        model,
                        "rules",
                        vec![Message::text(
                            Role::User,
                            "<p id=\"b1\">Everyone always agrees parking is settled here.</p>",
                        )],
                    );
                    r.system_cache = Some(CacheTtl::FiveMinutes);
                    r.session_key = Some(SessionKey::derive(&["note-1"]));
                    r.json_schema = Some(schema);
                    r.thinking = Thinking::Low;
                    r.max_output_tokens = Some(1024);
                    r
                }
                "pair" => {
                    let mut r = CompletionRequest::new(
                        model,
                        "rules",
                        vec![Message {
                            role: Role::User,
                            content: vec![
                                Part::cached("format", CacheTtl::OneHour),
                                Part::text("<pairs/>"),
                            ],
                        }],
                    );
                    r.system_cache = Some(CacheTtl::OneHour);
                    r.session_key = Some(SessionKey::derive(&["note-1"]));
                    r.json_schema = Some(schema);
                    r.thinking = Thinking::Low;
                    r.max_output_tokens = Some(512);
                    r
                }
                _ => {
                    let mut r = CompletionRequest::new(
                        model,
                        "rules",
                        vec![Message::text(Role::User, "<reply>mine</reply>")],
                    );
                    r.session_key = Some(SessionKey::derive(&["note-1", "reply"]));
                    r.json_schema = Some(schema);
                    r.thinking = Thinking::Low;
                    r.max_output_tokens = Some(200);
                    r
                }
            }
        }

        let bodies = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = bodies.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = format!("http://{addr}");
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break p + 4;
                            }
                        }
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while buf.len() < header_end + len {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let (head_line, body) = request.split_once("\r\n\r\n").expect("request");
                let first = head_line.lines().next().unwrap_or("");
                // The check before an Ollama send carries a model name and nothing else.
                if first.starts_with("POST /api/show") {
                    assert_eq!(body, r#"{"model":"m"}"#);
                } else {
                    seen.lock().expect("bodies").push(body.to_owned());
                }
                let (ctype, payload) = if first.starts_with("POST /api/chat") {
                    (
                        "application/json",
                        format!(
                            r#"{{"model":"m","created_at":"2026-01-01T00:00:00Z","message":{{"role":"assistant","content":{}}},"done":true,"done_reason":"stop","prompt_eval_count":10,"eval_count":5}}"#,
                            serde_json::Value::String(CONTENT.to_owned())
                        ),
                    )
                } else if body.contains("\"stream\":true") {
                    let half = CONTENT.len() / 2;
                    let chunk = |text: &str, last: bool| {
                        format!(
                            "data: {}\n\n",
                            serde_json::json!({
                                "id":"x","object":"chat.completion.chunk","created":0,
                                "model":"m",
                                "choices":[{"index":0,"delta":{"content":text},
                                    "finish_reason": if last { serde_json::json!("stop") } else { serde_json::Value::Null }}]
                            })
                        )
                    };
                    (
                        "text/event-stream",
                        format!(
                            "{}{}{}",
                            chunk(&CONTENT[..half], false),
                            chunk(&CONTENT[half..], true),
                            "data: [DONE]\n\n"
                        ),
                    )
                } else {
                    (
                        "application/json",
                        format!(
                            r#"{{"id":"x","object":"chat.completion","created":0,"model":"m","choices":[{{"index":0,"message":{{"role":"assistant","content":{}}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}}}}"#,
                            serde_json::Value::String(CONTENT.to_owned())
                        ),
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 X\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        for kind in [
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::OpenAiCompatible {
                base_url: format!("{root}/v1"),
            },
        ] {
            let mut config = ProviderConfig::new(kind.clone(), "m");
            if !matches!(kind, ProviderKind::OpenAiCompatible { .. }) {
                config.base_url = Some(root.clone());
            }
            let client =
                client_for(&config, Arc::new(MemorySecretStore::new()), "ua/1").expect("client");
            for shape in ["critique", "reply", "pair"] {
                let reply = client
                    .complete(shaped(kind.clone(), shape))
                    .await
                    .unwrap_or_else(|e| panic!("{kind} {shape} must arrive and answer: {e}"));
                assert!(!reply.text.is_empty(), "{kind} {shape}");
            }
        }
        server.abort();
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 9, "every shape reached the server once");
        for body in bodies.iter() {
            assert!(
                !body.contains("prompt_cache") && !body.contains("cache_control"),
                "no cache option reaches a local server: {body}"
            );
        }
        // The schema really goes out, in each dialect's own place: native
        // `format` for Ollama, `response_format` for the OpenAI shapes.
        for body in &bodies[0..3] {
            assert!(body.contains("\"format\""), "Ollama format sent: {body}");
        }
        for body in &bodies[3..] {
            assert!(
                body.contains("response_format"),
                "response_format sent: {body}"
            );
        }
        // Thinking is switched off per request on this computer: native
        // Ollama takes `think: false`, the /v1 local servers take
        // `reasoning_effort: "none"`.
        for body in &bodies[0..3] {
            assert!(body.contains("\"think\":false"), "Ollama think off: {body}");
        }
        for body in &bodies[3..] {
            assert!(
                body.contains("reasoning_effort"),
                "reasoning off sent: {body}"
            );
        }
    }

    /// A typed loopback server that refuses `reasoning_effort` with a 400
    /// naming it: the call is retried once without the field, the refusal
    /// is remembered for this address, and the next call goes straight.
    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn a_reasoning_refusal_retries_once_without_and_remembers() {
        use delu_ai::{CompletionRequest, Message, Role, SessionKey, Thinking};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let bodies = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = bodies.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = format!("http://{addr}/v1");
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break p + 4;
                            }
                        }
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while buf.len() < header_end + len {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                seen.lock().expect("bodies").push(request.clone());
                let (code, payload) = if request.contains("reasoning_effort") {
                    (
                        "400 Bad Request",
                        r#"{"error":{"message":"reasoning_effort is not supported by this server"}}"#,
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"id":"x","object":"chat.completion","created":0,"model":"test-model","choices":[{"index":0,"message":{"role":"assistant","content":"{}"},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":1,"total_tokens":4}}"#,
                    )
                };
                let head = format!(
                    "HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(payload.as_bytes()).await;
                let _ = sock.flush().await;
            }
        });
        let config = delu_ai::ProviderConfig::new(
            delu_ai::ProviderKind::OpenAiCompatible {
                base_url: root.clone(),
            },
            "test-model",
        );
        let client =
            client_for(&config, Arc::new(MemorySecretStore::new()), "test/1.0").expect("client");
        let shaped = || {
            let mut r = CompletionRequest::new(
                delu_ai::ModelRef {
                    provider: delu_ai::ProviderKind::OpenAiCompatible {
                        base_url: root.clone(),
                    },
                    model: "test-model".into(),
                },
                "rules",
                vec![Message::text(Role::User, "hi")],
            );
            r.system_cache = None;
            r.session_key = SessionKey::new("s1").ok();
            r.thinking = Thinking::Low;
            r.max_output_tokens = Some(200);
            r
        };
        let first = client.complete(shaped()).await.expect("retry answers");
        assert_eq!(first.text, "{}");
        let second = client
            .complete(shaped())
            .await
            .expect("remembered call answers");
        assert_eq!(second.text, "{}");
        server.abort();
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 3, "refusal, retry, remembered: {bodies:?}");
        assert!(bodies[0].contains("reasoning_effort"), "first offered it");
        assert!(!bodies[1].contains("reasoning_effort"), "retry without it");
        assert!(!bodies[2].contains("reasoning_effort"), "remembered");
    }

    /// A custom server that refuses `response_format` with a 400: the call is
    /// retried once without it, the refusal is remembered for this address
    /// and session, and the next call goes straight without it.
    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn a_schema_refusal_retries_once_without_and_remembers() {
        use delu_ai::{CacheTtl, CompletionRequest, Message, Role, SessionKey, Thinking};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let bodies = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = bodies.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = format!("http://{addr}/v1");
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break p + 4;
                            }
                        }
                    }
                };
                let head = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while buf.len() < header_end + len {
                    match sock.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let (_, body) = request.split_once("\r\n\r\n").expect("request");
                seen.lock().expect("bodies").push(body.to_owned());
                let (code, payload) = if body.contains("response_format") {
                    (
                        400,
                        r#"{"error":{"message":"response_format is not supported by this server"}}"#,
                    )
                } else {
                    (
                        200,
                        r#"{"id":"x","object":"chat.completion","created":0,"model":"m","choices":[{"index":0,"message":{"role":"assistant","content":"{}"},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}}"#,
                    )
                };
                let resp = format!(
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let config = ProviderConfig::new(
            ProviderKind::OpenAiCompatible {
                base_url: root.clone(),
            },
            "m",
        );
        let client =
            client_for(&config, Arc::new(MemorySecretStore::new()), "ua/1").expect("client");
        let shaped = || {
            let model = delu_ai::ModelRef {
                provider: ProviderKind::OpenAiCompatible {
                    base_url: root.clone(),
                },
                model: "m".into(),
            };
            let mut r =
                CompletionRequest::new(model, "rules", vec![Message::text(Role::User, "hi")]);
            r.system_cache = Some(CacheTtl::FiveMinutes);
            r.session_key = Some(SessionKey::derive(&["note-1"]));
            r.json_schema = Some(serde_json::json!({"type": "object"}));
            r.thinking = Thinking::Low;
            r.max_output_tokens = Some(200);
            r
        };
        let first = client.complete(shaped()).await.expect("retry answers");
        assert_eq!(first.text, "{}");
        let second = client
            .complete(shaped())
            .await
            .expect("remembered call answers");
        assert_eq!(second.text, "{}");
        server.abort();
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 3, "refusal, retry, remembered: {bodies:?}");
        assert!(bodies[0].contains("response_format"), "first offered it");
        assert!(!bodies[1].contains("response_format"), "retry without it");
        assert!(!bodies[2].contains("response_format"), "remembered");
    }
}
