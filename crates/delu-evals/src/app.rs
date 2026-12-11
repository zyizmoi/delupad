//! Eval parity with the app: the decision gate and the app's own post-processing.
//!
//! A plain eval sends every paragraph to the reader with every kind and scores the raw reply. The
//! app does not: the decision gate ([`JevGate`](delu_ai::JevGate)) picks which paragraphs and
//! which kinds go on, steelman never runs automatically, `contradiction` is added when an earlier
//! note was retrieved, and the reply goes through [`delu_ai::try_process_response`] with the
//! automatic limits (one card per paragraph, a confidence floor, the model's severity cut-off).
//! [`AppPolicy`] switches that on, and a [`SignalSource`] supplies the gate's answers: a live or
//! recorded decision model, in this module [`JevSignals`] over any `HttpClient`, with
//! [`JevRecorder`] and [`JevReplay`] to record and replay its answers as cassettes keyed by the
//! request hash (the credential header is not part of the key).

use std::collections::HashMap;
use std::sync::Mutex;

use delu_ai::{Confidence, DecisionUsage, JevGate, LlmFuture, MicroUsd, RemoteSignals, Severity};
use delu_ports::{HttpClient, HttpRequest, HttpResponse, PortError, PortFuture, SecretValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cassette::find_secret_marker;
use crate::dataset::Case;
use crate::runner::Budget;

/// The limits an automatic run applies in the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppPolicy {
    /// Lowest confidence shown.
    pub min_confidence: Confidence,
    /// Lowest severity shown: the model's cut-off (`TierModel::min_severity_auto`).
    pub min_severity: Severity,
    /// Cards kept per paragraph.
    pub cap_per_block: usize,
}

impl Default for AppPolicy {
    /// What the app does by default: one card per paragraph, confidence Medium or better, every
    /// severity.
    fn default() -> Self {
        Self {
            min_confidence: Confidence::Medium,
            min_severity: Severity::Minor,
            cap_per_block: 1,
        }
    }
}

/// Where the gate's signals for a paragraph come from.
pub trait SignalSource {
    /// The decision model's answer for `case`, or why there is none (the gate then fails open).
    fn signals<'a>(&'a self, case: &'a Case) -> LlmFuture<'a, Result<RemoteSignals, String>>;
}

/// The note title sent with each paragraph; the eval has no real notes.
const TITLE: &str = "Notes";

/// A decision model over HTTP (live, recorded or replayed).
pub struct JevSignals<H> {
    gate: JevGate,
    http: H,
    key: SecretValue,
    spent: Mutex<(usize, f64)>,
    /// The run's spend cap, when the decision calls cost money.
    budget: Option<Budget>,
}

impl<H> JevSignals<H> {
    /// Asks the decision model through `http`, signed with `key`.
    pub fn new(http: H, key: SecretValue) -> Self {
        Self {
            gate: JevGate::default(),
            http,
            key,
            spent: Mutex::new((0, 0.0)),
            budget: None,
        }
    }

    /// Charges every decision call to `budget` (shared with the reader's calls) and makes no
    /// call once it is reached. Use it whenever the decision client is live.
    #[must_use]
    pub fn with_budget(mut self, budget: Budget) -> Self {
        self.budget = Some(budget);
        self
    }

