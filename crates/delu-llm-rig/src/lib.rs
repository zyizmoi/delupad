//! SPIKE: [`delu_ai::LlmClient`] over rig-core 0.47 (see docs/research/research-harness-spike.md).
//!
//! The same contract as the AI SDK path (`delu-js-host`): a [`CompletionRequest`] plus a
//! [`HarnessAuth`] in, a [`CompletionResponse`] or an [`LlmError`] out. Nothing here reads the
//! environment; keys come from the caller.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: provider names (ChatGPT, OpenRouter, OpenCode) appear in most doc lines; same stance as delu-ai.
#![allow(clippy::doc_markdown)]
// Reason: costs and retry waits are small non-negative numbers (rounded dollars or seconds to micro-USD or ms).
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod errors;
mod http;
mod plan;

#[cfg(not(target_family = "wasm"))]
use std::time::Duration;

use delu_ai::{
    CompletionRequest, CompletionResponse, HarnessAuth, LlmClient, LlmError, LlmFuture, Usage,
};
use rig::DynModel;
use rig::operation::Completion;
use rig_core as rig;

pub use http::HeaderHttp;
pub use plan::{Built, build};

/// Per-call timeout, the same default as the JS host. (Not on wasm: tokio has no timer in the
/// browser; the page's `fetch` and the user's cancel button are the limits there.)
#[cfg(not(target_family = "wasm"))]
const TIMEOUT: Duration = Duration::from_secs(60);

/// An [`LlmClient`] that talks to the providers through rig-core.
#[derive(Debug, Default)]
pub struct RigClient {
    auth: HarnessAuth,
}

impl RigClient {
    /// A client that signs every request with `auth`.
    #[must_use]
    pub fn new(auth: HarnessAuth) -> Self {
        Self { auth }
    }

    /// Replaces the credential (after an OAuth refresh).
    pub fn set_auth(&mut self, auth: HarnessAuth) {
        self.auth = auth;
    }
}

impl LlmClient for RigClient {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        let built = build(&req, &self.auth);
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
            errors::finish(&reply, &built.breakpoints, built.reports_cost)
        })
    }
}

pub(crate) fn usage_from(
    u: &rig::completion::Usage,
    breakpoints: &[delu_ai::CacheTtl],
    reported_cost: bool,
) -> Usage {
    let total = u32::try_from(u.input_tokens.unwrap_or(0)).unwrap_or(u32::MAX);
    let read = u32::try_from(u.cached_input_tokens.unwrap_or(0)).unwrap_or(u32::MAX);
    let write = u32::try_from(u.cache_creation_input_tokens.unwrap_or(0)).unwrap_or(u32::MAX);
    let output = u32::try_from(u.output_tokens.unwrap_or(0)).unwrap_or(u32::MAX);
    let reasoning = u32::try_from(u.reasoning_tokens.unwrap_or(0)).unwrap_or(u32::MAX);
    // rig reports the whole prompt in `input_tokens`; ours is only the uncached part.
    let input = total.saturating_sub(read.saturating_add(write));
    // rig has no 1h/5m split of cache writes: derive it from the TTLs we asked for.
    let write_1h = if write > 0
        && !breakpoints.is_empty()
        && breakpoints.iter().all(|t| *t == delu_ai::CacheTtl::OneHour)
    {
        write
    } else {
        0
    };
    Usage {
        input,
        cache_read: read,
        cache_write: write,
        cache_write_1h: write_1h,
        output,
        reasoning: reasoning.min(output),
        // rig also prices replies from its own model catalog; only a provider-reported cost
        // (OpenRouter) is ours to record as `reported_cost`.
        reported_cost: if reported_cost {
            u.cost
                .as_ref()
                .map(|c| delu_ai::MicroUsd((c.total * 1_000_000.0).round() as u64))
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rig_totals_are_split_into_our_disjoint_fields() {
        let u = rig::completion::Usage::new()
            .input_tokens(5000)
            .cached_input_tokens(4000)
            .cache_creation_input_tokens(300)
            .output_tokens(20)
            .reasoning_tokens(99);
        let ours = usage_from(&u, &[delu_ai::CacheTtl::OneHour], false);
        assert_eq!(
            (
                ours.input,
                ours.cache_read,
                ours.cache_write,
                ours.cache_write_1h
            ),
            (700, 4000, 300, 300)
        );
        assert_eq!(ours.reasoning, 20, "reasoning is capped by output");
        assert_eq!(ours.total_input(), 5000);
        let mixed = usage_from(
            &u,
            &[delu_ai::CacheTtl::OneHour, delu_ai::CacheTtl::FiveMinutes],
            false,
        );
        assert_eq!(mixed.cache_write_1h, 0);
    }

    #[test]
    fn nothing_reported_is_zero_and_never_underflows() {
        let u = rig::completion::Usage::new().cached_input_tokens(10);
        assert_eq!(usage_from(&u, &[], false).input, 0);
        assert_eq!(
            usage_from(&rig::completion::Usage::new(), &[], true).reported_cost,
            None
        );
    }
}
