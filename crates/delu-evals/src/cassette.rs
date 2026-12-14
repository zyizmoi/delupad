//! Cassettes: recorded replies, so reruns and CI are offline and free.
//!
//! A cassette is one JSON document per request, named by the request's key (the SHA-256 of the
//! request as JSON). It holds the reply text, the token usage and the model name, and **nothing
//! else**: no request headers, no credentials, no prompt. The request is rebuilt from the dataset on
//! replay and looked up by its key, so a changed prompt, model or setting misses (and says so)
//! instead of replaying a stale reply.
//!
//! This module is pure: it keeps entries in memory and hands them to a sink the caller supplies, so
//! it builds for `wasm32`. The `delu-evals` binary writes them to a folder and reads them back.
//!
//! ```
//! use delu_ai::{LlmClient, MockLlm, ModelRef, ProviderKind};
//! use delu_evals::{Cassette, Recorder, Replay};
//! use futures::executor::block_on;
//! use std::sync::{Arc, Mutex};
//!
//! let model = ModelRef { provider: ProviderKind::Anthropic, model: "m".into() };
//! let request = delu_ai::CompletionRequest::new(model, "rules", vec![]);
//!
//! let saved = Arc::new(Mutex::new(Vec::new()));
//! let sink = Arc::clone(&saved);
//! let live = MockLlm::with_responses(["{\"annotations\":[],\"nothing_to_flag\":true}"]);
//! let recorder = Recorder::new(&live, move |e: &Cassette| {
//!     sink.lock().map_err(|e| e.to_string())?.push(e.to_json());
//!     Ok(())
//! });
//! let first = block_on(recorder.complete(request.clone()))?;
//!
//! let replay = Replay::from_jsons(saved.lock().unwrap().iter().map(String::as_str))?;
//! assert_eq!(block_on(replay.complete(request))?, first);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::HashMap;
use std::fmt::Write as _;

use delu_ai::{CompletionRequest, CompletionResponse, LlmClient, LlmError, LlmFuture, Usage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The cassette file format version.
pub const CASSETTE_VERSION: u32 = 1;

/// Things that must never be in a cassette: the names of credential headers and the usual key
/// prefixes. Matched without regard to case. A cassette holds only a reply, so a hit means a model
/// or a bug put a credential where it does not belong, and the recording is refused.
const SECRET_MARKERS: [&str; 8] = [
    "authorization",
    "x-api-key",
    "x-goog-api-key",
    "api-key:",
    "bearer ",
    "sk-ant-",
    "sk-or-",
    "sk-proj-",
];

/// The first credential-like marker in `text`, if any. Used by the recorder and by the tests that
/// scan cassette folders.
///
/// ```
/// assert_eq!(delu_evals::find_secret_marker("X-Api-Key: abc"), Some("x-api-key"));
/// assert_eq!(delu_evals::find_secret_marker("a plain reply"), None);
/// ```
#[must_use]
pub fn find_secret_marker(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    SECRET_MARKERS.into_iter().find(|m| lower.contains(m))
}

/// One recorded reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cassette {
    /// Format version ([`CASSETTE_VERSION`]).
    pub version: u32,
    /// The request key, which is also the file's name (without `.json`).
    pub key: String,
    /// The model the reply came from, as `provider/name`. For people reading the folder.
    pub model: String,
    /// The reply text.
    pub text: String,
    /// The token usage the provider reported.
    pub usage: Usage,
}

impl Cassette {
    /// The file name for this entry, `<key>.json`.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}.json", self.key)
    }

    /// The entry as pretty JSON with a trailing newline, the form stored on disk.
    #[must_use]
    pub fn to_json(&self) -> String {
        // Plain data with string keys: serialising cannot fail. An empty string would only make the
        // cassette fail to load, never leak anything.
        let mut s = serde_json::to_string_pretty(self).unwrap_or_default();
        s.push('\n');
        s
    }
}

/// Why a cassette could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CassetteError {
    /// A cassette is not valid JSON of the expected shape.
    #[error("a cassette is not valid: {0}")]
    Invalid(String),
    /// A cassette has a version this build does not know.
    #[error("a cassette has version {0}, expected {CASSETTE_VERSION}")]
    Version(u32),
}

