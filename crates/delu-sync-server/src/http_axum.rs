//! Axum self-host adapter: translates HTTP into the core
//! [`Request`] shape, has it answered, and translates [`Response`] back.
//! The server answers from a data folder ([`DataDir`]) on one thread of its
//! own, so disk work never blocks the sockets; tests may use the in-memory
//! store instead.
//!
//! Adapter duties from the slice-5 requirements, all before the store is
//! touched: a per-route body cap read through a counted stream (never a
//! buffered-then-measured body, never an empty body on stream failure);
//! per-source throttling of every unauthenticated route (in-memory fixed
//! windows, IPv6 aggregated by /64, table bounded); a shape check on
//! signed routes so unsigned traffic is refused `401` here instead of
//! reaching the store; a per-vault budget for unauthenticated traffic and
//! creation attempts; and a per-vault bad-signature budget counted after
//! the core refuses. The `challenge_secret` is parsed
//! by [`crate::adapter_support::parse_challenge_secret`].
//!
//! These windows are in memory: a restart starts the minute again. The
//! core's per-vault windows and the bad-signature counts are also in the
//! data folder once they are busy.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{Request as HttpRequest, StatusCode};
use axum::response::Response as HttpResponse;
use delu_ports::RandomSource;
use futures::StreamExt as _;

use crate::adapter_support::{
    BAD_SIG_PER_SOURCE_PER_MIN, CORS_ALLOW_HEADERS, CORS_ALLOW_METHODS, CORS_EXPOSE_HEADERS,
    SMALL_BODY_CAP, SourceClass, VAULT_BUDGET_PER_MIN, body_cap_for, canonical_vault_id,
    cors_allowed_origin, default_cors_origins, is_bad_signature, is_creation, is_creation_check,
    signature_shape_ok, signed_route, source_key, unauth_class, vault_segment,
};
use crate::disk::DataDir;
use crate::share::Sharing;
use crate::{MemoryStore, Request, Response, SERVER_VERSION, ServerConfig, VERSION_HEADER, handle};

/// How often an idle server purges deleted vaults and expired pairings.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_hours(1);

/// Hard bound on throttle-table entries (live sources + vaults in the
/// current window). A new key at the bound is refused, never inserted:
/// the table cannot become the way to slow or OOM the server.
const MAX_THROTTLE_ENTRIES: usize = 10_000;

/// What a throttle window counts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ThrottleKey {
    /// Per-source admission for one unauthenticated class.
    Source(String, SourceClass),
    /// Per-vault admission for unauthenticated traffic + creation.
    VaultBudget(String),
    /// Per-source count of core `bad_signature` answers.
    SourceBadSig(String),
}

/// Throttle windows: key -> (window, count). Swept only when the minute
/// changes (never a whole-map scan per request); entries for the current
/// and previous minute survive a sweep, older ones drop.
#[derive(Default)]
struct Throttle {
    map: HashMap<ThrottleKey, (u64, u32)>,
    swept_window: u64,
}

/// Work for the thread that owns the data folder.
type Job = Box<dyn FnOnce(&mut DataDir) + Send>;

/// The thread that owns the data folder. It stops, and lets the folder go,
/// once every handle to it is dropped.
#[derive(Clone)]
struct Disk(mpsc::Sender<Job>);

impl Disk {
    fn start(mut data: DataDir) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("delu-sync-disk".into())
            .spawn(move || {
                for job in queue {
                    job(&mut data);
                }
            })?;
        Ok(Self(jobs))
    }

    /// `None` only if the thread is gone.
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut DataDir) -> T + Send + 'static,
    ) -> Option<T> {
        let (answer, done) = tokio::sync::oneshot::channel();
        self.0
            .send(Box::new(move |data| {
                let _ = answer.send(work(data));
            }))
            .ok()?;
        done.await.ok()
    }
}

#[derive(Clone)]
enum Backend {
    /// Lost on restart: for tests.
    Memory(Arc<Mutex<MemoryStore>>),
    Disk(Disk),
}

