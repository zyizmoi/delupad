//! The one egress for every remote send.
//!
//! `Egress` owns the raw LLM client and the raw HTTP client in private fields and checks its gate
//! before either can write to a socket. Draft-bearing sends use the consent hold; the ChatGPT
//! sign-in, the pinned model download and the fixed-text web probe use an explicit no-user-content
//! gate, because they carry no draft and must work before a note exists. The reader, the relation
//! checks, the voice router and the Jev decision gate all send through it; a path that forgets the
//! UI gate still cannot send. This module is the only one in `apps/delu-pad/src` allowed to
//! construct a raw client (see the source scan in the tests).
//!
//! Nothing here is new network surface: the hosts and switches are the ones in
//! `docs/architecture/network.md`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use delu_ai::{
    CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, ModelRef,
    ProviderConfig, ProviderKind,
};
use delu_ports::{HttpClient, HttpRequest, HttpResponse, PortError, PortFuture};
#[cfg(any(
    feature = "dev-proxy",
    all(target_family = "wasm", feature = "debug-api")
))]
use delu_ports::{MemorySecretStore, SecretStore};
use delu_reader::SharedLlm;

use crate::delu_reader::provider::{Bearer, Choice, KeySource, Target, target};
#[cfg(test)]
use crate::delu_settings::Provider;
use crate::delu_settings::Secrets;

/// Where a ChatGPT sign-in or token refresh sends. Native only.
#[cfg(not(target_family = "wasm"))]
pub(crate) type HttpArc = Arc<dyn HttpClient + Send + Sync>;
/// Where a ChatGPT sign-in or token refresh sends (never on the web).
#[cfg(target_family = "wasm")]
pub(crate) type HttpArc = Arc<dyn HttpClient>;

/// The HTTP client of a provider egress: built on the first send, so a session with no live
/// client never builds reqwest (which needs a crypto provider in tests).
#[derive(Default)]
struct LazyFetch(std::sync::OnceLock<delu_llm::FetchHttp>);

impl LazyFetch {
    fn client(&self) -> &delu_llm::FetchHttp {
        self.0.get_or_init(|| {
            // Tests talk to loopback only: no proxy from the environment may carry it off.
            #[cfg(test)]
            return delu_llm::FetchHttp::no_proxy();
            #[cfg(not(test))]
            delu_llm::FetchHttp::new()
        })
    }
}

impl HttpClient for LazyFetch {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        self.client().send(request)
    }
    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: delu_ports::ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        self.client().send_with_progress(request, progress)
    }
}

fn lazy_http() -> HttpArc {
    transport(Arc::new(LazyFetch::default()))
}

/// Every transport of this module is built through here. A normal build gets `inner` back as it
/// is; under `cfg(test)` it can reach this computer and nothing else.
fn transport(inner: HttpArc) -> HttpArc {
    #[cfg(test)]
    let inner: HttpArc = Arc::new(LoopbackOnly(inner));
    inner
}

