//! [`LlmClient`] over the JS harness.

use delu_ai::{
    CompletionRequest, CompletionResponse, HarnessAuth, LlmClient, LlmError, LlmFuture,
    decode_harness_response, encode_harness_request,
};

use crate::host::JsHost;

/// An [`LlmClient`] that runs every completion through the AI SDK harness. The JSON contract is
/// `packages/ai-harness/README.md`, encoded by [`delu_ai::encode_harness_request`].
#[derive(Debug)]
pub struct JsLlmClient {
    host: JsHost,
    auth: HarnessAuth,
}

impl JsLlmClient {
    /// Wraps a started host. Every request is signed with `auth` (keys come from the caller's
    /// secret store, never the environment).
    #[must_use]
    pub fn new(host: JsHost, auth: HarnessAuth) -> Self {
        Self { host, auth }
    }

    /// Replaces the credential (after an OAuth refresh).
    pub fn set_auth(&mut self, auth: HarnessAuth) {
        self.auth = auth;
    }
}

impl LlmClient for JsLlmClient {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        Box::pin(async move {
            let json = encode_harness_request(&req, &self.auth)?;
            let out = self
                .host
                .run(json)
                .await
                .map_err(|e| LlmError::Network(e.to_string()))?;
            decode_harness_response(&out)
        })
    }
}