/// The key of a request: the lowercase hex SHA-256 of its JSON. Two requests with the same key are
/// the same prompt, model and settings.
///
/// ```
/// use delu_ai::{CompletionRequest, ModelRef, ProviderKind};
/// let m = ModelRef { provider: ProviderKind::Anthropic, model: "m".into() };
/// let a = delu_evals::request_key(&CompletionRequest::new(m.clone(), "a", vec![]));
/// let b = delu_evals::request_key(&CompletionRequest::new(m, "b", vec![]));
/// assert_eq!(a.len(), 64);
/// assert_ne!(a, b);
/// ```
#[must_use]
pub fn request_key(req: &CompletionRequest) -> String {
    // A request is plain data; serialising it cannot fail.
    let json = serde_json::to_vec(req).unwrap_or_default();
    let digest = Sha256::digest(&json);
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Where a recorder sends each new entry (a file writer in the binary).
type Sink<'a> = Box<dyn Fn(&Cassette) -> Result<(), String> + Send + Sync + 'a>;

/// Wraps a live client and records every successful reply through a sink. A failed call is passed
/// on and not recorded, so a replay never replays an outage.
pub struct Recorder<'a, C: LlmClient + ?Sized> {
    inner: &'a C,
    sink: Sink<'a>,
}

impl<'a, C: LlmClient + ?Sized> Recorder<'a, C> {
    /// Records the replies of `inner` through `sink`. If the sink fails the call fails, so a
    /// recording is never silently incomplete.
    pub fn new(
        inner: &'a C,
        sink: impl Fn(&Cassette) -> Result<(), String> + Send + Sync + 'a,
    ) -> Self {
        Self {
            inner,
            sink: Box::new(sink),
        }
    }
}

impl<C: LlmClient + Sync + ?Sized> LlmClient for Recorder<'_, C> {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        Box::pin(async move {
            let key = request_key(&req);
            let model = req.model.to_string();
            let reply = self.inner.complete(req).await?;
            let entry = Cassette {
                version: CASSETTE_VERSION,
                key,
                model,
                text: reply.text.clone(),
                usage: reply.usage,
            };
            if let Some(marker) = find_secret_marker(&entry.to_json()) {
                return Err(LlmError::Unsupported(format!(
                    "refusing to record a reply that contains \"{marker}\""
                )));
            }
            (self.sink)(&entry)
                .map_err(|e| LlmError::Unsupported(format!("cassette not saved: {e}")))?;
            Ok(reply)
        })
    }
}

/// A client that answers from recorded cassettes and never touches the network. A request with no
/// cassette is an error that names its key.
#[derive(Clone, Debug, Default)]
pub struct Replay {
    entries: HashMap<String, Cassette>,
}

