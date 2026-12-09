//! The decision gate's host side (Jev, "speak now?") and the call log.
//!
//! The engine in `delu-ai` only reads decision answers; it never makes a call. This module asks
//! the decision endpoint about the settled paragraphs that have not been assessed, records the
//! answers on the engine, and lets the reader tick. Every failure fails open: a block whose
//! assessment failed is let through to the reader (BRIEF 5.2). The call log is a small ring of
//! measurements (tokens, cost, time per call) that `__delu.usageLog()` shows in the web build.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use delu_ai::{DecisionUsage, JevGate, RemoteOutcome, Usage, content_hash};
use delu_ports::SecretValue;

use super::provider::Choice;
use crate::delu_settings::Provider;

/// The host side of one decision gate.
pub(crate) struct Decider {
    pub(crate) gate: Arc<JevGate>,
    pub(crate) key: SecretValue,
    /// Blocks (id, text hash) whose assessment failed: the gate lets them through, and they are not asked again.
    failed: HashSet<(String, u64)>,
    /// A batch is on its way; nothing else is asked until it lands.
    pub(crate) busy: bool,
}

/// Most failed assessments remembered.
const MAX_FAILED: usize = 256;

impl Decider {
    pub(crate) fn failed(&self, id: &str, text: &str) -> bool {
        self.failed.contains(&(id.to_owned(), content_hash(text)))
    }

    pub(crate) fn fail(&mut self, id: &str, text: &str) {
        if self.failed.len() >= MAX_FAILED {
            self.failed.clear();
        }
        self.failed.insert((id.to_owned(), content_hash(text)));
    }
}

/// The decision gate for `choice`, if its provider has one (OpenCode Go, and its dev proxy entry).
pub(crate) fn decider(choice: &Choice) -> Option<Decider> {
    let (url, key) = match choice.provider {
        #[cfg(feature = "dev-proxy")]
        Provider::ProxyOpenCodeGo => (
            format!(
                "{}/opencode-go/systemone/v1/systemone",
                super::provider::proxy_origin()
            ),
            SecretValue::new("dev-proxy"),
        ),
        Provider::OpenCodeGo => (
            JevGate::default().url,
            choice.key.clone().filter(|k| !k.expose().is_empty())?,
        ),
        _ => return None,
    };
    let gate = JevGate {
        url,
        ..JevGate::default()
    };
    Some(Decider {
        gate: Arc::new(gate),
        key,
        failed: HashSet::new(),
        busy: false,
    })
}

/// One assessed block, ready to be recorded.
pub(crate) struct Assessed {
    pub(crate) block_id: delu_ai::BlockId,
    pub(crate) text: String,
    pub(crate) outcome: RemoteOutcome,
    pub(crate) usage: Option<DecisionUsage>,
    pub(crate) ms: u64,
}

/// A decision usage as the ledger counts it (input tokens only; the endpoint generates none).
pub(crate) fn as_usage(u: &DecisionUsage) -> Usage {
    Usage {
        input: u32::try_from(u.input_tokens).unwrap_or(u32::MAX),
        ..Usage::default()
    }
}

/// One measured call.
#[derive(Clone, Debug)]
#[cfg_attr(
    not(target_family = "wasm"),
    expect(
        dead_code,
        reason = "web-only: the browser logs call metrics to its console from these fields"
    )
)]
pub(crate) struct Call {
    pub(crate) at_ms: u64,
    pub(crate) task: &'static str,
    pub(crate) model: String,
    pub(crate) ms: u64,
    pub(crate) usage: Usage,
    pub(crate) cost_micro: u64,
    pub(crate) error: Option<String>,
}

/// The most calls kept.
const MAX_CALLS: usize = 200;

thread_local! {
    static LOG: RefCell<Vec<Call>> = const { RefCell::new(Vec::new()) };
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = console, js_name = log)]
    fn console_log(s: &str);
}

/// Adds a call to the ring (the oldest goes first). The web build also prints it to the console
/// as `delu-usage {...}`, for the live-AI measurements.
pub(crate) fn log_call(call: Call) {
    #[cfg(target_family = "wasm")]
    console_log(&format!(
        "delu-usage {}",
        serde_json::json!({
            "at": call.at_ms, "task": call.task, "model": call.model, "ms": call.ms,
            "input": call.usage.input, "cache_read": call.usage.cache_read, "cache_write": call.usage.cache_write,
            "output": call.usage.output, "reasoning": call.usage.reasoning, "cost_micro_usd": call.cost_micro, "error": call.error,
        })
    ));
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        if l.len() >= MAX_CALLS {
            l.remove(0);
        }
        l.push(call);
    });
}

/// The log as JSON, for the browser's `__delu.usageLog()` debug API.
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
pub(crate) fn log_json() -> String {
    LOG.with(|l| {
        let rows: Vec<_> = l
            .borrow()
            .iter()
            .map(|c| serde_json::json!({
                "at": c.at_ms, "task": c.task, "model": c.model, "ms": c.ms,
                "input": c.usage.input, "cache_read": c.usage.cache_read, "cache_write": c.usage.cache_write,
                "output": c.usage.output, "reasoning": c.usage.reasoning, "cost_micro_usd": c.cost_micro, "error": c.error,
            }))
            .collect();
        serde_json::Value::Array(rows).to_string()
    })
}