/// The server's clock, Unix milliseconds.
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Shared adapter state: config, the store, the OS-random source
/// the core draws pairing ids from, the throttle windows, and the
/// optional single trusted reverse proxy whose `X-Forwarded-For` is
/// honoured for the source key.
#[derive(Clone)]
pub struct AxumState {
    config: Arc<ServerConfig>,
    backend: Backend,
    clock: Clock,
    rng: Arc<Mutex<OsRandomSource>>,
    throttle: Arc<Mutex<Throttle>>,
    trusted_proxy: Option<IpAddr>,
    /// CORS allowlist (slice 6): the local dev port defaults plus operator
    /// additions (`DELU_SYNC_CORS_ORIGINS`, main.rs), echoed exactly.
    cors_origins: Arc<Vec<String>>,
    /// Read-only share links ([`crate::share`]); off unless given.
    sharing: Option<Arc<Sharing>>,
}

impl AxumState {
    fn new(config: ServerConfig, backend: Backend) -> Self {
        Self {
            config: Arc::new(config),
            backend,
            clock: Arc::new(now_ms),
            rng: Arc::new(Mutex::new(OsRandomSource::new())),
            throttle: Arc::new(Mutex::new(Throttle::default())),
            trusted_proxy: None,
            cors_origins: Arc::new(default_cors_origins().to_vec()),
            sharing: None,
        }
    }

    /// Serves share links too.
    #[must_use]
    pub fn with_sharing(mut self, sharing: Sharing) -> Self {
        self.sharing = Some(Arc::new(sharing));
        self
    }

    pub(crate) fn now(&self) -> i64 {
        (self.clock)()
    }

    /// The caller's throttle key: the socket peer, or what the one trusted proxy says it is.
    pub(crate) fn source_of(
        &self,
        peer: Option<SocketAddr>,
        headers: &[(String, String)],
    ) -> Option<String> {
        let mut source_ip = peer?.ip().to_canonical();
        if self.trusted_proxy == Some(source_ip)
            && let Some(forwarded) = forwarded_source(headers)
        {
            source_ip = forwarded;
        }
        Some(source_key(&source_ip.to_string()))
    }

    /// The server over its data folder.
    ///
    /// # Errors
    /// If the thread that does the disk work cannot start.
    pub fn durable(config: ServerConfig, data: DataDir) -> std::io::Result<Self> {
        Ok(Self::new(config, Backend::Disk(Disk::start(data)?)))
    }

    /// A server that forgets everything when it stops: for tests only.
    #[must_use]
    pub fn in_memory(config: ServerConfig) -> Self {
        Self::new(config, Backend::Memory(Arc::default()))
    }

    /// The same store and throttles under another configuration.
    #[must_use]
    pub fn with_config(mut self, config: ServerConfig) -> Self {
        self.config = Arc::new(config);
        self
    }

    /// Replaces the wall clock (tests).
    #[must_use]
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// Honours `X-Forwarded-For` only when the direct peer is exactly
    /// `trusted_proxy`. Default (and recommended unless a proxy really
    /// fronts the binary): `None` — forwarded headers are ignored, so they
    /// cannot be spoofed to dodge the throttle.
    #[must_use]
    pub fn with_trusted_proxy(mut self, trusted_proxy: Option<IpAddr>) -> Self {
        self.trusted_proxy = trusted_proxy.map(|ip| match ip {
            IpAddr::V6(v6) => v6.to_canonical(),
            v4 @ IpAddr::V4(_) => v4,
        });
        self
    }

    /// Adds operator CORS origins to the defaults (the binary's
    /// `DELU_SYNC_CORS_ORIGINS`).
    #[must_use]
    pub fn with_cors_origins(mut self, extra: Vec<String>) -> Self {
        if !extra.is_empty() {
            let mut origins = (*self.cors_origins).clone();
            origins.extend(extra);
            self.cors_origins = Arc::new(origins);
        }
        self
    }

    /// Runs `work` on the data folder, between requests. `None` for an
    /// in-memory server.
    pub async fn with_data<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut DataDir) -> T + Send + 'static,
    ) -> Option<T> {
        match &self.backend {
            Backend::Memory(_) => None,
            Backend::Disk(disk) => disk.run(work).await,
        }
    }

    /// Sweeps the data folder now and then every hour, for as long as the
    /// future is polled.
    pub async fn sweep_forever(self) {
        let mut every = tokio::time::interval(SWEEP_EVERY);
        loop {
            every.tick().await;
            let now = (self.clock)();
            if let Some(sharing) = self.sharing.clone() {
                sharing.sweep(now).await;
            }
            if self.with_data(move |data| data.sweep(now)).await.is_none() {
                return;
            }
        }
    }
}