    /// Calls made and their list price in US dollars.
    pub fn spent(&self) -> (usize, f64) {
        *self
            .spent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl<H: HttpClient + Sync> SignalSource for JevSignals<H> {
    fn signals<'a>(&'a self, case: &'a Case) -> LlmFuture<'a, Result<RemoteSignals, String>> {
        Box::pin(async move {
            if self.budget.as_ref().is_some_and(Budget::reached) {
                return Err("spend cap reached".to_owned());
            }
            let req = self
                .gate
                .build_request(&case.paragraph().text, TITLE, &self.key);
            let resp = self.http.send(req).await.map_err(|e| e.to_string())?;
            let usage = DecisionUsage::from_response(&resp);
            let mut spent = self
                .spent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            spent.0 += 1;
            spent.1 += usage.map_or(0.0, |u| u.list_cost_usd);
            drop(spent);
            if let Some(b) = &self.budget {
                b.charge(decision_cost(resp.is_success(), usage, b.cap()));
            }
            JevGate::parse_response(&resp)
        })
    }
}

/// What one decision call costs against the cap. A successful reply with no usage block counts
/// as the whole cap, so the run stops rather than spend blind; a failed call costs nothing.
fn decision_cost(success: bool, usage: Option<DecisionUsage>, cap: MicroUsd) -> MicroUsd {
    match (success, usage) {
        (false, _) => MicroUsd(0),
        (true, None) => cap,
        // Reason: a list price in dollars, never negative in practice; the cast saturates.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (true, Some(u)) => MicroUsd((u.list_cost_usd.max(0.0) * 1_000_000.0).ceil() as u64),
    }
}

/// The key of a decision request: the SHA-256 of its URL and body, in lowercase hex. The headers
/// (the credential among them) are not part of it, so a cassette does not depend on the key used
/// to record it.
#[must_use]
pub fn http_key(req: &HttpRequest) -> String {
    use std::fmt::Write as _;
    let mut h = Sha256::new();
    h.update(req.url.as_bytes());
    h.update([0]);
    h.update(&req.body);
    h.finalize()
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// The cassette format version of a decision answer.
pub const JEV_CASSETTE_VERSION: u32 = 1;

/// One recorded decision answer: the request hash and the reply, no credentials.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JevCassette {
    /// [`JEV_CASSETTE_VERSION`].
    pub version: u32,
    /// The request key ([`http_key`]), also the file name.
    pub key: String,
    /// HTTP status of the reply.
    pub status: u16,
    /// The reply body.
    pub body: String,
}

impl JevCassette {
    /// The file name, `<key>.json`.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}.json", self.key)
    }

    /// Pretty JSON with a trailing newline.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).unwrap_or_default();
        s.push('\n');
        s
    }
}

type JevSink<'a> = Box<dyn Fn(&JevCassette) -> Result<(), String> + Send + Sync + 'a>;

/// Wraps an `HttpClient` and records every successful reply through a sink.
pub struct JevRecorder<'a, H: ?Sized> {
    inner: &'a H,
    sink: JevSink<'a>,
}

impl<'a, H: ?Sized> JevRecorder<'a, H> {
    /// Records the replies of `inner` through `sink`.
    pub fn new(
        inner: &'a H,
        sink: impl Fn(&JevCassette) -> Result<(), String> + Send + Sync + 'a,
    ) -> Self {
        Self {
            inner,
            sink: Box::new(sink),
        }
    }
}

impl<H: HttpClient + Sync + ?Sized> HttpClient for JevRecorder<'_, H> {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        Box::pin(async move {
            let key = http_key(&request);
            let resp = self.inner.send(request).await?;
            if resp.is_success() {
                let entry = JevCassette {
                    version: JEV_CASSETTE_VERSION,
                    key,
                    status: resp.status,
                    body: resp.text(),
                };
                if let Some(m) = find_secret_marker(&entry.to_json()) {
                    return Err(PortError::Io(format!("refusing to record \"{m}\"")));
                }
                (self.sink)(&entry).map_err(PortError::Io)?;
            }
            Ok(resp)
        })
    }
}

/// An `HttpClient` that answers from recorded decision cassettes and never touches the network.
#[derive(Clone, Debug, Default)]
pub struct JevReplay {
    entries: HashMap<String, JevCassette>,
}