/// THE test rule, for every transport of this app: the host of `url` (never a substring of it) is
/// this computer.
#[cfg(test)]
pub(crate) fn test_may_reach(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    // A backslash ends the authority too, as in the URL standard.
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host_port.strip_prefix('[') {
        Some(v6) => v6.split_once(']').map_or("", |(h, _)| h),
        None => host_port.split_once(':').map_or(host_port, |(h, _)| h),
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The same rule for a git remote, which may also be a folder here (git reads `host:path` as
/// SSH, so a colon before the first slash is a network address unless it is a drive letter).
#[cfg(test)]
pub(crate) fn test_may_reach_remote(remote: &str) -> bool {
    match remote.split_once("://") {
        Some((scheme, _)) => scheme.eq_ignore_ascii_case("file") || test_may_reach(remote),
        None => !remote
            .split_once(':')
            .is_some_and(|(before, _)| !before.contains(['/', '\\']) && before.len() > 1),
    }
}

#[cfg(test)]
struct LoopbackOnly(HttpArc);

#[cfg(test)]
impl LoopbackOnly {
    fn refused<'a>() -> PortFuture<'a, Result<HttpResponse, PortError>> {
        Box::pin(futures::future::ready(Err(PortError::Io(
            "no network in tests: loopback only".into(),
        ))))
    }
}

#[cfg(test)]
impl HttpClient for LoopbackOnly {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        if test_may_reach(&request.url) {
            self.0.send(request)
        } else {
            Self::refused()
        }
    }
    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: delu_ports::ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        if test_may_reach(&request.url) {
            self.0.send_with_progress(request, progress)
        } else {
            Self::refused()
        }
    }
}

/// Why a built client cannot read: nothing is connected yet. Named once here so the refusal
/// line, the toast and the tests agree.
pub(crate) const CONNECT_AI: &str = "Delu needs an AI.";

/// The client behind a refusal: it answers nothing. With no provider connected Delu makes no
/// reads; a call that reaches this client anyway (a race the refusal normally prevents) fails
/// instead of inventing an answer. App builds never construct a stand-in client.
#[derive(Debug, Default)]
struct NoProvider;

impl LlmClient for NoProvider {
    fn complete(
        &self,
        _req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        Box::pin(futures::future::ready(Err(LlmError::Unsupported(
            CONNECT_AI.to_owned(),
        ))))
    }
}

/// The raw HTTP transport for Delu Sync (`delu_sync::dsync`): the one place
/// outside this module allowed a transport handle, because Delu Sync has its
/// own consent sheet and sends only encrypted envelopes after the person
/// turns it on — the AI draft gate does not apply to it.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn sync_http(address_is_new: fn() -> bool) -> HttpArc {
    waits_for_the_address(lazy_http(), address_is_new)
}

/// `inner`, for a sync server whose address may still be starting. Cloudflare answers a new
/// `workers.dev` address with its own "error code: 1042" page, on and off, for about half a
/// minute after it first answered well. Nothing reached the server then, so the same request
/// goes again after a growing pause, about a minute in all. A server that is gone answers the
/// same page, so the requests are few. Any other answer, our server's own 404 too, is passed on.
/// It waits only while `address_is_new` says so: a server that has worked and is gone now is
/// said to be gone after one request.
/// Not on the web: the browser keeps a page without CORS headers from the app.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn waits_for_the_address(inner: HttpArc, address_is_new: fn() -> bool) -> HttpArc {
    Arc::new(WaitsForTheAddress(inner, address_is_new))
}

#[cfg(not(target_family = "wasm"))]
struct WaitsForTheAddress(HttpArc, fn() -> bool);

/// The pauses before a new sync server is asked again, in seconds. A request the address does
/// not serve yet waits them here (milliseconds in tests); "Turn on sync" waits them for the
/// first library of a server Delupad made.
pub(crate) const ADDRESS_PAUSES: [u64; 6] = [2, 3, 5, 10, 20, 20];

#[cfg(not(target_family = "wasm"))]
async fn address_pause(length: u64) {
    delu_llm::pause(if cfg!(test) {
        std::time::Duration::from_millis(length)
    } else {
        std::time::Duration::from_secs(length)
    })
    .await;
}

#[cfg(not(target_family = "wasm"))]
fn not_served_yet(response: &HttpResponse) -> bool {
    response.status == 404 && response.body.trim_ascii() == b"error code: 1042"
}

#[cfg(not(target_family = "wasm"))]
impl HttpClient for WaitsForTheAddress {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            if !(self.1)() {
                return self.0.send(request).await;
            }
            for pause in ADDRESS_PAUSES {
                let response = self.0.send(request.clone()).await?;
                if !not_served_yet(&response) {
                    return Ok(response);
                }
                address_pause(pause).await;
            }
            self.0.send(request).await
        })
    }
    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: delu_ports::ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            if !(self.1)() {
                return self.0.send_with_progress(request, progress).await;
            }
            for pause in ADDRESS_PAUSES {
                let response = self
                    .0
                    .send_with_progress(request.clone(), progress.clone())
                    .await?;
                if !not_served_yet(&response) {
                    return Ok(response);
                }
                address_pause(pause).await;
            }
            self.0.send_with_progress(request, progress).await
        })
    }
}

