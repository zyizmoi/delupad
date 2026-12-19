//! What each provider can do, and the settings the UI stores for one.
//!
//! This is data only: the HTTP work lives behind [`LlmClient`](crate::LlmClient), implemented
//! on every platform by `delu-llm` (rig-core).

use serde::{Deserialize, Serialize};

use crate::client::{CacheTtl, ModelRef, ProviderKind};

/// Whether a provider can be called from a browser page (CORS).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WebSupport {
    /// The provider allows browser calls.
    Yes,
    /// It does not (blocked CORS, loopback-only sign-in, or tokens must stay out of the browser).
    No,
    /// It depends on how the user configured the server (local servers).
    DependsOnServer,
    /// Browser access has not been checked yet; the web build hides these providers.
    Unknown,
}

/// How a provider is signed in to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AuthMethod {
    /// A pasted API key.
    ApiKey,
    /// "Sign in with `ChatGPT`" `OAuth` (PKCE, loopback redirect).
    ChatGptOAuth,
    /// No credential (local servers).
    None,
}

/// What a provider supports.
// Reason: each flag is an independent yes/no fact the settings UI reads by name.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// Callable from the web build.
    pub web: WebSupport,
    /// Sign-in method.
    pub auth: AuthMethod,
    /// Honours explicit cache breakpoints (Anthropic style).
    pub explicit_cache_breakpoints: bool,
    /// Accepts the one-hour cache TTL.
    pub one_hour_cache: bool,
    /// Needs a stable session key on every request.
    pub requires_session_key: bool,
    /// Accepts a strict JSON schema natively (otherwise the reply is validated locally).
    pub native_structured_output: bool,
    /// A warning to show before the user opts in, if the provider needs one.
    pub warning: Option<&'static str>,
}

/// The OpenCode Go terms warning, shown before a Go key (or the built-in alpha key) is used.
pub const GO_WARNING: &str = "OpenCode Go is meant for coding agents. Using it for note critique may be treated as outside its terms and your key could be throttled or revoked.";

impl ProviderKind {
    /// What this provider supports. The settings UI hides providers whose
    /// [`Capabilities::web`] is [`WebSupport::No`] in the web build.
    ///
    /// ```
    /// use delu_ai::{ProviderKind, WebSupport};
    /// assert_eq!(ProviderKind::Anthropic.capabilities().web, WebSupport::Yes);
    /// assert_eq!(ProviderKind::OpenCodeGo.capabilities().web, WebSupport::No);
    /// assert!(ProviderKind::OpenCodeGo.capabilities().warning.is_some());
    /// ```
    pub fn capabilities(&self) -> Capabilities {
        let base = Capabilities {
            web: WebSupport::Yes,
            auth: AuthMethod::ApiKey,
            explicit_cache_breakpoints: false,
            one_hour_cache: false,
            requires_session_key: false,
            native_structured_output: true,
            warning: None,
        };
        match self {
            Self::OpenAi | Self::Google => base,
            Self::Anthropic | Self::OpenRouter => Capabilities {
                explicit_cache_breakpoints: true,
                one_hour_cache: true,
                ..base
            },
            // Base URLs: OpenAI-compatible `https://ai-gateway.vercel.sh/v1`, Anthropic Messages
            // `https://ai-gateway.vercel.sh`; bearer AI Gateway key. Caching is either the
            // Anthropic `cache_control` passthrough or `providerOptions.gateway.caching = "auto"`.
            // CORS is unchecked.
            Self::VercelAiGateway => Capabilities {
                web: WebSupport::Unknown,
                explicit_cache_breakpoints: true,
                one_hour_cache: true,
                ..base
            },
            Self::OpenAiChatGpt => Capabilities {
                web: WebSupport::No,
                auth: AuthMethod::ChatGptOAuth,
                native_structured_output: false,
                ..base
            },
            // One Console key (`oc_sk_…`), pay-as-you-go models. Web support was checked
            // 13 Dec 2026: the model-list GET answers CORS `*`, but inference preflight
            // (OPTIONS) answers 404 with no CORS headers, so the browser build hides it
            // until the inference endpoints pass the same check.
            Self::OpenCode => Capabilities {
                web: WebSupport::Unknown,
                ..base
            },
            Self::OpenCodeGo => Capabilities {
                web: WebSupport::No,
                requires_session_key: true,
                // Automatic prefix caching, routed by the session header; no breakpoints are sent.
                explicit_cache_breakpoints: false,
                warning: Some(GO_WARNING),
                ..base
            },
            Self::Ollama | Self::LmStudio | Self::OpenAiCompatible { .. } => Capabilities {
                web: WebSupport::DependsOnServer,
                auth: AuthMethod::None,
                native_structured_output: false,
                ..base
            },
        }
    }

