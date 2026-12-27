//! The provider layer: [`delu_ai::LlmClient`] over rig-core, on desktop, Android and the web.
//!
//! One crate for every platform. Build a client with [`client_for`] (provider settings plus a
//! [`SecretStore`](delu_ports::SecretStore)); it reads the key from the store on each call, so a
//! changed or rotated credential is picked up without rebuilding anything. Nothing here reads the
//! environment, and rig's own ChatGPT module is not used (see `plan.rs`).
//!
//! Each call is one request. The request is turned into a rig request ([`plan`]), sent through a
//! transport that adds our headers and writes our cache breakpoints exactly ([`wire`]), and the
//! reply is mapped back, usage included ([`usage`]), into delu-ai's vocabulary.
//!
//! ```
//! use std::sync::Arc;
//! use delu_ai::{ProviderConfig, ProviderKind};
//! use delu_ports::MemorySecretStore;
//!
//! let secrets = Arc::new(MemorySecretStore::new());
//! let config = ProviderConfig::new(ProviderKind::Anthropic, "claude-haiku-5-5");
//! let client = delu_llm::client_for(&config, secrets, "my-app/1.0")?;
//! # let _ = client;
//! # Ok::<(), delu_ai::ConfigError>(())
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: provider names (ChatGPT, OpenRouter, OpenCode) appear in most doc lines; same stance as delu-ai.
#![allow(clippy::doc_markdown)]

mod auth;
mod endpoint;
mod errors;
mod factory;
mod fetch_http;
#[cfg(not(target_family = "wasm"))]
mod http_port;
mod models;
mod plan;
mod transport;
mod usage;
mod wire;

use std::time::Duration;

use delu_ai::{CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture};
use rig::DynModel;
use rig::operation::Completion;
use rig_core as rig;

pub use auth::Auth;
pub use endpoint::{
    EndpointError, EndpointTrust, check_endpoint, check_loopback_endpoint, check_provider_endpoint,
    is_loopback_candidate, loopback_literal, loopback_resolution,
};
pub use factory::{
    BearerSource, BoxedClient, DEV_PROVIDER_IDS, SharedBearer, SharedSecrets, client_for,
    client_for_dev_proxy, client_with_bearer, config_for_id, credential_id,
};
pub use fetch_http::FetchHttp;
#[cfg(not(target_family = "wasm"))]
pub use fetch_http::pause;
#[cfg(not(target_family = "wasm"))]
pub use http_port::NativeHttp;
pub use models::{
    DiscoveredLocalServer, KeyCheckError, LLAMACPP_8080_ROOT, LLAMACPP_ROOT, LMSTUDIO_ROOT,
    LOCAL_ROOTS, LocalModelInfo, LocalServerKind, OLLAMA_ROOT, check_key, discover_local_servers,
    list_local_models, list_models, list_opencode_go_models, probe_local_server,
    retain_chat_models,
};

/// How long Ollama gets to say what a model is, before a send to it (read from its manifest,
/// with no model loaded).
const LOCAL_CHECK_MS: u64 = 5_000;

/// Per-call timeout for a cloud provider's reply that is not streamed (the gate, a key check, a
/// model list), and the silence allowed in a streamed reply once its first word has arrived. (Not
/// applied on wasm: tokio has no timer in the browser; the page's `fetch` and the user's cancel
/// button are the limits there.)
#[cfg(not(target_family = "wasm"))]
const TIMEOUT: Duration = Duration::from_secs(60);

/// How long a streamed reply may stay silent before its first word, on any provider. A reasoning
/// model thinks before it writes, and a provider that does not stream the thinking sends nothing
/// meanwhile: Subq Savant at high effort took 73 s on a 2,654-token note. The person can stop the
/// read at any time; this only ends a call that has plainly died. Zed sets no clock on its model
/// streams at all (`http_client::RequestTimeout` is opt-in and used for images only): the
/// caller's cancel is the limit. A silence rule is kept here because a half-open connection
/// would otherwise hold a read open for ever.
#[cfg(not(target_family = "wasm"))]
const FIRST_WORD_TIMEOUT: Duration = Duration::from_secs(300);

/// The largest context Ollama is asked for in one request (BRIEF §3.2). A prompt whose
/// estimate exceeds it is shrunk or not sent by the reader (see delu-reader `prepare`);
/// the settings page reads this as the local cap for Ollama.
pub use delu_ai::OLLAMA_MAX_NUM_CTX;

/// Timeout for a reply that is not streamed from a server on this computer: loading a model
/// there can take far longer than a cloud answer, so such a call gets five minutes to finish.
#[cfg(not(target_family = "wasm"))]
const LOCAL_TIMEOUT: Duration = Duration::from_secs(300);

/// An [`LlmClient`] that talks to the providers through rig-core with a fixed [`Auth`].
///
/// Most callers want [`client_for`], which reads the credential from the secret store.
/// The timeouts are fields (not constants) so tests can run a slow server against a short
/// budget; on wasm they are never consulted.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
#[derive(Debug)]
pub struct RigClient {
    auth: Auth,
    timeout: Duration,
    local_timeout: Duration,
    first_word: Duration,
    /// Endpoints (provider + base) that refused a structured-output schema
    /// this session: their calls go without it from the first try.
    no_schema: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    /// Endpoints that refused the local reasoning-off field this session:
    /// their calls go without it from the first try.
    no_reasoning: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
}

impl Default for RigClient {
    fn default() -> Self {
        Self::new(Auth::default())
    }
}

/// Whether an error reads as the server refusing the structured-output
/// schema itself: a refusal naming the schema field. A bare 400 (context
/// length, a bad parameter) is a refusal of the request as a whole and
/// never qualifies.
fn schema_refused(e: &LlmError) -> bool {
    match e {
        LlmError::SchemaRefused => true,
        LlmError::Unsupported(m) => {
            let m = m.to_lowercase();
            m.contains("response_format") || m.contains("json_schema")
        }
        _ => false,
    }
}

/// Whether a failed call may be asked once more without the local
/// reasoning-off field: the refusal named that field, the provider is a
/// local /v1 server (not Ollama native, whose `think: false` the daemon
/// always accepts), and the field was actually sent.
/// Whether the local reasoning-off field applies to this request at all
/// (the /v1 local dialects; Ollama native takes `think: false` instead).
fn reasoning_retry_applies(req: &CompletionRequest) -> bool {
    req.model.provider.is_local() && !matches!(req.model.provider, delu_ai::ProviderKind::Ollama)
}