/// The web build's Delu Sync transport, behind the `Send + Sync` bound the
/// shared client ports carry: a fieldless unit (stateless in the browser,
/// where each send is a page `fetch`) in front of the same transport.
#[cfg(target_family = "wasm")]
struct FreshFetch;

#[cfg(target_family = "wasm")]
impl HttpClient for FreshFetch {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            let http = delu_llm::FetchHttp::new();
            http.send(request).await
        })
    }
}

#[cfg(target_family = "wasm")]
pub(crate) fn sync_http_web() -> Arc<dyn HttpClient + Send + Sync> {
    Arc::new(FreshFetch)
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

/// What an egress carries. Draft content is held until the person confirms where it goes; OAuth,
/// the model download and the fixed-text debug probe carry no draft and are always allowed through
/// the same transport.
#[derive(Clone)]
enum Gate {
    /// A draft-bearing send, held by the consent sheet.
    Consent(HoldFlag),
    /// A protocol or asset request with no user content; gating it on the draft consent would stop
    /// sign-in and the model download before they can work.
    #[cfg(any(not(target_family = "wasm"), feature = "debug-api"))]
    NoUserContent,
}

impl Gate {
    fn held(&self) -> bool {
        match self {
            Self::Consent(hold) => hold.held(),
            #[cfg(any(not(target_family = "wasm"), feature = "debug-api"))]
            Self::NoUserContent => false,
        }
    }
}

/// One remote send, gated. The inner clients are private: every completion and every HTTP send
/// passes its gate first.
pub(crate) struct Egress {
    gate: Gate,
    llm: Shared,
    http: HttpArc,
}

impl Egress {
    fn new(hold: HoldFlag, llm: Shared, http: HttpArc) -> Self {
        Self {
            gate: Gate::Consent(hold),
            llm,
            http,
        }
    }

    /// An egress for a request that carries no user content, with the same private transport as
    /// every other send.
    #[cfg(any(not(target_family = "wasm"), feature = "debug-api"))]
    fn no_user_content(llm: Shared, http: HttpArc) -> Self {
        Self {
            gate: Gate::NoUserContent,
            llm,
            http,
        }
    }

    /// The HTTP-only egress used by sign-in and the model download; its LLM half is never called.
    #[cfg(not(target_family = "wasm"))]
    fn http_only(http: HttpArc) -> Self {
        Self::no_user_content(SharedLlm::new(NoProvider), http)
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
        Self::new(hold, SharedLlm::new(NoProvider), Arc::new(http))
    }

    /// The gate of a test client, to flip it when the sheet is confirmed.
    #[cfg(test)]
    pub(crate) fn test_hold(&self) -> HoldFlag {
        match &self.gate {
            Gate::Consent(hold) => hold.clone(),
            #[cfg(any(not(target_family = "wasm"), feature = "debug-api"))]
            Gate::NoUserContent => HoldFlag::new(),
        }
    }
}

impl LlmClient for Egress {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        if self.gate.held() {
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
        if self.gate.held() {
            return Box::pin(futures::future::ready(Err(LlmError::Unsupported(
                "Delu is waiting for you to confirm where your draft goes".to_owned(),
            ))));
        }
        self.llm.complete_stream(req, sink)
    }
}

impl HttpClient for Egress {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        if self.gate.held() {
            return Box::pin(futures::future::ready(Err(PortError::Unsupported(
                "Delu is waiting for you to confirm where your draft goes".to_owned(),
            ))));
        }
        self.http.send(request)
    }
    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: delu_ports::ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        if self.gate.held() {
            return Box::pin(futures::future::ready(Err(PortError::Unsupported(
                "Delu is waiting for you to confirm where your draft goes".to_owned(),
            ))));
        }
        self.http.send_with_progress(request, progress)
    }
}