/// OS randomness for the rare core draws (pairing ids, delivery batches).
/// Unix reads `/dev/urandom` and **errors** when it cannot — there is no
/// seeded fallback (slice-5 review M5: pairing ids name sessions that
/// unauthenticated routes act on). Never used for keys (clients own all
/// key material).
pub struct OsRandomSource;

impl OsRandomSource {
    /// An empty source (no seed state; every draw reads the OS).
    #[must_use]
    pub const fn new() -> Self {
        Self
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
            fill_from_urandom(dest)
        }
        #[cfg(not(unix))]
        {
            let _ = dest;
            Err(delu_ports::PortError::Io(
                "no OS randomness source on this platform".into(),
            ))
        }
    }
}

#[cfg(unix)]
fn fill_from_urandom(dest: &mut [u8]) -> Result<(), delu_ports::PortError> {
    use std::io::Read;
    let mut file = std::fs::File::open("/dev/urandom")
        .map_err(|e| delu_ports::PortError::Io(e.to_string()))?;
    file.read_exact(dest)
        .map_err(|e| delu_ports::PortError::Io(e.to_string()))
}

/// Builds the router: one fallback handler for the whole route table (the
/// core owns routing), behind the CORS middleware (slice 6).
pub fn router(state: AxumState) -> Router {
    let mut router = Router::new().fallback(dispatch).with_state(state.clone());
    if let Some(sharing) = &state.sharing {
        router = router.merge(crate::share::router(Arc::clone(sharing), state.clone()));
    }
    router.layer(axum::middleware::from_fn_with_state(state, cors_middleware))
}