    /// True when the provider may be offered on the web build (known to work, or up to the
    /// user's server). Providers whose browser support is `No` or `Unknown` are hidden.
    pub fn available_on_web(&self) -> bool {
        matches!(
            self.capabilities().web,
            WebSupport::Yes | WebSupport::DependsOnServer
        )
    }
    /// True when the provider runs on the user's own machine: Ollama, LM Studio, or an
    /// OpenAI-compatible endpoint on a loopback address. Local tiers ask questions only
    /// (BRIEF §5.6 tier 1; see [`LOCAL_TIER_KINDS`](crate::LOCAL_TIER_KINDS)).
    ///
    /// ```
    /// use delu_ai::ProviderKind;
    /// assert!(ProviderKind::Ollama.is_local());
    /// assert!(ProviderKind::LmStudio.is_local());
    /// assert!(!ProviderKind::Anthropic.is_local());
    /// let local = ProviderKind::OpenAiCompatible { base_url: "http://127.0.0.1:11434/v1".into() };
    /// assert!(local.is_local());
    /// let remote = ProviderKind::OpenAiCompatible { base_url: "https://api.example.com/v1".into() };
    /// assert!(!remote.is_local());
    /// ```
    pub fn is_local(&self) -> bool {
        match self {
            Self::Ollama | Self::LmStudio => true,
            Self::OpenAiCompatible { base_url } => loopback_host(base_url),
            _ => false,
        }
    }
}

/// Whether `url` names a loopback host: `localhost`, a `127.0.0.0/8` address or `::1`,
/// with any userinfo, port and path ignored. A name that merely starts with one of those
/// (`127.0.0.1.example`) is not loopback.
fn loopback_host(url: &str) -> bool {
    let after = url.split("://").nth(1).unwrap_or(url);
    let authority = after.split('/').next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let (host, bracketed) = match hostport.strip_prefix('[') {
        Some(rest) => (rest.split(']').next().unwrap_or(""), true),
        None => (hostport.split(':').next().unwrap_or(""), false),
    };
    host_is_loopback(host, bracketed)
}

/// Whether one written host is loopback itself, strictly: a loopback address
/// literal, or the name `localhost` (with any subdomains of it, which resolve
/// through the same local entry, and an optional trailing dot). LAN addresses
/// never qualify. IPv4-mapped IPv6 loopback (`::ffff:127.0.0.1`) does.
/// Odd IPv4 spellings (`127.1`, hex, integer) are names here, never loopback:
/// `Ipv4Addr`'s parser accepts only the dotted quad.
///
/// This is the one loopback parser: `delu-llm`'s endpoint check and the local
/// tier (`ProviderKind::is_local`) both read it, so the spellings a save
/// accepts are exactly the spellings the local rules cover.
pub fn host_is_loopback(host: &str, bracketed: bool) -> bool {
    use std::net::{Ipv4Addr, Ipv6Addr};
    // A dotted quad (`127.0.0.1.`) is refused, never re-read as the bare
    // address: the trailing dot belongs to names, and the strict check
    // never accepted the dotted spelling.
    if !bracketed
        && host
            .strip_suffix('.')
            .is_some_and(|s| s.parse::<Ipv4Addr>().is_ok())
    {
        return false;
    }
    if bracketed {
        return host.parse::<Ipv6Addr>().is_ok_and(|a| {
            a.is_loopback()
                || a.to_ipv4_mapped()
                    .is_some_and(|v4: Ipv4Addr| v4.is_loopback())
        });
    }
    if let Ok(v4) = host.parse::<Ipv4Addr>() {
        return v4.is_loopback();
    }
    let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    name == "localhost" || name.strip_suffix(".localhost").is_some()
}

/// Why a [`ProviderConfig`] cannot be used.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// No model is picked and the provider has no default to stand in
    /// ([`ProviderKind::default_model`]).
    #[error("Choose a model in Settings \u{203a} Delu AI.")]
    NoModel,
    /// The provider needs the user to accept its warning first.
    #[error("{0}")]
    OptInRequired(&'static str),
    /// The provider cannot run in the web build.
    #[error("{0} cannot run in the browser")]
    NotOnWeb(String),
    /// A custom endpoint has no usable URL.
    #[error("the endpoint URL must start with http:// or https://")]
    BadEndpoint,
}

