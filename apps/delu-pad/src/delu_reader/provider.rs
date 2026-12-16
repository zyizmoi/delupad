//! Builds the [`LlmClient`] the reader runs on from what the settings page holds.
//!
//! * No provider connected (the default): no client can read; Delu makes no calls and the app
//!   shows the connect state (Settings › Delu AI, the Getting started AI step).
//! * Real providers: `delu-llm` (rig-core), the same code natively and in the browser (over fetch).
//! * ChatGPT: rig's plain OpenAI provider with the signed-in account's bearer token, kept fresh by
//!   `chatgpt::Bearer` (native only).
//! * Dev proxy entries (dev builds only): the same real client, pointed at `scripts/dev-proxy`,
//!   which adds the developer's keychain key.
//!
//! The client is always held behind the `delu_ai::LlmClient` trait.

use std::fmt;

use delu_ai::ProviderKind;
use delu_llm::Auth as ProviderAuth;
use delu_ports::SecretValue;

use crate::delu_settings::Provider;

/// The port `scripts/dev-proxy` listens on. `scripts/web-ai.sh` passes it at build time; the release build has no proxy.
#[cfg(feature = "dev-proxy")]
pub(crate) const PROXY_PORT: &str = match option_env!("DELU_PROXY_PORT") {
    Some(p) => p,
    None => "8830",
};
/// The dev proxy origin, from the one build-time port.
#[cfg(feature = "dev-proxy")]
pub(crate) fn proxy_origin() -> String {
    format!("http://127.0.0.1:{PROXY_PORT}")
}
/// What the page sends in place of a key. The proxy discards it. Not a secret.
#[cfg(feature = "dev-proxy")]
pub(crate) const PROXY_KEY: &str = "dev-proxy";

/// What the settings say the reader should run on. Equal choices build equal clients.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) provider: Provider,
    pub(crate) model: String,
    /// The API key from the secret store, if one is saved.
    pub(crate) key: Option<SecretValue>,
    /// Someone is signed in with ChatGPT (only asked for that provider).
    pub(crate) chatgpt: bool,
    /// Someone is signed in with ChatGPT on a Free (identity-only) plan: no plan usage
    /// may be attempted on this account.
    pub(crate) chatgpt_free: bool,
    /// The request runs on the key the build provides (dev keychain, a personal build's baked key,
    /// or the dev proxy's keychain key), not one the author saved in the app.
    pub(crate) builtin_key: bool,
    /// "On this computer": the backend its saved kind resolves to (Ollama, LM Studio, or
    /// the custom loopback server), set by the settings page from the preferences.
    /// `None` for every other provider.
    pub(crate) local_kind: Option<delu_ai::ProviderKind>,
    /// Where Ollama or LM Studio listens when not at its own default address.
    pub(crate) local_base: Option<String>,
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Choice")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("key", &self.key.as_ref().map(|_| "<set>"))
            .field("chatgpt", &self.chatgpt)
            .field("chatgpt_free", &self.chatgpt_free)
            .field("builtin_key", &self.builtin_key)
            .field("local_kind", &self.local_kind)
            .field("local_base", &self.local_base)
            .finish()
    }
}

/// The backend, its endpoint override and the credential for `c`. `None` when no provider is connected.
pub(crate) struct Target {
    pub(crate) kind: ProviderKind,
    pub(crate) auth: ProviderAuth,
}

/// The harness target of a choice, or why it cannot run.
pub(crate) fn target(c: &Choice) -> Result<Option<Target>, String> {
    let kind = match c.provider {
        Provider::NotConnected => return Ok(None),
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
            let origin = proxy_origin();
            auth.base_url = Some(if route == "opencode-go" {
                format!("{origin}/{route}")
            } else {
                format!("{origin}/{route}/v1")
            });
            return Ok(Some(Target { kind, auth }));
        }
        // The alpha built-in form is the Go row's (its key is a Go key), so no
        // remapping: each OpenCode row runs its own kind, user's key or built-in.
        // "On this computer" runs on the kind the settings resolved from its saved
        // server (found Ollama/LM Studio, or the custom loopback address).
        Provider::OnThisComputer => c.local_kind.clone().ok_or_else(|| {
            "No server on this computer is set up. Open Settings \u{203a} Delu AI to find one."
                .to_owned()
        })?,
        p => p
            .kind()
            .ok_or_else(|| "this provider is not available".to_owned())?,
    };
    let caps = kind.capabilities();
    if cfg!(target_family = "wasm") && !kind.available_on_web() {
        return Err(format!("{} cannot run in the browser", c.provider.name()));
    }
    // A server on this computer is desktop-only, whatever the saved preferences say.
    if c.provider == Provider::OnThisComputer
        && (cfg!(target_family = "wasm") || cfg!(target_os = "android"))
    {
        return Err("On this computer runs on the desktop app".to_owned());
    }
    let auth = match (caps.auth, c.key.as_ref().filter(|k| !k.expose().is_empty())) {
        (delu_ai::AuthMethod::ApiKey, Some(k)) => ProviderAuth {
            api_key: Some(k.clone()),
            ..ProviderAuth::default()
        },
        (delu_ai::AuthMethod::ApiKey, None) => {
            return Err(format!(
                "Add your {} key in Settings › Delu AI to use a model",
                c.provider.name()
            ));
        }
        (delu_ai::AuthMethod::ChatGptOAuth, _) if c.chatgpt_free => {
            return Err(
                "A Free plan has no plan usage to share in Delupad. Use your own OpenAI API key instead."
                    .to_owned(),
            );
        }
        (delu_ai::AuthMethod::ChatGptOAuth, _) if !c.chatgpt => {
            return Err("Continue with ChatGPT in Settings › Delu AI to use a model".to_owned());
        }
        // The token itself is asked for on every call (`chatgpt::Bearer`).
        (delu_ai::AuthMethod::ChatGptOAuth, _) => ProviderAuth::default(),
        _ => ProviderAuth::default(),
    };
    // A custom server on this computer may take an optional key; send it when one is saved.
    let mut auth = auth;
    if matches!(kind, delu_ai::ProviderKind::OpenAiCompatible { .. })
        && let Some(k) = c.key.as_ref().filter(|k| !k.expose().is_empty())
    {
        auth.api_key = Some(k.clone());
    }
    if matches!(
        kind,
        delu_ai::ProviderKind::Ollama | delu_ai::ProviderKind::LmStudio
    ) && c.local_base.is_some()
    {
        auth.base_url.clone_from(&c.local_base);
    }
    Ok(Some(Target { kind, auth }))
}