/// CORS for the web client (slice 6): a preflight from an allowlisted
/// origin answers here, before throttling or the store; every other
/// answer carries the same headers. No origin, no headers — native
/// clients are unaffected. No credentials, ever.
async fn cors_middleware(
    State(state): State<AxumState>,
    req: HttpRequest<Body>,
    next: axum::middleware::Next,
) -> HttpResponse {
    let origin = req
        .headers()
        .get(axum::http::header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(ToOwned::to_owned);
    let allowed = origin
        .as_deref()
        .and_then(|value| cors_allowed_origin(Some(value), &state.cors_origins))
        .map(ToOwned::to_owned);
    if req.method() == axum::http::Method::OPTIONS
        && allowed.is_some()
        && req.headers().contains_key("access-control-request-method")
    {
        let mut response = HttpResponse::new(Body::empty());
        *response.status_mut() = StatusCode::NO_CONTENT;
        if let Some(origin) = &allowed {
            apply_cors(response.headers_mut(), origin);
        }
        return response;
    }
    let mut response = next.run(req).await;
    // Here and not only in the core: a refusal the adapter answers itself
    // names the version too.
    response.headers_mut().insert(
        axum::http::header::HeaderName::from_static(VERSION_HEADER),
        axum::http::HeaderValue::from(SERVER_VERSION),
    );
    if let Some(origin) = &allowed {
        apply_cors(response.headers_mut(), origin);
    }
    response
}

fn apply_cors(headers: &mut axum::http::HeaderMap, origin: &str) {
    let mut set = |name: &'static str, value: &str| {
        if let Ok(value) = axum::http::HeaderValue::from_str(value) {
            headers.insert(axum::http::header::HeaderName::from_static(name), value);
        }
    };
    set("access-control-allow-origin", origin);
    set("access-control-allow-methods", CORS_ALLOW_METHODS);
    set("access-control-allow-headers", CORS_ALLOW_HEADERS);
    set("access-control-expose-headers", CORS_EXPOSE_HEADERS);
    set("access-control-max-age", "600");
    headers.append(
        axum::http::header::VARY,
        axum::http::HeaderValue::from_static("Origin"),
    );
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

fn window_of(now: i64) -> u64 {
    u64::try_from(now.div_euclid(60_000)).unwrap_or(0)
}
/// Counts one hit and returns true when allowed. Sweeps stale windows
/// only on a minute change; at the entry cap it evicts an
/// oldest-window entry instead of refusing new keys (N3).
fn throttle_allow(state: &AxumState, key: &ThrottleKey, limit: u32, now: i64) -> bool {
    let window = window_of(now);
    let mut throttle = lock(&state.throttle);
    if window != throttle.swept_window {
        throttle.map.retain(|_, (w, _)| *w + 1 >= window);
        throttle.swept_window = window;
    }
    if !throttle.map.contains_key(key) && throttle.map.len() >= MAX_THROTTLE_ENTRIES {
        // Evict an entry from the oldest window instead of refusing
        // new sources: one flooding source must not lock every other
        // source out of the table (N3). The bound still holds.
        if let Some(oldest) = throttle
            .map
            .iter()
            .min_by_key(|(_, (w, _))| *w)
            .map(|(k, _)| k.clone())
        {
            throttle.map.remove(&oldest);
        }
    }
    let entry = throttle.map.entry(key.clone()).or_insert((window, 0));
    if entry.0 != window {
        *entry = (window, 0);
    }
    entry.1 += 1;
    entry.1 <= limit
}

/// Current count for a key without counting (auth-failure pre-check).
fn throttle_count(state: &AxumState, key: &ThrottleKey, now: i64) -> u32 {
    let window = window_of(now);
    let throttle = lock(&state.throttle);
    throttle
        .map
        .get(key)
        .filter(|(w, _)| *w == window)
        .map_or(0, |(_, count)| *count)
}

fn json_error(status: u16, code: &str, message: &str) -> HttpResponse {
    to_http(Response::json(
        status,
        serde_json::json!({"error": {"code": code, "message": message}}),
    ))
}

fn rate_limited() -> HttpResponse {
    let mut response = json_error(
        429,
        "rate_limited",
        "Too many unauthenticated requests from this source.",
    );
    response.headers_mut().insert(
        axum::http::header::RETRY_AFTER,
        axum::http::HeaderValue::from_static("60"),
    );
    response
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BodyReadError {
    TooLarge,
    Broken,
}

/// Reads the request body through a counted stream: stops at the cap
/// (413) and surfaces a mid-stream failure as its own error (400) —
/// never an empty body handed to the core.
async fn read_body_capped(
    req: &mut HttpRequest<Body>,
    cap: usize,
) -> Result<Vec<u8>, BodyReadError> {
    let mut buf: Vec<u8> = Vec::new();
    let mut stream = std::mem::take(req.body_mut()).into_data_stream();
    while let Some(item) = stream.next().await {
        match item {
            Ok(data) => {
                if buf.len() + data.len() > cap {
                    return Err(BodyReadError::TooLarge);
                }
                buf.extend_from_slice(&data);
            }
            Err(_) => return Err(BodyReadError::Broken),
        }
    }
    Ok(buf)
}

fn declared_too_large(req: &HttpRequest<Body>, cap: usize) -> bool {
    req.headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|n| n > cap)
}

/// Declared-length pre-check plus counted read (413 over the route cap,
/// 400 on a broken stream — see [`body_error_response`]).
async fn read_capped(req: &mut HttpRequest<Body>, cap: usize) -> Result<Vec<u8>, BodyReadError> {
    if declared_too_large(req, cap) {
        return Err(BodyReadError::TooLarge);
    }
    read_body_capped(req, cap).await
}

fn body_error_response(error: BodyReadError) -> HttpResponse {
    match error {
        BodyReadError::TooLarge => json_error(
            413,
            "body_too_large",
            "Request body exceeds the adapter cap.",
        ),
        BodyReadError::Broken => {
            json_error(400, "bad_request", "The request body could not be read.")
        }
    }
}
/// The source a trusted proxy asserts: the last parseable entry of
/// the LAST `X-Forwarded-For` line (R1: a proxy may append its own
/// line after a client's spoofed one, and lines join as one list).
/// Scanning backwards also skips trailing commas and empty entries.
fn forwarded_source(headers: &[(String, String)]) -> Option<IpAddr> {
    for (name, value) in headers.iter().rev() {
        if !name.eq_ignore_ascii_case("x-forwarded-for") {
            continue;
        }
        for entry in value.rsplit(',') {
            if let Some(ip) = parse_forwarded_entry(entry) {
                return Some(ip);
            }
        }
    }
    None
}

/// Parses one forwarded entry: bare IP, bracketed IPv6 with optional
/// port, or IPv4 with port (R4 odd forms).
fn parse_forwarded_entry(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    if let Ok(ip) = entry.parse::<IpAddr>() {
        return Some(ip.to_canonical());
    }
    if entry.starts_with('[')
        && let Some(end) = entry.find(']')
        && let Ok(ip) = entry[1..end].parse::<IpAddr>()
    {
        return Some(ip.to_canonical());
    }
    if entry.matches(':').count() == 1
        && let Some((host, _port)) = entry.rsplit_once(':')
        && let Ok(ip) = host.parse::<IpAddr>()
    {
        return Some(ip.to_canonical());
    }
    None
}

async fn dispatch(State(state): State<AxumState>, mut req: HttpRequest<Body>) -> HttpResponse {
    let method = req.method().as_str().to_owned();
    let path = req
        .uri()
        .path_and_query()
        .map_or_else(|| req.uri().path().to_owned(), |pq| pq.as_str().to_owned());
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
    // Source identity: the socket peer. No ConnectInfo is a wiring bug
    // (bare oneshot) — refuse rather than share one "unknown" bucket.
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let Some(source) = state.source_of(peer, &headers) else {
        return json_error(
            503,
            "internal_error",
            "Missing connection info; refusing the request.",
        );
    };
    let now = (state.clock)();
    let cap = body_cap_for(&method, &path);
    let response = if is_creation(&method, &path) {
        dispatch_creation(&state, &mut req, method, path, headers, &source, cap, now).await
    } else if is_creation_check(&method, &path) {
        // One budget for the check and for creation: asking is no faster a
        // way to guess the secret than trying to create.
        if throttle_allow(
            &state,
            &ThrottleKey::Source(source.clone(), SourceClass::Signed),
            SourceClass::Signed.limit(),
            now,
        ) {
            run_core(&state, method, path, headers, Vec::new(), &source, now).await
        } else {
            rate_limited()
        }
    } else if signed_route(&method, &path) {
        dispatch_signed(&state, &mut req, method, path, headers, &source, cap, now).await
    } else {
        dispatch_other(&state, &mut req, method, path, headers, source, cap, now).await
    };
    discard_unread_body(&mut req).await;
    response
}

/// Reads and drops a short body that a refusal left unread. A connection
/// closed with unread bytes is reset, and the caller can lose the answer
/// (RFC 9112 §9.6). A body over [`SMALL_BODY_CAP`] is left unread: a refused
/// caller does not get to send megabytes.
async fn discard_unread_body(req: &mut HttpRequest<Body>) {
    let _ = read_capped(req, SMALL_BODY_CAP).await;
}

/// Vault creation: rare and gated in the core, but attempted floods
/// (gate-secret guessing) are throttled per source and per vault id
/// before the store, and the body cap is the small one.
#[allow(clippy::too_many_arguments)]
async fn dispatch_creation(
    state: &AxumState,
    req: &mut HttpRequest<Body>,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    source: &str,
    cap: usize,
    now: i64,
) -> HttpResponse {
    if !throttle_allow(
        state,
        &ThrottleKey::Source(source.to_owned(), SourceClass::Signed),
        SourceClass::Signed.limit(),
        now,
    ) {
        return rate_limited();
    }
    let body = match read_capped(req, cap).await {
        Ok(body) => body,
        Err(error) => return body_error_response(error),
    };
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&body)
        && let Some(id) = value.get("vault_id").and_then(serde_json::Value::as_str)
        && crate::adapter_support::canonical_vault_id(id).is_some()
        && !throttle_allow(
            state,
            &ThrottleKey::VaultBudget(id.to_owned()),
            VAULT_BUDGET_PER_MIN,
            now,
        )
    {
        return rate_limited();
    }
    if !signature_shape_ok(&headers) {
        return json_error(
            401,
            "bad_signature",
            "The request signature did not verify.",
        );
    }
    run_core(state, method, path, headers, body, source, now).await
}