impl JevReplay {
    /// Loads cassettes from their JSON text.
    ///
    /// # Errors
    /// A description of the first cassette that is not valid.
    pub fn from_jsons<'a>(texts: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut entries = HashMap::new();
        for t in texts {
            let c: JevCassette = serde_json::from_str(t).map_err(|e| e.to_string())?;
            if c.version != JEV_CASSETTE_VERSION {
                return Err(format!("a decision cassette has version {}", c.version));
            }
            entries.insert(c.key.clone(), c);
        }
        Ok(Self { entries })
    }

    /// Number of cassettes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl HttpClient for JevReplay {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let key = http_key(&request);
        let found = self.entries.get(&key).cloned();
        Box::pin(async move {
            let c = found
                .ok_or_else(|| PortError::Io(format!("no decision cassette for request {key}")))?;
            Ok(HttpResponse {
                status: c.status,
                headers: Vec::new(),
                body: c.body.into_bytes(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use delu_ports::HttpMethod;
    use futures::executor::block_on;

    use super::*;

    fn request(secret: &str) -> HttpRequest {
        HttpRequest::new(HttpMethod::Post, "https://x.test/systemone")
            .header("authorization", format!("Bearer {secret}"))
            .body(b"{}".to_vec())
    }

    struct Fixed;

    impl HttpClient for Fixed {
        fn send(&self, _: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            Box::pin(async {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: br#"{"answers":{"has_argumentative_claim":{"type":"noul","noul":0.9}}}"#
                        .to_vec(),
                })
            })
        }
    }

    struct Priced(std::sync::atomic::AtomicUsize);

    impl HttpClient for Priced {
        fn send(&self, _: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Box::pin(async {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: br#"{"answers":{"has_argumentative_claim":{"type":"noul","noul":0.9}},"usage":{"input_tokens":369,"output_tokens":58,"opencode":{"list_cost":1.0e-5}}}"#
                        .to_vec(),
                })
            })
        }
    }

    fn case() -> Case {
        let p = r#"{"id":"a","category":"clean","split":"dev","text":"A plain note."}"#;
        crate::Dataset::from_jsonl(p, r#"{"id":"a"}"#)
            .unwrap()
            .cases()[0]
            .clone()
    }

    #[test]
    fn live_decision_calls_charge_the_budget_and_stop_at_the_cap() {
        let budget = Budget::decision_only(MicroUsd(10));
        let s =
            JevSignals::new(Priced(0.into()), SecretValue::new("k")).with_budget(budget.clone());
        let c = case();
        assert!(block_on(s.signals(&c)).is_ok());
        assert_eq!(budget.spent(), MicroUsd(10), "the list price is charged");
        assert!(block_on(s.signals(&c)).is_err(), "no call past the cap");
        assert_eq!(s.http.0.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[test]
    fn a_decision_reply_without_usage_counts_as_the_whole_cap() {
        let budget = Budget::decision_only(MicroUsd(1_000));
        let s = JevSignals::new(Fixed, SecretValue::new("k")).with_budget(budget.clone());
        let _ = block_on(s.signals(&case()));
        assert!(budget.reached());
    }

    #[test]
    fn the_key_ignores_the_credential_and_a_recording_replays() {
        assert_eq!(http_key(&request("one")), http_key(&request("two")));
        assert_ne!(
            http_key(&request("one")),
            http_key(
                &HttpRequest::new(HttpMethod::Post, "https://x.test/other").body(b"{}".to_vec())
            )
        );
        let saved = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&saved);
        let rec = JevRecorder::new(&Fixed, move |c: &JevCassette| {
            sink.lock().map_err(|e| e.to_string())?.push(c.to_json());
            Ok(())
        });
        let live = block_on(rec.send(request("secret-key"))).unwrap();
        let jsons = saved.lock().unwrap().clone();
        assert_eq!(jsons.len(), 1);
        assert!(
            !jsons[0].contains("secret-key"),
            "no credential in a cassette"
        );
        let replay = JevReplay::from_jsons(jsons.iter().map(String::as_str)).unwrap();
        assert_eq!(
            block_on(replay.send(request("another"))).unwrap().body,
            live.body
        );
        assert!(
            block_on(replay.send(HttpRequest::new(HttpMethod::Post, "https://y.test"))).is_err()
        );
    }
}