/// Where a ChatGPT call gets its (refreshed) token. Native only: the web build cannot sign in.
#[cfg(not(target_family = "wasm"))]
pub(crate) type Bearer = delu_llm::SharedBearer;
/// Where a ChatGPT call gets its token (never on the web).
#[cfg(target_family = "wasm")]
pub(crate) type Bearer = ();

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delu_egress::{HoldFlag, build};

    fn choice(provider: Provider, key: Option<&str>) -> Choice {
        Choice {
            provider,
            model: provider.models().first().copied().unwrap_or("").to_owned(),
            key: key.map(SecretValue::new),
            chatgpt: false,
            chatgpt_free: false,
            builtin_key: false,
            local_base: None,
            local_kind: match provider {
                Provider::Ollama => Some(ProviderKind::Ollama),
                Provider::LmStudio => Some(ProviderKind::LmStudio),
                _ => None,
            },
        }
    }

    #[cfg(feature = "dev-proxy")]
    #[test]
    fn a_dev_proxy_entry_calls_the_proxy_with_a_placeholder_and_no_real_key() {
        let t = target(&choice(Provider::ProxyAnthropic, None))
            .unwrap()
            .unwrap();
        assert_eq!(t.kind, ProviderKind::Anthropic);
        let origin = proxy_origin();
        assert_eq!(
            t.auth.base_url.as_deref(),
            Some(format!("{origin}/anthropic/v1").as_str())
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
            Some(format!("{origin}/vercel-ai-gateway/v1").as_str())
        );
        let go = target(&choice(Provider::ProxyOpenCodeGo, None))
            .unwrap()
            .unwrap();
        assert_eq!(
            go.auth.base_url.as_deref(),
            Some(format!("{origin}/opencode-go").as_str())
        );
        assert!(!build(&choice(Provider::ProxyOpenAi, None), None, HoldFlag::new()).test_double);
    }

    #[test]
    fn no_provider_is_the_default_and_refuses_every_read() {
        let c = choice(Provider::default(), None);
        assert_eq!(c.provider, Provider::NotConnected);
        assert!(target(&c).unwrap().is_none());
        let b = build(&c, None, HoldFlag::new());
        assert!(
            b.refusal
                .as_deref()
                .is_some_and(|m| m.contains("Connect AI")),
            "the connect state must say what to do: {:?}",
            b.refusal
        );
        assert!(!b.test_double);
    }

    #[test]
    fn a_real_provider_without_a_key_is_refused_and_says_what_to_do() {
        let b = build(&choice(Provider::Anthropic, None), None, HoldFlag::new());
        assert!(
            b.refusal
                .as_deref()
                .is_some_and(|m| m.contains("Anthropic key"))
        );
        assert!(!b.test_double, "nothing real is ever called without a key");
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

    #[test]
    fn opencode_user_key_uses_the_console_kind_and_alpha_uses_go() {
        let t = target(&choice(Provider::OpenCode, Some("oc_sk_test")))
            .unwrap()
            .unwrap();
        assert_eq!(t.kind, ProviderKind::OpenCode);
        assert!(target(&choice(Provider::OpenCode, None)).is_err());
        // The alpha built-in form lives on the Go row now (14 Dec 2026 split):
        // the built-in key is a Go key and runs over the Go endpoint there.
        let alpha = Choice {
            builtin_key: true,
            ..choice(Provider::OpenCodeGo, Some("oc_sk_builtin"))
        };
        assert_eq!(
            target(&alpha).unwrap().unwrap().kind,
            ProviderKind::OpenCodeGo,
            "the built-in alpha key runs over the Go endpoint"
        );
        // A built-in key on the Zen row is still Zen: no silent remapping.
        let zen_builtin = Choice {
            builtin_key: true,
            ..choice(Provider::OpenCode, Some("oc_sk_builtin"))
        };
        assert_eq!(
            target(&zen_builtin).unwrap().unwrap().kind,
            ProviderKind::OpenCode,
            "Zen stays Zen"
        );
    }

    #[test]
    fn a_free_chatgpt_sign_in_attempts_no_plan_request() {
        let free = Choice {
            chatgpt: false,
            chatgpt_free: true,
            ..choice(Provider::ChatGpt, None)
        };
        let e = match target(&free) {
            Err(e) => e,
            Ok(_) => panic!("a Free sign-in must refuse before any request"),
        };
        assert!(e.contains("Free plan has no plan usage"), "{e}");
        assert!(e.contains("OpenAI API key"), "{e}");
    }
}