/// The settings for one provider and model, as the settings UI stores them. Credentials are
/// kept separately (in the secret store).
///
/// ```
/// use delu_ai::{ConfigError, ProviderConfig, ProviderKind};
/// let mut c = ProviderConfig::new(ProviderKind::OpenCodeGo, "kimi-k3");
/// assert!(matches!(c.validate(false), Err(ConfigError::OptInRequired(_))));
/// c.accepted_warning = true;
/// assert!(c.validate(false).is_ok());
/// assert!(c.validate(true).is_err(), "not on the web");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// Backend.
    pub provider: ProviderKind,
    /// Model id.
    pub model: String,
    /// Endpoint override (required for `OpenAiCompatible`, optional elsewhere).
    pub base_url: Option<String>,
    /// Cache TTL for automatic runs.
    pub cache_ttl: CacheTtl,
    /// The user accepted the provider's warning.
    pub accepted_warning: bool,
}

impl ProviderConfig {
    /// A config with defaults: no endpoint override, the one-hour TTL where supported.
    pub fn new(provider: ProviderKind, model: impl Into<String>) -> Self {
        let cache_ttl = if provider.capabilities().one_hour_cache {
            CacheTtl::OneHour
        } else {
            CacheTtl::FiveMinutes
        };
        Self {
            provider,
            model: model.into(),
            base_url: None,
            cache_ttl,
            accepted_warning: false,
        }
    }

    /// The model this config runs: the pick, or with no pick (an empty saved model) the
    /// provider's own default ([`ProviderKind::default_model`]). Empty only for a provider
    /// with no default, which [`ProviderConfig::validate`] refuses.
    ///
    /// ```
    /// use delu_ai::{GO_DEFAULT_MODEL, ProviderConfig, ProviderKind};
    /// assert_eq!(ProviderConfig::new(ProviderKind::OpenCodeGo, "").effective_model(), GO_DEFAULT_MODEL);
    /// assert_eq!(ProviderConfig::new(ProviderKind::OpenCodeGo, "glm-5.2").effective_model(), "glm-5.2");
    /// assert_eq!(ProviderConfig::new(ProviderKind::Ollama, " ").effective_model(), "");
    /// ```
    pub fn effective_model(&self) -> &str {
        let pick = self.model.trim();
        if pick.is_empty() {
            self.provider.default_model().unwrap_or("")
        } else {
            &self.model
        }
    }

    /// The model reference for requests ([`ProviderConfig::effective_model`]).
    pub fn model_ref(&self) -> ModelRef {
        ModelRef {
            provider: self.provider.clone(),
            model: self.effective_model().to_owned(),
        }
    }

    /// Checks the config. `web` is true in the browser build.
    ///
    /// # Errors
    /// See [`ConfigError`].
    pub fn validate(&self, web: bool) -> Result<(), ConfigError> {
        if self.effective_model().is_empty() {
            return Err(ConfigError::NoModel);
        }
        if web && !self.provider.available_on_web() {
            return Err(ConfigError::NotOnWeb(self.provider.to_string()));
        }
        if let Some(w) = self.provider.capabilities().warning
            && !self.accepted_warning
        {
            return Err(ConfigError::OptInRequired(w));
        }
        let url = match (&self.provider, &self.base_url) {
            (ProviderKind::OpenAiCompatible { base_url }, over) => {
                Some(over.as_ref().unwrap_or(base_url))
            }
            (_, over) => over.as_ref(),
        };
        if let Some(u) = url
            && !(u.starts_with("http://") || u.starts_with("https://"))
        {
            return Err(ConfigError::BadEndpoint);
        }
        Ok(())
    }
}

/// What to do after a failed request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RetryClass {
    /// Try again, after this many milliseconds if the provider said so.
    Retry {
        /// Suggested wait.
        after_ms: Option<u64>,
    },
    /// Do not retry.
    Fatal,
}