/// Signed routes: refuse unsigned traffic here (401, store untouched)
/// and throttle it per source + per vault; well-formed traffic goes to
/// the core under the per-vault bad-signature budget.
#[allow(clippy::too_many_arguments)]
async fn dispatch_signed(
    state: &AxumState,
    req: &mut HttpRequest<Body>,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    source: &str,
    cap: usize,
    now: i64,
) -> HttpResponse {
    // Keyed by source AND vault (R3): on the Worker the same count
    // lives inside the per-vault object; matching that here keeps a
    // flooding source from refusing the same address on other vaults.
    let bad_sig_key = ThrottleKey::SourceBadSig(format!(
        "{}|{}",
        source,
        vault_segment(&path).unwrap_or_default()
    ));
    if declared_too_large(req, cap) {
        return json_error(
            413,
            "body_too_large",
            "Request body exceeds the adapter cap.",
        );
    }
    // Per-source bad-signature budget (V1): checked BEFORE the core
    // verifies, so a flooding source is refused here and only it.
    if throttle_count(state, &bad_sig_key, now) >= BAD_SIG_PER_SOURCE_PER_MIN {
        return rate_limited();
    }
    if !signature_shape_ok(&headers) {
        // Charged to the source only (N2b): the entry refuses this
        // call itself, so no vault budget is spent on it.
        if !throttle_allow(
            state,
            &ThrottleKey::Source(source.to_owned(), SourceClass::Signed),
            SourceClass::Signed.limit(),
            now,
        ) {
            return rate_limited();
        }
        return json_error(
            401,
            "bad_signature",
            "The request signature did not verify.",
        );
    }
    let body = match read_capped(req, cap).await {
        Ok(body) => body,
        Err(error) => return body_error_response(error),
    };
    let response = run_core_inner(state, method, path, headers, body, source, now).await;
    if response.status == 401 && is_bad_signature(&response.body) {
        let _ = throttle_allow(state, &bad_sig_key, BAD_SIG_PER_SOURCE_PER_MIN, now);
    }
    to_http(response)
}