fn reasoning_retry(req: &CompletionRequest, e: &LlmError) -> bool {
    !req.no_reasoning_effort
        && matches!(e, LlmError::ReasoningRefused)
        && req.model.provider.is_local()
        && !matches!(req.model.provider, delu_ai::ProviderKind::Ollama)
}

/// Whether a failed call may be asked once more without the schema: the
/// request actually sent carried one, the provider is a local server
/// (Ollama, LM Studio, a typed loopback address) and the refusal named
/// the schema field. A cloud request is never sent a second time for
/// this, and a bare request is never resent identically.
fn schema_retry(req: &CompletionRequest, sent_with_schema: bool, e: &LlmError) -> bool {
    sent_with_schema && req.model.provider.is_local() && schema_refused(e)
}

impl RigClient {
    /// A client that signs every request with `auth`.
    #[must_use]
    pub fn new(auth: Auth) -> Self {
        #[cfg(not(target_family = "wasm"))]
        let (timeout, local_timeout, first_word) = (TIMEOUT, LOCAL_TIMEOUT, FIRST_WORD_TIMEOUT);
        #[cfg(target_family = "wasm")]
        let (timeout, local_timeout, first_word) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        Self {
            auth,
            timeout,
            local_timeout,
            first_word,
            no_schema: std::sync::Arc::default(),
            no_reasoning: std::sync::Arc::default(),
        }
    }

    /// Replaces the two call limits, so a test can tell the cloud budget from the local
    /// one without waiting minutes. Not for the app.
    #[doc(hidden)]
    #[must_use]
    pub fn with_timeouts(mut self, cloud: Duration, local: Duration) -> Self {
        self.timeout = cloud;
        self.local_timeout = local;
        self
    }

    /// Shares the schema-refusal memory (one `Configured` client = one
    /// session): an address that refused the schema once is not offered it
    /// again.
    #[must_use]
    pub fn with_schema_memory(
        mut self,
        memory: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    ) -> Self {
        self.no_schema = memory;
        self
    }

    /// Shares the reasoning-refusal memory (see [`Self::with_schema_memory`]).
    #[must_use]
    pub fn with_reasoning_memory(
        mut self,
        memory: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
    ) -> Self {
        self.no_reasoning = memory;
        self
    }

    /// Refusal memory is per server and model: one model refusing the
    /// schema must not strip it from a sibling model that accepts it.
    fn schema_key(&self, req: &CompletionRequest) -> String {
        format!(
            "{:?}|{}|{}",
            req.model.provider,
            self.auth.base_url.as_deref().unwrap_or(""),
            req.model.model
        )
    }

    fn schema_remembered(&self, req: &CompletionRequest) -> bool {
        self.no_schema
            .lock()
            .is_ok_and(|s| s.contains(&self.schema_key(req)))
    }

    fn remember_no_schema(&self, req: &CompletionRequest) {
        if let Ok(mut s) = self.no_schema.lock() {
            s.insert(self.schema_key(req));
        }
    }

    fn reasoning_remembered(&self, req: &CompletionRequest) -> bool {
        self.no_reasoning
            .lock()
            .is_ok_and(|s| s.contains(&self.schema_key(req)))
    }

    fn remember_no_reasoning(&self, req: &CompletionRequest) {
        if let Ok(mut s) = self.no_reasoning.lock() {
            s.insert(self.schema_key(req));
        }
    }

    /// The timeout for one call to `provider` (with this client's endpoint override).
    #[cfg(not(target_family = "wasm"))]
    fn call_timeout(&self, req: &CompletionRequest) -> Duration {
        if plan::call_is_loopback(&req.model.provider, self.auth.base_url.as_deref()) {
            self.local_timeout
        } else {
            self.timeout
        }
    }
}

impl LlmClient for RigClient {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        Box::pin(async move {
            self.ensure_runs_here(&req.model).await?;
            let first = req.clone();
            // This local endpoint refused a schema before: do not offer it again.
            let req = if first.json_schema.is_some()
                && first.model.provider.is_local()
                && self.schema_remembered(&first)
            {
                let mut bare = first.clone();
                bare.json_schema = None;
                bare
            } else {
                first.clone()
            };
            let req = if !req.no_reasoning_effort
                && reasoning_retry_applies(&req)
                && self.reasoning_remembered(&req)
            {
                let mut bare = req.clone();
                bare.no_reasoning_effort = true;
                bare
            } else {
                req
            };
            let sent_with_schema = req.json_schema.is_some();
            match self.send(&req).await {
                Ok(reply) => Ok(reply),
                Err((e, unavailable, truncated_usage)) => {
                    // A local server refused the structured-output schema
                    // itself: ask once more without it and remember for this
                    // address, so the next call goes straight. Cloud kinds
                    // and generic 400s never take this path.
                    if reasoning_retry(&req, &e) {
                        self.remember_no_reasoning(&first);
                        let mut bare = first.clone();
                        bare.no_reasoning_effort = true;
                        return match self.send(&bare).await {
                            Ok(reply) => Ok(reply),
                            Err((e, _, _)) => Err(e),
                        };
                    }
                    if schema_retry(&first, sent_with_schema, &e) {
                        self.remember_no_schema(&first);
                        let mut bare = first.clone();
                        bare.json_schema = None;
                        return match self.send(&bare).await {
                            Ok(reply) => Ok(reply),
                            Err((e, _, _)) => Err(e),
                        };
                    }
                    // The provider refused the model itself (the free promo id withdrawn):
                    // retry this one call on the shipped model. The reply names the fallback
                    // (`CompletionResponse::model`), so the card meta line, the spend ledger
                    // and the usage log show the model that actually answered.
                    if unavailable && let Some(fallback) = fallback_request(&first) {
                        return match self.send(&fallback).await {
                            Ok(reply) => {
                                log::debug!(
                                    "model fallback answered: {} (was {})",
                                    fallback.model.model,
                                    first.model.model
                                );
                                Ok(reply)
                            }
                            Err((e, _, _)) => Err(e),
                        };
                    }
                    // A reply cut off at the output cap (a reasoning model can
                    // spend the whole cap thinking) retries once with the cap
                    // raised toward the task's ceiling: beta.2 QA 3, Hy4 Flash
                    // Check me. Only tasks that opted in carry a ceiling; the
                    // truncated attempt's billed usage joins the reply's, so
                    // the spend ledger counts both attempts.
                    if e == LlmError::Truncated
                        && let Some(raised) = raised_request(&first)
                    {
                        return match self.send(&raised).await {
                            Ok(reply) => {
                                log::debug!(
                                    "raised-cap retry answered (cap {} -> {})",
                                    first.max_output_tokens.unwrap_or_default(),
                                    raised.max_output_tokens.unwrap_or_default()
                                );
                                Ok(with_first_attempt_usage(reply, truncated_usage))
                            }
                            Err((e, _, _)) => Err(e),
                        };
                    }
                    Err(e)
                }
            }
        })
    }

    fn complete_stream<'a>(
        &'a self,
        mut req: CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        if req.json_schema.is_some()
            && req.model.provider.is_local()
            && self.schema_remembered(&req)
        {
            req.json_schema = None;
        }
        if !req.no_reasoning_effort
            && reasoning_retry_applies(&req)
            && self.reasoning_remembered(&req)
        {
            req.no_reasoning_effort = true;
        }
        Box::pin(async move {
            self.ensure_runs_here(&req.model).await?;
            self.stream(&req, sink).await
        })
    }
}

