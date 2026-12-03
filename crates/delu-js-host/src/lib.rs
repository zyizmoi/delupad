//! Native host for the Vercel AI SDK harness.
//!
//! The AI SDK (TypeScript) is the single AI harness on every platform. In the browser it
//! runs in the page. Natively this crate embeds `QuickJS` ([`rquickjs`]) on a dedicated
//! thread, loads the bundled harness plus a small set of web polyfills, injects a `fetch`
//! backed by [`delu_ports::HttpClient`], and exposes the harness through
//! [`delu_ai::LlmClient`].
//!
//! The crate is empty on `wasm32`.
#![cfg(not(target_arch = "wasm32"))]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod bridge;
mod client;
mod error;
mod host;
mod protocol;
#[cfg(feature = "reqwest")]
mod reqwest_client;

pub use client::{Endpoint, JsLlmClient};
pub use error::JsHostError;
pub use host::{HostConfig, JsHost};
#[cfg(feature = "reqwest")]
pub use reqwest_client::ReqwestClient;

/// Web polyfills (streams, URL, `TextEncoder`, `AbortController`, timers, crypto, fetch shell).
pub const POLYFILLS_JS: &str = include_str!("../js/polyfills.js");
