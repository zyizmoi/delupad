//! Axum self-host adapter (deploy doc §8): translates HTTP into the core
//! [`Request`] shape, calls [`crate::handle`] against a Mutex-held
//! [`MemoryStore`], and translates [`Response`] back. Slice 5 ships this
//! adapter with the in-memory store only — the binary refuses to start
//! without an explicit `--ephemeral` acknowledgement, and says so in its
//! startup line, so no self-hoster loses a vault on restart unknowingly.
//! A durable SQLite store replaces the memory store later without protocol
//! change.
//!
//! Adapter duties from the slice-5 requirements: a request body cap
//! ([`ADAPTER_BODY_CAP`]), per-source throttling of every unauthenticated
//! route before the store is touched (in-memory fixed windows here), and
//! the operator-supplied `challenge_secret` (see
//! [`adapter_support::parse_challenge_secret`]).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{Request as HttpRequest, StatusCode};
use axum::response::Response as HttpResponse;
use delu_ports::RandomSource;

use crate::adapter_support::{ADAPTER_BODY_CAP, SourceClass, unauth_class};
use crate::{MemoryStore, Request, Response, ServerConfig, handle};
/// Per-source throttle windows: (source, class) -> (window, count).
type ThrottleMap = HashMap<(String, SourceClass), (u64, u32)>;

/// Shared adapter state: config, the in-memory store, the OS-random source
/// the core draws pairing ids from, and the per-source throttle windows.
#[derive(Clone)]
pub struct AxumState {
    config: std::sync::Arc<ServerConfig>,
    store: Arc<std::sync::Mutex<MemoryStore>>,
    rng: Arc<std::sync::Mutex<OsRandomSource>>,
    throttle: Arc<std::sync::Mutex<ThrottleMap>>,
}

impl AxumState {
    /// Builds state from a server config (the store starts empty).
    #[must_use]
    pub fn new(config: ServerConfig) -> Self {
        Self {
            config: Arc::new(config),
            store: Arc::new(std::sync::Mutex::new(MemoryStore::new())),
            rng: Arc::new(std::sync::Mutex::new(OsRandomSource::new())),
            throttle: Arc::new(std::sync::Mutex::new(HashMap::new())),
        }
    }
}

/// OS randomness for the rare core draws (pairing ids, delivery batches).
/// Unix reads `/dev/urandom`; other platforms fall back to a counter mixed
/// with time and pid — self-host grade only, documented here rather than
/// hidden. Never used for keys (clients own all key material).
pub struct OsRandomSource {
    counter: u64,
    state: u64,
}

impl OsRandomSource {
    /// Seeds the fallback mixer from time and pid.
    #[must_use]
    #[allow(
        clippy::disallowed_methods,
        reason = "native adapter: wall clock is the input source"
    )]
    pub fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
        Self {
            counter: 0,
            state: nanos ^ (u64::from(std::process::id()) << 32) | 1,
        }
    }
}

impl Default for OsRandomSource {
    fn default() -> Self {
        Self::new()
    }
}

impl RandomSource for OsRandomSource {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), delu_ports::PortError> {
        #[cfg(unix)]
        {
            use std::io::Read;
            if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
                file.read_exact(dest)
                    .map_err(|e| delu_ports::PortError::Io(e.to_string()))?;
                return Ok(());
            }
        }
        self.counter = self.counter.wrapping_add(1);
        for chunk in dest.chunks_mut(8) {
            // xorshift64 star
            let mut x = self.state ^ self.counter.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.state = x | 1;
            let bytes = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Ok(())
    }
}

/// Builds the router: one fallback handler for the whole route table (the
/// core owns routing), plus a 413 guard ahead of the body read.
pub fn router(state: AxumState) -> Router {
    Router::new().fallback(dispatch).with_state(state)
}

#[allow(
    clippy::disallowed_methods,
    reason = "native adapter: wall clock is the input source"
)]
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Fixed-window per-source throttle: keyed by (source, class), window =
/// unix minute. Returns true when allowed. Windows map stays bounded by
/// live sources in the current and previous minute (stale keys dropped on
/// insert).
fn throttle_allow(state: &AxumState, source: &str, class: SourceClass, now: i64) -> bool {
    let window = u64::try_from(now.div_euclid(60_000)).unwrap_or(0);
    let mut windows = state
        .throttle
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    windows.retain(|_, (w, _)| *w + 1 >= window);
    let entry = windows
        .entry((source.to_owned(), class))
        .or_insert((window, 0));
    if entry.0 != window {
        *entry = (window, 0);
    }
    entry.1 += 1;
    entry.1 <= class.limit()
}

async fn dispatch(State(state): State<AxumState>, mut req: HttpRequest<Body>) -> HttpResponse {
    let method = req.method().as_str().to_owned();
    let path = req
        .uri()
        .path_and_query()
        .map_or_else(|| req.uri().path().to_owned(), |pq| pq.as_str().to_owned());
    // Body cap before buffering: declared length first, actual length after.
    let declared = req
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > ADAPTER_BODY_CAP) {
        return to_http(Response::json(
            413,
            serde_json::json!({"error": {"code": "body_too_large", "message": "Request body exceeds the adapter cap."}}),
        ));
    }
    let source = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or_else(|| "unknown".to_owned(), |c| c.0.ip().to_string());
    let now = now_ms();
    if let Some(class) = unauth_class(&method, &path)
        && !throttle_allow(&state, &source, class, now)
    {
        let mut response = to_http(Response::json(
            429,
            serde_json::json!({"error": {"code": "rate_limited", "message": "Too many unauthenticated requests from this source."}}),
        ));
        response.headers_mut().insert(
            axum::http::header::RETRY_AFTER,
            axum::http::HeaderValue::from_static("60"),
        );
        return response;
    }
    let body = axum::body::to_bytes(std::mem::take(req.body_mut()), ADAPTER_BODY_CAP * 2)
        .await
        .unwrap_or_default();
    if body.len() > ADAPTER_BODY_CAP {
        return to_http(Response::json(
            413,
            serde_json::json!({"error": {"code": "body_too_large", "message": "Request body exceeds the adapter cap."}}),
        ));
    }
    let headers: Vec<(String, String)> = req
        .headers()
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|v| (name.as_str().to_owned(), v.to_owned()))
        })
        .collect();
    let core_request = Request {
        method,
        path,
        headers,
        body: body.to_vec(),
    };
    let response = {
        let mut store = state
            .store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut rng = state
            .rng
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        handle(&mut *store, &state.config, &core_request, now, &mut *rng)
    };
    to_http(response)
}

// No background purge sweep here: the Store trait offers no vault
// enumeration, and the handler purges an expired tombstone lazily on
// access (`load_vault` calls `purge_if_due`). The Worker adapter's
// per-vault DO alarm drives `purge_if_due` proactively instead.

fn to_http(response: Response) -> HttpResponse {
    let status = StatusCode::from_u16(response.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut builder = HttpResponse::builder().status(status);
    for (name, value) in &response.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    builder.body(Body::from(response.body)).unwrap_or_else(|_| {
        HttpResponse::new(Body::from(
            Response::json(500, serde_json::json!({"error": {"code": "internal", "message": "Response build failed."}})).body,
        ))
    })
}
