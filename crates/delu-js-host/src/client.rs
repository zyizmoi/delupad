//! [`LlmClient`] over the JS harness.

use std::fmt;

use delu_ai::{CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture};

use crate::host::JsHost;
use crate::protocol;

/// Where a provider lives and how to authenticate. `Debug` hides the key.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Endpoint {
    /// Base URL override (local servers, proxies, tests). `None` uses the SDK default.
    pub base_url: Option<String>,
    /// API key supplied by the caller (from the secret store); never read from the environment.
    pub api_key: Option<String>,
}

impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// An [`LlmClient`] that runs every completion through the AI SDK harness.
#[derive(Debug)]
pub struct JsLlmClient {
    host: JsHost,
    endpoint: Endpoint,
    stream: bool,
}

impl JsLlmClient {
    /// Wraps a started host. All requests use `endpoint`.
    #[must_use]
    pub fn new(host: JsHost, endpoint: Endpoint) -> Self {
        Self {
            host,
            endpoint,
            stream: false,
        }
    }

    /// Ask the harness to use `streamText` internally (same result, incremental parsing).
    #[must_use]
    pub fn streaming(mut self, on: bool) -> Self {
        self.stream = on;
        self
    }
}

impl LlmClient for JsLlmClient {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        Box::pin(async move {
            let json = protocol::encode(&req, &self.endpoint, self.stream)?;
            let out = self.host.run(json).await?;
            protocol::decode(&out)
        })
    }
}
