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

use super::provider::{Choice, KeySource};
use crate::delu_settings::{Provider, Secrets};
use delu_ai::{DecisionUsage, JevGate, RemoteOutcome, Usage, content_hash};

/// The host side of one decision gate.
pub(crate) struct Decider {
    pub(crate) gate: Arc<JevGate>,
    /// Where the gate's key comes from. It is read when a batch is about to be asked, never
    /// while the gate is built.
    pub(crate) key: GateKey,
    /// Blocks (id, text hash) whose assessment failed: the gate lets them through, and they are not asked again.
    failed: HashSet<(String, u64)>,
    /// A batch is on its way; nothing else is asked until it lands.
    pub(crate) busy: bool,
    /// Until when the gate's plan limit was refused: while it lies ahead,
    /// no block is asked (the reader runs fail-open without it). Set only
    /// for limit refusals; timeouts and 5xx ask again next paragraph.
    refused_until: Option<u64>,
}

/// When the gate may be asked again after a failure described by `why` at
/// `now_ms`: the provider's named reset (or retry-after) for limit
/// refusals, else one hour. The shared parser in `delu_reader` decides
/// from the real status the endpoint stamped, never a bare "429" in text.
pub(crate) fn gate_reset_ms(why: &str, now_ms: u64) -> Option<u64> {
    delu_reader::gate_refusal_until(why, now_ms)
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

    /// True while a remembered limit refusal is still ahead: ask nothing.
    pub(crate) fn refused(&self, now_ms: u64) -> bool {
        self.refused_until.is_some_and(|t| t > now_ms)
    }

    /// The remembered refusal instant, if any (persisted by the host).
    pub(crate) fn refused_until(&self) -> Option<u64> {
        self.refused_until
    }

    /// Restores a remembered refusal (the host's device-local record).
    pub(crate) fn set_refused_until(&mut self, until: Option<u64>) {
        self.refused_until = until;
    }

    /// Remembers a limit refusal (see [`gate_reset_ms`]); other failures
    /// leave the gate asked again for the next paragraph.
    pub(crate) fn refuse(&mut self, why: &str, now_ms: u64) {
        if let Some(until) = gate_reset_ms(why, now_ms) {
            self.refused_until = Some(until);
        }
    }
}

/// The key the decision gate sends: the dev proxy's placeholder, or the choice's own key read
/// from the store when a batch goes out.
#[derive(Clone)]
pub(crate) enum GateKey {
    /// A fixed placeholder that is not a secret (the dev proxy discards it).
    #[cfg(feature = "dev-proxy")]
    Fixed(delu_ports::SecretValue),
    /// The choice's key, asked of the store at the request.
    Stored(KeySource),
}

impl GateKey {
    /// [`Self::get`] on the background executor, so a keychain that prompts never freezes the
    /// window. The web has no keychain (its store is memory) and no threads: it reads in place.
    pub(crate) async fn get_in_background(
        &self,
        executor: &gpui::BackgroundExecutor,
    ) -> Result<Option<delu_ports::SecretValue>, delu_ports::PortError> {
        #[cfg(not(target_family = "wasm"))]
        {
            let this = self.clone();
            executor.spawn(async move { this.get().await }).await
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = executor;
            self.get().await
        }
    }

    /// The key to send now: `Ok(None)` when there is none to send (the gate then fails open),
    /// `Err` when the key store did not answer (the person refused the system prompt): the
    /// gate then raises the same stop a request would, and nothing asks again by itself.
    ///
    /// Runs on the background executor: the keychain call is synchronous and may sit behind a
    /// system prompt, which must not freeze the window.
    pub(crate) async fn get(
        &self,
    ) -> Result<Option<delu_ports::SecretValue>, delu_ports::PortError> {
        match self {
            #[cfg(feature = "dev-proxy")]
            GateKey::Fixed(k) => Ok(Some(k.clone())),
            GateKey::Stored(source) => source.key().await,
        }
    }
}

