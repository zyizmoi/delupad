//! Recording and replaying [`HttpClient`] adapters for tests, keyed by a request hash.
//!
//! The hash covers the method, URL, non-credential headers and body, so a fixture does not
//! depend on the API key used to record it.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use futures::future::ready;

use crate::http::is_credential;
use crate::{
    HttpClient, HttpMethod, HttpRequest, HttpResponse, PortError, PortFuture, ProgressReporter,
};

/// A stable 64-bit hash of an [`HttpRequest`] (FNV-1a), ignoring credential headers and
/// header order.
///
/// ```
/// use delu_ports::{HttpMethod, HttpRequest, RequestHash};
/// let a = HttpRequest::new(HttpMethod::Post, "https://x.test").header("x-api-key", "one");
/// let b = HttpRequest::new(HttpMethod::Post, "https://x.test").header("x-api-key", "two");
/// assert_eq!(RequestHash::of(&a), RequestHash::of(&b));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestHash(u64);

impl RequestHash {
    /// Hashes a request.
    #[must_use]
    pub fn of(req: &HttpRequest) -> Self {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        h.write(match req.method {
            HttpMethod::Get => b"GET",
            HttpMethod::Post => b"POST",
            HttpMethod::Put => b"PUT",
            HttpMethod::Patch => b"PATCH",
            HttpMethod::Delete => b"DELETE",
            // Reason: `HttpMethod` is non_exhaustive; unknown methods hash together.
            #[allow(unreachable_patterns)]
            _ => b"OTHER",
        });
        h.sep();
        h.write(req.url.as_bytes());
        h.sep();
        let mut headers: Vec<(String, &str)> = req
            .headers
            .iter()
            .filter(|(k, _)| !is_credential(k))
            .map(|(k, v)| (k.to_ascii_lowercase(), v.as_str()))
            .collect();
        headers.sort();
        for (k, v) in headers {
            h.write(k.as_bytes());
            h.write(b":");
            h.write(v.as_bytes());
            h.sep();
        }
        h.write(&req.body);
        Self(h.0)
    }

    /// The raw value.
    #[must_use]
    pub fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for RequestHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

struct Fnv(u64);

impl Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn sep(&mut self) {
        self.write(&[0]);
    }
}

/// One request and the response it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// Hash of the request.
    pub hash: RequestHash,
    /// The request as sent.
    pub request: HttpRequest,
    /// The response, or the transport error text.
    pub response: Result<HttpResponse, PortError>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A poisoned lock only means another test thread panicked; the log is still valid.
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

type Reply = Result<HttpResponse, PortError>;

/// Wraps a real [`HttpClient`] and keeps every exchange, to turn a live run into fixtures.
/// Clones share the log.
#[derive(Debug, Clone)]
pub struct RecordingHttp<H> {
    inner: H,
    log: Arc<Mutex<Vec<Recorded>>>,
}

impl<H: HttpClient> RecordingHttp<H> {
    /// Wraps `inner`.
    #[must_use]
    pub fn new(inner: H) -> Self {
        Self {
            inner,
            log: Arc::default(),
        }
    }

    /// Every exchange so far, oldest first.
    #[must_use]
    pub fn recorded(&self) -> Vec<Recorded> {
        lock(&self.log).clone()
    }

    /// A [`ReplayHttp`] that answers exactly what was recorded.
    #[must_use]
    pub fn into_replay(&self) -> ReplayHttp {
        ReplayHttp::from_recorded(&self.recorded())
    }
}

impl<H: HttpClient + Sync> HttpClient for RecordingHttp<H> {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let hash = RequestHash::of(&request);
        let log = Arc::clone(&self.log);
        let fut = self.inner.send(request.clone());
        Box::pin(async move {
            let response = fut.await;
            lock(&log).push(Recorded {
                hash,
                request,
                response: response.clone(),
            });
            response
        })
    }
    fn send_with_progress(
        &self,
        request: HttpRequest,
        progress: ProgressReporter,
    ) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let hash = RequestHash::of(&request);
        let log = Arc::clone(&self.log);
        let fut = self.inner.send_with_progress(request.clone(), progress);
        Box::pin(async move {
            let response = fut.await;
            lock(&log).push(Recorded {
                hash,
                request,
                response: response.clone(),
            });
            response
        })
    }
}

/// Answers requests from canned responses keyed by [`RequestHash`]; never touches the network.
/// An unknown request is a [`PortError::NotFound`] naming its hash. Clones share state.
///
/// ```
/// use delu_ports::{HttpClient, HttpMethod, HttpRequest, HttpResponse, ReplayHttp};
/// let req = HttpRequest::new(HttpMethod::Get, "https://x.test/ping");
/// let replay = ReplayHttp::new().with_response(&req, HttpResponse { status: 200, headers: vec![], body: b"pong".to_vec() });
/// let got = futures::executor::block_on(replay.send(req))?;
/// assert_eq!(got.body, b"pong");
/// assert_eq!(replay.seen().len(), 1);
/// # Ok::<(), delu_ports::PortError>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct ReplayHttp {
    answers: Arc<Mutex<Vec<(RequestHash, Reply)>>>,
    fallback: Arc<Mutex<Option<Reply>>>,
    seen: Arc<Mutex<Vec<HttpRequest>>>,
}