impl RigClient {
    /// Refuses, unsent, a model that would leave this computer through a server on it (an
    /// Ollama cloud model). Asked before every send, since a model can change under its
    /// name. Providers on the internet are not asked.
    async fn ensure_runs_here(&self, model: &delu_ai::ModelRef) -> Result<(), LlmError> {
        if !model.provider.is_local() {
            return Ok(());
        }
        let ollama = matches!(model.provider, delu_ai::ProviderKind::Ollama)
            .then(|| self.auth.base_url.as_deref().unwrap_or(OLLAMA_ROOT));
        models::ensure_runs_here(&FetchHttp::no_proxy(), ollama, &model.model, LOCAL_CHECK_MS).await
    }

    /// One call on `req`, keeping whether the provider refused the model itself beside the
    /// mapped error, so the caller can retry once on the fallback model. The usage rides
    /// along on a truncated reply (billed, though dropped) for the retry's accounting.
    ///
    /// A server that keeps answering 503 "Loading model" is waited for
    /// within this call's existing time limit (growing pauses from
    /// 500 ms, capped at 8 s; dropping the call stops the wait at once,
    /// as with any attempt). Past the limit the still-loading sentence
    /// stands. Native only: the browser build has no timer to wait on.
    async fn send(
        &self,
        req: &CompletionRequest,
    ) -> Result<CompletionResponse, (LlmError, bool, Option<delu_ai::Usage>)> {
        #[cfg(target_family = "wasm")]
        {
            self.send_once(req, Duration::ZERO).await
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let budget = self.call_timeout(req);
            let deadline = tokio::time::Instant::now() + budget;
            let mut backoff = Duration::from_millis(500);
            let mut last = match self.send_once(req, budget).await {
                Ok(reply) => return Ok(reply),
                Err(e) => e,
            };
            while errors::is_still_loading(&last.0) {
                let now = tokio::time::Instant::now();
                if now >= deadline {
                    break;
                }
                tokio::time::sleep(backoff.min(deadline - now)).await;
                backoff = (backoff * 2).min(Duration::from_secs(8));
                // The next attempt gets only what is left of the same limit.
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                match self.send_once(req, left).await {
                    Ok(reply) => return Ok(reply),
                    Err((LlmError::Network(_), _, _))
                        if tokio::time::Instant::now() >= deadline =>
                    {
                        break;
                    }
                    Err(e) => last = e,
                }
            }
            Err(last)
        }
    }

