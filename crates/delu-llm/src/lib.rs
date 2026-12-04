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
//! let client = delu_llm::client_for(&config, secrets)?;
//! # let _ = client;
//! # Ok::<(), delu_ai::ConfigError>(())
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: provider names (ChatGPT, OpenRouter, OpenCode) appear in most doc lines; same stance as delu-ai.
#![allow(clippy::doc_markdown)]

mod auth;
mod errors;
mod factory;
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
pub use factory::{SharedSecrets, client_for, credential_id};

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
    }
}