/// Everything else: unauthenticated classes get the per-source throttle
/// plus the per-vault budget before the body is read; unknown routes
/// fall through to the core's 404.
#[allow(clippy::too_many_arguments)]
async fn dispatch_other(
    state: &AxumState,
    req: &mut HttpRequest<Body>,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    source: String,
    cap: usize,
    now: i64,
) -> HttpResponse {
    let vault_key = vault_segment(&path)
        .and_then(canonical_vault_id)
        .map(|id| id.to_string());
    if let Some(class) = unauth_class(&method, &path) {
        if !throttle_allow(
            state,
            &ThrottleKey::Source(source.clone(), class),
            class.limit(),
            now,
        ) {
            return rate_limited();
        }
        if let Some(vault_key) = vault_key
            && !throttle_allow(
                state,
                &ThrottleKey::VaultBudget(vault_key),
                VAULT_BUDGET_PER_MIN,
                now,
            )
        {
            return rate_limited();
        }
    }
    let body = match read_capped(req, cap).await {
        Ok(body) => body,
        Err(error) => return body_error_response(error),
    };
    run_core(state, method, path, headers, body, &source, now).await
}

async fn run_core(
    state: &AxumState,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    source: &str,
    now: i64,
) -> HttpResponse {
    to_http(run_core_inner(state, method, path, headers, body, source, now).await)
}