    /// One attempt of [`Self::send`], without the loading wait, cut off after `budget`
    /// (not applied in the browser, which has no timer).
    async fn send_once(
        &self,
        req: &CompletionRequest,
        #[cfg_attr(
            target_family = "wasm",
            expect(unused_variables, reason = "the browser has no timer to apply it")
        )]
        budget: Duration,
    ) -> Result<CompletionResponse, (LlmError, bool, Option<delu_ai::Usage>)> {
        let built = plan::build(req, &self.auth).map_err(|e| (e, false, None))?;
        // A call the plan streams (the ChatGPT plan endpoint only speaks SSE) is read by the same
        // silence rule as a streamed answer, with nothing to show: no whole-call deadline.
        if built.stream {
            return drive(
                built,
                req.model.provider.clone(),
                req.model.model.clone(),
                (self.first_word, self.timeout),
                |_| {},
            )
            .await;
        }
        let model: DynModel<Completion> = built.model;
        let usage = built.usage;
        let fut = async { model.call(built.request).await };
        #[cfg(not(target_family = "wasm"))]
        let reply = match tokio::time::timeout(budget, fut).await {
            Err(_) => {
                return Err((LlmError::Network("request timed out".into()), false, None));
            }
            Ok(Err(e)) => {
                return Err((
                    errors::map_model(&e, &req.model.provider, &req.model.model),
                    errors::model_unavailable(&e, &req.model.model),
                    None,
                ));
            }
            Ok(Ok(reply)) => reply,
        };
        #[cfg(target_family = "wasm")]
        let reply = match fut.await {
            Err(e) => {
                return Err((
                    errors::map_model(&e, &req.model.provider, &req.model.model),
                    errors::model_unavailable(&e, &req.model.model),
                    None,
                ));
            }
            Ok(reply) => reply,
        };
        errors::finish(&reply, &usage)
            .map(|mut r| {
                r.model.clone_from(&req.model.model);
                r
            })
            .map_err(|(e, u)| (e, false, Some(u)))
    }

    /// Streams the reply: reads it event by event and reports progress to `sink`, then folds it
    /// into the same result [`LlmClient::complete`] gives (usage included). A model-level refusal
    /// before the first event retries once on the fallback model, as in `complete`.
    fn stream<'a>(
        &'a self,
        req: &CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        let req = req.clone();
        Box::pin(async move {
            // The first attempt and any wait for a loading model share one limit.
            #[cfg(not(target_family = "wasm"))]
            let deadline = tokio::time::Instant::now() + self.call_timeout(&req);
            match self.attempt_stream(&req, sink).await {
                Ok(reply) => Ok(reply),
                Err((e, unavailable, emitted, text_emitted, truncated_usage)) => {
                    // The server is still loading its model (503
                    // "Loading model" before anything streamed): say so
                    // and wait within the call's limit, as in `send`.
                    #[cfg(not(target_family = "wasm"))]
                    let (e, unavailable, emitted, text_emitted, truncated_usage) =
                        if emitted == 0 && text_emitted == 0 && errors::is_still_loading(&e) {
                            match self.stream_after_loading(&req, sink, deadline).await {
                                Ok(reply) => return Ok(reply),
                                Err(t) => t,
                            }
                        } else {
                            (e, unavailable, emitted, text_emitted, truncated_usage)
                        };
                    if emitted == 0 && text_emitted == 0 && reasoning_retry(&req, &e) {
                        self.remember_no_reasoning(&req);
                        let mut bare = req.clone();
                        bare.no_reasoning_effort = true;
                        return match self.attempt_stream(&bare, sink).await {
                            Ok(reply) => Ok(reply),
                            Err((e, _, _, _, _)) => Err(e),
                        };
                    }
                    // A local server refused the schema before anything was
                    // emitted: ask once more without it (nothing to replay)
                    // and remember for this address, as in `complete`.
                    if emitted == 0
                        && text_emitted == 0
                        && schema_retry(&req, req.json_schema.is_some(), &e)
                    {
                        self.remember_no_schema(&req);
                        let mut bare = req.clone();
                        bare.json_schema = None;
                        return match self.attempt_stream(&bare, sink).await {
                            Ok(reply) => Ok(reply),
                            Err((e, _, _, _, _)) => Err(e),
                        };
                    }
                    if unavailable
                        && emitted == 0
                        && let Some(fallback) = fallback_request(&req)
                    {
                        // Name the fallback before it streams, so cards shown while it
                        // answers are labelled with the model that is actually running.
                        sink(delu_ai::StreamEvent::Model(fallback.model.model.clone()));
                        return match self.attempt_stream(&fallback, sink).await {
                            Ok(reply) => {
                                log::debug!(
                                    "model fallback answered: {} (was {})",
                                    fallback.model.model,
                                    req.model.model
                                );
                                Ok(reply)
                            }
                            Err((e, _, _, _, _)) => Err(e),
                        };
                    }
                    // Cut off at the cap before any answer text arrived (the
                    // reasoning-only truncation): retry once with the cap
                    // raised toward the task's ceiling. Text already streamed
                    // is never replayed; the truncated attempt's billed usage
                    // joins the reply's (see `complete`).
                    if e == LlmError::Truncated
                        && text_emitted == 0
                        && let Some(raised) = raised_request(&req)
                    {
                        return match self.attempt_stream(&raised, sink).await {
                            Ok(reply) => {
                                log::debug!(
                                    "raised-cap retry answered (cap {} -> {})",
                                    req.max_output_tokens.unwrap_or_default(),
                                    raised.max_output_tokens.unwrap_or_default()
                                );
                                Ok(with_first_attempt_usage(reply, truncated_usage))
                            }
                            Err((e, _, _, _, _)) => Err(e),
                        };
                    }
                    Err(e)
                }
            }
        })
    }

    /// Waits out a loading server on the streaming path: announces
    /// [`StreamEvent::Loading`](delu_ai::StreamEvent::Loading), pauses
    /// with growing sleeps inside the call's existing limit, and tries
    /// again until the server answers or the limit stands. Dropping the
    /// call drops the sleep with it.
    #[cfg(not(target_family = "wasm"))]
    async fn stream_after_loading(
        &self,
        req: &CompletionRequest,
        sink: &mut delu_ai::StreamSink<'_>,
        deadline: tokio::time::Instant,
    ) -> Result<CompletionResponse, (LlmError, bool, usize, usize, Option<delu_ai::Usage>)> {
        let mut backoff = Duration::from_millis(500);
        loop {
            sink(delu_ai::StreamEvent::Loading);
            let now = tokio::time::Instant::now();
            if now < deadline {
                tokio::time::sleep(backoff.min(deadline - now)).await;
                backoff = (backoff * 2).min(Duration::from_secs(8));
            }
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return Err((LlmError::ModelLoading, false, 0, 0, None));
            }
            match self.attempt_stream(req, sink).await {
                Ok(reply) => return Ok(reply),
                Err(err) => {
                    if err.2 == 0 && err.3 == 0 && errors::is_still_loading(&err.0) {
                        continue;
                    }
                    return Err(err);
                }
            }
        }
    }

    /// One streamed attempt, reporting how many events (and answer-text chars)
    /// reached the sink before any failure, plus the billed usage of a
    /// truncated reply.
    async fn attempt_stream(
        &self,
        req: &CompletionRequest,
        sink: &mut delu_ai::StreamSink<'_>,
    ) -> Result<CompletionResponse, (LlmError, bool, usize, usize, Option<delu_ai::Usage>)> {
        let built = plan::build(req, &self.auth).map_err(|e| (e, false, 0, 0, None))?;
        let provider = req.model.provider.clone();
        let model = req.model.model.clone();
        #[cfg(not(target_family = "wasm"))]
        {
            use futures::StreamExt;
            use std::sync::atomic::{AtomicUsize, Ordering};
            // The read runs on the network runtime; its events cross a channel to the caller's
            // executor, where the sink is called.
            let emitted = std::sync::Arc::new(AtomicUsize::new(0));
            let counter = std::sync::Arc::clone(&emitted);
            let text_seen = std::sync::Arc::new(AtomicUsize::new(0));
            let text_counter = std::sync::Arc::clone(&text_seen);
            let (tx, mut rx) = futures::channel::mpsc::unbounded::<delu_ai::StreamEvent>();
            let timeouts = (self.first_word, self.timeout);
            let task = offload(async move {
                drive(built, provider, model, timeouts, move |e| {
                    counter.fetch_add(1, Ordering::SeqCst);
                    if let delu_ai::StreamEvent::Text(t) = &e {
                        text_counter.fetch_add(t.len(), Ordering::SeqCst);
                    }
                    let _ = tx.unbounded_send(e);
                })
                .await
            });
            let forward = async {
                while let Some(e) = rx.next().await {
                    sink(e);
                }
            };
            let (done, ()) = futures::join!(task, forward);
            let seen = emitted.load(Ordering::SeqCst);
            let text_chars = text_seen.load(Ordering::SeqCst);
            match done {
                Ok(Ok(reply)) => Ok(reply),
                Ok(Err((e, unavailable, usage))) => Err((e, unavailable, seen, text_chars, usage)),
                Err(e) => Err((e, false, seen, text_chars, None)),
            }
        }
        #[cfg(target_family = "wasm")]
        {
            let emitted = std::cell::Cell::new(0usize);
            let text_chars = std::cell::Cell::new(0usize);
            let result = drive(
                built,
                provider,
                model,
                (self.first_word, self.timeout),
                |e| {
                    emitted.set(emitted.get() + 1);
                    if let delu_ai::StreamEvent::Text(t) = &e {
                        text_chars.set(text_chars.get() + t.len());
                    }
                    sink(e);
                },
            )
            .await;
            match result {
                Ok(reply) => Ok(reply),
                Err((e, unavailable, usage)) => {
                    Err((e, unavailable, emitted.get(), text_chars.get(), usage))
                }
            }
        }
    }
}