/// A built client and the flag the UI flips.
pub(crate) struct Built {
    pub(crate) client: SharedClient,
    pub(crate) model: ModelRef,
    /// True only for a test double injected under `cfg(test)` (the UI pretends a little latency
    /// and counts no spend). Every app build leaves this false: the client is a real provider
    /// or [`NoProvider`].
    pub(crate) test_double: bool,
    /// Why this choice cannot run (no key, ...). Check me shows it; automatic runs stay calm.
    pub(crate) refusal: Option<String>,
    /// The consent gate every call of this client passes through.
    pub(crate) hold: HoldFlag,
}

/// Builds the egress for `c`. `bearer` serves the ChatGPT provider; `secrets` is the store a
/// request reads its key from when it goes out (building reads nothing).
pub(crate) fn build(
    c: &Choice,
    bearer: Option<&Bearer>,
    secrets: &Secrets,
    hold: HoldFlag,
) -> Built {
    // A choice with no live client never falls back to a stand-in: the client refuses every
    // completion and `refusal` carries the connect-or-fix reason the UI shows.
    let unavailable = |refusal: Option<String>| Built {
        client: SharedLlm::new(Egress::new(
            hold.clone(),
            SharedLlm::new(NoProvider),
            lazy_http(),
        )),
        model: ModelRef {
            provider: c.provider.kind().unwrap_or(ProviderKind::Anthropic),
            model: c.model.clone(),
        },
        test_double: false,
        refusal,
        hold: hold.clone(),
    };
    match target(c) {
        Ok(None) => unavailable(Some(CONNECT_AI.to_owned())),
        Err(e) => unavailable(Some(e)),
        Ok(Some(t)) => {
            let model = ModelRef {
                provider: t.kind.clone(),
                model: c.model.clone(),
            };
            let keys = KeySource::for_choice(secrets, c);
            let client = new_client(&t, &model.model, bearer, keys);
            // Tests never leave this machine: a client aimed anywhere else fails unsent.
            #[cfg(test)]
            let client = client.map(|client| match t.auth.base_url.as_deref() {
                Some(url) if test_may_reach(url) => client,
                _ => SharedLlm::new(OfflineInTests),
            });
            match client {
                Ok(client) => Built {
                    client: SharedLlm::new(Egress::new(
                        hold.clone(),
                        reachable(&model, client),
                        lazy_http(),
                    )),
                    model,
                    test_double: false,
                    refusal: None,
                    hold,
                },
                Err(e) => unavailable(Some(e)),
            }
        }
    }
}

/// The client a built egress calls. In tests a server on this computer is never reached: the
/// port could be a real app's, so without a mock of its own the test gets [`NoProvider`].
fn reachable(model: &ModelRef, client: Shared) -> Shared {
    #[cfg(test)]
    if model.provider.is_local() {
        return SharedLlm::new(NoProvider);
    }
    #[cfg(not(test))]
    let _ = model;
    client
}

/// What a test's provider client really is unless it points at a loopback fake.
#[cfg(test)]
#[derive(Debug)]
struct OfflineInTests;

#[cfg(test)]
impl LlmClient for OfflineInTests {
    fn complete(
        &self,
        _req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        Box::pin(futures::future::ready(Err(LlmError::Unsupported(
            "no network in tests".to_owned(),
        ))))
    }
}