async fn run_core_inner(
    state: &AxumState,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    source: &str,
    now: i64,
) -> Response {
    let request = Request {
        method,
        path,
        headers,
        body,
    };
    let config = state.config.clone();
    let rng = state.rng.clone();
    match &state.backend {
        Backend::Memory(store) => {
            handle(&mut *lock(store), &config, request, now, &mut *lock(&rng))
        }
        Backend::Disk(disk) => {
            let source = source.to_owned();
            disk.run(move |data| {
                data.handle(&config, request, Some(&source), now, &mut *lock(&rng))
            })
            .await
            .unwrap_or_else(|| {
                Response::json(
                    503,
                    serde_json::json!({"error": {"code": "internal_error", "message": "The server is stopping."}}),
                )
            })
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> AxumState {
        AxumState::in_memory(ServerConfig {
            origin: "http://127.0.0.1:8787".into(),
            creation_gate: crate::CreationGate::Closed,
            limits: crate::Limits::default(),
            challenge_secret: [7u8; 32],
        })
    }

    #[test]
    fn throttle_table_is_bounded_and_evicts_oldest_instead_of_refusing_new_sources() {
        let state = test_state();
        let now = 60_000 * 10;
        for i in 0..(MAX_THROTTLE_ENTRIES + 200) {
            let key = ThrottleKey::Source(format!("src-{i}"), SourceClass::SlotChallenge);
            // Past the cap, new sources are admitted by evicting an
            // oldest-window entry, never refused outright (N3).
            assert!(throttle_allow(&state, &key, 60, now), "src-{i} refused");
        }
        let len = state.throttle.lock().unwrap().map.len();
        assert!(len <= MAX_THROTTLE_ENTRIES, "table grew to {len}");
        // The newest source is in and counts correctly.
        let newest = ThrottleKey::Source(
            format!("src-{}", MAX_THROTTLE_ENTRIES + 199),
            SourceClass::SlotChallenge,
        );
        assert!(throttle_allow(&state, &newest, 60, now));
    }

    #[test]
    fn throttle_sweeps_stale_windows_when_the_minute_changes() {
        let state = test_state();
        let t0 = 60_000 * 10;
        for i in 0..100 {
            let key = ThrottleKey::Source(format!("old-{i}"), SourceClass::Pairing);
            assert!(throttle_allow(&state, &key, 120, t0));
        }
        // Five minutes later the first call sweeps the old windows out.
        let fresh = ThrottleKey::Source("fresh".into(), SourceClass::Pairing);
        assert!(throttle_allow(&state, &fresh, 120, t0 + 5 * 60_000));
        let len = state.throttle.lock().unwrap().map.len();
        assert!(len <= 2, "stale windows survived the sweep: {len}");
    }

    #[test]
    fn os_random_source_fills_on_unix() {
        #[cfg(unix)]
        {
            let mut source = OsRandomSource::new();
            let mut buf = [0u8; 16];
            source.fill(&mut buf).unwrap();
        }
    }

    #[tokio::test]
    async fn cors_preflight_and_actual_answers_carry_only_allowlisted_origins() {
        use tower::ServiceExt as _;
        {
            let app = router(test_state());
            // Preflight from a local dev origin: answered by the middleware,
            // before dispatch (no ConnectInfo needed), 204 + allow headers.
            let preflight = axum::http::Request::builder()
                .method("OPTIONS")
                .uri("/v1/vaults")
                .header("origin", "http://localhost:8840")
                .header("access-control-request-method", "POST")
                .header("access-control-request-headers", "x-delu-device")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(preflight).await.unwrap();
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
            assert_eq!(
                response.headers()["access-control-allow-origin"],
                "http://localhost:8840"
            );
            assert!(
                response.headers()["access-control-allow-methods"]
                    .to_str()
                    .unwrap()
                    .contains("POST")
            );
            assert!(
                !response
                    .headers()
                    .contains_key("access-control-allow-credentials")
            );
            // Preflight from an unlisted origin falls through to dispatch
            // (503 without ConnectInfo here) and carries no CORS headers.
            let stranger = axum::http::Request::builder()
                .method("OPTIONS")
                .uri("/v1/vaults")
                .header("origin", "https://evil.example")
                .header("access-control-request-method", "POST")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(stranger).await.unwrap();
            assert_ne!(response.status(), StatusCode::NO_CONTENT);
            assert!(
                !response
                    .headers()
                    .contains_key("access-control-allow-origin")
            );
            // An actual answer (404 unknown route, the adapter's own) carries
            // the headers too, the version among them.
            let mut actual = axum::http::Request::builder()
                .method("GET")
                .uri("/nope")
                .header("origin", "http://127.0.0.1:8844")
                .body(Body::empty())
                .unwrap();
            actual
                .extensions_mut()
                .insert(ConnectInfo("127.0.0.1:9000".parse::<SocketAddr>().unwrap()));
            let response = app.oneshot(actual).await.unwrap();
            assert_eq!(
                response.headers()["access-control-allow-origin"],
                "http://127.0.0.1:8844"
            );
            assert_eq!(
                response.headers()["access-control-expose-headers"],
                "Retry-After, X-Delu-Sync-Version"
            );
            assert_eq!(
                response.headers()[VERSION_HEADER],
                SERVER_VERSION.to_string().as_str()
            );
        }
    }
}