impl Replay {
    /// Loads cassettes from their JSON text.
    ///
    /// # Errors
    /// [`CassetteError`] if one is malformed or has an unknown version.
    pub fn from_jsons<'a>(jsons: impl IntoIterator<Item = &'a str>) -> Result<Self, CassetteError> {
        let mut entries = HashMap::new();
        for json in jsons {
            let c: Cassette =
                serde_json::from_str(json).map_err(|e| CassetteError::Invalid(e.to_string()))?;
            if c.version != CASSETTE_VERSION {
                return Err(CassetteError::Version(c.version));
            }
            entries.insert(c.key.clone(), c);
        }
        Ok(Self { entries })
    }

    /// How many cassettes are loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when none are loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl LlmClient for Replay {
    fn complete(
        &self,
        req: CompletionRequest,
    ) -> LlmFuture<'_, Result<CompletionResponse, LlmError>> {
        let key = request_key(&req);
        let served = req.model.model.clone();
        let found = self.entries.get(&key).map(|c| CompletionResponse {
            text: c.text.clone(),
            usage: c.usage,
            model: served.clone(),
        });
        Box::pin(async move {
            found.ok_or_else(|| {
                LlmError::Unsupported(format!(
                    "no cassette for request {key}; record it with --record"
                ))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use delu_ai::{MockLlm, ModelRef, ProviderKind};
    use futures::executor::block_on;

    use super::*;

    fn req(system: &str) -> CompletionRequest {
        CompletionRequest::new(
            ModelRef {
                provider: ProviderKind::Anthropic,
                model: "m".into(),
            },
            system,
            vec![],
        )
    }

    fn record(inner: &MockLlm, requests: &[CompletionRequest]) -> Vec<Cassette> {
        let saved = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&saved);
        let rec = Recorder::new(inner, move |c: &Cassette| {
            sink.lock().map_err(|e| e.to_string())?.push(c.clone());
            Ok(())
        });
        for r in requests {
            let _ = block_on(rec.complete(r.clone()));
        }
        saved.lock().unwrap().clone()
    }

    #[test]
    fn a_recorded_reply_replays_and_a_different_request_misses() {
        let inner = MockLlm::with_responses(["one", "two"]);
        let entries = record(&inner, &[req("a"), req("b")]);
        assert_eq!(entries.len(), 2);
        let jsons: Vec<String> = entries.iter().map(Cassette::to_json).collect();
        let replay = Replay::from_jsons(jsons.iter().map(String::as_str)).unwrap();
        assert_eq!(replay.len(), 2);
        assert_eq!(block_on(replay.complete(req("a"))).unwrap().text, "one");
        assert_eq!(block_on(replay.complete(req("b"))).unwrap().text, "two");
        let miss = block_on(replay.complete(req("c"))).unwrap_err();
        assert!(matches!(&miss, LlmError::Unsupported(m) if m.contains(&request_key(&req("c")))));
    }

    #[test]
    fn the_key_covers_the_whole_request() {
        let mut other = req("a");
        other.max_output_tokens = Some(5);
        assert_ne!(request_key(&req("a")), request_key(&other));
        assert_eq!(request_key(&req("a")), request_key(&req("a")));
    }

    #[test]
    fn a_failed_call_is_not_recorded() {
        let inner = MockLlm::with_results([Err(LlmError::Auth), Ok("fine".into())]);
        let entries = record(&inner, &[req("a"), req("b")]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text, "fine");
    }

    #[test]
    fn a_reply_that_looks_like_a_credential_is_refused() {
        for bad in [
            "Authorization: Bearer abc",
            "my key is sk-ant-api03-xyz",
            "X-API-KEY: 1",
        ] {
            let inner = MockLlm::with_results([Ok(bad.into())]);
            let saved = Arc::new(Mutex::new(0usize));
            let n = Arc::clone(&saved);
            let rec = Recorder::new(&inner, move |_: &Cassette| {
                *n.lock().map_err(|e| e.to_string())? += 1;
                Ok(())
            });
            let err = block_on(rec.complete(req("a"))).unwrap_err();
            assert!(matches!(err, LlmError::Unsupported(_)), "{bad}");
            assert_eq!(*saved.lock().unwrap(), 0, "{bad}");
        }
    }

    #[test]
    fn a_failing_sink_fails_the_call() {
        let inner = MockLlm::with_responses(["x"]);
        let rec = Recorder::new(&inner, |_: &Cassette| Err("disk full".to_owned()));
        let err = block_on(rec.complete(req("a"))).unwrap_err();
        assert!(matches!(err, LlmError::Unsupported(m) if m.contains("disk full")));
    }

    #[test]
    fn bad_cassettes_are_rejected() {
        assert!(matches!(
            Replay::from_jsons(["{"]),
            Err(CassetteError::Invalid(_))
        ));
        let v2 = r#"{"version":2,"key":"k","model":"m","text":"t","usage":{"input":0,"cache_read":0,"cache_write":0,"cache_write_1h":0,"output":0,"reasoning":0,"reported_cost":null}}"#;
        assert_eq!(
            Replay::from_jsons([v2]).unwrap_err(),
            CassetteError::Version(2)
        );
        assert!(Replay::from_jsons([]).unwrap().is_empty());
    }

    #[test]
    fn a_cassette_holds_only_the_reply() {
        let inner = MockLlm::with_responses(["hello"]);
        let entries = record(&inner, &[req("a secret-looking system prompt")]);
        let json = entries[0].to_json();
        assert!(!json.contains("system prompt"), "the prompt is not stored");
        let keys: Vec<String> = serde_json::from_str::<serde_json::Value>(&json)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(keys, ["key", "model", "text", "usage", "version"]);
        assert_eq!(find_secret_marker(&json), None);
    }
}