/// THE constructor of a real provider client: one call into `delu-llm`, which reads the key from a
/// secret store on every call. The store here is the choice's [`KeySource`]: the key is read from
/// the app's store when a request goes out, never while the client is built.
fn new_client(
    t: &Target,
    model: &str,
    bearer: Option<&Bearer>,
    keys: KeySource,
) -> Result<Shared, String> {
    let mut config = ProviderConfig::new(t.kind.clone(), model);
    config.base_url.clone_from(&t.auth.base_url);
    // The settings page shows the provider's warning and asks before it can be chosen at all.
    config.accepted_warning = true;
    let client = if matches!(t.kind, ProviderKind::OpenAiChatGpt) {
        new_chatgpt(&config, bearer)?
    } else {
        // The dev proxy entries may reach providers the web build does not offer (OpenCode Go).
        #[cfg(feature = "dev-proxy")]
        if let Some(key) = t
            .auth
            .api_key
            .as_ref()
            .filter(|k| k.expose() == crate::delu_reader::provider::PROXY_KEY)
        {
            let store = MemorySecretStore::new();
            let id = format!("provider/{}", delu_llm::credential_id(&t.kind));
            crate::delu_reader::bridge::drive(store.set(&id, key.clone()));
            return delu_llm::client_for_dev_proxy(
                &config,
                Arc::new(store),
                &crate::buildinfo::user_agent(),
            )
            .map(SharedLlm::from)
            .map_err(|e| e.to_string());
        }
        delu_llm::client_for(&config, Arc::new(keys), &crate::buildinfo::user_agent())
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
    #[cfg(not(test))]
    let client = delu_llm::NativeHttp::new();
    #[cfg(test)]
    let client = delu_llm::NativeHttp::no_proxy();
    transport(Arc::new(Egress::http_only(Arc::new(client))))
}

/// The one HTTP client of Set up with Cloudflare (delu_sync/cloudflare.rs): a sign-in the
/// person asks for and the upload of the server, no user content. It follows no redirect.
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub(crate) fn cloudflare_http() -> HttpArc {
    #[cfg(not(test))]
    let client = delu_llm::NativeHttp::new();
    #[cfg(test)]
    let client = delu_llm::NativeHttp::no_proxy();
    transport(Arc::new(Egress::http_only(Arc::new(client))))
}

/// The hosts the embedding-model download may be redirected to: huggingface.co and its CDN, as
/// docs/architecture/network.md states (X05-02). A redirect anywhere else is refused.
#[cfg(not(target_family = "wasm"))]
const MODEL_HOSTS: &[&str] = &["huggingface.co", "us.aws.cdn.hf.co"];

/// The one HTTP client for the pinned embedding-model download.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn model_http() -> HttpArc {
    #[cfg(not(test))]
    let client = delu_llm::NativeHttp::following_https_redirects_to(MODEL_HOSTS);
    // A test follows no redirect, so a loopback fake cannot send it on to a real host.
    #[cfg(test)]
    let client = delu_llm::NativeHttp::no_proxy();
    transport(Arc::new(Egress::http_only(Arc::new(client))))
}

/// The HTTP client for the model picker's live list: a model list sends no user content
/// (a GET with the provider key the user entered, on picker open), so it rides the raw
/// no-user-content transport like the sign-in flows.
pub(crate) fn models_http() -> HttpArc {
    lazy_http()
}

/// Test double: every send fails as an I/O error, so a probe under test answers
/// not-found at once and no network thread wakes (the GPUI test scheduler forbids
/// off-thread activity). The key check makes the same trade (`key_check_http`).
#[cfg(test)]
struct FailingHttp;

#[cfg(test)]
std::thread_local! {
    static LOCAL_HTTP_FOR_TEST: std::cell::RefCell<Option<HttpArc>> =
        const { std::cell::RefCell::new(None) };
}

/// Stands a fake in for [`local_http`] on this test's thread: for a look made before any
/// Settings state exists to carry one.
#[cfg(test)]
pub(crate) fn set_default_local_http_for_test(http: Option<HttpArc>) {
    LOCAL_HTTP_FOR_TEST.set(http);
}

#[cfg(test)]
impl HttpClient for FailingHttp {
    fn send(&self, _request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(futures::future::ready(Err(PortError::Io(
            "no network in tests".into(),
        ))))
    }

    fn send_with_progress(
        &self,
        request: HttpRequest,
        _reporter: delu_ports::ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        self.send(request)
    }
}