/// The one retry for a reply cut off at the output cap: the same request with
/// the cap doubled, clamped at the task's `truncated_retry_ceiling`. The
/// ceiling is the tier/budget decision ([`delu_ai::CHECK_ME_TRUNCATED_CEILING`],
/// [`delu_ai::ARGUE_BACK_TRUNCATED_CEILING`]); tasks that never opt in (the
/// gate, voice titles, relation checks) carry no ceiling and never raise.
/// `None` also when the request set no cap or the cap is already at it.
fn raised_request(req: &CompletionRequest) -> Option<CompletionRequest> {
    let cap = req.max_output_tokens?;
    let ceiling = req.truncated_retry_ceiling?;
    let raised = cap.saturating_mul(2).min(ceiling);
    (raised > cap).then(|| {
        let mut raised_req = req.clone();
        raised_req.max_output_tokens = Some(raised);
        raised_req
    })
}

/// Adds a truncated first attempt's billed usage into the retry's reply: the
/// provider billed both calls, and the spend ledger and usage log must see
/// both (CONSTITUTION Article 3: count a failed run against the caps).
fn with_first_attempt_usage(
    mut reply: CompletionResponse,
    first: Option<delu_ai::Usage>,
) -> CompletionResponse {
    if let Some(first) = first {
        reply.usage = first.plus(reply.usage);
    }
    reply
}

/// The one retry for a call the provider refused at the model level: the same request on the
/// shipped OpenCode Go model. Only the built-in-key model qualifies ([`model_unavailable`]
/// decides, from a 404/400/403 naming the model, never a bare 404); thinking stays as asked
/// (the tier mapping already chose it, and the fallback model lists `high`). The retry is
/// never silent to the caller: its reply carries the fallback's id in
/// [`CompletionResponse::model`](delu_ai::CompletionResponse::model), and a streamed retry
/// announces it with [`StreamEvent::Model`](delu_ai::StreamEvent::Model) before its first
/// fragment, so the card meta line shows the model that actually answered.
fn fallback_request(req: &CompletionRequest) -> Option<CompletionRequest> {
    if req.model.provider != delu_ai::ProviderKind::OpenCodeGo
        || req.model.model != delu_ai::GO_DEFAULT_MODEL
    {
        return None;
    }
    let mut fallback = req.clone();
    delu_ai::GO_DEEPSEEK_MODEL.clone_into(&mut fallback.model.model);
    Some(fallback)
}

/// Reads one streamed reply, calling `emit` for each fragment. One rule says whether the call is
/// still alive, and it is silence: each wait for the next event is cut off after `timeouts.0`
/// until the first word of the answer has arrived (a reasoning model thinks, and may stream
/// nothing while it does; a local model loads) and after `timeouts.1` once words flow (a reply
/// that has started and then stalls). Any event restarts the clock; there is no deadline on the
/// whole call, however long the reply is.
async fn drive(
    built: plan::Built,
    provider: delu_ai::ProviderKind,
    model: String,
    timeouts: (Duration, Duration),
    mut emit: impl FnMut(delu_ai::StreamEvent),
) -> Result<CompletionResponse, (LlmError, bool, Option<delu_ai::Usage>)> {
    use futures::StreamExt;
    use rig_core::streaming::{Item, StreamEvent as Rig};

    #[cfg(target_family = "wasm")]
    let _ = timeouts;
    let mut stream = built.model.stream(built.request).map_err(|e| {
        (
            errors::map_model(&e, &provider, &model),
            errors::model_unavailable(&e, &model),
            None,
        )
    })?;
    #[cfg(not(target_family = "wasm"))]
    let mut words = false;
    loop {
        #[cfg(not(target_family = "wasm"))]
        let next = {
            let budget = if words { timeouts.1 } else { timeouts.0 };
            tokio::time::timeout(budget, stream.next())
                .await
                .map_err(|_| {
                    (
                        // Reads as "took too long" to the person (delu-reader's plain failure).
                        LlmError::Network("the reply timed out".into()),
                        false,
                        None,
                    )
                })?
        };
        #[cfg(target_family = "wasm")]
        let next = stream.next().await;
        match next {
            None => break,
            Some(Err(e)) => {
                return Err((
                    errors::map_model(&e, &provider, &model),
                    errors::model_unavailable(&e, &model),
                    None,
                ));
            }
            Some(Ok(Item::Event(Rig::Text { text, .. }))) => {
                #[cfg(not(target_family = "wasm"))]
                {
                    words |= !text.is_empty();
                }
                emit(delu_ai::StreamEvent::Text(text));
            }
            Some(Ok(Item::Event(Rig::Reasoning { text, .. }))) => {
                emit(delu_ai::StreamEvent::Reasoning {
                    chars: text.chars().count(),
                });
            }
            Some(Ok(_)) => {}
        }
    }
    let reply = stream.finish().await.map_err(|e| {
        (
            errors::map_model(&e, &provider, &model),
            errors::model_unavailable(&e, &model),
            None,
        )
    })?;
    errors::finish(&reply, &built.usage)
        .map(|mut r| {
            r.model.clone_from(&model);
            r
        })
        .map_err(|(e, u)| (e, false, Some(u)))
}

/// The runtime every call runs on, so a caller's executor needs no tokio context of its own (the
/// app polls futures on its UI framework's executors). One worker thread, started on first use.
#[cfg(not(target_family = "wasm"))]
fn runtime() -> Result<&'static tokio::runtime::Runtime, LlmError> {
    use std::sync::OnceLock;
    static RT: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("delu-llm")
            .enable_all()
            .build()
            .ok()
    })
    .as_ref()
    .ok_or_else(|| LlmError::Network("could not start the network runtime".into()))
}

/// Runs `fut` on [`runtime`] and waits for it from any executor.
#[cfg(not(target_family = "wasm"))]
pub(crate) async fn offload<F, T>(fut: F) -> Result<T, LlmError>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    // Dropping a tokio JoinHandle detaches the task, which would let a stopped request run on to
    // the end (and be billed). The guard aborts it, which drops the connection.
    struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);
    impl<T> Drop for AbortOnDrop<T> {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let mut task = AbortOnDrop(runtime()?.spawn(fut));
    (&mut task.0)
        .await
        .map_err(|_| LlmError::Network("the request task failed".into()))
}