impl ReplayHttp {
    /// An empty replayer: every request fails until answers are added.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replays recorded exchanges.
    #[must_use]
    pub fn from_recorded(items: &[Recorded]) -> Self {
        let me = Self::new();
        lock(&me.answers).extend(items.iter().map(|r| (r.hash, r.response.clone())));
        me
    }

    /// Answers the request that hashes like `req`.
    #[must_use]
    pub fn with_response(self, req: &HttpRequest, response: HttpResponse) -> Self {
        self.with_hash(RequestHash::of(req), Ok(response))
    }

    /// Answers a request hash with a response or a transport error.
    #[must_use]
    pub fn with_hash(self, hash: RequestHash, response: Result<HttpResponse, PortError>) -> Self {
        lock(&self.answers).push((hash, response));
        self
    }

    /// Answers every request that has no specific answer.
    #[must_use]
    pub fn with_fallback(self, response: HttpResponse) -> Self {
        *lock(&self.fallback) = Some(Ok(response));
        self
    }

    /// Every request received, in order.
    #[must_use]
    pub fn seen(&self) -> Vec<HttpRequest> {
        lock(&self.seen).clone()
    }
}

impl HttpClient for ReplayHttp {
    fn send(&self, request: HttpRequest) -> PortFuture<'_, Result<HttpResponse, PortError>> {
        let hash = RequestHash::of(&request);
        lock(&self.seen).push(request);
        let hit = lock(&self.answers)
            .iter()
            .find(|(h, _)| *h == hash)
            .map(|(_, r)| r.clone())
            .or_else(|| lock(&self.fallback).clone())
            .unwrap_or_else(|| {
                Err(PortError::NotFound(format!(
                    "no recorded response for request {hash}"
                )))
            });
        Box::pin(ready(hit))
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;

    fn ok(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }
    }

    fn post(body: &str) -> HttpRequest {
        HttpRequest::new(HttpMethod::Post, "https://x.test/v1").body(body.as_bytes().to_vec())
    }

    #[test]
    fn hash_ignores_credentials_and_header_order_but_not_body_or_url() {
        let a = post("{}")
            .header("Authorization", "Bearer a")
            .header("b", "1")
            .header("c", "2");
        let b = post("{}")
            .header("c", "2")
            .header("B", "1")
            .header("x-api-key", "zzz");
        assert_eq!(RequestHash::of(&a), RequestHash::of(&b));
        assert_ne!(
            RequestHash::of(&a),
            RequestHash::of(&post("{ }").header("b", "1").header("c", "2"))
        );
        let mut other = a.clone();
        other.url.push('x');
        assert_ne!(RequestHash::of(&a), RequestHash::of(&other));
        let mut get = a.clone();
        get.method = HttpMethod::Get;
        assert_ne!(RequestHash::of(&a), RequestHash::of(&get));
        assert_eq!(RequestHash::of(&a).to_string().len(), 16);
    }

    #[test]
    fn replay_hits_misses_and_fallback() {
        let r = ReplayHttp::new().with_response(&post("1"), ok("one"));
        assert_eq!(block_on(r.send(post("1"))).unwrap().body, b"one");
        let miss = block_on(r.send(post("2"))).unwrap_err();
        assert!(matches!(miss, PortError::NotFound(m) if m.contains("no recorded response")));
        assert_eq!(r.seen().len(), 2);
        let r = r.with_fallback(ok("any"));
        assert_eq!(block_on(r.send(post("2"))).unwrap().body, b"any");
    }

    #[test]
    fn replay_can_inject_transport_errors() {
        let req = post("e");
        let r =
            ReplayHttp::new().with_hash(RequestHash::of(&req), Err(PortError::Io("down".into())));
        assert_eq!(
            block_on(r.send(req)).unwrap_err(),
            PortError::Io("down".into())
        );
    }

    #[test]
    fn recording_logs_and_converts_to_replay() {
        let inner = ReplayHttp::new().with_fallback(ok("live"));
        let rec = RecordingHttp::new(inner);
        let got = block_on(rec.send(post("q").header("authorization", "Bearer k"))).unwrap();
        assert_eq!(got.body, b"live");
        let log = rec.recorded();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].hash, RequestHash::of(&post("q")));
        let replay = rec.into_replay();
        assert_eq!(block_on(replay.send(post("q"))).unwrap().body, b"live");
        assert!(block_on(replay.send(post("other"))).is_err());
    }
}