/// Classifies an error: rate limits, overload, 5xx and transport errors are retried; auth,
/// quota, truncation and bad replies are not. Plan-mode (`ChatGPT`) calls must never be retried
/// blindly, so pass `plan_mode` to turn every class into [`RetryClass::Fatal`].
///
/// ```
/// use delu_ai::{LlmError, RetryClass, classify_error};
/// let e = LlmError::RateLimited { retry_after_ms: Some(2_000) };
/// assert_eq!(classify_error(&e, false), RetryClass::Retry { after_ms: Some(2_000) });
/// assert_eq!(classify_error(&e, true), RetryClass::Fatal);
/// assert_eq!(classify_error(&LlmError::Auth, false), RetryClass::Fatal);
/// ```
pub fn classify_error(err: &crate::LlmError, plan_mode: bool) -> RetryClass {
    use crate::LlmError as E;
    if plan_mode {
        return RetryClass::Fatal;
    }
    match err {
        E::RateLimited { retry_after_ms } => RetryClass::Retry {
            after_ms: *retry_after_ms,
        },
        E::Unavailable { .. } | E::Network(_) => RetryClass::Retry { after_ms: None },
        _ => RetryClass::Fatal,
    }
}

/// Exponential backoff with jitter. `jitter` is a number in 0..=1000 the caller draws (core
/// code has no randomness); the wait is the capped exponential minus up to half of it.
///
/// ```
/// use delu_ai::backoff_ms;
/// assert_eq!(backoff_ms(0, 500, 8_000, 0), 500);
/// assert_eq!(backoff_ms(3, 500, 8_000, 0), 4_000);
/// assert_eq!(backoff_ms(10, 500, 8_000, 1_000), 4_000);
/// ```
pub fn backoff_ms(attempt: u32, base_ms: u64, max_ms: u64, jitter: u32) -> u64 {
    let exp = base_ms.saturating_mul(1u64 << attempt.min(20)).min(max_ms);
    let cut = exp / 2 * u64::from(jitter.min(1_000)) / 1_000;
    exp - cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LlmError;

    #[test]
    fn web_matrix_matches_the_research() {
        let web = |p: ProviderKind| p.capabilities().web;
        assert_eq!(web(ProviderKind::Anthropic), WebSupport::Yes);
        assert_eq!(web(ProviderKind::OpenAi), WebSupport::Yes);
        assert_eq!(web(ProviderKind::OpenRouter), WebSupport::Yes);
        assert_eq!(web(ProviderKind::Google), WebSupport::Yes);
        assert_eq!(web(ProviderKind::OpenAiChatGpt), WebSupport::No);
        assert_eq!(web(ProviderKind::OpenCodeGo), WebSupport::No);
        assert_eq!(web(ProviderKind::Ollama), WebSupport::DependsOnServer);
        assert_eq!(web(ProviderKind::VercelAiGateway), WebSupport::Unknown);
        assert!(
            !ProviderKind::VercelAiGateway.available_on_web(),
            "hidden until CORS is checked"
        );
        assert_eq!(
            ProviderKind::VercelAiGateway.to_string(),
            "vercel-ai-gateway"
        );
        assert_eq!(
            ProviderConfig::new(ProviderKind::VercelAiGateway, "anthropic/claude-haiku-5-5")
                .cache_ttl,
            CacheTtl::OneHour
        );
        assert!(!ProviderKind::OpenCodeGo.available_on_web());
        assert!(ProviderKind::Ollama.available_on_web());
    }

    /// One parser for loopback, shared with `delu-llm`'s endpoint check: the
    /// spellings the strict parser accepts are the spellings the local tier
    /// (and its copy) covers, and odd IPv4 spellings are names, never loopback.
    #[test]
    fn loopback_spellings_match_the_strict_parser() {
        let local = |url: &str| {
            ProviderKind::OpenAiCompatible {
                base_url: url.into(),
            }
            .is_local()
        };
        for url in [
            "http://127.0.0.1:11434/v1",
            "http://127.5.0.9:11434/v1",
            "http://localhost:11434/v1",
            "http://localhost.:8080/v1",
            "http://ollama.localhost:11434/v1",
            "http://[::1]:11434/v1",
            "http://[::ffff:127.0.0.1]:8080/v1",
        ] {
            assert!(local(url), "{url}");
        }
        for url in [
            "http://127.1:11434/v1",
            "http://127.0.0.1.:11434/v1",
            "http://192.168.1.20:1234/v1",
            "http://127.0.0.1.example:11434/v1",
            "https://example.com/v1",
        ] {
            assert!(!local(url), "{url}");
        }
    }

    #[test]
    fn chatgpt_uses_oauth_and_go_needs_a_session() {
        let c = ProviderKind::OpenAiChatGpt.capabilities();
        assert_eq!(c.auth, AuthMethod::ChatGptOAuth);
        assert!(!c.native_structured_output);
        assert!(ProviderKind::OpenCodeGo.capabilities().requires_session_key);
        assert!(
            ProviderKind::Anthropic
                .capabilities()
                .explicit_cache_breakpoints
        );
    }

    #[test]
    fn no_pick_is_the_providers_default_and_only_a_provider_without_one_says_no_model() {
        // One owner: an empty model resolves through `ProviderKind::default_model`, in
        // validate and in the model the request names.
        for kind in [ProviderKind::OpenCodeGo, ProviderKind::OpenCode] {
            let default = kind.default_model().expect("a default");
            for empty in ["", "  "] {
                let mut c = ProviderConfig::new(kind.clone(), empty);
                c.accepted_warning = true;
                assert_eq!(c.validate(false), Ok(()), "{kind:?} with no pick");
                assert_eq!(c.effective_model(), default);
                assert_eq!(c.model_ref().model, default);
            }
            let mut picked = ProviderConfig::new(kind.clone(), "glm-5.2");
            picked.accepted_warning = true;
            assert_eq!(picked.model_ref().model, "glm-5.2", "a pick stays a pick");
        }
        for kind in [
            ProviderKind::Anthropic,
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::OpenAiCompatible {
                base_url: "http://localhost:8080/v1".into(),
            },
        ] {
            assert_eq!(kind.default_model(), None, "{kind:?}");
            let mut c = ProviderConfig::new(kind.clone(), "");
            c.accepted_warning = true;
            assert_eq!(c.validate(false), Err(ConfigError::NoModel), "{kind:?}");
        }
    }

    #[test]
    fn config_default_ttl_and_validation() {
        assert_eq!(
            ProviderConfig::new(ProviderKind::Anthropic, "m").cache_ttl,
            CacheTtl::OneHour
        );
        assert_eq!(
            ProviderConfig::new(ProviderKind::OpenAi, "m").cache_ttl,
            CacheTtl::FiveMinutes
        );
        assert_eq!(
            ProviderConfig::new(ProviderKind::Anthropic, " ").validate(false),
            Err(ConfigError::NoModel)
        );
        let mut custom = ProviderConfig::new(
            ProviderKind::OpenAiCompatible {
                base_url: "ftp://x".into(),
            },
            "m",
        );
        assert_eq!(custom.validate(false), Err(ConfigError::BadEndpoint));
        custom.base_url = Some("http://localhost:11434/v1".into());
        assert!(custom.validate(false).is_ok());
        let web = ProviderConfig::new(ProviderKind::OpenAiChatGpt, "m").validate(true);
        assert!(matches!(web, Err(ConfigError::NotOnWeb(_))));
        assert!(
            ProviderConfig::new(ProviderKind::Anthropic, "m")
                .validate(true)
                .is_ok()
        );
        assert_eq!(
            ProviderConfig::new(ProviderKind::Anthropic, "m")
                .model_ref()
                .to_string(),
            "anthropic/m"
        );
    }

    #[test]
    fn config_round_trips_as_json() {
        let c = ProviderConfig::new(ProviderKind::OpenRouter, "anthropic/claude-haiku-5.5");
        let j = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<ProviderConfig>(&j).unwrap(), c);
    }

    #[test]
    fn retry_classes() {
        for e in [
            LlmError::Unavailable { status: 529 },
            LlmError::Network("x".into()),
        ] {
            assert_eq!(
                classify_error(&e, false),
                RetryClass::Retry { after_ms: None }
            );
        }
        for e in [
            LlmError::Auth,
            LlmError::Truncated,
            LlmError::QuotaExceeded("x".into()),
            LlmError::InvalidResponse("x".into()),
        ] {
            assert_eq!(classify_error(&e, false), RetryClass::Fatal);
        }
    }

    #[test]
    fn backoff_grows_caps_and_jitters() {
        assert_eq!(backoff_ms(1, 500, 8_000, 0), 1_000);
        assert_eq!(backoff_ms(30, 500, 8_000, 0), 8_000);
        assert_eq!(backoff_ms(2, 1_000, 8_000, 1_000), 2_000);
        assert_eq!(
            backoff_ms(2, 1_000, 8_000, 5_000),
            2_000,
            "jitter is clamped"
        );
        assert_eq!(backoff_ms(0, u64::MAX, u64::MAX, 0), u64::MAX);
    }
}