/// The HTTP client for a server on this computer: the no-proxy transport (a proxy from
/// the environment or the system must never carry a loopback request off the machine),
/// still through this module's one egress. It rides `FetchHttp`, whose send runs on the
/// crate's network runtime, so a probe can be spawned from any executor.
pub(crate) fn local_http() -> HttpArc {
    #[cfg(test)]
    {
        LOCAL_HTTP_FOR_TEST
            .with_borrow(Clone::clone)
            .unwrap_or_else(|| Arc::new(FailingHttp))
    }
    #[cfg(all(not(test), not(target_family = "wasm")))]
    {
        Arc::new(Egress::http_only(Arc::new(delu_llm::FetchHttp::no_proxy())))
    }
    #[cfg(all(not(test), target_family = "wasm"))]
    {
        // On the web build there is no proxy to skip (the page's fetch), and the
        // local row never lists there; the shared fetch transport serves if asked.
        lazy_http()
    }
}

/// The transport for the person's own share server. `loopback`: an http server on this
/// computer, which no proxy may carry.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn share_http(loopback: bool) -> HttpArc {
    if loopback { local_http() } else { lazy_http() }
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
    let client: Shared =
        match delu_llm::client_for(&config, secrets, &crate::buildinfo::user_agent()) {
            Ok(c) => SharedLlm::from(c),
            Err(e) => return serde_json::json!({ "error": e.to_string() }).to_string(),
        };
    let egress = Egress::no_user_content(client, lazy_http());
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
    match egress.complete(req).await {
        Ok(r) => serde_json::json!({ "text": r.text, "usage": r.usage }).to_string(),
        Err(e) => serde_json::json!({ "error": format!("{e:?}") }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ai::MockLlm;

    #[test]
    fn a_build_with_no_provider_refuses_every_completion() {
        let built = build(
            &Choice {
                provider: Provider::NotConnected,
                model: String::new(),
                keyed: false,
                chatgpt: false,
                chatgpt_free: false,
                builtin_key: false,
                local_kind: None,
                local_base: None,
            },
            None,
            &Secrets::open(),
            HoldFlag::new(),
        );
        assert_eq!(built.refusal.as_deref(), Some(CONNECT_AI));
        assert!(!built.test_double);
        let req = CompletionRequest::new(built.model.clone(), "", Vec::new());
        let err = futures::executor::block_on(built.client.complete(req)).unwrap_err();
        assert!(err.to_string().contains("needs an AI"), "{err}");
    }

    /// Answers the requests on loopback: Cloudflare's "not served yet" page `pages` times,
    /// then our server's own 404. The count is of the requests that arrived.
    #[cfg(not(target_family = "wasm"))]
    fn starting_server(pages: u32) -> (String, Arc<std::sync::atomic::AtomicU32>) {
        use std::io::{Read as _, Write as _};
        use std::sync::atomic::{AtomicU32, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!(
            "http://{}/v1/vaults",
            listener.local_addr().expect("address")
        );
        let asked = Arc::new(AtomicU32::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                // A GET with no body: one read holds it.
                let _ = stream.read(&mut [0; 4096]);
                let body = if count.fetch_add(1, Ordering::SeqCst) < pages {
                    "error code: 1042\n"
                } else {
                    r#"{"error":{"code":"not_found"}}"#
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (url, asked)
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn sync_asks_again_only_while_the_address_is_not_served() {
        use std::sync::atomic::Ordering;
        let ask = |pages| {
            let (url, asked) = starting_server(pages);
            let request = HttpRequest::new(delu_ports::HttpMethod::Get, url);
            let answer =
                futures::executor::block_on(sync_http(|| true).send(request)).expect("answer");
            let body = String::from_utf8_lossy(&answer.body).into_owned();
            (body, asked.load(Ordering::SeqCst))
        };
        let own = r#"{"error":{"code":"not_found"}}"#.to_owned();
        assert_eq!(ask(0), (own.clone(), 1), "our own 404 is passed on");
        assert_eq!(ask(2), (own, 3));
        // It does not ask for ever.
        assert_eq!(ask(u32::MAX), ("error code: 1042\n".to_owned(), 7));
    }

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

    /// The no-user-content gate is deliberate: sign-in and the model download must not wait for a
    /// draft consent answer, but they still cross the one egress.
    #[test]
    fn the_no_user_content_gate_sends_without_a_consent_answer() {
        let http = delu_ports::ReplayHttp::new();
        let egress = Egress::http_only(Arc::new(http.clone()));
        let req = HttpRequest::new(delu_ports::HttpMethod::Get, "https://example.test/model");
        let _ = futures::executor::block_on(egress.send(req));
        assert_eq!(http.seen().len(), 1);
    }

    fn get(url: &str) -> HttpRequest {
        HttpRequest::new(delu_ports::HttpMethod::Get, url).timeout_ms(5_000)
    }

    /// Each transport the app can build. `local_http` is a failing double under test.
    #[cfg(not(target_family = "wasm"))]
    fn transports() -> [(&'static str, HttpArc); 4] {
        [
            ("model lists and update check", models_http()),
            ("sign-in", oauth_http()),
            ("model download", model_http()),
            ("sync", sync_http(|| true)),
        ]
    }

    /// `.invalid` names resolve nowhere, so a missing guard fails here without reaching anyone.
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn no_transport_dials_a_real_host_in_a_test() {
        for (name, http) in transports() {
            for url in [
                "https://probe.invalid/v1/models",
                "http://localhost.probe.invalid/",
                "http://127.0.0.1.probe.invalid/",
                "https://probe.invalid/?next=//127.0.0.1",
                "http://127.0.0.1@probe.invalid/",
                "http://probe.invalid\\@127.0.0.1/",
            ] {
                for err in [
                    futures::executor::block_on(http.send(get(url))),
                    futures::executor::block_on(
                        http.send_with_progress(get(url), Arc::new(|_, _| {})),
                    ),
                ] {
                    let err = err.expect_err("a send left the machine").to_string();
                    assert!(err.contains("loopback only"), "{name} {url}: {err}");
                }
            }
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn every_transport_still_reaches_a_loopback_fake() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { return };
                let _ = s.read(&mut [0u8; 2048]);
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            }
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (name, http) in transports() {
            let url = format!("http://127.0.0.1:{port}/");
            let res = rt.block_on(http.send(get(&url))).expect(name);
            assert_eq!(res.body, b"ok", "{name}");
        }
    }

    /// The reading client is not an `HttpClient`; it takes the same host rule.
    #[test]
    fn a_reading_client_aimed_at_a_real_provider_sends_nothing() {
        let built = build(
            &Choice {
                provider: Provider::OpenAi,
                model: "gpt-6-mini".into(),
                keyed: true,
                chatgpt: false,
                chatgpt_free: false,
                builtin_key: false,
                local_kind: None,
                local_base: None,
            },
            None,
            &crate::delu_settings::Secrets::open(),
            HoldFlag::new(),
        );
        assert_eq!(built.refusal, None, "a connected choice");
        let req = CompletionRequest::new(built.model.clone(), "", Vec::new());
        let err = futures::executor::block_on(built.client.complete(req)).unwrap_err();
        assert!(err.to_string().contains("no network in tests"), "{err}");
    }

    #[test]
    fn only_a_loopback_host_counts_as_this_computer() {
        for yes in [
            "http://127.0.0.1:8830/v1",
            "HTTP://LocalHost:1",
            "http://[::1]:5/x",
            "https://user@127.0.0.2/x",
        ] {
            assert!(test_may_reach(yes), "{yes}");
        }
        for no in [
            "https://api.probe.invalid",
            "//localhost.probe.invalid",
            "http://0.0.0.0/",
            "localhost:8080",
        ] {
            assert!(!test_may_reach(no), "{no}");
        }
        for here in [
            "/tmp/bare.git",
            "../bare.git",
            "file:///tmp/bare.git",
            "C:/bare.git",
        ] {
            assert!(test_may_reach_remote(here), "{here}");
        }
        for away in [
            "https://git.probe.invalid/a.git",
            "ssh://git@probe.invalid/a.git",
            "git@probe.invalid:a.git",
            "probe.invalid:a.git",
        ] {
            assert!(!test_may_reach_remote(away), "{away}");
        }
    }

    /// The egress itself, and the two inbound/dev-only surfaces named below, may mention a raw
    /// client. Everything else in `src` must reach the network through `delu_egress.rs`.
    const ALLOWED: [&str; 3] = [
        "delu_egress.rs", // the one egress: constructs the raw clients and gates every send
        "web.rs",         // inbound static bundle fetch before the egress; carries no draft
        "hot.rs",         // dev-only rebuild WebSocket; the dev server, no user content
    ];

    /// Tokens that would build or import a raw network client. Bare type names catch alias imports
    /// such as `use delu_llm::FetchHttp as F`; `reqwest` catches both `reqwest::Client` and a
    /// grouped import that renames it.
    const BANNED: [&str; 8] = [
        "FetchHttp",
        "NativeHttp",
        "fetch_with_str",
        "WebSocket",
        "reqwest",
        "client_for(",
        "client_for_dev_proxy(",
        "client_with_bearer(",
    ];

    /// The guard reads real source lines, so a fixture proves that aliases cannot slip past the
    /// bare tokens before the whole tree scan runs.
    #[test]
    fn the_guard_sees_alias_imports() {
        for line in [
            "use delu_llm::FetchHttp as F;",
            "use web_sys::{WebSocket as Socket};",
            "use reqwest::{Client as C};",
            "window.fetch_with_str(url)",
        ] {
            assert!(
                BANNED.iter().any(|token| line.contains(token)),
                "an alias import escaped the guard: {line}"
            );
        }
    }

    /// The part of `line` before a `//` comment. A `//` inside a string literal (a URL) starts
    /// nothing: cutting there let `let u = "https://h"; let c = NativeHttp::new();` pass (A09-10).
    fn code_of(line: &str) -> &str {
        let (mut in_str, mut escaped) = (false, false);
        let bytes = line.as_bytes();
        for (i, &b) in bytes.iter().enumerate() {
            if in_str {
                match (escaped, b) {
                    (true, _) => escaped = false,
                    (false, b'\\') => escaped = true,
                    (false, b'"') => in_str = false,
                    _ => {}
                }
                continue;
            }
            match b {
                b'"' => in_str = true,
                b'/' if bytes.get(i + 1) == Some(&b'/') => return line.get(..i).unwrap_or(line),
                _ => {}
            }
        }
        line
    }

    #[test]
    fn a_url_before_a_raw_client_does_not_hide_it() {
        let line = r#"let u = "https://h"; let c = NativeHttp::new();"#;
        assert!(BANNED.iter().any(|t| code_of(line).contains(t)), "{line}");
        assert_eq!(code_of("let a = 1; // NativeHttp::new()"), "let a = 1; ");
        assert_eq!(
            code_of(r#"let s = "a \" // b"; x"#),
            r#"let s = "a \" // b"; x"#
        );
    }

    /// X05-02: the model download's redirect allowlist names exactly the hosts network.md does.
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn the_model_download_follows_only_hugging_face() {
        assert_eq!(MODEL_HOSTS, ["huggingface.co", "us.aws.cdn.hf.co"]);
        let doc = include_str!("../../../docs/architecture/network.md");
        for host in MODEL_HOSTS {
            assert!(doc.contains(host), "network.md names {host}");
        }
    }

    /// Everything in `src` reaches the network through the one egress, except the named inbound
    /// and dev-only surfaces. The check uses full relative paths: a same-named file elsewhere in
    /// the tree is not allowlisted by accident.
    #[test]
    fn only_egress_builds_raw_clients() {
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
                let rel = path.strip_prefix(&root).unwrap_or(&path);
                let rel = rel.to_string_lossy().replace('\\', "/");
                if ALLOWED.contains(&rel.as_str()) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for (n, line) in text.lines().enumerate() {
                    let code = code_of(line);
                    for token in BANNED {
                        if code.contains(token) {
                            found.push(format!("{rel}:{}: {token}", n + 1));
                        }
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "raw clients outside the egress allowlist: {found:?}"
        );
    }
}