/// The decision gate for `choice`, if its provider has one (OpenCode Go, and its dev proxy entry).
pub(crate) fn decider(choice: &Choice, secrets: &Secrets) -> Option<Decider> {
    let (url, key) = match choice.provider {
        #[cfg(feature = "dev-proxy")]
        Provider::ProxyOpenCodeGo => (
            format!(
                "{}/opencode-go/systemone/v1/systemone",
                super::provider::proxy_origin()
            ),
            GateKey::Fixed(delu_ports::SecretValue::new("dev-proxy")),
        ),
        Provider::OpenCodeGo if choice.keyed => (
            JevGate::default().url,
            GateKey::Stored(KeySource::for_choice(secrets, choice)),
        ),
        // The alpha built-in form runs on the owner's Go key, which the Jev gate takes.
        Provider::OpenCode if choice.builtin_key && choice.keyed => (
            JevGate::default().url,
            GateKey::Stored(KeySource::for_choice(secrets, choice)),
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
        refused_until: None,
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
pub(crate) struct Call {
    pub(crate) at_ms: u64,
    pub(crate) task: &'static str,
    pub(crate) model: String,
    pub(crate) ms: u64,
    pub(crate) first_card_ms: Option<u64>,
    pub(crate) usage: Usage,
    pub(crate) cost_micro: u64,
    pub(crate) error: Option<String>,
}

fn call_json(c: &Call) -> serde_json::Value {
    serde_json::json!({
        "at": c.at_ms, "task": c.task, "model": c.model, "ms": c.ms,
        "first_card_ms": c.first_card_ms,
        "input": c.usage.input, "cache_read": c.usage.cache_read, "cache_write": c.usage.cache_write,
        "output": c.usage.output, "reasoning": c.usage.reasoning, "cost_micro_usd": c.cost_micro, "error": c.error,
    })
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

/// Counts of cards a reply lost on the way to the note (no note text, no
/// quotes): how many the checks dropped, how many passed validation, how
/// many of those could not be anchored, and how many were stored. Printed
/// as `delu-drops {...}` beside the usage lines.
pub(crate) fn log_drops(
    task: &'static str,
    model: &str,
    validated: usize,
    unlocated: usize,
    stored: usize,
    drops: &delu_ai::DropCounts,
) {
    let reasons: serde_json::Map<String, serde_json::Value> = drops
        .iter()
        .map(|(k, n)| ((*k).to_owned(), serde_json::json!(n)))
        .collect();
    let line = format!(
        "delu-drops {}",
        serde_json::json!({
            "at": super::clock::now_ms(), "task": task, "model": model,
            "validated": validated, "unlocated": unlocated, "stored": stored,
            "drops": reasons,
        })
    );
    #[cfg(target_family = "wasm")]
    console_log(&line);
    #[cfg(not(target_family = "wasm"))]
    eprintln!("{line}");
}

/// Adds a call to the ring. The web build prints it to the console and the native build to logcat
/// as `delu-usage {...}`, for live-AI measurements on both platforms.
pub(crate) fn log_call(call: Call) {
    let line = format!("delu-usage {}", call_json(&call));
    #[cfg(target_family = "wasm")]
    console_log(&line);
    #[cfg(not(target_family = "wasm"))]
    eprintln!("{line}");
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        if l.len() >= MAX_CALLS {
            l.remove(0);
        }
        l.push(call);
    });
}

/// The newest logged call (tests).
#[cfg(test)]
pub(crate) fn last_call_for_test() -> Option<Call> {
    LOG.with(|l| l.borrow().last().cloned())
}

/// The log as JSON, for the browser's `__delu.usageLog()` debug API.
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
pub(crate) fn log_json() -> String {
    LOG.with(|l| {
        let rows: Vec<_> = l.borrow().iter().map(call_json).collect();
        serde_json::Value::Array(rows).to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_refusal_is_remembered_until_its_reset() {
        let now = 1_800_000_000_000_u64;
        // Epoch in the body wins.
        assert_eq!(
            gate_reset_ms(
                "decision model returned status 429 {\"resets_at\":1893456000}",
                now
            ),
            Some(1_893_456_000_000)
        );
        // Retry-after seconds from the endpoint.
        assert_eq!(
            gate_reset_ms("decision model returned status 429 retry_after=3600 ", now),
            Some(now + 3_600_000)
        );
        // Retry-after-ms.
        assert_eq!(
            gate_reset_ms(
                "decision model returned status 429 retry_after_ms=90000 ",
                now
            ),
            Some(now + 90_000)
        );
        // A limit with no readable reset may be tried again in an hour.
        assert_eq!(
            gate_reset_ms("decision model returned status 429 GoUsageLimitError", now),
            Some(now + 3_600_000)
        );
        // A 500 whose body mentions 429 is not a refusal.
        assert_eq!(
            gate_reset_ms("decision model returned status 500 body 429 quota", now),
            None
        );
        // A past named reset falls back to the hour, never to `now`.
        assert_eq!(
            gate_reset_ms(
                "decision model returned status 429 {\"resets_at\":1700000000}",
                now
            ),
            Some(now + 3_600_000)
        );
        // Ordinary failures never stop the gate.
        assert_eq!(gate_reset_ms("decision model timed out", now), None);
        assert_eq!(
            gate_reset_ms("decision model returned status 500", now),
            None
        );
        assert_eq!(
            gate_reset_ms("unreadable answer: no answers in reply", now),
            None
        );
    }

    #[test]
    fn the_usage_line_carries_first_card_and_reasoning() {
        let call = Call {
            at_ms: 9,
            task: "check_me",
            model: "mock".into(),
            ms: 4_000,
            first_card_ms: Some(1_234),
            usage: Usage {
                reasoning: 7,
                ..Usage::default()
            },
            cost_micro: 3,
            error: None,
        };
        let line = call_json(&call);
        assert_eq!(line["first_card_ms"], 1_234);
        assert_eq!(line["reasoning"], 7);
        assert!(line.to_string().contains("\"task\":\"check_me\""));
    }
}
