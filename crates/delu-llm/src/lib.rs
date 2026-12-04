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
mod plan;
mod transport;
mod usage;
mod wire;

#[cfg(not(target_family = "wasm"))]
use std::time::Duration;

use delu_ai::{CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture};
use rig::DynModel;
use rig::operation::Completion;
use rig_core as rig;

pub use auth::Auth;
pub use endpoint::{EndpointError, EndpointTrust, check_endpoint};
pub use factory::{
    BearerSource, BoxedClient, DEV_PROVIDER_IDS, SharedBearer, SharedSecrets, client_for,
    client_for_dev_proxy, client_with_bearer, config_for_id, credential_id,
};
pub use fetch_http::FetchHttp;
#[cfg(not(target_family = "wasm"))]
pub use http_port::NativeHttp;

/// Per-call timeout. (Not on wasm: tokio has no timer in the browser; the page's `fetch` and the
/// user's cancel button are the limits there.)
#[cfg(not(target_family = "wasm"))]
const TIMEOUT: Duration = Duration::from_secs(60);

/// An [`LlmClient`] that talks to the providers through rig-core with a fixed [`Auth`].
///
/// Most callers want [`client_for`], which reads the credential from the secret store.
#[derive(Debug, Default)]
pub struct RigClient {
    auth: Auth,
}

impl RigClient {
    /// A client that signs every request with `auth`.
    #[must_use]
    pub fn new(auth: Auth) -> Self {
        Self { auth }
    }

    /// Replaces the credential (after an OAuth refresh).
    pub fn set_auth(&mut self, auth: Auth) {
        self.auth = auth;
    }
}

impl LlmClient for RigClient {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        let built = plan::build(&req, &self.auth);
        Box::pin(async move {
            let built = built?;
            offload(async move {
                let model: DynModel<Completion> = built.model;
                let fut = async {
                    if built.stream {
                        model.stream(built.request)?.finish().await
                    } else {
                        model.call(built.request).await
                    }
                };
                #[cfg(not(target_family = "wasm"))]
                let reply = tokio::time::timeout(TIMEOUT, fut)
                    .await
                    .map_err(|_| LlmError::Network("request timed out".into()))?
                    .map_err(|e| errors::map(&e))?;
                #[cfg(target_family = "wasm")]
                let reply = fut.await.map_err(|e| errors::map(&e))?;
                errors::finish(&reply, &built.usage)
            })
            .await?
        })
    }

    fn complete_stream<'a>(
        &'a self,
        req: CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        self.stream(&req, sink)
    }
}

impl RigClient {
    /// Streams the reply: reads it event by event and reports progress to `sink`, then folds it
    /// into the same result [`LlmClient::complete`] gives (usage included).
    fn stream<'a>(
        &'a self,
        req: &CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> LlmFuture<'a, Result<CompletionResponse, LlmError>> {
        let built = plan::build(req, &self.auth);
        Box::pin(async move {
            let built = built?;
            #[cfg(not(target_family = "wasm"))]
            {
                use futures::StreamExt;
                // The read runs on the network runtime; its events cross a channel to the caller's
                // executor, where the sink is called.
                let (tx, mut rx) = futures::channel::mpsc::unbounded::<delu_ai::StreamEvent>();
                let task = offload(async move {
                    drive(built, move |e| {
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
                done?
            }
            #[cfg(target_family = "wasm")]
            {
                drive(built, sink).await
            }
        })
    }
}

/// Reads one streamed reply, calling `emit` for each fragment. On native a stalled stream (no
/// event for [`TIMEOUT`]) is an error; reasoning arrives as events too, so a long think is not a stall.
async fn drive(
    built: plan::Built,
    mut emit: impl FnMut(delu_ai::StreamEvent),
) -> Result<CompletionResponse, LlmError> {
    use futures::StreamExt;
    use rig_core::streaming::{Item, StreamEvent as Rig};

    let mut stream = built
        .model
        .stream(built.request)
        .map_err(|e| errors::map(&e))?;
    loop {
        #[cfg(not(target_family = "wasm"))]
        let next = tokio::time::timeout(TIMEOUT, stream.next())
            .await
            .map_err(|_| LlmError::Network("the reply stopped arriving".into()))?;
        #[cfg(target_family = "wasm")]
        let next = stream.next().await;
        match next {
            None => break,
            Some(Err(e)) => return Err(errors::map(&e)),
            Some(Ok(Item::Event(Rig::Text { text, .. }))) => emit(delu_ai::StreamEvent::Text(text)),
            Some(Ok(Item::Event(Rig::Reasoning { text, .. }))) => {
                emit(delu_ai::StreamEvent::Reasoning {
                    chars: text.chars().count(),
                });
            }
            Some(Ok(_)) => {}
        }
    }
    let reply = stream.finish().await.map_err(|e| errors::map(&e))?;
    errors::finish(&reply, &built.usage)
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

    use super::offload;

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
}
