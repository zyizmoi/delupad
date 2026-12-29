//! Settings > Delu AI (design/mockup.html, "Bring your own key"): provider list, key field,
//! model, when it reads, caps and what it looks for. Also the settings window's own chrome: the
//! 248 px section list and the 44 px bar with the "Settings > page" crumb.
//!
//! Keys are kept in the OS keychain (`Secrets::Native`, service `Delupad AI keys`,
//! [`delu_native::AI_KEYS_SERVICE`]; entries left under the legacy `pad.delu.reader`
//! service migrate on first read), or for the session only in a [`MemorySecretStore`]
//! where no keychain opens (the web build, and every
//! debug build: a rebuild changes the ad-hoc signature, so macOS would re-prompt for items an
//! earlier build created; Zed's development credentials provider makes the same trade,
//! zed-industries/zed `crates/zed_credentials_provider`, behind `ZED_DEVELOPMENT_USE_KEYCHAIN`).
//! A personal
//! build can also supply a key of its own (`builtin`, feature `personal`); Settings never shows,
//! edits or removes that one. No other build supplies a key: a dev build behaves exactly like a
//! user build, with no provider until one is connected here. Choices other than keys (provider,
//! model, caps, kinds) are saved in the preferences (`settings::Preferences::reader`), never a
//! key.

use crate::design::focus::HoldsFocus as _;
use crate::window_frame::RoundWindow as _;
use delu_annot::Kind;
use delu_ports::{MemorySecretStore, SecretStore, SecretValue};
use gpui::prelude::FluentBuilder;
use gpui::*;
use serde::{Deserialize, Serialize};

use crate::app::Workspace;
use crate::delu_mobile::{self, Layout};
use crate::delu_reader::kinds;
use crate::delu_reader::state::say;
use crate::delu_theme::{self as delu, Token};
use crate::input::{TextField, TextFieldEvent};
use crate::key_state::KeyState;
use crate::theme;
use crate::ui::{TipExt, TitleBarExt};

/// Where the reader sends drafts (the mockup's list plus the owner's: ChatGPT sign-in, OpenCode Go
/// and the Vercel AI Gateway).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    /// No provider connected: Delu makes no reads at all. The default until the user connects a
    /// provider in Settings › Delu AI (or the Getting started AI step). Older preferences stored
    /// this state as `mock`; the alias still reads those files.
    #[default]
    #[serde(alias = "mock")]
    NotConnected,
    /// Anthropic's API.
    Anthropic,
    /// OpenAI's API, with a key.
    OpenAi,
    /// A ChatGPT subscription, by signing in (desktop and Android only).
    ChatGpt,
    /// Google's API.
    Google,
    /// OpenRouter: one key, many models.
    OpenRouter,
    /// OpenCode Go (opt-in, with a warning about its terms).
    OpenCodeGo,
    /// OpenCode Zen: the user's own Console API key (`oc_sk_…`), pay as you go;
    /// the model list is read from the key. The same key type opens Go (below);
    /// the workspace's plan decides what it can use, and the key check says so.
    OpenCode,
    /// The Vercel AI Gateway.
    VercelGateway,
    /// A server on this computer, found by discovery (Ollama or LM Studio on their
    /// well-known ports) or named by the person. The row is the one "On this computer"
    /// choice; which server it is lives in the preferences (`local_kind`).
    OnThisComputer,
    /// A local Ollama server. Older builds saved this variant; loading migrates it to
    /// [`Provider::OnThisComputer`] keeping the model (see `migrate_local_server`).
    Ollama,
    /// A local LM Studio server.
    LmStudio,
    /// Development only, web build: Anthropic through `dev-proxy`, which adds the key from
    /// the developer's keychain so the page never holds it. Listed only with `?debug`.
    #[cfg(feature = "dev-proxy")]
    ProxyAnthropic,
    /// Development only, web build: OpenAI through `dev-proxy`.
    #[cfg(feature = "dev-proxy")]
    ProxyOpenAi,
    /// Development only, web build: OpenRouter through `dev-proxy`.
    #[cfg(feature = "dev-proxy")]
    ProxyOpenRouter,
    /// Development only, web build: the Vercel AI Gateway through `dev-proxy`.
    #[cfg(feature = "dev-proxy")]
    ProxyVercelGateway,
    /// Development only, web build: OpenCode Go through `dev-proxy` (tiers: Jev, DeepSeek, Hy4).
    #[cfg(feature = "dev-proxy")]
    ProxyOpenCodeGo,
}

/// How a provider is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    /// A pasted API key.
    ApiKey,
    /// A sign-in flow (OAuth) that opens the system browser.
    SignIn,
    /// A server on this machine; no key.
    Local,
    /// Nothing to connect (no provider chosen, a dev proxy entry).
    None,
}

/// Where a provider can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// Desktop, Android and the web build.
    Everywhere,
    /// Needs something a browser tab cannot do (a local sign-in callback).
    DesktopAndAndroid,
    /// Desktop only (macOS, Windows, Linux): a server on this computer cannot be
    /// reached from a browser tab (mixed content, private-network rules) or from
    /// Android (cleartext traffic is off there).
    DesktopOnly,
}

/// Which kind of server "On this computer" is, once discovery or the person said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalKind {
    /// Ollama on its well-known port.
    Ollama,
    /// LM Studio on its well-known port.
    LmStudio,
    /// Another OpenAI-compatible server whose loopback address the person typed.
    #[default]
    Custom,
}

/// The app behind a saved address, when its own model list named it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalApp {
    /// llama.cpp.
    LlamaCpp,
    /// vLLM.
    Vllm,
    /// `KoboldCpp`.
    KoboldCpp,
    /// `GPT4All`.
    Gpt4All,
}

impl LocalApp {
    fn of(kind: delu_llm::LocalServerKind) -> Option<Self> {
        match kind {
            delu_llm::LocalServerKind::LlamaCpp => Some(Self::LlamaCpp),
            delu_llm::LocalServerKind::Vllm => Some(Self::Vllm),
            delu_llm::LocalServerKind::KoboldCpp => Some(Self::KoboldCpp),
            delu_llm::LocalServerKind::Gpt4All => Some(Self::Gpt4All),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::LlamaCpp => "llama.cpp",
            Self::Vllm => "vLLM",
            Self::KoboldCpp => "KoboldCpp",
            Self::Gpt4All => "GPT4All",
        }
    }
}

/// The server a key belongs to, as the client calls it: `localhost` as the literal it
/// resolves to, and no trailing `/v1`.
fn key_address(address: &str) -> Option<String> {
    let root = normalize_local_address(address)?;
    let root = delu_llm::loopback_literal(&root).unwrap_or(root);
    Some(root.strip_suffix("/v1").unwrap_or(&root).to_owned())
}

/// Whether the saved key on this computer is the one typed for `address`: the record alone
/// (the hint and the address it was saved for), so it never opens the key store.
fn local_key_saved_at(prefs: &ReaderPrefs, address: &str) -> bool {
    prefs.key_saved(Provider::OnThisComputer)
        && key_address(address).is_some_and(|at| at == prefs.local_key_address)
}

/// The saved key on this computer, read only when `address` is the server it was typed for. `Err`
/// is a store that did not answer (see [`try_resolve_key`]).
fn local_key_at<S: SecretStore>(
    secrets: &S,
    prefs: &ReaderPrefs,
    address: &str,
) -> Result<Option<SecretValue>, KeyUnreachable> {
    if !local_key_saved_at(prefs, address) {
        return Ok(None);
    }
    try_resolve_key(secrets, Provider::OnThisComputer)
}

/// The root the saved server is asked at, `None` when no server is saved or its address
/// is refused.
fn saved_root(prefs: &ReaderPrefs) -> Option<String> {
    Provider::OnThisComputer.kind_in_checked(prefs)?;
    normalize_local_address(&prefs.local_address).or_else(|| match prefs.local_kind {
        LocalKind::Ollama => Some(delu_llm::OLLAMA_ROOT.to_owned()),
        LocalKind::LmStudio => Some(delu_llm::LMSTUDIO_ROOT.to_owned()),
        LocalKind::Custom => None,
    })
}

/// How a found server is saved: its kind, and its address when that is not the one its
/// kind is found at by itself (so a server keeps the address it answered at).
fn saved_form(found: &delu_llm::DiscoveredLocalServer) -> (LocalKind, String) {
    let root = found.root.trim_end_matches('/');
    let at = |kind, default: &str| {
        let bare = root.strip_suffix("/v1").unwrap_or(root);
        let address = if bare == default { "" } else { bare };
        (kind, address.to_owned())
    };
    match found.kind {
        delu_llm::LocalServerKind::Ollama => at(LocalKind::Ollama, delu_llm::OLLAMA_ROOT),
        delu_llm::LocalServerKind::LmStudio => at(LocalKind::LmStudio, delu_llm::LMSTUDIO_ROOT),
        // Something else on Ollama's port is never given Ollama's own wire.
        _ => match known_kind_for_root(root)
            .filter(|k| *k != LocalKind::Ollama || found.kind != delu_llm::LocalServerKind::Custom)
        {
            Some(kind) => (kind, String::new()),
            None => (
                LocalKind::Custom,
                normalize_local_address(root).unwrap_or_default(),
            ),
        },
    }
}

/// Whether the person's own choice of server is the one in use.
fn server_chosen(prefs: &ReaderPrefs) -> bool {
    prefs.provider == Provider::OnThisComputer
        && (prefs.local_kind != LocalKind::Custom || !prefs.local_address.trim().is_empty())
}

/// Whether Delupad may pick this server by itself: an app it recognised by the app's own
/// answer (see [`delu_llm::discover_local_servers`]). Anything else on a port is listed and
/// waits for the person's choice: it may be a proxy that sends the text on.
fn recognised(server: &delu_llm::DiscoveredLocalServer) -> bool {
    matches!(
        server.kind,
        delu_llm::LocalServerKind::Ollama
            | delu_llm::LocalServerKind::LmStudio
            | delu_llm::LocalServerKind::LlamaCpp
    )
}

/// Which of the servers that answered is the one in use or on show: the saved one; else,
/// while the person's own choice of server is the one in use, none (it is never swapped
/// for another behind their back); else the first recognised app with a model to offer.
fn choose_server(
    servers: &[delu_llm::DiscoveredLocalServer],
    prefs: &ReaderPrefs,
) -> Option<usize> {
    let saved = (prefs.local_kind, prefs.local_address.trim().to_owned());
    if let Some(i) = servers.iter().position(|f| saved_form(f) == saved) {
        return Some(i);
    }
    if server_chosen(prefs) {
        return None;
    }
    servers
        .iter()
        .position(|f| recognised(f) && !f.models.is_empty())
        .or_else(|| servers.iter().position(recognised))
}

/// Only models that can chat are offered or picked.
fn chat_only(mut found: delu_llm::DiscoveredLocalServer) -> delu_llm::DiscoveredLocalServer {
    delu_llm::retain_chat_models(&mut found.models);
    found
}

/// The model ids with the ones the server says can chat first: the default pick.
fn pick_order(models: &[delu_llm::LocalModelInfo]) -> Vec<String> {
    let mut ordered: Vec<&delu_llm::LocalModelInfo> = models.iter().collect();
    ordered.sort_by_key(|m| m.chat != Some(true));
    ordered.into_iter().map(|m| m.id.clone()).collect()
}

/// An address as the page shows it, without its scheme.
fn shown_address(address: &str) -> &str {
    address
        .split("://")
        .nth(1)
        .unwrap_or(address)
        .trim_end_matches('/')
}

/// What the settings page needs to know about a provider. It is read off `delu-ai`'s own
/// capability table ([`delu_ai::Capabilities`]), the one source of truth; only the no-provider
/// state and the dev proxy entries, which are not providers there, are described here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    /// How the user connects.
    pub auth: Auth,
    /// Where it runs.
    pub runs: Where,
    /// A warning the user must accept before using it (opt-in providers).
    pub opt_in: Option<&'static str>,
}

impl Provider {
    /// Every provider, in list order.
    #[cfg(not(feature = "dev-proxy"))]
    pub const ALL: [Provider; 12] = [
        Provider::NotConnected,
        Provider::Anthropic,
        Provider::OpenAi,
        Provider::ChatGpt,
        Provider::Google,
        Provider::OpenRouter,
        Provider::OpenCodeGo,
        Provider::OpenCode,
        Provider::VercelGateway,
        Provider::OnThisComputer,
        Provider::Ollama,
        Provider::LmStudio,
    ];
    #[cfg(feature = "dev-proxy")]
    pub const ALL: [Provider; 17] = [
        Provider::NotConnected,
        Provider::Anthropic,
        Provider::OpenAi,
        Provider::ChatGpt,
        Provider::Google,
        Provider::OpenRouter,
        Provider::OpenCodeGo,
        Provider::OpenCode,
        Provider::VercelGateway,
        Provider::OnThisComputer,
        Provider::Ollama,
        Provider::LmStudio,
        Provider::ProxyAnthropic,
        Provider::ProxyOpenAi,
        Provider::ProxyOpenRouter,
        Provider::ProxyVercelGateway,
        Provider::ProxyOpenCodeGo,
    ];

    /// The name in the list.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Provider::NotConnected => "No provider",
            Provider::Anthropic => "Anthropic",
            Provider::OpenAi => "OpenAI",
            Provider::ChatGpt => "ChatGPT",
            Provider::Google => "Google",
            Provider::OpenRouter => "OpenRouter",
            Provider::OpenCodeGo => "OpenCode Go",
            Provider::OpenCode => "OpenCode Zen",
            Provider::VercelGateway => "Vercel AI Gateway",
            Provider::OnThisComputer => "On this computer",
            Provider::Ollama => "Ollama",
            Provider::LmStudio => "LM Studio",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyAnthropic => "Anthropic via dev proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenAi => "OpenAI via dev proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenRouter => "OpenRouter via dev proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyVercelGateway => "Vercel AI Gateway via dev proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenCodeGo => "OpenCode Go via dev proxy",
        }
    }

    /// The letters on the tile.
    #[must_use]
    pub fn tile(self) -> &'static str {
        match self {
            Provider::NotConnected => "–",
            Provider::Anthropic => "A",
            Provider::OpenAi => "O",
            Provider::ChatGpt => "C",
            Provider::Google => "G",
            Provider::OpenRouter => "R",
            Provider::OpenCodeGo => "Oc",
            Provider::OpenCode => "Z",
            Provider::VercelGateway => "V",
            Provider::OnThisComputer => "On",
            Provider::Ollama => "L",
            Provider::LmStudio => "S",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyAnthropic => "A",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenAi => "O",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenRouter => "R",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyVercelGateway => "V",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenCodeGo => "Oc",
        }
    }

    /// True for the web build's "via dev proxy" entries (see [`Provider::ProxyAnthropic`]).
    #[must_use]
    pub fn is_dev_proxy(self) -> bool {
        self.proxy_for().is_some()
    }

    /// The real provider a "via dev proxy" entry stands for.
    #[must_use]
    pub fn proxy_for(self) -> Option<Provider> {
        match self {
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyAnthropic => Some(Provider::Anthropic),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenAi => Some(Provider::OpenAi),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenRouter => Some(Provider::OpenRouter),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyVercelGateway => Some(Provider::VercelGateway),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenCodeGo => Some(Provider::OpenCodeGo),
            _ => None,
        }
    }

    /// The `delu-ai` backend behind this entry; `None` for the no-provider state and the dev
    /// proxy entries (those are built in `delu_reader::provider`).
    #[must_use]
    pub fn kind(self) -> Option<delu_ai::ProviderKind> {
        use delu_ai::ProviderKind as K;
        Some(match self {
            Provider::NotConnected => return None,
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyAnthropic
            | Provider::ProxyOpenAi
            | Provider::ProxyOpenRouter
            | Provider::ProxyVercelGateway
            | Provider::ProxyOpenCodeGo => return None,
            Provider::Anthropic => K::Anthropic,
            Provider::OpenAi => K::OpenAi,
            Provider::ChatGpt => K::OpenAiChatGpt,
            Provider::Google => K::Google,
            Provider::OpenRouter => K::OpenRouter,
            Provider::OpenCodeGo => K::OpenCodeGo,
            Provider::OpenCode => K::OpenCode,
            Provider::VercelGateway => K::VercelAiGateway,
            // Resolved from the preferences instead: see `kind_in`.
            Provider::OnThisComputer => return None,
            Provider::Ollama => K::Ollama,
            Provider::LmStudio => K::LmStudio,
        })
    }

    /// What this provider can do, from `delu-ai`'s capability table.
    #[must_use]
    pub fn caps(self) -> Caps {
        use delu_ai::{AuthMethod, WebSupport};
        // "On this computer" resolves its kind and address from the preferences; its
        // capability facts do not depend on which server answered.
        if self == Provider::OnThisComputer {
            return Caps {
                auth: Auth::Local,
                runs: Where::DesktopOnly,
                opt_in: None,
            };
        }
        // The page holds no key for these: the proxy adds it.
        let Some(kind) = self.kind() else {
            return Caps {
                auth: Auth::None,
                runs: Where::Everywhere,
                opt_in: None,
            };
        };
        let c = kind.capabilities();
        Caps {
            auth: match c.auth {
                AuthMethod::ApiKey => Auth::ApiKey,
                AuthMethod::ChatGptOAuth => Auth::SignIn,
                _ => Auth::Local,
            },
            // A browser cannot run what is blocked there, or what has not been checked yet.
            runs: if matches!(c.web, WebSupport::No | WebSupport::Unknown) {
                Where::DesktopAndAndroid
            } else {
                Where::Everywhere
            },
            opt_in: c.warning,
        }
    }

    /// The `delu-ai` backend for this row under these preferences: the saved kind for
    /// "On this computer" (found or custom), else [`Provider::kind`].
    #[must_use]
    pub fn kind_in(&self, prefs: &ReaderPrefs) -> Option<delu_ai::ProviderKind> {
        match self {
            Provider::OnThisComputer => match prefs.local_kind {
                LocalKind::Ollama => loopback_or_default(&prefs.local_address)
                    .then_some(delu_ai::ProviderKind::Ollama),
                LocalKind::LmStudio => loopback_or_default(&prefs.local_address)
                    .then_some(delu_ai::ProviderKind::LmStudio),
                LocalKind::Custom => normalize_local_address(&prefs.local_address)
                    .filter(|a| delu_llm::check_loopback_endpoint(a).is_ok())
                    .map(|base_url| delu_ai::ProviderKind::OpenAiCompatible { base_url }),
            },
            _ => self.kind(),
        }
    }

    /// [`Self::kind_in`] re-checked at use: a saved custom address must still
    /// name this computer by construction and by resolution, or it is refused
    /// here and nothing is sent to it — key included. Saves store the resolved
    /// literal, so in the normal path this is the construction check alone;
    /// the resolution is what a hand-edited or synced name meets.
    pub fn kind_in_checked(&self, prefs: &ReaderPrefs) -> Option<delu_ai::ProviderKind> {
        let kind = self.kind_in(prefs)?;
        if *self == Provider::OnThisComputer
            && let Some(address) = normalize_local_address(&prefs.local_address)
            && delu_llm::loopback_resolution(&address).is_err()
        {
            return None;
        }
        Some(kind)
    }

    /// Whether an address is saved and passes at use: while it does, it stays in use
    /// (probed directly, never overwritten by discovery) until the person clears it.
    pub(crate) fn custom_address_in_use(prefs: &ReaderPrefs) -> bool {
        prefs.provider == Provider::OnThisComputer
            && !prefs.local_address.trim().is_empty()
            && Provider::OnThisComputer.kind_in_checked(prefs).is_some()
    }

    /// Whether the saved choice picks a custom address that no longer passes
    /// at use: the detail refuses it in plain words and nothing is sent.
    pub fn saved_custom_refused(&self, prefs: &ReaderPrefs) -> bool {
        // An empty address is nothing saved at all (the fresh default), never a
        // refusal: discovery owns the first-open state until a person types one.
        *self == Provider::OnThisComputer
            && !prefs.local_address.trim().is_empty()
            && self.kind_in_checked(prefs).is_none()
    }

    /// The address "On this computer" currently names, for the detail and the row:
    /// the well-known loopback root for a found server, the typed address for a custom one.
    #[must_use]
    pub fn local_address_in(&self, prefs: &ReaderPrefs) -> String {
        let typed = prefs.local_address.trim();
        match self.kind_in(prefs) {
            Some(delu_ai::ProviderKind::Ollama | delu_ai::ProviderKind::LmStudio)
                if *self == Provider::OnThisComputer && !typed.is_empty() =>
            {
                shown_address(typed).to_owned()
            }
            Some(delu_ai::ProviderKind::Ollama) => "127.0.0.1:11434".into(),
            Some(delu_ai::ProviderKind::LmStudio) => "127.0.0.1:1234".into(),
            Some(delu_ai::ProviderKind::OpenAiCompatible { .. }) => {
                normalize_local_address(&prefs.local_address).map_or_else(
                    || prefs.local_address.clone(),
                    |a| {
                        a.split("://")
                            .nth(1)
                            .unwrap_or(a.as_str())
                            .trim_end_matches('/')
                            .to_owned()
                    },
                )
            }
            _ => self.address().into(),
        }
    }

    /// Whether this build can run the provider (the web build cannot sign in with ChatGPT;
    /// the web build and Android cannot reach a server on this computer).
    #[must_use]
    pub fn available(self) -> bool {
        match self.caps().runs {
            Where::Everywhere => true,
            Where::DesktopAndAndroid => !cfg!(target_family = "wasm"),
            Where::DesktopOnly => !cfg!(target_family = "wasm") && !cfg!(target_os = "android"),
        }
    }

    /// The providers this build lists, in order, easiest first: ChatGPT (sign in),
    /// OpenAI, Anthropic, Google and OpenRouter (your own key), OpenCode Zen (your own
    /// key, pay as you go) and OpenCode Go (your Go plan), each only where it can run here (ChatGPT is
    /// hidden on the web build; so are Google and OpenRouter, because no key goes from the
    /// web straight to a provider it did not already reach, and both OpenCode rows until their
    /// inference CORS checks pass), then the
    /// dev-only rows under the dev options (see [`dev_options`]). Every other provider
    /// is hidden from the list for now; its code, key and tests stay, and a saved hidden
    /// provider still appears as one extra row on the page (see `saved_hidden_row`), so
    /// existing libraries keep reading. The "via dev proxy" entries are listed under the
    /// dev options on every platform: the web build has no keychain of its own, and a
    /// native VM guest reaches the proxy with no key ever entering the guest
    /// (a VM test). A build without the `dev-proxy` feature has no
    /// such variants and `dev_options` is false there, so a saved dev-proxy choice read
    /// by a release build runs with no provider (X05-03).
    pub fn listed(dev: bool) -> impl Iterator<Item = Provider> {
        const SHOWN: [Provider; 8] = [
            Provider::ChatGpt,
            Provider::OpenAi,
            Provider::Anthropic,
            Provider::Google,
            Provider::OpenRouter,
            Provider::OpenCode,
            Provider::OpenCodeGo,
            Provider::OnThisComputer,
        ];
        let desktop_only = |p: &Provider| {
            cfg!(target_family = "wasm") && matches!(p, Provider::Google | Provider::OpenRouter)
        };
        SHOWN
            .into_iter()
            .filter(move |p| p.available() && !desktop_only(p))
            .chain(
                Provider::ALL
                    .into_iter()
                    .filter(move |p| dev && p.available() && p.is_dev_proxy()),
            )
    }

    /// The extra row for a saved provider the list hides: a library saved on a hidden
    /// provider keeps reading with it, and its row still appears after the shown rows so the
    /// user can see what is connected and switch away deliberately. `None` when there is
    /// no selection, when the saved provider is already listed, when it cannot
    /// run in this build (ChatGPT on the web stays hidden), or when it is a dev-only row
    /// outside the dev options.
    #[must_use]
    pub fn saved_hidden_row(prefs: &ReaderPrefs, listed: &[Provider]) -> Option<Provider> {
        let p = prefs.provider;
        let dev_only = p.is_dev_proxy();
        if p == Provider::NotConnected
            || listed.contains(&p)
            || !p.available()
            || (dev_only && !dev_options(prefs))
        {
            None
        } else {
            Some(p)
        }
    }

    /// Local servers need no key.
    #[must_use]
    pub fn is_local(self) -> bool {
        self.caps().auth == Auth::Local
    }

    /// Where a local server listens.
    #[must_use]
    pub fn address(self) -> &'static str {
        match self {
            Provider::LmStudio => "localhost:1234",
            _ => "localhost:11434",
        }
    }

    /// The models this provider lists (the first is the default). The ids are the ones the bundled
    /// price table knows, so the daily cap counts real cost.
    #[must_use]
    pub fn models(self) -> &'static [&'static str] {
        match self {
            Provider::NotConnected => &[],
            Provider::Anthropic => &["claude-haiku-5-5", "claude-sonnet-5-5"],
            Provider::OpenAi | Provider::ChatGpt => &["gpt-6.1-terra"],
            Provider::Google => &["gemini-3.5-flash-lite", "gemini-3.8-flash"],
            Provider::OpenRouter => &["anthropic/claude-haiku-5.5", "openai/gpt-6.1-terra"],
            // The first is the no-pick default (`delu_ai::tiers`); a picked model answers the
            // light and heavy tiers at their efforts; only the decision tier is fixed (Jev).
            Provider::OpenCodeGo => &[
                delu_ai::GO_DEFAULT_MODEL,
                delu_ai::GO_DEEPSEEK_MODEL,
                delu_ai::GO_HY4_MODEL,
            ],
            Provider::OpenCode => &[
                delu_ai::OPENCODE_FREE_FLASH_MODEL,
                delu_ai::OPENCODE_PAID_FALLBACK_MODEL,
            ],
            Provider::VercelGateway => &["anthropic/claude-haiku-5.5", "openai/gpt-6.1-terra"],
            // A local server's models are whatever it has installed; only the live
            // list (and a saved pick the server has not answered about yet) names one.
            Provider::OnThisComputer | Provider::Ollama | Provider::LmStudio => &[],
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyAnthropic => Provider::Anthropic.models(),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenAi => Provider::OpenAi.models(),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenRouter => Provider::OpenRouter.models(),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyVercelGateway => Provider::VercelGateway.models(),
            // The tier map picks the model per task (`delu_ai::ProviderKind::tier_model`); this one
            // shows in the model field and is the no-pick default's.
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenCodeGo => Provider::OpenCodeGo.models(),
        }
    }

    /// The picker menu for this provider: the curated models first, then the live
    /// `/models` feed when it answered, then the bundled models.dev snapshot. Every
    /// model the key can use is listed (the menu scrolls); the saved model is
    /// always among them.
    #[must_use]
    pub fn effective_models(self, live: Option<&[String]>, saved: &str) -> Vec<String> {
        if self.is_local() {
            // Only what the server itself listed, never a built-in guess: an answered
            // empty list means no models, full stop. Before any answer, a saved pick
            // still shows so the field is not blank.
            let mut out: Vec<String> = Vec::new();
            if let Some(ids) = live {
                for id in ids {
                    if !id.is_empty() && !out.iter().any(|x| x == id) {
                        out.push(id.clone());
                    }
                }
                if out.is_empty() && !saved.is_empty() {
                    // Answered empty stays empty in the picker; the saved model is
                    // kept out on purpose (the detail says no models are installed).
                    return out;
                }
                return out;
            }
            if !saved.is_empty() {
                out.push(saved.to_owned());
            }
            return out;
        }
        let mut out: Vec<String> = self.models().iter().map(|s| (*s).to_owned()).collect();
        let mut push = |id: &str| {
            if !id.is_empty() && !out.iter().any(|x| x == id) {
                out.push(id.to_owned());
            }
        };
        if let Some(ids) = live {
            for id in ids {
                push(id);
            }
        }
        let kind = self
            .kind()
            .or_else(|| self.proxy_for().and_then(|p| p.kind()));
        if let Some(kind) = kind {
            for model in delu_ai::bundled_catalogue(&kind) {
                push(&model.id);
            }
        }
        // Google reports no cost, so only a model the table prices is offered (the daily
        // cap counts it), and only one that answers in text.
        if self == Provider::Google {
            let prices = delu_ai::PriceTable::bundled();
            out.retain(|id| {
                prices.price_for(id).is_some()
                    && !["-image", "-live", "-tts", "deep-research"]
                        .iter()
                        .any(|other| id.contains(other))
            });
        }
        if !saved.is_empty() && !out.iter().any(|x| x == saved) {
            out.push(saved.to_owned());
        }
        out
    }

    /// A free OpenRouter model: its maker may keep or train on the text, and the
    /// picker says so beside it.
    fn is_free_openrouter(self, id: &str) -> bool {
        self == Provider::OpenRouter && (id.ends_with(":free") || id == "openrouter/free")
    }

    /// What a provider does with the text beyond answering, for the sheet that asks
    /// before anything is sent.
    #[must_use]
    pub(crate) fn sheet_note(self) -> Option<&'static str> {
        match self {
            Provider::OpenRouter => {
                Some("Makers of free models may keep your text or train on it.")
            }
            Provider::Google => Some(
                "On Google\u{2019}s free tier, Google may use your text and people may read it. In the EEA, UK and Switzerland, turn billing on.",
            ),
            _ => None,
        }
    }

    /// A model's name for people (the menu and the field); other ids show as they are.
    #[must_use]
    pub fn model_label(id: &str) -> &str {
        match id {
            delu_ai::GO_DEEPSEEK_MODEL => "DeepSeek V4.1 Flash",
            delu_ai::GO_HY4_MODEL => "Hy4 Flash",
            delu_ai::GO_DECISION_MODEL => "Jev 1.14",
            delu_ai::GO_DEFAULT_MODEL => "Subq Savant 1.4 Free",
            delu_ai::OPENCODE_FREE_FLASH_MODEL => "DeepSeek V4.1 Flash Free",
            "gpt-6.1-terra" => "GPT-6.1 Terra",
            _ => id,
        }
    }

    /// OpenCode Go, direct or through the dev proxy: the providers with a tier map.
    fn is_go(self) -> bool {
        match self {
            Provider::OpenCodeGo => true,
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenCodeGo => true,
            _ => false,
        }
    }

    /// A model's name for people under this provider: the curated label
    /// when one exists, else the bundled catalogue's name for the id,
    /// else the id itself (local models keep their own names).
    #[must_use]
    pub fn label_for(self, id: &str) -> String {
        let curated = Self::model_label(id);
        if curated != id {
            return curated.to_owned();
        }
        let kind = self
            .kind()
            .or_else(|| self.proxy_for().and_then(|p| p.kind()));
        if let Some(kind) = kind
            && let Some(m) = delu_ai::bundled_catalogue(&kind)
                .iter()
                .find(|m| m.id == id && !m.name.is_empty())
        {
            return m.name.clone();
        }
        id.to_owned()
    }

    /// A short line under a model in the menu: which jobs it answers.
    #[must_use]
    pub fn model_note(self, id: &str) -> Option<&'static str> {
        // Free models are marked on every provider (the picker row's description):
        // the known free ids, and any snapshot model priced at zero. The Go default says so.
        if id == delu_ai::GO_DEFAULT_MODEL && self.is_go() {
            return Some("Default. Free");
        }
        if id == delu_ai::GO_DEFAULT_MODEL || id == delu_ai::OPENCODE_FREE_FLASH_MODEL {
            return Some("Free");
        }
        let kind = self
            .kind()
            .or_else(|| self.proxy_for().and_then(|p| p.kind()));
        if self.is_free_openrouter(id) {
            return Some("Free \u{b7} its maker may keep or train on your text");
        }
        if let Some(kind) = kind
            && delu_ai::bundled_catalogue(&kind).iter().any(|m| {
                m.id == id
                    && m.price
                        .is_some_and(|price| price.input == 0 && price.output == 0)
            })
        {
            return Some("Free");
        }
        if !self.is_go() {
            return None;
        }
        match id {
            delu_ai::GO_DEEPSEEK_MODEL => Some("Light reads at low effort, Check me at high"),
            delu_ai::GO_HY4_MODEL => Some("Light and Check me at high effort"),
            _ => None,
        }
    }

    /// The key's name in the secret store. Written out, never derived from the display name, so
    /// renaming a provider in the UI cannot orphan a saved key (A06-12). These are the names
    /// earlier builds derived, frozen as they were.
    pub(crate) fn secret_key(self) -> &'static str {
        match self {
            Provider::NotConnected => "reader.none",
            Provider::Anthropic => "reader.anthropic",
            Provider::OpenAi => "reader.openai",
            Provider::ChatGpt => "reader.chatgpt-subscription",
            Provider::Google => "reader.google",
            Provider::OpenRouter => "reader.openrouter",
            Provider::OpenCodeGo => "reader.opencode-go",
            Provider::OpenCode => "reader.opencode",
            Provider::VercelGateway => "reader.vercel-ai-gateway",
            Provider::OnThisComputer => "reader.on-this-computer",
            Provider::Ollama => "reader.ollama",
            Provider::LmStudio => "reader.lm-studio",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyAnthropic => "reader.anthropic-via-dev-proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenAi => "reader.openai-via-dev-proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenRouter => "reader.openrouter-via-dev-proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyVercelGateway => "reader.vercel-ai-gateway-via-dev-proxy",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenCodeGo => "reader.opencode-go-via-dev-proxy",
        }
    }

    /// A provider whose text leaves this device: it takes a key or a sign-in. Having no provider,
    /// local servers and the dev-proxy entries send nothing of their own (or are dev-only).
    #[must_use]
    pub fn is_remote(self) -> bool {
        matches!(self.caps().auth, Auth::ApiKey | Auth::SignIn) || self.is_dev_proxy()
    }

    /// The host the provider's calls go to. Empty for a provider that keeps the text here.
    #[must_use]
    pub fn host(self) -> &'static str {
        match self {
            Provider::Anthropic => "api.anthropic.com",
            Provider::OpenAi | Provider::ChatGpt => "api.openai.com",
            Provider::Google => "generativelanguage.googleapis.com",
            Provider::OpenRouter => "openrouter.ai",
            Provider::OpenCodeGo => "opencode.ai",
            Provider::OpenCode => "opencode.ai",
            Provider::VercelGateway => "ai-gateway.vercel.sh",
            Provider::NotConnected
            | Provider::OnThisComputer
            | Provider::Ollama
            | Provider::LmStudio => "",
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyAnthropic => Provider::Anthropic.host(),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenAi => Provider::OpenAi.host(),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenRouter => Provider::OpenRouter.host(),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyVercelGateway => Provider::VercelGateway.host(),
            #[cfg(feature = "dev-proxy")]
            Provider::ProxyOpenCodeGo => Provider::OpenCodeGo.host(),
        }
    }

    /// Where paragraphs and the key really go, named short: in the web
    /// dev build the calls ride the dev proxy on this computer first
    /// (the shipped web build calls the provider directly;
    /// docs/architecture/network.md).
    #[must_use]
    pub fn send_host(self) -> String {
        if self.is_dev_proxy() {
            format!("Delupad's proxy to {}", self.host())
        } else {
            self.host().to_owned()
        }
    }

    /// The name in the consent sheet and the facts (ChatGPT is OpenAI's, and says so).
    #[must_use]
    pub fn disclosure_name(self) -> &'static str {
        match self {
            Provider::ChatGpt => "OpenAI (ChatGPT)",
            #[cfg(feature = "dev-proxy")]
            p if p.is_dev_proxy() => p.proxy_for().unwrap_or(p).disclosure_name(),
            _ => self.name(),
        }
    }

    /// The second hop an aggregator adds, resolved from the model id's vendor prefix. The fallback
    /// names the user's own choice rather than inventing a company.
    #[must_use]
    pub fn upstream(self, model: &str) -> Option<String> {
        #[cfg(feature = "dev-proxy")]
        if let Some(real) = self.proxy_for() {
            return real.upstream(model);
        }
        if !matches!(
            self,
            Provider::OpenRouter
                | Provider::VercelGateway
                | Provider::OpenCodeGo
                | Provider::OpenCode
        ) {
            return None;
        }
        if self == Provider::VercelGateway {
            let vendor = vendor_name(model).map_or_else(
                || "the maker of the model you pick".to_owned(),
                |v| v.to_owned(),
            );
            return Some(format!("The gateway passes the request to {vendor}."));
        }
        if self == Provider::OpenCodeGo {
            return Some("OpenCode Go passes the request to its model provider.".to_owned());
        }
        if self == Provider::OpenCode {
            let vendor = vendor_name(model).map_or_else(
                || "the maker of the model you pick".to_owned(),
                |v| v.to_owned(),
            );
            return Some(format!("OpenCode passes the request to {vendor}."));
        }
        let vendor = vendor_name(model).map_or_else(
            || "the maker of the model you pick".to_owned(),
            |v| v.to_owned(),
        );
        Some(format!("OpenRouter passes the request to {vendor}."))
    }

    /// Where this platform keeps a key, as the sheet and Settings say it.
    #[must_use]
    pub fn key_location() -> &'static str {
        if cfg!(target_family = "wasm") {
            "this tab's memory"
        } else if cfg!(target_os = "macos") {
            "the macOS Keychain"
        } else if cfg!(target_os = "ios") {
            "the iPhone Keychain"
        } else if cfg!(target_os = "android") {
            "the Android Keystore"
        } else if cfg!(target_os = "windows") {
            "Windows Credential Manager"
        } else {
            "your system keychain"
        }
    }

    /// The "Your key" fact: where the key lives and the only host it goes to, as far as is
    /// known (a desktop Linux session may have no keychain, which only the first read finds
    /// out; the line does not promise one until then).
    #[must_use]
    pub(crate) fn key_line_for(self, kept: KeptIn) -> String {
        let session_only = kept == KeptIn::Session;
        #[cfg(feature = "dev-proxy")]
        if self.is_dev_proxy() {
            return format!(
                "Added by the development proxy from the developer's keychain. It goes only to {}.",
                self.host()
            );
        }
        let where_ = Self::key_location();
        if self == Provider::ChatGpt {
            return if session_only && !cfg!(target_family = "wasm") {
                format!(
                    "Signing in keeps the account token for this session only. The access token goes only to {}.",
                    self.send_host()
                )
            } else if kept == KeptIn::Unknown {
                format!(
                    "Signing in keeps the account token in your system keychain if there is one, and for this session only if there is not. The access token goes only to {}.",
                    self.send_host()
                )
            } else {
                format!(
                    "Signing in keeps the account token in {where_}. The access token goes only to {}.",
                    self.send_host()
                )
            };
        }
        if cfg!(target_family = "wasm") {
            format!(
                "Kept in this tab's memory, never in your notes. Goes only to {}.",
                self.send_host()
            )
        } else if session_only {
            format!(
                "Kept for this session only, never in the keychain or your notes. Goes only to {}.",
                self.send_host()
            )
        } else if kept == KeptIn::Unknown {
            format!(
                "Kept in your system keychain if there is one, and for this session only if there is not. Goes only to {}.",
                self.send_host()
            )
        } else {
            format!("Lives in {where_}. It goes only to {}.", self.send_host())
        }
    }
}

/// Normalizes a typed custom-server address to the OpenAI-compatible root the client
/// calls: a missing scheme becomes `http://`, a bare host and port gains `/v1`, trailing
/// slashes go. Loopback-ness is checked separately (`delu_llm::check_loopback_endpoint`
/// plus resolution); this only shapes the string.
pub(crate) fn normalize_local_address(input: &str) -> Option<String> {
    let t = input.trim().trim_end_matches('/');
    if t.is_empty() {
        return None;
    }
    let with_scheme = if t.contains("://") {
        t.to_owned()
    } else {
        format!("http://{t}")
    };
    let after = with_scheme.split("://").nth(1)?;
    if after.contains('/') {
        Some(with_scheme)
    } else {
        Some(format!("{with_scheme}/v1"))
    }
}

/// A model id's vendor prefix as a company name, when it carries one (`anthropic/…`). No table of
/// every model: an unknown or absent prefix is left to the caller's own sentence.
fn vendor_name(model: &str) -> Option<&'static str> {
    let vendor = model.split('/').next()?;
    Some(match vendor {
        "anthropic" => "Anthropic",
        "openai" => "OpenAI",
        "google" => "Google",
        "meta-llama" | "meta" => "Meta",
        "deepseek" => "DeepSeek",
        "mistralai" | "mistral" => "Mistral",
        "qwen" => "Qwen",
        "x-ai" => "xAI",
        "cohere" => "Cohere",
        _ => return None,
    })
}

/// When Delu looks up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cadence {
    /// When a paragraph is finished and typing has paused.
    #[default]
    Paragraph,
    /// On a timer while idle.
    FiveMinutes,
    /// Only on Check me.
    OnAsk,
}

impl Cadence {
    /// The three, in the order of the control.
    pub const ALL: [Cadence; 3] = [Cadence::Paragraph, Cadence::FiveMinutes, Cadence::OnAsk];

    /// The label on the segmented control.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Cadence::Paragraph => "After each paragraph",
            Cadence::FiveMinutes => "Every 5 minutes",
            Cadence::OnAsk => "Only when I ask",
        }
    }

    /// The reader mode this cadence runs. One table: the settings control, the palette commands
    /// and the bridge all go through it (B2-10).
    #[must_use]
    pub fn mode(self) -> delu_ai::Mode {
        match self {
            Cadence::Paragraph => delu_ai::Mode::AfterParagraph,
            Cadence::FiveMinutes => delu_ai::Mode::Every5Min,
            Cadence::OnAsk => delu_ai::Mode::Manual,
        }
    }

    /// The cadence a reader mode came from (a bridge built with an older setting).
    #[must_use]
    pub fn from_mode(mode: delu_ai::Mode) -> Self {
        match mode {
            delu_ai::Mode::AfterParagraph => Cadence::Paragraph,
            delu_ai::Mode::Every5Min => Cadence::FiveMinutes,
            delu_ai::Mode::Manual => Cadence::OnAsk,
            // a mode added later reads as the default cadence rather than moving the user's setting
            _ => Cadence::Paragraph,
        }
    }
}

/// The kinds of note the reader may write, in the order of the list.
pub const KINDS: [(Kind, &str); 5] = [
    (Kind::Counterpoint, "Counterpoint"),
    (Kind::Steelman, "Strongest opposing view"),
    (Kind::Fallacy, "Fallacy"),
    (Kind::Assumption, "Unstated assumption"),
    (Kind::Contradiction, "Contradicts an earlier note"),
];

/// Most notes one read may leave.
pub const MAX_NOTES: u8 = 6;

/// A saved provider, or the default for a name this build does not know.
fn provider_or_default<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Provider, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(Provider::deserialize(&v).unwrap_or_else(|e| {
        log::warn!("settings: unknown reader provider {v} ({e}); using the default");
        Provider::default()
    }))
}

/// Who is signed in with ChatGPT: the non-secret record of a sign-in (see
/// [`ReaderPrefs::chatgpt_signin`]). The tokens themselves stay in the key store.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatGptSignIn {
    /// The account name shown in Settings (the email, or a plain label).
    pub account: String,
    /// A Free (identity-only) sign-in: no plan usage to share.
    pub free: bool,
}

/// Delu's settings that are not secret. Saved with the other preferences.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderPrefs {
    /// Who reads. A provider this build does not know (written by a newer build) reads as the
    /// default rather than failing the whole preferences file (A06-02).
    #[serde(deserialize_with = "provider_or_default")]
    pub provider: Provider,
    /// The model; empty is the provider's first.
    pub model: String,
    /// When it reads.
    pub cadence: Cadence,
    /// Also check on manual saves (explicit saves only; autosaves do not count). Default off.
    pub on_save_check: bool,
    /// On battery, read only on request.
    pub battery_on_ask: bool,
    /// Notes per read, 1 to [`MAX_NOTES`].
    pub max_notes: u8,
    /// Which of [`KINDS`] are on.
    pub kinds: [bool; 5],
    /// "Ask questions about my writing". Off: no automatic reads, and Check me says so.
    pub questions_enabled: bool,
    /// "Spot where notes agree or disagree". Off mutes the tension kind and the comparing
    /// of notes, and keeps the saved state of both.
    pub tensions_row: bool,
    /// True while the user accepted the OpenCode Go terms warning.
    pub opencode_terms: bool,
    /// ChatGPT accounts that have seen the first-use "You're using your ChatGPT plan"
    /// confirmation (by account name), so it shows once per signed-in account.
    #[serde(default)]
    pub chatgpt_confirmed: Vec<String>,
    /// This host's stable SIWC `ext_agent_host_id`, generated once and reused on every
    /// sign-in (never a user identifier; the tokens themselves stay in the keychain).
    #[serde(default)]
    pub chatgpt_host_id: String,
    /// The OpenCode free model this key could not use, remembered across restarts so the
    /// failed pick is never left stored as usable (spec §4.3): Settings tags its picker
    /// row and shows the Not available card until the paid fallback is picked or the key
    /// changes. A model id only; no key or note text.
    #[serde(default)]
    pub opencode_not_available: Option<String>,
    /// Per-provider key hints (secret name → "sk-ant-…3f9a"), stored at save
    /// time by [`key_hint_for`], and dropped when the key is removed. A saved key
    /// is never fully readable again (task E): the field shows only this hint,
    /// and the secret itself is read only by a request and the key check. The
    /// entry is also the record that a key is saved ([`ReaderPrefs::key_saved`]):
    /// status never asks the key store. A key saved before hints existed has no
    /// entry and shows as not set up until it is pasted again.
    #[serde(default)]
    pub key_hints: Vec<(String, String)>,
    /// The signed-in ChatGPT account, written when the sign-in completes and cleared on
    /// sign-out. Like the key hints it is the non-secret record Settings and status read:
    /// who is signed in, and whether the plan is Free, never come from opening the key
    /// store (the tokens stay there until a request needs one).
    #[serde(default)]
    pub chatgpt_signin: Option<ChatGptSignIn>,
    /// The record was written by a launch with no keychain: its keys were held in memory and
    /// went with it, so the next launch drops it (`key_state::at_launch`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keys_until_quit: bool,
    /// The consent sheet's answer, asked once ever for this library (ux-simplify slice 13):
    /// switching provider or note, or crossing the daily cap, never re-asks. Stored with the
    /// other local preferences; removing a key or “Forget consent” clears it.
    pub consent_once: bool,
    /// “Not now” on the consent sheet (privacy-ux §0): no consent, the hold stays, and the
    /// sheet never reopens by itself — not on a later key save, provider change or automatic
    /// read. Only the user's own send (Check me) or Review opens it again. Confirming or
    /// forgetting the choice clears it.
    #[serde(default)]
    pub consent_declined: bool,
    /// The version of the consent sheet last answered. 1 names the pairs
    /// relation checks send (the sheet's text since 2026-12-12, in every
    /// shipped build since beta.1); 0 is no answer, or an answer to a
    /// sheet that did not name them (a v0.1.0-era yes, or a migrated
    /// per-provider answer). Relation checks wait for version 1 (asked
    /// again before pairs are sent); ordinary reads rest on
    /// `consent_once` at any version.
    #[serde(default)]
    pub consent_version: u8,
    /// The only yes so far was to the sheet for a model on this computer, which says nothing
    /// is sent: it does not cover a provider on the internet.
    #[serde(default)]
    pub consent_local_only: bool,
    /// The one line that says Delu now skips the folders on the list was answered, or a yes
    /// on a sheet that names them came first: it is not shown again.
    #[serde(default)]
    pub skip_notice_seen: bool,
    /// The per-provider answers from before consent was asked once ever. Read once at load,
    /// migrated into `consent_once`, then dropped: never saved again.
    #[serde(default, skip_serializing)]
    pub confirmed: Vec<Provider>,
    /// The most the reader may spend in a day, in cents. Automatic runs stop at it; Check me never does.
    pub daily_cap_cents: u32,
    /// Development options (the dev proxy providers). Set by hand in the settings file; the web
    /// build uses `?debug` in the address instead.
    pub dev: bool,
    /// Which kind of server "On this computer" is: the one discovery found, or the
    /// custom server the person named (`local_address`).
    #[serde(default)]
    pub local_kind: LocalKind,
    /// The custom on-this-computer server's address as typed (normalized on use);
    /// empty while a found server (Ollama or LM Studio) serves.
    #[serde(default)]
    pub local_address: String,
    /// The app at `local_address`, when its model list named it, so it is not called
    /// "your own server". Absent from the file when there is nothing to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_app: Option<LocalApp>,
    /// The one server the saved key on this computer belongs to (see [`key_address`]):
    /// the key is sent there and nowhere else. Empty until it has a server.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_key_address: String,
    /// The day (days since the epoch) the saved spending is for.
    pub spent_day: u64,
    /// Micro-dollars spent that day, saved so a restart does not reset the day's cap.
    pub spent_micro: u64,
    /// Runs that day, saved with the spend so the budget line counts them after a restart
    /// (UI audit F13: spend survived a restart, the run count did not).
    pub spent_runs: u32,
    /// Stops raised by failed calls, remembered on this device (never in the
    /// synced library) so a restart keeps what is still true: each names the
    /// provider, model, a fingerprint of the key or sign-in (never the key),
    /// the reason and the end. A reason this build does not know is ignored.
    #[serde(default)]
    pub stops: Vec<delu_ai::Stop>,
    /// The decision gate's remembered limit refusal (until when, and the
    /// fingerprint it belongs to), device-local like the stop above.
    #[serde(default)]
    pub gate_refused_until_ms: Option<u64>,
    #[serde(default)]
    pub gate_refused_stamp: String,
    /// One remembered model per provider (secret name → model id), the same
    /// shape as `key_hints`. `model` above mirrors the entry for the provider
    /// in use; switching away and back restores each provider's own pick.
    /// A file from before this field has no entries: load moves the single
    /// saved `model` to the provider in use (`migrate_model_picks`).
    #[serde(default)]
    pub model_picks: Vec<(String, String)>,
    /// Secret names of saved keys their provider refused, kept so the row still says so after
    /// a restart. A new or removed key, or an answer from the provider, takes a name out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused_keys: Vec<String>,
    /// Who was in use when Delu stopped (provider and model display names),
    /// beside the stopped line above, so the message names them after a
    /// restart too. Empty in files from before this field.
    #[serde(default)]
    pub stopped_provider: String,
    #[serde(default)]
    pub stopped_model: String,
}

impl Default for ReaderPrefs {
    fn default() -> Self {
        ReaderPrefs {
            provider: Provider::NotConnected,
            model: String::new(),
            cadence: Cadence::Paragraph,
            on_save_check: false,
            battery_on_ask: true,
            max_notes: 3,
            kinds: [true; 5],
            questions_enabled: true,
            tensions_row: true,
            opencode_terms: false,
            chatgpt_confirmed: Vec::new(),
            chatgpt_host_id: String::new(),
            opencode_not_available: None,
            key_hints: Vec::new(),
            chatgpt_signin: None,
            keys_until_quit: false,
            consent_once: false,
            consent_declined: false,
            consent_version: 0,
            consent_local_only: false,
            skip_notice_seen: false,
            confirmed: Vec::new(),
            daily_cap_cents: 100,
            dev: false,
            local_kind: LocalKind::Custom,
            local_address: String::new(),
            local_app: None,
            local_key_address: String::new(),
            spent_day: 0,
            spent_micro: 0,
            spent_runs: 0,
            stops: Vec::new(),
            gate_refused_until_ms: None,
            gate_refused_stamp: String::new(),
            model_picks: Vec::new(),
            refused_keys: Vec::new(),
            stopped_provider: String::new(),
            stopped_model: String::new(),
        }
    }
}

/// A stable, non-secret fingerprint of a ChatGPT account name (FNV-1a 64, hex): enough
/// to tell accounts apart for the once-per-account confirmation without storing the
/// email itself in the library preferences. Not a security hash; tokens stay in the
/// secret store.
fn account_hash(account: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in account.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}
impl ReaderPrefs {
    /// Whether any kind's switch is on: with none, nothing may be sent, and
    /// the bar says so from this fact alone (never from a stored line).
    #[must_use]
    pub fn any_kind_on(&self) -> bool {
        self.switched_kinds().contains(&true)
    }

    /// The kind switches as they count: the agree row holds the Tension one.
    fn switched_kinds(&self) -> [bool; 5] {
        let mut kinds = self.kinds;
        kinds[crate::delu_ai_rows::TENSION_KIND] &= self.tensions_row;
        kinds
    }

    /// Turns `kind` off for good (the Fewer like this answer, A09-14): saved with the
    /// preferences, so the Delu page, every bridge and the next launch agree. Returns whether it
    /// was on.
    pub fn turn_off(&mut self, kind: Kind) -> bool {
        let Some(i) = KINDS.iter().position(|(k, _)| *k == kind) else {
            return false;
        };
        match self.kinds.get_mut(i) {
            Some(on) if *on => {
                *on = false;
                true
            }
            _ => false,
        }
    }

    /// The model in use: the saved one when this provider lists it, else the provider's first.
    #[must_use]
    pub fn model(&self) -> &str {
        let list = self.provider.models();
        list.iter()
            .copied()
            .find(|m| *m == self.model)
            .or_else(|| list.first().copied())
            .unwrap_or("")
    }

    /// Whether a key of the person's own is saved for `p`. The record is the hint written at
    /// save time and dropped on removal, so this never opens the key store: starting the app,
    /// opening a library, the tour and Settings all ask it freely.
    #[must_use]
    pub fn key_saved(&self, p: Provider) -> bool {
        self.key_hint(p).is_some()
    }

    /// Who is signed in with ChatGPT, from the record.
    #[must_use]
    pub fn chatgpt_account(&self) -> Option<&str> {
        self.chatgpt_signin.as_ref().map(|s| s.account.as_str())
    }

    /// Whether the signed-in ChatGPT account is a Free (identity-only) sign-in.
    #[must_use]
    pub fn chatgpt_is_free(&self) -> bool {
        self.chatgpt_signin.as_ref().is_some_and(|s| s.free)
    }

    /// The stored hint for `p`'s saved key, if one was saved with it.
    #[must_use]
    pub fn key_hint(&self, p: Provider) -> Option<&str> {
        self.key_hints
            .iter()
            .find(|(name, _)| name == p.secret_key())
            .map(|(_, hint)| hint.as_str())
    }

    /// Stores (or, with `None`, drops) `p`'s key hint. Only
    /// [`crate::key_state::RecordChange`] writes the record in the app; this is the same
    /// write for a test that seeds one.
    #[cfg(test)]
    pub fn set_key_hint(&mut self, p: Provider, hint: Option<String>) {
        self.set_hint_named(p.secret_key(), hint);
    }

    /// Stores (or, with `None`, drops) the hint of the secret called `name`.
    pub(crate) fn set_hint_named(&mut self, name: &str, hint: Option<String>) {
        match hint {
            Some(hint) => {
                if let Some(slot) = self.key_hints.iter_mut().find(|(n, _)| n == name) {
                    slot.1 = hint;
                } else {
                    self.key_hints.push((name.to_owned(), hint));
                }
            }
            None => {
                self.key_hints.retain(|(n, _)| n != name);
                self.refused_keys.retain(|n| n != name);
            }
        }
    }

    /// Whether `p`'s provider refused the saved key.
    pub fn key_refused(&self, p: Provider) -> bool {
        self.refused_keys.iter().any(|n| n == p.secret_key())
    }

    fn set_key_refused(&mut self, p: Provider, refused: bool) {
        self.refused_keys.retain(|n| n != p.secret_key());
        if refused {
            self.refused_keys.push(p.secret_key().to_owned());
        }
    }

    /// Changes provider; the outgoing provider's model is remembered and
    /// the incoming provider's remembered model (if any) becomes current,
    /// so switching away and back keeps each provider's own pick.
    pub fn pick_provider(&mut self, p: Provider) {
        if self.provider == p {
            return;
        }
        let old = self.provider;
        let old_model = std::mem::take(&mut self.model);
        self.store_pick(old, &old_model);
        // Read the incoming pick from the stored picks directly: once
        // `provider` is `p`, `remembered_model(p)` reads `model` itself.
        let next = self
            .model_picks
            .iter()
            .find(|(n, _)| n == p.secret_key())
            .map_or_else(String::new, |(_, m)| m.clone());
        self.provider = p;
        self.model = next;
    }

    /// Stores (or, with an empty model, drops) `p`'s remembered pick.
    /// Returns whether the stored picks changed.
    fn store_pick(&mut self, p: Provider, model: &str) -> bool {
        let name = p.secret_key();
        let before = self.model_picks.clone();
        if model.is_empty() {
            self.model_picks.retain(|(n, _)| n != name);
        } else if let Some(slot) = self.model_picks.iter_mut().find(|(n, _)| n == name) {
            slot.1 = model.to_owned();
        } else {
            self.model_picks.push((name.to_owned(), model.to_owned()));
        }
        self.model_picks != before
    }

    /// The model remembered for `p`: the current `model` for the provider
    /// in use, its stored pick for any other, empty when none was chosen.
    #[must_use]
    pub fn remembered_model(&self, p: Provider) -> &str {
        if p == self.provider {
            return &self.model;
        }
        self.model_picks
            .iter()
            .find(|(n, _)| n == p.secret_key())
            .map_or("", |(_, m)| m.as_str())
    }

    /// Records `id` as `p`'s model pick (and as the current model when `p`
    /// is the provider in use).
    pub fn set_model_for(&mut self, p: Provider, id: &str) {
        if p == self.provider {
            self.model = id.to_owned();
        }
        self.store_pick(p, id);
    }

    /// Load-time migration (beta.3): a file from before per-provider picks
    /// holds one saved model for the provider in use; move it to that
    /// provider's entry (the legacy Ollama/LM Studio rows fold into
    /// "On this computer" first, via `migrate_local_server`). Returns true
    /// when the file changed, so the caller saves it back once.
    pub(crate) fn migrate_model_picks(&mut self) -> bool {
        let mut changed = false;
        for legacy in [Provider::Ollama, Provider::LmStudio] {
            let legacy_name = legacy.secret_key();
            let legacy_pick = self
                .model_picks
                .iter()
                .position(|(n, _)| n == legacy_name)
                .map(|at| self.model_picks.remove(at).1);
            if let Some(pick) = legacy_pick {
                changed = true;
                if self.remembered_model(Provider::OnThisComputer).is_empty()
                    && self.provider != Provider::OnThisComputer
                {
                    self.store_pick(Provider::OnThisComputer, &pick);
                } else if self.provider == Provider::OnThisComputer && self.model.is_empty() {
                    self.model = pick;
                }
            }
        }
        let current = self.model.clone();
        changed |= self.store_pick(self.provider, &current);
        // A current entry that disagrees with `model` (a hand-edited or
        // downgraded file): `model` is the in-use pick and wins.
        changed
    }

    /// What the reader session runs with: when it reads, how many notes, which kinds, battery.
    #[must_use]
    pub fn to_settings(&self) -> delu_ai::ReaderSettings {
        let mode = if self.questions_enabled {
            self.cadence.mode()
        } else {
            delu_ai::Mode::Manual
        };
        let kinds = self.switched_kinds();
        let mut enabled_kinds: Vec<delu_ai::Kind> = KINDS
            .iter()
            .zip(kinds)
            .filter(|(_, on)| *on)
            .filter_map(|((k, _), _)| crate::delu_reader::bridge::delu_kind(*k))
            .collect();
        // Kinds without a switch (question, evidence gap, ambiguity) ride
        // along whenever any switch is on, cloud runs included: the schema
        // already offers them, the decision gate already asks for them, and
        // a local run's tier kinds include them. Dropping them on cloud
        // runs paid for answers post-processing then threw away.
        if kinds.contains(&true) {
            for k in [
                delu_ai::Kind::Question,
                delu_ai::Kind::EvidenceGap,
                delu_ai::Kind::Ambiguity,
            ] {
                if !enabled_kinds.contains(&k) {
                    enabled_kinds.push(k);
                }
            }
        }
        // The kinds turned off with a switch, by name: a local run asks for
        // its tier kinds minus these, so tier kinds without a switch
        // (question, evidence gap, ambiguity) stay on for local models.
        let disabled_kinds = KINDS
            .iter()
            .zip(kinds)
            .filter(|(_, on)| !*on)
            .filter_map(|((k, _), _)| crate::delu_reader::bridge::delu_kind(*k))
            .collect();
        // The stored stops ride along: matching happens where a call would go
        // out, against the provider, model and key fingerprint in use.
        delu_ai::ReaderSettings {
            mode,
            max_per_run: usize::from(self.max_notes),
            on_battery_manual_only: self.battery_on_ask,
            enabled_kinds,
            disabled_kinds,
            on_save: self.questions_enabled && self.on_save_check,
            stops: self.stops.clone(),
            ..delu_ai::ReaderSettings::default()
        }
    }

    /// Moves the daily dollar cap by `steps` of 25 cents, between 0 and 50 dollars.
    pub fn step_daily_cap(&mut self, steps: i32) {
        let cents = i64::from(self.daily_cap_cents) + i64::from(steps) * 25;
        self.daily_cap_cents = u32::try_from(cents.clamp(0, 5_000)).unwrap_or(100);
    }

    /// Adds or takes off a step of the cap, kept within 1 and [`MAX_NOTES`].
    pub fn step_max(&mut self, delta: i8) {
        self.max_notes = self
            .max_notes
            .saturating_add_signed(delta)
            .clamp(1, MAX_NOTES);
    }

    /// Whether this device has answered the consent sheet. Asked once ever: the answer
    /// covers every provider, note and cap crossing; the sheet itself names the provider it
    /// was asked for. One exception: a yes for a model on this computer said nothing is
    /// sent, so it does not cover a provider on the internet.
    #[must_use]
    pub fn is_confirmed(&self) -> bool {
        self.consent_once && !(self.consent_local_only && self.provider.is_remote())
    }

    /// Records the yes on the sheet of the provider in use.
    pub fn confirm(&mut self) {
        self.consent_local_only =
            self.provider.is_local() && (!self.consent_once || self.consent_local_only);
        self.consent_once = true;
        self.consent_declined = false;
        self.consent_version = self.consent_version.max(CURRENT_CONSENT_VERSION);
    }

    /// Records a “Not now”: the hold stays, and nothing opens the sheet by itself again
    /// (privacy-ux §0). An explicit send or Review still can.
    pub fn decline(&mut self) {
        self.consent_declined = true;
    }

    /// Whether `account` has seen the ChatGPT first-use confirmation. Stored as a hash
    /// (see [`account_hash`]): the account name is an email and stays out of the plain
    /// library preferences next to the tokens it describes.
    #[must_use]
    pub fn chatgpt_plan_confirmed(&self, account: &str) -> bool {
        let h = account_hash(account);
        self.chatgpt_confirmed.iter().any(|a| a == &h)
    }

    /// Records the ChatGPT first-use confirmation for `account` (once per account).
    pub fn confirm_chatgpt_plan(&mut self, account: &str) {
        if !self.chatgpt_plan_confirmed(account) {
            self.chatgpt_confirmed.push(account_hash(account));
        }
    }

    /// The key was removed, or the user asked to answer again: the sheet returns.
    pub fn forget(&mut self) {
        self.consent_once = false;
        self.consent_declined = false;
        self.consent_version = 0;
        self.consent_local_only = false;
    }

    /// Saves `found` as the server on this computer, at the address it answered on.
    pub(crate) fn adopt_local(&mut self, found: &delu_llm::DiscoveredLocalServer) {
        (self.local_kind, self.local_address) = saved_form(found);
        self.local_app = (self.local_kind == LocalKind::Custom)
            .then(|| LocalApp::of(found.kind))
            .flatten();
    }

    /// Load-time migration: a library saved on the old Ollama or LM Studio row moves to
    /// the one "On this computer" row, keeping its model and remembering which server it
    /// was. Returns true when the file changed, so the caller saves it back.
    pub(crate) fn migrate_local_server(&mut self) -> bool {
        match self.provider {
            Provider::Ollama => {
                self.provider = Provider::OnThisComputer;
                self.local_kind = LocalKind::Ollama;
                self.forget_old_row_address();
                true
            }
            Provider::LmStudio => {
                self.provider = Provider::OnThisComputer;
                self.local_kind = LocalKind::LmStudio;
                self.forget_old_row_address();
                true
            }
            _ => false,
        }
    }

    /// The old rows had one fixed address each, so a saved one there is a leftover from a
    /// custom server and must not be where their model is now asked.
    fn forget_old_row_address(&mut self) {
        self.local_address.clear();
        self.local_app = None;
    }

    /// Load-time migration (ux-simplify slice 13): any per-provider answer in an old file
    /// means the person already chose, so the once-ever answer starts set and the legacy
    /// list is dropped. Returns true when the file changed, so the caller saves it back.
    pub(crate) fn migrate_consent(&mut self) -> bool {
        if self.confirmed.is_empty() {
            return false;
        }
        self.consent_once = true;
        self.confirmed.clear();
        true
    }
}

/// The current consent sheet version: the first sheet that names the
/// pairs relation checks send is version 1 (its text since 2026-12-12).
pub(crate) const CURRENT_CONSENT_VERSION: u8 = 1;

/// Whether relation checks (pairs sent) still owe the person the current
/// sheet: they answered yes to an older sheet that did not name the
/// pairs (version 0), with a remote provider ready to send. Ordinary
/// reads are not held by this; only pairs wait, and the sheet is asked
/// again before any pair is sent.
#[must_use]
pub(crate) fn relations_consent_stale(
    prefs: &ReaderPrefs,
    choice: Option<&crate::delu_reader::provider::Choice>,
) -> bool {
    let p = effective_provider(prefs);
    prefs.consent_once
        && prefs.consent_version < CURRENT_CONSENT_VERSION
        && p.is_remote()
        && choice.is_some_and(|c| c.keyed || c.chatgpt || p.is_dev_proxy())
}

/// The hold: a remote provider is ready to send (it has a key or a sign-in) and the once-ever
/// consent answer is still missing. Delupad sends nothing until it is given.
#[must_use]
pub(crate) fn consent_held(
    prefs: &ReaderPrefs,
    choice: Option<&crate::delu_reader::provider::Choice>,
) -> bool {
    // the provider the reader really runs on: a dev-only pick without the dev options is no provider
    let p = effective_provider(prefs);
    if p.is_local() {
        // Its own sheet, which names the app Delupad sends to.
        return !prefs.is_confirmed();
    }
    p.is_remote()
        && !prefs.is_confirmed()
        && choice.is_some_and(|c| c.keyed || c.chatgpt || p.is_dev_proxy())
}

/// [`consent_held`] from what Settings can see: a provider is in use, on this computer or not,
/// and the once-ever answer is missing.
#[must_use]
pub(crate) fn settings_consent_held(prefs: &ReaderPrefs) -> bool {
    in_use_provider(prefs).is_some() && !prefs.is_confirmed()
}

/// Whether `p` has what it needs to send: a key or sign-in of the person's own
/// ([`user_connected`]), a key the build provides (a personal build's baked key), or a dev proxy.
/// A fact about one provider, for a row that is only looked at (the sheet's trigger on a key save);
/// which provider is *in use* is [`in_use_provider`] alone.
pub(crate) fn provider_ready(prefs: &ReaderPrefs, p: Provider) -> bool {
    user_connected(prefs, p) || builtin::present(p) || p.is_dev_proxy()
}

/// Nothing connected is in use ([`in_use_provider`] says none), or the one in use is the local row
/// with no server found behind it (no model found, no saved custom address). A merely looked-at row
/// that connects (a local server found) may then become active by itself; when something
/// connected is in use it never switches the person underneath.
pub(crate) fn nothing_connected_in_use(cx: &mut App, prefs: &ReaderPrefs) -> bool {
    match in_use_provider(prefs) {
        None => true,
        Some(Provider::OnThisComputer) => {
            let found_model = cx.try_global::<ReaderUi>().is_some_and(|ui| {
                ui.local_found
                    .as_ref()
                    .is_some_and(|f| !f.models.is_empty())
            });
            !found_model && !Provider::custom_address_in_use(prefs)
        }
        Some(_) => false,
    }
}

/// Whether the user themselves connected `p`: a saved key of theirs or a ChatGPT
/// sign-in — never a key the build provides. Getting started's AI screen skips on
/// this (an alpha build's built-in key still shows the screen, connected, instead).
pub(crate) fn user_connected(prefs: &ReaderPrefs, p: Provider) -> bool {
    prefs.key_saved(p) || (p.caps().auth == Auth::SignIn && prefs.chatgpt_account().is_some())
}

/// True when the development options (the dev proxy providers) are on: `?debug` in the page address
/// on the web, the `dev` setting on desktop. Never an environment variable.
#[must_use]
pub fn dev_options(prefs: &ReaderPrefs) -> bool {
    // A release build has none of this code or its text (audit F14): `?debug` is ignored there, and
    // so is a hand-edited `dev` preference.
    let compiled = cfg!(any(feature = "dev-seed", feature = "dev-proxy"));
    if !compiled {
        return false;
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = prefs;
        web_sys::window()
            .and_then(|w| w.location().search().ok())
            .is_some_and(|q| {
                q.trim_start_matches('?')
                    .split('&')
                    .any(|kv| kv == "debug" || (kv.starts_with("debug=") && kv != "debug=0"))
            })
    }
    #[cfg(not(target_family = "wasm"))]
    {
        prefs.dev
    }
}

/// Development only, web build with the `dev-proxy` feature: `?debug&ai=proxy` in the page address
/// picks "OpenCode Go via dev proxy" at start-up, so a fresh tab needs no clicks in
/// Settings. Other pages and release builds never see it.
#[cfg(all(target_family = "wasm", feature = "dev-proxy"))]
pub(crate) fn preselect_dev_proxy(reader: &mut ReaderPrefs) {
    let wanted = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|q| {
            let mut debug = false;
            let mut proxy = false;
            for kv in q.trim_start_matches('?').split('&') {
                debug |= kv == "debug" || (kv.starts_with("debug=") && kv != "debug=0");
                proxy |= kv == "ai=proxy";
            }
            debug && proxy
        });
    if wanted {
        reader.pick_provider(Provider::ProxyOpenCodeGo);
    }
}

/// A throwaway secret store for a render test: never the app's real keychain entry.
#[cfg(test)]
pub(crate) fn use_test_secrets(cx: &mut App) {
    let store = Secrets::memory();
    if cx.has_global::<ReaderUi>() {
        // the page opened before the test store existed; point it at the same store so a key saved
        // after the page opened is visible to the page, as it is in the app
        cx.global_mut::<ReaderUi>().secrets = store.clone();
    }
    cx.set_global(SharedSecrets(store));
}

/// A store that counts the reads reaching the key store under the session cache, with `saved`
/// already in it: the tests of the rule that only a request reads a key.
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) fn use_counting_secrets(
    cx: &mut App,
    saved: &[(&str, &str)],
) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
    let (store, reads) = Secrets::counting(saved);
    use_secrets_for_test(cx, store);
    reads
}

/// A secret store the test built (a fake keychain that counts reads, refuses or lacks a key),
/// in place of the app's, for the page too.
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) fn use_secrets_for_test(cx: &mut App, store: Secrets) {
    if cx.has_global::<ReaderUi>() {
        cx.global_mut::<ReaderUi>().secrets = store.clone();
    }
    cx.set_global(SharedSecrets(store));
}

/// `store` as the app's key store under the session cache, unread: the compatibility tests of what
/// each shipped build left in the keychain (`build_compat.rs`).
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) fn use_secret_store_for_test(
    cx: &mut App,
    store: std::sync::Arc<dyn SecretStore + Send + Sync>,
) {
    let store = Secrets::over(store);
    if cx.has_global::<ReaderUi>() {
        cx.global_mut::<ReaderUi>().secrets = store.clone();
    }
    cx.set_global(SharedSecrets(store));
}

/// Drops what this session learned of the keys, as a restart does.
#[cfg(test)]
pub(crate) fn forget_key_checks_for_test(cx: &mut App) {
    if cx.has_global::<ReaderUi>() {
        cx.global_mut::<ReaderUi>().key_checks.clear();
    }
}

/// A key in that store, for the tests that need a provider ready to send.
#[cfg(test)]
pub(crate) fn save_test_key(cx: &mut App, p: Provider, key: &str) {
    let store = secrets(cx);
    put_key(&store, p, key).expect("the test store takes the key");
    // As a real save does: the hint lands in prefs, the secret stays in the store.
    let mut prefs = crate::settings::prefs();
    prefs.reader.set_key_hint(p, Some(key_hint_for(key)));
    crate::settings::set_prefs_for_test(prefs);
}

/// Seeds the on-this-computer probe answer for render tests (no server is
/// listening under test, so the answer is planted, not awaited).
#[cfg(test)]
pub(crate) fn seed_local_probe(cx: &mut App, found: Option<delu_llm::DiscoveredLocalServer>) {
    if !cx.has_global::<ReaderUi>() {
        return;
    }
    let ui = cx.global_mut::<ReaderUi>();
    ui.local_probe_gen += 1;
    // A seeded answer is the look already spent: renders must not spend
    // a real probe over it (panel opens reset this flag themselves).
    ui.local_rechecked = true;
    match &found {
        Some(f) => {
            ui.live_local_infos
                .insert(Provider::OnThisComputer, f.models.clone());
            ui.live_models.insert(
                Provider::OnThisComputer,
                f.models.iter().map(|m| m.id.clone()).collect(),
            );
            ui.local_servers = vec![f.clone()];
            ui.local_found = Some(f.clone());
            ui.local_probe = LocalProbe::Found;
        }
        None => {
            ui.local_found = None;
            ui.local_probe = LocalProbe::NotFound;
        }
    }
}

/// Seeds the probing state for render tests (a probe is on its way).
#[cfg(test)]
pub(crate) fn seed_local_probing(cx: &mut App) {
    if !cx.has_global::<ReaderUi>() {
        return;
    }
    cx.global_mut::<ReaderUi>().local_probe = LocalProbe::Probing;
}

/// The one local search's due check, shared by the Settings page opening and
/// Getting started's AI screen: one search, one state (`ReaderUi`), whoever
/// opens a surface that shows the local row first. A look is due when the
/// chosen provider is this computer (and no saved custom address is refused)
/// and the probe is idle, or settled (found or not found) before this panel
/// spent its one re-look. Flipping to Probing synchronously here means a
/// re-render cannot spawn a second probe; the caller spawns
/// [`Workspace::spawn_local_probe`] with the returned generation. Manual
/// retries ([`Workspace::reader_probe_local_now`]) ignore this due check.
pub(crate) fn begin_local_probe_if_due(cx: &mut App) -> Option<u64> {
    if !cx.has_global::<ReaderUi>() {
        return None;
    }
    let prefs = crate::settings::prefs().reader;
    // The search belongs to the viewed row: looking at On this computer
    // (in Settings or the tour) asks, whether or not it is the active one.
    let p = viewed_provider(cx, &prefs);
    if p != Provider::OnThisComputer || p.saved_custom_refused(&prefs) {
        return None;
    }
    let ui = cx.global_mut::<ReaderUi>();
    let due = ui.local_probe == LocalProbe::Idle
        || ((matches!(ui.local_probe, LocalProbe::NotFound | LocalProbe::Listed)
            || ui.local_found.is_some())
            && !ui.local_rechecked);
    if !due {
        return None;
    }
    ui.local_probe = LocalProbe::Probing;
    ui.local_rechecked = true;
    ui.local_probe_gen += 1;
    let probe_gen = ui.local_probe_gen;
    // No notify here: this runs inside a render, and the dropped press's
    // window redraws at its expiry timer at the latest.
    let _ = ui.press_recheck.take_if(|p| p.probe_gen != probe_gen);
    Some(probe_gen)
}

/// Sets the test-only local probe transport (a fake server on this computer).
#[cfg(test)]
pub(crate) fn set_local_http_for_test(cx: &mut App, http: Option<crate::delu_egress::HttpArc>) {
    if cx.has_global::<ReaderUi>() {
        cx.global_mut::<ReaderUi>().local_http_test = http;
    }
}

/// Types an address into "Use another address" and uses it, for render tests.
#[cfg(test)]
pub(crate) fn type_local_address(cx: &mut App, text: &str) {
    let field = cx.global::<ReaderUi>().local_field.clone();
    field.update(cx, |f, cx| f.set_text(text, cx));
}

/// The models "On this computer" offers, for render tests.
#[cfg(test)]
pub(crate) fn effective_local_models(cx: &App) -> Vec<String> {
    cx.global::<ReaderUi>()
        .live_models
        .get(&Provider::OnThisComputer)
        .cloned()
        .unwrap_or_default()
}

/// Whether the model menu is open, for render tests.
#[cfg(test)]
pub(crate) fn model_menu_open(cx: &App) -> bool {
    cx.try_global::<ReaderUi>().is_some_and(|ui| ui.model_open)
}

/// The shared probe state and how many models it found, for render tests.
#[cfg(test)]
pub(crate) fn local_probe_snapshot(cx: &App) -> (LocalProbe, usize) {
    match cx.try_global::<ReaderUi>() {
        Some(ui) => (
            ui.local_probe,
            ui.local_found.as_ref().map_or(0, |f| f.models.len()),
        ),
        None => (LocalProbe::Idle, 0),
    }
}

/// Drops the cached model lists that still name `stop`'s model: they were read before the
/// provider withdrew it, and the next look reads a fresh one.
pub(crate) fn forget_listed_model(cx: &mut App, prefs: &ReaderPrefs, stop: &delu_ai::Stop) {
    if !cx.has_global::<ReaderUi>() {
        return;
    }
    cx.global_mut::<ReaderUi>().live_models.retain(|p, list| {
        !(p.kind_in(prefs).as_ref() == Some(&stop.provider) && list.contains(&stop.model))
    });
}

/// Seeds one provider's model list for render tests, as its answer would.
#[cfg(test)]
pub(crate) fn seed_test_live_models(cx: &mut Context<Workspace>, p: Provider, models: &[&str]) {
    ensure_ui(cx);
    cx.global_mut::<ReaderUi>()
        .live_models
        .insert(p, models.iter().map(|m| (*m).to_owned()).collect());
}

/// Seeds one provider's check answer for render tests (the transport is a
/// failing stub under test, so the answer is planted, not awaited).
#[cfg(test)]
pub(crate) fn seed_test_key_check(cx: &mut App, p: Provider, check: KeyCheck) {
    if !cx.has_global::<ReaderUi>() {
        return;
    }
    let accepted = matches!(check, KeyCheck::Works(_));
    let works_model = match &check {
        KeyCheck::Works(m) => Some(m.clone()),
        _ => None,
    };
    let pending = {
        let ui = cx.global_mut::<ReaderUi>();
        // Take ownership of the generation so an in-flight check cannot overwrite.
        *ui.check_gens.entry(p).or_insert(0) += 1;
        if let Some(m) = &works_model {
            ui.live_models.insert(p, vec![m.clone()]);
        }
        ui.key_checks.insert(p, check);
        ui.pending_activate.remove(&p)
    };
    // Mirror the real completion: a Works answer lists the models and writes no model pick
    // (the pick is the person's, or the provider's default shown unpicked); an accepted key
    // comes into use when it was a deliberate connect, or when nothing connected was in use.
    if accepted && (pending || nothing_connected_in_use(cx, &crate::settings::prefs().reader)) {
        let prefs = crate::settings::prefs().reader;
        if prefs.provider != p {
            let prev_pending = cx.global::<ReaderUi>().pending_activate.clone();
            let mut next = crate::settings::prefs();
            next.reader.pick_provider(p);
            crate::settings::set_prefs_for_test(next);
            let ui = cx.global_mut::<ReaderUi>();
            ui.switch_gen += 1;
            ui.switch_undo = Some(SwitchUndo {
                generation: ui.switch_gen,
                prev_provider: prefs.provider,
                prev_model: prefs.model.clone(),
                prev_picks: prefs.model_picks.clone(),
                prev_consent_once: prefs.consent_once,
                prev_consent_declined: prefs.consent_declined,
                prev_consent_version: prefs.consent_version,
                prev_pending,
                toast_title: String::new().into(),
            });
            ui.focus_sentence = true;
        }
    }
}

/// The service name a release-profile test run uses: never the app's real keychain entry.
/// Debug-profile tests keep secrets in memory and never reach it.
#[cfg(test)]
pub(crate) fn test_secret_service() -> &'static str {
    static S: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| format!("delu-pad-test-app-{}", std::process::id()));
    S.as_str()
}

/// The legacy counterpart of [`test_secret_service`]: just as throwaway, so a
/// release-profile test run's migration never touches the real legacy entry either.
#[cfg(test)]
pub(crate) fn test_secret_legacy_service() -> &'static str {
    static S: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| format!("delu-pad-test-app-{}-legacy", std::process::id()));
    S.as_str()
}

/// Whether this build keeps secrets for the session only and never opens the system keychain.
///
/// Every debug build (the dev channel: the `dev` and `desktop-dev` profiles) is session-only.
/// A rebuild changes the ad-hoc code signature, so macOS re-prompts for keychain items an
/// earlier build created; opening the store probes the keychain, and Settings and the reader
/// then read each provider's entry (and any ChatGPT sign-in tokens) at startup. Zed avoids the
/// same prompts by giving its Dev channel a non-keychain credentials provider
/// (`ZED_DEVELOPMENT_USE_KEYCHAIN` opts back in; zed-industries/zed
/// `crates/zed_credentials_provider/src/zed_credentials_provider.rs`). Delupad stores no key
/// files, so the substitute is the web build's session-only [`MemorySecretStore`]. Release,
/// beta and `personal` builds keep the keychain. `cargo xtask guard no-keychain-dev` holds
/// every native open behind this gate.
#[cfg(not(target_family = "wasm"))]
pub(crate) const SESSION_ONLY_DEV: bool = cfg!(all(debug_assertions, not(feature = "personal")));

/// The environment switch that forces session-only secrets in any build profile.
///
/// Scripted runs (the UI harness, devtools scripts, perf probes) set
/// `DELU_IN_MEMORY_SECRETS=1` on the child process themselves: a run against a copied library
/// must never open the owner's real keychain, whatever profile the binary was built with, and
/// must never prompt for it. The switch can only turn the keychain off: unset, or any value but
/// `1`, keeps the profile's normal store. `cargo xtask guard no-keychain-dev` holds the runner
/// side of this contract.
#[cfg(not(target_family = "wasm"))]
pub(crate) const IN_MEMORY_SECRETS_ENV: &str = "DELU_IN_MEMORY_SECRETS";

#[cfg(not(target_family = "wasm"))]
fn env_forces_memory(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Whether the environment forces session-only secrets (see [`IN_MEMORY_SECRETS_ENV`]).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn secrets_forced_memory() -> bool {
    env_forces_memory(std::env::var(IN_MEMORY_SECRETS_ENV).ok().as_deref())
}

/// Whether this run keeps secrets in memory only: every debug build, or any build the
/// environment forced (see [`IN_MEMORY_SECRETS_ENV`]).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn session_only() -> bool {
    session_only_for(SESSION_ONLY_DEV, secrets_forced_memory())
}

/// [`session_only`] for a build channel (`dev`: [`SESSION_ONLY_DEV`]) and the environment switch.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn session_only_for(dev: bool, forced: bool) -> bool {
    dev || forced
}

/// Where the keys live: the OS keychain on desktop, memory for the session on the web and in
/// every debug build; the settings page says which.
///
/// This store is the one owner of key reads. Nothing opens or asks the OS keychain until a
/// request is about to use a key (or a key check or model list the person asked for), so the
/// system prompt appears at that action and never at start, in the tour, or while Settings
/// draws. Everything Settings and status show comes from the non-secret record in
/// [`ReaderPrefs`] ([`ReaderPrefs::key_saved`], [`ReaderPrefs::key_hint`],
/// [`ReaderPrefs::chatgpt_signin`]), and the one owner of that record is the [`KeyState`]
/// every `Secrets` carries: each read, save and removal that reaches the store tells it what
/// the store said, and the record follows (see `key_state`). This follows how Zed loads a
/// provider's key only when that provider authenticates and keeps it in memory for the
/// session (`crates/language_model/src/api_key.rs`), stricter in that nothing authenticates
/// ahead of an action.
#[derive(Clone)]
pub(crate) struct Secrets {
    store: Store,
    keys: KeyState,
}

/// The stores behind [`Secrets`].
#[derive(Clone)]
enum Store {
    /// Session only.
    Memory(MemorySecretStore),
    /// The OS keychain, opened on the first read and read once per name, then from memory
    /// (`Cached`).
    #[cfg(not(target_family = "wasm"))]
    Native(Cached<Keychain>),
}

/// Where a key is kept, as far as this session knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeptIn {
    /// The system keychain (or this tab's memory on the web, which says so itself).
    #[cfg_attr(
        target_family = "wasm",
        allow(dead_code, reason = "the web keeps keys in memory and says so")
    )]
    Keychain,
    /// Memory for this session only.
    Session,
    /// Not known yet: a desktop Linux session may have no Secret Service, and only opening
    /// the keychain finds out. The text must not promise a keychain until it is known.
    Unknown,
}

/// Why the keychain could not be opened.
#[cfg(not(target_family = "wasm"))]
pub(crate) enum OpenFailure {
    /// There is no keychain service on this system (no Secret Service on a desktop Linux
    /// session): keys live in memory for the session, and that is said.
    NoService,
    /// The keychain exists but did not open (a locked keychain whose unlock was cancelled,
    /// a refused prompt). Nothing is remembered: the next read opens it again.
    Unreachable(String),
}

#[cfg(not(target_family = "wasm"))]
type OpenKeychain = Box<
    dyn Fn() -> Result<std::sync::Arc<dyn SecretStore + Send + Sync>, OpenFailure> + Send + Sync,
>;

/// The OS keychain behind [`Secrets`]'s native store, opened on its first use and not before.
/// An open that finds no keychain service falls back to memory and says so. While that fallback
/// holds nothing, each use asks the system again, so a keyring that starts later is picked up;
/// once a key is in memory it stays there until quit, because switching stores would lose it.
/// Any other failure is not remembered, so asking again opens again.
///
/// The question is whether a Secret Service answers on the session bus, never which desktop
/// runs: Zed asks the same way, per call (`oo7::Keyring::new()` in
/// `gpui_platform_linux/src/linux/platform.rs`), where Electron apps such as VS Code pick a
/// store by the desktop's name and can miss a keyring that is running.
#[cfg(not(target_family = "wasm"))]
pub(crate) struct Keychain {
    open: OpenKeychain,
    opened: std::sync::Mutex<Option<Opened>>,
    /// This platform may have no keychain service ([`keychain_may_be_absent`]).
    may_be_absent: bool,
    /// What the last open found ([`UNASKED`], [`KEYCHAIN`] or [`MEMORY`]), readable without
    /// waiting for an open in progress.
    found: std::sync::atomic::AtomicU8,
    /// A key is held in the memory fallback.
    holding: std::sync::atomic::AtomicBool,
    /// The fall back to memory happened and the key state has not been told yet.
    fell_back: std::sync::atomic::AtomicBool,
    /// A keychain answered after the fall back and the key state has not been told yet.
    came_back: std::sync::atomic::AtomicBool,
    /// Only for the sync and git store (the AI keys are remembered by [`Cached`] and their
    /// refusals held by [`KeyState`]).
    sync: Option<SyncMemory>,
}

/// What the sync and git store remembers: the one owner of what was read and of "the key
/// store refused or was cancelled".
///
/// A read value is held until the app quits or [`Keychain::forget`], so each entry is asked
/// for once: macOS's plain "Allow" is good for one read, and a sync round reads four. An
/// entry that is not there is not remembered: asking for it prompts nobody, and another
/// build of the app may write it.
///
/// Once the store has refused, the system is not asked again until the person presses
/// something ([`Keychain::ask_again`]): a prompt that is cancelled must stay cancelled,
/// whatever runs by itself (focus, leaving, a timer, quitting, news from the server).
#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct SyncMemory {
    /// By name. [`SecretValue`] wipes each one as it is dropped.
    read: std::sync::Mutex<std::collections::HashMap<String, SecretValue>>,
    /// One question at a time: a second caller waits for the first answer instead of
    /// putting a second prompt behind the first.
    asking: std::sync::Mutex<()>,
    /// Why the store last refused, until the person asks again.
    why: std::sync::Mutex<Option<String>>,
}

#[cfg(not(target_family = "wasm"))]
impl SyncMemory {
    fn read(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, SecretValue>> {
        self.read
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn held(&self, key: &str) -> Option<SecretValue> {
        self.read().get(key).cloned()
    }

    fn hold(&self, key: &str, value: SecretValue) {
        self.read().insert(key.to_owned(), value);
    }

    fn drop_held(&self, key: &str) {
        self.read().remove(key);
    }
}

/// [`Keychain::found`]: nothing has asked yet.
#[cfg(not(target_family = "wasm"))]
const UNASKED: u8 = 0;
/// [`Keychain::found`]: there is a keychain.
#[cfg(not(target_family = "wasm"))]
const KEYCHAIN: u8 = 1;
/// [`Keychain::found`]: there is none, and keys are in memory.
#[cfg(not(target_family = "wasm"))]
const MEMORY: u8 = 2;

#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
struct Opened {
    store: std::sync::Arc<dyn SecretStore + Send + Sync>,
    session_only: bool,
}

#[cfg(not(target_family = "wasm"))]
impl Keychain {
    fn new(open: OpenKeychain, may_be_absent: bool) -> Self {
        Self {
            open,
            opened: std::sync::Mutex::new(None),
            may_be_absent,
            found: std::sync::atomic::AtomicU8::new(UNASKED),
            holding: std::sync::atomic::AtomicBool::new(false),
            fell_back: std::sync::atomic::AtomicBool::new(false),
            came_back: std::sync::atomic::AtomicBool::new(false),
            sync: None,
        }
    }

    /// The keychain holding the sync and git secrets, under `service` (entries left under
    /// `legacy` move on first read), which remembers (see [`SyncMemory`]).
    pub(crate) fn for_sync(service: &'static str, legacy: &'static str) -> Self {
        Self::new(system_keychain(service, legacy), keychain_may_be_absent()).remembering()
    }

    fn remembering(mut self) -> Self {
        self.sync = Some(SyncMemory::default());
        self
    }

    /// Drops every value read, so the next use reads the system again: sync was turned off,
    /// this device was removed, or Delupad's data was.
    pub(crate) fn forget(&self) {
        if let Some(sync) = &self.sync {
            sync.read().clear();
        }
    }

    /// A refusing or counting `store` as the sync keychain, for the tests of what a
    /// refusal stops.
    #[cfg(test)]
    pub(crate) fn for_sync_over(store: std::sync::Arc<dyn SecretStore + Send + Sync>) -> Self {
        Self::new(Box::new(move || Ok(store.clone())), false).remembering()
    }

    /// A desktop with no keyring service, for the tests of what is said there.
    #[cfg(test)]
    pub(crate) fn without_a_service() -> Self {
        Self::new(Box::new(|| Err(OpenFailure::NoService)), true).remembering()
    }

    /// The person pressed something that needs a secret: the system may be asked again.
    pub(crate) fn ask_again(&self) {
        if let Some(sync) = &self.sync {
            *sync
                .why
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
    }

    /// Runs `call` on the opened store unless a refusal is held, and holds one it answers
    /// with. The system's stores answer on the first poll.
    fn unless_refused<T>(
        &self,
        sync: &SyncMemory,
        saving: bool,
        call: impl FnOnce(&(dyn SecretStore + Send + Sync)) -> Option<Result<T, delu_ports::PortError>>,
    ) -> Result<T, delu_ports::PortError> {
        use std::sync::PoisonError;
        let _asking = sync.asking.lock().unwrap_or_else(PoisonError::into_inner);
        let held = || sync.why.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(why) = held().clone() {
            return Err(delu_ports::PortError::Locked(why));
        }
        let got = self.opened(saving).and_then(|opened| {
            call(opened.store.as_ref())
                .unwrap_or_else(|| Err(delu_ports::PortError::Io("keychain: no answer".into())))
        });
        if let Err(delu_ports::PortError::Locked(why)) = &got {
            *held() = Some(why.clone());
        }
        got
    }

    /// Opens the keychain if nothing has, reading no secret. One that does not answer is
    /// asked again at the next use.
    pub(crate) fn look(&self) {
        drop(self.opened(false));
    }

    /// The store to use, `saving` a key into it or not. One caller opens at a time, so a
    /// second reader waits for the first one's answer instead of asking the system again.
    fn opened(&self, saving: bool) -> Result<Opened, delu_ports::PortError> {
        use std::sync::atomic::Ordering::SeqCst;
        let mut slot = self
            .opened
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let settled = slot
            .as_ref()
            .filter(|o| !o.session_only || self.holding.load(SeqCst));
        let opened = match settled {
            Some(o) => o.clone(),
            None => match (self.open)() {
                Ok(store) => {
                    if slot.is_some() {
                        self.came_back.store(true, SeqCst);
                    }
                    self.found.store(KEYCHAIN, SeqCst);
                    Opened {
                        store,
                        session_only: false,
                    }
                }
                Err(OpenFailure::NoService) => slot.clone().unwrap_or_else(|| {
                    self.fell_back.store(true, SeqCst);
                    self.found.store(MEMORY, SeqCst);
                    Opened {
                        store: std::sync::Arc::new(MemorySecretStore::new()),
                        session_only: true,
                    }
                }),
                // There is a keychain and it did not answer (locked). Not remembered: the
                // next read opens again.
                Err(OpenFailure::Unreachable(why)) => {
                    if slot.take().is_some() {
                        self.came_back.store(true, SeqCst);
                    }
                    self.found.store(KEYCHAIN, SeqCst);
                    return Err(delu_ports::PortError::Locked(why));
                }
            },
        };
        if saving && opened.session_only {
            self.holding.store(true, SeqCst);
        }
        *slot = Some(opened.clone());
        Ok(opened)
    }

    /// Where keys are kept, as far as is known. Never waits for an open in progress.
    pub(crate) fn kept_in(&self) -> KeptIn {
        match self.found.load(std::sync::atomic::Ordering::SeqCst) {
            MEMORY => KeptIn::Session,
            UNASKED if self.may_be_absent => KeptIn::Unknown,
            _ => KeptIn::Keychain,
        }
    }

    /// Whether asking the system could change the answer: not asked yet, or no keychain and
    /// nothing held in memory. Only where a keychain can be absent at all.
    pub(crate) fn unsettled(&self) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        self.may_be_absent
            && match self.found.load(SeqCst) {
                UNASKED => true,
                MEMORY => !self.holding.load(SeqCst),
                _ => false,
            }
    }
}

#[cfg(not(target_family = "wasm"))]
impl SecretStore for Keychain {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<Option<SecretValue>, delu_ports::PortError>> {
        Box::pin(async move {
            let Some(sync) = &self.sync else {
                return self.opened(false)?.store.get(key).await;
            };
            // Without waiting for a question another read has on screen.
            if let Some(value) = sync.held(key) {
                return Ok(Some(value));
            }
            self.unless_refused(sync, false, |store| {
                // A caller that waited behind the first takes its answer.
                if let Some(value) = sync.held(key) {
                    return Some(Ok(Some(value)));
                }
                let got = crate::delu_reader::bridge::drive(store.get(key));
                if let Some(Ok(Some(value))) = &got {
                    sync.hold(key, value.clone());
                }
                got
            })
        })
    }
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        Box::pin(async move {
            let Some(sync) = &self.sync else {
                return self.opened(true)?.store.set(key, value).await;
            };
            let done = self.unless_refused(sync, true, |store| {
                let done = crate::delu_reader::bridge::drive(store.set(key, value.clone()));
                if let Some(Ok(())) = &done {
                    sync.hold(key, value);
                }
                done
            });
            // What the store holds now is not known: the next read asks it.
            if done.is_err() {
                sync.drop_held(key);
            }
            done
        })
    }
    fn delete<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        Box::pin(async move {
            let Some(sync) = &self.sync else {
                return self.opened(false)?.store.delete(key).await;
            };
            let done = self.unless_refused(sync, false, |store| {
                // Under the same lock as a read, which would hold the value again.
                sync.drop_held(key);
                crate::delu_reader::bridge::drive(store.delete(key))
            });
            // A delete that did not happen was still meant: nothing keeps the value.
            sync.drop_held(key);
            done
        })
    }
}

/// Remembered answers of a secret store, by name.
type Seen = std::collections::HashMap<String, Option<SecretValue>>;

/// A secret store whose answers are remembered. Reading the OS keychain can block or prompt, and
/// the reader asks for its key on every wake and Settings on every draw (A09-01, X04-08): each
/// name is read from the store once, then from memory. A write or delete through this store
/// updates what is remembered; the app is the only writer of its own keychain entries.
#[cfg_attr(
    target_family = "wasm",
    allow(
        dead_code,
        reason = "the web build keeps keys in memory and has no keychain to cache"
    )
)]
pub(crate) struct Cached<S> {
    inner: std::sync::Arc<S>,
    seen: std::sync::Arc<std::sync::Mutex<Seen>>,
}

#[cfg_attr(
    target_family = "wasm",
    allow(
        dead_code,
        reason = "the web build keeps keys in memory and has no keychain to cache"
    )
)]
impl<S> Clone for Cached<S> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            seen: self.seen.clone(),
        }
    }
}

#[cfg_attr(
    target_family = "wasm",
    allow(
        dead_code,
        reason = "the web build keeps keys in memory and has no keychain to cache"
    )
)]
impl<S> Cached<S> {
    pub(crate) fn new(inner: S) -> Self {
        Self {
            inner: std::sync::Arc::new(inner),
            seen: std::sync::Arc::default(),
        }
    }

    /// The store underneath.
    pub(crate) fn inner(&self) -> &S {
        &self.inner
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Forgets every answer: the store underneath changed.
    fn forget(&self) {
        self.seen().clear();
    }
}

impl<S: SecretStore + Send + Sync> SecretStore for Cached<S> {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<Option<SecretValue>, delu_ports::PortError>> {
        let known = self.seen().get(key).cloned();
        Box::pin(async move {
            if let Some(v) = known {
                return Ok(v);
            }
            let got = self.inner.get(key).await;
            if let Ok(v) = &got {
                self.seen().insert(key.to_owned(), v.clone());
            }
            got
        })
    }
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        Box::pin(async move {
            let done = self.inner.set(key, value.clone()).await;
            match &done {
                Ok(()) => self.seen().insert(key.to_owned(), Some(value)),
                // Unknown now: the next read asks the store again.
                Err(_) => self.seen().remove(key),
            };
            done
        })
    }
    fn delete<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        Box::pin(async move {
            let done = self.inner.delete(key).await;
            match &done {
                Ok(()) => self.seen().insert(key.to_owned(), None),
                Err(_) => self.seen().remove(key),
            };
            done
        })
    }
}

impl Secrets {
    /// The store for this platform, unopened: a native build gets the OS keychain, which opens
    /// on its first read (see [`Keychain`]); a debug build, the web and a run with
    /// `DELU_IN_MEMORY_SECRETS=1` keep keys in memory for the session (see
    /// [`SESSION_ONLY_DEV`]). Opening a `Secrets` touches nothing.
    pub(crate) fn open() -> Self {
        #[cfg(not(target_family = "wasm"))]
        if !session_only() {
            #[cfg(test)]
            let (service, legacy) = (test_secret_service(), test_secret_legacy_service());
            #[cfg(not(test))]
            let (service, legacy) = (
                delu_native::AI_KEYS_SERVICE,
                delu_native::AI_KEYS_LEGACY_SERVICE,
            );
            return Self::native(system_keychain(service, legacy), keychain_may_be_absent());
        }
        Self::memory()
    }

    /// A session-only store.
    pub(crate) fn memory() -> Self {
        Self {
            store: Store::Memory(MemorySecretStore::new()),
            keys: KeyState::default(),
        }
    }

    /// The native store over `open`, unopened.
    #[cfg(not(target_family = "wasm"))]
    fn native(open: OpenKeychain, may_be_absent: bool) -> Self {
        Self {
            store: Store::Native(Cached::new(Keychain::new(open, may_be_absent))),
            keys: KeyState::default(),
        }
    }

    /// What this app knows about its saved keys: the one owner of the record.
    pub(crate) fn keys(&self) -> &KeyState {
        &self.keys
    }

    /// A native store whose keychain is `store`, opened on the first read: the tests of the
    /// rule that only a request reads a key, and of a store that refuses.
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(crate) fn over(store: std::sync::Arc<dyn SecretStore + Send + Sync>) -> Self {
        Self::native(Box::new(move || Ok(store.clone())), false)
    }

    /// A native store whose open is `open`, as on a desktop Linux session, for the tests of an
    /// open that fails.
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(crate) fn opening(
        open: impl Fn() -> Result<std::sync::Arc<dyn SecretStore + Send + Sync>, OpenFailure>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self::native(Box::new(open), true)
    }

    /// A store that counts how often the key store underneath is read, for tests of the rule
    /// that only a request reads a key. `saved` is seeded under the store, so the first read
    /// of a name reaches it and later reads are the session cache's.
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(crate) fn counting(
        saved: &[(&str, &str)],
    ) -> (Self, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let inner = std::sync::Arc::new(CountingStore {
            inner: MemorySecretStore::new(),
            reads: reads.clone(),
        });
        for (name, value) in saved {
            let _ =
                crate::delu_reader::bridge::drive(inner.inner.set(name, SecretValue::new(*value)));
        }
        (Self::over(inner), reads)
    }

    /// Whether secrets live in memory for this session only, never in the system keychain.
    #[cfg(test)]
    pub(crate) fn is_session_only(&self) -> bool {
        self.kept_in() == KeptIn::Session
    }

    /// Where a key is kept, as far as is known now (see [`KeptIn`]).
    pub(crate) fn kept_in(&self) -> KeptIn {
        match &self.store {
            Store::Memory(_) => KeptIn::Session,
            #[cfg(not(target_family = "wasm"))]
            Store::Native(s) => s.inner().kept_in(),
        }
    }

    /// Whether looking for a keyring could change where keys are kept (desktop Linux only).
    pub(crate) fn keyring_unsettled(&self) -> bool {
        match &self.store {
            Store::Memory(_) => false,
            #[cfg(not(target_family = "wasm"))]
            Store::Native(s) => s.inner().unsettled(),
        }
    }

    /// Asks the system for its keychain, reading no secret and asking for no unlock. It talks
    /// to the session bus, so it runs off the UI thread.
    pub(crate) fn look_for_keyring(&self) {
        #[cfg(not(target_family = "wasm"))]
        if let Store::Native(s) = &self.store {
            // A keychain that did not answer is asked again at the next use.
            drop(s.inner().opened(false));
            self.catch_up();
        }
    }

    /// Tells the key state if the keychain just turned out not to exist, or to exist after all.
    fn catch_up(&self) {
        #[cfg(not(target_family = "wasm"))]
        if let Store::Native(s) = &self.store {
            use std::sync::atomic::Ordering::SeqCst;
            if s.inner().fell_back.swap(false, SeqCst) {
                self.keys.learned_session_only();
            }
            if s.inner().came_back.swap(false, SeqCst) {
                s.forget();
                self.keys.learned_keychain();
            }
        }
    }
}

/// How the system keychain is opened for one pair of service names.
#[cfg(not(target_family = "wasm"))]
fn system_keychain(service: &'static str, legacy: &'static str) -> OpenKeychain {
    Box::new(move || {
        delu_native::NativeSecretStore::open_migrating(service, legacy, None)
            .map(|s| std::sync::Arc::new(s) as std::sync::Arc<dyn SecretStore + Send + Sync>)
            .map_err(|e| {
                // Only a desktop Linux session without a Secret Service has no keychain to
                // ask. Anywhere else a failed open is a keychain that did not answer, and is
                // asked again.
                if e.is_no_keychain_service() && keychain_may_be_absent() {
                    OpenFailure::NoService
                } else {
                    OpenFailure::Unreachable(e.to_string())
                }
            })
    })
}

/// Whether this platform may have no keychain service to talk to: a desktop Linux session
/// without a Secret Service. Every other platform's keychain is always there.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn keychain_may_be_absent() -> bool {
    cfg!(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))
}

/// A memory store that counts its reads (see [`Secrets::counting`]).
#[cfg(all(test, not(target_family = "wasm")))]
struct CountingStore {
    inner: MemorySecretStore,
    reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[cfg(all(test, not(target_family = "wasm")))]
impl SecretStore for CountingStore {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<Option<SecretValue>, delu_ports::PortError>> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.get(key)
    }
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        self.inner.set(key, value)
    }
    fn delete<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        self.inner.delete(key)
    }
}

impl SecretStore for Secrets {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<Option<SecretValue>, delu_ports::PortError>> {
        let read = match &self.store {
            Store::Memory(s) => s.get(key),
            #[cfg(not(target_family = "wasm"))]
            Store::Native(s) => s.get(key),
        };
        Box::pin(async move {
            let got = read.await;
            self.catch_up();
            self.keys.learned_get(key, &got);
            got
        })
    }
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        let written = value.clone();
        let write = match &self.store {
            Store::Memory(s) => s.set(key, value),
            #[cfg(not(target_family = "wasm"))]
            Store::Native(s) => s.set(key, value),
        };
        Box::pin(async move {
            let done = write.await;
            self.catch_up();
            self.keys.learned_set(key, &written, &done);
            done
        })
    }
    fn delete<'a>(
        &'a self,
        key: &'a str,
    ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
        let removal = match &self.store {
            Store::Memory(s) => s.delete(key),
            #[cfg(not(target_family = "wasm"))]
            Store::Native(s) => s.delete(key),
        };
        Box::pin(async move {
            let done = removal.await;
            self.catch_up();
            self.keys.learned_delete(key, &done);
            done
        })
    }
}

struct SharedSecrets(Secrets);
impl Global for SharedSecrets {}

/// The one secret store of the app, opened on first use.
pub(crate) fn secrets(cx: &mut App) -> Secrets {
    if !cx.has_global::<SharedSecrets>() {
        cx.set_global(SharedSecrets(Secrets::open()));
    }
    cx.global::<SharedSecrets>().0.clone()
}

/// The key a personal build (`personal`) baked in at compiler time, for the current provider. It
/// is used only where the app's own store has none, and Settings never shows, edits or removes
/// it. The app reads no other built-in key in any build: the developer keychain reader in
/// `delu-native` serves the dev proxy and the live test crates only, never this app.
///
/// The personal key is the masked byte array `build.rs` wrote into `personal_key.rs` from
/// `DELU_PERSONAL_KEY_FILE`, decoded on first use; it matches delu-llm's credential id, so any
/// API-key provider can be baked.
#[cfg(all(feature = "personal", not(target_family = "wasm")))]
pub(crate) mod builtin {
    use super::Provider;
    use crate::personal_key;

    /// What Settings shows in place of a key, for the source that actually has one.
    pub(crate) fn label(p: Provider) -> &'static str {
        if personal(p) {
            return "Built into this personal build";
        }
        ""
    }

    /// Whether the baked key belongs to this provider.
    fn personal(p: Provider) -> bool {
        let belongs = |q: Provider| {
            q.kind()
                .is_some_and(|k| delu_llm::credential_id(&k) == personal_key::PROVIDER_ID)
        };
        belongs(p)
    }

    /// Whether a built-in key exists for `p`. Reading a personal key costs nothing.
    pub(crate) fn present(p: Provider) -> bool {
        personal(p)
    }

    /// The built-in key for `p`, for building a client. Never shown in the UI.
    pub(crate) fn key(p: Provider) -> Option<delu_ports::SecretValue> {
        personal(p).then(|| delu_ports::SecretValue::new(personal_key::key()))
    }
}

/// No built-in key in this build.
#[cfg(not(all(feature = "personal", not(target_family = "wasm"))))]
pub(crate) mod builtin {
    use super::Provider;

    pub(crate) fn label(_: Provider) -> &'static str {
        ""
    }
    pub(crate) fn present(_: Provider) -> bool {
        false
    }
    pub(crate) fn key(_: Provider) -> Option<delu_ports::SecretValue> {
        None
    }
}

/// The key to run `p` with: the app's own store first, then a key the build provides (a personal
/// build's baked key).
///
/// `Err` is a store that did not answer (the person refused the system prompt): the one
/// answer every action of a person's (key test, model list, "Use this address") reads, so each
/// can say "couldn't open your saved key" instead of doing nothing. `Ok(None)` is no key.
pub(crate) fn try_resolve_key<S: SecretStore>(
    secrets: &S,
    p: Provider,
) -> Result<Option<SecretValue>, KeyUnreachable> {
    Ok(read_key(secrets, p)?.or_else(|| builtin::key(p)))
}

/// [`try_resolve_key`] as an `Option`, for the tests of the store.
#[cfg(test)]
pub(crate) fn resolve_key<S: SecretStore>(secrets: &S, p: Provider) -> Option<SecretValue> {
    try_resolve_key(secrets, p).ok().flatten()
}

/// The note on a "via dev proxy" entry (only that build lists one).
#[cfg(feature = "dev-proxy")]
fn proxy_note() -> String {
    format!(
        "Development only. Run the dev proxy on port {} after adding the key to the dev keychain. The proxy adds the key; this page never holds it.",
        crate::delu_reader::provider::PROXY_PORT
    )
}

#[cfg(not(feature = "dev-proxy"))]
fn proxy_note() -> String {
    String::new()
}

/// The provider the reader may run on: the saved one when this build lists it, else no provider. A
/// dev-only choice (a dev proxy entry) saved by a dev build and read by a release build must not
/// send note text anywhere (X05-03).
pub(crate) fn effective_provider(prefs: &ReaderPrefs) -> Provider {
    let p = prefs.provider;
    let dev_listed = !p.is_dev_proxy() || Provider::listed(dev_options(prefs)).any(|q| q == p);
    effective_from(p, p.available(), dev_listed)
}

/// The provider whose detail the Settings page shows: the row being looked
/// at when there is one, else the effective (active) provider. Looking is
/// not using: the active provider changes only on connect or on choosing a
/// connected row.
pub(crate) fn viewed_provider(cx: &App, prefs: &ReaderPrefs) -> Provider {
    if cx.has_global::<ReaderUi>()
        && let Some(v) = cx.global::<ReaderUi>().viewed
        && v != Provider::NotConnected
    {
        return v;
    }
    effective_provider(prefs)
}

/// THE answer to "is AI set up, and which provider is in use": the heading, the rows, the
/// press, the decision gate, the Graph, Getting started and the top bar all ask this and nothing
/// else. The record alone speaks (a key's hint, a sign-in): it never reads the key store, so it is
/// the same at start, in Settings and at a press. `key_state::at_load` puts the lone provider that
/// is set up in use when the file names none, so a saved key with nothing in use does not outlive a
/// load.
///
/// The provider in use, if one is connected: the effective provider when
/// it can send (a saved key, a sign-in, a built-in key, a dev proxy) or is
/// the local row. A saved remote choice with nothing behind it (its key
/// was removed, or never added) is in use in name only: nothing is in
/// use, and Delu never picks another provider by itself.
pub(crate) fn in_use_provider(prefs: &ReaderPrefs) -> Option<Provider> {
    let p = effective_provider(prefs);
    match p {
        Provider::NotConnected => None,
        p if p.is_local() => Some(p),
        p if provider_ready(prefs, p) => Some(p),
        _ => None,
    }
}

/// What the sentence calls the in-use provider: the company for a cloud
/// row, the server's own name for a local one ("Ollama", "LM Studio", or
/// "your own server" for another address). A custom address is only ever
/// used when it is this computer's by construction and resolution, and
/// is never called "On this computer" in the sentence.
#[must_use]
pub(crate) fn sentence_provider_name(
    p: Provider,
    prefs: &ReaderPrefs,
    found: Option<&delu_llm::DiscoveredLocalServer>,
) -> String {
    if let Some(real) = p.proxy_for() {
        return real.name().to_owned();
    }
    if p == Provider::OnThisComputer || p.is_local() {
        return match p.kind_in(prefs) {
            Some(delu_ai::ProviderKind::Ollama) => "Ollama".to_owned(),
            Some(delu_ai::ProviderKind::LmStudio) => "LM Studio".to_owned(),
            // A well-known loopback root saved as a custom address is the
            // app it names, not "your own server".
            Some(delu_ai::ProviderKind::OpenAiCompatible { base_url }) => {
                match known_kind_for_root(base_url.as_str()) {
                    Some(LocalKind::Ollama) => "Ollama".to_owned(),
                    Some(LocalKind::LmStudio) => "LM Studio".to_owned(),
                    _ => prefs
                        .local_app
                        .map_or("your own server", LocalApp::name)
                        .to_owned(),
                }
            }
            _ => match found {
                Some(f) => f.kind.app_name().unwrap_or("your own server").to_owned(),
                None => match prefs.local_kind {
                    LocalKind::Ollama => "Ollama".to_owned(),
                    LocalKind::LmStudio => "LM Studio".to_owned(),
                    LocalKind::Custom => "your own server".to_owned(),
                },
            },
        };
    }
    p.name().to_owned()
}

/// The whole sentence for the header hint and a switch's announcement:
/// "Delu uses Anthropic with Claude Sonnet 5.5" for the provider in use,
/// `None` when nothing is in use.
pub(crate) fn in_use_sentence(cx: &mut App, prefs: &ReaderPrefs) -> Option<String> {
    let p = in_use_provider(prefs)?;
    let found = local_found_for(cx, p);
    let name = sentence_provider_name(p, prefs, found.as_ref());
    let (model, missing) = shown_model(cx, prefs, p);
    let label = p.label_for(&model);
    Some(if label.is_empty() {
        format!("Delu uses {name}")
    } else if model_withdrawn(cx, prefs, p, &model) {
        format!("Delu uses {name} with {label} \u{b7} {NO_LONGER_OFFERED}")
    } else if missing {
        format!("Delu uses {name} with {label} \u{b7} not found")
    } else {
        format!("Delu uses {name} with {label}")
    })
}

/// What is wrong with the provider in use, if anything: the line under
/// the sentence and the worried mark both read this one state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StatusState {
    /// Connected and answering (or not checked yet).
    #[default]
    Fine,
    /// The provider refused the in-use key.
    Refused,
    /// The in-use local server did not answer.
    NotRunning,
    /// The in-use remembered model is no longer offered.
    Missing,
    /// The key check never reached the provider.
    Offline,
}

/// [`StatusState`] for the provider in use (`None` in use is always Fine:
/// the page shows the heading and no line then).
#[must_use]
pub(crate) fn status_state(cx: &App, prefs: &ReaderPrefs, in_use: Option<Provider>) -> StatusState {
    let Some(u) = in_use else {
        return StatusState::Fine;
    };
    if !cx.has_global::<ReaderUi>() {
        return StatusState::Fine;
    }
    let ui = cx.global::<ReaderUi>();
    if u.is_local() {
        if u.saved_custom_refused(prefs) {
            return StatusState::NotRunning;
        }
        if ui.local_found.is_none()
            && matches!(ui.local_probe, LocalProbe::NotFound | LocalProbe::Listed)
        {
            return StatusState::NotRunning;
        }
        let saved = prefs.remembered_model(u).to_owned();
        let live = ui.live_models.get(&u).cloned();
        if pick_missing(u, &saved, live.as_deref()) {
            return StatusState::Missing;
        }
        return StatusState::Fine;
    }
    match key_check_of(ui, prefs, u).as_ref() {
        Some(KeyCheck::Refused) => StatusState::Refused,
        Some(KeyCheck::NoNetwork) => StatusState::Offline,
        _ => {
            let live = ui.live_models.get(&u).cloned();
            let saved = prefs.remembered_model(u).to_owned();
            if pick_missing(u, &saved, live.as_deref()) {
                StatusState::Missing
            } else {
                StatusState::Fine
            }
        }
    }
}

/// The last probe's found server, for sentence naming.
pub(crate) fn local_found_for(cx: &App, p: Provider) -> Option<delu_llm::DiscoveredLocalServer> {
    if p != Provider::OnThisComputer || !cx.has_global::<ReaderUi>() {
        return None;
    }
    cx.global::<ReaderUi>().local_found.clone()
}

/// The model a probe answer saves: the server's first, only when nothing is
/// saved at all and the local row is the active provider (the same guard as
/// the kind save). A saved pick is never overwritten by a probe.
fn probe_model_save(saved: &str, ids: &[String], active_local: bool) -> Option<String> {
    if !active_local || !saved.is_empty() || ids.is_empty() {
        return None;
    }
    ids.first().cloned()
}

/// How every refusal of a missing saved model ends (see [`names_missing_model`]).
const CHOOSE_A_MODEL: &str = "Choose a model in Settings \u{203a} Delu AI.";

/// Whether the refusal `why` names a saved model its provider lacks ([`missing_pick_line`]):
/// an AI is connected there, so the line is what to say, not how to connect one.
pub(crate) fn names_missing_model(why: &str) -> bool {
    why.ends_with(CHOOSE_A_MODEL)
}

/// The refusal sentence for a saved local pick missing from the server's
/// answered list: kept as the pick, shown as not found, named here.
pub(crate) fn missing_saved_model(saved: &str, live: Option<&[String]>) -> Option<String> {
    let live = live?;
    if saved.is_empty() || live.iter().any(|m| m == saved) {
        return None;
    }
    Some(say::model_gone_here_choose(saved))
}

/// Whether `saved` (a provider's remembered pick) is missing from what the
/// provider last answered: a live list exists, is non-empty, and does not
/// contain it — and no curated or catalogue entry knows it either. Local
/// rows use [`missing_saved_model`]'s rule. The OpenCode rows keep their
/// own not-available flow and never read as a plain missing pick here.
#[must_use]
pub(crate) fn pick_missing(p: Provider, saved: &str, live: Option<&[String]>) -> bool {
    if saved.is_empty() {
        return false;
    }
    if p.is_local() {
        return missing_saved_model(saved, live).is_some();
    }
    if matches!(p, Provider::OpenCode | Provider::OpenCodeGo) {
        return false;
    }
    let Some(live) = live.filter(|l| !l.is_empty()) else {
        return false;
    };
    if live.iter().any(|m| m == saved) || p.models().contains(&saved) {
        return false;
    }
    let kind = p.kind().or_else(|| p.proxy_for().and_then(|q| q.kind()));
    match kind {
        Some(kind) => !delu_ai::bundled_catalogue(&kind)
            .iter()
            .any(|m| m.id == saved),
        None => true,
    }
}

/// The refusal sentence for a missing pick under any provider: kept as the
/// pick, shown as not found, named here. `None` when the pick is not
/// missing (see [`pick_missing`]).
pub(crate) fn missing_pick_line(
    p: Provider,
    saved: &str,
    live: Option<&[String]>,
) -> Option<String> {
    if p.is_local() {
        return missing_saved_model(saved, live);
    }
    pick_missing(p, saved, live).then(|| {
        format!(
            "{saved} is no longer offered by {}. {CHOOSE_A_MODEL}",
            p.name()
        )
    })
}

/// Said of a model its provider has withdrawn, wherever that model is named.
const NO_LONGER_OFFERED: &str = "No longer offered";

/// Whether `p`'s provider said it no longer offers `model`: a model-gone stop
/// still holds and the provider's list has not named the model since (a model
/// offered again loses the mark).
pub(crate) fn model_withdrawn(cx: &App, prefs: &ReaderPrefs, p: Provider, model: &str) -> bool {
    let Some(kind) = p
        .kind_in(prefs)
        .or_else(|| p.proxy_for().and_then(Provider::kind))
    else {
        return false;
    };
    if live_models_for(cx, p).is_some_and(|l| l.iter().any(|m| m == model)) {
        return false;
    }
    let now = crate::delu_reader::clock::now_ms();
    prefs.stops.iter().any(|s| {
        s.reason == delu_ai::StopReason::ModelGone
            && s.provider == kind
            && s.model == model
            && now < s.end_from(now)
    })
}

/// The one model name the sentence, the row, the Model box and the toast show, and the model
/// the run really sends: both come out of [`resolve_model`], the same answer
/// [`reader_choice`] hands the run (a missing saved pick stays, flagged, and the run refuses it
/// at client build, so nothing is sent under a gone model). Returns (model id, missing).
#[must_use]
pub(crate) fn shown_model(cx: &App, prefs: &ReaderPrefs, p: Provider) -> (String, bool) {
    let saved = prefs.remembered_model(p).to_owned();
    let live = live_models_for(cx, p);
    let alpha_go = alpha_go_form(prefs, p);
    if !alpha_go && pick_missing(p, &saved, live.as_deref()) {
        return (saved, true);
    }
    let list = p.effective_models(live.as_deref(), &saved);
    (resolve_model(p, &saved, &list, alpha_go).shown, false)
}

/// connected. Nothing downstream then renders its detail, probes for it, or
/// writes the saved choice back.
fn effective_from(p: Provider, available: bool, dev_listed: bool) -> Provider {
    if !available || (p.is_dev_proxy() && !dev_listed) {
        Provider::NotConnected
    } else {
        p
    }
}

/// True when `p` will run on the built-in key: the build provides one and the author's own store
/// has none (the order `resolve_key` uses), or the dev proxy holds the keychain key for the page.
/// It decides which credential a request reads (never which model runs).
fn uses_builtin_key(prefs: &ReaderPrefs, p: Provider) -> bool {
    #[cfg(feature = "dev-proxy")]
    if p == Provider::ProxyOpenCodeGo {
        return true;
    }
    !prefs.key_saved(p) && builtin::present(p)
}

/// The transport the key check rides: the model list's no-user-content egress.
/// Tests never make a live call: their check fails as no-network at once (the
/// classification is covered where the transport is a stub, in delu-llm).
#[cfg(not(test))]
fn key_check_http() -> crate::delu_egress::HttpArc {
    crate::delu_egress::models_http()
}

/// Whether the browser reports a connection, on the web. A web transport
/// failure while offline reads "No internet"; the same failure while online
/// is opaque (it may be a refusal the browser would not show), so the check
/// stays Unchecked. Native has no such ambiguity and always reads online.
fn browser_online() -> bool {
    #[cfg(target_family = "wasm")]
    {
        web_sys::window().is_some_and(|w| w.navigator().on_line())
    }
    #[cfg(not(target_family = "wasm"))]
    {
        true
    }
}

/// Test double for [`key_check_http`]: every send fails as an I/O error, which
/// the check classifies as no-network.
#[cfg(test)]
struct FailingHttp;

#[cfg(test)]
impl delu_ports::HttpClient for FailingHttp {
    fn send(
        &self,
        _request: delu_ports::HttpRequest,
    ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
        Box::pin(async {
            Err(delu_ports::PortError::Io(
                "test transport: no network".into(),
            ))
        })
    }

    fn send_with_progress(
        &self,
        request: delu_ports::HttpRequest,
        _reporter: delu_ports::ProgressReporter,
    ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
        self.send(request)
    }
}

#[cfg(test)]
fn key_check_http() -> crate::delu_egress::HttpArc {
    std::sync::Arc::new(FailingHttp)
}

/// The provider a refused key most likely belongs to, by its well-known
/// prefix: Anthropic keys start `sk-ant-`, OpenRouter `sk-or-`, OpenAI `sk-`
/// (the other two excluded), Google `AIza` or, for the keys AI Studio makes now,
/// `AQ.`. Only a provider the list offers is named. Prefix only — this runs inside
/// the key check, the one reader of the secret besides the request path.
fn wrong_service_for(p: Provider, key: &str) -> Option<Provider> {
    let other = if key.starts_with("sk-ant-") {
        Provider::Anthropic
    } else if key.starts_with("sk-or-") {
        Provider::OpenRouter
    } else if key.starts_with("sk-") {
        Provider::OpenAi
    } else if key.starts_with("AIza") || key.starts_with("AQ.") {
        Provider::Google
    } else {
        return None;
    };
    (other != p && Provider::listed(false).any(|q| q == other)).then_some(other)
}

/// The live `/models` ids already fetched for `provider` this session, if any.
pub(crate) fn live_models_for(cx: &App, provider: Provider) -> Option<Vec<String>> {
    if !cx.has_global::<ReaderUi>() {
        return None;
    }
    cx.global::<ReaderUi>().live_models.get(&provider).cloned()
}

/// The last probe's models with sizes for a local row, if it answered this session.
pub(crate) fn local_infos_for(
    cx: &App,
    provider: Provider,
) -> Option<Vec<delu_llm::LocalModelInfo>> {
    if !cx.has_global::<ReaderUi>() {
        return None;
    }
    cx.global::<ReaderUi>()
        .live_local_infos
        .get(&provider)
        .cloned()
}

/// What a found server is called in the row and the detail.
pub(crate) fn local_server_label(kind: delu_llm::LocalServerKind) -> &'static str {
    kind.app_name().unwrap_or("Another app")
}

/// The one line for a model on this computer that stopped answering, or took too
/// long: the toast, the bar and the Connections panel all say it, so a local
/// failure never reads as a broken internet connection. `None` for a cloud
/// provider, whose own line stands.
pub(crate) fn local_failure_line(prefs: &ReaderPrefs, timed_out: bool) -> Option<String> {
    if !prefs.provider.is_local() {
        return None;
    }
    if !timed_out
        && prefs.local_kind == LocalKind::Custom
        && let Some(app) = prefs.local_app
    {
        return Some(say::not_running(app.name()));
    }
    Some(local_failure_line_for(prefs.local_kind, timed_out))
}

/// The shared local line by kind alone (the custom-address refusal speaks it
/// too, before anything is saved): unanswered names the app, slow asks for a
/// smaller model.
pub(crate) fn local_failure_line_for(kind: LocalKind, timed_out: bool) -> String {
    if timed_out {
        return say::TOO_SLOW.into();
    }
    let app = match kind {
        LocalKind::Ollama => "Ollama",
        LocalKind::LmStudio => "LM Studio",
        LocalKind::Custom => "That app",
    };
    say::not_running(app)
}

/// The line for a failed call to the model (the error itself in hand): for a model on this
/// computer its own states (loading, gone, not running or too slow), else the failure's own
/// plain line.
pub(crate) fn llm_failure_line(prefs: &ReaderPrefs, e: &delu_ai::LlmError) -> String {
    if prefs.provider.is_local() {
        match e {
            delu_ai::LlmError::ModelLoading => return say::STILL_LOADING.into(),
            delu_ai::LlmError::ModelGone { model, .. } => {
                return say::model_gone_here_choose(model);
            }
            _ => {}
        }
    }
    if let delu_ai::LlmError::Network(msg) = e {
        let m = msg.to_ascii_lowercase();
        // A reply that started and then stopped came from a server that does answer.
        let timed_out = m.contains("timed out")
            || m.contains("timeout")
            || m.contains("deadline")
            || m.contains("stopped arriving");
        if let Some(line) = local_failure_line(prefs, timed_out) {
            return line;
        }
    }
    delu_reader::friendly_llm(e)
}

impl ReaderUi {
    /// A local model stopped answering: its server is no longer found, and
    /// the next panel opening (or an immediate trigger) looks again once.
    pub(crate) fn note_unreachable(&mut self) {
        if self.local_found.is_some() {
            self.local_found = None;
            self.local_probe = LocalProbe::NotFound;
            self.local_rechecked = false;
        }
    }

    /// Opening the AI panel earns one fresh look (see `local_rechecked`).
    pub(crate) fn reset_recheck(&mut self) {
        self.local_rechecked = false;
        self.keyring_looked = false;
    }
}

/// The local detail's status line per state, with its tick flag: found with
/// models names the app (and, for a custom address, the address typed); found
/// with none says so; looking and not-found say what to open; a refused saved
/// custom address is refused in plain words. One builder, so the copy is
/// testable without drawing the page.
pub(crate) fn local_status_line(
    found: Option<&delu_llm::DiscoveredLocalServer>,
    probe: LocalProbe,
    prefs: &ReaderPrefs,
    refused_custom: bool,
) -> (String, bool) {
    if refused_custom {
        return (
            "That address is on another computer. Delupad only connects to AI on this one.".into(),
            false,
        );
    }
    match (found, probe) {
        (Some(f), _) if !f.models.is_empty() => {
            let label = local_server_label(f.kind);
            let n = f.models.len();
            let models = format!("{} model{}", n, if n == 1 { "" } else { "s" });
            let line = if f.kind == delu_llm::LocalServerKind::Custom {
                let shown = f
                    .root
                    .split("://")
                    .nth(1)
                    .unwrap_or(f.root.as_str())
                    .trim_end_matches('/');
                format!("{label} \u{b7} {shown} \u{b7} {models}")
            } else {
                format!("{label} \u{b7} {models}")
            };
            (line, true)
        }
        (Some(f), _) if !f.online.is_empty() => {
            // Why none is offered: what it lists would leave this computer.
            let app = if f.kind == delu_llm::LocalServerKind::Custom {
                "That app"
            } else {
                local_server_label(f.kind)
            };
            let line = format!(
                "{app}\u{2019}s chat models run online. Add one that runs on this computer."
            );
            (line, false)
        }
        (Some(f), _) => {
            let label = local_server_label(f.kind);
            let line = if f.kind == delu_llm::LocalServerKind::Custom {
                "That app has no model that can chat yet. Add one there.".into()
            } else {
                format!("{label} has no model that can chat yet. Add one in {label}.")
            };
            (line, false)
        }
        (None, LocalProbe::Probing) => ("Looking for Ollama or LM Studio\u{2026}".into(), false),
        (None, LocalProbe::Listed) => ("Choose which app to use.".into(), false),
        (None, _) => {
            let typed = !prefs.local_address.trim().is_empty();
            let line = match (prefs.local_kind, prefs.local_app) {
                (LocalKind::LmStudio, _) => say::OPEN_LM_STUDIO.into(),
                (LocalKind::Ollama, _) => say::open_app("Ollama"),
                (LocalKind::Custom, Some(app)) => say::open_app(app.name()),
                (LocalKind::Custom, None) if typed => say::not_running("That app"),
                (LocalKind::Custom, None) => say::OPEN_ANY_APP.into(),
            };
            (line, false)
        }
    }
}

/// Whether an Ollama or LM Studio address may be used: none saved (the default), or one
/// that names this computer.
fn loopback_or_default(address: &str) -> bool {
    let address = address.trim();
    address.is_empty() || delu_llm::check_loopback_endpoint(address).is_ok()
}

/// The well-known app a saved root names, by its literal form (a trailing
/// `/v1` aside): a typed `http://127.0.0.1:11434/v1` is simply Ollama.
pub(crate) fn known_kind_for_root(root: &str) -> Option<LocalKind> {
    let bare = root
        .trim_end_matches('/')
        .strip_suffix("/v1")
        .unwrap_or_else(|| root.trim_end_matches('/'));
    if bare == delu_llm::OLLAMA_ROOT {
        Some(LocalKind::Ollama)
    } else if bare == delu_llm::LMSTUDIO_ROOT {
        Some(LocalKind::LmStudio)
    } else {
        None
    }
}

/// The manual line for an answer that could not be read, by provider kind:
/// a local model asks for a larger one; a cloud model asks for another try.
/// (A valid read that found nothing keeps its own "read \u{b7} nothing to ask".)
pub(crate) fn unreadable_line(local: bool) -> &'static str {
    if local {
        "Delu couldn't read this model's answer. Try a larger model."
    } else {
        say::UNREADABLE
    }
}

/// What is said when a note did not fit the local model's window whole: how far it is read
/// now, and what is left. An automatic read goes on by itself, so it asks for nothing.
pub(crate) fn read_part_line(part: delu_reader::PartRead, manual: bool) -> Option<String> {
    let delu_reader::PartRead { read, of, too_long } = part;
    let said = format!("Read {read} of {of} paragraphs.");
    if read + too_long < of {
        Some(if manual {
            format!("{said} Check again for the rest.")
        } else {
            said
        })
    } else {
        match too_long {
            0 => None,
            1 => Some(format!("{said} One is too long for this model.")),
            n => Some(format!("{said} {n} are too long for this model.")),
        }
    }
}

/// What is said when a paragraph of a longer note does not fit the local model at all.
pub(crate) const PARAGRAPH_TOO_LONG: &str =
    "One paragraph is too long for this model. Try a larger model, or shorten it.";

/// The line for a failed reader call (typed error in hand): a local model that
/// stopped answering (or took too long) gets the shared local line; every other
/// failure keeps its own plain line. A free function because call sites holding
/// the bridge borrow cannot go through `self`.
pub(crate) fn bridge_failure_line(
    prefs: &ReaderPrefs,
    e: &crate::delu_reader::bridge::BridgeError,
) -> String {
    use crate::delu_reader::bridge::BridgeError;
    // An unreadable cloud answer (local ones settle as NothingUsable and
    // never reach here): one shared line, not the process error's wording.
    if matches!(
        e,
        BridgeError::Reader(delu_reader::ReaderError::Response(_))
    ) {
        return unreadable_line(false).into();
    }
    if let BridgeError::Reader(delu_reader::ReaderError::Llm(llm)) = e {
        return llm_failure_line(prefs, llm);
    }
    e.friendly()
}

/// The Connections panel's failure line: the shared local line when the failure
/// is an unanswered or slow local call, else the failure's own line.
pub(crate) fn local_panel_line(prefs: &ReaderPrefs, failure: &delu_reader::PlainFailure) -> String {
    let timed_out = failure.line == "took too long";
    let unreachable = failure.line == "couldn't reach the model";
    if (unreachable || timed_out)
        && let Some(line) = local_failure_line(prefs, timed_out)
    {
        return line;
    }
    if prefs.provider.is_local() {
        if failure.line == "your local model was still loading" {
            return say::STILL_LOADING.into();
        }
        if let Some((model, _)) = failure.line.split_once(" is no longer offered by ") {
            return say::model_gone_here_choose(model);
        }
    }
    // An unreadable answer says so plainly here too, local or cloud.
    if failure.line == "the model's answer didn't come through" {
        return unreadable_line(prefs.provider.is_local()).into();
    }
    failure.display_line()
}

/// A model size as the server reported it ("4.7 GB"), for the picker menu.
pub(crate) fn model_size_label(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
    } else if bytes >= 1_000_000 {
        format!("{:.0} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{bytes} bytes")
    }
}

/// The privacy line for a model on this computer. It claims only what Delupad controls: the
/// app it talks to may pass text on (docs/architecture/network.md).
pub(crate) fn local_privacy_line(app: &str) -> String {
    format!("Delupad talks only to {app} on this computer.")
}

/// The line under the model picker for a local row: what a local model does not do,
/// said where the model is picked so nobody waits for tensions that never come.
pub(crate) fn local_kinds_note(provider: Provider) -> Option<AnyElement> {
    provider.is_local().then(|| {
        div()
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(ink(Token::Ink3))
            .child("Local models ask questions. They don't look for tensions between notes yet.")
            .into_any_element()
    })
}

/// Where Ollama or LM Studio listens when not at its own default address.
fn local_base(prefs: &ReaderPrefs, p: Provider) -> Option<String> {
    let address = prefs.local_address.trim().trim_end_matches('/');
    if p != Provider::OnThisComputer || address.is_empty() {
        return None;
    }
    match p.kind_in_checked(prefs)? {
        delu_ai::ProviderKind::Ollama => Some(address.to_owned()),
        delu_ai::ProviderKind::LmStudio => Some(format!("{address}/v1")),
        _ => None,
    }
}

/// The known context cap (tokens) for a local run: Ollama's per-request ceiling (the
/// host sets it every call), else what the server itself reported for the model.
/// `None` means unknown, and unknown runs go ahead.
pub(crate) fn local_context_cap(cx: &App, prefs: &ReaderPrefs, model: &str) -> Option<u32> {
    if !prefs.provider.is_local() {
        return None;
    }
    match prefs.provider.kind_in(prefs) {
        // A model trained on less than Ollama's ceiling holds only what it was trained on.
        Some(delu_ai::ProviderKind::Ollama) => Some(
            local_infos_for(cx, Provider::OnThisComputer)
                .and_then(|infos| infos.iter().find(|i| i.id == model)?.context_length)
                .map_or(delu_llm::OLLAMA_MAX_NUM_CTX, |c| {
                    c.min(delu_llm::OLLAMA_MAX_NUM_CTX)
                }),
        ),
        Some(_) => local_infos_for(cx, Provider::OnThisComputer)
            .and_then(|infos| {
                infos
                    .iter()
                    .find(|i| i.id == model)
                    .and_then(|i| i.context_length)
            })
            .or_else(|| {
                local_infos_for(cx, prefs.provider).and_then(|infos| {
                    infos
                        .iter()
                        .find(|i| i.id == model)
                        .and_then(|i| i.context_length)
                })
            }),
        None => None,
    }
}

/// The OpenCode Go-list ids fetched this session, if any.
fn live_go_models_for(cx: &App) -> Option<Vec<String>> {
    if !cx.has_global::<ReaderUi>() {
        return None;
    }
    cx.global::<ReaderUi>().live_go_models.clone()
}

/// The OpenCode free model this key could not use, persisted in the reader preferences
/// so the state survives a restart (the failed pick is never left stored as usable).
pub(crate) fn opencode_unavailable_model(_cx: &App) -> Option<String> {
    crate::settings::prefs()
        .reader
        .opencode_not_available
        .clone()
}

/// Records the Not available state for `model` (a free model this key cannot use), so
/// the settings detail shows its card and tags the picker row. Called from the reader
/// when a typed [`delu_ai::LlmError::ModelRefused`] names the picked free model.
pub(crate) fn note_opencode_unavailable(
    w: &mut Workspace,
    cx: &mut Context<Workspace>,
    model: String,
) {
    w.set_pref(|p| p.reader.opencode_not_available = Some(model), cx);
}

/// Clears the Not available state (the paid fallback was picked, or the key changed):
/// the stored pick is usable again, so the tag and card go.
pub(crate) fn clear_opencode_unavailable(w: &mut Workspace, cx: &mut Context<Workspace>) {
    w.set_pref(|p| p.reader.opencode_not_available = None, cx);
}

/// What the reader should run on now: the saved provider and model, and whether it has a key or
/// a sign-in behind it. All of it comes from the settings' non-secret record: this runs at start,
/// on every wake and on every settings change, and it never opens the key store. The key itself
/// is read by the request that needs it (see `provider::KeySource`).
pub(crate) fn reader_choice(cx: &mut App) -> crate::delu_reader::provider::Choice {
    let mut prefs = crate::settings::prefs().reader;
    let p = effective_provider(&prefs);
    prefs.pick_provider(p);
    let builtin_key = uses_builtin_key(&prefs, p);
    // A custom server on this computer takes an optional key, its own only; every other
    // local row none. The record says whether it is the key of this address: nothing here
    // opens the key store.
    let custom_local = match p.kind_in_checked(&prefs) {
        Some(delu_ai::ProviderKind::OpenAiCompatible { base_url })
            if p == Provider::OnThisComputer =>
        {
            Some(base_url)
        }
        _ => None,
    };
    let keyed = match &custom_local {
        Some(base_url) => local_key_saved_at(&prefs, base_url),
        None => p.caps().auth == Auth::ApiKey && (prefs.key_saved(p) || builtin::present(p)),
    };
    let signed_in = p.caps().auth == Auth::SignIn && prefs.chatgpt_account().is_some();
    // A Free identity-only sign-in has no plan usage: no plan request is ever attempted.
    let chatgpt_free = signed_in && prefs.chatgpt_is_free();
    let chatgpt = signed_in && !chatgpt_free;
    let list = p.effective_models(live_models_for(cx, p).as_deref(), &prefs.model);
    let alpha_go = alpha_go_form(&prefs, p);
    crate::delu_reader::provider::Choice {
        provider: p,
        model: choice_model(p, &prefs.model, &list, alpha_go),
        keyed,
        chatgpt,
        chatgpt_free,
        builtin_key,
        local_base: local_base(&prefs, p),
        local_kind: if p == Provider::OnThisComputer {
            p.kind_in_checked(&prefs)
        } else {
            None
        },
    }
}

/// What one provider's model comes to: the name Settings shows and the pick the run is handed.
struct ModelAnswer {
    /// The model named on every surface.
    shown: String,
    /// The model string the session and the graph hand the tier layer as the user's pick.
    /// For the tier-mapped OpenCode rows that is the saved model when their list still has
    /// it, else empty: empty means no pick was made, and the tier map decides what runs
    /// (on OpenCode Go the free default at `high`, whatever key). Replacing empty with the
    /// list's first row would silently turn "no pick" into that pick and break the built-in
    /// default. Every other provider has no tier map, so its first listed model simply is its
    /// model.
    pick: String,
}

/// The one resolver behind "which model": the pick wins when the list has it; without one the
/// tier-mapped rows run (and so show) the provider's own default
/// ([`delu_ai::ProviderKind::default_model`], the model the tier map names), every other
/// provider its first listed model. The alpha built-in form shows no picker, so there a stale
/// saved pick is no pick either.
fn resolve_model(p: Provider, saved: &str, list: &[String], alpha_go: bool) -> ModelAnswer {
    let pick = if alpha_go {
        String::new()
    } else if matches!(p, Provider::OpenCodeGo | Provider::OpenCode) {
        if !saved.is_empty() && list.iter().any(|m| m == saved) {
            saved.to_owned()
        } else {
            String::new()
        }
    } else {
        list.iter()
            .find(|m| m.as_str() == saved)
            .or_else(|| list.first())
            .cloned()
            .unwrap_or_default()
    };
    let shown = if pick.is_empty() {
        p.kind()
            .and_then(|k| k.default_model())
            .unwrap_or_default()
            .to_owned()
    } else {
        pick.clone()
    };
    ModelAnswer { shown, pick }
}

/// The run's half of [`resolve_model`].
fn choice_model(p: Provider, saved: &str, list: &[String], alpha_go: bool) -> String {
    resolve_model(p, saved, list, alpha_go).pick
}

/// The alpha built-in form (the Go row, a baked key, no key of the author's own): it shows no
/// picker and names the free model, so a stale saved pick must not override what Settings says
/// (the same condition the form renders under).
fn alpha_go_form(prefs: &ReaderPrefs, p: Provider) -> bool {
    opencode_builtin_form(p, builtin::present(p)) && !prefs.key_saved(p)
}

/// The alpha built-in form's model line: the model the built-in key runs when no pick
/// was made ([`delu_ai::GO_DEFAULT_MODEL`] at `high` on both tiers), named the way
/// the picker names it. The run must match this line (`choice_model`).
pub(crate) const ALPHA_MODEL_LINE: &str = "Subq Savant 1.4 Free \u{b7} high";

/// The hint a saved key is shown by: its well-known prefix (or first four
/// characters) and its last four, computed once at save time from the pasted
/// key. A key is shown this way only when more than eight characters stay
/// hidden between prefix and tail; shorter values show only dots, so a
/// short key never mostly shows itself. The full key is never shown again.
#[must_use]
pub fn key_hint_for(key: &str) -> String {
    const PREFIXES: [&str; 6] = ["sk-ant-", "sk-or-v1-", "oc_sk_", "sk-", "AIza", "AQ."];
    /// Minimum hidden span: a hint is shown only when more than this many
    /// characters stay hidden between the shown prefix and the last four.
    const MIN_HIDDEN: usize = 8;
    let chars: Vec<char> = key.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let prefix = PREFIXES.iter().find(|p| key.starts_with(**p)).map_or_else(
        || chars[..4.min(chars.len())].iter().collect::<String>(),
        |p| (*p).to_owned(),
    );
    let shown = prefix.chars().count() + 4;
    if chars.len() <= shown + MIN_HIDDEN {
        return "\u{2022}".repeat(chars.len());
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}\u{2026}{tail}")
}

/// What the saved-key face shows: the stored hint when a key is present, else
/// "Saved key" for a legacy key saved before hints — and nothing at all when
/// no key is present, even if a stale hint survived (a hint alone never
/// implies a key).
#[must_use]
pub(crate) fn shown_key_text(keyed: bool, hint: Option<&str>) -> Option<String> {
    keyed.then(|| hint.map_or_else(|| "Saved key".to_owned(), str::to_owned))
}

/// What a screen reader says for a saved key: what the screen shows, spelled out, and never more.
fn spoken_key(shown: &str) -> String {
    match shown.split_once('\u{2026}') {
        Some((start, end)) => format!("Key saved, starts {start}, ends {end}"),
        None => "Key saved".to_owned(),
    }
}

/// What the automatic key check last said about one provider. The check is the
/// lightest authenticated call the provider offers (the model list, no note text):
/// it runs when a key is saved or a sign-in returns, and its answer is shown once,
/// in the key field, never on the provider row too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyCheck {
    /// The check is on its way.
    Checking,
    /// The provider answered. Carries a model id it listed (or, for ChatGPT, the
    /// signed-in account name: the validated sign-in result is its check).
    Works(String),
    /// The provider refused the key.
    Refused,
    /// The provider answered but listed no models: the key is saved, but it
    /// cannot be confirmed (its workspace may not include this service).
    Unconfirmed,
    /// The call never reached the provider.
    NoNetwork,
    /// The provider did not answer in time.
    TimedOut,
    /// The provider answered 5xx.
    Unavailable,
    /// The check could not be run (on the web a refused key can surface as
    /// an opaque transport failure): neither confirmed nor offline.
    Unchecked,
    /// The key store did not answer (the person refused the system prompt): nothing was
    /// checked; the detail offers Try again.
    Unreachable,
    /// Anything else; the detail offers Try again.
    Failed,
}

impl From<&delu_llm::KeyCheckError> for KeyCheck {
    fn from(err: &delu_llm::KeyCheckError) -> Self {
        match err {
            delu_llm::KeyCheckError::Refused => Self::Refused,
            delu_llm::KeyCheckError::Unconfirmed => Self::Unconfirmed,
            delu_llm::KeyCheckError::NoNetwork => Self::NoNetwork,
            delu_llm::KeyCheckError::TimedOut => Self::TimedOut,
            delu_llm::KeyCheckError::Unavailable => Self::Unavailable,
            delu_llm::KeyCheckError::Unchecked => Self::Unchecked,
            delu_llm::KeyCheckError::Other(_) | _ => Self::Failed,
        }
    }
}

/// The window changed size: an open model menu closes (it hangs from the field, which has moved).
/// Returns true if one was open.
pub(crate) fn close_model_menu(cx: &mut App) -> bool {
    if !cx.has_global::<ReaderUi>() {
        return false;
    }
    let ui = cx.global_mut::<ReaderUi>();
    std::mem::take(&mut ui.model_open)
}

/// The on-this-computer probe's state in [`ReaderUi`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LocalProbe {
    /// Not looked yet this session.
    #[default]
    Idle,
    /// Looking (one short probe, no polling behind it).
    Probing,
    /// A server answered; `local_found` and `live_local_infos` hold what it said.
    Found,
    /// Something answered that Delupad does not pick by itself: it waits for a choice.
    Listed,
    /// Neither well-known port answered.
    NotFound,
}

/// A press waiting on one fresh look at the local server: which probe
/// generation answers it, when it started, and the note, folder and provider
/// it was pressed for (a look landing for another note or provider checks
/// nothing).
pub(crate) struct PressRecheck {
    pub(crate) kind: crate::delu_reader::CheckKind,
    pub(crate) probe_gen: u64,
    pub(crate) started_ms: u64,
    pub(crate) note_key: String,
    /// Its folder: another may hold a note of the same id.
    pub(crate) top: Option<String>,
    pub(crate) provider: Provider,
    /// The window the press was made in: the look may land in any window,
    /// the press resumes (or drops) in its own.
    pub(crate) window: gpui::WeakEntity<Workspace>,
}

/// The probe timeouts in use (discovery, a typed address, a model fetch),
/// longest first: a press waiting longer than this starts anew.
pub(crate) const PRESS_RECHECK_LIMIT_MS: u64 = 3_000;

/// A dropped waiting press redraws its own window (its header derived its
/// busy word from the press, so losing the press loses the word there).
/// Deferred: the drop can happen inside the owner window's own update.
fn notify_press_dropped(dropped: PressRecheck, cx: &mut Context<Workspace>) {
    let window = dropped.window.clone();
    cx.defer(move |cx| {
        if let Some(owner) = window.upgrade() {
            owner.update(cx, |_, cx| cx.notify());
        }
    });
}

/// What one switch changed, exactly as it was before it: Undo restores
/// all of it (provider, model picks, consent answers, pending marks)
/// and never opens the consent sheet. The toast's title rides along so
/// a later switch or the removal of the switched-to key can take the
/// offer away where it stands (review H3).
#[derive(Clone)]
pub(crate) struct SwitchUndo {
    generation: u64,
    prev_provider: Provider,
    prev_model: String,
    prev_picks: Vec<(String, String)>,
    prev_consent_once: bool,
    prev_consent_declined: bool,
    prev_consent_version: u8,
    prev_pending: std::collections::HashSet<Provider>,
    toast_title: SharedString,
}

/// The settings page's state that is not saved: the key store, the key field, the open menu.
pub(crate) struct ReaderUi {
    /// This opening of Delu AI (or of the tour's connect rows) has asked for a keyring.
    keyring_looked: bool,
    /// The provider row being looked at (its detail is shown); `None` looks
    /// at the active provider. Looking never activates: a provider becomes
    /// active when connected, or when chosen while already connected.
    pub(crate) viewed: Option<Provider>,
    /// A Check me press waiting on one fresh look at the local server (the
    /// saved model missing from the last answered list): the press resumes
    /// itself when that look lands, once, with no polling. Cleared by every
    /// end or replacement of a look and by provider or note changes, and
    /// re-asked when older than the probe's time limit.
    pub(crate) press_recheck: Option<PressRecheck>,
    /// The provider the key field was opened for: save, hint, check, error
    /// and consent all use it, whatever row is looked at or comes into use
    /// while the field is open.
    pub(crate) key_provider: Option<Provider>,
    pub(crate) secrets: Secrets,
    pub(crate) field: Entity<TextField>,
    pub(crate) editing: bool,
    /// The last automatic check per provider, with the generation that owns it:
    /// a slower earlier check never overwrites a newer key's answer.
    pub(crate) key_checks: std::collections::HashMap<Provider, KeyCheck>,
    pub(crate) check_gens: std::collections::HashMap<Provider, u64>,
    /// On a refused check, the provider whose key this looks like by prefix
    /// (set by the check path only; the key itself never reaches a view).
    pub(crate) wrong_service: std::collections::HashMap<Provider, Provider>,
    /// Saving or removing a key failed: the secret store refused it. Shown in the
    /// key field until the next save succeeds.
    pub(crate) store_failed: bool,
    /// A paste that was not one key token: shown under the field, never
    /// saved and never shown back as text.
    pub(crate) key_error: Option<String>,
    /// The on-this-computer probe: idle until the Delu AI page opens (or the row is
    /// picked), then one short look at the well-known ports. No polling, no launch probe.
    local_probe: LocalProbe,
    /// Bumped per probe start; a slower earlier answer never overwrites a newer probe.
    pub(crate) local_probe_gen: u64,
    /// Whether this launch has made its one request to a saved server with no model picked.
    local_asked: bool,
    /// What the last probe found, for the row and the detail (session-only; the saved
    /// kind and address live in the preferences once picked or typed).
    local_found: Option<delu_llm::DiscoveredLocalServer>,
    /// Every server the last look found, `local_found` among them.
    local_servers: Vec<delu_llm::DiscoveredLocalServer>,
    /// The last probe's models with sizes and contexts, per provider (session-only).
    live_local_infos: std::collections::HashMap<Provider, Vec<delu_llm::LocalModelInfo>>,
    /// The "another app" address field and whether it has the caret.
    local_field: Entity<TextField>,
    local_editing: bool,
    /// The custom-address section's open state as the person left it: `None` takes
    /// the default (open only while a custom address is in use).
    local_custom_open: Option<bool>,
    /// Whether this panel opening already spent its one re-look after a
    /// not-found (or a failed read cleared the found server): opening the
    /// panel looks again once, never polls.
    local_rechecked: bool,
    /// Test-only local probe transport (a fake server on this computer);
    /// always `None` in the app, where the real loopback transport serves.
    local_http_test: Option<crate::delu_egress::HttpArc>,
    /// Why the last custom address was refused, in plain words.
    local_error: Option<String>,
    /// The key's Remove confirmation is open.
    pub(crate) removing: bool,
    /// A sign-in is waiting for the browser.
    waiting: bool,
    /// Why the last sign-in failed.
    signin_error: Option<String>,
    /// Providers whose saved key is accepted-pending: a deliberate
    /// "Connect and use" (or a save while nothing connected is in use)
    /// switches to them when their check answers Works; a refused key
    /// changes nothing in use. Cleared when the check lands.
    pub(crate) pending_activate: std::collections::HashSet<Provider>,
    /// The last switch's undo snapshot. The toast's Undo carries the
    /// generation, so a newer switch replaces the offer instead of
    /// undoing past it.
    pub(crate) switch_undo: Option<SwitchUndo>,
    pub(crate) switch_gen: u64,
    /// A switch landed off-screen (a check answer, a probe): the next
    /// Settings render puts focus on the sentence.
    focus_sentence: bool,
    /// "What leaves this device" was asked for: the next Settings render
    /// opens More and puts focus on the block.
    focus_leaves: bool,
    model_open: bool,
    /// Type-to-filter text for a long model list (cleared on open).
    model_filter: String,
    /// Live `/models` ids per provider, fetched on picker open (session-only).
    live_models: std::collections::HashMap<Provider, Vec<String>>,
    /// Providers whose live list is on its way.
    live_pending: std::collections::HashSet<Provider>,
    /// OpenCode Go-list ids fetched with the Console list (session-only): a chat model
    /// only there rides a Go plan and may serve decision calls only under a user's key.
    live_go_models: Option<Vec<String>>,
    /// The Delu page's Advanced disclosure is open (session-only, closed by
    /// default; ux-simplify slice 10). Tier 1 stays on screen either way.
    advanced_open: bool,
    /// Where the model field was drawn last, for the menu under it.
    model_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    _sub: Subscription,
    _local_sub: Subscription,
}

impl Global for ReaderUi {}

/// The phone and tablet-portrait settings have no section list beside the page: tapping "Settings"
/// in the bar opens one.
#[derive(Default)]
struct PagesOpen(bool);
impl Global for PagesOpen {}

/// The phone's Settings is a list of pages first (design/navigation/phone-settings.png), then one page
/// at a time. True while the list is the screen.
#[derive(Default)]
struct PhoneList(bool);
impl Global for PhoneList {}

/// Whether the phone's list of Settings pages is showing (not one page).
pub(crate) fn phone_list_open(cx: &App) -> bool {
    cx.has_global::<PhoneList>() && cx.global::<PhoneList>().0
}

/// Whether the tablet portrait's section list (the popup under the sidebar button) is open.
pub(crate) fn pages_popup_open(cx: &App) -> bool {
    cx.has_global::<PagesOpen>() && cx.global::<PagesOpen>().0
}

/// Opens or closes the tablet portrait's section list.
pub(crate) fn toggle_pages_popup(cx: &mut App) {
    let open = pages_popup_open(cx);
    cx.set_global(PagesOpen(!open));
}

/// Closes the tablet portrait's section list, if it is open.
pub(crate) fn close_pages_popup(cx: &mut App) {
    if pages_popup_open(cx) {
        cx.set_global(PagesOpen(false));
    }
}

/// Shows the phone's list of pages (true), or a page (false).
pub(crate) fn set_phone_list(on: bool, cx: &mut App) {
    cx.set_global(PhoneList(on));
}

/// Touch density (design/mockup-mobile.html `.dev`): bigger controls on phones and tablets.
fn td() -> bool {
    delu_mobile::touch_targets()
}

fn ink(t: Token) -> Hsla {
    delu::color(t)
}

/// One text line of a wrapping row: it shrinks to the row's width and wraps
/// there, never paints past the column. A flex item's automatic minimum is
/// its min-content width, and GPUI measures a text line's whole width as that
/// minimum, so a long sentence would stay on one line and run off the edge.
/// The debug selector is the text itself: the QA probes find these lines by
/// their words.
pub(crate) fn until_quit_line(what: &str) -> Div {
    row_text(format!("{what} kept until you quit"))
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(ink(Token::Ink3))
}

/// A provider row's second line. With `until_quit`, "kept until you quit" stays whole and
/// what is before it, the model name last, shortens to fit: on the same line, or on a line of
/// its own on a phone, which has no room for both.
fn row_sub(sub: String, until_quit: bool, phone: bool) -> Div {
    const SUFFIX: &str = " \u{b7} kept until you quit";
    const BELOW: &str = "Kept until you quit";
    if !until_quit {
        let sel = sub.clone();
        return div().debug_selector(move || sel).child(sub);
    }
    if phone {
        let sel = sub.clone();
        div()
            .child(div().debug_selector(move || sel).truncate().child(sub))
            .child(
                div()
                    .debug_selector(|| BELOW.into())
                    .whitespace_nowrap()
                    .child(BELOW),
            )
    } else {
        let sel = format!("{sub}{SUFFIX}");
        div()
            .debug_selector(move || sel)
            .flex()
            .child(div().min_w_0().truncate().child(sub))
            .child(div().flex_none().whitespace_nowrap().child(SUFFIX))
    }
}

fn row_text(text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    let sel = text.to_string();
    div()
        .debug_selector(move || sel.clone())
        .min_w_0()
        .child(text)
}

/// A key from the clipboard, cleaned exactly as a paste into the field
/// is (`sanitize_paste_token`, review L5): surrounding quotes and breaks
/// cut away, anything with whitespace or controls inside refused. The
/// `Err` is the plain sentence the detail shows instead.
fn clipboard_key(item: Option<gpui::ClipboardItem>) -> Result<String, &'static str> {
    match item.and_then(|i| i.text()) {
        Some(raw) if !raw.trim().is_empty() => {
            crate::input::sanitize_paste_token(&raw).ok_or("That doesn't look like a key")
        }
        _ => Err("Nothing to paste. Copy the key first."),
    }
}

/// The saved key, still wrapped: it is unwrapped only where a header is built. An empty
/// stored value is no key: it must not shadow a built-in key in `resolve_key` (whose
/// fallback fires only on `None`), nor read as saved in Settings.
fn read_key<S: SecretStore>(
    secrets: &S,
    p: Provider,
) -> Result<Option<SecretValue>, KeyUnreachable> {
    match crate::delu_reader::bridge::drive(secrets.get(p.secret_key())) {
        Some(Ok(v)) => Ok(v.filter(|v| !v.expose().is_empty())),
        Some(Err(e)) => {
            log::warn!("reader key for {p:?}: {e}");
            Err(KeyUnreachable)
        }
        None => Err(KeyUnreachable),
    }
}

/// The key store did not answer a person's own action (see [`resolve_key`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyUnreachable;

/// What a person reads when the key store did not answer an action of theirs.
pub(crate) const KEY_UNREACHABLE_LINE: &str =
    "Delu couldn't open your saved key. Allow access when your computer asks, then try again.";

/// The saved key as an `Option`, for the tests of the store.
#[cfg(test)]
fn secret_of<S: SecretStore>(secrets: &S, p: Provider) -> Option<SecretValue> {
    read_key(secrets, p).ok().flatten()
}

/// Stores or clears the key for `p`. An error (the keychain refused, or did not answer) is
/// returned, never swallowed: the caller keeps the field open and says so (A06-05).
fn put_key<S: SecretStore>(secrets: &S, p: Provider, key: &str) -> Result<(), String> {
    let done = if key.is_empty() {
        crate::delu_reader::bridge::drive(secrets.delete(p.secret_key()))
    } else {
        crate::delu_reader::bridge::drive(secrets.set(p.secret_key(), SecretValue::new(key)))
    };
    match done {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => {
            log::warn!("reader key for {p:?}: {e}");
            Err(e.to_string())
        }
        None => Err("the secret store did not answer".to_owned()),
    }
}

/// The model field's bounds and whether its list is open (the render tests' view of that trigger).
#[cfg(test)]
pub(crate) fn model_trigger(cx: &App) -> (Option<Bounds<Pixels>>, bool) {
    cx.try_global::<ReaderUi>()
        .map_or((None, false), |ui| (ui.model_bounds.get(), ui.model_open))
}

/// The sentence's focus handle: not a Tab stop (the provider in the
/// sentence is text), but a switch puts the keys there so the next Tab
/// continues from the sentence and a screen reader re-reads it.
pub(crate) fn sentence_focus_handle(window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state("reader-sentence-focus", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// The "What leaves this device" block's focus handle, for the status
/// link that opens More and lands there.
pub(crate) fn leaves_focus_handle(window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state("reader-leaves-focus", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// Whether the Delu page's Advanced disclosure is open.
pub(crate) fn reader_advanced_open(cx: &App) -> bool {
    cx.try_global::<ReaderUi>()
        .is_some_and(|ui| ui.advanced_open)
}

/// Opens or closes More from a test (the phone frame has no pointer to click it).
#[cfg(test)]
pub(crate) fn set_reader_advanced_open(cx: &mut App, open: bool) {
    if cx.has_global::<ReaderUi>() {
        cx.global_mut::<ReaderUi>().advanced_open = open;
    }
}

/// Makes the session state on first use.
fn ensure_ui(cx: &mut Context<Workspace>) {
    if cx.has_global::<ReaderUi>() {
        return;
    }
    let secrets = self::secrets(cx);
    let ws_entity = cx.entity().downgrade();
    let field = cx.new(|cx| {
        let mut f = TextField::new("Paste your key", cx);
        f.mono = true;
        f.size = 12.5;
        f.line_height = 18.;
        f.suggestions = false; // a key is not prose (11.8)
        // A pasted key is never readable, not for a moment: dots while
        // typing, and a paste into the empty field saves at once (the
        // Paste button's own path) and shows only the hint.
        f.masked = true;
        let ws_entity = ws_entity.clone();
        f.on_masked_paste = Some(std::rc::Rc::new(move |field, raw, cx| {
            if !field.text.is_empty() {
                return false;
            }
            let Some(key) = crate::input::sanitize_paste_token(&raw) else {
                cx.global_mut::<ReaderUi>().key_error =
                    Some("That doesn't look like a key".to_owned());
                if let Some(ws) = ws_entity.upgrade() {
                    ws.update(cx, |_, cx| cx.notify());
                }
                return true;
            };
            let Some(p) = cx.global::<ReaderUi>().key_provider else {
                return false;
            };
            let Some(ws) = ws_entity.upgrade() else {
                return false;
            };
            // The save touches this field's entity (clearing it), which
            // is mid-update running this hook: defer to the frame's end.
            cx.defer(move |cx| {
                ws.update(cx, |w, cx| w.reader_save_key(p, &key, cx));
            });
            true
        }));
        f
    });
    let local_field = cx.new(|cx| {
        let mut f = TextField::new("http://127.0.0.1:8080/v1", cx);
        f.mono = true;
        f.size = 12.5;
        f.line_height = 18.;
        f.suggestions = false;
        f
    });
    let local_sub = cx.subscribe(&local_field, |w, _f, ev: &TextFieldEvent, cx| match ev {
        TextFieldEvent::Submit => w.reader_use_local_address(cx),
        TextFieldEvent::Cancel => {
            cx.global_mut::<ReaderUi>().local_editing = false;
            cx.notify();
        }
        _ => {}
    });
    let sub = cx.subscribe(&field, |w, f, ev: &TextFieldEvent, cx| match ev {
        TextFieldEvent::Submit => {
            let text = f.read(cx).text.trim().to_owned();
            // The provider this field was opened for, never whichever is in
            // use now: the two can differ while a row is only being looked at.
            let p = cx
                .global::<ReaderUi>()
                .key_provider
                .filter(|p| *p != Provider::NotConnected)
                .unwrap_or_else(|| crate::settings::prefs().reader.provider);
            if text.is_empty() {
                f.update(cx, |f, cx| f.set_text("", cx));
                let ui = cx.global_mut::<ReaderUi>();
                ui.editing = false;
                ui.key_provider = None;
                ui.store_failed = false;
                ui.removing = false;
                cx.notify();
                return;
            }
            // The hint is stored at save time, from the pasted key itself;
            // the secret is never read back to show it later (task E). With nothing in use the
            // key comes into use at once; over a provider in use it waits for its check.
            w.reader_save_key(p, &text, cx);
        }
        TextFieldEvent::Cancel => {
            f.update(cx, |f, cx| f.set_text("", cx));
            let ui = cx.global_mut::<ReaderUi>();
            ui.editing = false;
            ui.key_provider = None;
            cx.notify();
        }
        TextFieldEvent::Changed if cx.global_mut::<ReaderUi>().key_error.take().is_some() => {
            cx.notify();
        }
        _ => {}
    });
    cx.set_global(ReaderUi {
        viewed: None,
        press_recheck: None,
        key_provider: None,
        secrets,
        field,
        editing: false,
        key_checks: std::collections::HashMap::new(),
        check_gens: std::collections::HashMap::new(),
        wrong_service: std::collections::HashMap::new(),
        store_failed: false,
        key_error: None,
        local_asked: false,
        local_probe: LocalProbe::Idle,
        local_probe_gen: 0,
        local_found: None,
        local_servers: Vec::new(),
        live_local_infos: std::collections::HashMap::new(),
        local_field,
        local_editing: false,
        local_custom_open: None,
        local_rechecked: false,
        local_http_test: None,
        local_error: None,
        removing: false,
        waiting: false,
        signin_error: None,
        pending_activate: std::collections::HashSet::new(),
        switch_undo: None,
        switch_gen: 0,
        focus_sentence: false,
        focus_leaves: false,
        keyring_looked: false,
        model_open: false,
        model_filter: String::new(),
        advanced_open: false,
        live_models: std::collections::HashMap::new(),
        live_pending: std::collections::HashSet::new(),
        live_go_models: None,
        model_bounds: Default::default(),
        _sub: sub,
        _local_sub: local_sub,
    });
}

impl Workspace {
    /// On Linux, opening Delu AI or the tour's connect rows asks whether a keyring answers, so
    /// the page can say where a key will be kept before one is typed. Once per opening.
    fn reader_look_for_keyring(&self, cx: &mut Context<Self>) {
        let store = secrets(cx);
        if !store.keyring_unsettled()
            || std::mem::replace(&mut cx.global_mut::<ReaderUi>().keyring_looked, true)
        {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_spawn(async move { store.look_for_keyring() })
                .await;
            let _ = this.update(cx, |w, cx| {
                w.reader_settle_saved_keys(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts the ChatGPT sign-in: opens the system browser and waits for the redirect off the UI thread.
    #[cfg(not(target_family = "wasm"))]
    fn chatgpt_sign_in(&mut self, cx: &mut Context<Self>) {
        use crate::delu_reader::chatgpt;
        let store = secrets(cx);
        let saved = chatgpt::saved_tokens(&store);
        let mut host_id = crate::settings::prefs().reader.chatgpt_host_id.clone();
        if host_id.is_empty() {
            let mut bytes = [0u8; 16];
            bytes.copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            host_id = delu_native::chatgpt_auth::new_host_id(bytes);
            let store_host = host_id.clone();
            self.set_pref(|p| p.reader.chatgpt_host_id = store_host, cx);
        }
        let started = match chatgpt::start(
            delu_native::chatgpt_auth::DEFAULT_PORT,
            host_id,
            saved.as_ref(),
        ) {
            Ok(s) => s,
            Err(e) => {
                cx.global_mut::<ReaderUi>().signin_error = Some(e);
                cx.notify();
                return;
            }
        };
        {
            let ui = cx.global_mut::<ReaderUi>();
            ui.waiting = true;
            ui.signin_error = None;
            // "Sign in and use" is deliberate: pending until the sign-in
            // returns accepted (its check is the validated result).
            ui.pending_activate.insert(Provider::ChatGpt);
        }
        cx.open_url(&started.pending.authorize_url);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    chatgpt::sign_in_blocking(
                        &started,
                        &store,
                        delu_native::chatgpt_auth::TOKEN_URL,
                        delu_native::chatgpt_auth::JWKS_URL,
                    )
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                cx.global_mut::<ReaderUi>().waiting = false;
                match result {
                    Ok(_) => {
                        // The store took the tokens, and told the key state who signed in
                        // and whether the plan is Free; the record follows from that.
                        w.reader_settle_saved_keys(cx);
                        crate::delu_consent::key_saved(w, cx, Provider::ChatGpt);
                    }
                    Err(e) => {
                        cx.global_mut::<ReaderUi>().signin_error =
                            Some(format!("Sign-in did not finish: {e}"));
                    }
                }
                w.reader_apply_prefs(cx);
                // The validated sign-in result is ChatGPT's check (no network call).
                w.reader_start_key_check(Provider::ChatGpt, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The web build cannot sign in.
    #[cfg(target_family = "wasm")]
    fn chatgpt_sign_in(&mut self, _cx: &mut Context<Self>) {}

    /// Forgets the ChatGPT tokens and revokes the session at OpenAI in the background.
    fn chatgpt_sign_out(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        {
            let store = secrets(cx);
            cx.spawn(async move |this, cx| {
                let confirmed = cx
                    .background_executor()
                    .spawn(async move {
                        crate::delu_reader::chatgpt::revoke_and_clear_blocking(
                            &store,
                            delu_native::chatgpt_auth::DISCOVERY_URL,
                        )
                    })
                    .await;
                let _ = this.update(cx, |w, cx| {
                    if !confirmed {
                        cx.global_mut::<ReaderUi>().signin_error = Some(
                            "You're signed out on this device. ChatGPT did not confirm \
                             ending the session. Disconnect Delupad in ChatGPT \
                             Settings if you want to end it there too."
                                .into(),
                        );
                    }
                    w.reader_apply_prefs(cx);
                    cx.notify();
                });
            })
            .detach();
        }
        // Signed out here at once: the tokens are forgotten locally before anything else
        // (the background step revokes them at OpenAI), and the key state is told so.
        secrets(cx).keys().signed_out();
        self.reader_settle_saved_keys(cx);
        let ui = cx.global_mut::<ReaderUi>();
        ui.signin_error = None;
        ui.key_checks.remove(&Provider::ChatGpt);
        // The generation only ever rises: removing it would let a stale
        // in-flight answer match the next check's generation (review H1).
        *ui.check_gens.entry(Provider::ChatGpt).or_insert(0) += 1;
        ui.pending_activate.remove(&Provider::ChatGpt);
        // Any sign-out ends the Undo offer (review round 2).
        self.end_switch_offer(cx);
        // Signing out of the provider in use leaves nothing in use.
        if crate::settings::prefs().reader.provider == Provider::ChatGpt {
            self.set_pref(|p| p.reader.pick_provider(Provider::NotConnected), cx);
        }
        self.reader_apply_prefs(cx);
        cx.notify();
    }
}

// ---- small parts

/// Keeps the keyboard's focus in the fold: the focused control's reported
/// box (a `focus::control` or roving member) is scrolled into view, the
/// least amount that shows it whole (Getting started's rule).
fn scroll_focused_into_view(scroll: &ScrollHandle, window: &mut Window, cx: &mut App) {
    let Some(focused) = window.focused(cx) else {
        return;
    };
    if let Some(b) = crate::design::focus::bounds_of(&focused) {
        crate::design::focus::scroll_into_view(scroll, b);
    }
}

/// The space kept around a field brought above the on-screen keyboard: its card's padding.
const FIELD_MARGIN: f32 = 16.;

/// Brings the focused text field above the on-screen keyboard. Once, when the field takes the
/// focus or the keyboard changes height, so the page still scrolls by hand afterwards.
pub(crate) fn reveal_field_above_keyboard(
    last: &std::cell::RefCell<Option<(gpui::FocusHandle, u32)>>,
    scroll: &ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let keyboard = crate::delu_mobile::env(cx).keyboard;
    let Some(focused) = window.focused(cx).filter(|_| keyboard > 0.) else {
        last.replace(None);
        return;
    };
    let now = Some((focused.clone(), keyboard.to_bits()));
    if last.replace(now.clone()) == now {
        return;
    }
    // The page's and the field's boxes are this frame's only once it has been drawn.
    let scroll = scroll.clone();
    window.on_next_frame(move |window, _| {
        if let Some(b) = crate::design::focus::field_bounds_of(&focused) {
            crate::design::focus::scroll_into_view(&scroll, b.dilate(px(FIELD_MARGIN)));
            window.refresh();
        }
    });
}

/// "$1.00" for a limit in cents.
pub(crate) fn dollars(cents: u32) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// Today's money in micro-dollars, two decimals; under a cent says so.
fn dollars_spent(micro: u64) -> String {
    let cents = (micro + 5_000) / 10_000;
    if micro > 0 && cents == 0 {
        "less than $0.01".to_owned()
    } else {
        format!("${}.{:02}", cents / 100, cents % 100)
    }
}

fn step_button(id: &'static str, text: &'static str) -> Stateful<Div> {
    let t = td();
    div()
        .id(id)
        // A div's accessible name is only read when it has a role.
        .role(gpui::Role::Button)
        .debug_selector(move || id.to_owned())
        .w(px(if t { 44. } else { 28. }))
        .h(px(if t { 44. } else { 26. }))
        .flex()
        .items_center()
        .justify_center()
        .text_color(ink(Token::Ink2))
        .cursor_pointer()
        .child(text)
}

pub(crate) fn kbd(text: impl Into<SharedString>) -> Div {
    crate::design::badge::key_hint_style(
        div()
            .flex_none()
            .px(px(5.))
            .py(px(3.))
            .border_1()
            .border_color(ink(Token::Rule2))
            .rounded(px(4.))
            .bg(ink(Token::Paper))
            .text_color(ink(Token::Ink3)),
    )
    .child(text.into())
}

/// The ids of the server list's Choose buttons, in list order.
const SERVER_BUTTONS: [&str; 10] = [
    "reader-local-server-0",
    "reader-local-server-1",
    "reader-local-server-2",
    "reader-local-server-3",
    "reader-local-server-4",
    "reader-local-server-5",
    "reader-local-server-6",
    "reader-local-server-7",
    "reader-local-server-8",
    "reader-local-server-9",
];

fn button(id: &'static str, label: impl Into<SharedString>, h: f32) -> Stateful<Div> {
    let t = td();
    let label: SharedString = label.into();
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex_none()
        .h(px(if t { 48. } else { h }))
        .px(px(if t { 16. } else { 10. }))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(if t { 10. } else { 6. }))
        .border_1()
        .border_color(ink(Token::Rule2))
        .bg(ink(Token::Raised))
        .text_color(ink(Token::Ink))
        .font_weight(FontWeight(if t { 650. } else { 600. }))
        .text_size(px(if t { 15. } else { 12.5 }))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.bg(ink(Token::Paper3)))
        .child(
            div()
                .debug_selector({
                    let sel = label.clone();
                    move || sel.to_string()
                })
                .child(label),
        )
}

/// A control of the key field that the keyboard reaches: its own tab stop, with the ring.
fn key_stop(e: Stateful<Div>, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let r = if td() { 10. } else { 6. };
    crate::design::focus::control(e, r, false, false, true, window, cx)
}

/// Opens the key field for `p`, puts the caret in it and asks for the keyboard: focus alone
/// does not bring back a phone keyboard that was put away.
fn type_key(p: Provider, window: &mut Window, cx: &mut App) {
    let ui = cx.global_mut::<ReaderUi>();
    ui.editing = true;
    ui.key_provider = Some(p);
    let field = ui.field.clone();
    window.focus(&field.focus_handle(cx), cx);
    crate::editor::view::ask_for_keyboard(window);
}

/// The one button face of Settings › Delu AI: "Add key" on a provider row, and every other
/// button on the page. The caller makes it a control (focus, click).
pub(crate) fn page_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let t = td();
    div()
        .id(id)
        .flex_none()
        .h(px(if t { 48. } else { 30. }))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if t { 10. } else { 6. }))
        .border_1()
        .border_color(ink(Token::Rule2))
        .bg(ink(Token::Raised))
        .text_color(ink(Token::Ink))
        .font_weight(FontWeight(600.))
        .text_size(px(if t { 15. } else { 12.5 }))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|s| s.bg(ink(Token::Paper3)))
        .child(label.into())
}

/// Try again, as a real button: a tab stop with the app's focus ring and
/// Enter/Space activation (the plain `button` div above is mouse-only).
/// Shared by Settings and the tour, the two surfaces that show this part.
/// (In the tour, activating it starts a search whose bare detail then drops
/// the button; the tour layer puts focus back on the local tile — see
/// `gs_scroll_focus`.)
fn try_again_button(bare: bool, cx: &mut Context<Workspace>) -> AnyElement {
    let press = cx.listener(|w: &mut Workspace, _: &ClickEvent, _, cx| {
        w.reader_probe_local_now(cx);
        // The tour layer hands focus back to the local tile on its next
        // render (this button drops out of the bare detail while the
        // search runs); Settings has no layer to do it, and there the
        // button stays put, so the flag is only read by the tour.
        w.getting_started.tile_refocus = true;
    });
    let btn = if bare {
        crate::design::Button::outline("reader-local-retry")
            .label("Look again")
            .sized(if td() {
                crate::design::ButtonSize::Touch
            } else {
                crate::design::ButtonSize::Lg
            })
            .report_bounds()
            .on_click(press)
            .into_any_element()
    } else {
        crate::design::focus::focusable(
            page_button("reader-local-retry", "Look again"),
            if td() { 10. } else { 6. },
        )
        .report_bounds()
        .on_click(press)
        .into_any_element()
    };
    div()
        .debug_selector(|| "reader-local-retry".into())
        .child(btn)
        .into_any_element()
}

/// The one switch: the design system's focusable control (a 44 px target on a
/// phone around the same painted track), never a second mouse-only drawing.
fn switch(id: impl Into<ElementId>, on: bool) -> crate::design::focus::Focusable {
    crate::settings::switch(id, on)
}

fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(if td() { 13. } else { 12.5 }))
        .line_height(px(17.5))
        .font_weight(FontWeight(650.))
        .text_color(ink(Token::Ink3))
        .child(text.into())
}

fn glyph(name: &'static str, size: f32, c: Hsla) -> Svg {
    crate::design::icon(name, size, c)
}

/// A one-line control face: key field, model field.
fn input_face(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .h(px(if td() { 48. } else { 34. }))
        .px(px(if td() { 12. } else { 10. }))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_1()
        .border_color(ink(Token::Rule3))
        .rounded(px(if td() { 10. } else { 6. }))
        .bg(ink(Token::Raised))
        .font_family(theme::MONO_FONT)
        .text_size(px(if td() { 13.5 } else { 12.5 }))
        .text_color(ink(Token::Ink))
}

/// Where a ChatGPT plan user manages plan usage (SIWC condition, spec §4.1).
pub(crate) const MANAGE_USAGE_URL: &str = "https://chatgpt.com/settings/usage";

/// ChatGPT tier-1 privacy note (spec §4.1, `provider-terms.md` §14 consequence).
pub(crate) const CHATGPT_PRIVACY_NOTE: &str = "On personal plans, OpenAI may use what you send to improve its models unless you turn that off in ChatGPT data controls. ChatGPT and API billing are separate.";
/// OpenAI tier-1 privacy note (spec §4.2).
pub(crate) const OPENAI_PRIVACY_NOTE: &str = "Billed by OpenAI per token, separately from ChatGPT. OpenAI does not train on what you send; abuse-monitoring logs are kept up to 30 days by default.";
/// Anthropic tier-1 privacy note (spec §4.4).
pub(crate) const ANTHROPIC_PRIVACY_NOTE: &str = "Billed by Anthropic per token, separately from Claude subscriptions. Anthropic does not train on what you send through the API.";

/// Google's terms (ai.google.dev/gemini-api/terms): free and billed use differ.
pub(crate) const GOOGLE_PRIVACY_NOTE: &str = "On Google\u{2019}s free tier, Google may use what you send to improve its products, and people may read it. With billing on, it does not. Users in the EEA, UK and Switzerland need billing on.";
/// Where Google states it.
pub(crate) const GOOGLE_TERMS_URL: &str = "https://ai.google.dev/gemini-api/terms";
/// OpenRouter passes the text on (openrouter.ai/docs/guides/privacy/data-collection).
pub(crate) const OPENROUTER_PRIVACY_NOTE: &str = "Billed from your OpenRouter credit. OpenRouter passes your text to the maker of the model and does not keep it unless you turn logging on there. How long the maker keeps it depends on the model. Makers of free models may keep your text or train on it.";

/// The per-provider facts for "What leaves this device": who bills, what
/// is trained on, how long logs are kept, and where the key stays — short
/// sentences, kept in full (never shortened away).
fn provider_privacy_full_for(p: Provider, kept_in: KeptIn) -> Option<String> {
    let kept = match kept_in {
        KeptIn::Session => "Your key is kept for this session only.",
        KeptIn::Keychain => "Your key stays in your device keychain.",
        KeptIn::Unknown => {
            "Your key stays in your system keychain if there is one, and is kept for this session only if there is not."
        }
    };
    Some(match p {
        Provider::ChatGpt => format!(
            "{CHATGPT_PRIVACY_NOTE} {}",
            match kept_in {
                KeptIn::Session => "Your sign-in token is kept for this session only.",
                KeptIn::Keychain => "Your sign-in token stays in your device keychain.",
                KeptIn::Unknown => {
                    "Your sign-in token stays in your system keychain if there is one, and is kept for this session only if there is not."
                }
            }
        ),
        Provider::OpenCode => format!(
            "You bring your own OpenCode Console API key, billed per token by OpenCode. How long OpenCode and the model maker keep what you send depends on the model. Muse Ember 1.1 Free is not used for training and is retained for 30 days. {kept}"
        ),
        Provider::OpenAi => format!("{OPENAI_PRIVACY_NOTE} {kept}"),
        Provider::Google => format!("{GOOGLE_PRIVACY_NOTE} {kept}"),
        Provider::OpenRouter => format!("{OPENROUTER_PRIVACY_NOTE} {kept}"),
        Provider::Anthropic => format!(
            "{ANTHROPIC_PRIVACY_NOTE} Its abuse-monitoring logs are kept for a limited time. {kept}"
        ),
        Provider::OpenCodeGo => format!(
            "Billed by your Go plan through OpenCode. Go passes each request to the model provider that serves it. {kept}"
        ),
        _ => return None,
    })
}

/// The plan-limit fact (spec §4.1): rendered as this sentence, the Manage usage link,
/// then "in ChatGPT settings."
fn chatgpt_limit_copy() -> &'static str {
    "ChatGPT plan limit reached."
}

/// Whether the plan indicator (and its beside-it Manage usage link) shows: ChatGPT
/// chosen, connected and plan-eligible. A Free identity-only sign-in and every
/// other provider show neither.
fn using_chatgpt_plan(provider: Provider, signed_in: bool, free: bool) -> bool {
    provider == Provider::ChatGpt && signed_in && !free
}

/// The static model line for ChatGPT (spec §4.1): the plan indicator rides beside the
/// model exactly while ChatGPT is chosen, connected and plan-eligible. A Free
/// identity-only sign-in and every other provider show no indicator.
fn chatgpt_model_line(provider: Provider, signed_in: bool, free: bool, label: &str) -> String {
    if using_chatgpt_plan(provider, signed_in, free) {
        format!("{label} \u{b7} Using ChatGPT plan")
    } else {
        label.to_owned()
    }
}

/// Whether the OpenCode detail takes the alpha built-in form: only where the build
/// supplies the owner's key, and only on the Go row (the built-in key is a Go
/// key; Zen is the user's own pay-as-you-go key). Beta and release builds never
/// have it (their `builtin` stub always answers false), and the web build lists
/// no OpenCode row to show it on.
fn opencode_builtin_form(p: Provider, builtin_present: bool) -> bool {
    p == Provider::OpenCodeGo && builtin_present
}

/// The alpha migration rule (14 Dec 2026), pure so it can be tested without a
/// keychain: a library saved on the old single OpenCode row, with no key of its
/// own saved there and a built-in Go key present (personal builds
/// only — `builtin::present` is false everywhere else), moves to the Go row.
/// Someone who saved their own OpenCode key stays on Zen: that is what the old
/// row took, and their key keeps working there unchanged.
fn alpha_go_migration(
    saved: Provider,
    has_user_zen_key: bool,
    builtin_go_present: bool,
) -> Option<Provider> {
    (saved == Provider::OpenCode && !has_user_zen_key && builtin_go_present)
        .then_some(Provider::OpenCodeGo)
}

/// Applies [`alpha_go_migration`] to loaded preferences. Returns true when the
/// provider changed, so the caller saves the file back (once: afterwards the
/// saved provider is Go and the rule no longer fires).
pub(crate) fn migrate_alpha_opencode(prefs: &mut ReaderPrefs) -> bool {
    // Check before reading anything: without a built-in Go key (every shipped build)
    // the rule cannot fire, and on any other saved provider it cannot either. Reading
    // first would open a throwaway store at every prefs load and could ask the legacy
    // keychain service again for a name the shared store already asked about.
    if prefs.provider != Provider::OpenCode || !builtin::present(Provider::OpenCodeGo) {
        return false;
    }
    let user_key = prefs.key_saved(Provider::OpenCode);
    match alpha_go_migration(prefs.provider, user_key, true) {
        Some(go) => {
            prefs.pick_provider(go);
            true
        }
        None => false,
    }
}

/// The typed Not-available check (spec §4.3): `Some(model)` when a failed OpenCode read
/// refused the picked free model for this key. The refusal is decided in `delu-llm`
/// from the HTTP status and the model name in the body and carried as
/// [`delu_ai::LlmError::ModelRefused`] — never parsed out of the friendly sentence a
/// 403 used to become ("couldn't sign in"), which matched nothing and would have
/// caught busy and bad-key errors alike.
pub(crate) fn opencode_refused_free_model(
    provider: Provider,
    picked: &str,
    err: &delu_ai::LlmError,
) -> Option<String> {
    if provider != Provider::OpenCode {
        return None;
    }
    let delu_ai::LlmError::ModelRefused { model } = err else {
        return None;
    };
    let free =
        model == delu_ai::OPENCODE_DEFAULT_MODEL || model == delu_ai::OPENCODE_FREE_FLASH_MODEL;
    (free && model == picked).then(|| model.clone())
}

/// What a provider row's right side carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowRight {
    /// Nothing.
    None,
    /// This provider is in use (text with a tick, never a button).
    InUse,
    /// Connected and switchable.
    Use,
    /// ChatGPT before sign-in: opens its detail.
    SignIn,
    /// A key provider before a key: opens its detail.
    AddKey,
    /// A local server that did not answer: probe again.
    LookAgain,
    /// A local probe is running.
    Looking,
    /// A refused key: no Use; Replace key opens the detail field.
    Replace,
    /// A saved key not yet accepted: no Use; Try again rechecks it.
    TryAgain,
}

/// What is known of `p`'s key: this session's check, or else the refusal on record (from a
/// run, or from a check before a restart).
fn key_check_of(ui: &ReaderUi, prefs: &ReaderPrefs, p: Provider) -> Option<KeyCheck> {
    ui.key_checks
        .get(&p)
        .cloned()
        .or_else(|| prefs.key_refused(p).then_some(KeyCheck::Refused))
}

/// A provider tile's descriptor (under its name) and right side: the
/// beta.3 copy. Connected means ready to use, never "in use" — the
/// right side says In use only for the one provider in use. `shown` is
/// the provider's shown model (remembered pick or its list's first).
#[allow(clippy::too_many_arguments)]
fn provider_tile_copy(
    q: Provider,
    prefs: &ReaderPrefs,
    probe: LocalProbe,
    found: Option<&delu_llm::DiscoveredLocalServer>,
    keyed: bool,
    signed_in: bool,
    in_use: bool,
    nothing_in_use: bool,
    shown: &str,
    missing: bool,
    check: Option<&KeyCheck>,
) -> (String, RowRight) {
    // A failed check must not look connected: only a Works answer (or no
    // check yet, for a key saved before this session) earns the
    // Connected sub. A refused key reads "Key refused" instead.
    let failed = matches!(
        check,
        Some(
            KeyCheck::Refused
                | KeyCheck::Unconfirmed
                | KeyCheck::NoNetwork
                | KeyCheck::Unchecked
                | KeyCheck::TimedOut
                | KeyCheck::Unavailable
                | KeyCheck::Failed
        )
    ) && !builtin::present(q);
    // (Not Unreachable: a key store that did not answer says nothing about the key. The record
    // stands, the row keeps its hint and Connected, and the sentence under the open row says
    // what to do.)
    let refused = matches!(check, Some(KeyCheck::Refused)) && !builtin::present(q);
    let shown_label = q.label_for(shown);
    let connected = |label: &str| -> String {
        if label.is_empty() {
            "Saved key".to_owned()
        } else if missing {
            format!("Connected \u{b7} {label} \u{b7} not found")
        } else {
            format!("Connected \u{b7} {label}")
        }
    };
    let sub: String = match q {
        Provider::NotConnected => "No provider connected".into(),
        #[cfg(feature = "dev-proxy")]
        p if p.is_dev_proxy() => "Real API through the dev proxy".into(),
        Provider::Ollama => "Ollama".into(),
        Provider::LmStudio => "LM Studio".into(),
        Provider::OnThisComputer => match found {
            Some(f) if f.models.is_empty() => {
                let label = f.kind.app_name().unwrap_or("your own server");
                if f.online.is_empty() {
                    format!("{label} \u{b7} no models")
                } else {
                    format!("{label} \u{b7} online models only")
                }
            }
            Some(f) => {
                let label = f.kind.app_name().unwrap_or("your own server");
                if in_use || !nothing_in_use {
                    if missing {
                        format!("{label} \u{b7} {shown_label} \u{b7} not found")
                    } else {
                        format!("{label} \u{b7} {shown_label}")
                    }
                } else {
                    format!("{label} is ready")
                }
            }
            None if probe == LocalProbe::Probing => {
                "Looking for Ollama or LM Studio\u{2026}".into()
            }
            None if probe == LocalProbe::Listed => "Choose which app to use".into(),
            None => {
                let _ = prefs;
                "Ollama or LM Studio".into()
            }
        },
        _ if refused && keyed => "Key refused".into(),
        Provider::ChatGpt if signed_in => connected(&shown_label),
        Provider::ChatGpt => "Sign in with your ChatGPT plan".into(),
        Provider::OpenAi | Provider::Anthropic | Provider::Google | Provider::OpenRouter
            if !keyed || failed =>
        {
            "Your own API key".into()
        }
        Provider::OpenCode if (!keyed || failed) && !builtin::present(q) => {
            "Your own key, pay as you go".into()
        }
        Provider::OpenCodeGo if (!keyed || failed) && !builtin::present(q) => "Your Go plan".into(),
        _ if keyed && !failed => connected(&shown_label),
        _ if keyed => "Saved key".into(),
        Provider::OpenAi | Provider::Anthropic | Provider::Google | Provider::OpenRouter => {
            "Your own API key".into()
        }
        Provider::OpenCode => "Your own key, pay as you go".into(),
        Provider::OpenCodeGo => "Your Go plan".into(),
        _ => "No key yet".into(),
    };
    let right = if in_use {
        RowRight::InUse
    } else {
        match q {
            Provider::NotConnected => RowRight::None,
            #[cfg(feature = "dev-proxy")]
            p if p.is_dev_proxy() => RowRight::Use,
            Provider::OnThisComputer => {
                let settled_found = found.is_some_and(|f| !f.models.is_empty());
                if settled_found {
                    RowRight::Use
                } else if probe == LocalProbe::Probing {
                    RowRight::Looking
                } else if probe == LocalProbe::NotFound
                    || found.is_some_and(|f| f.models.is_empty())
                {
                    RowRight::LookAgain
                } else {
                    RowRight::None
                }
            }
            Provider::Ollama | Provider::LmStudio => RowRight::None,
            Provider::ChatGpt if signed_in => RowRight::Use,
            Provider::ChatGpt => RowRight::SignIn,
            // A refused key has no Use: Replace key. A key whose check could not
            // finish says Try again. Every other saved key is ready, as its row
            // says (Connected), and Use needs nothing more than the record: a
            // check that never ran (the key store is read only when a key is
            // about to be used) must not leave a Connected row with Try again.
            _ if refused => RowRight::Replace,
            _ if builtin::present(q) => RowRight::Use,
            _ if keyed && failed => RowRight::TryAgain,
            _ if keyed => RowRight::Use,
            _ => RowRight::AddKey,
        }
    };
    (sub, right)
}
impl Workspace {
    /// Esc inside Settings, one layer at a time: a page on a phone goes to the page list, and the
    /// tablet portrait's section list closes. False when nothing is above Settings, so Esc then
    /// leaves it (navigation spec 9.2, 6.4). The page-level chevron means only this; the close
    /// means only leaving, and the two are never one control.
    pub(crate) fn settings_esc_layer(&mut self, cx: &mut Context<Self>) -> bool {
        let layout = delu_mobile::metrics::current();
        if layout == Layout::Compact && !phone_list_open(cx) {
            // the page's entry in the browser's history goes back too, so Back and Esc agree
            #[cfg(target_family = "wasm")]
            {
                if self.web_settings_list(cx) {
                    return true;
                }
                self.web_apply_settings_hash("#/settings", cx);
            }
            set_phone_list(true, cx);
            cx.notify();
            return true;
        }
        if pages_popup_open(cx) {
            close_pages_popup(cx);
            cx.notify();
            return true;
        }
        false
    }

    /// The settings window's section list (design: 248 px, "Settings" label, rows of 28 px).
    pub(crate) fn settings_nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.settings_page;
        let t = td();
        let top = delu_mobile::env(cx).safe.top;
        // the header owns the toggle while the column is open; built before the rows so the
        // listeners' borrow of `cx` does not overlap
        let head = div()
            .h(px(top + crate::shell::chrome::bar_h()))
            .flex_none()
            .flex()
            .items_end()
            .title_bar()
            .child(
                div()
                    .h(px(crate::shell::chrome::bar_h()))
                    .flex()
                    .items_center()
                    .pl(px((crate::design::chrome::leading_inset() - 8.).max(0.)))
                    .child(crate::shell::chrome::sidebar_toggle(
                        self,
                        crate::shell::chrome::Toggle::SettingsSections,
                        cx,
                    )),
            );
        let rows = crate::settings::NAV.iter().flatten().map(|&page| {
            let on = page == current;
            div()
                .id(SharedString::from(format!("settings-nav-{page:?}")))
                .debug_selector(move || format!("settings-nav-{page:?}"))
                .h(px(if t { 44. } else { 28. }))
                .px(px(if t { 12. } else { 8. }))
                .flex()
                .items_center()
                .rounded(px(if t { 10. } else { 6. }))
                .font_family(theme::UI_FONT)
                .text_size(px(if t { 15. } else { 13. }))
                .line_height(px(18.))
                .whitespace_nowrap()
                .cursor_pointer()
                .text_color(if on {
                    ink(Token::Ink)
                } else {
                    ink(Token::Ink2)
                })
                .when(on, |d| {
                    d.bg(ink(Token::Paper3)).font_weight(FontWeight(650.))
                })
                .when(!on, |d| d.hover(|s| s.bg(ink(Token::Paper3))))
                .child(page.title_en())
                .on_click(cx.listener(move |w, _, _, cx| w.open_settings(page, cx)))
        });
        div()
            .w(px(crate::settings::nav_w()))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(ink(Token::Paper2))
            .round_window_left()
            .border_r_1()
            .border_color(ink(Token::Rule))
            .pl(px(8. + delu_mobile::insets::safe().left))
            .pr(px(8.))
            .font_family(theme::UI_FONT)
            .child(head)
            .child(
                div()
                    .pt(px(14.))
                    .pb(px(6.))
                    .pl(px(if t { 12. } else { 8. }))
                    .text_size(px(if t { 13. } else { 12. }))
                    .line_height(px(16.8))
                    .font_weight(FontWeight(600.))
                    .text_color(ink(Token::Ink3))
                    .child("Settings"),
            )
            .child(div().flex().flex_col().gap(px(1.)).children(rows))
            .child(div().flex_1())
            .child(
                // About is the column's footer row, not one of the pages
                // (ux-simplify slice 10); it stays a route of its own.
                div()
                    .id("settings-nav-About")
                    .debug_selector(|| "settings-nav-About".to_string())
                    .h(px(if t { 44. } else { 28. }))
                    .px(px(if t { 12. } else { 8. }))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(if t { 10. } else { 6. }))
                    .font_family(theme::UI_FONT)
                    .text_size(px(if t { 15. } else { 13. }))
                    .line_height(px(18.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(if current == crate::settings::Page::About {
                        ink(Token::Ink)
                    } else {
                        ink(Token::Ink2)
                    })
                    .when(current == crate::settings::Page::About, |d| {
                        d.bg(ink(Token::Paper3)).font_weight(FontWeight(650.))
                    })
                    .when(current != crate::settings::Page::About, |d| {
                        d.hover(|s| s.bg(ink(Token::Paper3)))
                    })
                    .child(crate::settings::Page::About.title_en())
                    .on_click(
                        cx.listener(|w, _, _, cx| {
                            w.open_settings(crate::settings::Page::About, cx)
                        }),
                    ),
            )
            .child(div().h(px(8.)).flex_none())
            .into_any_element()
    }

    /// The one way out of Settings (owner, 14 Dec 2026): a labelled
    /// "Back to note" ("Back" from any other page) at the top left of the page bar. No Done button, no
    /// title-bar ✕ (that reads as closing the window); Esc does the same.
    /// Keeps the `settings-close` debug id the render tests drive.
    pub(crate) fn settings_back_button(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = td();
        let name = self.back_name();
        let label = self.settings_back_label();
        let back = div()
            .id("settings-close")
            .debug_selector(|| "settings-close".into())
            .debug_selector(|| "settings-close".to_string())
            .no_drag()
            .h(px(crate::shell::chrome::target()))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(10.))
            .cursor_pointer()
            .hover(|s| s.bg(ink(Token::Paper3)))
            .active(|s| s.top(px(1.)))
            .child(glyph("chevron-left", 16., ink(Token::Ink3)))
            // at a large system text size the label would push the page's name off the bar: the
            // chevron stands alone (its tip and aria label still say where it goes)
            .when(crate::themes::system_text_scale() < 1.5, |d| {
                d.aria_label(label).child(
                    div()
                        .whitespace_nowrap()
                        .text_size(px(if t { 15. } else { 13. }))
                        .font_weight(FontWeight(600.))
                        .child(label),
                )
            })
            .tip(&format!("Back to {name}"), Some("Esc"))
            .on_click(cx.listener(|w, _, window, cx| w.close_surface(window, cx)));
        // after the yes, or Not now, on the way through Set up it takes the keys (§5.3)
        let back = if self.gx.line.from_set_up() {
            crate::design::focus::control(back, 10., false, false, false, window, cx)
        } else {
            back
        };
        if self.gx.line.focus_back.take() {
            let handle = crate::design::focus::handle(&"settings-close".into(), window, cx);
            window.on_next_frame(move |window, cx| window.focus(&handle, cx));
        }
        back.into_any_element()
    }

    /// The bar over a Settings page: the shared leading cluster, the crumb and the close, on
    /// every layout (DESIGN.md 10b, "One rule for every full-page view").
    pub(crate) fn settings_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use crate::shell::chrome::{self, Toggle};
        let env = delu_mobile::env(cx);
        let layout = env.layout;
        let phone = layout.phone();
        let list = phone && phone_list_open(cx);
        // the tablet portrait's section list is a popup under the bar; the phone's is its own screen
        let popup_open = !phone && layout == Layout::Overlay && pages_popup_open(cx);
        let pages = popup_open.then(|| {
            let row_h = if delu_mobile::touch_targets() {
                44.
            } else {
                36.
            };
            // The pages, then About last (the footer row's popup shape).
            let rows = crate::settings::NAV
                .iter()
                .flatten()
                .copied()
                .chain(std::iter::once(crate::settings::Page::About))
                .map(|page| {
                    div()
                        .id(SharedString::from(format!("settings-page-{page:?}")))
                        .h(px(row_h))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .text_size(px(if delu_mobile::touch_targets() {
                            15.5
                        } else {
                            13.5
                        }))
                        .text_color(ink(Token::Ink))
                        .when(page == self.settings_page, |d| {
                            d.bg(ink(Token::Paper3)).font_weight(FontWeight(650.))
                        })
                        .child(page.title_en())
                        .on_click(cx.listener(move |w, _, _, cx| {
                            cx.set_global(PagesOpen(false));
                            w.open_settings(page, cx);
                        }))
                });
            deferred(
                div()
                    .absolute()
                    .top(px(chrome::bar_h()))
                    .left(px(12.))
                    .w(px(320.))
                    .p(px(6.))
                    .bg(ink(Token::Raised))
                    .border_1()
                    .border_color(ink(Token::Rule2))
                    .rounded(px(12.))
                    .shadow(crate::design::shadow::pop())
                    .occlude()
                    .children(rows),
            )
            .with_priority(2)
        });
        // The phone's list has no page to name, so its first control is the sidebar toggle; a
        // phone page keeps the design's named "‹ Settings" back (DESIGN.md 10b).
        let toggle = (!chrome::sidebar_owns_toggle() && !(phone && !list))
            .then_some(Toggle::SettingsSections);
        // The bar's pair and title glide by the bar's own delta while the section column moves,
        // so no frame paints them at the window's edge or inside the traffic lights, and they
        // land where they sit once the column is gone (`chrome::bar_move`). The column's own
        // header keeps the toggle: it is drawn inside the panel, at the panel's inset.
        let (_, group_dx) = chrome::bar_move(toggle.is_some());
        let leading = if phone && !list {
            let name = "Settings".to_string();
            div()
                .flex_none()
                .child(
                    div()
                        .id("settings-back")
                        .debug_selector(|| "settings-back".to_string())
                        .no_drag()
                        .h(px(chrome::target()))
                        .min_w_0()
                        .pr(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(10.))
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(chrome::target()))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(glyph("chevron-left", 20., ink(Token::Ink))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(if delu_mobile::touch_targets() {
                                    14.5
                                } else {
                                    13.
                                }))
                                .font_weight(FontWeight(600.))
                                .text_color(ink(Token::Ink))
                                .child(name),
                        )
                        .on_click(cx.listener(move |w, _, _window, cx| {
                            #[cfg(not(target_family = "wasm"))]
                            let _ = &w;
                            // a page pushed from the list goes back to it in the browser's
                            // history too (QA 49 D1); a deep link's page only moves the address
                            #[cfg(target_family = "wasm")]
                            {
                                if w.web_settings_list(cx) {
                                    return;
                                }
                                w.web_apply_settings_hash("#/settings", cx);
                            }
                            set_phone_list(true, cx);
                            cx.notify();
                        })),
                )
                .child(div().flex_none().w(px(chrome::TITLE_GAP)))
                .into_any_element()
        } else if phone {
            // The phone list keeps the sidebar toggle in its one place
            // (DESIGN.md: the toggle never moves between screens); the
            // one exit, Back to note, sits beside it. A page's leading
            // control above goes back to this list.
            div()
                .flex()
                .items_center()
                .gap(chrome::gap())
                .child(chrome::leading(self, toggle, false, false, group_dx, cx))
                .child(self.settings_back_button(window, cx))
                .into_any_element()
        } else {
            chrome::leading(self, toggle, !phone, true, group_dx, cx).into_any_element()
        };
        // a phone's screens have their name as the heading below, once
        let title = if phone {
            div().flex_1()
        } else {
            chrome::crumb()
                .child(chrome::crumb_word("Settings"))
                .child(chrome::crumb_sep())
                .child(chrome::crumb_title(self.settings_page.title_en()))
        };
        div()
            .flex_none()
            .relative()
            .children(pages)
            .border_b_1()
            .border_color(ink(if phone { Token::Paper2 } else { Token::Rule }))
            .font_family(theme::UI_FONT)
            .child(
                div()
                    .h(px(chrome::bar_h()))
                    .pl(chrome::lead())
                    .pr(chrome::bar_pr())
                    .flex()
                    .items_center()
                    .gap(chrome::gap())
                    .title_bar()
                    .child(chrome::by(group_dx, leading))
                    .when(!phone, |d| {
                        d.child(chrome::by(group_dx, self.settings_back_button(window, cx)))
                    })
                    .child(chrome::by(group_dx, title))
                    .child(div().flex_1())
                    // from Set up, a phone's page has Back to note at the top as well (§5.3);
                    // the list of pages has it beside the sidebar toggle already
                    .when(phone && !list && self.gx.line.from_set_up(), |d| {
                        d.child(self.settings_back_button(window, cx))
                    }),
            )
            .into_any_element()
    }

    /// The phone's list of Settings pages: "‹ place", the title, one row per page with its chevron
    /// (design/navigation/phone-settings.png). A row opens the page; the chevron of the bar then
    /// reads "‹ Settings".
    pub(crate) fn phone_settings_list(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The pages, then About as the list's last row (the column
        // footer's phone shape; ux-simplify slice 10).
        let mut pages: Vec<_> = crate::settings::NAV.iter().flatten().copied().collect();
        pages.push(crate::settings::Page::About);
        let last = pages.len().saturating_sub(1);
        let rows: Vec<_> = pages
            .into_iter()
            .enumerate()
            .map(|(i, page)| {
                let row = div()
                    .id(SharedString::from(format!("settings-list-{page:?}")))
                    .h(px(44.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_color(ink(Token::Rule))
                    .when(i < last, |d| d.border_b_1())
                    .cursor_pointer()
                    .text_size(px(16.))
                    .text_color(ink(Token::Ink))
                    .child(page.title_en())
                    .child(glyph("chevron-right", 18., ink(Token::Ink3)))
                    .on_click(cx.listener(move |w, _, _, cx| w.open_settings(page, cx)));
                // tests: each row's drawn bounds, for the tap-centre check (UI audit F01)
                row.when(cfg!(test), move |d| {
                    d.debug_selector(move || format!("settings-list-row-{page:?}"))
                })
            })
            .collect();
        let bar = self.settings_bar(window, cx);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme::Theme::bg_body())
            .round_page()
            .font_family(theme::UI_FONT)
            // tests: the phone's list of pages, not one page
            .when(cfg!(test), |d| {
                d.debug_selector(|| "settings-phone-list".into())
            })
            .child(bar)
            .child(
                div()
                    .id("settings-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .child(
                        div()
                            .pt(px(6.))
                            .pb(px(12.))
                            .text_size(px(28.))
                            .line_height(px(31.))
                            .font_weight(FontWeight(750.))
                            .text_color(ink(Token::Ink))
                            .child("Settings"),
                    )
                    .children(rows)
                    // the last row scrolls clear of the navigation bar
                    .child(div().flex_none().h(px(delu_mobile::insets::page_foot(0.)))),
            )
            .into_any_element()
    }

    /// Settings on the Delu page; with `key`, the chosen provider's key field is open and has the caret
    /// (Check me without a key asks for it here).
    pub(crate) fn open_reader_settings(
        &mut self,
        key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(crate::settings::Page::Reader, cx);
        if key {
            ensure_ui(cx);
            let provider = {
                let prefs_now = crate::settings::prefs().reader;
                let viewed = viewed_provider(cx, &prefs_now);
                // The field under a Free ChatGPT sign-in is OpenAI's: it
                // opens for OpenAI there too, never for ChatGPT itself.
                if viewed == Provider::ChatGpt
                    && prefs_now.chatgpt_account().is_some()
                    && prefs_now.chatgpt_is_free()
                {
                    Provider::OpenAi
                } else {
                    viewed
                }
            };
            cx.global_mut::<ReaderUi>().removing = false;
            type_key(provider, window, cx);
        }
        cx.notify();
    }

    /// The line under the sentence: only what the page does not already
    /// show. Cloud fine is only the "What leaves this device" link;
    /// local fine, which server the paragraphs go to; a missing model gets no
    /// line at all (the model menu says it), only Look again.
    fn reader_status_line(
        &self,
        prefs: &ReaderPrefs,
        in_use: Option<Provider>,
        state: StatusState,
        held: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(u) = in_use else {
            // Nothing in use: the sentence carries the heading; this line
            // says what that means, or that a found server is ready to Use.
            let text = match local_found_for(cx, Provider::OnThisComputer) {
                Some(f) if !f.models.is_empty() => format!(
                    "{} is ready on this computer.",
                    sentence_provider_name(Provider::OnThisComputer, prefs, Some(&f))
                ),
                _ => "Choose a provider. Until then, nothing is sent.".to_owned(),
            };
            return div()
                .id("reader-status-line")
                .debug_selector(|| "reader-status-line".into())
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(10.))
                .text_size(px(if td() { 13. } else { 12.5 }))
                .line_height(px(18.))
                .text_color(ink(Token::Ink2))
                .child(row_text(text))
                .into_any_element();
        };
        let found = local_found_for(cx, u);
        let sname = sentence_provider_name(u, prefs, found.as_ref());
        let radius = if td() { 10. } else { 6. };
        let look_again = crate::design::focus::focusable(
            page_button("reader-status-again", "Look again")
                .debug_selector(|| "reader-status-again".into()),
            radius,
        )
        .on_click(cx.listener(|w, _, _, cx| {
            w.reader_probe_local_now(cx);
        }));
        let leaves = crate::design::focus::focusable(
            page_button("reader-status-leaves", "What leaves this device")
                .debug_selector(|| "reader-status-leaves".into()),
            radius,
        )
        .on_click(cx.listener(|_, _, _, cx| {
            let ui = cx.global_mut::<ReaderUi>();
            ui.advanced_open = true;
            ui.focus_leaves = true;
            cx.notify();
        }));
        let body: AnyElement = match state {
            StatusState::Refused => div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(10.))
                .child(
                    row_text(format!("{sname} refused your key."))
                        .font_weight(FontWeight(650.))
                        .text_color(ink(Token::Ink)),
                )
                .child(
                    crate::design::focus::focusable(
                        page_button("reader-status-replace", "Replace key")
                            .debug_selector(|| "reader-status-replace".into()),
                        radius,
                    )
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let ui = cx.global_mut::<ReaderUi>();
                        ui.viewed = Some(u);
                        ui.removing = false;
                        type_key(u, window, cx);
                        cx.notify();
                    })),
                )
                .into_any_element(),
            StatusState::NotRunning => div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(10.))
                .child(
                    row_text(say::closed(&sname))
                        .font_weight(FontWeight(650.))
                        .text_color(ink(Token::Ink)),
                )
                .child(look_again)
                .into_any_element(),
            StatusState::Missing => {
                let saved = prefs.remembered_model(u).to_owned();
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(row_text(say::not_listed(&saved, &sname)))
                    .child(look_again)
                    .into_any_element()
            }
            // Offline too: with no yes yet, coming back online checks nothing.
            StatusState::Fine | StatusState::Offline if held => div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(10.))
                .child(row_text(say::PERMISSION))
                .child(
                    crate::design::focus::focusable(
                        page_button("reader-status-review", "Review")
                            .debug_selector(|| "reader-status-review".into()),
                        radius,
                    )
                    .on_click(cx.listener(|_, _, _, cx| crate::delu_consent::review(cx))),
                )
                .into_any_element(),
            StatusState::Offline => {
                row_text("You're offline. Delu checks again when you're back.").into_any_element()
            }
            StatusState::Fine if u.is_local() => {
                // A named address on another machine is never called "on
                // this computer": it gets the cloud line with its own name.
                let custom_remote = matches!(
                    u.kind_in(prefs),
                    Some(delu_ai::ProviderKind::OpenAiCompatible { .. })
                );
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(if custom_remote {
                        row_text(format!("It sends the paragraphs it checks to {sname}."))
                    } else {
                        row_text(format!(
                            "It sends the paragraphs it checks to {sname}, on this computer."
                        ))
                    })
                    .child(leaves)
                    .into_any_element()
            }
            StatusState::Fine => div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(10.))
                .child(row_text(format!(
                    "It sends the paragraphs it checks to {sname}."
                )))
                .child(leaves)
                .into_any_element(),
        };
        div()
            .id("reader-status-line")
            .debug_selector(|| "reader-status-line".into())
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(10.))
            .text_size(px(if td() { 13. } else { 12.5 }))
            .line_height(px(18.))
            .text_color(ink(Token::Ink2))
            // The body row may shrink to the line: its own minimum would be
            // its widest text whole (see `row_text`).
            .child(div().min_w_0().w_full().child(body))
            .into_any_element()
    }

    /// The "Delu AI" page body: one sentence, the always-open provider
    /// list (a row's detail under the row), then what Delu does when it
    /// checks. Looking never switches; Use does.
    pub(crate) fn reader_page(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        ensure_ui(cx);
        let prefs = crate::settings::prefs().reader;
        let signed_in = prefs.chatgpt_account().is_some();
        let (secrets, model_open, advanced) = {
            let ui = cx.global::<ReaderUi>();
            (ui.secrets.clone(), ui.model_open, ui.advanced_open)
        };
        // Opening this page (or looking at the local row) looks once for a
        // server on this computer; the state flips synchronously here so
        // a re-render cannot spawn a second probe.
        self.reader_look_for_keyring(cx);
        if let Some(generation) = begin_local_probe_if_due(cx) {
            let ws = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let _ = ws.update(cx, |w, cx| w.spawn_local_probe(generation, cx));
            })
            .detach();
        }
        let in_use_p = in_use_provider(&prefs);
        let state = status_state(cx, &prefs, in_use_p);
        let held = settings_consent_held(&prefs);
        let layout = delu_mobile::metrics::current();
        let narrow_medium = layout == Layout::Overlay
            && f32::from(crate::window_frame::content(window).size.width)
                < delu_mobile::TWO_COLUMN_MIN;
        let compact = layout == Layout::Compact || narrow_medium;
        let t = td();
        let heading = div()
            .child(
                div()
                    .font_weight(FontWeight(750.))
                    .text_size(px(if compact { 26. } else { 28. }))
                    .line_height(px(if compact { 28.6 } else { 30.8 }))
                    .text_color(ink(Token::Ink))
                    .child(crate::settings::Page::Reader.title_en()),
            )
            .child(
                div()
                    .mt(px(6.))
                    .max_w(px(620.))
                    .text_size(px(14.5))
                    .line_height(px(20.3))
                    .text_color(ink(Token::Ink2))
                    .child("Delu asks questions about your writing. It never writes for you."),
            );
        // The sentence: the provider in use as plain bold text (never a
        // control, never a Tab stop); only the model has a menu.
        let worried = matches!(
            state,
            StatusState::Refused | StatusState::NotRunning | StatusState::Missing
        );
        let mark = glyph(
            if worried {
                "delu-mark-error"
            } else {
                "delu-mark"
            },
            22.,
            ink(Token::Ink),
        );
        let (sentence_inner, sentence_text): (AnyElement, String) = match in_use_p {
            Some(u) => {
                let text = in_use_sentence(cx, &prefs).unwrap_or_default();
                (
                    self.delu_uses_line(u, &prefs, mark, (19., 25.), model_open, window, cx),
                    text,
                )
            }
            None => (
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(mark)
                    .child(div().flex_1().min_w_0().child("No AI set up yet"))
                    .into_any_element(),
                "No AI set up yet".to_owned(),
            ),
        };
        // The whole sentence is one debug text (its aria label), so tests
        // and probes can find it by the words it reads.
        let sentence_inner = div()
            .debug_selector({
                let t = sentence_text.clone();
                move || t
            })
            .child(sentence_inner)
            .into_any_element();
        let sentence_key = format!("reader-sentence-{in_use_p:?}");
        let sentence = div()
            .id("reader-sentence")
            .debug_selector(|| "reader-sentence".into())
            .holds(&sentence_focus_handle(window, cx))
            .role(Role::Paragraph)
            .aria_label(SharedString::from(sentence_text))
            .when(in_use_p.is_none(), |d| {
                d.text_size(px(20.))
                    .line_height(px(27.))
                    .font_weight(FontWeight(750.))
                    .text_color(ink(Token::Ink))
            })
            .child(
                crate::design::motion::arrive(sentence_key, sentence_inner)
                    .from(0., 6.)
                    .over(crate::design::motion::SHORT),
            )
            .into_any_element();
        let status = self.reader_status_line(&prefs, in_use_p, state, held, cx);
        let mut order: Vec<Provider> = Provider::listed(dev_options(&prefs)).collect();
        if let Some(hidden) = Provider::saved_hidden_row(&prefs, &order) {
            order.push(hidden);
        }
        if td() {
            order.sort_by_key(|q| q.is_dev_proxy());
        }
        let rows: Vec<AnyElement> = order
            .into_iter()
            .map(|q| self.provider_row(q, &prefs, &secrets, signed_in, false, window, cx))
            .collect();
        let keyed_in_use = in_use_p.is_some_and(|u| u.is_remote());
        let shape = crate::delu_ai_page::PageShape {
            ai: in_use_p.is_some(),
            compact,
            narrow: f32::from(crate::window_frame::content(window).size.width) < 900.,
            providers: sentence_focus_handle(window, cx),
        };
        let stopped = self.spent_to_the_limit(in_use_p);
        let nothing = prefs.daily_cap_cents == 0;
        // The notice speaks of reading again and of Check me: neither happens with questions off.
        // The line under "When Delu checks" still says comparing is paused.
        let notice = (stopped && prefs.questions_enabled).then(|| self.stopped_notice(nothing, cx));
        let rows_group = self.ai_rows(&shape, cx);
        // Why the choice of when cannot be changed right now. It serves both AI rows, so
        // either one being on keeps it usable.
        let agree = crate::delu_ai_rows::agree_on(&crate::settings::prefs());
        let when_held = if in_use_p.is_none() {
            Some("Needs an AI. Find similar notes works without one.")
        } else if !prefs.questions_enabled && !agree {
            Some("Turn on either choice above to choose when.")
        } else if stopped && nothing {
            Some("Paused until you raise the limit.")
        } else if stopped {
            Some("Paused until tomorrow, or until you raise the limit.")
        } else {
            None
        };
        let when = self.when_it_reads(&prefs, held, when_held, cx);
        let daily = self.daily_group(&prefs, in_use_p, compact, window, cx);
        let folders = self.skipped_folders(compact, window, cx);
        let advanced_row = self.advanced_row(compact, window, cx);
        let single = advanced.then(|| self.single_features(shape.ai, cx));
        let looks = advanced.then(|| self.what_it_looks_for(&prefs, held, keyed_in_use, cx));
        let caps = advanced.then(|| self.reader_caps(&prefs, window, cx));
        // Where the block is drawn, when "What leaves this device" asked for it.
        let leaves_at = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
        let privacy =
            advanced.then(|| self.privacy_block(&prefs, &secrets, leaves_at.clone(), window, cx));
        // A switch that landed off-screen (a check answer, a probe) and a
        // "What leaves this device" ask put focus where the change is.
        let (focus_sentence, focus_leaves) = {
            let ui = cx.global_mut::<ReaderUi>();
            (
                std::mem::take(&mut ui.focus_sentence),
                std::mem::take(&mut ui.focus_leaves),
            )
        };
        if focus_sentence {
            let h = sentence_focus_handle(window, cx);
            window.on_next_frame(move |w, cx| w.focus(&h, cx));
        }
        let reader_scroll = crate::design::scroll::handle("reader-page");
        if focus_leaves {
            let h = leaves_focus_handle(window, cx);
            let scroll = reader_scroll.clone();
            // The block is far down the page: once it is drawn, the page goes to it. Once, so
            // the page still scrolls by hand afterwards.
            window.on_next_frame(move |w, cx| {
                w.focus(&h, cx);
                crate::design::focus::scroll_into_view(&scroll, leaves_at.get());
                w.refresh();
            });
        }
        // Set up from the Connections list lands on the first provider (§5.3).
        if self.gx.line.focus_providers.take() {
            let top = sentence_focus_handle(window, cx);
            window.on_next_frame(move |window, cx| {
                window.focus(&top, cx);
                window.focus_next(cx);
                crate::design::focus::show(window);
            });
        }
        // A Tab stop below the fold scrolls the page just enough to show it
        // whole, so its ring is never off-screen.
        scroll_focused_into_view(&reader_scroll, window, cx);
        reveal_field_above_keyboard(&self.revealed_field, &reader_scroll, window, cx);
        let check = div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(rows_group)
            .child(when)
            .child(daily)
            .child(folders)
            .child(advanced_row)
            .children(single)
            .children(looks)
            .children(caps)
            .children(privacy);
        div()
            .id("reader-page")
            .debug_selector(|| "reader-page".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&reader_scroll)
            .child(crate::design::scroll::bar_corners_sticky(
                "reader-page",
                &reader_scroll,
                0.,
                crate::design::scroll::window_r(),
            ))
            .font_family(theme::UI_FONT)
            .text_color(ink(Token::Ink))
            .px(px(if compact { 20. } else { 32. }))
            .pt(px(if compact {
                3.
            } else if t {
                18.
            } else {
                26.
            }))
            .pb(px(delu_mobile::insets::page_foot(24.)))
            .child(
                div()
                    .debug_selector(|| "reader-column".into())
                    .max_w(px(620.))
                    .mx(px(0.))
                    .flex()
                    .flex_col()
                    .child(heading)
                    .children(notice.map(|n| div().mt(px(16.)).child(n)))
                    .child(div().mt(px(22.)).child(sentence))
                    .child(div().mt(px(10.)).child(status))
                    .child(div().mt(px(22.)).child(crate::design::focus::Roving::new(
                        "reader-connect",
                        div().flex().flex_col().gap(px(2.)).children(rows),
                    )))
                    .child(div().mt(px(28.)).child(check)),
            )
            .into_any_element()
    }

    /// "What leaves this device": four short rows, no card (design §4.4). The host is named, and a
    /// held provider says so before anything is sent.
    fn privacy_block(
        &self,
        prefs: &ReaderPrefs,
        secrets: &Secrets,
        at: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = effective_provider(prefs);
        // Every line follows the provider in use, never one only looked at.
        // Verified against the send paths: a critique run sends the whole
        // note plus up to five earlier passages (cloud only); Argue back
        // sends the note's title and body with the author's reply; Graph
        // checks send passages from the two notes compared.
        let in_use = in_use_provider(prefs);
        let mut lines: Vec<String> = Vec::new();
        match in_use {
            None => lines.push("Nothing is sent.".to_owned()),
            Some(u) if u.is_local() => {
                if u.saved_custom_refused(prefs) {
                    lines.push("Nothing is sent. That address was refused.".to_owned());
                } else {
                    match u.kind_in(prefs) {
                        Some(delu_ai::ProviderKind::Ollama) => lines.push(
                            "The paragraphs Delu checks go to Ollama, on this computer.".to_owned(),
                        ),
                        Some(delu_ai::ProviderKind::LmStudio) => lines.push(
                            "The paragraphs Delu checks go to LM Studio, on this computer."
                                .to_owned(),
                        ),
                        Some(delu_ai::ProviderKind::OpenAiCompatible { .. }) => {
                            lines.push(format!(
                                "The paragraphs Delu checks go to your own server at {}.",
                                u.local_address_in(prefs)
                            ))
                        }
                        _ => lines.push("Nothing is sent.".to_owned()),
                    }
                }
            }
            Some(u) => {
                let short = match u {
                    Provider::ChatGpt => "OpenAI",
                    _ if u.is_dev_proxy() => u.proxy_for().map_or_else(|| u.name(), |q| q.name()),
                    _ => u.name(),
                };
                lines.push(                format!(
                    "The note you are writing, and up to five short passages from earlier notes, go to {} ({}).",
                    u.disclosure_name(),
                    u.send_host()
                ));
                lines.push(format!(
                    "When you Argue back, your reply and Delu's note go to {short} too. Comparing similar notes sends passages from the two notes."
                ));
                lines.push(if u.caps().auth == Auth::SignIn {
                    format!("Your sign-in token goes only to {short}.")
                } else if u.is_dev_proxy() {
                    u.key_line_for(secrets.kept_in())
                } else {
                    format!("Your key goes only to {short}.")
                });
                lines.push(
                    "Your own comments, highlights, search index and graph stay on this device."
                        .to_owned(),
                );
            }
        }
        let block = div()
            .holds(&leaves_focus_handle(window, cx))
            .id("reader-privacy-block")
            .debug_selector(|| "reader-privacy-block".into())
            .relative()
            .child(
                canvas(move |b, _, _| at.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .mt(px(18.))
            .pt(px(14.))
            .border_t_1()
            .border_color(ink(Token::Rule))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(if td() { 13. } else { 12.5 }))
            .line_height(px(if td() { 19. } else { 18. }))
            .text_color(ink(Token::Ink2))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.8))
                    .font_weight(FontWeight(650.))
                    .text_color(ink(Token::Ink3))
                    .child("What leaves this device"),
            )
            .children(lines.into_iter().map(|l| {
                div()
                    .debug_selector({
                        let t = l.clone();
                        move || t
                    })
                    .child(l)
                    .into_any_element()
            }))
            .children(
                in_use
                    .filter(|u| u.is_remote())
                    .and_then(|u| provider_privacy_full_for(u, secrets.kept_in()))
                    .map(|l| {
                        div()
                            .debug_selector({
                                let t = l.clone();
                                move || t
                            })
                            .child(l)
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(
                        crate::design::focus::control(
                            div()
                                .id("privacy-guide")
                                .debug_selector(|| "privacy-guide".into())
                                .text_size(px(12.5))
                                .font_weight(FontWeight(650.))
                                .text_color(ink(Token::Ink))
                                .cursor_pointer()
                                .child("Network and privacy"),
                            4.,
                            false,
                            false,
                            true,
                            window,
                            cx,
                        )
                        .on_click(cx.listener(|w, _, window, cx| w.open_network_guide(window, cx))),
                    )
                    .children((in_use == Some(Provider::Google)).then(|| {
                        crate::design::focus::control(
                            div()
                                .id("privacy-google-terms")
                                .debug_selector(|| "privacy-google-terms".into())
                                .text_size(px(12.5))
                                .font_weight(FontWeight(650.))
                                .text_color(ink(Token::Ink))
                                .cursor_pointer()
                                .child("Google\u{2019}s terms"),
                            4.,
                            false,
                            false,
                            true,
                            window,
                            cx,
                        )
                        .on_click(cx.listener(|_, _, _, cx| cx.open_url(GOOGLE_TERMS_URL)))
                    }))
                    .children(
                        (p != Provider::NotConnected && prefs.is_confirmed()).then(|| {
                            crate::design::focus::control(
                                div()
                                    .id("privacy-forget")
                                    .debug_selector(|| "privacy-forget".into())
                                    .text_size(px(12.5))
                                    .text_color(ink(Token::Ink3))
                                    .cursor_pointer()
                                    .child("Take back permission"),
                                4.,
                                false,
                                false,
                                true,
                                window,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |w, _, _, cx| {
                                    w.set_pref(|prefs| prefs.reader.forget(), cx);
                                    // Forgetting consent ends any Undo offer.
                                    w.end_switch_offer(cx);
                                },
                            ))
                        }),
                    ),
            );
        block.into_any_element()
    }

    /// Test probe: (editing, field text) of the shared key field.
    #[cfg(test)]
    pub(crate) fn reader_typed_key_state(cx: &App) -> (bool, String) {
        match cx.try_global::<ReaderUi>() {
            Some(ui) => (ui.editing, ui.field.read(cx).text.clone()),
            None => (false, String::new()),
        }
    }

    /// Discards a typed-but-unsaved key: the shared field emptied and the
    /// editing face closed, the same clear the field's own Cancel runs. The
    /// Getting started leaving routes call it, so a key typed on Meet Delu
    /// never reappears in Settings (or saves to another provider) later.
    pub(crate) fn clear_reader_typed_key(cx: &mut App) {
        if let Some(ui) = cx.try_global::<ReaderUi>() {
            let field = ui.field.clone();
            // set_text forgets the field's undo history too: a cleared
            // key cannot come back by undo.
            field.update(cx, |f, cx| f.set_text("", cx));
            let ui = cx.global_mut::<ReaderUi>();
            ui.editing = false;
            ui.key_provider = None;
            ui.key_error = None;
            ui.store_failed = false;
        }
    }

    pub(crate) fn provider_row(
        &self,
        q: Provider,
        prefs: &ReaderPrefs,
        secrets: &Secrets,
        signed_in: bool,
        flow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let check = if cx.has_global::<ReaderUi>() {
            key_check_of(cx.global::<ReaderUi>(), prefs, q)
        } else {
            None
        };
        let in_use_p = in_use_provider(prefs);
        let in_use = in_use_p == Some(q);
        let nothing_in_use = in_use_p.is_none();
        let viewed = q == viewed_provider(cx, prefs);
        let keyed = prefs.key_saved(q) || builtin::present(q);
        let (probe, found) = if cx.has_global::<ReaderUi>() && q == Provider::OnThisComputer {
            let ui = cx.global::<ReaderUi>();
            (ui.local_probe, ui.local_found.clone())
        } else {
            (LocalProbe::Idle, None)
        };
        let (shown_id, missing) = shown_model(cx, prefs, q);
        let (sub, right) = provider_tile_copy(
            q,
            prefs,
            probe,
            found.as_ref(),
            keyed,
            signed_in,
            in_use,
            nothing_in_use,
            &shown_id,
            missing,
            check.as_ref(),
        );
        // An open row says a failed check once, in the field by the key: the
        // line under the name belongs to the closed row (owner review, 16 Dec).
        let sub = if viewed && keyed && matches!(check, Some(KeyCheck::Refused)) {
            "Saved key".to_owned()
        } else {
            sub
        };
        // The model in use was withdrawn: its row says so, keeping the row's own words when
        // they already name the model.
        let sub = if in_use
            && !matches!(check, Some(KeyCheck::Refused))
            && model_withdrawn(cx, prefs, q, &shown_id)
        {
            let label = q.label_for(&shown_id);
            let named = sub.strip_suffix(" \u{b7} not found").unwrap_or(&sub);
            let named = if named.ends_with(&label) {
                named
            } else {
                &label
            };
            format!("{named} \u{b7} {NO_LONGER_OFFERED}")
        } else {
            sub
        };
        // In Getting started the tile click already opens the detail, so
        // the row carries only Use / In use there.
        let right = match (flow, right) {
            (
                true,
                RowRight::SignIn
                | RowRight::AddKey
                | RowRight::LookAgain
                | RowRight::Looking
                | RowRight::Replace
                | RowRight::TryAgain,
            ) => RowRight::None,
            // An open row carries no right button of its own: looking at
            // the row shows its detail, whose actions are the only ones.
            (
                _,
                RowRight::Use
                | RowRight::SignIn
                | RowRight::AddKey
                | RowRight::LookAgain
                | RowRight::Replace
                | RowRight::TryAgain,
            ) if viewed => RowRight::None,
            (_, r) => r,
        };
        // A refused key is a problem, not a neutral status: ink, not the
        // grey status colour, with the worried sign beside the word
        // (DESIGN §3.4: no warning palette; ink, rules and words).
        let refused_sub = matches!(check, Some(KeyCheck::Refused)) && keyed && !viewed;
        // A key or sign-in that goes at quit says so on its closed row; an open one says it
        // where the key sits.
        let until_quit = !viewed
            && secrets.kept_in() == KeptIn::Session
            && ((prefs.key_saved(q) && !builtin::present(q))
                || (q == Provider::ChatGpt && signed_in));
        let t = td();
        let radius = if t { 10. } else { 6. };
        let sname = sentence_provider_name(q, prefs, found.as_ref());
        let shown_label = q.label_for(&shown_id);
        // Looking at a row only opens (or closes) its detail under the row;
        // it never changes what is in use. A typed-but-unsaved key belongs
        // to the row it was typed for: leaving that row discards it.
        let on_look = cx.listener(move |w, _, _, cx| {
            let was_open = cx.global::<ReaderUi>().viewed == Some(q);
            // Leaving the detail (to another row or closed) empties the
            // field: an unsaved key never rides along or reappears.
            {
                let field = cx.global::<ReaderUi>().field.clone();
                field.update(cx, |f, cx| f.set_text("", cx));
            }
            {
                let ui = cx.global_mut::<ReaderUi>();
                ui.model_open = false;
                ui.editing = false;
                ui.key_provider = None;
                ui.store_failed = false;
                ui.key_error = None;
                ui.removing = false;
                ui.viewed = if was_open { None } else { Some(q) };
            }
            if q == Provider::OnThisComputer && !was_open {
                w.reader_probe_local_now(cx);
            }
            cx.notify();
        });
        let right_el: AnyElement = match right {
            RowRight::InUse => div()
                .id(SharedString::from(format!("reader-in-use-{q:?}")))
                .debug_selector(move || format!("reader-in-use-{q:?}"))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(if t { 13. } else { 12.5 }))
                .font_weight(FontWeight(650.))
                .text_color(ink(Token::Ink))
                .child(glyph("check", 14., ink(Token::Ink)))
                .child("In use")
                .into_any_element(),
            RowRight::Use
            | RowRight::SignIn
            | RowRight::AddKey
            | RowRight::LookAgain
            | RowRight::Replace
            | RowRight::TryAgain => {
                let (label, aria, kind) = match right {
                    RowRight::Use => ("Use", format!("Use {sname} with {shown_label}"), 0),
                    RowRight::SignIn => ("Sign in", format!("Sign in to {sname}"), 1),
                    RowRight::AddKey => ("Add key", format!("Add key for {sname}"), 1),
                    RowRight::Replace => ("Replace key", format!("Replace {sname} key"), 1),
                    RowRight::TryAgain => ("Try again", format!("Try {sname} key again"), 4),
                    _ => ("Look again", format!("Look again for {sname}"), 2),
                };
                let face = page_button(SharedString::from(format!("reader-right-{q:?}")), label)
                    .debug_selector(move || format!("reader-right-{q:?}"));
                let face = match kind {
                    0 => face.on_click(cx.listener(move |w, _, _, cx| {
                        cx.stop_propagation();
                        w.reader_activate(q, cx);
                    })),
                    4 => face.on_click(cx.listener(move |w, _, _, cx| {
                        cx.stop_propagation();
                        w.reader_start_key_check(q, cx);
                    })),
                    2 => face.on_click(cx.listener(move |w, _, _, cx| {
                        cx.stop_propagation();
                        w.reader_probe_local_now(cx);
                    })),
                    _ => face.on_click(cx.listener(move |_w, _, window, cx| {
                        cx.stop_propagation();
                        // Open this row's detail (and, for a key row, its
                        // field) without touching what is in use.
                        let ui = cx.global_mut::<ReaderUi>();
                        ui.viewed = Some(q);
                        ui.model_open = false;
                        ui.removing = false;
                        if q.caps().auth == Auth::ApiKey {
                            type_key(q, window, cx);
                        }
                        cx.notify();
                    })),
                };
                crate::design::focus::control(face, radius, true, false, true, window, cx)
                    .aria_label(aria)
                    .into_any_element()
            }
            RowRight::Looking => div()
                .flex_none()
                .text_size(px(if t { 13. } else { 12.5 }))
                .text_color(ink(Token::Ink3))
                .child("Looking\u{2026}")
                .into_any_element(),
            RowRight::None => div().into_any_element(),
        };
        let phone = delu_mobile::metrics::current().phone();
        let tile_mode = flow && phone;
        let head: AnyElement = if tile_mode {
            // the phone's two-column cards in Getting started (design: `.provgrid .pt`)
            // The right-side button is a sibling of the row head, never a
            // child: a nested control's keys would bubble into the row's
            // roving handler and hijack its arrows.
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(10.))
                .gap_y(px(4.))
                .min_h(px(56.))
                .px(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(ink(Token::Rule2))
                .bg(ink(Token::Raised))
                .when(viewed, |d| d.border_2().border_color(ink(Token::Ink)))
                .child(
                    crate::design::focus::focusable(
                        div()
                            .id(SharedString::from(format!("reader-provider-{q:?}")))
                            // the lettered tile is decoration, not part of the name
                            .aria_label(format!("{}, {sub}", q.name()))
                            .debug_selector(move || q.name().to_owned())
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(30.))
                                    .rounded(px(8.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_weight(FontWeight(750.))
                                    .text_size(px(14.))
                                    .bg(if in_use {
                                        ink(Token::Ink)
                                    } else {
                                        ink(Token::Paper3)
                                    })
                                    .text_color(if in_use {
                                        ink(Token::Paper)
                                    } else {
                                        ink(Token::Ink2)
                                    })
                                    .child(q.tile()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .child(
                                        div()
                                            .font_weight(FontWeight(650.))
                                            .text_size(px(14.5))
                                            .line_height(px(19.))
                                            .whitespace_nowrap()
                                            .child(q.name()),
                                    )
                                    .child(
                                        // Contributes no width of its own (`w(0)`, filled by `min_w_full`): the name,
                                        // never broken, sets the column's least width and this line wraps in the rest.
                                        div().w(px(0.)).min_w_full().child(if refused_sub {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(glyph(
                                                    "delu-mark-error",
                                                    12.,
                                                    ink(Token::Ink),
                                                ))
                                                .child(
                                                    row_sub(sub.clone(), until_quit, phone)
                                                        .font_weight(FontWeight(600.))
                                                        .text_size(px(12.))
                                                        .line_height(px(16.))
                                                        .text_color(ink(Token::Ink)),
                                                )
                                                .into_any_element()
                                        } else {
                                            row_sub(sub.clone(), until_quit, phone)
                                                .text_size(px(12.))
                                                .line_height(px(16.))
                                                .text_color(ink(Token::Ink3))
                                                .into_any_element()
                                        }),
                                    ),
                            ),
                        10.,
                    )
                    .picked(viewed)
                    .report_bounds()
                    .on_click(on_look),
                )
                .child(right_el)
                .into_any_element()
        } else {
            // As in the tile branch: the right-side button is a sibling
            // of the row head, never a child of the roving member.
            // A provider's name never breaks: the row's button goes under it when the text size
            // leaves no room (`flex_wrap`; the head's least width is the name's, as no `min_w_0`).
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(10.))
                .gap_y(px(4.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(radius))
                // The tint belongs to the row in use, open or closed: an
                // opened row only looks at its content, it is not chosen.
                .when(in_use, |d| d.bg(ink(Token::Paper3)))
                .when(flow, |d| {
                    d.border_1()
                        .border_color(ink(Token::Rule2))
                        .bg(ink(Token::Raised))
                })
                .when(viewed && flow, |d| {
                    d.border_2().border_color(ink(Token::Ink))
                })
                .child(
                    crate::design::focus::focusable(
                        div()
                            .id(SharedString::from(format!("reader-provider-{q:?}")))
                            // the lettered tile is decoration, not part of the name
                            .aria_label(format!("{}, {sub}", q.name()))
                            .debug_selector(move || q.name().to_owned())
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .cursor_pointer()
                            .child(glyph(
                                if viewed {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                16.,
                                ink(Token::Ink3),
                            ))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(28.))
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_weight(FontWeight(750.))
                                    .text_size(px(13.))
                                    // The tile keeps its own surface in the
                                    // open row (whose fill is Paper3 too).
                                    .bg(if in_use {
                                        ink(Token::Ink)
                                    } else {
                                        ink(Token::Paper3)
                                    })
                                    .text_color(if in_use {
                                        ink(Token::Paper)
                                    } else {
                                        ink(Token::Ink2)
                                    })
                                    .child(q.tile()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .child(
                                        div()
                                            .font_weight(FontWeight(650.))
                                            .text_size(px(if t { 14.5 } else { 13.5 }))
                                            .line_height(px(if t { 19. } else { 18.9 }))
                                            .whitespace_nowrap()
                                            .child(q.name()),
                                    )
                                    .child(
                                        // Contributes no width of its own (`w(0)`, filled by `min_w_full`): the name,
                                        // never broken, sets the column's least width and this line wraps in the rest.
                                        div().w(px(0.)).min_w_full().child(if refused_sub {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(glyph(
                                                    "delu-mark-error",
                                                    12.,
                                                    ink(Token::Ink),
                                                ))
                                                .child(
                                                    row_sub(sub.clone(), until_quit, phone)
                                                        .font_weight(FontWeight(600.))
                                                        .text_size(px(if t { 12.5 } else { 12. }))
                                                        .line_height(px(16.8))
                                                        .text_color(ink(Token::Ink)),
                                                )
                                                .into_any_element()
                                        } else {
                                            row_sub(sub.clone(), until_quit, phone)
                                                .text_size(px(if t { 12.5 } else { 12. }))
                                                .line_height(px(16.8))
                                                .text_color(ink(Token::Ink3))
                                                .into_any_element()
                                        }),
                                    ),
                            ),
                        radius,
                    )
                    .picked(viewed)
                    .report_bounds()
                    .on_click(on_look),
                )
                .child(right_el)
                .into_any_element()
        };
        if flow || !viewed || q == Provider::NotConnected {
            return head;
        }
        // Settings: the looked-at row's detail opens under the row.
        let (editing, store_failed, removing, field, looks_like, model_open) = {
            let ui = cx.global::<ReaderUi>();
            (
                ui.editing,
                ui.store_failed,
                ui.removing,
                ui.field.clone(),
                ui.wrong_service.get(&q).copied(),
                ui.model_open,
            )
        };
        let detail = div()
            .id(SharedString::from(format!("reader-detail-{q:?}")))
            .debug_selector(move || format!("reader-detail-{q:?}"))
            .px(px(10.))
            .pt(px(2.))
            .pb(px(14.))
            .child(
                div()
                    .pl(px(38.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(self.key_field(
                        q,
                        prefs,
                        secrets,
                        editing,
                        check,
                        looks_like,
                        store_failed,
                        removing,
                        &field,
                        window,
                        cx,
                        false,
                        false,
                    ))
                    // No model control before there is a key (or sign-in,
                    // or a found server): connecting loads the remembered
                    // pick, it does not need choosing first.
                    .children(
                        if keyed
                            || signed_in
                            // The row in use says its model like the others.
                            || in_use
                            || found.as_ref().is_some_and(|f| !f.models.is_empty())
                        {
                            vec![self.model_field_for(q, prefs, model_open, window, cx, false)]
                        } else {
                            Vec::new()
                        },
                    ),
            )
            .into_any_element();
        // Row and detail are one surface: filled only for the row in use
        // (DESIGN: --paper-3 when selected), the detail inset like the
        // mockup's 48px from the edge. A row only being looked at has no
        // fill: its open chevron and indented content are the edge.
        div()
            .rounded(px(radius))
            .when(in_use, |d| d.bg(ink(Token::Paper3)))
            .flex()
            .flex_col()
            .child(head)
            .child(detail)
            .into_any_element()
    }

    /// Getting started's Add AI list (spec §5.4): the same listed rows and
    /// saved-hidden extra row as Settings, through the same `provider_row`, with
    /// the picked row's connection control opening in place under that row — as
    /// the mockup nests each `.aidetail` in its `.airow` (review H1). The caller
    /// wraps the list in its roving group; only the row heads are members.
    pub(crate) fn gs_connect_list(
        &self,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        ensure_ui(cx);
        let prefs = crate::settings::prefs().reader;
        let (secrets, signed_in) = (
            cx.global::<ReaderUi>().secrets.clone(),
            prefs.chatgpt_account().is_some(),
        );
        let mut order: Vec<Provider> = Provider::listed(dev_options(&prefs)).collect();
        if let Some(hidden) = Provider::saved_hidden_row(&prefs, &order) {
            order.push(hidden);
        }
        if td() {
            order.sort_by_key(|q| matches!(q, Provider::NotConnected) || q.is_dev_proxy());
        }
        // A server on this computer that answered comes first in the tour:
        // it is the row this screen exists to offer, and in a short window
        // it must not wait below the fold behind rows nobody asked for.
        // Decided once per opening of the page (keyed by the step sequence):
        // a search ending later, or Try again finding it, changes only the
        // row's state — never the order under the pointer or keyboard focus,
        // and never the scroll position. The next opening decides again.
        let (snap_seq, snap_first) = self.getting_started.local_first.get();
        let first = if snap_seq == self.getting_started.seq {
            snap_first
        } else {
            let f = cx.global::<ReaderUi>().local_found.is_some();
            self.getting_started
                .local_first
                .set((self.getting_started.seq, f));
            // A fresh opening asks again (once, no polling): spend the
            // re-look flag here so begin_local_probe_if_due below re-probes
            // a settled state when the local row is the chosen one. The old
            // state stays on the tile until the answer lands.
            let ui = cx.global_mut::<ReaderUi>();
            ui.local_rechecked = false;
            ui.keyring_looked = false;
            f
        };
        if first
            && let Some(at) = order.iter().position(|q| *q == Provider::OnThisComputer)
            && at > 0
        {
            let found = order.remove(at);
            order.insert(0, found);
        }
        let picked = viewed_provider(cx, &prefs);
        // One search, one state: showing the chosen local row opens the same
        // discovery the Settings page opens, first run included (the due
        // check flips Probing synchronously, so re-renders never re-spawn).
        self.reader_look_for_keyring(cx);
        if let Some(generation) = begin_local_probe_if_due(cx) {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |w, cx| w.spawn_local_probe(generation, cx));
            })
            .detach();
        }
        // The picked tile + open detail report their painted bounds (live
        // screen only) for the card's scroll-into-view; cleared here so a
        // closed detail never scrolls for stale boxes.
        let tile_cell = self.getting_started.tile_bounds.clone();
        let detail_cell = self.getting_started.detail_bounds.clone();
        if live {
            tile_cell.set(None);
            detail_cell.set(None);
        }
        // While the bare local detail is empty (searching, or one model
        // found), reserve the not-found guidance's height under the tile
        // (10 + line + 8 + button + 6, the guidance's own composition): the
        // rows below then never jump when the detail drops out mid-search
        // or settles empty, and a later model choice only grows below.
        let local_detail_empty = {
            let ui = cx.global::<ReaderUi>();
            picked == Provider::OnThisComputer
                && ((ui.local_found.is_some()
                    && ui.local_found.as_ref().map_or(0, |f| f.models.len()) == 1)
                    || (ui.local_found.is_none() && ui.local_probe == LocalProbe::Probing))
        };
        let reserve_h = if td() { 91. } else { 77. };
        let mut out: Vec<AnyElement> = Vec::new();
        for q in order {
            // Two columns on wider cards, one on a phone (the 230 px minimum
            // is what wraps it); an opened row's detail takes the full width.
            let tile = div()
                .flex_1()
                .min_w(px(230.))
                .relative()
                .pb(px(if local_detail_empty && q == picked {
                    reserve_h
                } else {
                    0.
                }))
                .child(self.provider_row(q, &prefs, &secrets, signed_in, true, window, cx));
            let tile = if live && q == picked && picked != Provider::NotConnected {
                let cell = tile_cell.clone();
                tile.child(
                    canvas(move |b, _, _| cell.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
            } else {
                tile
            };
            out.push(tile.into_any_element());
            if q == picked
                && picked != Provider::NotConnected
                && let Some(detail_el) = self.gs_connect_detail(window, cx)
            {
                let detail = div()
                    .id("reader-gs-detail")
                    .debug_selector(|| "reader-gs-detail".into())
                    .relative()
                    .pt(px(10.))
                    .pb(px(6.))
                    .child(
                        crate::design::motion::arrive(format!("gs-ai-detail-{q:?}"), detail_el)
                            .from(0., 0.)
                            .over(crate::design::motion::SHORT),
                    )
                    .into_any_element();
                let detail = if live {
                    let cell = detail_cell.clone();
                    div().w_full().relative().child(detail).child(
                        canvas(move |b, _, _| cell.set(Some(b)), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    )
                } else {
                    div().w_full().child(detail)
                };
                out.push(detail.into_any_element());
            }
        }
        out
    }

    /// A key typed into the open connect field but not saved yet: the field is
    /// being edited and still holds text (Enter submits it, Paste replaces it).
    /// Only API-key fields hold a typed secret; sign-in and local rows have none.
    /// Getting started's last screen names this instead of discarding it on
    /// Start writing (spec §5.5).
    pub(crate) fn gs_unsaved_key(&self, cx: &mut Context<Self>) -> bool {
        let Some(ui) = cx.try_global::<ReaderUi>() else {
            return false;
        };
        if !ui.editing {
            return false;
        }
        let p = viewed_provider(cx, &crate::settings::prefs().reader);
        if !matches!(p.caps().auth, Auth::ApiKey) {
            return false;
        }
        !ui.field.read(cx).text.trim().is_empty()
    }

    /// Getting started's connection control for the viewed provider: the Settings
    /// `key_field` with no Test key (`bare`), then, once the key is in use, the Settings
    /// sentence with its model picker. Saving goes through the same paths and stores, and
    /// the consent sheet opens right after a key is saved
    /// (`delu_consent::key_saved`); the card waits under it.
    pub(crate) fn gs_connect_detail(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        ensure_ui(cx);
        let prefs = crate::settings::prefs().reader;
        let p = viewed_provider(cx, &prefs);
        // The bare local detail is empty while looking and with one found
        // model (the tile already says so): no detail row at all then, so
        // the picked tile neither stretches alone on its row nor leaves a
        // gap under it.
        if p == Provider::OnThisComputer {
            let ui = cx.global::<ReaderUi>();
            let models = ui.local_found.as_ref().map_or(0, |f| f.models.len());
            if (ui.local_found.is_some() && models == 1)
                || (ui.local_found.is_none() && ui.local_probe == LocalProbe::Probing)
            {
                return None;
            }
        }
        let (secrets, editing, check, looks_like, store_failed, removing, field) = {
            let ui = cx.global::<ReaderUi>();
            (
                ui.secrets.clone(),
                ui.editing,
                key_check_of(ui, &crate::settings::prefs().reader, p),
                ui.wrong_service.get(&p).copied(),
                ui.store_failed,
                ui.removing,
                ui.field.clone(),
            )
        };
        // Once the key is in use and has not been refused, the row says what Delu uses and
        // lets the person pick the model: the Settings sentence and picker, the provider's
        // default already chosen (spec §5.5). Picking is optional; leaving it writes no pick.
        let says_model = p.is_remote()
            && in_use_provider(&prefs) == Some(p)
            && !matches!(check, Some(KeyCheck::Checking | KeyCheck::Refused));
        let key = self.key_field(
            p,
            &prefs,
            &secrets,
            editing,
            check,
            looks_like,
            store_failed,
            removing,
            &field,
            window,
            cx,
            true,
            true,
        );
        let sentence = says_model.then(|| {
            let model_open = cx.global::<ReaderUi>().model_open;
            let mark = glyph("delu-mark", 18., ink(Token::Ink));
            div()
                .debug_selector(|| "gs-delu-uses".into())
                .child(self.delu_uses_line(p, &prefs, mark, (15., 20.), model_open, window, cx))
                .into_any_element()
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(key)
                .children(sentence)
                .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn key_field(
        &self,
        p: Provider,
        prefs: &ReaderPrefs,
        secrets: &Secrets,
        editing: bool,
        check: Option<KeyCheck>,
        looks_like: Option<Provider>,
        store_failed: bool,
        removing: bool,
        field: &Entity<TextField>,
        window: &mut Window,
        cx: &mut Context<Self>,
        bare: bool,
        show_title: bool,
    ) -> AnyElement {
        let caps = p.caps();
        let alpha_builtin = opencode_builtin_form(p, builtin::present(p)) && !prefs.key_saved(p);
        let title: String = if alpha_builtin {
            p.name().to_owned()
        } else {
            match caps.auth {
                Auth::Local => p.name().to_owned(),
                Auth::None => p.name().to_owned(),
                Auth::SignIn => p.name().to_owned(),
                Auth::ApiKey => format!("{} API key", p.name()),
            }
        };
        let signed_in = prefs.chatgpt_account().is_some();
        let keyed = user_connected(prefs, p) || builtin::present(p);
        // The check's answer, shown once here in the field (never also on the
        // row). A fact about the key, never a mood: Works only after the
        // provider answered, or a sign-in returned.
        let kept_in = secrets.kept_in();
        // A key held only in memory is not saved, so no line says it is.
        let held = kept_in == KeptIn::Session;
        let key_error = cx.global::<ReaderUi>().key_error.clone();
        let (line, good, retry): (Option<String>, bool, bool) = if let Some(e) = key_error {
            (Some(e), false, false)
        } else if store_failed {
            // One plain sentence for the one button below: the save did
            // not land (nothing about keeping is claimed beyond that).
            (Some("This key was not saved.".into()), false, true)
        } else {
            match &check {
                Some(KeyCheck::Checking) => (
                    Some("Checking… Nothing from your notes is sent.".into()),
                    false,
                    false,
                ),
                // A Works answer shows nothing here: the sentence and the
                // row say Connected · <model> already.
                Some(KeyCheck::Works(_)) => (None, false, false),
                // A refused key gets Replace in the detail, never Try
                // again (that is only for a check that could not reach).
                Some(KeyCheck::Refused) => (
                    Some(format!("{} refused this key.", p.name())),
                    false,
                    false,
                ),
                Some(KeyCheck::Unconfirmed) => (
                    Some(if held {
                        "Delupad could not confirm this key.".into()
                    } else {
                        "Saved, but Delupad could not confirm this key.".into()
                    }),
                    false,
                    true,
                ),
                Some(KeyCheck::NoNetwork) => (
                    Some(if held {
                        "No internet.".into()
                    } else {
                        "No internet. The key is saved.".into()
                    }),
                    false,
                    true,
                ),
                Some(KeyCheck::TimedOut) => (Some("Checking timed out.".into()), false, true),
                Some(KeyCheck::Unavailable) => {
                    (Some("The service is busy right now.".into()), false, true)
                }
                Some(KeyCheck::Unchecked) => (
                    Some(if held {
                        "Couldn't check it from the browser.".into()
                    } else {
                        "Saved. Couldn't check it from the browser.".into()
                    }),
                    false,
                    true,
                ),
                Some(KeyCheck::Unreachable) => (Some(KEY_UNREACHABLE_LINE.into()), false, true),
                Some(KeyCheck::Failed) => (Some("Could not check this key.".into()), false, true),
                None if p.is_local() => (
                    Some(local_privacy_line(&sentence_provider_name(p, prefs, None))),
                    true,
                    false,
                ),
                None if builtin::present(p) && !prefs.key_saved(p) => {
                    (Some("Built in.".into()), false, false)
                }
                None if p.caps().auth == Auth::SignIn && !signed_in => (
                    Some("Sign in with ChatGPT to use this provider.".into()),
                    false,
                    false,
                ),
                // No check yet, key saved or not: the face and the fact
                // line below say it; no status line repeats them.
                None if keyed => (None, false, false),
                None => (None, false, false),
            }
        };
        let retry_field = field.clone();
        let status = line.map(|l| {
            div()
                .id("reader-check-status")
                .debug_selector(|| "reader-check-status".into())
                .flex()
                .items_start()
                .gap(px(6.))
                .text_size(px(if td() { 13. } else { 12.5 }))
                .text_color(if good {
                    ink(Token::Ink)
                } else {
                    ink(Token::Ink3)
                })
                .when(good, |d| {
                    d.child(div().flex_none().mt(px(2.)).child(glyph(
                        "check",
                        14.,
                        ink(Token::Ink),
                    )))
                })
                .when(matches!(check, Some(KeyCheck::Refused)), |d| {
                    d.child(div().flex_none().mt(px(2.)).child(glyph(
                        "delu-mark-error",
                        14.,
                        ink(Token::Ink),
                    )))
                })
                .child(
                    div().flex_1().min_w_0().child(
                        div()
                            .debug_selector({
                                let sel = l.clone();
                                move || sel.clone()
                            })
                            .child(l),
                    ),
                )
                .when(retry, |d| {
                    d.child(
                        key_stop(button("reader-check-retry", "Try again", 34.), window, cx)
                            .on_click(cx.listener(move |w, _, _, cx| {
                                if store_failed {
                                    // The store refused the save itself: try
                                    // again from the field's text. An empty
                                    // field means the failure was a remove
                                    // (a successful save clears the field),
                                    // so retry removes (review L2).
                                    let t = retry_field.read(cx).text.clone();
                                    if t.trim().is_empty()
                                        && crate::settings::prefs().reader.key_saved(p)
                                    {
                                        w.reader_remove_key(p, cx);
                                        return;
                                    }
                                    w.reader_save_key(p, &t, cx);
                                } else {
                                    w.reader_start_key_check(p, cx);
                                }
                            })),
                    )
                })
        });
        // Wrong-service hint: the same oc_sk_ key type opens both OpenCode
        // rows, so a refusal may mean the workspace lacks the other plan
        // rather than a bad key. Offered as a possibility, with the switch.
        let wrong_service: Option<(Provider, String)> = match (&check, p) {
            (Some(KeyCheck::Refused | KeyCheck::Unconfirmed), _) if looks_like.is_some() => {
                looks_like.map(|other| {
                    let name = other.name();
                    let article = if name.starts_with(['A', 'O']) {
                        "an"
                    } else {
                        "a"
                    };
                    (other, format!("This looks like {article} {name} key."))
                })
            }
            (Some(KeyCheck::Refused | KeyCheck::Unconfirmed), Provider::OpenCode) => Some((
                Provider::OpenCodeGo,
                "This key may not include OpenCode Zen.".into(),
            )),
            (Some(KeyCheck::Refused | KeyCheck::Unconfirmed), Provider::OpenCodeGo) => Some((
                Provider::OpenCode,
                "This key may not include OpenCode Go.".into(),
            )),
            _ => None,
        };
        // Opt-in providers show their warning first; nothing can be pasted until it is accepted.
        // The alpha built-in form keeps the Go terms box before first use (spec §4.3).
        let opt_in = if alpha_builtin {
            Some(delu_ai::GO_WARNING)
        } else {
            caps.opt_in
        };
        if let Some(terms) = opt_in
            && !prefs.opencode_terms
        {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(show_title.then(|| label(title)))
                .child(
                    div()
                        .p(px(10.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(ink(Token::Rule2))
                        .bg(ink(Token::Paper2))
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(ink(Token::Ink2))
                        .child(terms),
                )
                .child(
                    div().flex().child(
                        key_stop(
                            button("reader-opt-in", "I have read the terms", 34.),
                            window,
                            cx,
                        )
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.set_pref(|p| p.reader.opencode_terms = true, cx)
                        })),
                    ),
                )
                .into_any_element();
        }
        // "On this computer" has its own detail: the probe's answer, the custom
        // address and its optional key. It never shows the key face or a Test button.
        if p == Provider::OnThisComputer {
            return self.local_server_field(prefs, bare, show_title, window, cx);
        }
        if caps.auth == Auth::SignIn {
            let account = prefs.chatgpt_account().map(str::to_owned);
            let (waiting, failed) = {
                let ui = cx.global::<ReaderUi>();
                (ui.waiting, ui.signin_error.clone())
            };
            let desktop = cfg!(not(target_family = "wasm"));
            let free = account.is_some() && prefs.chatgpt_is_free();
            let confirmed = account
                .as_ref()
                .is_some_and(|a| prefs.chatgpt_plan_confirmed(a));
            let show_card = account.is_some() && !free && !confirmed;
            let text: &'static str = match (&account, waiting) {
                (Some(_), _) => "Sign out",
                (None, true) => "Waiting for your browser\u{2026}",
                (None, false) => "Sign in and use",
            };
            let mut action = key_stop(button("reader-signin", text, 34.), window, cx);
            if desktop && !waiting {
                let out = account.is_some();
                action = action.on_click(cx.listener(move |w, _, _, cx| {
                    if out {
                        w.chatgpt_sign_out(cx)
                    } else {
                        w.chatgpt_sign_in(cx)
                    }
                }));
            }
            let who_card = account.clone();
            let card = show_card.then(|| {
                div()
                    .id("reader-chatgpt-confirm")
                    .debug_selector(|| "reader-chatgpt-confirm".into())
                    .p(px(12.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(ink(Token::Rule2))
                    .bg(ink(Token::Paper2))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight(650.))
                            .text_color(ink(Token::Ink))
                            .child("You're using your ChatGPT plan"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(ink(Token::Ink2))
                            .child("Delupad sends paragraphs it reads only after you confirm where they go. It reads automatically, or when you press Check me. Eligible requests use your ChatGPT plan, and plan limits from ChatGPT apply. You can manage usage in ChatGPT settings."),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                key_stop(
                                    button("reader-chatgpt-gotit", "Got it", 34.),
                                    window,
                                    cx,
                                )
                                .on_click(
                                    cx.listener(move |w, _, _, cx| {
                                        let who = who_card.clone().unwrap_or_default();
                                        w.set_pref(
                                            |p| p.reader.confirm_chatgpt_plan(&who),
                                            cx,
                                        );
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .id("reader-chatgpt-confirm-manage")
                                    .debug_selector(|| "reader-chatgpt-confirm-manage".into())
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight(650.))
                                    .text_color(ink(Token::Ink))
                                    .cursor_pointer()
                                    .child("Manage usage")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.open_url(MANAGE_USAGE_URL)
                                    })),
                            ),
                    )
                    .into_any_element()
            });
            let limit_line = failed.as_ref().is_some_and(|e| {
                let e = e.to_ascii_lowercase();
                e.contains("limit") || e.contains("429") || e.contains("quota")
            });
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(show_title.then(|| label(title)))
                .when_some(account.clone(), |d, who| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(13.5))
                            .text_color(ink(Token::Ink))
                            .child(glyph("check", 14., ink(Token::Ink)))
                            .child(format!("Signed in as {who}")),
                    )
                    .when(free, |d| {
                        d.child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(18.))
                                .text_color(ink(Token::Ink3))
                                .child("A Free plan has no plan usage to share in Delupad. No plan request is attempted."),
                        )
                    })
                })
                .children(card)
                .children(free.then(|| {
                    let shown = shown_key_text(
                        prefs.key_saved(Provider::OpenAi),
                        prefs.key_hint(Provider::OpenAi),
                    );
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(if editing {
                                    // The typed face: the shared field itself,
                                    // so a typed key saves under OpenAI (the
                                    // field's provider) like any other row.
                                    let ring = field.read(cx).is_focused(window);
                                    input_face("reader-free-key")
                                        .when(ring, |d| d.border_color(ink(Token::Focus)))
                                        .child(glyph("delu-key", 16., ink(Token::Ink3)))
                                        .child(div().flex_1().min_w_0().child(field.clone()))
                                } else {
                                    input_face("reader-free-key")
                                        .when_some(shown.as_deref(), |d, s| {
                                            d.aria_label(spoken_key(s))
                                        })
                                        .cursor_text()
                                        .child(glyph("delu-key", 16., ink(Token::Ink3)))
                                        .child(match shown {
                                            Some(s) => div().child(s),
                                            None => div()
                                                .text_color(ink(Token::Ink3))
                                                .child("Paste your OpenAI key"),
                                        })
                                        .on_click(cx.listener(|_w, _, window, cx| {
                                            // Clicking into the field only
                                            // types: it never activates OpenAI
                                            // (a saved key does, on save).
                                            type_key(Provider::OpenAi, window, cx);
                                            cx.notify();
                                        }))
                                })
                                .child(
                                    button(
                                        "reader-free-paste",
                                        if prefs.key_saved(Provider::OpenAi) {
                                            "Replace"
                                        } else {
                                            "Connect and use"
                                        },
                                        34.,
                                    )
                                    .on_click(
                                        cx.listener(|w, _, window, cx| {
                                            crate::clipboard::read_then(w, window, cx, move |w, item, _, cx| {
                                                match clipboard_key(item) {
                                                    Err(why) => {
                                                        cx.global_mut::<ReaderUi>().key_error =
                                                            Some(why.to_owned());
                                                        cx.notify();
                                                    }
                                                    Ok(t) => {
                                                        let secrets =
                                                            cx.global::<ReaderUi>().secrets.clone();
                                                        let deliberate = !crate::settings::prefs()
                                                            .reader
                                                            .key_saved(Provider::OpenAi);
                                                        if put_key(&secrets, Provider::OpenAi, &t)
                                                            .is_err()
                                                        {
                                                            cx.global_mut::<ReaderUi>().store_failed =
                                                                true;
                                                            cx.notify();
                                                            return;
                                                        }
                                                        // A direct key write ends any Undo offer.
                                                        w.end_switch_offer(cx);
                                                        // Pending until the check
                                                        // accepts it (nothing in
                                                        // use applies then too).
                                                        if deliberate {
                                                            cx.global_mut::<ReaderUi>()
                                                                .pending_activate
                                                                .insert(Provider::OpenAi);
                                                        }
                                                        w.reader_settle_saved_keys(cx);
                                                        crate::delu_consent::key_saved(w, cx, Provider::OpenAi);
                                                        w.reader_apply_prefs(cx);
                                                        w.reader_start_key_check(
                                                            Provider::OpenAi,
                                                            cx,
                                                        );
                                                        cx.notify();
                                                    }
                                                }
                                            });
                                        }),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(18.))
                                .text_color(ink(Token::Ink3))
                                .child("Use your own OpenAI API key instead. It is billed separately, per token."),
                        )
                        .children(
                            (kept_in == KeptIn::Session).then(|| until_quit_line("Key")),
                        )
                        .into_any_element()
                }))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(action)
                        .children((account.is_some() && !free).then(|| {
                            div()
                                .id("reader-manage-usage")
                                .debug_selector(|| "reader-manage-usage".into())
                                .text_size(px(12.5))
                                .font_weight(FontWeight(650.))
                                .text_color(ink(Token::Ink))
                                .cursor_pointer()
                                .child("Manage usage")
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.open_url(MANAGE_USAGE_URL)),
                                )
                                .into_any_element()
                        })),
                )
                .children(
                    (desktop && kept_in == KeptIn::Session).then(|| until_quit_line("Sign-in")),
                )
                .when_some(failed.clone(), |d, e| {
                    if limit_line {
                        d.child(
                            div()
                                .id("reader-chatgpt-limit")
                                .debug_selector(|| "reader-chatgpt-limit".into())
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(ink(Token::Ink3))
                                        .child(chatgpt_limit_copy()),
                                )
                                .child(
                                    key_stop(
                                        button("reader-chatgpt-limit-link", "Manage usage", 34.),
                                        window,
                                        cx,
                                    )
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.open_url(MANAGE_USAGE_URL)
                                        })),
                                ),
                        )
                    } else {
                        d.child(div().text_size(px(12.5)).text_color(ink(Token::Ink3)).child(e))
                    }
                })
                .into_any_element();
        }
        if caps.auth == Auth::None {
            let note: String = if p == Provider::NotConnected {
                "No provider connected yet. Pick one, then add its key or sign in. Delu makes no reads until then.".into()
            } else {
                proxy_note()
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(show_title.then(|| label(title)))
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(ink(Token::Ink3))
                        .child(note),
                )
                .into_any_element();
        }
        // A built-in key (a personal build) is not shown, not editable and cannot be revealed.
        let from_builtin = !p.is_local() && !prefs.key_saved(p) && builtin::present(p);
        if removing && !from_builtin {
            let removing_in_use = in_use_provider(prefs) == Some(p);
            let remove_text = if removing_in_use {
                format!(
                    "Remove your {} key? Delu stops until you choose another provider.",
                    p.name()
                )
            } else {
                format!("Remove your {} key?", p.name())
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(show_title.then(|| label(title)))
                .child(
                    div()
                        .debug_selector({
                            let t = remove_text.clone();
                            move || t
                        })
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(ink(Token::Ink2))
                        .child(remove_text),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            key_stop(button("reader-remove-yes", "Remove", 34.), window, cx)
                                .on_click(
                                    cx.listener(move |w, _, _, cx| w.reader_remove_key(p, cx)),
                                ),
                        )
                        .child(
                            key_stop(button("reader-remove-no", "Cancel", 34.), window, cx)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.global_mut::<ReaderUi>().removing = false;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element();
        }
        // Tab landing on the empty field starts typing in it, as a click does.
        let editing = editing || {
            let tabbed = !p.is_local()
                && !from_builtin
                && shown_key_text(keyed, prefs.key_hint(p)).is_none()
                && crate::design::focus::handle(&"reader-key".into(), window, cx)
                    .is_focused(window);
            if tabbed {
                type_key(p, window, cx);
            }
            tabbed
        };
        let face = if p.is_local() {
            input_face("reader-key")
                .child(glyph("delu-key", 16., ink(Token::Ink3)))
                .child(p.address())
        } else if from_builtin {
            input_face("reader-key")
                .child(glyph("delu-key", 16., ink(Token::Ink3)))
                .child(div().text_color(ink(Token::Ink3)).child(builtin::label(p)))
        } else if editing {
            // The caret's place is shown with the app's ring, outside the
            // field's own clipped edge (the field draws only its text).
            let ring = field.read(cx).is_focused(window);
            div()
                .id("reader-key-wrap")
                .relative()
                .flex_1()
                .min_w_0()
                .child(
                    input_face("reader-key")
                        .when(ring, |d| d.border_color(ink(Token::Focus)))
                        .child(glyph("delu-key", 16., ink(Token::Ink3)))
                        .child(div().flex_1().min_w_0().child(field.clone())),
                )
                .when(ring, |d| {
                    d.child(crate::design::focus::ring(if td() { 10. } else { 6. }))
                })
        } else {
            let shown = shown_key_text(keyed, prefs.key_hint(p));
            // With a saved key the hint face shrinks to its text so
            // Replace and Remove sit on the same line (the mockup). At
            // touch width the face takes its own line instead (below).
            let keyed_face = shown.is_some();
            let face = input_face("reader-key")
                .when_some(shown.as_deref(), |d, s| d.aria_label(spoken_key(s)))
                .when(keyed_face && !td(), |d| d.flex_none())
                .cursor_text()
                .child(glyph("delu-key", 16., ink(Token::Ink3)))
                .child(match shown {
                    Some(s) => div().child(s),
                    None => div()
                        .text_color(ink(Token::Ink3))
                        .child(format!("Paste your {} key", p.name())),
                })
                .on_click(cx.listener(move |_, _, window, cx| {
                    type_key(p, window, cx);
                    cx.notify();
                }));
            key_stop(face, window, cx)
        };
        let mut actions: Vec<AnyElement> = Vec::new();
        // While a save stands failed, the status line's Try again is the
        // one save button; Connect and use would only say the same, twice.
        if !p.is_local() && !alpha_builtin && !store_failed {
            // Before any key is saved the button is "Connect and use";
            // with one saved it is Replace (paste a new key). While the
            // field is being edited the button submits what was typed,
            // exactly as Enter does.
            let paste_label = if prefs.key_saved(p) {
                "Replace"
            } else {
                "Connect and use"
            };
            actions.push(
                key_stop(button("reader-paste", paste_label, 34.), window, cx)
                    .on_click(cx.listener(move |w, _, window, cx| {
                        // While editing, the button submits what was typed,
                        // exactly as Enter does. Otherwise it pastes the
                        // clipboard (and any typed draft dies with that
                        // save, the field cleared behind the hint face).
                        let typed = {
                            let ui = cx.global::<ReaderUi>();
                            ui.editing
                                .then(|| ui.field.read(cx).text.trim().to_owned())
                                .filter(|t| !t.is_empty())
                        };
                        if let Some(t) = typed {
                            w.reader_save_key(p, &t, cx);
                            return;
                        }
                        // The clipboard goes through the same cleaning as
                        // a paste into the field (review L5), and says so
                        // plainly when it holds no key.
                        crate::clipboard::read_then(w, window, cx, move |w, item, _, cx| {
                            match clipboard_key(item) {
                                Ok(t) => w.reader_save_key(p, &t, cx),
                                Err(why) => {
                                    cx.global_mut::<ReaderUi>().key_error = Some(why.to_owned());
                                    cx.notify();
                                }
                            }
                        });
                    }))
                    .into_any_element(),
            );
        }
        // Local rows make no check call of their own here: the probe (On this
        // computer, above) is the real answer, never a button that guesses.
        if keyed && !p.is_local() && !from_builtin {
            actions.push(
                key_stop(button("reader-remove", "Remove", 34.), window, cx)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.global_mut::<ReaderUi>().removing = true;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        // At touch width the key field takes its own line and the actions
        // sit beside each other under it: a wrapping row stranded Remove
        // alone on its line, which reads as a second, lonelier choice.
        let row: AnyElement = if td() {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().flex().items_center().child(face))
                .children(
                    (!actions.is_empty())
                        .then(|| div().flex().items_center().gap(px(8.)).children(actions)),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(face)
                .children(actions)
                .into_any_element()
        };
        // The one fact line before a key exists: where the key stays and
        // where paragraphs go. Nothing else says it before a key is
        // pasted; the full facts live in "What leaves this device".
        // Bare (Getting started) carries no fact line, and a failed save
        // shows none either: the status sentence above is the one truth
        // for what happened.
        // A key that goes at quit is said wherever one is typed, the tour and a
        // replacement included.
        let help: Option<String> = if alpha_builtin || store_failed || p.caps().auth != Auth::ApiKey
        {
            None
        } else if bare || prefs.key_saved(p) {
            (kept_in == KeptIn::Session).then(|| "Key kept until you quit".to_owned())
        } else {
            let kept = match kept_in {
                KeptIn::Session => "Key kept until you quit",
                KeptIn::Keychain => "Key stays in the keychain",
                KeptIn::Unknown => "Key stays in the keychain if there is one",
            };
            Some(format!("{kept} \u{b7} paragraphs go to {}", p.send_host()))
        };
        let unavailable_card = (p == Provider::OpenCode)
            .then(|| opencode_unavailable_model(cx))
            .flatten()
            .filter(|m| m == &shown_model(cx, prefs, p).0)
            .map(|m| {
                let (card_title, body, action) =
                    delu_ai::opencode_not_available_copy(Provider::model_label(&m));
                div()
                    .id("reader-opencode-unavailable")
                    .debug_selector(|| "reader-opencode-unavailable".into())
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight(650.))
                            .text_color(ink(Token::Ink))
                            .child(card_title),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(ink(Token::Ink2))
                            .child(body),
                    )
                    .child(
                        div().flex().child(
                            key_stop(button("reader-opencode-fallback", action, 34.), window, cx)
                                .on_click(cx.listener(|w, _, _, cx| {
                                    w.set_pref(
                                        |prefs| {
                                            prefs.reader.set_model_for(
                                                Provider::OpenCode,
                                                delu_ai::OPENCODE_PAID_FALLBACK_MODEL,
                                            );
                                            prefs.reader.opencode_not_available = None;
                                        },
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        ),
                    )
                    .into_any_element()
            });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(show_title.then(|| label(title)))
            .child(row)
            .children(unavailable_card)
            .children(status)
            .children(wrong_service.map(|(other, text)| {
                div()
                    .id("reader-wrong-service")
                    .debug_selector(|| "reader-wrong-service".into())
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(if td() { 13. } else { 12.5 }))
                    .text_color(ink(Token::Ink3))
                    .child(div().child(text))
                    .child(
                        button(
                            "reader-wrong-service-switch",
                            format!("Use {} instead", other.name()),
                            34.,
                        )
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.set_pref(|prefs| prefs.reader.pick_provider(other), cx);
                            w.reader_start_key_check(other, cx);
                            cx.notify();
                        })),
                    )
                    .into_any_element()
            }))
            .children(help.map(|h| {
                row_text(h)
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(ink(Token::Ink3))
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// Whether an accepted check for `p` should switch what is in use to
    /// it: a deliberate "Connect and use" recorded the pending switch at
    /// save time, and with nothing connected in use an accepted key comes
    /// into use by itself. Consumes the pending mark either way.
    fn reader_take_pending_activation(&mut self, p: Provider, cx: &mut Context<Self>) -> bool {
        let pending = cx.global_mut::<ReaderUi>().pending_activate.remove(&p);
        pending || nothing_connected_in_use(cx, &crate::settings::prefs().reader)
    }

    /// Switches what Delu uses to `p` (the row's Use, or a key the check
    /// accepted): the sentence changes, a toast says "Delu now uses
    /// <provider> with <model>." with Undo (unless the consent sheet is up and says it
    /// instead), and focus goes to the sentence on the next Settings render. Looking at a row never calls this.
    pub(crate) fn reader_activate(&mut self, p: Provider, cx: &mut Context<Self>) {
        let prefs_now = crate::settings::prefs().reader;
        if prefs_now.provider == p {
            return;
        }
        let prev = prefs_now.provider;
        // The server on show is the one the run goes to: saved with its address.
        if p == Provider::OnThisComputer
            && !Provider::custom_address_in_use(&prefs_now)
            && !p.saved_custom_refused(&prefs_now)
            && let Some(shown) = local_found_for(cx, p)
        {
            self.set_pref(|prefs| prefs.reader.adopt_local(&shown), cx);
        }
        let prefs_now = crate::settings::prefs().reader;
        let found = local_found_for(cx, p);
        let name = sentence_provider_name(p, &prefs_now, found.as_ref());
        let (shown_id, _) = shown_model(cx, &prefs_now, p);
        let model_label = p.label_for(&shown_id);
        let title: SharedString = if model_label.is_empty() {
            format!("Delu now uses {name}.").into()
        } else {
            format!("Delu now uses {name} with {model_label}.").into()
        };
        // Snapshot exactly what the switch changes, before it changes
        // it; a newer switch takes the old offer (and its toast) away.
        let generation = {
            let ui = cx.global_mut::<ReaderUi>();
            ui.switch_gen += 1;
            let generation = ui.switch_gen;
            let old_title = ui
                .switch_undo
                .replace(SwitchUndo {
                    generation,
                    prev_provider: prev,
                    prev_model: prefs_now.model.clone(),
                    prev_picks: prefs_now.model_picks.clone(),
                    prev_consent_once: prefs_now.consent_once,
                    prev_consent_declined: prefs_now.consent_declined,
                    prev_consent_version: prefs_now.consent_version,
                    prev_pending: ui.pending_activate.clone(),
                    toast_title: title.clone(),
                })
                .map(|o| o.toast_title);
            ui.focus_sentence = true;
            ui.pending_activate.remove(&p);
            if let Some(old) = old_title {
                crate::design::toast::dismiss_where(self.window, |_, t| t == &*old, cx);
            }
            generation
        };
        self.set_pref(|prefs| prefs.reader.pick_provider(p), cx);
        if p.is_remote() {
            crate::delu_consent::key_saved(self, cx, p);
            // One surface announces the switch: the consent sheet names the provider and
            // what leaves, so with it up (just opened, or already) the toast and its Undo are
            // not offered over its title. Once consent is answered the toast speaks alone.
            if crate::delu_consent::is_open(cx, cx.entity_id()) {
                cx.global_mut::<ReaderUi>().switch_undo = None;
                return;
            }
        }
        let ws = cx.entity().downgrade();
        let toast = crate::design::Toast::new(crate::design::ToastTone::Success, title).action(
            "Undo",
            move |_window, cx| {
                let _ = ws.update(cx, |w, cx| w.reader_undo_switch(generation, cx));
            },
        );
        self.show_toast_with(toast, cx);
    }

    /// Ends the switch Undo offer at once: snapshot dropped, its toast
    /// dismissed where it stands. Called by every key removal,
    /// replacement, sign-out and consent change, for any provider
    /// (review round 2): the offer was made against that state and
    /// must not outlive it. A cleared yes is never restored by
    /// anything but the person saying yes again.
    pub(crate) fn end_switch_offer(&mut self, cx: &mut Context<Self>) {
        // Consent can be answered before the settings page ever ensured
        // ReaderUi (the Getting started flow): no global, no offer.
        if !cx.has_global::<ReaderUi>() {
            return;
        }
        let title = cx
            .global_mut::<ReaderUi>()
            .switch_undo
            .take()
            .map(|s| s.toast_title);
        if let Some(t) = title {
            crate::design::toast::dismiss_where(self.window, |_, title| title == &*t, cx);
        }
    }

    /// Undo a switch (the toast's action): restores exactly what the
    /// switch changed (provider, model picks, consent answers, pending
    /// marks), generation-checked so a newer switch replaces the offer.
    /// Never opens the consent sheet: the restored provider was in use
    /// before, under whatever answer stood then.
    pub(crate) fn reader_undo_switch(&mut self, generation: u64, cx: &mut Context<Self>) {
        let snap = {
            let ui = cx.global_mut::<ReaderUi>();
            match &ui.switch_undo {
                Some(s) if s.generation == generation => ui.switch_undo.take(),
                _ => None,
            }
        };
        let Some(snap) = snap else { return };
        // Second guard (review round 2): the way back must still be
        // there at the press: the provider it returns to still has its
        // key or sign-in, and consent stands exactly as the snapshot
        // recorded it. Otherwise nothing happens and nothing is
        // switched on; a cleared yes is never restored here.
        {
            let prefs_now = crate::settings::prefs().reader;
            let still_has = match snap.prev_provider {
                // Nothing in use needs no key: Undo back to it always works
                // (the key that was just connected stays saved).
                Provider::NotConnected => true,
                Provider::ChatGpt => prefs_now.chatgpt_account().is_some(),
                p if p.is_local() => true,
                p => prefs_now.key_saved(p),
            };
            let consent_same = prefs_now.consent_once == snap.prev_consent_once
                && prefs_now.consent_declined == snap.prev_consent_declined
                && prefs_now.consent_version == snap.prev_consent_version;
            if !still_has || !consent_same {
                return;
            }
        }
        self.set_pref(
            |prefs| {
                prefs.reader.provider = snap.prev_provider;
                prefs.reader.model = snap.prev_model.clone();
                prefs.reader.model_picks = snap.prev_picks.clone();
                prefs.reader.consent_once = snap.prev_consent_once;
                prefs.reader.consent_declined = snap.prev_consent_declined;
                prefs.reader.consent_version = snap.prev_consent_version;
            },
            cx,
        );
        cx.global_mut::<ReaderUi>().pending_activate = snap.prev_pending.clone();
        cx.notify();
    }

    /// Removes `p`'s key: the secret, its hint, consent, check state and
    /// pending mark go; removing the key in use leaves nothing in use.
    /// A store failure keeps the key and stands the detail back up with
    /// `store_failed`, whose retry button removes again (review L2).
    /// The switch toast dies with its key (review H3).
    pub(crate) fn reader_remove_key(&mut self, p: Provider, cx: &mut Context<Self>) {
        let secrets = cx.global::<ReaderUi>().secrets.clone();
        if put_key(&secrets, p, "").is_err() {
            let ui = cx.global_mut::<ReaderUi>();
            ui.removing = false;
            ui.store_failed = true;
            cx.notify();
            return;
        }
        // The store took the removal and told the key state: the hint goes from the record.
        self.reader_settle_saved_keys(cx);
        self.set_pref(
            |prefs| {
                // The permission goes with the key in use, which leaves nothing in use;
                // Delu never picks another by itself. Another provider's key takes nothing.
                if prefs.reader.provider == p {
                    prefs.reader.forget();
                    prefs.reader.pick_provider(Provider::NotConnected);
                }
            },
            cx,
        );
        {
            let ui = cx.global_mut::<ReaderUi>();
            ui.removing = false;
            ui.store_failed = false;
            ui.pending_activate.remove(&p);
            ui.key_checks.remove(&p);
            // Never reset the generation (review H1).
            *ui.check_gens.entry(p).or_insert(0) += 1;
            ui.wrong_service.remove(&p);
        }
        // Any key removal, for any provider, ends the Undo offer.
        self.end_switch_offer(cx);
        self.reader_apply_prefs(cx);
        cx.notify();
    }

    /// Saves a typed or pasted key for `p` (the provider its field was
    /// opened for): hint, pending activation when this is a first connect
    /// for `p`, consent trigger, and the shared check. The field clears
    /// and closes on success; a store failure keeps it open with its text.
    /// An empty text is never saved as a key (review L2).
    pub(crate) fn reader_save_key(&mut self, p: Provider, text: &str, cx: &mut Context<Self>) {
        if text.trim().is_empty() {
            return;
        }
        let secrets = cx.global::<ReaderUi>().secrets.clone();
        let deliberate = !crate::settings::prefs().reader.key_saved(p);
        if put_key(&secrets, p, text).is_err() {
            cx.global_mut::<ReaderUi>().store_failed = true;
            cx.notify();
            return;
        }
        // Any key replacement ends the Undo offer (review round 2).
        self.end_switch_offer(cx);
        clear_opencode_unavailable(self, cx);
        self.reader_set_key_refused(p, false, cx);
        // The store took the key and told the key state: the hint reaches the record.
        self.reader_settle_saved_keys(cx);
        // With nothing in use a saved key comes into use at once, on the record alone: "is AI
        // set up" is the key on record and the consent, so it cannot wait for a read of the
        // secret and a round trip to the provider (an offline start, a locked keychain, a
        // refused prompt left a saved key that was never in use). The check below only says
        // how the key fares (Key refused, Try again). A first connect while another provider
        // is in use is "Connect and use": that switch is the person's, and waits for the
        // check to accept the key so a mistyped key never takes the place of one that works.
        // A replace never switches by itself.
        // The switch announces itself (the consent sheet, or the toast once consent is
        // answered); only a key that does not switch asks on its own.
        let prefs_now = crate::settings::prefs().reader;
        let switches = nothing_connected_in_use(cx, &prefs_now) && prefs_now.provider != p;
        if nothing_connected_in_use(cx, &prefs_now) {
            self.reader_activate(p, cx);
        } else if deliberate {
            cx.global_mut::<ReaderUi>().pending_activate.insert(p);
        }
        if !switches {
            crate::delu_consent::key_saved(self, cx, p);
        }
        self.reader_apply_prefs(cx);
        {
            let field = cx.global::<ReaderUi>().field.clone();
            field.update(cx, |f, cx| f.set_text("", cx));
            let ui = cx.global_mut::<ReaderUi>();
            ui.editing = false;
            ui.key_provider = None;
            ui.store_failed = false;
            ui.key_error = None;
            ui.removing = false;
        }
        self.reader_start_key_check(p, cx);
        cx.notify();
    }

    /// The provider answered a run with the saved key, or refused it: `asked` is who the run
    /// went to, which counts only while it is still the one in use.
    pub(crate) fn reader_note_key_answer(
        &mut self,
        asked: &delu_ai::ProviderKind,
        refused: bool,
        cx: &mut Context<Self>,
    ) {
        let prefs = crate::settings::prefs().reader;
        let p = prefs.provider;
        if p.caps().auth == Auth::ApiKey && p.kind_in(&prefs).as_ref() == Some(asked) {
            self.reader_set_key_refused(p, refused, cx);
        }
    }

    fn reader_set_key_refused(&mut self, p: Provider, refused: bool, cx: &mut Context<Self>) {
        // the newest answer is the one that counts, over this session's key check too
        if cx.has_global::<ReaderUi>() {
            let checks = &mut cx.global_mut::<ReaderUi>().key_checks;
            if refused {
                checks.insert(p, KeyCheck::Refused);
            } else if checks.get(&p) == Some(&KeyCheck::Refused) {
                checks.remove(&p);
            }
        }
        if crate::settings::prefs().reader.key_refused(p) != refused {
            self.set_pref(|prefs| prefs.reader.set_key_refused(p, refused), cx);
        }
    }

    /// Runs the one shared key check for `provider`: the lightest authenticated
    /// call it offers (its model list; for ChatGPT the validated sign-in result,
    /// no call at all). Triggered when a key is saved, a sign-in returns, Try
    /// again is pressed, or the wrong-service switch is used — never by picking
    /// a row, which only shows the stored result. Never blocks anything: the answer
    /// lands in the key field when it arrives, and a success also fills the
    /// picker's live list. Local servers and dev-proxy entries have no key here
    /// to check and keep their own words.
    pub(crate) fn reader_start_key_check(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if provider.is_dev_proxy() || provider.is_local() {
            return;
        }
        if provider == Provider::ChatGpt {
            let account = crate::settings::prefs()
                .reader
                .chatgpt_account()
                .map(str::to_owned);
            let signed_in = account.is_some();
            {
                let ui = cx.global_mut::<ReaderUi>();
                match account {
                    Some(who) => {
                        ui.key_checks.insert(provider, KeyCheck::Works(who));
                    }
                    None => {
                        ui.key_checks.remove(&provider);
                        ui.pending_activate.remove(&provider);
                    }
                }
            }
            // A returned sign-in is its check: accepted, it comes into use
            // (deliberate "Sign in and use", or nothing connected in use).
            if signed_in && self.reader_take_pending_activation(provider, cx) {
                self.reader_activate(provider, cx);
            }
            cx.notify();
            return;
        }
        let Some(kind) = provider.kind() else {
            return;
        };
        if provider.caps().auth != Auth::ApiKey {
            return;
        }
        let secrets = cx.global::<ReaderUi>().secrets.clone();
        // The check is one of the two readers of the secret (with the request
        // path); the value itself never reaches a view.
        let key = match try_resolve_key(&secrets, provider) {
            Ok(Some(key)) => key,
            // The record said saved and the store has nothing (the read told the key state,
            // which clears the record): the key is gone, and Settings now says Add key.
            Ok(None) => {
                self.reader_settle_saved_keys(cx);
                let ui = cx.global_mut::<ReaderUi>();
                ui.key_checks.remove(&provider);
                *ui.check_gens.entry(provider).or_insert(0) += 1;
                cx.notify();
                return;
            }
            // A person asked and the store did not answer: say so, with Try again.
            Err(KeyUnreachable) => {
                let ui = cx.global_mut::<ReaderUi>();
                ui.key_checks.insert(provider, KeyCheck::Unreachable);
                *ui.check_gens.entry(provider).or_insert(0) += 1;
                cx.notify();
                return;
            }
        };
        let generation = {
            let ui = cx.global_mut::<ReaderUi>();
            let gen_now = ui.check_gens.entry(provider).or_insert(0);
            *gen_now += 1;
            ui.key_checks.insert(provider, KeyCheck::Checking);
            ui.wrong_service.remove(&provider);
            *gen_now
        };
        let mut auth = delu_llm::Auth::default();
        // The check path may look at the key's prefix to name a likely wrong
        // service on refusal; decide it synchronously here, while the key is
        // still inside its `SecretValue`, so no plain copy of the secret is
        // held across the await. The secret itself moves into `Auth` only.
        let suspected = wrong_service_for(provider, key.expose());
        // The answer counts only for this very key (review H1): captured
        // alongside the generation, compared again when it lands.
        let asked_key = key.clone();
        auth.api_key = Some(key);
        let config =
            delu_ai::ProviderConfig::new(kind, provider.models().first().copied().unwrap_or(""));
        let http = key_check_http();
        cx.spawn(async move |this, cx| {
            let result = delu_llm::check_key(&*http, &config, &auth).await;
            let _ = this.update(cx, |w, cx| {
                let accepted = {
                    let secrets_now = cx.global::<ReaderUi>().secrets.clone();
                    let ui = cx.global_mut::<ReaderUi>();
                    // A newer save owns this provider now; drop the stale answer.
                    if ui.check_gens.get(&provider) != Some(&generation) {
                        return;
                    }
                    // And an answer counts only for the very key it was
                    // asked with: the secret on file must still be it.
                    if try_resolve_key(&secrets_now, provider)
                        .ok()
                        .flatten()
                        .as_ref()
                        .map(|k| k.expose())
                        != Some(asked_key.expose())
                    {
                        return;
                    }
                    match &result {
                        Ok(ids) => {
                            ui.live_models.insert(provider, ids.clone());
                            ui.key_checks.insert(
                                provider,
                                KeyCheck::Works(ids.first().cloned().unwrap_or_default()),
                            );
                            true
                        }
                        Err(e) => {
                            // A refusal and an unconfirmed (empty-list) answer both
                            // leave open that the key belongs elsewhere.
                            let may_be_other_service = matches!(
                                e,
                                delu_llm::KeyCheckError::Refused
                                    | delu_llm::KeyCheckError::Unconfirmed
                            );
                            // On the web a transport failure is opaque: offline it
                            // is honestly "no internet"; online it stays unchecked
                            // (it may be a refusal the browser would not show).
                            let check = KeyCheck::from(e);
                            let check = if check == KeyCheck::Unchecked && !browser_online() {
                                KeyCheck::NoNetwork
                            } else {
                                check
                            };
                            ui.key_checks.insert(provider, check);
                            if may_be_other_service {
                                match suspected {
                                    Some(other) => {
                                        ui.wrong_service.insert(provider, other);
                                    }
                                    None => {
                                        ui.wrong_service.remove(&provider);
                                    }
                                }
                            }
                            false
                        }
                    }
                };
                match &result {
                    Ok(_) => w.reader_set_key_refused(provider, false, cx),
                    Err(delu_llm::KeyCheckError::Refused) => {
                        w.reader_set_key_refused(provider, true, cx);
                    }
                    Err(_) => {}
                }
                // Accepted (Works) only: a deliberate "Connect and use" while another
                // provider is in use switches now. Any other answer (refused, failed,
                // offline) clears the pending switch: it must not fire on a later
                // retry's Works without a fresh deliberate press (review L3).
                if accepted && w.reader_take_pending_activation(provider, cx) {
                    w.reader_activate(provider, cx);
                } else if !accepted {
                    cx.global_mut::<ReaderUi>()
                        .pending_activate
                        .remove(&provider);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Marks a local probe running and returns its generation. The caller spawns the
    /// actual probe ([`Self::spawn_local_probe`]) so render-time starts can flip the
    /// state synchronously first.
    fn begin_local_probe(&mut self, cx: &mut Context<Self>) -> u64 {
        // A look begun for any other reason replaces the one a waiting
        // press asked for: that press is dropped (and its window redrawn),
        // never left waiting on a look that will not land for it.
        let (probe_gen, dropped) = {
            let ui = cx.global_mut::<ReaderUi>();
            ui.local_probe = LocalProbe::Probing;
            ui.local_probe_gen += 1;
            ui.local_error = None;
            // Any begin spends this opening's one look, so the due check in
            // begin_local_probe_if_due does not start a second one behind it.
            ui.local_rechecked = true;
            let probe_gen = ui.local_probe_gen;
            (
                probe_gen,
                ui.press_recheck.take_if(|p| p.probe_gen != probe_gen),
            )
        };
        if let Some(p) = dropped {
            notify_press_dropped(p, cx);
        }
        probe_gen
    }

    /// The discovery probe: one short look, under one deadline, at every default port
    /// and at the saved address, through the no-proxy transport. Nothing is polled; the
    /// answer lands once.
    pub(crate) fn spawn_local_probe(&mut self, generation: u64, cx: &mut Context<Self>) {
        self.spawn_local_look(generation, false, cx);
    }

    /// [`Self::spawn_local_probe`], or with `saved_only` a look at the saved server alone:
    /// the other ports are asked only while the person is looking at the setting.
    fn spawn_local_look(&mut self, generation: u64, saved_only: bool, cx: &mut Context<Self>) {
        // A saved address is asked too, with its own key, so it is found where it is.
        let saved = {
            let prefs = crate::settings::prefs().reader;
            let root = if saved_only {
                saved_root(&prefs)
            } else {
                Provider::custom_address_in_use(&prefs)
                    .then(|| normalize_local_address(&prefs.local_address))
                    .flatten()
            };
            root.map(|root| {
                let kind = match prefs.local_kind {
                    LocalKind::Ollama => delu_llm::LocalServerKind::Ollama,
                    LocalKind::LmStudio => delu_llm::LocalServerKind::LmStudio,
                    LocalKind::Custom => delu_llm::LocalServerKind::Custom,
                };
                // Nobody pressed anything for this look, so it never opens the key store: a saved
                // server that wants its key is asked without one here, and with it when the person
                // opens the picker or uses the address (see `reader_fetch_models`).
                (root, kind, None::<String>)
            })
        };
        cx.spawn(async move |this, cx| {
            let http = cx
                .try_read_global::<ReaderUi, _>(|ui, _| ui.local_http_test.clone())
                .flatten()
                .unwrap_or_else(crate::delu_egress::local_http);
            let roots: Vec<(String, delu_llm::LocalServerKind)> = delu_llm::LOCAL_ROOTS
                .iter()
                .filter(|_| !saved_only)
                .map(|(root, kind)| ((*root).to_owned(), *kind))
                .collect();
            let typed = async {
                let (root, kind, key) = saved.as_ref()?;
                delu_llm::probe_local_server(&*http, root, *kind, key.as_deref(), 1_500)
                    .await
                    .ok()
            };
            let (typed, found) = futures::future::join(
                typed,
                delu_llm::discover_local_servers(&*http, &roots, 1_500),
            )
            .await;
            let mut servers: Vec<delu_llm::DiscoveredLocalServer> = Vec::new();
            for server in typed.into_iter().chain(found) {
                if !servers.iter().any(|s| saved_form(s) == saved_form(&server)) {
                    servers.push(server);
                }
            }
            let _ = this.update(cx, |w, cx| {
                if saved_only {
                    // What an earlier look listed stays listed.
                    let prefs = crate::settings::prefs().reader;
                    let saved = (prefs.local_kind, prefs.local_address.trim().to_owned());
                    let others = cx.global::<ReaderUi>().local_servers.iter();
                    servers.extend(others.filter(|s| saved_form(s) != saved).cloned());
                }
                w.finish_local_probe(generation, servers, cx);
            });
        })
        .detach();
    }

    /// A Check me's one look at the saved server, when the saved model was not on its
    /// list. `again` starts anew even while a look is out.
    pub(crate) fn reader_probe_saved_server(&mut self, again: bool, cx: &mut Context<Self>) {
        if !cx.has_global::<ReaderUi>()
            || (!again && cx.global::<ReaderUi>().local_probe == LocalProbe::Probing)
        {
            return;
        }
        let generation = self.begin_local_probe(cx);
        self.spawn_local_look(generation, true, cx);
        cx.notify();
    }

    /// Begins and spawns discovery in one step (button, picker, and Getting
    /// started paths: the flow's AI screen calls this when it enters).
    pub(crate) fn reader_probe_local_now(&mut self, cx: &mut Context<Self>) {
        if !cx.has_global::<ReaderUi>() {
            return;
        }
        if cx.global::<ReaderUi>().local_probe == LocalProbe::Probing {
            return;
        }
        let generation = self.begin_local_probe(cx);
        self.spawn_local_probe(generation, cx);
        cx.notify();
    }

    /// Records a discovery answer: the row and picker learn what the server offers, and
    /// when the local row is chosen its saved kind (and a first model, when the saved
    /// one is not installed there) follows. A stale generation changes nothing.
    fn finish_local_probe(
        &mut self,
        generation: u64,
        servers: Vec<delu_llm::DiscoveredLocalServer>,
        cx: &mut Context<Self>,
    ) {
        // Stale look: it ends here. A press waiting on this very look is
        // dropped with it (its window redrawn), never left Some.
        let stale_dropped = {
            let ui = cx.global_mut::<ReaderUi>();
            (ui.local_probe_gen != generation)
                .then(|| ui.press_recheck.take_if(|p| p.probe_gen == generation))
                .flatten()
        };
        if let Some(p) = stale_dropped {
            notify_press_dropped(p, cx);
            return;
        }
        if cx.global::<ReaderUi>().local_probe_gen != generation {
            return;
        }
        let prefs_now = crate::settings::prefs().reader;
        let nothing_connected = nothing_connected_in_use(cx, &prefs_now);
        let servers: Vec<delu_llm::DiscoveredLocalServer> =
            servers.into_iter().map(chat_only).collect();
        let found = choose_server(&servers, &prefs_now).and_then(|i| servers.get(i).cloned());
        let unpicked = !server_chosen(&prefs_now) && !servers.is_empty();
        let save: (
            Option<delu_llm::DiscoveredLocalServer>,
            Option<String>,
            bool,
        ) = {
            let ui = cx.global_mut::<ReaderUi>();
            if ui.local_probe_gen != generation {
                return;
            }
            ui.local_servers = servers;
            match &found {
                Some(found) => {
                    let ids: Vec<String> = found.models.iter().map(|m| m.id.clone()).collect();
                    ui.live_local_infos
                        .insert(Provider::OnThisComputer, found.models.clone());
                    ui.live_models.insert(Provider::OnThisComputer, ids.clone());
                    ui.local_found = Some(found.clone());
                    ui.local_probe = LocalProbe::Found;
                    ui.local_error = None;
                    // A saved address is never overwritten by discovery.
                    // Found with a model while its row is the one being
                    // looked at: connected, so it becomes active with the
                    // shown model (whichever surface is showing it) — but
                    // only when nothing connected is in use. Otherwise a
                    // deliberate choice (clicking the found row) switches.
                    let activate = ui.viewed == Some(Provider::OnThisComputer)
                        && nothing_connected
                        && !ids.is_empty()
                        && !Provider::OnThisComputer.saved_custom_refused(&prefs_now)
                        && !Provider::custom_address_in_use(&prefs_now);
                    let kind = ((prefs_now.provider == Provider::OnThisComputer || activate)
                        && !Provider::OnThisComputer.saved_custom_refused(&prefs_now)
                        && !Provider::custom_address_in_use(&prefs_now))
                    .then(|| found.clone());
                    // The shown default model is saved only into an empty
                    // pick, under the same guard as the kind save (the
                    // active row, or this activation): a saved pick is
                    // never overwritten by a probe. The pick compared here
                    // is this computer's own remembered model, never the
                    // single current model of whatever provider is in use.
                    let saved_local = prefs_now
                        .remembered_model(Provider::OnThisComputer)
                        .to_owned();
                    let model = probe_model_save(
                        &saved_local,
                        &pick_order(&found.models),
                        kind.is_some() || activate,
                    );
                    (kind, model, activate)
                }
                None => {
                    ui.local_probe = if unpicked {
                        LocalProbe::Listed
                    } else {
                        LocalProbe::NotFound
                    };
                    ui.local_found = None;
                    (None, None, false)
                }
            }
        };
        if save.0.is_some() || save.1.is_some() || save.2 {
            let (kind, model, activate) = save;
            self.set_pref(
                |p| {
                    if let Some(found) = &kind {
                        p.reader.adopt_local(found);
                    }
                    if let Some(m) = model {
                        p.reader.set_model_for(Provider::OnThisComputer, &m);
                    }
                },
                cx,
            );
            if activate {
                self.reader_activate(Provider::OnThisComputer, cx);
            }
        }
        // A press that waited on this look resumes here, once.
        self.reader_after_models_looked(cx);
        cx.notify();
    }

    /// "Use this address" for another server on this computer: shape and loopback-check
    /// the typed address at once, then (in the probe) verify it resolves here and that a
    /// server answers there. Only then is it saved, with its models.
    pub(crate) fn reader_use_local_address(&mut self, cx: &mut Context<Self>) {
        let field = cx.global::<ReaderUi>().local_field.clone();
        let text = field.read(cx).text.trim().to_owned();
        let refuse = |w: &mut Self, cx: &mut Context<Self>, why: String| {
            let ui = cx.global_mut::<ReaderUi>();
            ui.local_error = Some(why);
            ui.local_editing = false;
            w.reader_apply_prefs(cx);
            cx.notify();
        };
        if text.is_empty() {
            // Clearing the address goes back to the automatic search: nothing
            // saved, no stale refusal above it, discovery looks again.
            {
                let ui = cx.global_mut::<ReaderUi>();
                ui.local_error = None;
                ui.local_editing = false;
                ui.local_custom_open = None;
                ui.local_found = None;
                ui.local_probe = LocalProbe::Idle;
                ui.local_probe_gen += 1;
                ui.local_rechecked = false;
            }
            self.set_pref(
                |p| {
                    p.reader.local_address.clear();
                    p.reader.local_app = None;
                },
                cx,
            );
            cx.notify();
            return;
        }
        let Some(addr) = normalize_local_address(&text) else {
            refuse(self, cx, "Enter the address of the app.".into());
            return;
        };
        if let Err(e) = delu_llm::check_loopback_endpoint(&addr) {
            refuse(self, cx, e.to_string());
            return;
        }
        // A key pasted before any address was named belongs to the first one used.
        let prefs = crate::settings::prefs().reader;
        if prefs.local_key_address.is_empty()
            && prefs.key_saved(Provider::OnThisComputer)
            && let Some(at) = key_address(&addr)
        {
            self.set_pref(|p| p.reader.local_key_address = at, cx);
        }
        // The record first: a server with no saved key (or one saved for another address) never
        // opens the key store. A person pressed this, so a store that does not answer is told
        // ("couldn't open your saved key") and nothing is sent.
        let key = {
            let secrets = cx.global::<ReaderUi>().secrets.clone();
            match local_key_at(&secrets, &crate::settings::prefs().reader, &addr) {
                Ok(key) => {
                    self.reader_settle_saved_keys(cx);
                    key.map(|k| k.expose().to_owned()).filter(|k| !k.is_empty())
                }
                Err(KeyUnreachable) => {
                    refuse(self, cx, KEY_UNREACHABLE_LINE.into());
                    return;
                }
            }
        };
        let generation = self.begin_local_probe(cx);
        let test_http = cx.global::<ReaderUi>().local_http_test.clone();
        cx.spawn(async move |this, cx| {
            let http = test_http.unwrap_or_else(crate::delu_egress::local_http);
            let result: Result<delu_llm::DiscoveredLocalServer, String> =
                match delu_llm::loopback_resolution(&addr) {
                    Err(e) => Err(e.to_string()),
                    Ok(()) => delu_llm::probe_local_server(
                        &*http,
                        &addr,
                        delu_llm::LocalServerKind::Custom,
                        key.as_deref(),
                        2_000,
                    )
                    .await
                    .map(chat_only)
                    .map_err(|_| local_failure_line_for(LocalKind::Custom, false)),
                };
            let _ = this.update(cx, |w, cx| {
                let save = {
                    let ui = cx.global_mut::<ReaderUi>();
                    if ui.local_probe_gen != generation {
                        return;
                    }
                    ui.local_editing = false;
                    match &result {
                        Ok(found) => {
                            let ids: Vec<String> =
                                found.models.iter().map(|m| m.id.clone()).collect();
                            ui.live_local_infos
                                .insert(Provider::OnThisComputer, found.models.clone());
                            ui.live_models.insert(Provider::OnThisComputer, ids.clone());
                            ui.local_servers
                                .retain(|s| saved_form(s) != saved_form(found));
                            ui.local_servers.insert(0, found.clone());
                            ui.local_found = Some(found.clone());
                            ui.local_probe = LocalProbe::Found;
                            ui.local_error = None;
                            Some(ids)
                        }
                        Err(why) => {
                            ui.local_error = Some(why.clone());
                            ui.local_probe = if ui.local_found.is_some() {
                                LocalProbe::Found
                            } else {
                                LocalProbe::Idle
                            };
                            None
                        }
                    }
                };
                if let (Some(ids), Ok(found)) = (save, &result) {
                    let saved_local = crate::settings::prefs()
                        .reader
                        .remembered_model(Provider::OnThisComputer)
                        .to_owned();
                    let model = (!ids.is_empty() && !ids.iter().any(|id| id == &saved_local))
                        .then(|| pick_order(&found.models).into_iter().next())
                        .flatten();
                    // Stored as the literal it resolved to, never the typed
                    // name: nothing downstream re-resolves a literal. A typed
                    // default address simply becomes that app, with no stale
                    // address left; any other address is kept, whatever answers
                    // there.
                    let mut at = found.clone();
                    at.root = delu_llm::loopback_literal(&found.root)
                        .unwrap_or_else(|_| found.root.clone());
                    w.set_pref(
                        |p| {
                            p.reader.adopt_local(&at);
                            if let Some(m) = model {
                                p.reader.set_model_for(Provider::OnThisComputer, &m);
                            }
                        },
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The servers that answered, when there is a choice to make between them: one line
    /// each with its address, the chosen one ticked.
    fn local_server_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (servers, chosen) = {
            let ui = cx.global::<ReaderUi>();
            (
                ui.local_servers.clone(),
                ui.local_found.as_ref().map(saved_form),
            )
        };
        if servers.len() < 2 && (chosen.is_some() || servers.is_empty()) {
            return None;
        }
        let t = td();
        let rows = servers.iter().enumerate().map(|(i, server)| {
            let n = server.models.len();
            let line = format!(
                "{} \u{b7} {} \u{b7} {n} model{}",
                local_server_label(server.kind),
                shown_address(&server.root),
                if n == 1 { "" } else { "s" }
            );
            let picked = chosen.as_ref() == Some(&saved_form(server));
            let row = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(px(if t { 44. } else { 30. }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(if t { 13. } else { 12.5 }))
                        .text_color(ink(Token::Ink))
                        .child(line),
                );
            if picked {
                row.child(
                    div()
                        .id("reader-local-server-chosen")
                        .debug_selector(|| "reader-local-server-chosen".into())
                        .flex_none()
                        .child(glyph("check", 14., ink(Token::Ink))),
                )
            } else {
                // Nine default ports and one saved address is all a look can find.
                let id = SERVER_BUTTONS
                    .get(i)
                    .copied()
                    .unwrap_or("reader-local-server");
                row.child(
                    button(id, "Choose", 34.)
                        .on_click(cx.listener(move |w, _, _, cx| w.reader_choose_local(i, cx))),
                )
            }
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(rows.collect::<Vec<_>>())
                .into_any_element(),
        )
    }

    /// The person picked one of the listed servers: it is saved with its address, with
    /// its default model when the saved one is not there.
    pub(crate) fn reader_choose_local(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(found) = cx.global::<ReaderUi>().local_servers.get(index).cloned() else {
            return;
        };
        {
            let ui = cx.global_mut::<ReaderUi>();
            ui.live_local_infos
                .insert(Provider::OnThisComputer, found.models.clone());
            ui.live_models.insert(
                Provider::OnThisComputer,
                found.models.iter().map(|m| m.id.clone()).collect(),
            );
            ui.local_found = Some(found.clone());
            ui.local_probe = LocalProbe::Found;
            ui.local_error = None;
        }
        let saved = crate::settings::prefs()
            .reader
            .remembered_model(Provider::OnThisComputer)
            .to_owned();
        let model = (!found.models.iter().any(|m| m.id == saved))
            .then(|| pick_order(&found.models).into_iter().next())
            .flatten();
        self.set_pref(
            |p| {
                p.reader.adopt_local(&found);
                if let Some(m) = model {
                    p.reader.set_model_for(Provider::OnThisComputer, &m);
                }
            },
            cx,
        );
        self.reader_apply_prefs(cx);
        cx.notify();
    }

    /// The "On this computer" detail: what the probe found (or that nothing answered),
    /// the privacy line, another server's address with its optional key.
    fn local_server_field(
        &self,
        prefs: &ReaderPrefs,
        bare: bool,
        show_title: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (probe, found, error, local_field, local_editing, custom_open, typed) = {
            let ui = cx.global::<ReaderUi>();
            let typed = ui.local_field.read(cx).text.clone();
            (
                ui.local_probe,
                ui.local_found.clone(),
                ui.local_error.clone(),
                ui.local_field.clone(),
                ui.local_editing,
                ui.local_custom_open,
                typed,
            )
        };
        let t = td();
        let small = px(if t { 13. } else { 12.5 });
        // A saved custom address that no longer passes at use is refused in
        // plain words here; nothing was sent to it (see `kind_in_checked`).
        let refused_custom = Provider::OnThisComputer.saved_custom_refused(prefs);
        if bare {
            // Getting started: say it once, on the tile. Below the tile only
            // what the tile cannot do — a model choice when more than one
            // model answered, the try-again guidance when nothing usable
            // did, and nothing at all while looking or when the one found
            // model needs no choice. No heading repeats the tile's name.
            // With several servers running, which one is the first choice to make.
            let list = self.local_server_list(cx);
            let with_list = |rest: AnyElement| match list {
                Some(list) => div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(list)
                    .child(rest)
                    .into_any_element(),
                None => rest,
            };
            let models = found.as_ref().map_or(0, |f| f.models.len());
            if found.is_some() && models > 1 {
                let open = cx.global::<ReaderUi>().model_open;
                let field = self.model_field_for(
                    viewed_provider(cx, prefs),
                    prefs,
                    open,
                    window,
                    cx,
                    false,
                );
                return with_list(field);
            }
            if found.is_some() && models == 1 {
                return with_list(div().into_any_element());
            }
            if found.is_none() && probe == LocalProbe::Probing {
                return with_list(div().into_any_element());
            }
            let (line, _) = local_status_line(found.as_ref(), probe, prefs, refused_custom);
            let mut col = div().flex().flex_col().gap(px(8.)).child(
                div()
                    .id("reader-local-status")
                    .debug_selector(|| "reader-local-status".into())
                    .text_size(small)
                    .line_height(px(if t { 19. } else { 18. }))
                    .text_color(ink(Token::Ink3))
                    .child(line),
            );
            if probe != LocalProbe::Probing && !refused_custom {
                col = col.child(div().flex().gap(px(8.)).child(try_again_button(bare, cx)));
            }
            return with_list(col.into_any_element());
        }
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(show_title.then(|| label("On this computer")));
        let (line, good) = local_status_line(found.as_ref(), probe, prefs, refused_custom);
        col = col.child(
            div()
                .id("reader-local-status")
                .debug_selector(|| "reader-local-status".into())
                .flex()
                .items_start()
                .gap(px(6.))
                .text_size(small)
                .line_height(px(if t { 19. } else { 18. }))
                .text_color(if good {
                    ink(Token::Ink)
                } else {
                    ink(Token::Ink3)
                })
                .when(good, |d| {
                    d.child(div().flex_none().mt(px(2.)).child(glyph(
                        "check",
                        14.,
                        ink(Token::Ink),
                    )))
                })
                .child(div().flex_1().min_w_0().child(line)),
        );
        col = col.children(self.local_server_list(cx));
        col = col.child(
            div()
                .text_size(small)
                .line_height(px(if t { 19. } else { 18. }))
                .text_color(ink(Token::Ink2))
                .child(local_privacy_line(
                    found
                        .as_ref()
                        .and_then(|f| f.kind.app_name())
                        .unwrap_or("an app"),
                )),
        );
        // Try again belongs to the states with nothing to show: still looking is
        // excluded above, and a server with models needs no nudge (opening the model
        // menu refetches its list). A found server with no models keeps the button.
        let settled_found = found.as_ref().is_some_and(|f| !f.models.is_empty());
        if probe != LocalProbe::Probing && !settled_found && !refused_custom {
            col = col.child(div().flex().gap(px(8.)).child(try_again_button(bare, cx)));
        }
        // Another app on this computer; most people never need it: behind a small
        // control, closed by default, open while a custom address is in use (or
        // while the person left it open). The key field lives only inside it.
        let custom_in_use = !prefs.local_address.trim().is_empty();
        let custom_shown = custom_open.unwrap_or(custom_in_use);
        // Same disclosure shape as "More": chevron shows the state at a glance.
        col = col.child(
            div()
                .id("reader-local-custom-toggle")
                .debug_selector(|| "reader-local-custom-toggle".into())
                .mt(px(2.))
                .h(px(if t { 44. } else { 30. }))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .child(glyph(
                    if custom_shown {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    16.,
                    ink(Token::Ink3),
                ))
                .child(
                    div()
                        .text_size(px(if t { 15. } else { 13. }))
                        .font_weight(FontWeight(650.))
                        .text_color(ink(Token::Ink))
                        .child("Use another address"),
                )
                .on_click(cx.listener(move |_w, _, _, cx| {
                    let ui = cx.global_mut::<ReaderUi>();
                    ui.local_custom_open = Some(!custom_shown);
                    cx.notify();
                })),
        );
        if custom_shown {
            let face = {
                let base = input_face("reader-local-address");
                if local_editing {
                    base.child(div().flex_1().min_w_0().child(local_field.clone()))
                } else {
                    base.child(if typed.is_empty() {
                        div()
                            .text_color(ink(Token::Ink3))
                            .child("http://127.0.0.1:8080/v1")
                    } else {
                        div().child(typed.clone())
                    })
                    .cursor_text()
                    .on_click(cx.listener(|_, _, window, cx| {
                        let f = {
                            let ui = cx.global_mut::<ReaderUi>();
                            ui.local_editing = true;
                            ui.local_field.clone()
                        };
                        window.focus(&f.focus_handle(cx), cx);
                        cx.notify();
                    }))
                }
            };
            col = col
                .child(
                    div()
                        .text_size(px(if t { 13. } else { 12.5 }))
                        .line_height(px(18.))
                        .text_color(ink(Token::Ink3))
                        .child(
                            "For another app on this computer, for example http://127.0.0.1:8080/v1",
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(face)
                        .child(
                            button("reader-local-use", "Use this address", 34.)
                                .on_click(
                                    cx.listener(|w, _, _, cx| w.reader_use_local_address(cx)),
                                ),
                        ),
                );
            let hint = prefs.key_hint(Provider::OnThisComputer).map(str::to_owned);
            let mut key_row = div().flex().flex_wrap().items_center().gap(px(8.));
            key_row = key_row.child(
                button(
                    "reader-local-key",
                    if hint.is_some() {
                        "Replace key"
                    } else {
                        "Paste key"
                    },
                    34.,
                )
                .on_click(cx.listener(|w, _, window, cx| {
                    crate::clipboard::read_then(w, window, cx, move |w, item, _, cx| {
                        match clipboard_key(item) {
                            Ok(text) => {
                                let secrets = cx.global::<ReaderUi>().secrets.clone();
                                if put_key(&secrets, Provider::OnThisComputer, &text).is_ok() {
                                    w.end_switch_offer(cx);
                                    w.reader_settle_saved_keys(cx);
                                    // The key belongs to the address in the field, else
                                    // the saved one.
                                    let field = cx.global::<ReaderUi>().local_field.clone();
                                    let typed = field.read(cx).text.trim().to_owned();
                                    let saved = crate::settings::prefs().reader.local_address;
                                    let at = [typed, saved]
                                        .iter()
                                        .find_map(|a| key_address(a))
                                        .unwrap_or_default();
                                    w.set_pref(|p| p.reader.local_key_address = at, cx);
                                    w.reader_apply_prefs(cx);
                                }
                            }
                            Err(why) => {
                                cx.global_mut::<ReaderUi>().local_error = Some(why.to_owned());
                            }
                        }
                        cx.notify();
                    });
                })),
            );
            if let Some(h) = &hint {
                key_row = key_row
                    .child({
                        let key = shown_key_text(true, Some(h)).unwrap_or_default();
                        let at = shown_address(&prefs.local_key_address);
                        let (line, spoken) = match at {
                            "" => (format!("Saved key \u{b7} {key}"), spoken_key(&key)),
                            at => (
                                format!("Saved key \u{b7} {key} \u{b7} for {at}"),
                                format!("{}, for {at}", spoken_key(&key)),
                            ),
                        };
                        div()
                            .id("reader-local-key-hint")
                            .role(gpui::Role::Label)
                            .aria_value(spoken)
                            .text_size(small)
                            .text_color(ink(Token::Ink3))
                            .child(line)
                    })
                    .child(
                        button("reader-local-key-remove", "Remove key", 34.).on_click(cx.listener(
                            |w, _, _, cx| {
                                let secrets = cx.global::<ReaderUi>().secrets.clone();
                                // A removal the store refused keeps the key, and says so: the
                                // record follows what the store did, never the click.
                                if put_key(&secrets, Provider::OnThisComputer, "").is_ok() {
                                    w.end_switch_offer(cx);
                                    w.reader_settle_saved_keys(cx);
                                    w.set_pref(|p| p.reader.local_key_address.clear(), cx);
                                } else {
                                    cx.global_mut::<ReaderUi>().local_error =
                                        Some("This key was not removed.".into());
                                }
                                w.reader_apply_prefs(cx);
                                cx.notify();
                            },
                        )),
                    );
            }
            col = col.child(key_row);
            if secrets(cx).kept_in() == KeptIn::Session {
                col = col.child(until_quit_line("Key"));
            }
        }
        if let Some(why) = &error {
            col = col.child(
                div()
                    .id("reader-local-error")
                    .debug_selector(|| "reader-local-error".into())
                    .text_size(small)
                    .text_color(ink(Token::Ink2))
                    .child(why.clone()),
            );
        }
        col.into_any_element()
    }

    /// Looks once for a local server's models (the sync path's one look when
    /// the choice has no model yet): the probe the Settings page would run. Nobody asked for
    /// this look, so it never opens the key store: a custom server that wants a key is asked
    /// without one here, and with it when the person opens the picker.
    pub(crate) fn reader_fetch_local_models(&mut self, cx: &mut Context<Self>) {
        self.reader_fetch_models(Provider::OnThisComputer, false, cx);
    }

    /// A server saved with no model picked is asked what it has, once a launch: the one
    /// request made to it before the person asks for anything (docs/architecture/network.md).
    /// No retry: opening its row asks again.
    pub(crate) fn reader_ask_saved_server(&mut self, cx: &mut Context<Self>) {
        // At launch no Settings page has made the state the answer is kept in.
        ensure_ui(cx);
        if !std::mem::replace(&mut cx.global_mut::<ReaderUi>().local_asked, true) {
            self.reader_fetch_local_models(cx);
        }
    }

    /// Fetches the provider's live model list once per session, when the picker opens
    /// (F16): one GET to the picked provider with the saved key, no note text. Failure
    /// leaves the bundled snapshot standing. `asked` is true when the person opened the picker
    /// or the address: only then may the saved key be read for it.
    fn reader_fetch_models(&mut self, provider: Provider, asked: bool, cx: &mut Context<Self>) {
        if provider.is_dev_proxy() {
            return;
        }
        if provider.is_local() {
            ensure_ui(cx);
            // A server on this computer: probe what it offers (ids, sizes, contexts)
            // through the no-proxy transport. With no saved kind yet this is discovery.
            let prefs = crate::settings::prefs().reader;
            // Re-checked at use: a saved custom address that fails sends
            // nothing, key included, and discovery does not overwrite it.
            if provider.saved_custom_refused(&prefs) {
                return;
            }
            let own = (provider == Provider::OnThisComputer)
                .then(|| prefs.local_address.trim().to_owned())
                .filter(|a| !a.is_empty());
            let (root, kind, key) = match provider.kind_in_checked(&prefs) {
                Some(delu_ai::ProviderKind::Ollama) => (
                    own.unwrap_or_else(|| delu_llm::OLLAMA_ROOT.to_owned()),
                    delu_llm::LocalServerKind::Ollama,
                    None,
                ),
                Some(delu_ai::ProviderKind::LmStudio) => (
                    own.unwrap_or_else(|| delu_llm::LMSTUDIO_ROOT.to_owned()),
                    delu_llm::LocalServerKind::LmStudio,
                    None,
                ),
                Some(delu_ai::ProviderKind::OpenAiCompatible { base_url }) => {
                    let mut key = None;
                    if asked {
                        let secrets = cx.global::<ReaderUi>().secrets.clone();
                        match local_key_at(&secrets, &prefs, &base_url) {
                            Ok(read) => {
                                self.reader_settle_saved_keys(cx);
                                key = read
                                    .map(|k| k.expose().to_owned())
                                    .filter(|k| !k.is_empty());
                            }
                            // A person opened the picker: tell them, and look nowhere.
                            Err(KeyUnreachable) => {
                                cx.global_mut::<ReaderUi>().local_error =
                                    Some(KEY_UNREACHABLE_LINE.to_owned());
                                cx.notify();
                                return;
                            }
                        }
                    }
                    (base_url, delu_llm::LocalServerKind::Custom, key)
                }
                _ => {
                    self.reader_probe_local_now(cx);
                    return;
                }
            };
            {
                let ui = cx.global_mut::<ReaderUi>();
                if !ui.live_pending.insert(provider) {
                    return;
                }
            }
            let test_http = cx.global::<ReaderUi>().local_http_test.clone();
            cx.spawn(async move |this, cx| {
                let http = test_http.unwrap_or_else(crate::delu_egress::local_http);
                let result =
                    delu_llm::probe_local_server(&*http, &root, kind, key.as_deref(), 3_000)
                        .await
                        .map(chat_only);
                let _ = this.update(cx, |w, cx| {
                    let ui = cx.global_mut::<ReaderUi>();
                    ui.live_pending.remove(&provider);
                    if let Ok(found) = result {
                        ui.live_models.insert(
                            provider,
                            found.models.iter().map(|m| m.id.clone()).collect(),
                        );
                        ui.live_local_infos.insert(provider, found.models.clone());
                        if provider == Provider::OnThisComputer {
                            match ui
                                .local_servers
                                .iter_mut()
                                .find(|s| saved_form(s) == saved_form(&found))
                            {
                                Some(listed) => listed.clone_from(&found),
                                None => ui.local_servers.push(found.clone()),
                            }
                            ui.local_found = Some(found);
                            ui.local_probe = LocalProbe::Found;
                        }
                    }
                    // A press that waited on this look resumes here, once.
                    w.reader_after_models_looked(cx);
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let Some(kind) = provider.kind() else {
            return;
        };
        if matches!(kind, delu_ai::ProviderKind::OpenAiChatGpt) {
            return;
        }
        {
            let ui = cx.global_mut::<ReaderUi>();
            if ui.live_models.contains_key(&provider) || !ui.live_pending.insert(provider) {
                return;
            }
        }
        let prefs = crate::settings::prefs().reader;
        let needs_key = matches!(provider.caps().auth, Auth::ApiKey);
        if needs_key
            && (effective_provider(&prefs) != provider
                || !(prefs.key_saved(provider) || builtin::present(provider)))
        {
            cx.global_mut::<ReaderUi>().live_pending.remove(&provider);
            return;
        }
        let mut auth = delu_llm::Auth::default();
        if needs_key {
            // The person opened the picker: this is the read they asked for.
            let secrets = cx.global::<ReaderUi>().secrets.clone();
            match try_resolve_key(&secrets, provider) {
                Ok(key) => {
                    self.reader_settle_saved_keys(cx);
                    auth.api_key = key;
                }
                // The store did not answer the person's own press: say so (the key field's
                // line, with Try again) and list nothing.
                Err(KeyUnreachable) => {
                    let ui = cx.global_mut::<ReaderUi>();
                    ui.live_pending.remove(&provider);
                    ui.key_checks.insert(provider, KeyCheck::Unreachable);
                    cx.notify();
                    return;
                }
            }
        }
        let config =
            delu_ai::ProviderConfig::new(kind, provider.models().first().copied().unwrap_or(""));
        let http = crate::delu_egress::models_http();
        cx.spawn(async move |this, cx| {
            let result = delu_llm::list_models(&*http, &config, &auth).await;
            // OpenCode reads both lists with the one key (spec §4.3): models only on
            // the Go list ride a Go plan. A key without Go simply gets no Go list.
            let go_result = if provider == Provider::OpenCode {
                delu_llm::list_opencode_go_models(&*http, &auth).await.ok()
            } else {
                None
            };
            let _ = this.update(cx, |w, cx| {
                {
                    let ui = cx.global_mut::<ReaderUi>();
                    ui.live_pending.remove(&provider);
                    if let Ok(ids) = result {
                        ui.live_models.insert(provider, ids);
                    }
                    if provider == Provider::OpenCode {
                        ui.live_go_models = go_result;
                    }
                }
                // The provider's list just answered: a gone model it names
                // again ends its stop now, not at the next unrelated look.
                w.reader_refresh_stopped(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The model face's toggle (mouse click, or Enter/Space through the
    /// keyboard click synthesis on the now-focusable face).
    fn toggle_model_menu(&mut self, provider: Provider, cx: &mut Context<Self>) {
        let open_now = {
            let ui = cx.global_mut::<ReaderUi>();
            ui.model_open = !ui.model_open;
            ui.model_filter.clear();
            ui.model_open
        };
        if open_now {
            self.reader_fetch_models(provider, true, cx);
        }
        cx.notify();
    }

    /// One model id split for the menu's order: its family (the word
    /// tokens: `claude-sonnet-5-5` is family `claude-sonnet`, version
    /// `[5, 5]`; `gpt-6.1-terra` is `gpt-terra`, `[6, 1]`), its version
    /// tokens, and a trailing date token (`-20251001`) kept apart as the
    /// tiebreak. No model names live here: the split reads only the shape
    /// provider ids already have.
    fn model_family_version(id: &str) -> (String, Vec<u64>, u64) {
        let tokens: Vec<&str> = id
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let mut family: Vec<&str> = Vec::new();
        let mut version: Vec<u64> = Vec::new();
        let mut date = 0u64;
        for (i, t) in tokens.iter().enumerate() {
            if t.bytes().all(|b| b.is_ascii_digit()) {
                if t.len() == 8 && i + 1 == tokens.len() {
                    date = t.parse().unwrap_or(0);
                } else {
                    version.push(t.parse().unwrap_or(0));
                }
            } else {
                family.push(t);
            }
        }
        (family.join("-"), version, date)
    }

    /// The model menu's order: the provider's curated (recommended)
    /// models first, in their listed order; then the rest by family
    /// (a-z), newest version first inside each family (a trailing date
    /// breaks the tie). A provider's own list order is never trusted
    /// past the recommended group. Local lists keep the server's order:
    /// their ids are the server's own names, not a catalogue's.
    fn menu_model_order(provider: Provider, list: &[String]) -> Vec<String> {
        if provider.is_local() || provider == Provider::OpenCode {
            return list.to_vec();
        }
        let recommended: Vec<String> = provider
            .models()
            .iter()
            .filter_map(|m| list.iter().find(|id| *id == m).cloned())
            .collect();
        let rec: std::collections::HashSet<&str> = recommended.iter().map(String::as_str).collect();
        let mut rest: Vec<&String> = list
            .iter()
            .filter(|id| !rec.contains(id.as_str()))
            .collect();
        // OpenRouter's free models come next, so they are easy to find among hundreds.
        let free = |id: &str| provider.is_free_openrouter(id);
        rest.sort_by(|a, b| {
            let (fa, va, da) = Self::model_family_version(a);
            let (fb, vb, db) = Self::model_family_version(b);
            free(b)
                .cmp(&free(a))
                .then_with(|| fa.cmp(&fb))
                .then_with(|| vb.cmp(&va))
                .then_with(|| db.cmp(&da))
                .then_with(|| a.cmp(b))
        });
        recommended
            .into_iter()
            .chain(rest.into_iter().cloned())
            .collect()
    }

    /// "Delu uses <provider> with <model>": the one sentence Settings › Delu AI and the
    /// Getting started AI step both show, with the one model picker in it
    /// (`model_field_for`, inline). `mark` is the Delu mark to lead with, `(text, line)`
    /// the type size and line height in px.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn delu_uses_line(
        &self,
        u: Provider,
        prefs: &ReaderPrefs,
        mark: impl IntoElement,
        (text, line): (f32, f32),
        model_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let found = local_found_for(cx, u);
        let name = sentence_provider_name(u, prefs, found.as_ref());
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .text_size(px(text))
            .line_height(px(line))
            .child(mark)
            .child("Delu uses")
            .child(div().font_weight(FontWeight(750.)).child(name))
            .child(div().text_color(ink(Token::Ink2)).child("with"))
            .child(self.model_field_for(u, prefs, model_open, window, cx, true))
            .into_any_element()
    }

    fn model_field_for(
        &self,
        provider: Provider,
        prefs: &ReaderPrefs,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        inline: bool,
    ) -> AnyElement {
        use crate::design::{MenuItem, Popover};
        // No provider, no model to pick: the field (and its "No models yet" face) stays hidden.
        if provider == Provider::NotConnected {
            return div().hidden().into_any_element();
        }
        // Nothing found to pick from yet: the field and its notes stay hidden until
        // a server with models answers. A saved choice stays saved meanwhile.
        // Inline (the sentence), the remembered pick still shows as plain
        // text: the sentence names the model even while its server is down.
        if provider == Provider::OnThisComputer
            && !cx
                .global::<ReaderUi>()
                .local_found
                .as_ref()
                .is_some_and(|f| !f.models.is_empty())
        {
            if inline {
                let (id, miss) = shown_model(cx, prefs, provider);
                let label = provider.label_for(&id);
                let text = if label.is_empty() {
                    String::new()
                } else if miss {
                    format!("{label} \u{b7} not found")
                } else {
                    label
                };
                return div()
                    .id("reader-model-static")
                    .debug_selector(|| "reader-model-static".into())
                    .child(
                        div()
                            .debug_selector({
                                let t = text.clone();
                                move || t
                            })
                            .child(text),
                    )
                    .into_any_element();
            }
            return div().hidden().into_any_element();
        }
        let signed_in = prefs.chatgpt_account().is_some();
        let free = signed_in && prefs.chatgpt_is_free();
        let plan_signed_in = signed_in;
        // SIWC UI guidelines: the Manage usage link sits beside the model line
        // exactly while the Using ChatGPT plan indicator does.
        let manage_usage = using_chatgpt_plan(provider, plan_signed_in, free).then(|| {
            div()
                .id("reader-model-manage-usage")
                .debug_selector(|| "reader-model-manage-usage".into())
                .flex_none()
                .whitespace_nowrap()
                .text_size(px(12.5))
                .font_weight(FontWeight(650.))
                .text_color(ink(Token::Ink))
                .cursor_pointer()
                .child("Manage usage")
                .on_click(cx.listener(|_, _, _, cx| cx.open_url(MANAGE_USAGE_URL)))
                .into_any_element()
        });
        let alpha = opencode_builtin_form(provider, builtin::present(provider))
            && !prefs.key_saved(provider);
        // The choice list first: whether a menu exists at all follows how
        // many choices there really are (the bundled list, the live list
        // and a saved pick together), never the bundled list alone.
        let saved_pick = prefs.remembered_model(provider).to_owned();
        let live = live_models_for(cx, provider);
        let list: Vec<String> = provider.effective_models(live.as_deref(), &saved_pick);
        // Exactly one choice gets a plain static line, no menu and no
        // input-shaped box (spec §2), named from the one source
        // (`shown_model`, which is also what the run sends). The choice
        // count is the bundled models, the live list and a saved pick
        // together (review B2): more than one (OpenAI included, once its
        // live list or a saved legacy pick widens it) gets the same menu
        // as Anthropic. Catalogue extras ride in the menu but do not by
        // themselves turn a one-model provider into a menu.
        let choice_count = {
            let mut ids: std::collections::HashSet<&str> =
                provider.models().iter().copied().collect();
            if let Some(ids_live) = live.as_ref() {
                ids.extend(ids_live.iter().map(String::as_str));
            }
            if !saved_pick.is_empty() {
                ids.insert(saved_pick.as_str());
            }
            ids.len()
        };
        let static_line: Option<String> = if alpha {
            Some(ALPHA_MODEL_LINE.to_owned())
        } else if provider == Provider::OpenCode {
            None
        } else if choice_count == 1 {
            let (shown_id, _) = shown_model(cx, prefs, provider);
            let mut label = provider.label_for(&shown_id);
            if model_withdrawn(cx, prefs, provider, &shown_id) {
                label = format!("{label} \u{b7} {NO_LONGER_OFFERED}");
            }
            Some(chatgpt_model_line(provider, plan_signed_in, free, &label))
        } else {
            None
        };
        if let Some(line) = static_line {
            if inline {
                // The sentence's one-model face is plain text, no box.
                return div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("reader-model-static")
                            .debug_selector(|| "reader-model-static".into())
                            .child(line),
                    )
                    .children(manage_usage)
                    .into_any_element();
            }
            // The detail's one-model face is plain text under its caption,
            // not a box that looks like an input (there is nothing to type
            // at or press: exactly one choice).
            return div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(label("Model"))
                .child(
                    div()
                        .id("reader-model-static")
                        .debug_selector(|| "reader-model-static".into())
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().child(label(line)))
                        .children(manage_usage),
                )
                .children(local_kinds_note(provider))
                .into_any_element();
        }
        let unavailable = opencode_unavailable_model(cx);
        let pending = cx.global::<ReaderUi>().live_pending.contains(&provider);
        let rows: Vec<delu_ai::OpenCodePickerRow> = if provider == Provider::OpenCode {
            delu_ai::opencode_picker_rows(
                live_models_for(cx, provider).as_deref().unwrap_or(&[]),
                live_go_models_for(cx).as_deref().unwrap_or(&[]),
            )
        } else {
            Vec::new()
        };
        let list: Vec<String> = if provider == Provider::OpenCode {
            rows.iter().map(|r| r.id.clone()).collect()
        } else {
            list
        };
        // A saved pick the provider no longer lists stays the pick, shown
        // as not found (and named so in the menu); it is never replaced.
        let saved_missing = pick_missing(provider, &saved_pick, live.as_deref());
        // The ticked row, the face, the row's line and the "Delu now uses" toast all name this
        // one answer (`shown_model`: the pick, else the provider's default, else its first model).
        let current = shown_model(cx, prefs, provider).0;
        // A menu shown for a provider only being looked at never changes
        // what is active or its model.
        let menu_live = provider == effective_provider(prefs);
        let bounds = cx.global::<ReaderUi>().model_bounds.clone();
        let record = bounds.clone();
        let withdrawn = |cx: &App, m: &str| model_withdrawn(cx, prefs, provider, m);
        let current_withdrawn = withdrawn(cx, &current);
        let face_text =
            if provider == Provider::OpenCode && pending && live_models_for(cx, provider).is_none()
            {
                "Reading your key\u{2019}s models\u{2026}".to_owned()
            } else if current_withdrawn {
                format!(
                    "{} \u{b7} {NO_LONGER_OFFERED}",
                    provider.label_for(&current)
                )
            } else if saved_missing {
                format!("{} \u{b7} not found", provider.label_for(&current))
            } else if current.is_empty() {
                "No models yet".to_owned()
            } else {
                chatgpt_model_line(
                    provider,
                    plan_signed_in,
                    free,
                    &provider.label_for(&current),
                )
            };
        // A long list filters as you type; the menu itself scrolls (`.fit` below).
        let menu_long = list.len() > 24 || rows.len() > 24;
        let face = if inline {
            // The sentence's model menu: a compact bordered face, not a
            // full-width field (the provider beside it is plain text).
            // The model control is the shared select trigger (the same
            // control as Web search in General), in the sentence and in
            // the detail alike.
            div()
                .id("reader-model")
                .debug_selector(|| "reader-model".into())
                .relative()
                .flex_none()
                // A phone gives the model menu a full touch target; the
                // field inside keeps its painted size.
                .when(td(), |d| d.min_h(px(44.)).flex().items_center())
                .when(!list.is_empty(), |d| d.cursor_pointer())
                .child(
                    div().debug_selector(|| "reader-model-face".into()).child(
                        div()
                            .debug_selector({
                                let t = face_text.clone();
                                move || t
                            })
                            .child(
                                crate::design::Field::select_value(
                                    "reader-model-value",
                                    face_text.clone(),
                                )
                                .sized(if td() {
                                    crate::design::FieldSize::Touch
                                } else {
                                    crate::design::FieldSize::Sm
                                })
                                .open(open),
                            ),
                    ),
                )
                .child(
                    canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.toggle_model_menu(provider, cx);
                }))
        } else {
            div()
                .id("reader-model")
                .debug_selector(|| "reader-model".into())
                .relative()
                .flex_none()
                // A phone gives the model menu a full touch target; the
                // field inside keeps its painted size.
                .when(td(), |d| d.min_h(px(44.)).flex().items_center())
                .when(!list.is_empty(), |d| d.cursor_pointer())
                .child(
                    div().debug_selector(|| "reader-model-face".into()).child(
                        div()
                            .debug_selector({
                                let t = face_text.clone();
                                move || t
                            })
                            .child(
                                crate::design::Field::select_value(
                                    "reader-model-value",
                                    face_text.clone(),
                                )
                                .sized(if td() {
                                    crate::design::FieldSize::Touch
                                } else {
                                    crate::design::FieldSize::Sm
                                })
                                .open(open),
                            ),
                    ),
                )
                .child(
                    canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.toggle_model_menu(provider, cx);
                }))
        };
        let menu = bounds.get().filter(|_| open && !list.is_empty()).map(|at| {
            let close = |_: &mut Self, cx: &mut Context<Self>| {
                cx.global_mut::<ReaderUi>().model_open = false;
                cx.notify();
            };
            let face_at = bounds.clone();
            let filter = cx.global::<ReaderUi>().model_filter.clone();
            let filter_low = filter.to_ascii_lowercase();
            let matches_filter = |text: &str| {
                filter_low.is_empty() || text.to_ascii_lowercase().contains(&filter_low)
            };
            // A typed id that no entry names becomes the menu's last entry
            // (computed before the loops consume the list).
            let typed_entry = menu_long
                && !filter.is_empty()
                && if provider == Provider::OpenCode {
                    !rows.iter().any(|r| r.id == filter)
                } else {
                    !list.iter().any(|m| m == &filter)
                };
            // The menu's order (menu_model_order) and its width: the
            // longest name shown, plus the tick's room, capped by the
            // window; past the cap a name wraps instead of ellipsizing.
            let mut shown: Vec<String> = Self::menu_model_order(provider, &list)
                .into_iter()
                .filter(|m| {
                    !menu_long || matches_filter(&format!("{} {}", provider.label_for(m), m))
                })
                .collect();
            // The pick in use, withdrawn: listed with the other withdrawn models, at the end, so
            // the menu opens at the models that are offered.
            if current_withdrawn
                && provider != Provider::OpenCode
                && !shown.contains(&current)
                && (!menu_long
                    || matches_filter(&format!("{} {}", provider.label_for(&current), current)))
            {
                shown.push(current.clone());
            }
            shown.sort_by_cached_key(|m| withdrawn(cx, m));
            let mut rows = rows;
            rows.sort_by_cached_key(|r| withdrawn(cx, &r.id));
            let not_found = saved_missing && !current_withdrawn;
            let rows_have_current = rows.iter().any(|r| r.id == current);
            let geo = crate::design::geo();
            let measure = |s: &str, size: f32| {
                crate::delu_shell::bar_text_w(window, s, size, FontWeight(400.))
            };
            let mut widest = 0f32;
            for m in &shown {
                widest = widest.max(measure(&provider.label_for(m), geo.text));
            }
            if not_found {
                widest = widest.max(measure(
                    &format!("{} \u{b7} not found", provider.label_for(&current)),
                    geo.text,
                ));
            }
            if provider == Provider::OpenCode {
                for r in &rows {
                    if !menu_long || matches_filter(&format!("{} {}", r.name, r.id)) {
                        widest = widest.max(measure(&r.name, geo.text));
                    }
                }
            }
            if typed_entry {
                widest = widest.max(measure(&format!("Use \"{filter}\""), geo.text));
            }
            // Row padding either side, the gap, and the tick's 16pt slot.
            let row_extras = geo.menu_pad * 2. + geo.menu_row_px * 2. + geo.menu_gap + 16.;
            let avail = (f32::from(crate::window_frame::content(window).size.width)
                - 2. * crate::design::menu::EDGE)
                .max(0.);
            let wrap_labels = widest + row_extras > avail;
            let mut menu = Popover::new("reader-model-menu")
                .menu()
                .debug_selector("reader-model-menu")
                // the field toggles the menu itself
                .dismiss(&[face_at.get()], crate::docmenu::on_ws(cx, close))
                .keyboard(crate::docmenu::on_ws(cx, close));
            if menu_long {
                menu = menu.handles(|stroke, window, cx| {
                    let k = stroke.key.as_str();
                    if k != "backspace" && k.chars().count() != 1 {
                        return false;
                    }
                    if k == "backspace" {
                        // held, it keeps deleting
                        crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
                    }
                    let ui = cx.global_mut::<ReaderUi>();
                    if k == "backspace" {
                        ui.model_filter.pop();
                    } else {
                        ui.model_filter.push_str(k);
                    }
                    window.refresh();
                    true
                });
                let shown = filter.clone();
                menu = menu.child(
                    div()
                        .debug_selector(|| "reader-model-filter".into())
                        .px(px(12.))
                        .py(px(7.))
                        .border_b_1()
                        .border_color(ink(Token::Rule))
                        .text_size(px(13.))
                        .text_color(if shown.is_empty() {
                            ink(Token::Ink3)
                        } else {
                            ink(Token::Ink)
                        })
                        .child(if shown.is_empty() {
                            "Filter models\u{2026}".to_owned()
                        } else {
                            shown
                        }),
                );
            }
            if not_found {
                menu = menu.child(
                    MenuItem::new(SharedString::from(format!(
                        "reader-model-{}",
                        current.clone()
                    )))
                    .label(format!("{} \u{b7} not found", provider.label_for(&current)))
                    .checked(true)
                    .wrap(wrap_labels)
                    .disabled(true),
                );
            }
            if provider == Provider::OpenCode {
                for row in &rows {
                    if menu_long && !matches_filter(&format!("{} {}", row.name, row.id)) {
                        continue;
                    }
                    let mut desc = row.tag.clone();
                    if row.free {
                        desc = if desc.is_empty() {
                            "Free".to_owned()
                        } else {
                            format!("{desc} \u{b7} Free")
                        };
                    }
                    let row_withdrawn = withdrawn(cx, &row.id);
                    if row_withdrawn {
                        desc = NO_LONGER_OFFERED.to_owned();
                    } else if unavailable.as_deref() == Some(row.id.as_str()) {
                        desc = if desc.is_empty() {
                            "Not available with this key".to_owned()
                        } else {
                            format!("{desc} \u{b7} Not available with this key")
                        };
                    }
                    widest = widest.max(measure(&desc, geo.text_xs));
                    let mut item =
                        MenuItem::new(SharedString::from(format!("reader-model-{}", row.id)))
                            .label(row.name.clone())
                            .checked(row.id == current)
                            .wrap(wrap_labels)
                            .description(desc);
                    if row.go_only || !menu_live {
                        // Go-plan chat models may serve decision calls only under a
                        // user's own key: never a read pick (spec §4.3). A provider
                        // only being looked at never takes a pick either.
                        item = item.disabled(true);
                    } else {
                        let id = row.id.clone();
                        item = item.on_click(cx.listener(move |w, _, _, cx| {
                            cx.global_mut::<ReaderUi>().model_open = false;
                            let fallback = id == delu_ai::OPENCODE_PAID_FALLBACK_MODEL;
                            w.set_pref(
                                |p| {
                                    p.reader.set_model_for(provider, &id);
                                    if fallback {
                                        p.reader.opencode_not_available = None;
                                    }
                                },
                                cx,
                            );
                        }));
                    }
                    menu = menu.child(item);
                }
            } else {
                let infos = local_infos_for(cx, provider);
                let mut separated = false;
                for m in &shown {
                    // A hairline after the recommended group, when the
                    // shown rows include both groups.
                    if !separated && !provider.models().contains(&m.as_str()) {
                        separated = true;
                        if shown
                            .iter()
                            .any(|x| provider.models().contains(&x.as_str()))
                        {
                            menu = menu.child(crate::design::MenuSeparator::new());
                        }
                    }
                    let m = m.clone();
                    let note = if withdrawn(cx, &m) {
                        Some(NO_LONGER_OFFERED.to_owned())
                    } else {
                        provider.model_note(&m).map(str::to_owned).or_else(|| {
                            infos
                                .as_ref()
                                .and_then(|infos| infos.iter().find(|i| i.id == m))
                                .and_then(|i| i.size_bytes)
                                .map(model_size_label)
                        })
                    };
                    let listed = !(saved_missing && m == current);
                    let mut item = MenuItem::new(SharedString::from(format!("reader-model-{m}")))
                        .label(provider.label_for(&m))
                        .checked(m == current)
                        .wrap(wrap_labels);
                    if menu_live && listed {
                        item = item.on_click(cx.listener(move |w, _, _, cx| {
                            cx.global_mut::<ReaderUi>().model_open = false;
                            w.set_pref(|p| p.reader.set_model_for(provider, &m), cx);
                        }));
                    } else {
                        item = item.disabled(true);
                    }
                    if let Some(n) = &note {
                        widest = widest.max(measure(n, geo.text_xs));
                        item = item.description(n.clone());
                    }
                    menu = menu.child(item);
                }
            }
            // The OpenCode rows leave a withdrawn model out: the pick in use is still named.
            if provider == Provider::OpenCode
                && current_withdrawn
                && !menu_long
                && !rows_have_current
            {
                widest = widest.max(measure(NO_LONGER_OFFERED, geo.text_xs));
                menu = menu.child(
                    MenuItem::new(SharedString::from(format!("reader-model-{current}")))
                        .label(provider.label_for(&current))
                        .checked(true)
                        .wrap(wrap_labels)
                        .description(NO_LONGER_OFFERED)
                        .disabled(true),
                );
            }
            // A typed id that no entry names is the menu's last entry.
            if typed_entry {
                let id = filter.clone();
                let mut item = MenuItem::new(SharedString::from(format!("reader-model-{filter}")))
                    // It stands for "use this name": say so, never a bare row.
                    .label(format!("Use \"{filter}\""))
                    .wrap(wrap_labels);
                if menu_live {
                    item = item.on_click(cx.listener(move |w, _, _, cx| {
                        cx.global_mut::<ReaderUi>().model_open = false;
                        w.set_pref(|p| p.reader.set_model_for(provider, &id), cx);
                    }));
                } else {
                    item = item.disabled(true);
                }
                menu = menu.child(item);
            }
            // The width fits the longest name (and any description line),
            // capped by the window; the face's own width plays no part.
            let width = (widest + row_extras).min(avail);
            menu = menu.w(px(width));
            let (pos, corner) = crate::design::hang(at, crate::design::Align::Start, None);
            // Inside the Getting started card the menu sits above that layer.
            let layer = if self.getting_started.open {
                crate::getting_started::FLOW_LAYER + 1
            } else {
                2
            };
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(layer)
        });
        if inline {
            return div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(face)
                .children(manage_usage)
                .children(menu)
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label("Model"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(crate::design::focus::control(
                        face, 6., true, false, true, window, cx,
                    ))
                    .children(manage_usage)
                    .children(menu),
            )
            .children(local_kinds_note(provider))
            .into_any_element()
    }

    fn when_it_reads(
        &self,
        prefs: &ReaderPrefs,
        held: bool,
        why: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = td();
        let off = why.is_some();
        // Phone widths stack the segments full-width: the spec labels ("After each
        // paragraph" and friends) do not fit three across at 360, and shortening
        // them per width would make the control say different words on a phone.
        let stacked = matches!(
            delu_mobile::metrics::current(),
            Layout::Compact | Layout::Overlay
        );
        // One tab stop for the three choices, arrows inside (a segmented
        // control, as on the consent sheet): each segment is a roving member.
        let segs = div()
            .flex()
            .when(stacked, |d| d.flex_col())
            .gap(px(if t { 3. } else { 2. }))
            .p(px(if t { 3. } else { 2. }))
            .border_1()
            .border_color(ink(Token::Rule2))
            .rounded(px(if t { 10. } else { 6. }))
            .bg(ink(Token::Paper2))
            .children(Cadence::ALL.iter().map(|&c| {
                // While held the segment keeps the saved choice, locked: the
                // hold stops sends, it does not rewrite the saved cadence.
                let on = prefs.cadence == c;
                crate::design::focus::focusable(
                    div()
                        .id(SharedString::from(format!("reader-cadence-{c:?}")))
                        .debug_selector(move || {
                            match c {
                                Cadence::Paragraph => "reader-cadence-paragraph",
                                Cadence::FiveMinutes => "reader-cadence-five",
                                Cadence::OnAsk => "reader-cadence-ask",
                            }
                            .to_owned()
                        })
                        .when(stacked, |d| d.w_full())
                        .when(!stacked, |d| d.flex_1())
                        .h(px(if t { 44. } else { 30. }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .rounded(px(if t { 8. } else { 4. }))
                        .text_size(px(if t { 13.5 } else { 12.5 }))
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .text_color(if on {
                            ink(Token::Ink)
                        } else {
                            ink(Token::Ink2)
                        })
                        .font_weight(if on {
                            FontWeight(650.)
                        } else {
                            FontWeight::MEDIUM
                        })
                        .when(on, |d| {
                            d.bg(ink(Token::Raised)).shadow(vec![BoxShadow {
                                color: hsla(0., 0., 0., 0.07),
                                offset: point(px(0.), px(1.)),
                                blur_radius: px(2.),
                                spread_radius: px(0.),
                                inset: false,
                            }])
                        })
                        .child(c.label())
                        .when(held && on, |d| {
                            d.child(
                                div()
                                    .id("cadence-lock")
                                    .debug_selector(|| "cadence-lock".into())
                                    .child(glyph("lock", 12., ink(Token::Ink3))),
                            )
                        })
                        .when(
                            c == Cadence::OnAsk
                                && delu_mobile::env(cx).input.shortcut_hints()
                                && delu_mobile::touch_density()
                                && delu_mobile::metrics::current().docked(),
                            |d| d.child(kbd(crate::shortcuts::keys("\u{2318}\u{21b5}"))),
                        ),
                    if t { 8. } else { 4. },
                )
                .picked(on)
                .report_bounds()
                .disabled(off)
                .on_click(cx.listener(move |w, _, _, cx| {
                    if off {
                    } else if held {
                        // the sheet owns the cadence while held; the segment is its trigger
                        crate::delu_consent::review(cx);
                    } else {
                        w.set_pref(|p| p.reader.cadence = c, cx);
                    }
                }))
            }));
        let seg = crate::design::focus::Roving::new("reader-cadence", segs);
        // Saving only brings questions, so this row needs them on.
        let off_save = off || !prefs.questions_enabled;
        let mut on_save = switch("reader-on-save", prefs.on_save_check)
            .debug_selector(|| "reader-on-save".into())
            .disabled(off_save);
        if !off_save {
            on_save = on_save.on_click(cx.listener(|w, _, _, cx| {
                w.set_pref(|p| p.reader.on_save_check = !p.reader.on_save_check, cx)
            }));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(crate::delu_ai_page::group_head("When Delu checks"))
            .child(div().when(off, |d| d.opacity(0.5)).child(seg))
            .child({
                // Check me reads nothing with questions switched off, so it is not promised.
                let line = why.unwrap_or(if prefs.questions_enabled {
                    "One choice for questions and for agreeing or disagreeing notes. \
                     Check me always works."
                } else {
                    "One choice for questions and for agreeing or disagreeing notes."
                });
                div()
                    .debug_selector(move || line.to_owned())
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(ink(Token::Ink3))
                    .child(line)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_h(px(if t { 48. } else { 30. }))
                    .text_size(px(if t { 15. } else { 13. }))
                    .child("Also check when I save")
                    .child(
                        div()
                            .ml_auto()
                            .when(off_save, |d| d.opacity(0.45))
                            .child(on_save),
                    ),
            )
            .into_any_element()
    }

    /// The caps and battery rows (ux-simplify slice 10): split out of
    /// `when_it_reads`, behind the Advanced disclosure with the kinds, the
    /// daily-cap stepper and the full privacy block. Every row is verbatim.
    fn reader_caps(
        &self,
        prefs: &ReaderPrefs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = td();
        let opt = |first: bool| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(if t { 48. } else { 30. }))
                .text_size(px(if t { 15. } else { 13. }))
                .when(t && !first, |d| {
                    d.border_t_1().border_color(ink(Token::Rule))
                })
        };
        let stepper = div()
            .ml_auto()
            .flex_none()
            .flex()
            .items_center()
            .border_1()
            .border_color(ink(Token::Rule3))
            .rounded(px(if t { 10. } else { 6. }))
            .bg(ink(Token::Raised))
            .font_family(theme::UI_FONT)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(if t { 14. } else { 12.5 }))
            .child(
                crate::design::focus::control(
                    div()
                        .id("reader-less")
                        .debug_selector(|| "reader-less".into())
                        .role(gpui::Role::Button)
                        .aria_label("Fewer comments per check")
                        .w(px(if t { 44. } else { 28. }))
                        .h(px(if t { 44. } else { 26. }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(ink(Token::Ink2))
                        .when(t, |d| d.text_size(px(18.)))
                        .cursor_pointer()
                        .child("\u{2212}"),
                    if t { 10. } else { 6. },
                    false,
                    false,
                    true,
                    window,
                    cx,
                )
                .on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.reader.step_max(-1), cx))),
            )
            .child(
                div()
                    .min_w(px(if t { 30. } else { 26. }))
                    .text_center()
                    .child(prefs.max_notes.to_string()),
            )
            .child(
                crate::design::focus::control(
                    div()
                        .id("reader-more")
                        .debug_selector(|| "reader-more".into())
                        .role(gpui::Role::Button)
                        .aria_label("More comments per check")
                        .w(px(if t { 44. } else { 28. }))
                        .h(px(if t { 44. } else { 26. }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(ink(Token::Ink2))
                        .when(t, |d| d.text_size(px(18.)))
                        .cursor_pointer()
                        .child("+"),
                    if t { 10. } else { 6. },
                    false,
                    false,
                    true,
                    window,
                    cx,
                )
                .on_click(cx.listener(|w, _, _, cx| w.set_pref(|p| p.reader.step_max(1), cx))),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                opt(true)
                    .child(div().flex_1().min_w_0().child("Never mid-sentence"))
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.5))
                            .text_color(ink(Token::Ink3))
                            .child(glyph("lock", 14., ink(Token::Ink3)))
                            .child("always on"),
                    ),
            )
            .child(
                opt(false)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("On battery, check only when I ask"),
                    )
                    .child(
                        switch("reader-battery", prefs.battery_on_ask)
                            .debug_selector(|| "reader-battery".into())
                            .ml_auto()
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.set_pref(
                                    |p| p.reader.battery_on_ask = !p.reader.battery_on_ask,
                                    cx,
                                )
                            })),
                    ),
            )
            .children((!crate::delu_reader::env::battery_known()).then(|| {
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(ink(Token::Ink3))
                    .child("Battery status is not available here, so it counts as plugged in.")
            }))
            .child(
                opt(false)
                    .debug_selector(|| "reader-max-notes-row".into())
                    // The line is a sentence and wraps at phone width: the
                    // padding of a one-line row (the row's own height less
                    // the line, halved) keeps it off the hairline above it,
                    // and the row grows by the second line.
                    .child(
                        div()
                            .debug_selector(|| "reader-max-notes-line".into())
                            .flex_1()
                            .min_w_0()
                            .py(px(if t { 13.5 } else { 6. }))
                            .child(
                                div()
                                    .debug_selector(|| "reader-max-notes-text".into())
                                    .child(format!(
                                        "At most {} comments per check, one per paragraph",
                                        prefs.max_notes
                                    )),
                            ),
                    )
                    .child(stepper),
            )
            .into_any_element()
    }

    /// Whether today's money is used up, so Delu reads nothing more by itself.
    fn spent_to_the_limit(&self, in_use: Option<Provider>) -> bool {
        let now = crate::delu_reader::clock::now_ms();
        let spend = self.reader.spend.borrow();
        // A limit of $0.00 is reached before anything is spent.
        in_use.is_some_and(|p| !p.is_local()) && spend.spent(now).0 >= spend.cap().0
    }

    /// The strip over the page while the limit holds Delu.
    fn stopped_notice(&self, nothing: bool, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("reader-stopped")
            .debug_selector(|| "reader-stopped".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(ink(Token::Rule2))
            .bg(ink(Token::Paper2))
            .text_size(px(13.))
            .line_height(px(18.))
            .text_color(ink(Token::Ink2))
            .child(div().flex_1().min_w(px(200.)).child(
                gpui::StyledText::new(if nothing {
                    "Stopped. The daily limit is $0.00. Check me still works."
                } else {
                    "Stopped. Daily limit reached. Delu reads again tomorrow. Check me still works."
                })
                .with_highlights([(
                    0.."Stopped.".len(),
                    gpui::HighlightStyle {
                        font_weight: Some(gpui::FontWeight::BOLD),
                        color: Some(ink(Token::Ink)),
                        ..Default::default()
                    },
                )]),
            ))
            .child(
                crate::design::focus::focusable(
                    page_button("reader-raise-limit", "Raise the limit")
                        .debug_selector(|| "reader-raise-limit".into()),
                    if td() { 10. } else { 6. },
                )
                .report_bounds()
                .on_click(cx.listener(|w, _, _, cx| {
                    w.set_pref(|p| p.reader.step_daily_cap(1), cx);
                })),
            )
            .into_any_element()
    }

    /// The daily limit, once: a bar of today's money and the stepper beside it. A model on
    /// this computer has no price, so it gets the day's count alone.
    fn daily_group(
        &self,
        prefs: &ReaderPrefs,
        in_use: Option<Provider>,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = crate::delu_reader::clock::now_ms();
        let (spent, cap, count) = {
            let spend = self.reader.spend.borrow();
            (spend.spent(now).0, spend.cap().0, spend.summary(now))
        };
        let local = in_use.is_some_and(Provider::is_local);
        let text = match in_use {
            None => "Nothing sent today \u{b7} no AI set up".to_owned(),
            Some(_) if local => count,
            Some(_) => {
                let resets = if compact {
                    ""
                } else {
                    " \u{b7} resets at midnight"
                };
                format!(
                    "{} of {} today{resets}",
                    dollars_spent(spent),
                    dollars(prefs.daily_cap_cents)
                )
            }
        };
        let manage = (prefs.provider == Provider::ChatGpt && prefs.chatgpt_account().is_some())
            .then(|| {
                div()
                    .id("reader-manage-usage-daily")
                    .debug_selector(|| "reader-manage-usage-daily".into())
                    .font_weight(FontWeight(650.))
                    .text_color(ink(Token::Ink))
                    .cursor_pointer()
                    .child("Manage usage")
                    .on_click(cx.listener(|_, _, _, cx| cx.open_url(MANAGE_USAGE_URL)))
            });
        let line = div()
            .id("reader-usage-line")
            .debug_selector(|| "reader-usage-line".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .font_family(theme::MONO_FONT)
            .text_size(px(11.5))
            .line_height(px(17.))
            .text_color(ink(Token::Ink3))
            .child(
                div()
                    .debug_selector({
                        let t = text.clone();
                        move || t
                    })
                    // the line gives way to the stepper beside it on a phone
                    .min_w_0()
                    .child(text),
            )
            .children(manage);
        if local {
            return div().child(line).into_any_element();
        }
        let part = if in_use.is_none() || cap == 0 {
            0.
        } else {
            (spent as f64 / cap as f64) as f32
        };
        let stepper = self.cap_stepper(prefs, in_use.is_none(), window, cx);
        let track = crate::delu_ai_page::bar("reader-limit-bar", part);
        let body = if compact {
            div().flex().flex_col().gap(px(8.)).child(track).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().child(line))
                    .child(stepper),
            )
        } else {
            div()
                .flex()
                .items_end()
                .gap(px(18.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(track)
                        .child(line),
                )
                .child(stepper)
        };
        div()
            .flex()
            .flex_col()
            .child(crate::delu_ai_page::group_head("Daily limit"))
            .child(body.pt(px(14.)).pb(px(4.)))
            .into_any_element()
    }

    /// The one Advanced disclosure row (ux-simplify slice 10): toggles
    /// `ReaderUi.advanced_open`, session-only, closed by default.
    fn advanced_row(
        &self,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = reader_advanced_open(cx);
        let t = td();
        let row = div()
            .id("reader-advanced")
            .debug_selector(|| "reader-advanced".into())
            .h(px(if t { 44. } else { 30. }))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .child(glyph(
                if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                16.,
                ink(Token::Ink3),
            ))
            .child(
                div()
                    .text_size(px(if t { 15. } else { 13. }))
                    .font_weight(FontWeight(650.))
                    .text_color(ink(Token::Ink))
                    .child("More"),
            )
            .when(!compact && !open, |d| {
                d.child(
                    div()
                        .ml_auto()
                        .font_family(theme::MONO_FONT)
                        .text_size(px(11.))
                        .text_color(ink(Token::Ink3))
                        .child("single features \u{b7} kinds \u{b7} battery \u{b7} what leaves this device"),
                )
            });
        crate::design::focus::control(row, 6., false, false, true, window, cx)
            .on_click(cx.listener(|_, _, _, cx| {
                let ui = cx.global_mut::<ReaderUi>();
                ui.advanced_open = !ui.advanced_open;
                cx.notify();
            }))
            .into_any_element()
    }

    /// The limit's two steps and the figure between. Held while nothing can spend.
    fn cap_stepper(
        &self,
        prefs: &ReaderPrefs,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = td();
        let mut step = |id: &'static str, sign: &'static str, by: i32, cx: &mut Context<Self>| {
            let name = if by < 0 {
                "Lower the daily limit"
            } else {
                "Raise the daily limit"
            };
            if held {
                return step_button(id, sign).aria_label(name).cursor_default();
            }
            crate::design::focus::control(
                step_button(id, sign).aria_label(name),
                if t { 10. } else { 6. },
                false,
                false,
                true,
                window,
                cx,
            )
            .on_click(cx.listener(move |w, _, _, cx| {
                w.set_pref(|p| p.reader.step_daily_cap(by), cx);
            }))
        };
        let less = step("reader-cap-less", "\u{2212}", -1, cx);
        let more = step("reader-cap-more", "+", 1, cx);
        div()
            .flex_none()
            .flex()
            .items_center()
            .border_1()
            .border_color(ink(Token::Rule3))
            .rounded(px(if t { 10. } else { 6. }))
            .bg(ink(Token::Raised))
            .font_family(theme::MONO_FONT)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(12.5))
            .when(held, |d| d.opacity(0.45))
            .child(less)
            .child(
                div()
                    .min_w(px(52.))
                    .text_center()
                    .child(dollars(prefs.daily_cap_cents)),
            )
            .child(more)
            .into_any_element()
    }

    fn what_it_looks_for(
        &self,
        prefs: &ReaderPrefs,
        held: bool,
        keyed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = effective_provider(prefs);
        let rows = KINDS.iter().enumerate().map(|(i, &(kind, name))| {
            let st = kinds::style(kind);
            let hue = st.hue();
            let sample = div()
                .relative()
                .ml(px(8.))
                .font_family(theme::PROSE_FONT)
                .text_size(px(16.))
                .line_height(px(22.4))
                .text_color(ink(Token::Ink2))
                .child("underlined like this")
                .child(
                    canvas(
                        |b, _, _| b,
                        move |b, _, window, _| {
                            crate::delu_reader::marks::paint_mark(
                                &[b],
                                kind,
                                false,
                                false,
                                1.,
                                px(22.4),
                                16.,
                                window,
                            )
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                );
            let t = td();
            let wide_sample = delu_mobile::touch_density() && delu_mobile::metrics::current().docked();
            let contra = kind == Kind::Contradiction;
            let name = if contra { "Tension" } else { name };
            // A model on this computer only asks questions: it is never asked to compare
            // with earlier notes.
            let unavailable = contra && p.is_local();
            let muted = unavailable || (contra && !prefs.tensions_row);
            let sub: Option<String> = contra.then(|| {
                if unavailable {
                    "Not available with a model on this computer".to_owned()
                } else if muted {
                    "Turn on Spot where notes agree or disagree first.".to_owned()
                } else if !prefs.kinds[i] {
                    "Off \u{b7} no passages from earlier notes are sent".to_owned()
                } else if held || p == Provider::NotConnected {
                    String::new()
                } else if !keyed {
                    "No key yet \u{b7} nothing sent".to_owned()
                } else {
                    format!(
                        "Up to 5 short passages (800 characters each) from earlier notes go to {} with the draft.",
                        p.host()
                    )
                }
            }).filter(|s| !s.is_empty());
            div()
                .flex()
                .items_center()
                .gap(px(if t { 14. } else { 10. }))
                .min_h(px(if contra || t { 48. } else { 30. }))
                .py(px(if t { 0. } else { 5. }))
                .text_size(px(if t { 15. } else { 13. }))
                .when(i > 0, |d| d.border_t_1().border_color(ink(Token::Rule)))
                .child(
                    div()
                        .flex_none()
                        .size(px(if t { 26. } else { 20. }))
                        .rounded(px(if t { 8. } else { 6. }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(hue.tint)
                        .child(glyph(st.glyph, if t { 16. } else { 14. }, hue.ink)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(name)
                        .children(sub.map(|s| {
                            div()
                                .text_size(px(if t { 12.5 } else { 12. }))
                                .line_height(px(16.8))
                                .text_color(ink(Token::Ink3))
                                .debug_selector({
                                    let s = s.clone();
                                    move || s
                                })
                                .child(s)
                        })),
                )
                .when(!t || wide_sample, |d| d.child(sample))
                .child({
                    let mut s = switch(
                        SharedString::from(format!("reader-kind-{i}")),
                        prefs.kinds[i] && !unavailable,
                    )
                    .debug_selector(move || format!("reader-kind-{i}"))
                    .disabled(muted);
                    if !muted {
                        s = s.on_click(cx.listener(move |w, _, _, cx| {
                            w.set_pref(|p| p.reader.kinds[i] = !p.reader.kinds[i], cx)
                        }));
                    }
                    div().ml_auto().when(muted, |d| d.opacity(0.45)).child(s)
                })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(label("What it looks for"))
            .child(div().flex().flex_col().children(rows))
            .into_any_element()
    }
}

impl Workspace {
    /// Opens the built-in "Network and privacy" guide. The library's own copy when it has one;
    /// otherwise a read-only viewer of the embedded note. It is never imported: the guide is not a
    /// note the user asked for (owner decision, 5 Dec 2026).
    pub(crate) fn open_network_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = self
            .entries
            .iter()
            .find(|e| {
                e.meta.folder.is_none()
                    && (e.title == "Network and privacy"
                        || e.meta.rel.ends_with("Learn/Network and privacy.md"))
            })
            .map(crate::store::Entry::key);
        if let Some(row) = found {
            self.open_key(&row, window, cx);
            return;
        }
        let text = delu_doc::welcome::FILES
            .iter()
            .find(|(name, _)| *name == "Learn/Network and privacy.md")
            .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let blocks = crate::markdown::parse_file(&text, "", None).blocks;
        self.guide = Some(std::rc::Rc::new(blocks));
        cx.notify();
    }

    /// The read-only guide viewer, over the window.
    pub(crate) fn render_network_guide(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::design::{Button, ButtonSize, Dialog};
        let blocks = self.guide.clone()?;
        let ws = cx.entity().downgrade();
        let close = {
            let ws = ws.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = ws.update(cx, |w, cx| {
                    w.guide = None;
                    cx.notify();
                });
            }
        };
        let esc = {
            let ws = ws.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = ws.update(cx, |w, cx| {
                    w.guide = None;
                    cx.notify();
                });
            }
        };
        let body = blocks
            .iter()
            .enumerate()
            .filter(|(i, b)| {
                !(*i == 0 && matches!(b.kind, crate::model::BlockKind::Heading { level: 1, .. }))
            })
            .map(|(_, b)| crate::delu_graph::ui::compare::block_view(b, None));
        let (w, h) = match delu_mobile::metrics::current() {
            Layout::Compact => (348., 620.),
            Layout::Overlay => (520., 600.),
            Layout::Docked => (720., 640.),
        };
        let modal = Dialog::new("network-guide")
            .keys(&self.dialog_focus, esc, None::<fn(&mut Window, &mut App)>)
            .w(px(w))
            .h(px(h))
            .p_0()
            .gap_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(close)
            .aria_label("Network and privacy")
            .child(
                div()
                    .flex_none()
                    .min_h(px(64.))
                    .px(px(24.))
                    .py(px(10.))
                    .pr(px(56.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(crate::design::color::border())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .line_height(px(20.))
                                    .child("Network and privacy"),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(crate::design::color::muted_foreground())
                                    .child("Read-only \u{b7} add the guides from Settings \u{203a} About."),
                            ),
                    ),
            )
            .child(
                div()
                    .id("network-guide-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(24.))
                    .py(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(body),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .px(px(24.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(crate::design::color::border())
                    .child(
                    Button::outline("network-guide-close")
                        .sized(ButtonSize::Sm)
                        .label("Close")
                        .debug_selector(|| "network-guide-close".into())
                        // The listener already runs inside this window's `Workspace` update: setting
                        // the field and notifying is the whole close (a `ws.update` here is a second
                        // borrow of the same entity, which panics and leaves the guide drawn).
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.guide = None;
                            cx.notify();
                        })),
                ),
            );
        Some(
            deferred(
                crate::design::scrim()
                    .id("network-guide-mask")
                    .debug_selector(|| "network-guide-mask".into())
                    .on_mouse_down(
                        MouseButton::Left,
                        // Same rule as the Close button: the listener holds this Workspace.
                        cx.listener(|w, _, _, cx| {
                            w.guide = None;
                            cx.notify();
                        }),
                    )
                    .child(modal),
            )
            .with_priority(6)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` brings its own `test` attribute in through `super::*`: the std one is meant.
    use core::prelude::v1::test;

    /// A key store that did not answer is its own result for every action of a person's (key
    /// test, model list, "Use this address"): never "no key", and asking again is answered.
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_denied_key_read_is_unreachable_and_asking_again_is_answered() {
        let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
        use crate::key_state::test_support::Flaky;
        let flaky = std::sync::Arc::new(Flaky::default());
        let secrets = Secrets::over(flaky.clone());
        crate::delu_reader::bridge::drive(flaky.set(
            Provider::OpenAi.secret_key(),
            SecretValue::new("sk-test-000000000000"),
        ));
        flaky.deny(true);
        assert_eq!(
            try_resolve_key(&secrets, Provider::OpenAi).map(|k| k.is_some()),
            Err(KeyUnreachable),
            "a refused prompt is not an absent key"
        );
        flaky.deny(false);
        let got = try_resolve_key(&secrets, Provider::OpenAi)
            .expect("the store answers on the second ask");
        assert_eq!(
            got.map(|k| k.expose().to_owned()).as_deref(),
            Some("sk-test-000000000000")
        );
    }

    /// A memory store that counts its reads and can refuse, as a cancelled prompt.
    #[cfg(not(target_family = "wasm"))]
    #[derive(Default)]
    struct Prompted {
        held: MemorySecretStore,
        reads: std::sync::atomic::AtomicUsize,
        refuses: std::sync::atomic::AtomicBool,
    }

    #[cfg(not(target_family = "wasm"))]
    impl Prompted {
        fn reads(&self) -> usize {
            self.reads.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn refuse(&self, on: bool) {
            self.refuses.store(on, std::sync::atomic::Ordering::SeqCst);
        }

        fn refused<T: 'static>(
            &self,
        ) -> Option<delu_ports::PortFuture<'static, Result<T, delu_ports::PortError>>> {
            self.refuses
                .load(std::sync::atomic::Ordering::SeqCst)
                .then(|| {
                    Box::pin(async { Err(delu_ports::PortError::Locked("dismissed".into())) })
                        as delu_ports::PortFuture<'static, _>
                })
        }
    }

    #[cfg(not(target_family = "wasm"))]
    impl SecretStore for Prompted {
        fn get<'a>(
            &'a self,
            key: &'a str,
        ) -> delu_ports::PortFuture<'a, Result<Option<SecretValue>, delu_ports::PortError>>
        {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.refused().unwrap_or_else(|| self.held.get(key))
        }
        fn set<'a>(
            &'a self,
            key: &'a str,
            value: SecretValue,
        ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
            self.refused().unwrap_or_else(|| self.held.set(key, value))
        }
        fn delete<'a>(
            &'a self,
            key: &'a str,
        ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
            self.refused().unwrap_or_else(|| self.held.delete(key))
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn read_text(store: &Keychain, key: &str) -> Result<Option<String>, delu_ports::PortError> {
        crate::delu_reader::bridge::drive(store.get(key))
            .expect("answers at once")
            .map(|value| value.map(|v| v.expose().to_owned()))
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn the_sync_keychain_reads_an_entry_once_and_follows_its_own_writes() {
        use crate::delu_reader::bridge::drive;
        let under = std::sync::Arc::new(Prompted::default());
        let keys = Keychain::for_sync_over(under.clone());
        drive(under.held.set("identity/a", SecretValue::new("a")));
        drive(under.held.set("identity/b", SecretValue::new("b")));
        for _ in 0..3 {
            assert_eq!(read_text(&keys, "identity/a"), Ok(Some("a".into())));
        }
        assert_eq!(under.reads(), 1);
        // Two libraries never mix.
        assert_eq!(read_text(&keys, "identity/b"), Ok(Some("b".into())));
        assert_eq!(under.reads(), 2);

        // What is not there is asked again: something else may write it.
        assert_eq!(read_text(&keys, "head/a"), Ok(None));
        drive(under.held.set("head/a", SecretValue::new("h")));
        assert_eq!(read_text(&keys, "head/a"), Ok(Some("h".into())));
        assert_eq!(under.reads(), 4);

        // A new key, Join and Restore write; a removed server deletes.
        drive(keys.set("identity/a", SecretValue::new("new")));
        assert_eq!(read_text(&keys, "identity/a"), Ok(Some("new".into())));
        assert_eq!(under.reads(), 4, "a write is held");
        drive(delu_sync::client::forget_device(
            &keys,
            delu_crypt::VaultId::from_bytes([1; 16]),
        ));
        drive(keys.delete("identity/a"));
        assert_eq!(read_text(&keys, "identity/a"), Ok(None));

        keys.forget();
        assert_eq!(read_text(&keys, "identity/b"), Ok(Some("b".into())));
        assert_eq!(under.reads(), 6, "a forgotten value is read again");
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn the_sync_keychain_holds_no_refusal_as_a_value_and_drops_a_refused_delete() {
        use crate::delu_reader::bridge::drive;
        let under = std::sync::Arc::new(Prompted::default());
        let keys = Keychain::for_sync_over(under.clone());
        drive(under.held.set("identity/a", SecretValue::new("a")));
        under.refuse(true);
        assert!(read_text(&keys, "identity/a").is_err());
        under.refuse(false);
        keys.ask_again();
        assert_eq!(read_text(&keys, "identity/a"), Ok(Some("a".into())));

        // Held values answer without asking, refusal or not; a delete meant but refused
        // drops the value.
        under.refuse(true);
        assert_eq!(read_text(&keys, "identity/a"), Ok(Some("a".into())));
        assert!(matches!(drive(keys.delete("identity/a")), Some(Err(_))));
        assert!(read_text(&keys, "identity/a").is_err());
        under.refuse(false);
        keys.ask_again();
        let before = under.reads();
        assert_eq!(read_text(&keys, "identity/a"), Ok(Some("a".into())));
        assert_eq!(under.reads(), before + 1);
    }

    /// Before the first read a desktop Linux session may have no keychain: the text does not
    /// claim one until it is known, and says plainly where the key is once it is.
    #[test]
    fn the_key_line_claims_a_keychain_only_when_it_is_known() {
        let unknown = Provider::OpenAi.key_line_for(KeptIn::Unknown);
        assert!(
            unknown.contains("if there is one") && unknown.contains("for this session only"),
            "{unknown}"
        );
        let session = Provider::OpenAi.key_line_for(KeptIn::Session);
        assert!(!session.contains("keychain") || session.contains("never in the keychain"));
        let kept = Provider::OpenAi.key_line_for(KeptIn::Keychain);
        assert!(!kept.contains("if there is one"), "{kept}");
        assert!(
            provider_privacy_full_for(Provider::OpenAi, KeptIn::Unknown)
                .is_some_and(|s| s.contains("if there is one")),
        );
    }

    /// B2-10: the top bar's menu, the settings control and the bridge name a cadence one way.
    #[test]
    fn cadence_and_reader_mode_are_one_table() {
        for c in Cadence::ALL {
            assert_eq!(Cadence::from_mode(c.mode()), c, "{c:?}");
        }
    }

    #[test]
    fn defaults_match_the_mockup() {
        let p = ReaderPrefs::default();
        assert_eq!(
            p.provider,
            Provider::NotConnected,
            "no provider stays the default"
        );
        assert_eq!(p.model(), "");
        assert_eq!(p.daily_cap_cents, 100);
        assert_eq!(p.cadence, Cadence::Paragraph);
        assert!(p.battery_on_ask);
        assert_eq!(p.max_notes, 3);
        assert_eq!(p.kinds, [true; 5]);
        assert!(!p.consent_once, "nothing is confirmed on a new device");
    }

    #[test]
    fn the_sheet_names_the_host_and_the_upstream_vendor() {
        assert_eq!(Provider::Anthropic.host(), "api.anthropic.com");
        assert_eq!(Provider::ChatGpt.disclosure_name(), "OpenAI (ChatGPT)");
        assert_eq!(
            Provider::OpenRouter
                .upstream("anthropic/claude-haiku-5.5")
                .as_deref(),
            Some("OpenRouter passes the request to Anthropic.")
        );
        assert_eq!(
            Provider::VercelGateway
                .upstream("openai/gpt-6.1-terra")
                .as_deref(),
            Some("The gateway passes the request to OpenAI.")
        );
        assert_eq!(
            Provider::OpenRouter.upstream("some-new/model").as_deref(),
            Some("OpenRouter passes the request to the maker of the model you pick.")
        );
        assert_eq!(
            Provider::OpenCodeGo
                .upstream("deepseek-v4.1-flash")
                .as_deref(),
            Some("OpenCode Go passes the request to its model provider.")
        );
        assert_eq!(Provider::Anthropic.upstream("claude-haiku-5-5"), None);
        assert_eq!(Provider::NotConnected.host(), "");
    }

    #[test]
    fn the_hold_is_once_ever_and_a_key_makes_it_real() {
        let mut p = ReaderPrefs {
            provider: Provider::Anthropic,
            ..ReaderPrefs::default()
        };
        let choice = |provider: Provider, key: bool| crate::delu_reader::provider::Choice {
            provider,
            model: "claude-haiku-5-5".into(),
            keyed: key,
            chatgpt: false,
            chatgpt_free: false,
            builtin_key: false,
            local_kind: None,
            local_base: None,
        };
        assert!(
            !consent_held(&p, Some(&choice(Provider::Anthropic, false))),
            "a key is needed"
        );
        assert!(consent_held(&p, Some(&choice(Provider::Anthropic, true))));
        p.confirm();
        assert!(!consent_held(&p, Some(&choice(Provider::Anthropic, true))));
        // Once ever: another remote provider, key and all, never re-asks.
        p.provider = Provider::Google;
        assert!(
            !consent_held(&p, Some(&choice(Provider::Google, true))),
            "switching provider after consent never re-asks"
        );
        p.forget();
        assert!(
            consent_held(&p, Some(&choice(Provider::Google, true))),
            "forgetting brings the sheet back"
        );
        p.provider = Provider::NotConnected;
        assert!(
            !consent_held(&p, Some(&choice(Provider::NotConnected, true))),
            "no provider never asks"
        );
    }

    /// The migration truth table (ux-simplify §4): any stored per-provider answer becomes
    /// the once-ever answer; empty or absent leaves it false; the legacy list never saves.
    #[test]
    fn a_stored_answer_migrates_to_once_ever() {
        for (json, expected) in [
            ("{}", false),
            (r#"{"confirmed":[]}"#, false),
            (r#"{"confirmed":["anthropic"]}"#, true),
            (r#"{"confirmed":["anthropic","google"]}"#, true),
        ] {
            let mut p: ReaderPrefs = serde_json::from_str(json).unwrap();
            assert_eq!(p.migrate_consent(), expected, "{json}");
            assert_eq!(p.consent_once, expected, "{json}");
            assert!(p.confirmed.is_empty(), "{json} has no legacy answers left");
            let saved: serde_json::Value = serde_json::to_value(&p).unwrap();
            assert!(saved.get("confirmed").is_none(), "{json}: dropped on save");
            assert_eq!(saved["consent_once"], serde_json::json!(expected), "{json}");
        }
        // An answer already given in the new form survives an empty legacy list.
        let mut p = ReaderPrefs {
            consent_once: true,
            ..ReaderPrefs::default()
        };
        assert!(!p.migrate_consent());
        assert!(p.consent_once);
    }

    #[test]
    fn release_builds_have_no_debug_options() {
        if cfg!(any(feature = "dev-seed", feature = "dev-proxy")) {
            // A dev-seed/dev-proxy build carries the options; the release gate is the same
            // `cfg`, checked in CI. The inert `dev-keys` flag carries none.
            return;
        }
        let p = ReaderPrefs {
            dev: true,
            ..ReaderPrefs::default()
        };
        assert!(!dev_options(&p));
    }

    #[test]
    fn old_preferences_files_get_the_defaults() {
        let p: ReaderPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, ReaderPrefs::default());
        let p: ReaderPrefs =
            serde_json::from_str(r#"{"provider":"open_router","cadence":"on_ask","max_notes":5}"#)
                .unwrap();
        assert_eq!(
            (p.provider, p.cadence, p.max_notes),
            (Provider::OpenRouter, Cadence::OnAsk, 5)
        );
        assert_eq!(p.model(), "anthropic/claude-haiku-5.5");
    }

    #[test]
    fn a_model_of_another_provider_falls_back_to_the_first() {
        let mut p = ReaderPrefs {
            model: "gpt-6.1-terra".into(),
            provider: Provider::Anthropic,
            ..ReaderPrefs::default()
        };
        assert_eq!(p.model(), "claude-haiku-5-5");
        p.pick_provider(Provider::OpenAi);
        assert_eq!(p.model(), "gpt-6.1-terra");
        p.pick_provider(Provider::LmStudio);
        assert_eq!(p.model(), "");
    }

    #[test]
    fn the_cap_stays_between_one_and_the_most() {
        let mut p = ReaderPrefs::default();
        for _ in 0..10 {
            p.step_max(1);
        }
        assert_eq!(p.max_notes, MAX_NOTES);
        for _ in 0..10 {
            p.step_max(-1);
        }
        assert_eq!(p.max_notes, 1);
    }

    #[test]
    fn a_saved_key_hint_is_prefix_and_last_four() {
        assert_eq!(
            key_hint_for("sk-ant-api03-made-up-for-a-test-3f9a"),
            "sk-ant-\u{2026}3f9a"
        );
        assert_eq!(
            key_hint_for("oc_sk_1a2b3c4d5e6f7a8b9c0d1"),
            "oc_sk_\u{2026}c0d1"
        );
        // Too short to hide a minimum span between prefix and tail: every
        // character is dotted, never mostly shown (a 9-char key must not
        // read 1234…6789).
        assert_eq!(key_hint_for("oc_sk_1a2b3c4d5e6f"), "\u{2022}".repeat(18));
        assert_eq!(key_hint_for("sk-proj-whatever-99ab"), "sk-\u{2026}99ab");
        assert_eq!(key_hint_for("AIzaSyD-whatever-xy12"), "AIza\u{2026}xy12");
        assert_eq!(key_hint_for("123456789"), "\u{2022}".repeat(9));
        assert_eq!(key_hint_for("short"), "\u{2022}".repeat(5));
        assert_eq!(key_hint_for(""), "");
    }

    #[test]
    fn key_check_mapping_keeps_refused_and_unchecked_apart_from_no_network() {
        // Native sees 401/403 itself (Refused); on the web the same refusal
        // can arrive opaque and unchecked, and must never read as offline.
        assert_eq!(
            KeyCheck::from(&delu_llm::KeyCheckError::Refused),
            KeyCheck::Refused
        );
        assert_eq!(
            KeyCheck::from(&delu_llm::KeyCheckError::Unchecked),
            KeyCheck::Unchecked
        );
        assert_eq!(
            KeyCheck::from(&delu_llm::KeyCheckError::NoNetwork),
            KeyCheck::NoNetwork
        );
        assert_eq!(
            KeyCheck::from(&delu_llm::KeyCheckError::Other("x".into())),
            KeyCheck::Failed
        );
    }

    #[test]
    fn shown_key_text_never_shows_a_hint_without_a_key() {
        // F2: presence gates everything — a stale hint alone shows nothing,
        // a legacy key (no hint) shows "Saved key", a hinted key its hint.
        assert_eq!(shown_key_text(false, Some("sk-\u{2026}99ab")), None);
        assert_eq!(shown_key_text(false, None), None);
        assert_eq!(shown_key_text(true, None), Some("Saved key".to_owned()));
        assert_eq!(
            shown_key_text(true, Some("sk-\u{2026}99ab")),
            Some("sk-\u{2026}99ab".to_owned())
        );
    }

    /// Task E: the hint is stored at save time and the secret itself never
    /// reaches preferences, their Debug output, or their saved JSON.
    #[test]
    fn stored_hint_never_carries_the_secret() {
        let secret = "sk-ant-api03-made-up-for-a-test-3f9a";
        let secrets = Secrets::memory();
        put_key(&secrets, Provider::Anthropic, secret).unwrap();
        let mut prefs = ReaderPrefs::default();
        prefs.set_key_hint(Provider::Anthropic, Some(key_hint_for(secret)));
        assert_eq!(
            prefs.key_hint(Provider::Anthropic),
            Some("sk-ant-\u{2026}3f9a")
        );
        let dbg = format!("{prefs:?}");
        assert!(
            !dbg.contains(secret),
            "Debug must not carry the secret: {dbg}"
        );
        assert!(dbg.contains("sk-ant-"), "the hint itself is shown");
        let saved = serde_json::to_string(&prefs).expect("prefs serialize");
        assert!(
            !saved.contains(secret),
            "saved prefs must not carry the secret"
        );
        // Removing the key drops its hint with it.
        prefs.set_key_hint(Provider::Anthropic, None);
        assert_eq!(prefs.key_hint(Provider::Anthropic), None);
        // A legacy key (saved before hints) has none: the field shows
        // "Saved key" rather than deriving one from the secret.
        assert_eq!(ReaderPrefs::default().key_hint(Provider::Anthropic), None);
    }

    /// A store that counts reads and can be made to refuse writes.
    #[derive(Default)]
    struct Counting {
        inner: MemorySecretStore,
        reads: std::sync::atomic::AtomicUsize,
        refuse: std::sync::atomic::AtomicBool,
    }

    impl SecretStore for Counting {
        fn get<'a>(
            &'a self,
            key: &'a str,
        ) -> delu_ports::PortFuture<'a, Result<Option<SecretValue>, delu_ports::PortError>>
        {
            self.reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.inner.get(key)
        }
        fn set<'a>(
            &'a self,
            key: &'a str,
            value: SecretValue,
        ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
            if self.refuse.load(std::sync::atomic::Ordering::Relaxed) {
                return Box::pin(async { Err(delu_ports::PortError::Io("denied".into())) });
            }
            self.inner.set(key, value)
        }
        fn delete<'a>(
            &'a self,
            key: &'a str,
        ) -> delu_ports::PortFuture<'a, Result<(), delu_ports::PortError>> {
            if self.refuse.load(std::sync::atomic::Ordering::Relaxed) {
                return Box::pin(async { Err(delu_ports::PortError::Io("denied".into())) });
            }
            self.inner.delete(key)
        }
    }

    /// Whether the store holds a key for `p`: the read itself, for the tests of the store.
    fn has_key<S: SecretStore>(secrets: &S, p: Provider) -> bool {
        secret_of(secrets, p).is_some()
    }

    /// A09-01, X04-08: a key is read from the store once, then from memory; a write through the
    /// cache is seen at once.
    #[test]
    fn the_keychain_is_read_once_per_name() {
        let _leaks = crate::leak_check::watch(&["sk-made-up-0003"]);
        let s = Cached::new(Counting::default());
        let reads = || s.inner.reads.load(std::sync::atomic::Ordering::Relaxed);
        for _ in 0..5 {
            assert!(!has_key(&s, Provider::OpenAi));
        }
        assert_eq!(reads(), 1);
        put_key(&s, Provider::OpenAi, "sk-made-up-0003").unwrap();
        assert_eq!(
            secret_of(&s, Provider::OpenAi).map(|v| v.expose().to_owned()),
            Some("sk-made-up-0003".to_owned())
        );
        put_key(&s, Provider::OpenAi, "").unwrap();
        assert!(!has_key(&s, Provider::OpenAi));
        assert_eq!(reads(), 1, "writes and deletes update the cache");
    }

    /// A06-05: a key the store refuses is reported, not taken as saved.
    #[test]
    fn a_refused_key_is_an_error() {
        let _leaks = crate::leak_check::watch(&["sk-made-up-0003"]);
        let s = Cached::new(Counting::default());
        s.inner
            .refuse
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(put_key(&s, Provider::OpenAi, "sk-made-up-0003").is_err());
        assert!(put_key(&s, Provider::OpenAi, "").is_err());
        assert!(!has_key(&s, Provider::OpenAi));
    }

    #[test]
    fn keys_live_only_in_the_store() {
        let _leaks = crate::leak_check::watch(&["sk-made-up-0003"]);
        let s = MemorySecretStore::new();
        assert!(!has_key(&s, Provider::OpenAi));
        put_key(&s, Provider::OpenAi, "sk-made-up-0003").unwrap();
        assert_eq!(
            secret_of(&s, Provider::OpenAi).map(|v| v.expose().to_owned()),
            Some("sk-made-up-0003".to_owned())
        );
        assert!(!has_key(&s, Provider::Anthropic));
        put_key(&s, Provider::OpenAi, "").unwrap();
        assert!(!has_key(&s, Provider::OpenAi));
        // The saved preferences never carry a key.
        let json = serde_json::to_string(&ReaderPrefs::default()).unwrap();
        assert!(!json.contains("sk-"));
    }

    /// X05-03: a dev-only provider saved by a dev build runs with no provider where it is not
    /// listed, and a removed provider name (`local_fake`) reads back as the no-provider default.
    /// Preferences stored under the old `mock` name alias to the same state.
    #[test]
    fn an_unlisted_dev_provider_runs_with_no_provider() {
        let p: ReaderPrefs = serde_json::from_str(r#"{"provider":"mock"}"#).unwrap();
        assert_eq!(p.provider, Provider::NotConnected);
        let p: ReaderPrefs = serde_json::from_str(r#"{"provider":"local_fake"}"#).unwrap();
        assert_eq!(p.provider, Provider::NotConnected);
        assert_eq!(effective_provider(&p), Provider::NotConnected);
        let p = ReaderPrefs {
            provider: Provider::Anthropic,
            ..ReaderPrefs::default()
        };
        assert_eq!(effective_provider(&p), Provider::Anthropic);
    }

    /// An empty stored secret is no key: it must not shadow the built-in fallback in
    /// `resolve_key` (the fallback fires only on `None`), nor read as saved in Settings.
    /// A personal build whose store picked up an empty placeholder refused Check me with
    /// "Add your key" although the baked key was there (sanity P13).
    #[test]
    fn an_empty_stored_secret_is_no_key_and_falls_through_to_the_builtin() {
        let s = MemorySecretStore::new();
        let p = Provider::OpenCodeGo;
        crate::delu_reader::bridge::drive(s.set(p.secret_key(), SecretValue::new("")))
            .expect("the memory store answers")
            .expect("the set succeeds");
        assert!(!has_key(&s, p));
        assert_eq!(secret_of(&s, p), None);
        assert_eq!(
            resolve_key(&s, p).map(|v| v.expose().to_owned()),
            builtin::key(p).map(|v| v.expose().to_owned()),
            "an empty store secret must reach the built-in key"
        );
    }

    /// P3/X05-03: under the dev options a native build with the `dev-proxy` feature lists
    /// and runs its proxy providers (the VM guests), and without them a saved proxy
    /// choice still runs with no provider.
    #[cfg(all(feature = "dev-proxy", not(target_family = "wasm")))]
    #[test]
    fn a_dev_proxy_provider_runs_native_under_dev_options_only() {
        assert!(Provider::listed(true).any(|q| q == Provider::ProxyOpenCodeGo));
        assert!(
            uses_builtin_key(&ReaderPrefs::default(), Provider::ProxyOpenCodeGo),
            "the proxy holds the dev keychain key"
        );
        assert!(!Provider::listed(false).any(|q| q.is_dev_proxy()));
        let p = ReaderPrefs {
            provider: Provider::ProxyOpenCodeGo,
            dev: true,
            ..ReaderPrefs::default()
        };
        assert_eq!(effective_provider(&p), Provider::ProxyOpenCodeGo);
        let p = ReaderPrefs {
            provider: Provider::ProxyOpenCodeGo,
            dev: false,
            ..ReaderPrefs::default()
        };
        assert_eq!(effective_provider(&p), Provider::NotConnected);
    }

    /// A test never opens the app's real keychain entry, not even when Settings renders.
    #[test]
    fn tests_only_open_the_throwaway_keychain_service() {
        let service = super::test_secret_service();
        assert!(service.starts_with("delu-pad-test-app-"), "{service}");
        assert_ne!(service, delu_native::AI_KEYS_SERVICE);
        assert_ne!(service, delu_native::AI_KEYS_LEGACY_SERVICE);
        assert_ne!(service, "delu-pad-dev");
        let legacy = super::test_secret_legacy_service();
        assert_ne!(legacy, delu_native::AI_KEYS_SERVICE);
        assert_ne!(legacy, delu_native::AI_KEYS_LEGACY_SERVICE);
        assert_ne!(legacy, delu_native::SYNC_GIT_SERVICE);
        assert_ne!(legacy, delu_native::SYNC_GIT_LEGACY_SERVICE);
    }
    /// A debug build never constructs the native store: every rebuild changes the ad-hoc
    /// signature and macOS would re-prompt for keychain items an earlier build created, so
    /// debug builds keep secrets in memory for the session (Zed's development provider).
    #[cfg(all(
        debug_assertions,
        not(feature = "personal"),
        not(target_family = "wasm")
    ))]
    #[test]
    fn a_debug_build_never_constructs_the_native_store() {
        assert!(matches!(
            super::Secrets::open().store,
            super::Store::Memory(_)
        ));
    }

    /// In every profile, `open` agrees with the gate: a release-profile test run opens the
    /// throwaway native store, a debug one the memory store.
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn open_agrees_with_the_session_only_gate() {
        assert_eq!(
            super::Secrets::open().is_session_only(),
            super::SESSION_ONLY_DEV
        );
    }

    /// The key fact names where the key really is: session-only copy never claims a keychain.
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn the_key_line_says_where_the_key_really_is() {
        for p in [Provider::Anthropic, Provider::ChatGpt, Provider::OpenCode] {
            assert!(
                p.key_line_for(KeptIn::Session)
                    .contains("for this session only"),
                "{p:?}: {}",
                p.key_line_for(KeptIn::Session)
            );
            assert!(
                !p.key_line_for(KeptIn::Keychain)
                    .contains("for this session only"),
                "{p:?}: {}",
                p.key_line_for(KeptIn::Keychain)
            );
        }
    }

    /// No built-in key in an ordinary build: the app's own store is the only key source, so an
    /// empty store resolves to no key for every provider. A personal build is the one exception
    /// (its baked key), gated out here.
    #[cfg(not(feature = "personal"))]
    #[test]
    fn an_ordinary_build_has_no_builtin_key() {
        let _leaks = crate::leak_check::watch(&["sk-made-up-0003"]);
        let s = MemorySecretStore::new();
        for p in Provider::ALL {
            assert!(!builtin::present(p), "{p:?}");
            assert_eq!(builtin::label(p), "", "{p:?}");
            assert_eq!(resolve_key(&s, p), None, "{p:?}");
            if !p.is_dev_proxy() {
                assert!(!uses_builtin_key(&ReaderPrefs::default(), p), "{p:?}");
            }
        }
        put_key(&s, Provider::Anthropic, "sk-made-up-0003").unwrap();
        assert_eq!(
            resolve_key(&s, Provider::Anthropic)
                .as_ref()
                .map(SecretValue::expose),
            Some("sk-made-up-0003"),
            "the user's own saved key is the key that runs"
        );
        assert!(has_key(&s, Provider::Anthropic));
    }

    /// A build carrying the `dev-keys` flag lists no built-in provider: every row reads as
    /// unconnected until the user connects one, exactly like a shipped build. The flag is inert
    /// in the app; this is the regression test for the built-in dev key it used to enable.
    #[cfg(all(feature = "dev-keys", not(feature = "personal")))]
    #[test]
    fn a_dev_keys_build_lists_no_builtin_provider() {
        let s = MemorySecretStore::new();
        for p in Provider::ALL {
            assert!(!builtin::present(p), "{p:?} must have no built-in key");
            assert!(
                !opencode_builtin_form(p, builtin::present(p)),
                "{p:?} must not take the built-in form"
            );
            assert_eq!(resolve_key(&s, p), None, "{p:?}");
        }
        for p in Provider::listed(false) {
            let keyed = has_key(&s, p) || builtin::present(p);
            let (_, state) = provider_tile_copy(
                p,
                &ReaderPrefs::default(),
                LocalProbe::Idle,
                None,
                keyed,
                false,
                false,
                "",
                None,
            );
            assert_ne!(state, "Built in", "{p:?} must not read as built in");
        }
    }

    #[test]
    fn the_saved_choices_drive_the_reader() {
        let mut p = ReaderPrefs {
            cadence: Cadence::OnAsk,
            max_notes: 2,
            battery_on_ask: false,
            ..ReaderPrefs::default()
        };
        p.kinds[2] = false;
        let s = p.to_settings();
        assert_eq!(s.disabled_kinds, vec![delu_ai::Kind::Fallacy]);
        assert_eq!(s.mode, delu_ai::Mode::Manual);
        assert_eq!(s.max_per_run, 2);
        assert!(!s.on_battery_manual_only);
        // Four switch kinds on, plus the three switchless kinds that ride
        // along whenever any switch is on (cloud runs included).
        assert_eq!(s.enabled_kinds.len(), 7);
        assert!(!s.enabled_kinds.contains(&delu_ai::Kind::Fallacy));
        assert!(s.enabled_kinds.contains(&delu_ai::Kind::Question));
        assert_eq!(ReaderPrefs::default().to_settings().enabled_kinds.len(), 8);
        assert!(
            ReaderPrefs::default()
                .to_settings()
                .disabled_kinds
                .is_empty()
        );
        // Assumption is KINDS[3]: with it off, a local run keeps the three
        // switchless tier kinds; with every switch off, all five are disabled.
        let mut p = ReaderPrefs::default();
        p.kinds[3] = false;
        assert_eq!(
            p.to_settings().disabled_kinds,
            vec![delu_ai::Kind::Assumption]
        );
        let mut p = ReaderPrefs::default();
        p.kinds = [false; 5];
        assert_eq!(p.to_settings().disabled_kinds.len(), 5);
        assert!(p.to_settings().enabled_kinds.is_empty());
    }

    /// Through the real Settings switches: every switch off sends nothing
    /// locally and says so; one switch on keeps the switchless tier kinds.
    #[test]
    fn everything_off_from_the_real_switches_sends_nothing_locally() {
        use std::sync::Arc;

        use delu_ai::{
            CompletionRequest, CompletionResponse, LlmClient, LlmFuture, ModelRef, ProviderKind,
            Usage,
        };
        use delu_core::Workspace;
        use delu_ports::{FixedClock, MemoryVault, SeqIdGen, VaultPath};
        use delu_reader::{BlockRef, ReaderSession};

        #[derive(Default)]
        struct Capture {
            seen: std::sync::Mutex<Vec<CompletionRequest>>,
        }
        impl LlmClient for Capture {
            fn complete(
                &self,
                req: CompletionRequest,
            ) -> LlmFuture<'_, Result<CompletionResponse, delu_ai::LlmError>> {
                self.seen.lock().expect("seen").push(req);
                Box::pin(futures::future::ready(Ok(CompletionResponse {
                    text: "{\"annotations\":[],\"nothing_to_flag\":true}".into(),
                    usage: Usage::default(),
                    model: "mock".into(),
                })))
            }
        }
        let run_with = |prefs: &ReaderPrefs| {
            let vault = MemoryVault::new();
            vault
                .put(
                    "n.md",
                    "# Title\n\nEveryone always agrees with this claim here.\n",
                )
                .unwrap();
            let mut ws = futures::executor::block_on(Workspace::open(
                vault,
                FixedClock::new(0),
                SeqIdGen::new("id"),
            ))
            .unwrap();
            let capture = Arc::new(Capture::default());
            let mut session = ReaderSession::new(
                Arc::clone(&capture),
                ModelRef {
                    provider: ProviderKind::Ollama,
                    model: "mock".into(),
                },
                prefs.to_settings(),
            );
            let path = VaultPath::new("n.md").unwrap();
            session.open_note(&ws, &path).unwrap();
            let outcome = match session.check_me(&ws, &path, &[BlockRef::Index(1)], 1_000) {
                Ok(run) => futures::executor::block_on(session.run(&mut ws, run, 2_000)),
                Err(e) => Err(e),
            };
            (capture, outcome)
        };
        // Every switch off: nothing sent, and told.
        let mut prefs = ReaderPrefs::default();
        prefs.kinds = [false; 5];
        let (capture, outcome) = run_with(&prefs);
        assert!(
            matches!(
                outcome,
                Err(delu_reader::ReaderError::Engine(
                    delu_ai::EngineError::NoKinds
                ))
            ),
            "told: {outcome:?}"
        );
        assert_eq!(capture.seen.lock().expect("seen").len(), 0, "no check runs");
        // One switch on (Counterpoint), Assumption off: the switchless
        // tier kinds are asked for, assumption is not.
        let mut prefs = ReaderPrefs::default();
        prefs.kinds = [true, false, false, false, false];
        let (capture, outcome) = run_with(&prefs);
        assert!(outcome.is_ok(), "{outcome:?}");
        let seen = capture.seen.lock().expect("seen");
        assert_eq!(seen.len(), 1);
        let kinds = seen[0]
            .json_schema
            .as_ref()
            .and_then(|s| s.pointer("/properties/annotations/items/properties/kind/enum"))
            .and_then(serde_json::Value::as_array)
            .map_or_else(Vec::new, |a| {
                a.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            });
        let mut sorted = kinds.clone();
        sorted.sort();
        assert_eq!(sorted, ["ambiguity", "evidence_gap", "question"]);
    }

    #[test]
    fn capabilities_name_what_a_browser_cannot_do() {
        assert_eq!(Provider::ChatGpt.caps().auth, Auth::SignIn);
        assert_eq!(Provider::ChatGpt.caps().runs, Where::DesktopAndAndroid);
        assert!(Provider::OpenCodeGo.caps().opt_in.is_some());
        assert!(Provider::Anthropic.caps().opt_in.is_none());
        assert!(
            Provider::Ollama.is_local()
                && Provider::LmStudio.is_local()
                && !Provider::OpenAi.is_local()
        );
        // The list is the connect choices where they can run (the web build
        // hides ChatGPT and both OpenCode rows until their inference CORS checks
        // pass); the dev server and proxy entries stay behind the dev options.
        assert_eq!(
            Provider::listed(false).count(),
            if cfg!(target_family = "wasm") { 2 } else { 8 }
        );
        let proxies = Provider::ALL
            .iter()
            .filter(|p| p.is_dev_proxy() && p.available())
            .count();
        assert_eq!(
            Provider::listed(true).count(),
            Provider::listed(false).count() + proxies
        );
        assert!(!Provider::listed(false).any(Provider::is_dev_proxy));
        for p in Provider::ALL.into_iter().filter(|p| p.is_dev_proxy()) {
            assert!(p.name().ends_with(" via dev proxy"), "{p:?}");
            assert_eq!(p.caps().auth, Auth::None);
            assert!(!p.models().is_empty());
        }
        assert!(Provider::listed(true).all(Provider::available));
        assert!(!Provider::listed(true).any(|p| p == Provider::NotConnected));
    }

    #[test]
    fn caps_come_from_the_delu_ai_table() {
        for p in Provider::ALL {
            let Some(kind) = p.kind() else { continue };
            let c = kind.capabilities();
            assert_eq!(p.caps().opt_in, c.warning, "{p:?}");
            assert_eq!(
                kind.available_on_web(),
                p.caps().runs == Where::Everywhere,
                "{p:?}"
            );
        }
        assert_eq!(Provider::NotConnected.caps().auth, Auth::None);
    }

    #[test]
    fn the_daily_cap_steps_in_quarters_within_bounds() {
        let mut p = ReaderPrefs::default();
        p.step_daily_cap(1);
        assert_eq!(p.daily_cap_cents, 125);
        p.step_daily_cap(-100);
        assert_eq!(p.daily_cap_cents, 0);
        p.step_daily_cap(1000);
        assert_eq!(p.daily_cap_cents, 5_000);
    }

    /// The probe never overwrites a saved pick; it saves the shown default
    /// only into an empty pick while the local row is active.
    #[test]
    fn probe_model_save_never_overwrites_a_saved_pick() {
        let ids = vec!["qwen3:4b".to_owned(), "gemma3:4b".to_owned()];
        assert_eq!(probe_model_save("qwen3:4b", &ids, true), None);
        assert_eq!(
            probe_model_save("phi3:mini", &ids, true),
            None,
            "missing pick kept"
        );
        assert_eq!(
            probe_model_save("", &ids, true),
            Some("qwen3:4b".to_owned())
        );
        assert_eq!(
            probe_model_save("", &ids, false),
            None,
            "only under the active row"
        );
        assert_eq!(
            probe_model_save("", &[], true),
            None,
            "an empty answer changes nothing"
        );
    }

    /// A key saved for a row that is not in use reads Connected there, and a
    /// Connected row offers Use: the record is all "ready" needs, so a check that
    /// never ran (the key store is read only when a key is about to be used) is
    /// no reason for Try again. Try again belongs to a check that ran and could
    /// not finish, and that row reads Saved key, never Connected. Connected means
    /// ready, not in use.
    #[test]
    fn tile_copy_connected_reads_connected_and_use_when_not_in_use() {
        let prefs = ReaderPrefs::default();
        let (sub, right) = provider_tile_copy(
            Provider::OpenAi,
            &prefs,
            LocalProbe::Idle,
            None,
            true,
            false,
            false,
            false,
            "gpt-6.1-terra",
            false,
            None,
        );
        assert_eq!(
            right,
            RowRight::Use,
            "an unchecked saved key is ready to use"
        );
        assert_eq!(sub, "Connected \u{b7} GPT-6.1 Terra");
        let (sub, right) = provider_tile_copy(
            Provider::OpenAi,
            &prefs,
            LocalProbe::Idle,
            None,
            true,
            false,
            false,
            false,
            "gpt-6.1-terra",
            false,
            Some(&KeyCheck::NoNetwork),
        );
        assert_eq!(right, RowRight::TryAgain, "a check that could not finish");
        assert_ne!(
            sub, "Connected \u{b7} GPT-6.1 Terra",
            "and the row does not claim Connected"
        );
        // A key store that did not answer (a denied prompt) changes nothing about the row.
        let (sub, right) = provider_tile_copy(
            Provider::OpenAi,
            &prefs,
            LocalProbe::Idle,
            None,
            true,
            false,
            false,
            false,
            "gpt-6.1-terra",
            false,
            Some(&KeyCheck::Unreachable),
        );
        assert_eq!(sub, "Connected \u{b7} GPT-6.1 Terra");
        assert_eq!(right, RowRight::Use);
        let (_, right) = provider_tile_copy(
            Provider::OpenAi,
            &prefs,
            LocalProbe::Idle,
            None,
            true,
            false,
            false,
            false,
            "gpt-6.1-terra",
            false,
            Some(&KeyCheck::Works("gpt-6.1-terra".into())),
        );
        assert_eq!(right, RowRight::Use);
        let (_, right) = provider_tile_copy(
            Provider::OpenAi,
            &prefs,
            LocalProbe::Idle,
            None,
            true,
            false,
            true,
            false,
            "gpt-6.1-terra",
            false,
            None,
        );
        assert_eq!(right, RowRight::InUse);
    }

    /// A saved pick missing from the answered list refuses by name; an
    /// unanswered or empty list changes nothing.
    #[test]
    fn missing_saved_model_names_the_pick() {
        let live = vec!["qwen3:4b".to_owned()];
        assert_eq!(
            missing_saved_model("gemma3:4b", Some(&live)).as_deref(),
            Some(
                "gemma3:4b isn't on this computer any more. Choose a model in Settings \u{203a} Delu AI."
            )
        );
        assert_eq!(missing_saved_model("qwen3:4b", Some(&live)), None);
        assert_eq!(missing_saved_model("", Some(&live)), None);
        assert_eq!(missing_saved_model("gemma3:4b", None), None);
        // A server that answered with nothing to offer no longer has the pick either.
        assert!(missing_saved_model("gemma3:4b", Some(&[])).is_some());
        // The choice function itself falls back to the list's first when the
        // pick is not in it; the sync layer refuses by name instead (above),
        // so the saved pick is what the person is told about.
        assert_eq!(
            choice_model(Provider::OnThisComputer, "gemma3:4b", &live, false),
            "qwen3:4b"
        );
        assert_eq!(
            choice_model(Provider::OnThisComputer, "", &live, false),
            "qwen3:4b"
        );
    }

    #[test]
    fn opencode_go_lists_readable_models_and_a_pick_persists() {
        let p = Provider::OpenCodeGo;
        assert_eq!(
            p.models(),
            &[
                delu_ai::GO_DEFAULT_MODEL,
                "deepseek-v4.1-flash",
                "hy4-flash"
            ]
        );
        assert_eq!(
            p.model_note(delu_ai::GO_DEFAULT_MODEL),
            Some("Default. Free"),
            "the default is marked in the picker, and says it is free"
        );
        assert_eq!(
            Provider::OpenCode.model_note(delu_ai::GO_DEFAULT_MODEL),
            Some("Free"),
            "only the Go rows call it the default"
        );
        assert_eq!(Provider::model_label("hy4-flash"), "Hy4 Flash");
        assert_eq!(
            Provider::model_label("claude-haiku-5-5"),
            "claude-haiku-5-5"
        );
        assert!(p.models().iter().all(|m| p.model_note(m).is_some()));
        let mut r = ReaderPrefs::default();
        r.pick_provider(p);
        assert_eq!(r.model(), delu_ai::GO_DEFAULT_MODEL);
        assert!(
            r.model.is_empty() && r.remembered_model(p).is_empty(),
            "connecting writes no pick: the default is shown, never saved"
        );
        #[cfg(feature = "dev-proxy")]
        assert_eq!(
            Provider::ProxyOpenCodeGo.models(),
            p.models(),
            "the proxy lists both light models too"
        );
        r.model = "hy4-flash".into();
        let back: ReaderPrefs = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back.model(), "hy4-flash");
        r.model = "gone".into();
        assert_eq!(r.model(), delu_ai::GO_DEFAULT_MODEL);
    }

    #[test]
    fn catalogue_zero_price_models_are_marked_free() {
        // L8: free marking follows snapshot price data, not only known ids.
        let free = delu_ai::bundled_catalogue(&delu_ai::ProviderKind::OpenRouter)
            .iter()
            .find(|m| m.price.is_some_and(|p| p.input == 0 && p.output == 0))
            .map(|m| m.id.clone());
        if let Some(id) = free {
            assert!(
                Provider::OpenRouter
                    .model_note(&id)
                    .is_some_and(|n| n.starts_with("Free")),
                "{id} is priced zero in the snapshot"
            );
        }
        assert_eq!(
            Provider::OpenRouter.model_note("definitely-not-a-model"),
            None
        );
    }

    #[test]
    fn the_picker_list_is_not_cut() {
        // Every model the key can use is listed, however many the feed returns:
        // the free model must never fall off the end of a capped list.
        let live: Vec<String> = (0..60).map(|i| format!("model-{i}")).collect();
        let list = Provider::OpenCodeGo.effective_models(Some(&live), "");
        assert!(list.len() >= 63, "{}", list.len());
        assert!(list.iter().any(|m| m == delu_ai::GO_DEFAULT_MODEL));
        assert!(list.iter().any(|m| m == "model-59"));
        let saved = Provider::OpenCodeGo.effective_models(None, "muse-ember-1.1-free");
        assert!(saved.iter().any(|m| m == "muse-ember-1.1-free"));
    }

    /// A09-14: Fewer like this turns the kind off in the saved preferences.
    #[test]
    fn turning_a_kind_off_is_saved_in_the_prefs() {
        let mut p = ReaderPrefs::default();
        let i = KINDS
            .iter()
            .position(|(k, _)| *k == Kind::Counterpoint)
            .unwrap();
        p.kinds[i] = true;
        assert!(p.turn_off(Kind::Counterpoint));
        assert!(!p.kinds[i]);
        assert!(!p.turn_off(Kind::Counterpoint), "already off");
    }

    /// A06-12: the stored names are the ones earlier builds derived from the display names, and
    /// no two providers share one, so existing keys still read after any later label change.
    #[test]
    fn keychain_names_are_frozen_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for p in Provider::ALL {
            // ChatGpt's display name dropped "subscription" in the Delu AI rename, and
            // OpenCode gained "Zen" in the split; both stored names stay frozen so
            // existing credentials still read (A06-12).
            if p != Provider::NotConnected && p != Provider::ChatGpt && p != Provider::OpenCode {
                let derived = format!("reader.{}", p.name().to_lowercase().replace(' ', "-"));
                assert_eq!(p.secret_key(), derived, "{p:?}");
            }
            assert!(seen.insert(p.secret_key()), "{p:?}");
        }
        assert_eq!(
            Provider::ChatGpt.secret_key(),
            "reader.chatgpt-subscription"
        );
        assert_eq!(Provider::OpenCode.secret_key(), "reader.opencode");
    }

    #[test]
    fn no_provider_is_the_default_state_and_stays_unlisted() {
        assert_eq!(Provider::NotConnected.name(), "No provider");
        assert_eq!(Provider::model_label("mock"), "mock");
        assert_eq!(Provider::NotConnected.secret_key(), "reader.none");
        assert_eq!(Provider::NotConnected.models(), &[] as &[&str]);
    }

    #[test]
    fn every_key_provider_lists_models() {
        for p in Provider::ALL {
            assert_eq!(
                p.models().is_empty(),
                matches!(
                    p,
                    Provider::LmStudio
                        | Provider::Ollama
                        | Provider::OnThisComputer
                        | Provider::NotConnected
                ),
                "{p:?}"
            );
        }
    }

    /// F08: no provider connected says so as a fact, and a ChatGPT sign-in never reads "No key yet".
    #[test]
    fn provider_tiles_say_no_network_as_a_fact_and_sign_in_never_key() {
        let d = ReaderPrefs::default();
        let (sub, right) = provider_tile_copy(
            Provider::NotConnected,
            &d,
            LocalProbe::Idle,
            None,
            false,
            false,
            false,
            true,
            "",
            false,
            None,
        );
        assert_eq!(sub, "No provider connected");
        assert_eq!(right, RowRight::None);
        let (sub, right) = provider_tile_copy(
            Provider::ChatGpt,
            &d,
            LocalProbe::Idle,
            None,
            false,
            false,
            false,
            true,
            "gpt-6.1-terra",
            false,
            None,
        );
        assert_eq!(sub, "Sign in with your ChatGPT plan");
        assert_eq!(right, RowRight::SignIn);
        let (_, right) = provider_tile_copy(
            Provider::ChatGpt,
            &d,
            LocalProbe::Idle,
            None,
            false,
            true,
            true,
            false,
            "gpt-6.1-terra",
            false,
            None,
        );
        assert_eq!(right, RowRight::InUse);
        let (sub, right) = provider_tile_copy(
            Provider::Ollama,
            &d,
            LocalProbe::Idle,
            None,
            false,
            false,
            false,
            true,
            "",
            false,
            None,
        );
        assert_eq!(sub, "Ollama");
        assert_eq!(right, RowRight::None);
        let (sub, right) = provider_tile_copy(
            Provider::Anthropic,
            &d,
            LocalProbe::Idle,
            None,
            false,
            false,
            false,
            true,
            "",
            false,
            None,
        );
        assert_eq!(sub, "Your own API key");
        assert_eq!(right, RowRight::AddKey);
        // A failed check must not look connected: the Connected sub is for a key
        // with no failed answer. A refused key gets Replace key, every other
        // failed answer Try again; a check still running (or never run) is
        // neither, and the row offers Use.
        for failed in [
            KeyCheck::Refused,
            KeyCheck::Unconfirmed,
            KeyCheck::NoNetwork,
            KeyCheck::Unchecked,
            KeyCheck::TimedOut,
            KeyCheck::Unavailable,
            KeyCheck::Failed,
            KeyCheck::Checking,
        ] {
            let (sub, right) = provider_tile_copy(
                Provider::Anthropic,
                &d,
                LocalProbe::Idle,
                None,
                true,
                false,
                false,
                false,
                "claude-x",
                false,
                Some(&failed),
            );
            if failed == KeyCheck::Checking {
                assert_eq!(right, RowRight::Use, "{failed:?}");
                continue;
            }
            if failed == KeyCheck::Refused {
                assert_eq!(sub, "Key refused", "{failed:?}");
                assert_eq!(right, RowRight::Replace, "{failed:?}");
            } else {
                assert_eq!(sub, "Your own API key", "{failed:?}");
                assert_eq!(right, RowRight::TryAgain, "{failed:?}");
            }
        }
        let (sub, right) = provider_tile_copy(
            Provider::Anthropic,
            &d,
            LocalProbe::Idle,
            None,
            true,
            false,
            false,
            false,
            "gpt-6.1-terra",
            false,
            Some(&KeyCheck::Works("gpt-6.1-terra".into())),
        );
        assert_eq!(sub, "Connected \u{b7} GPT-6.1 Terra");
        assert_eq!(right, RowRight::Use);
        let (sub, right) = provider_tile_copy(
            Provider::OpenCodeGo,
            &d,
            LocalProbe::Idle,
            None,
            true,
            false,
            false,
            false,
            "hy4-flash",
            false,
            Some(&KeyCheck::Refused),
        );
        assert_eq!(sub, "Key refused");
        assert_eq!(right, RowRight::Replace);
    }

    /// Local AI is part of every build that can reach a loopback server: the row is listed
    /// where the platform runs it, and a saved local choice is the provider in use.
    #[test]
    fn local_row_is_listed_and_a_saved_local_choice_is_in_use() {
        assert!(Provider::listed(false).any(|p| p == Provider::OnThisComputer));
        let mut prefs = ReaderPrefs::default();
        prefs.provider = Provider::OnThisComputer;
        assert_eq!(effective_provider(&prefs), Provider::OnThisComputer);
    }

    /// Spec §9.1: the user-facing list is the connect choices in easiest-first
    /// order (web drops ChatGPT and both OpenCode rows until their CORS checks
    /// pass); dev rows stay dev-gated.
    #[test]
    fn shown_rows_are_the_connect_choices() {
        let listed: Vec<Provider> = Provider::listed(false).collect();
        if cfg!(target_family = "wasm") {
            assert_eq!(listed, [Provider::OpenAi, Provider::Anthropic]);
        } else {
            assert_eq!(
                listed,
                [
                    Provider::ChatGpt,
                    Provider::OpenAi,
                    Provider::Anthropic,
                    Provider::Google,
                    Provider::OpenRouter,
                    Provider::OpenCode,
                    Provider::OpenCodeGo,
                    Provider::OnThisComputer
                ]
            );
        }
        assert!(
            !listed.contains(&Provider::NotConnected),
            "no selection is its shape"
        );
        assert!(
            !listed.contains(&Provider::VercelGateway),
            "hidden for now, code kept"
        );
        assert!(!Provider::listed(true).any(|p| p == Provider::NotConnected));
    }

    /// The model menu's order: recommended (curated) first in listed
    /// order, then the rest by family a-z, newest first in each family.
    #[test]
    fn the_model_menu_orders_recommended_then_family_newest_first() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let sorted = Workspace::menu_model_order(
            Provider::Anthropic,
            &ids(&[
                "claude-sonnet-4-6",
                "claude-fable-5",
                "claude-opus-4-6",
                "claude-sonnet-5-5",
                "claude-fable-5-2",
                "claude-haiku-4-5-20251001",
                "claude-haiku-4-5",
                "claude-haiku-5-5",
                "claude-opus-5-5",
                "claude-fable-5-1",
            ]),
        );
        assert_eq!(sorted[0], "claude-haiku-5-5", "recommended first");
        assert_eq!(
            sorted[1], "claude-sonnet-5-5",
            "recommended in listed order"
        );
        let pos = |id: &str| sorted.iter().position(|m| m == id).unwrap();
        assert!(
            pos("claude-fable-5-2") < pos("claude-fable-5-1")
                && pos("claude-fable-5-1") < pos("claude-fable-5"),
            "fable newest first: {sorted:?}"
        );
        assert!(
            pos("claude-fable-5") < pos("claude-haiku-4-5-20251001")
                && pos("claude-haiku-4-5-20251001") < pos("claude-haiku-4-5"),
            "haiku after fable, dated build first: {sorted:?}"
        );
        assert!(
            pos("claude-haiku-4-5") < pos("claude-opus-5-5")
                && pos("claude-opus-5-5") < pos("claude-opus-4-6"),
            "opus after haiku, newest first: {sorted:?}"
        );
        assert!(pos("claude-opus-4-6") < pos("claude-sonnet-4-6"));
        // A local server's list keeps the server's own order.
        let local = ids(&["qwen3:4b", "llama3.1:8b"]);
        assert_eq!(
            Workspace::menu_model_order(Provider::OnThisComputer, &local),
            local
        );
    }

    /// Review B2, pure half: a legacy OpenAI pick widens the effective
    /// list to two choices (so the menu exists), `choice_model` returns
    /// exactly that pick (the one-source name `shown_model` displays),
    /// and `pick_missing` flags it (the client build then sends nothing
    /// under the gone model).
    #[test]
    fn a_legacy_pick_widens_the_list_and_is_the_sent_model() {
        let live = ["gpt-6.1-terra".to_owned()];
        let list = Provider::OpenAi.effective_models(Some(&live), "gpt-legacy-1");
        assert!(
            list.iter().any(|m| m == "gpt-6.1-terra") && list.len() > 1,
            "bundled plus saved legacy: {list:?}"
        );
        assert_eq!(
            choice_model(Provider::OpenAi, "gpt-legacy-1", &list, false),
            "gpt-legacy-1",
            "the shown name is the sent model"
        );
        assert!(
            pick_missing(Provider::OpenAi, "gpt-legacy-1", Some(&live)),
            "known gone: the build refuses it, nothing is sent"
        );
        // The row says so in plain words (fn-level: row subs carry no
        // debug selector of their own).
        let prefs = ReaderPrefs {
            provider: Provider::OpenAi,
            ..ReaderPrefs::default()
        };
        let (sub, right) = provider_tile_copy(
            Provider::OpenAi,
            &prefs,
            LocalProbe::Idle,
            None,
            true,
            false,
            true,
            false,
            "gpt-legacy-1",
            true,
            Some(&KeyCheck::Works("gpt-6.1-terra".into())),
        );
        assert_eq!(sub, "Connected \u{b7} gpt-legacy-1 \u{b7} not found");
        assert_eq!(right, RowRight::InUse);
    }

    /// Consent versions: confirming stamps the current sheet version, an
    /// old yes (version 0) is stale for pairs but still consents reads,
    /// declining never confirms, and forgetting returns to no answer. A
    /// provider change keeps a current yes.
    #[test]
    fn consent_version_gates_pairs_not_reads() {
        let choice = |provider: Provider| crate::delu_reader::provider::Choice {
            provider,
            model: String::new(),
            keyed: true,
            chatgpt: false,
            chatgpt_free: false,
            builtin_key: false,
            local_kind: None,
            local_base: None,
        };
        let mut p = ReaderPrefs {
            provider: Provider::Anthropic,
            ..ReaderPrefs::default()
        };
        assert_eq!(p.consent_version, 0, "a fresh prefs has answered nothing");
        assert!(
            !relations_consent_stale(&p, Some(&choice(Provider::Anthropic))),
            "never answered: the ordinary hold is the gate, not staleness"
        );
        // An old yes (an older sheet that did not name the pairs).
        p.consent_once = true;
        assert!(
            relations_consent_stale(&p, Some(&choice(Provider::Anthropic))),
            "a version-0 yes owes the current sheet before pairs are sent"
        );
        assert!(
            !consent_held(&p, Some(&choice(Provider::Anthropic))),
            "ordinary reads stay consented on the old yes"
        );
        assert!(
            !relations_consent_stale(&p, None),
            "no ready provider: nothing would be sent, nothing is stale"
        );
        // Answering the current sheet stamps the version.
        p.confirm();
        assert_eq!(p.consent_version, CURRENT_CONSENT_VERSION);
        assert!(!relations_consent_stale(
            &p,
            Some(&choice(Provider::Anthropic))
        ));
        // A provider change keeps the current yes.
        p.provider = Provider::OpenAi;
        assert!(
            !relations_consent_stale(&p, Some(&choice(Provider::OpenAi))),
            "the current yes covers every provider"
        );
        // Declined is not confirmed, at any version.
        let mut declined = ReaderPrefs {
            provider: Provider::Anthropic,
            ..ReaderPrefs::default()
        };
        declined.decline();
        assert!(!declined.is_confirmed());
        assert!(!relations_consent_stale(
            &declined,
            Some(&choice(Provider::Anthropic))
        ));
        // Forgetting (key removed) returns to no answer at version 0.
        p.forget();
        assert!(!p.consent_once && p.consent_version == 0);
    }

    /// Spec §9.2/§5: a saved hidden provider keeps running and shows its extra row.
    #[test]
    fn hidden_provider_code_still_runs() {
        for hidden in [
            Provider::VercelGateway,
            Provider::Ollama,
            Provider::LmStudio,
        ] {
            let prefs = ReaderPrefs {
                provider: hidden,
                ..ReaderPrefs::default()
            };
            assert_eq!(effective_provider(&prefs), hidden, "{hidden:?}");
            let listed: Vec<Provider> = Provider::listed(dev_options(&prefs)).collect();
            assert_eq!(
                Provider::saved_hidden_row(&prefs, &listed),
                Some(hidden),
                "{hidden:?} shows one extra row after the shown rows"
            );
        }
        let fresh = ReaderPrefs::default();
        let listed: Vec<Provider> = Provider::listed(false).collect();
        assert_eq!(Provider::saved_hidden_row(&fresh, &listed), None);
        let openai = ReaderPrefs {
            provider: Provider::OpenAi,
            ..ReaderPrefs::default()
        };
        assert_eq!(Provider::saved_hidden_row(&openai, &listed), None);
    }

    /// Spec §9.3: the ChatGPT first-use confirmation is once per account.
    #[test]
    fn chatgpt_first_use_confirmation_once() {
        let mut p = ReaderPrefs::default();
        assert!(!p.chatgpt_plan_confirmed("ada@example.test"));
        p.confirm_chatgpt_plan("ada@example.test");
        assert!(p.chatgpt_plan_confirmed("ada@example.test"));
        p.confirm_chatgpt_plan("ada@example.test");
        assert_eq!(
            p.chatgpt_confirmed.len(),
            1,
            "confirming again stores nothing new"
        );
        assert!(!p.chatgpt_plan_confirmed("grace@example.test"));
        let declined = ReaderPrefs::default();
        assert!(!declined.chatgpt_plan_confirmed("ada@example.test"));
    }

    /// Spec §9.4: the plan indicator follows the connected, plan-eligible state only.
    #[test]
    fn using_plan_indicator_follows_state() {
        assert_eq!(
            chatgpt_model_line(Provider::ChatGpt, true, false, "GPT-6.1 Terra"),
            "GPT-6.1 Terra \u{b7} Using ChatGPT plan"
        );
        assert_eq!(
            chatgpt_model_line(Provider::ChatGpt, true, true, "GPT-6.1 Terra"),
            "GPT-6.1 Terra",
            "a Free identity-only sign-in shows no indicator"
        );
        assert_eq!(
            chatgpt_model_line(Provider::ChatGpt, false, false, "GPT-6.1 Terra"),
            "GPT-6.1 Terra"
        );
        assert_eq!(
            chatgpt_model_line(Provider::OpenAi, true, false, "GPT-6.1 Terra"),
            "GPT-6.1 Terra",
            "no other provider shows one"
        );
        // The Manage usage link beside the model line follows the same state.
        assert!(using_chatgpt_plan(Provider::ChatGpt, true, false));
        assert!(!using_chatgpt_plan(Provider::ChatGpt, true, true));
        assert!(!using_chatgpt_plan(Provider::ChatGpt, false, false));
        assert!(!using_chatgpt_plan(Provider::OpenAi, true, false));
    }

    /// Spec §9.5/§9.6: the Free state offers the API key path; the limit copy leads
    /// with Manage usage at the SIWC URL.
    #[test]
    fn free_identity_only_offers_api_key_and_limit_leads_with_manage_usage() {
        assert_eq!(MANAGE_USAGE_URL, "https://chatgpt.com/settings/usage");
        assert_eq!(chatgpt_limit_copy(), "ChatGPT plan limit reached.");
        assert_eq!(Provider::OpenAi.name(), "OpenAI");
    }

    /// Spec §9.6 by name: Manage usage rides in the connected detail and on the daily
    /// line, and a plan limit leads with it at the SIWC URL.
    #[test]
    fn manage_usage_link_in_connected_and_limit_states() {
        assert_eq!(MANAGE_USAGE_URL, "https://chatgpt.com/settings/usage");
        assert_eq!(chatgpt_limit_copy(), "ChatGPT plan limit reached.");
        assert!(
            CHATGPT_PRIVACY_NOTE.contains("data controls"),
            "the connected detail carries the §14 privacy consequence"
        );
        assert!(
            provider_privacy_full_for(Provider::ChatGpt, KeptIn::Keychain)
                .is_some_and(|t| t.contains(CHATGPT_PRIVACY_NOTE)),
            "the ChatGPT facts ride in What leaves this device"
        );
    }

    /// Spec §9.8: a free model this key cannot use lands in the Not available state.
    #[test]
    fn opencode_not_available_state_detection() {
        let refused = |model: &str| delu_ai::LlmError::ModelRefused {
            model: model.to_owned(),
        };
        let default = delu_ai::OPENCODE_DEFAULT_MODEL;
        assert_eq!(
            opencode_refused_free_model(Provider::OpenCode, default, &refused(default)).as_deref(),
            Some(default)
        );
        assert!(
            opencode_refused_free_model(
                Provider::OpenCode,
                delu_ai::OPENCODE_FREE_FLASH_MODEL,
                &refused(delu_ai::OPENCODE_FREE_FLASH_MODEL)
            )
            .is_some()
        );
        assert!(
            opencode_refused_free_model(
                Provider::OpenCode,
                "deepseek-v4.1-flash",
                &refused("deepseek-v4.1-flash")
            )
            .is_none()
        );
        assert!(
            opencode_refused_free_model(
                Provider::OpenCode,
                default,
                &delu_ai::LlmError::Network("request timed out".into())
            )
            .is_none()
        );
        assert!(
            opencode_refused_free_model(Provider::OpenCode, default, &delu_ai::LlmError::Auth)
                .is_none()
        );
        assert!(
            opencode_refused_free_model(Provider::OpenCodeGo, default, &refused(default)).is_none()
        );
    }

    /// Spec §9.9: the alpha built-in form exists only where the build supplies a key,
    /// and only on the Go row (the built-in key is a Go key since the split).
    #[test]
    fn opencode_alpha_builtin_only_in_alpha_builds() {
        assert!(!opencode_builtin_form(Provider::OpenCodeGo, false));
        assert!(opencode_builtin_form(Provider::OpenCodeGo, true));
        assert!(!opencode_builtin_form(Provider::OpenCode, true));
        assert!(!opencode_builtin_form(Provider::OpenAi, true));
        #[cfg(not(feature = "personal"))]
        assert!(!builtin::present(Provider::OpenCodeGo));
    }

    /// The shown default is the model a press uses (beta 3 retest F1). On a fresh Go setup
    /// the saved model stays empty ("no pick"), Settings names the provider's default, and the
    /// press builds the client through the real `build` (which validates the config) and the
    /// session's request names that default. A provider with no default and nothing listed
    /// still refuses with "Choose a model".
    #[test]
    fn a_fresh_go_setup_presses_on_the_default_settings_shows() {
        use crate::delu_egress::{HoldFlag, build};
        use delu_ai::{AiTask, MockLlm, ModelRef, ReaderSettings};
        use delu_core::Workspace;
        use delu_ports::{FixedClock, MemoryVault, SeqIdGen, VaultPath};
        use delu_reader::{BlockRef, ReaderSession};
        use std::sync::Arc;

        let list = Provider::OpenCodeGo.effective_models(None, "");
        let choice = crate::delu_reader::provider::Choice {
            provider: Provider::OpenCodeGo,
            model: choice_model(Provider::OpenCodeGo, "", &list, false),
            keyed: true,
            chatgpt: false,
            chatgpt_free: false,
            builtin_key: false,
            local_kind: None,
            local_base: None,
        };
        assert_eq!(choice.model, "", "connecting a key writes no pick");
        let built = build(&choice, None, &Secrets::open(), HoldFlag::new());
        assert_eq!(built.refusal, None, "the press is not refused");
        // What Settings shows is the provider's default, and the one `models()` lists first.
        let default = delu_ai::ProviderKind::OpenCodeGo.default_model();
        assert_eq!(default, Provider::OpenCodeGo.models().first().copied());
        // The read's request names it, for Check me and the other tasks alike.
        let vault = MemoryVault::new();
        vault
            .put(
                "n.md",
                "# Title\n\nEveryone always agrees with this claim here.\n",
            )
            .unwrap();
        let ws = futures::executor::block_on(Workspace::open(
            vault,
            FixedClock::new(0),
            SeqIdGen::new("id"),
        ))
        .unwrap();
        let mut session = ReaderSession::new(
            Arc::new(MockLlm::new()),
            ModelRef {
                provider: delu_ai::ProviderKind::OpenCodeGo,
                model: built.model.model.clone(),
            },
            ReaderSettings::default(),
        );
        let path = VaultPath::new("n.md").unwrap();
        session.open_note(&ws, &path).unwrap();
        let run = session
            .check_me(&ws, &path, &[BlockRef::Index(1)], 1_000)
            .unwrap();
        assert_eq!(run.request().model.model, delu_ai::GO_DEFAULT_MODEL);
        assert_eq!(
            session.model_for(AiTask::ArgueBack).0.model,
            delu_ai::GO_DEFAULT_MODEL
        );
        // No default and nothing listed (a local server): still told to choose.
        let local = crate::delu_reader::provider::Choice {
            provider: Provider::Ollama,
            model: String::new(),
            keyed: false,
            chatgpt: false,
            chatgpt_free: false,
            builtin_key: false,
            local_kind: Some(delu_ai::ProviderKind::Ollama),
            local_base: None,
        };
        let refused = build(&local, None, &Secrets::open(), HoldFlag::new());
        assert!(
            refused.refusal.as_deref().is_some_and(names_missing_model),
            "{:?}",
            refused.refusal
        );
    }

    /// H1 (review of b4a05d8e0): on a personal build the alpha form's static line must
    /// name the model the run actually uses. With no pick made (and with a stale saved
    /// pick, which the picker-less form cannot override), `choice_model` hands the
    /// tier layer an empty pick, so the session requests the free default at high on
    /// both tiers. On the author's own key the same empty pick runs the same default,
    /// the one the picker face shows, and an explicit pick still wins.
    #[test]
    fn the_alpha_line_names_the_model_the_run_uses() {
        use delu_ai::{AiTask, MockLlm, ProviderKind, ReaderSettings, Thinking};
        use std::sync::Arc;

        fn run_model(provider: ProviderKind, pick: &str, task: AiTask) -> (String, Thinking) {
            let s = delu_reader::ReaderSession::new(
                Arc::new(MockLlm::new()),
                delu_ai::ModelRef {
                    provider: provider.clone(),
                    model: pick.to_owned(),
                },
                ReaderSettings::default(),
            );
            let (model, thinking) = s.model_for(task);
            (model.model, thinking)
        }

        let go_list: Vec<String> = Provider::OpenCodeGo
            .models()
            .iter()
            .map(|s| s.to_string())
            .collect();
        // The line is the built-in model at high, named as the picker names it.
        assert!(opencode_builtin_form(Provider::OpenCodeGo, true));
        assert_eq!(
            ALPHA_MODEL_LINE,
            format!(
                "{} \u{b7} high",
                Provider::model_label(delu_ai::GO_DEFAULT_MODEL)
            )
        );
        for saved in ["", "deepseek-v4.1-flash"] {
            let pick = choice_model(Provider::OpenCodeGo, saved, &go_list, true);
            assert_eq!(pick, "", "saved={saved:?} is no pick in the alpha form");
            for task in [AiTask::Critique, AiTask::CheckMe, AiTask::ArgueBack] {
                assert_eq!(
                    run_model(ProviderKind::OpenCodeGo, &pick, task),
                    (delu_ai::GO_DEFAULT_MODEL.to_owned(), Thinking::High),
                    "{task:?} on the built-in key runs what the line names"
                );
            }
            // The graph goes through the same tier call with the same pick.
            let tiered = ProviderKind::OpenCodeGo
                .tier_model_for(AiTask::RelationCheck.default_tier(), &pick)
                .unwrap();
            assert_eq!(tiered.model, delu_ai::GO_DEFAULT_MODEL);
        }
        // The author's own key, no pick: the same default, the one the picker face shows.
        let pick = choice_model(Provider::OpenCodeGo, "", &go_list, false);
        assert_eq!(pick, "");
        for task in [AiTask::Critique, AiTask::CheckMe] {
            assert_eq!(
                run_model(ProviderKind::OpenCodeGo, &pick, task),
                (delu_ai::GO_DEFAULT_MODEL.to_owned(), Thinking::High)
            );
        }
        assert_eq!(
            Provider::OpenCodeGo.models()[0],
            delu_ai::GO_DEFAULT_MODEL,
            "the picker face names the same default"
        );
        // An explicit pick still wins, deepseek included.
        let pick = choice_model(Provider::OpenCodeGo, "hy4-flash", &go_list, false);
        assert_eq!(pick, "hy4-flash");
        assert_eq!(
            run_model(ProviderKind::OpenCodeGo, &pick, AiTask::CheckMe),
            ("hy4-flash".to_owned(), Thinking::High)
        );
        let pick = choice_model(Provider::OpenCodeGo, "deepseek-v4.1-flash", &go_list, false);
        assert_eq!(pick, "deepseek-v4.1-flash");
        assert_eq!(
            run_model(ProviderKind::OpenCodeGo, &pick, AiTask::Critique),
            (delu_ai::GO_DEEPSEEK_MODEL.to_owned(), Thinking::Low)
        );
        // Zen with no pick: the tier default, which is also the picker face's first row.
        let zen_list: Vec<String> = Provider::OpenCode
            .models()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let pick = choice_model(Provider::OpenCode, "", &zen_list, false);
        assert_eq!(pick, "");
        assert_eq!(
            run_model(ProviderKind::OpenCode, &pick, AiTask::Critique),
            (delu_ai::OPENCODE_DEFAULT_MODEL.to_owned(), Thinking::High)
        );
        assert_eq!(
            Provider::OpenCode.models()[0],
            delu_ai::OPENCODE_DEFAULT_MODEL
        );
    }

    /// The split's migration: only an alpha-era Zen choice with no saved key of
    /// its own and a built-in Go key present moves; everyone else stays put.
    #[test]
    fn alpha_migration_moves_only_the_keyless_builtin_choice() {
        assert_eq!(
            alpha_go_migration(Provider::OpenCode, false, true),
            Some(Provider::OpenCodeGo)
        );
        assert_eq!(
            alpha_go_migration(Provider::OpenCode, true, true),
            None,
            "a saved Zen key stays on Zen"
        );
        assert_eq!(
            alpha_go_migration(Provider::OpenCode, false, false),
            None,
            "shipped builds have no built-in key to migrate onto"
        );
        assert_eq!(
            alpha_go_migration(Provider::OpenAi, false, true),
            None,
            "other providers never move"
        );
        assert_eq!(
            alpha_go_migration(Provider::OpenCodeGo, false, true),
            None,
            "already on Go"
        );
    }

    /// The two OpenCode rows say which plan each one is, before any key exists.
    #[test]
    fn opencode_tiles_name_their_plans() {
        let (sub, _) = provider_tile_copy(
            Provider::OpenCode,
            &ReaderPrefs::default(),
            LocalProbe::Idle,
            None,
            false,
            false,
            false,
            true,
            "",
            false,
            None,
        );
        assert_eq!(sub, "Your own key, pay as you go");
        let (sub, _) = provider_tile_copy(
            Provider::OpenCodeGo,
            &ReaderPrefs::default(),
            LocalProbe::Idle,
            None,
            false,
            false,
            false,
            true,
            "",
            false,
            None,
        );
        assert_eq!(sub, "Your Go plan");
        assert_eq!(Provider::OpenCode.name(), "OpenCode Zen");
        assert_eq!(Provider::OpenCodeGo.name(), "OpenCode Go");
        assert_eq!(
            Provider::OpenCode.disclosure_name(),
            "OpenCode Zen",
            "the consent sheet names the row the user picked"
        );
    }

    /// The restored Anthropic row's frozen facts: keychain name, host, consent
    /// naming and the justified default model (cheapest, fastest tier).
    #[test]
    fn anthropic_row_facts() {
        assert_eq!(Provider::Anthropic.secret_key(), "reader.anthropic");
        assert_eq!(Provider::Anthropic.host(), "api.anthropic.com");
        assert_eq!(Provider::Anthropic.disclosure_name(), "Anthropic");
        assert_eq!(Provider::Anthropic.models()[0], "claude-haiku-5-5");
        assert_eq!(
            Provider::Anthropic.kind(),
            Some(delu_ai::ProviderKind::Anthropic)
        );
    }

    /// A refused key that looks like another service's key names that service.
    #[test]
    fn wrong_service_detected_by_prefix() {
        assert_eq!(
            wrong_service_for(Provider::Anthropic, "sk-proj-abc"),
            Some(Provider::OpenAi)
        );
        assert_eq!(
            wrong_service_for(Provider::OpenAi, "sk-ant-api03-abc"),
            Some(Provider::Anthropic)
        );
        assert_eq!(
            wrong_service_for(Provider::OpenAi, "sk-or-v1-abc"),
            Some(Provider::OpenRouter)
        );
        assert_eq!(
            wrong_service_for(Provider::Anthropic, "sk-ant-api03-abc"),
            None
        );
        assert_eq!(wrong_service_for(Provider::OpenAi, "sk-proj-abc"), None);
        assert_eq!(wrong_service_for(Provider::OpenCode, "oc_sk_abc"), None);
        for google in ["AIzaSyabc", "AQ.abc"] {
            assert_eq!(
                wrong_service_for(Provider::OpenRouter, google),
                Some(Provider::Google)
            );
            assert_eq!(wrong_service_for(Provider::Google, google), None);
        }
        assert_eq!(
            wrong_service_for(Provider::Google, "sk-or-v1-abc"),
            Some(Provider::OpenRouter)
        );
        assert_eq!(
            wrong_service_for(Provider::OpenRouter, "sk-ant-api03-abc"),
            Some(Provider::Anthropic)
        );
    }

    /// Google reports no cost, so only priced text models are offered; a saved pick
    /// stays. The default is priced.
    #[test]
    fn google_offers_only_priced_text_models() {
        let live: Vec<String> = [
            "gemini-3.8-flash",
            "gemini-unpriced-9",
            "gemini-3.8-flash-tts",
        ]
        .map(str::to_owned)
        .to_vec();
        let list = Provider::Google.effective_models(Some(&live), "gemini-saved-old");
        assert_eq!(list[0], "gemini-3.5-flash-lite");
        assert!(list.iter().any(|m| m == "gemini-3.8-flash"));
        assert!(list.iter().any(|m| m == "gemini-saved-old"));
        assert!(!list.iter().any(|m| m == "gemini-unpriced-9"));
        assert!(
            !list
                .iter()
                .any(|m| m.contains("-tts") || m.contains("-image"))
        );
        let prices = delu_ai::PriceTable::bundled();
        for m in Provider::Google.models() {
            assert!(prices.price_for(m).is_some(), "{m}");
        }
    }

    /// Free OpenRouter models come right after the recommended ones and say what
    /// their makers may do with the text.
    #[test]
    fn openrouter_free_models_come_next_and_say_so() {
        let list: Vec<String> = [
            "zeta/big",
            "openai/gpt-6.1-terra",
            "zz/small:free",
            "aa/mid",
        ]
        .map(str::to_owned)
        .to_vec();
        let order = Workspace::menu_model_order(Provider::OpenRouter, &list);
        assert_eq!(
            order,
            [
                "openai/gpt-6.1-terra",
                "zz/small:free",
                "aa/mid",
                "zeta/big"
            ]
        );
        assert!(
            Provider::OpenRouter
                .model_note("zz/small:free")
                .is_some_and(|n| n.contains("keep or train"))
        );
        assert!(Provider::OpenRouter.sheet_note().is_some());
        assert_eq!(key_hint_for("AQ.abcdefghijklmnop"), "AQ.\u{2026}mnop");
    }

    /// Spec §9.10: the section reads "Delu AI" at its one rename point.
    #[test]
    fn rename_reads_delu_ai_everywhere() {
        assert_eq!(crate::settings::Page::Reader.title_en(), "Delu AI");
        assert_eq!(
            crate::settings::Page::Reader.intro_en(),
            "Delupad asks questions about your writing. It never writes for you."
        );
    }

    /// Settings never holds a model on this computer, and switching to a cloud provider
    /// afterwards still asks: consent was never given for sends to the internet.
    #[test]
    fn starting_local_then_cloud_still_asks_consent() {
        let local = ReaderPrefs {
            provider: Provider::OnThisComputer,
            local_kind: LocalKind::Ollama,
            ..ReaderPrefs::default()
        };
        assert!(!local.is_confirmed(), "no sheet was ever answered");
        assert!(
            settings_consent_held(&local),
            "a model on this computer waits for the yes too"
        );
        let mut cloud = ReaderPrefs {
            provider: Provider::OpenAi,
            ..ReaderPrefs::default()
        };
        cloud.set_key_hint(Provider::OpenAi, Some(key_hint_for("sk-test")));
        assert!(
            settings_consent_held(&cloud),
            "the first cloud key is held for consent"
        );
        cloud.confirm();
        assert!(!settings_consent_held(&cloud));
    }

    /// The old Ollama and LM Studio rows fold into On this computer at load, model kept.
    #[test]
    fn old_local_rows_migrate_to_on_this_computer_keeping_the_model() {
        let mut p: ReaderPrefs =
            serde_json::from_str(r#"{"provider":"ollama","model":"qwen2.5:7b"}"#).unwrap();
        assert!(p.migrate_local_server());
        assert_eq!(p.provider, Provider::OnThisComputer);
        assert_eq!(p.local_kind, LocalKind::Ollama);
        assert_eq!(p.model, "qwen2.5:7b", "the saved model survives");
        assert!(!p.migrate_local_server(), "once only");

        let mut p: ReaderPrefs =
            serde_json::from_str(r#"{"provider":"lm_studio","model":"local-model"}"#).unwrap();
        assert!(p.migrate_local_server());
        assert_eq!(p.provider, Provider::OnThisComputer);
        assert_eq!(p.local_kind, LocalKind::LmStudio);
        assert_eq!(p.model, "local-model");

        let mut p = ReaderPrefs::default();
        assert!(!p.migrate_local_server(), "nothing to move");

        // A leftover address: the old row's model is not asked for at that address.
        let old = r#"{"provider":"ollama","local_address":"http://127.0.0.1:8080/v1"}"#;
        let mut p: ReaderPrefs = serde_json::from_str(old).unwrap();
        assert!(p.migrate_local_server());
        assert_eq!(p.local_address, "");
    }

    #[test]
    fn custom_local_addresses_normalize_to_the_v1_root() {
        assert_eq!(
            normalize_local_address("127.0.0.1:8080"),
            Some("http://127.0.0.1:8080/v1".into())
        );
        assert_eq!(
            normalize_local_address("http://127.0.0.1:8080/v1/"),
            Some("http://127.0.0.1:8080/v1".into())
        );
        assert_eq!(
            normalize_local_address(" localhost:11434 "),
            Some("http://localhost:11434/v1".into())
        );
        assert_eq!(normalize_local_address("  "), None);
        assert_eq!(normalize_local_address(""), None);
    }

    /// Spec §9.11: consent still holds each shown provider ready to send.
    #[test]
    fn consent_still_holds_every_shown_key_provider() {
        for p in [
            Provider::OpenAi,
            Provider::Anthropic,
            Provider::OpenCode,
            Provider::OpenCodeGo,
        ] {
            let mut prefs = ReaderPrefs {
                provider: p,
                ..ReaderPrefs::default()
            };
            assert!(!settings_consent_held(&prefs), "{p:?} no key yet");
            prefs.set_key_hint(p, Some(key_hint_for("sk-test")));
            assert!(settings_consent_held(&prefs), "{p:?} held");
            prefs.confirm();
            assert!(!settings_consent_held(&prefs), "{p:?} confirmed");
        }
        let mut prefs = ReaderPrefs {
            provider: Provider::ChatGpt,
            ..ReaderPrefs::default()
        };
        assert!(!settings_consent_held(&prefs), "signed out: not ready");
        prefs.chatgpt_signin = Some(ChatGptSignIn {
            account: "someone".to_owned(),
            free: false,
        });
        assert!(settings_consent_held(&prefs), "ChatGPT held");
    }

    /// An unavailable saved provider (the local row on web or Android, synced
    /// there in a shared library) counts as not connected: no detail, no probe,
    /// no request. The dev-proxy rule keeps its place beside it.
    #[test]
    fn an_unavailable_saved_provider_counts_as_not_connected() {
        assert_eq!(
            effective_from(Provider::OnThisComputer, false, true),
            Provider::NotConnected
        );
        assert_eq!(
            effective_from(Provider::OnThisComputer, true, true),
            Provider::OnThisComputer
        );
        assert_eq!(
            effective_from(Provider::Anthropic, true, true),
            Provider::Anthropic
        );
    }

    #[cfg(feature = "dev-proxy")]
    #[test]
    fn the_dev_proxy_rule_stands_beside_it() {
        assert_eq!(
            effective_from(Provider::ProxyOpenCodeGo, true, false),
            Provider::NotConnected
        );
        assert_eq!(
            effective_from(Provider::ProxyOpenCodeGo, true, true),
            Provider::ProxyOpenCodeGo
        );
    }

    /// Fresh prefs (the default kind is Custom with no address typed) are not
    /// a refusal: the automatic search owns first open, and only a saved
    /// address that fails the check is refused.
    #[test]
    fn an_empty_saved_address_is_not_a_refusal() {
        let mut prefs = ReaderPrefs::default();
        prefs.provider = Provider::OnThisComputer;
        assert_eq!(prefs.local_kind, LocalKind::Custom);
        assert!(prefs.local_address.trim().is_empty());
        assert!(!Provider::OnThisComputer.saved_custom_refused(&prefs));
        prefs.local_address = "  ".into();
        assert!(!Provider::OnThisComputer.saved_custom_refused(&prefs));
        prefs.local_address = "http://192.168.1.20:1234/v1".into();
        assert!(Provider::OnThisComputer.saved_custom_refused(&prefs));
    }

    #[test]
    fn a_typed_address_in_use_is_never_overwritten() {
        let mut prefs = ReaderPrefs::default();
        prefs.provider = Provider::OnThisComputer;
        assert!(
            !Provider::custom_address_in_use(&prefs),
            "empty: not in use"
        );
        prefs.local_kind = LocalKind::Custom;
        prefs.local_address = "http://127.0.0.1:11999/v1".into();
        assert!(Provider::custom_address_in_use(&prefs));
        prefs.local_address = "http://192.168.1.20:1234/v1".into();
        assert!(
            !Provider::custom_address_in_use(&prefs),
            "refused: not in use"
        );
        prefs.local_kind = LocalKind::Ollama;
        prefs.local_address = String::new();
        assert!(!Provider::custom_address_in_use(&prefs));
    }

    /// A saved custom address is re-checked at use: a LAN address in synced
    /// prefs is refused before anything (key included) is sent to it, while a
    /// loopback literal passes.
    #[test]
    fn a_saved_custom_address_is_rechecked_at_use() {
        let mut prefs = ReaderPrefs::default();
        prefs.provider = Provider::OnThisComputer;
        prefs.local_kind = LocalKind::Custom;
        prefs.local_address = "http://192.168.1.20:1234/v1".into();
        assert!(Provider::OnThisComputer.kind_in(&prefs).is_none());
        assert!(Provider::OnThisComputer.kind_in_checked(&prefs).is_none());
        assert!(Provider::OnThisComputer.saved_custom_refused(&prefs));
        prefs.local_address = "http://127.0.0.1:8080/v1".into();
        assert!(Provider::OnThisComputer.kind_in_checked(&prefs).is_some());
        assert!(!Provider::OnThisComputer.saved_custom_refused(&prefs));
        prefs.local_address = "https://192.168.1.20:1234/v1".into();
        assert!(Provider::OnThisComputer.kind_in_checked(&prefs).is_none());
    }

    /// The shared local failure lines, pinned: one sentence per failure per
    /// surface, by app name; a cloud provider keeps its own line.
    #[test]
    fn the_shared_failure_lines_are_pinned() {
        use crate::delu_reader::bridge::BridgeError;
        assert_eq!(
            local_failure_line_for(LocalKind::Ollama, false),
            "Ollama isn't answering. Open it, then try again."
        );
        assert_eq!(
            local_failure_line_for(LocalKind::LmStudio, false),
            "LM Studio isn't answering. Open it, then try again."
        );
        assert_eq!(
            local_failure_line_for(LocalKind::Custom, false),
            "That app isn't answering. Open it, then try again."
        );
        assert_eq!(
            local_failure_line_for(LocalKind::Ollama, true),
            "This model took too long. Try a smaller one."
        );
        let mut prefs = ReaderPrefs::default();
        assert!(
            local_failure_line(&prefs, false).is_none(),
            "cloud: no override"
        );
        prefs.provider = Provider::OnThisComputer;
        prefs.local_kind = LocalKind::LmStudio;
        assert_eq!(
            local_failure_line(&prefs, false).as_deref(),
            Some("LM Studio isn't answering. Open it, then try again.")
        );
        let net = |msg: &str| {
            BridgeError::Reader(delu_reader::ReaderError::Llm(delu_ai::LlmError::Network(
                msg.into(),
            )))
        };
        assert_eq!(
            bridge_failure_line(&prefs, &net("connection refused")),
            "LM Studio isn't answering. Open it, then try again."
        );
        assert_eq!(
            bridge_failure_line(&prefs, &net("request timed out")),
            "This model took too long. Try a smaller one."
        );
        let cloud = ReaderPrefs::default();
        assert_eq!(
            bridge_failure_line(&cloud, &net("connection refused")),
            net("connection refused").friendly(),
            "a cloud failure keeps its own line"
        );
        // An unreadable answer is its own named result, never "nothing new".
        assert_eq!(
            unreadable_line(true),
            "Delu couldn't read this model's answer. Try a larger model."
        );
        assert_eq!(unreadable_line(false), "Delu couldn't read the answer.");
        let resp = BridgeError::Reader(delu_reader::ReaderError::Response(
            delu_ai::ProcessError::InvalidJson("x".into()),
        ));
        assert_eq!(
            bridge_failure_line(&cloud, &resp),
            "Delu couldn't read the answer."
        );
        let unreadable = delu_reader::PlainFailure {
            line: "the model's answer didn't come through".into(),
            action: delu_reader::FailureAction::TryAgain,
            reset_ms: None,
        };
        assert_eq!(
            local_panel_line(&prefs, &unreadable),
            "Delu couldn't read this model's answer. Try a larger model."
        );
        assert_eq!(
            local_panel_line(&cloud, &unreadable),
            "Delu couldn't read the answer."
        );
        for (line, want) in [
            (
                "couldn't reach the model",
                "LM Studio isn't answering. Open it, then try again.",
            ),
            (
                "took too long",
                "This model took too long. Try a smaller one.",
            ),
        ] {
            let failure = delu_reader::PlainFailure {
                line: line.into(),
                action: delu_reader::FailureAction::TryAgain,
                reset_ms: None,
            };
            assert_eq!(local_panel_line(&prefs, &failure), want, "{line}");
            assert_eq!(
                local_panel_line(&cloud, &failure),
                failure.display_line(),
                "cloud: the panel keeps the plain line ({line})"
            );
        }
    }

    /// A local server's own states (loading, not running, model gone) are worded in one
    /// place, `delu_reader::state::say`, on every surface that says them.
    #[test]
    fn a_local_servers_states_speak_from_the_one_place() {
        use crate::delu_reader::state::{Progress, Stopped};
        let local = ReaderPrefs {
            provider: Provider::OnThisComputer,
            local_kind: LocalKind::Ollama,
            ..ReaderPrefs::default()
        };
        let cloud = ReaderPrefs::default();
        let gone = delu_ai::LlmError::ModelGone {
            model: "qwen3:4b".into(),
            provider: "Ollama".into(),
        };
        let loading = delu_ai::LlmError::ModelLoading;
        let down = delu_ai::LlmError::Network("connection refused".into());

        // Loading the model: the line while it loads, and when the read gave up on it.
        let mut p = Progress::new(0);
        p.loading = true;
        p.refresh(0);
        assert_eq!(p.shown, say::LOADING);
        assert_eq!(llm_failure_line(&local, &loading), say::STILL_LOADING);
        assert_eq!(
            delu_reader::friendly_llm(&loading),
            say::STILL_LOADING,
            "the reader crate's line is the same words"
        );
        let panel = |e: &delu_ai::LlmError| delu_reader::plain_llm_failure(e, 0, 0);
        assert_eq!(
            local_panel_line(&local, &panel(&loading)),
            say::STILL_LOADING
        );

        // Not running.
        let not_running = say::not_running("Ollama");
        assert_eq!(llm_failure_line(&local, &down), not_running);
        assert_eq!(local_panel_line(&local, &panel(&down)), not_running);
        assert_eq!(
            local_status_line(None, LocalProbe::NotFound, &local, false).0,
            say::open_app("Ollama")
        );

        // The Settings status line's two states, as main words them.
        assert_eq!(say::closed("Ollama"), "Ollama isn't running. Open it.");
        assert_eq!(
            say::not_listed("qwen3:4b", "Ollama"),
            "qwen3:4b is no longer in Ollama. Choose another model."
        );

        // Model gone: the pick, the failed call, the panel and the stop it leaves.
        let chosen = say::model_gone_here_choose("qwen3:4b");
        assert_eq!(
            missing_saved_model("qwen3:4b", Some(&[])),
            Some(chosen.clone())
        );
        assert_eq!(llm_failure_line(&local, &gone), chosen);
        assert_eq!(local_panel_line(&local, &panel(&gone)), chosen);
        let stop = |provider| {
            let stop = delu_ai::Stop::new(
                provider,
                "qwen3:4b".into(),
                String::new(),
                delu_ai::StopReason::ModelGone,
                delu_reader::MODEL_GONE_MS,
                0,
            );
            Stopped::from_stop(&stop, 1, 0).expect("a known reason")
        };
        let here = stop(delu_ai::ProviderKind::Ollama);
        assert_eq!(here.line, say::model_gone_here("qwen3:4b"));
        assert!(here.gone && here.until_ms > 1, "it ends by itself");
        let custom = stop(delu_ai::ProviderKind::OpenAiCompatible {
            base_url: "http://127.0.0.1:9931/v1".into(),
        });
        assert_eq!(
            custom.provider, "",
            "an unnamed app is not \"the provider\""
        );

        // A cloud provider keeps its own lines.
        assert_eq!(
            llm_failure_line(&cloud, &gone),
            delu_reader::friendly_llm(&gone)
        );
        assert_eq!(
            llm_failure_line(&cloud, &down),
            delu_reader::friendly_llm(&down)
        );
        assert_eq!(
            local_panel_line(&cloud, &panel(&gone)),
            panel(&gone).display_line()
        );
        assert_eq!(
            stop(delu_ai::ProviderKind::Anthropic).line,
            "qwen3:4b is no longer offered by Anthropic."
        );
    }

    /// Every local detail state, pinned word for word.
    #[test]
    fn each_local_state_says_it_once() {
        let info = |id: &str| delu_llm::LocalModelInfo {
            id: id.into(),
            size_bytes: None,
            context_length: None,
            chat: None,
        };
        let found = |kind, models: Vec<&str>| delu_llm::DiscoveredLocalServer {
            kind,
            root: "http://127.0.0.1:11434".into(),
            models: models.into_iter().map(info).collect(),
            online: Vec::new(),
        };
        let mut prefs = ReaderPrefs::default();
        prefs.provider = Provider::OnThisComputer;
        prefs.local_kind = LocalKind::Ollama;
        let three = found(delu_llm::LocalServerKind::Ollama, vec!["a", "b", "c"]);
        assert_eq!(
            local_status_line(Some(&three), LocalProbe::Idle, &prefs, false),
            ("Ollama \u{b7} 3 models".into(), true)
        );
        let none = found(delu_llm::LocalServerKind::Ollama, vec![]);
        assert_eq!(
            local_status_line(Some(&none), LocalProbe::Idle, &prefs, false),
            (
                "Ollama has no model that can chat yet. Add one in Ollama.".into(),
                false
            )
        );
        // A server with only online models says why none is offered.
        let online = delu_llm::DiscoveredLocalServer {
            kind: delu_llm::LocalServerKind::Ollama,
            root: delu_llm::OLLAMA_ROOT.into(),
            models: Vec::new(),
            online: vec!["gpt-oss:120b-cloud".into()],
        };
        assert_eq!(
            local_status_line(Some(&online), LocalProbe::Found, &prefs, false),
            (
                "Ollama\u{2019}s chat models run online. Add one that runs on this computer."
                    .into(),
                false
            )
        );
        assert_eq!(
            local_status_line(None, LocalProbe::Probing, &prefs, false),
            ("Looking for Ollama or LM Studio\u{2026}".into(), false)
        );
        // Idle is not looking: nothing searched yet reads as not found (with
        // Try again), never as a search that never ends. The chosen app is named.
        assert_eq!(
            local_status_line(None, LocalProbe::Idle, &prefs, false),
            ("Open Ollama.".into(), false)
        );
        let mut fresh = ReaderPrefs::default();
        assert_eq!(
            local_status_line(None, LocalProbe::NotFound, &fresh, false),
            (
                "Open your local model app, such as Ollama or LM Studio.".into(),
                false
            )
        );
        fresh.local_address = "http://127.0.0.1:9931/v1".into();
        fresh.local_app = Some(LocalApp::LlamaCpp);
        assert_eq!(
            local_status_line(None, LocalProbe::NotFound, &fresh, false),
            ("Open llama.cpp.".into(), false)
        );
        prefs.local_kind = LocalKind::LmStudio;
        assert_eq!(
            local_status_line(None, LocalProbe::NotFound, &prefs, false),
            ("Open LM Studio and turn on its local server.".into(), false)
        );
        assert_eq!(
            local_status_line(Some(&three), LocalProbe::Idle, &prefs, true),
            (
                "That address is on another computer. Delupad only connects to AI on this one."
                    .into(),
                false
            )
        );
        let custom = delu_llm::DiscoveredLocalServer {
            kind: delu_llm::LocalServerKind::Custom,
            root: "http://127.0.0.1:8080/v1".into(),
            models: vec![info("m")],
            online: Vec::new(),
        };
        assert_eq!(
            local_status_line(Some(&custom), LocalProbe::Idle, &prefs, false),
            (
                "Another app \u{b7} 127.0.0.1:8080/v1 \u{b7} 1 model".into(),
                true
            )
        );
    }

    #[test]
    fn a_well_known_root_names_its_app() {
        assert_eq!(
            known_kind_for_root("http://127.0.0.1:11434"),
            Some(LocalKind::Ollama)
        );
        assert_eq!(
            known_kind_for_root("http://127.0.0.1:11434/v1"),
            Some(LocalKind::Ollama)
        );
        assert_eq!(
            known_kind_for_root("http://127.0.0.1:1234/v1"),
            Some(LocalKind::LmStudio)
        );
        assert_eq!(known_kind_for_root("http://127.0.0.1:8080/v1"), None);
    }

    #[test]
    fn only_the_exact_switch_value_forces_memory() {
        assert!(env_forces_memory(Some("1")));
        assert!(!env_forces_memory(Some("0")));
        assert!(!env_forces_memory(Some("true")));
        assert!(!env_forces_memory(Some("")));
        assert!(!env_forces_memory(None));
    }

    /// A release-profile run under the harness switch keeps secrets in memory and never
    /// constructs the native store, whatever the profile gate says. Serialized on a lock:
    /// the switch is process-global environment.
    #[allow(
        unsafe_code,
        reason = "the test sets the process-global forced-memory switch under a lock, then restores it"
    )]
    #[test]
    fn forced_memory_opens_no_keychain_store() {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _hold = LOCK.lock().unwrap();
        let previous = std::env::var(IN_MEMORY_SECRETS_ENV).ok();
        // SAFETY: serialized by LOCK against the only other writer of this variable (this
        // test); readers only observe the value.
        unsafe { std::env::set_var(IN_MEMORY_SECRETS_ENV, "1") };
        let opened = Secrets::open();
        let forced = secrets_forced_memory();
        match previous {
            Some(v) => unsafe { std::env::set_var(IN_MEMORY_SECRETS_ENV, v) },
            None => unsafe { std::env::remove_var(IN_MEMORY_SECRETS_ENV) },
        }
        assert!(forced, "the switch must read back as forced");
        assert!(
            opened.is_session_only(),
            "a forced run must open the in-memory store in every profile"
        );
    }
}