/// In the browser the page's event loop is the runtime.
#[cfg(target_family = "wasm")]
pub(crate) async fn offload<F, T>(fut: F) -> Result<T, LlmError>
where
    F: std::future::Future<Output = T>,
{
    Ok(fut.await)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use futures::FutureExt;

    use super::{CompletionRequest, fallback_request, offload, raised_request};
    use delu_ai::LlmClient as _;

    /// Failure guard only: the test never waits this long when it passes.
    const GUARD: Duration = Duration::from_secs(60);

    /// Tells the test when the request future (and so its connection) is dropped.
    struct Recorder(mpsc::Sender<&'static str>);
    impl Drop for Recorder {
        fn drop(&mut self) {
            let _ = self.0.send("cancelled");
        }
    }

    #[test]
    fn dropping_the_call_cancels_the_request_on_the_network_runtime() {
        let (tx, rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        let call = offload(async move {
            let _rec = Recorder(tx);
            let _ = started_tx.send(());
            tokio::time::sleep(Duration::from_secs(3600)).await;
        });
        let mut call = Box::pin(call);
        // One poll spawns the task; the reply never comes.
        assert!(call.as_mut().now_or_never().is_none());
        // Wait until the task has really begun on the network runtime. Aborting a task that never
        // ran would drop its captured sender and prove nothing about cancelling a live request.
        started_rx
            .recv_timeout(GUARD)
            .expect("the request task never started");
        assert!(rx.try_recv().is_err(), "still running");
        // Stop: the future is dropped, which aborts the task and so drops the recorder.
        drop(call);
        assert_eq!(
            rx.recv_timeout(GUARD),
            Ok("cancelled"),
            "the request task must be aborted, not left to finish"
        );
    }

    #[test]
    fn a_truncated_reply_retries_with_the_cap_doubled_once() {
        use delu_ai::{Message, ModelRef, ProviderKind, Role};
        let req = |cap: Option<u32>, ceiling: Option<u32>| {
            let mut r = CompletionRequest::new(
                ModelRef {
                    provider: ProviderKind::OpenCodeGo,
                    model: "hy4-flash".into(),
                },
                "rules",
                vec![Message::text(Role::User, "hi")],
            );
            r.max_output_tokens = cap;
            r.truncated_retry_ceiling = ceiling;
            r
        };
        let check_me = delu_ai::CHECK_ME_TRUNCATED_CEILING;
        assert_eq!(
            raised_request(&req(Some(7168), Some(check_me))).and_then(|r| r.max_output_tokens),
            Some(14_336),
            "the Check me cap (1024 + high headroom) doubles toward its ceiling"
        );
        assert_eq!(
            raised_request(&req(Some(10_000), Some(check_me))).and_then(|r| r.max_output_tokens),
            Some(check_me),
            "clamped at the task ceiling, not a generic transport cap"
        );
        assert!(
            raised_request(&req(Some(7168), None)).is_none(),
            "no opt-in (gate, voice titles, relation checks): never raises"
        );
        assert!(
            raised_request(&req(Some(check_me), Some(check_me))).is_none(),
            "already at the ceiling: no retry"
        );
        assert!(
            raised_request(&req(None, Some(check_me))).is_none(),
            "no cap set: nothing to raise"
        );
    }

    #[test]
    fn a_truncated_attempts_usage_joins_the_retry_reply() {
        use delu_ai::{CompletionResponse, Usage};
        let first = Usage {
            input: 2604,
            output: 7168,
            reasoning: 6900,
            ..Usage::default()
        };
        let mut reply = CompletionResponse {
            text: "{}".into(),
            usage: Usage {
                input: 2604,
                output: 10_343,
                reasoning: 9_893,
                ..Usage::default()
            },
            model: "hy4-flash".into(),
        };
        reply = super::with_first_attempt_usage(reply, Some(first));
        assert_eq!(reply.usage.output, 7168 + 10_343, "both attempts billed");
        assert_eq!(reply.usage.input, 2604 * 2, "both inputs billed");
        assert_eq!(reply.usage.reasoning, 6900 + 9_893);
        let untouched = super::with_first_attempt_usage(reply.clone(), None);
        assert_eq!(untouched.usage, reply.usage, "no first attempt: unchanged");
    }

    #[test]
    fn only_the_builtin_key_model_falls_back_to_the_shipped_model() {
        use delu_ai::{Message, ModelRef, ProviderKind, Role, Thinking};
        let req = |provider: ProviderKind, model: &str| {
            let mut r = CompletionRequest::new(
                ModelRef {
                    provider,
                    model: model.into(),
                },
                "rules",
                vec![Message::text(Role::User, "hi")],
            );
            r.thinking = Thinking::High;
            r
        };
        let fb = fallback_request(&req(ProviderKind::OpenCodeGo, delu_ai::GO_DEFAULT_MODEL))
            .expect("the built-in-key model falls back");
        assert_eq!(fb.model.model, delu_ai::GO_DEEPSEEK_MODEL);
        assert_eq!(fb.thinking, Thinking::High, "effort stays as asked");
        assert!(fallback_request(&req(ProviderKind::OpenCodeGo, "kimi-k3")).is_none());
        assert!(
            fallback_request(&req(ProviderKind::OpenRouter, delu_ai::GO_DEFAULT_MODEL)).is_none()
        );
    }

    /// A fake OpenAI-compatible streaming server on loopback: answers after `delay`,
    /// then streams two chunks and finishes. Returns its base URL.
    async fn delayed_stream_server(delay: Duration) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = [0u8; 8192];
            let mut seen = Vec::new();
            loop {
                match sock.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        seen.extend_from_slice(&buf[..n]);
                        if seen.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            tokio::time::sleep(delay).await;
            let chunk = |content: &str, finish: &str, usage: &str| {
                format!(
                    "data: {{\"id\":\"x\",\"object\":\"chat.completion.chunk\",\"created\":0,\"model\":\"test-model\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"{content}\"}},\"finish_reason\":{finish}}}]{usage}}}\n\n"
                )
            };
            let body = format!(
                "{}{}{}data: [DONE]\n\n",
                chunk("Hel", "null", ""),
                chunk("lo", "null", ""),
                chunk(
                    "",
                    "\"stop\"",
                    ",\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2,\"total_tokens\":5}"
                ),
            );
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(body.as_bytes()).await;
            let _ = sock.flush().await;
        });
        format!("http://127.0.0.1:{port}/v1")
    }

    /// What a scripted stream sends in one step.
    #[derive(Clone, Copy)]
    enum Step {
        Reasoning,
        Text(&'static str),
        Stop,
    }

    /// A fake streaming server on loopback that plays `script`: each step waits its delay, then
    /// sends one chunk and flushes, so the client sees the reply arrive over time. The reply ends
    /// with `[DONE]` after the last step. Returns its base URL.
    async fn scripted_stream_server(script: Vec<(Duration, Step)>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = [0u8; 8192];
            let mut seen = Vec::new();
            while let Ok(n) = sock.read(&mut buf).await {
                if n == 0 {
                    return;
                }
                seen.extend_from_slice(&buf[..n]);
                if seen.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let head =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            if sock.write_all(head.as_bytes()).await.is_err() {
                return;
            }
            for (delay, step) in script {
                tokio::time::sleep(delay).await;
                let (delta, finish, usage) = match step {
                    Step::Reasoning => ("{\"reasoning_content\":\"hmm \"}".to_owned(), "null", ""),
                    Step::Text(t) => (format!("{{\"content\":\"{t}\"}}"), "null", ""),
                    Step::Stop => (
                        "{}".to_owned(),
                        "\"stop\"",
                        ",\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2,\"total_tokens\":5}",
                    ),
                };
                let chunk = format!(
                    "data: {{\"id\":\"x\",\"object\":\"chat.completion.chunk\",\"created\":0,\"model\":\"test-model\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{finish}}}]{usage}}}\n\n"
                );
                if sock.write_all(chunk.as_bytes()).await.is_err() || sock.flush().await.is_err() {
                    return;
                }
            }
            let _ = sock.write_all(b"data: [DONE]\n\n").await;
            let _ = sock.flush().await;
        });
        format!("http://127.0.0.1:{port}/v1")
    }

    /// Streams `local_req()` through a client with the given budgets: the events that reached
    /// the sink (reasoning count, text) and the outcome.
    async fn play(
        script: Vec<(Duration, Step)>,
        silence: Duration,
        first_word: Duration,
    ) -> (
        usize,
        String,
        Result<delu_ai::CompletionResponse, delu_ai::LlmError>,
    ) {
        let base = scripted_stream_server(script).await;
        let mut client = local_client(base, silence, Duration::from_secs(10));
        client.first_word = first_word;
        let (mut thoughts, mut text) = (0usize, String::new());
        let mut sink = |e: delu_ai::StreamEvent| match e {
            delu_ai::StreamEvent::Reasoning { .. } => thoughts += 1,
            delu_ai::StreamEvent::Text(t) => text.push_str(&t),
            _ => {}
        };
        let out = bounded(client.complete_stream(local_req(), &mut sink)).await;
        (thoughts, text, out)
    }

    /// Fails a test whose call outlived its budget by far: the server's pace is 5 s, the budgets
    /// are a few hundred ms, so a pass proves the client cut the call off itself.
    async fn bounded<T>(fut: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(3), fut)
            .await
            .expect("the call was cut off at its budget, not at the server's pace")
    }

    const TICK: Duration = Duration::from_millis(80);

    #[tokio::test]
    async fn a_reply_that_keeps_sending_events_outlives_the_silence_budget() {
        // Seven reasoning events 80 ms apart (560 ms in all), then the answer: the whole
        // call is far longer than the 200 ms silence budget, but no gap is.
        let mut script = vec![(TICK, Step::Reasoning); 7];
        script.push((TICK, Step::Text("Hello")));
        script.push((TICK, Step::Stop));
        let (thoughts, text, out) =
            play(script, Duration::from_millis(200), Duration::from_secs(10)).await;
        let reply = out.expect("a reply that keeps arriving is never cut off");
        assert_eq!(thoughts, 7);
        assert_eq!(text, "Hello");
        assert_eq!(reply.text, "Hello");
    }

    #[tokio::test]
    async fn a_model_that_thinks_silently_gets_the_first_word_budget() {
        // 500 ms of nothing (a reasoning model whose thinking is not streamed), well past the
        // 200 ms silence budget, then the answer.
        let script = vec![
            (Duration::from_millis(500), Step::Text("Hello")),
            (TICK, Step::Stop),
        ];
        let (_, text, out) =
            play(script, Duration::from_millis(200), Duration::from_secs(10)).await;
        out.expect("silence before the first word is thinking time, not a stall");
        assert_eq!(text, "Hello");
    }

    #[tokio::test]
    async fn a_reply_that_goes_silent_before_any_word_is_cut_off_at_the_first_word_budget() {
        let script = vec![(Duration::from_secs(5), Step::Text("late"))];
        let (_, text, out) =
            play(script, Duration::from_secs(10), Duration::from_millis(300)).await;
        assert_eq!(text, "");
        assert!(
            matches!(&out, Err(delu_ai::LlmError::Network(m)) if m.contains("timed out")),
            "got {out:?}"
        );
    }

    #[tokio::test]
    async fn a_reply_that_stalls_after_its_first_word_is_cut_off_at_the_silence_budget() {
        let script = vec![
            (TICK, Step::Text("Hel")),
            (Duration::from_secs(5), Step::Text("lo")),
        ];
        let (_, text, out) =
            play(script, Duration::from_millis(200), Duration::from_secs(10)).await;
        assert_eq!(text, "Hel", "what arrived stays");
        assert!(
            matches!(&out, Err(delu_ai::LlmError::Network(m)) if m.contains("timed out")),
            "got {out:?}"
        );
    }

    fn local_client(base: String, timeout: Duration, local_timeout: Duration) -> super::RigClient {
        let auth = super::Auth {
            base_url: Some(base),
            ..super::Auth::default()
        };
        super::RigClient {
            auth,
            timeout,
            local_timeout,
            first_word: Duration::from_secs(10),
            no_schema: std::sync::Arc::default(),
            no_reasoning: std::sync::Arc::default(),
        }
    }

    fn local_req() -> CompletionRequest {
        use delu_ai::{Message, ModelRef, ProviderKind, Role};
        CompletionRequest::new(
            ModelRef {
                provider: ProviderKind::LmStudio,
                model: "test-model".into(),
            },
            "rules",
            vec![Message::text(Role::User, "hi")],
        )
    }

    /// The schema-less retry is local-only, schema-named only, and only
    /// when the schema was actually sent: every cloud kind with a 400 (or
    /// even a schema-named refusal) is never sent a second time for this.
    #[test]
    fn schema_retry_never_fires_for_cloud_or_generic_refusals() {
        use delu_ai::{LlmError, ProviderKind};
        let cloud = [
            ProviderKind::Anthropic,
            ProviderKind::OpenAi,
            ProviderKind::OpenAiChatGpt,
            ProviderKind::Google,
            ProviderKind::OpenRouter,
            ProviderKind::OpenCode,
            ProviderKind::OpenCodeGo,
            ProviderKind::VercelAiGateway,
            ProviderKind::OpenAiCompatible {
                base_url: "https://api.example.com/v1".into(),
            },
        ];
        let refused = [
            LlmError::SchemaRefused,
            LlmError::ProviderRefused { status: 400 },
            LlmError::Unsupported("response_format unsupported".into()),
        ];
        for kind in &cloud {
            let mut req = local_req();
            req.model.provider = kind.clone();
            for e in &refused {
                assert!(!super::schema_retry(&req, true, e), "{kind:?} with {e:?}");
            }
        }
        let local = [
            ProviderKind::Ollama,
            ProviderKind::LmStudio,
            ProviderKind::OpenAiCompatible {
                base_url: "http://127.0.0.1:1234/v1".into(),
            },
        ];
        for kind in local {
            let mut req = local_req();
            req.model.provider = kind.clone();
            assert!(
                super::schema_retry(&req, true, &LlmError::SchemaRefused),
                "{kind:?}"
            );
            assert!(
                !super::schema_retry(&req, true, &LlmError::ProviderRefused { status: 400 }),
                "a bare 400 is not a schema refusal: {kind:?}"
            );
            assert!(
                !super::schema_retry(&req, false, &LlmError::SchemaRefused),
                "never resend a bare request identically: {kind:?}"
            );
        }
    }

    /// A typed loopback server that refuses `response_format` on the
    /// streaming path: the streamed call retries once without it while
    /// nothing was emitted, remembers the address, and the next streamed
    /// call goes straight without it.
    #[tokio::test]
    async fn a_streamed_schema_refusal_retries_once_without_and_remembers() {
        use delu_ai::{LlmClient, Message, ModelRef, ProviderKind, Role};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = format!("http://{addr}/v1");
        let bodies = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = bodies.clone();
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
                if request.contains("response_format") {
                    let payload = r#"{"error":{"message":"response_format is not supported"}}"#;
                    let head = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(payload.as_bytes()).await;
                } else {
                    let body = "data: {\"id\":\"x\",\"object\":\"chat.completion.chunk\",\"created\":0,\"model\":\"test-model\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"{}\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":1,\"total_tokens\":4}}\n\ndata: [DONE]\n\n";
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                }
                let _ = sock.flush().await;
            }
        });
        let client = local_client(
            root.clone(),
            Duration::from_secs(10),
            Duration::from_secs(10),
        );
        let shaped = |client: &super::RigClient| {
            let mut req = CompletionRequest::new(
                ModelRef {
                    provider: ProviderKind::OpenAiCompatible {
                        base_url: root.clone(),
                    },
                    model: "test-model".into(),
                },
                "rules",
                vec![Message::text(Role::User, "hi")],
            );
            req.json_schema = Some(serde_json::json!({"type": "object"}));
            let _ = client;
            req
        };
        let mut sink = |_: delu_ai::StreamEvent| {};
        let first = client.complete_stream(shaped(&client), &mut sink).await;
        let _ = first.expect("streamed retry answers");
        let second = client.complete_stream(shaped(&client), &mut sink).await;
        let _ = second.expect("remembered streamed call answers");
        server.abort();
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 3, "refusal, retry, remembered: {bodies:?}");
        assert!(bodies[0].contains("response_format"), "first offered it");
        assert!(!bodies[1].contains("response_format"), "retry without it");
        assert!(!bodies[2].contains("response_format"), "remembered");
    }

    /// The streamed twin of the reasoning-refusal retry: a loopback server
    /// that refuses `reasoning_effort` on the streaming path is asked once
    /// more without it while nothing was emitted, then remembered.
    #[tokio::test]
    async fn a_streamed_reasoning_refusal_retries_once_without_and_remembers() {
        use delu_ai::{LlmClient, Message, ModelRef, ProviderKind, Role};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = format!("http://{addr}/v1");
        let bodies = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = bodies.clone();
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
                if request.contains("reasoning_effort") {
                    let payload = r#"{"error":{"message":"reasoning_effort is not supported"}}"#;
                    let head = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(payload.as_bytes()).await;
                } else {
                    let body = "data: {\"id\":\"x\",\"object\":\"chat.completion.chunk\",\"created\":0,\"model\":\"test-model\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"{}\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":1,\"total_tokens\":4}}\n\ndata: [DONE]\n\n";
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                }
                let _ = sock.flush().await;
            }
        });
        let client = local_client(
            root.clone(),
            Duration::from_secs(10),
            Duration::from_secs(10),
        );
        let req = || {
            CompletionRequest::new(
                ModelRef {
                    provider: ProviderKind::LmStudio,
                    model: "test-model".into(),
                },
                "rules",
                vec![Message::text(Role::User, "hi")],
            )
        };
        let mut sink = |_: delu_ai::StreamEvent| {};
        let first = client.complete_stream(req(), &mut sink).await;
        let _ = first.expect("streamed reasoning retry answers");
        let second = client.complete_stream(req(), &mut sink).await;
        let _ = second.expect("remembered streamed call answers");
        server.abort();
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 3, "refusal, retry, remembered: {bodies:?}");
        assert!(bodies[0].contains("reasoning_effort"), "first offered it");
        assert!(!bodies[1].contains("reasoning_effort"), "retry without it");
        assert!(!bodies[2].contains("reasoning_effort"), "remembered");
    }

    #[tokio::test]
    async fn a_slow_first_local_answer_gets_the_long_budget() {
        let base = delayed_stream_server(Duration::from_millis(600)).await;
        // Silence budget 100 ms would cut this reply off; the first-word budget must not.
        let client = local_client(base, Duration::from_millis(100), Duration::from_secs(10));
        let mut texts: Vec<String> = Vec::new();
        let mut sink = |e: delu_ai::StreamEvent| {
            if let delu_ai::StreamEvent::Text(t) = e {
                texts.push(t);
            }
        };
        let reply = client
            .complete_stream(local_req(), &mut sink)
            .await
            .expect("slow first local chunk still arrives inside the local budget");
        assert_eq!(reply.text, "Hello");
        assert_eq!(texts.concat(), "Hello");
    }

    #[tokio::test]
    async fn a_local_call_past_its_budget_times_out() {
        let base = delayed_stream_server(Duration::from_millis(600)).await;
        let client = local_client(base, Duration::from_secs(10), Duration::from_millis(100));
        let reply = client.complete(local_req()).await;
        assert!(
            matches!(reply, Err(delu_ai::LlmError::Network(_))),
            "got {reply:?}"
        );
    }
}
