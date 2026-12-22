//! The share routes, and what stands between them and the files: who may do what, how often,
//! and the headers every answer carries.
//!
//! Nothing here is ever logged, so a password or a link cannot end up in a log.
#![allow(
    clippy::result_large_err,
    reason = "the error is the HTTP answer itself"
)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderName, HeaderValue, Request as HttpRequest, StatusCode, header};
use axum::response::Response as HttpResponse;
use axum::routing::{get, put};
use delu_crypt::{b64_decode, canonical_request, verify_request};
use delu_share::{LinkId, PIECE_BYTES, Publish};
use futures::StreamExt as _;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::store::{ShareError, ShareLimits, ShareStore};
use crate::Request;
use crate::handler::{CLOCK_WINDOW_MS, ct_eq_bytes, parse_signed_headers};
use crate::http_axum::AxumState;

const PAGE: &str = include_str!("reader/page.html");
const BOOT: &str = include_str!("reader/boot.js");
const LOGO: &[u8] = include_bytes!("../../../../design/logo/png/delu-pad-symbol-color-512.png");

/// The reader page loads and talks to this server only. `wasm-unsafe-eval` is what lets the
/// lock code run; the note sits in a sandboxed frame that inherits this and runs no script.
const POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Wrong publish passwords a visitor may try in a minute.
const PASSWORD_TRIES: u64 = 5;
/// Bad signatures a visitor may send in a minute.
const BAD_SIGNATURES: u64 = 20;
/// Pieces a visitor may fetch in a minute: a note with many pictures takes many.
const PIECES_PER_MIN: u64 = 600;
/// The largest `PUT /v1/shares/<link>`: a manifest and a record in base64.
const PUBLISH_BODY: usize = 4 * 1024 * 1024;
/// Entries the rate table holds.
const MAX_WINDOWS: usize = 10_000;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// The lock code built for browsers (`crates/delu-sync-server/scripts/build.sh`).
#[derive(Debug, Clone, Copy)]
pub struct ReaderFiles {
    /// `reader.js`, as `wasm-bindgen --target web` writes it.
    pub glue: &'static [u8],
    /// `reader_bg.wasm`.
    pub wasm: &'static [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Counter {
    Reads,
    Pieces,
    Downloads,
    Sends,
    Password,
    BadSignature,
}

/// `(counter, who) -> (when the window ends, used)`.
type Windows = HashMap<(Counter, String), (i64, u64)>;

/// Everything the share routes need.
#[derive(Debug)]
pub struct Sharing {
    /// One change at a time.
    store: Mutex<ShareStore>,
    limits: ShareLimits,
    password: [u8; 32],
    origin: String,
    page: String,
    files: ReaderFiles,
    windows: Mutex<Windows>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Sharing {
    /// Sharing from `store`, with its publish password. `origin` is the server's own address, as
    /// changes are signed with it.
    #[must_use]
    pub fn new(store: ShareStore, password: &str, origin: &str, files: ReaderFiles) -> Self {
        let origin = origin.trim_end_matches('/').to_owned();
        Self {
            limits: store.limits(),
            store: Mutex::new(store),
            password: Sha256::digest(password.as_bytes()).into(),
            page: PAGE.replace("__ORIGIN__", &origin),
            origin,
            files,
            windows: Mutex::default(),
        }
    }

    /// Ends expired links. Errors wait for the next round.
    pub(crate) async fn sweep(self: Arc<Self>, now_ms: i64) {
        let _ = self.on_store(move |store| store.sweep(now_ms)).await;
    }

    async fn on_store<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&ShareStore) -> T + Send + 'static,
    ) -> Result<T, HttpResponse> {
        let sharing = Arc::clone(self);
        tokio::task::spawn_blocking(move || work(&lock(&sharing.store)))
            .await
            .map_err(|_| error(500, "internal_error", "Something went wrong on the server."))
    }

    fn used(&self, counter: Counter, who: &str, now: i64) -> u64 {
        lock(&self.windows)
            .get(&(counter, who.to_owned()))
            .filter(|(ends, _)| *ends > now)
            .map_or(0, |(_, used)| *used)
    }

    /// Adds `amount` to `who`'s window of `length`, unless that would pass `limit`.
    fn take(
        &self,
        counter: Counter,
        who: &str,
        amount: u64,
        limit: u64,
        length: i64,
        now: i64,
    ) -> bool {
        let mut windows = lock(&self.windows);
        let key = (counter, who.to_owned());
        if windows.len() >= MAX_WINDOWS && !windows.contains_key(&key) {
            windows.retain(|_, (ends, _)| *ends > now);
            let oldest = windows
                .iter()
                .min_by_key(|(_, (ends, _))| *ends)
                .map(|(k, _)| k.clone());
            if windows.len() >= MAX_WINDOWS
                && let Some(oldest) = oldest
            {
                windows.remove(&oldest);
            }
        }
        let ends = (now.div_euclid(length) + 1) * length;
        let entry = windows.entry(key).or_insert((ends, 0));
        if entry.0 != ends {
            *entry = (ends, 0);
        }
        let Some(total) = entry.1.checked_add(amount).filter(|total| *total <= limit) else {
            return false;
        };
        entry.1 = total;
        true
    }
}

/// One request, without its body.
struct Call {
    now: i64,
    source: String,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Call {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn as_request(&self) -> Request {
        Request {
            method: self.method.clone(),
            path: self.path.clone(),
            headers: self.headers.clone(),
            body: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct Ctx {
    sharing: Arc<Sharing>,
    server: AxumState,
}

impl Ctx {
    fn call(&self, req: &HttpRequest<Body>) -> Result<Call, HttpResponse> {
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
        let peer = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0);
        let source = self.server.source_of(peer, &headers).ok_or_else(|| {
            error(
                503,
                "internal_error",
                "Missing connection info; refusing the request.",
            )
        })?;
        Ok(Call {
            now: self.server.now(),
            source,
            method: req.method().as_str().to_owned(),
            path: req
                .uri()
                .path_and_query()
                .map_or_else(|| req.uri().path().to_owned(), |pq| pq.as_str().to_owned()),
            headers,
        })
    }

    /// Refuses a sharing key the server never let in, before a body is read.
    async fn known_key(&self, call: &Call) -> Result<[u8; 32], HttpResponse> {
        let now = call.now;
        if self.sharing.used(Counter::BadSignature, &call.source, now) >= BAD_SIGNATURES {
            return Err(too_many());
        }
        let device = call.header("x-delu-device").unwrap_or_default().to_owned();
        let key = self
            .sharing
            .on_store(move |store| store.key(&device))
            .await?;
        key.ok_or_else(|| self.bad_signature(call))
    }

    fn bad_signature(&self, call: &Call) -> HttpResponse {
        self.sharing.take(
            Counter::BadSignature,
            &call.source,
            1,
            BAD_SIGNATURES,
            MINUTE,
            call.now,
        );
        error(
            401,
            "bad_signature",
            "The request signature did not verify.",
        )
    }

    /// The fingerprint of the sharing key that signed the whole request.
    async fn signed_by(&self, call: &Call, body: &[u8]) -> Result<String, HttpResponse> {
        let public = self.known_key(call).await?;
        let request = call.as_request();
        let Ok(signed) = parse_signed_headers(&request) else {
            return Err(self.bad_signature(call));
        };
        canonical_request(
            &call.method,
            &self.sharing.origin,
            &call.path,
            body,
            signed.timestamp,
            &signed.nonce,
            signed.fingerprint_text,
        )
        .and_then(|canonical| verify_request(&public, &canonical, &signed.signature))
        .map_err(|_| self.bad_signature(call))?;
        if call.now.abs_diff(signed.timestamp) > CLOCK_WINDOW_MS.unsigned_abs() {
            return Err(json(
                401,
                &serde_json::json!({
                    "error": { "code": "clock_skew", "message": "The device clock is wrong." },
                    "server_time_ms": call.now,
                }),
            ));
        }
        Ok(signed.fingerprint_text.to_owned())
    }

    /// Whether the right publish password came with the request; `Ok(false)` if none came.
    fn password(&self, call: &Call) -> Result<bool, HttpResponse> {
        let Some(presented) = call.header("x-delu-publish-password") else {
            return Ok(false);
        };
        let tries = self.sharing.used(Counter::Password, &call.source, call.now);
        if tries >= PASSWORD_TRIES {
            return Err(too_many());
        }
        let digest: [u8; 32] = Sha256::digest(presented.as_bytes()).into();
        if ct_eq_bytes(&digest, &self.sharing.password) {
            return Ok(true);
        }
        self.sharing.take(
            Counter::Password,
            &call.source,
            1,
            PASSWORD_TRIES,
            MINUTE,
            call.now,
        );
        Err(error(
            401,
            "wrong_password",
            "The publish password is wrong.",
        ))
    }

    /// Listing and stopping: the publish password or a sharing key.
    async fn owner(&self, call: &Call) -> Result<(), HttpResponse> {
        if self.password(call)? {
            return Ok(());
        }
        self.signed_by(call, b"").await.map(|_| ())
    }

    /// Sealed bytes of a link, within what readers may download of it in a day.
    fn sealed(&self, link: LinkId, bytes: Option<Vec<u8>>, now: i64) -> HttpResponse {
        let Some(bytes) = bytes else {
            return gone();
        };
        let limit = self.sharing.limits.download_bytes_per_day;
        let link = link.to_string();
        if !self.sharing.take(
            Counter::Downloads,
            &link,
            bytes.len() as u64,
            limit,
            DAY,
            now,
        ) {
            return too_many();
        }
        respond(200, "application/octet-stream", bytes)
    }
}

fn respond(status: u16, content_type: &'static str, body: impl Into<Body>) -> HttpResponse {
    let mut response = HttpResponse::new(body.into());
    *response.status_mut() =
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}

fn json(status: u16, value: &serde_json::Value) -> HttpResponse {
    respond(status, "application/json", value.to_string())
}

fn error(status: u16, code: &str, message: &str) -> HttpResponse {
    json(
        status,
        &serde_json::json!({ "error": { "code": code, "message": message } }),
    )
}

/// The one answer for a link that is unknown, stopped or expired.
fn gone() -> HttpResponse {
    error(404, "not_found", "This link is no longer shared.")
}

fn too_many() -> HttpResponse {
    let mut response = error(429, "rate_limited", "Too many requests. Try again later.");
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    response
}

fn refused(refusal: &ShareError) -> HttpResponse {
    let message = refusal.to_string();
    let (status, code) = match refusal {
        ShareError::Stopped => (410, "stopped"),
        ShareError::NotYours => (403, "not_your_link"),
        ShareError::Conflict { version } => {
            return json(
                409,
                &serde_json::json!({
                    "error": { "code": "version_conflict", "message": message },
                    "version": version,
                }),
            );
        }
        ShareError::Missing(pieces) => {
            return json(
                422,
                &serde_json::json!({
                    "error": { "code": "missing_pieces", "message": message },
                    "missing": pieces,
                }),
            );
        }
        ShareError::TooLarge => (413, "too_large"),
        ShareError::TooManyLinks => (507, "too_many_links"),
        ShareError::ServerFull => (507, "storage_full"),
        ShareError::Bad(_) => (400, "bad_request"),
        ShareError::Io(failed) if failed.kind() == std::io::ErrorKind::StorageFull => {
            return error(507, "storage_full", "The server has no room left.");
        }
        ShareError::Io(_) => {
            return error(500, "internal_error", "Something went wrong on the server.");
        }
    };
    error(status, code, &message)
}

/// The body, stopped at `cap`.
async fn read_body(req: HttpRequest<Body>, cap: usize) -> Result<Vec<u8>, HttpResponse> {
    let mut body = Vec::new();
    let mut stream = req.into_body().into_data_stream();
    while let Some(item) = stream.next().await {
        let data =
            item.map_err(|_| error(400, "bad_request", "The request body could not be read."))?;
        if body.len() + data.len() > cap {
            return Err(error(
                413,
                "body_too_large",
                "Request body exceeds the cap.",
            ));
        }
        body.extend_from_slice(&data);
    }
    Ok(body)
}

type Answer = Result<HttpResponse, HttpResponse>;

fn link_of(text: &str) -> Result<LinkId, HttpResponse> {
    text.parse().map_err(|_| gone())
}

#[allow(clippy::unused_async, reason = "an axum handler")]
async fn page(State(ctx): State<Ctx>, Path(link): Path<String>) -> Answer {
    link_of(&link)?;
    Ok(respond(
        200,
        "text/html; charset=utf-8",
        ctx.sharing.page.clone(),
    ))
}

#[allow(clippy::unused_async, reason = "an axum handler")]
async fn asset(State(ctx): State<Ctx>, Path(file): Path<String>) -> Answer {
    let (content_type, body): (_, &'static [u8]) = match file.as_str() {
        "boot.js" => ("text/javascript; charset=utf-8", BOOT.as_bytes()),
        "reader.js" => ("text/javascript; charset=utf-8", ctx.sharing.files.glue),
        "reader_bg.wasm" => ("application/wasm", ctx.sharing.files.wasm),
        "logo.png" => ("image/png", LOGO),
        _ => return Err(gone()),
    };
    Ok(respond(200, content_type, body))
}

async fn manifest(
    State(ctx): State<Ctx>,
    Path(link): Path<String>,
    req: HttpRequest<Body>,
) -> Answer {
    let call = ctx.call(&req)?;
    let limit = ctx.sharing.limits.reads_per_min;
    if !ctx
        .sharing
        .take(Counter::Reads, &call.source, 1, limit, MINUTE, call.now)
    {
        return Err(too_many());
    }
    let link = link_of(&link)?;
    let now = call.now;
    let bytes = ctx
        .sharing
        .on_store(move |store| store.manifest(link, now))
        .await?;
    Ok(ctx.sealed(link, bytes, now))
}

async fn piece(
    State(ctx): State<Ctx>,
    Path((link, piece)): Path<(String, String)>,
    req: HttpRequest<Body>,
) -> Answer {
    let call = ctx.call(&req)?;
    if !ctx.sharing.take(
        Counter::Pieces,
        &call.source,
        1,
        PIECES_PER_MIN,
        MINUTE,
        call.now,
    ) {
        return Err(too_many());
    }
    let link = link_of(&link)?;
    let now = call.now;
    let bytes = ctx
        .sharing
        .on_store(move |store| store.piece(link, &piece, now))
        .await?;
    Ok(ctx.sealed(link, bytes, now))
}

async fn put_piece(
    State(ctx): State<Ctx>,
    Path((link, piece)): Path<(String, String)>,
    req: HttpRequest<Body>,
) -> Answer {
    let call = ctx.call(&req)?;
    ctx.known_key(&call).await?;
    let body = read_body(req, PIECE_BYTES).await?;
    let device = ctx.signed_by(&call, &body).await?;
    let link = link_of(&link)?;
    let now = call.now;
    ctx.sharing
        .on_store(move |store| store.put_piece(link, &piece, &body, &device, now))
        .await?
        .map_err(|e| refused(&e))?;
    Ok(json(200, &serde_json::json!({})))
}

async fn publish(
    State(ctx): State<Ctx>,
    Path(link): Path<String>,
    req: HttpRequest<Body>,
) -> Answer {
    let call = ctx.call(&req)?;
    ctx.known_key(&call).await?;
    let body = read_body(req, PUBLISH_BODY).await?;
    let device = ctx.signed_by(&call, &body).await?;
    let limit = ctx.sharing.limits.sends_per_hour;
    if ctx.sharing.used(Counter::Sends, &device, call.now) >= limit {
        return Err(too_many());
    }
    let link = link_of(&link)?;
    let next: Publish = serde_json::from_slice(&body)
        .map_err(|_| error(400, "bad_request", "That is not a version of a link."))?;
    let now = call.now;
    let by = device.clone();
    let version = ctx
        .sharing
        .on_store(move |store| store.publish(link, &next, &by, now))
        .await?
        .map_err(|e| refused(&e))?;
    ctx.sharing
        .take(Counter::Sends, &device, 1, limit, HOUR, now);
    Ok(json(200, &serde_json::json!({ "version": version })))
}

async fn stop(State(ctx): State<Ctx>, Path(link): Path<String>, req: HttpRequest<Body>) -> Answer {
    let call = ctx.call(&req)?;
    ctx.owner(&call).await?;
    let link = link_of(&link)?;
    ctx.sharing
        .on_store(move |store| store.stop(link))
        .await?
        .map_err(|e| refused(&e.into()))?;
    Ok(json(200, &serde_json::json!({})))
}

async fn list(State(ctx): State<Ctx>, req: HttpRequest<Body>) -> Answer {
    let call = ctx.call(&req)?;
    ctx.owner(&call).await?;
    let now = call.now;
    let links = ctx
        .sharing
        .on_store(move |store| store.list(now))
        .await?
        .map_err(|e| refused(&e.into()))?;
    Ok(json(200, &serde_json::json!({ "links": links })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewKey {
    /// The public half, base64url.
    key: String,
    /// Put every other key out.
    #[serde(default)]
    only: bool,
}

async fn add_key(State(ctx): State<Ctx>, req: HttpRequest<Body>) -> Answer {
    let call = ctx.call(&req)?;
    if !ctx.password(&call)? {
        return Err(error(
            401,
            "wrong_password",
            "The publish password is needed.",
        ));
    }
    let body = read_body(req, 1024).await?;
    let bad = || error(400, "bad_request", "That is not a sharing key.");
    let new: NewKey = serde_json::from_slice(&body).map_err(|_| bad())?;
    let public: [u8; 32] = b64_decode(&new.key)
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(bad)?;
    ctx.sharing
        .on_store(move |store| store.add_key(&public, new.only))
        .await?
        .map_err(|e| refused(&e))?;
    Ok(json(200, &serde_json::json!({})))
}

/// What every share answer says about itself: nothing from elsewhere, no referrer, not for
/// search engines, not kept.
#[allow(clippy::unused_async, reason = "an axum layer")]
async fn guard(State(ctx): State<Ctx>, mut response: HttpResponse) -> HttpResponse {
    let mut set = |name: &'static str, value: &'static str| {
        response.headers_mut().insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    };
    set("content-security-policy", POLICY);
    set("referrer-policy", "no-referrer");
    set("x-robots-tag", "noindex, nofollow, noarchive");
    set("x-content-type-options", "nosniff");
    set(
        "permissions-policy",
        "camera=(), microphone=(), geolocation=()",
    );
    set("cache-control", "no-store");
    if ctx.sharing.origin.starts_with("https://") {
        set("strict-transport-security", "max-age=31536000");
    }
    response
}

/// The share routes of `server`.
pub(crate) fn router(sharing: Arc<Sharing>, server: AxumState) -> Router {
    let ctx = Ctx { sharing, server };
    Router::new()
        .route("/s/{link}", get(page))
        .route("/s/reader/{file}", get(asset))
        .route("/v1/shares", get(list))
        .route("/v1/share-keys", put(add_key))
        .route("/v1/shares/{link}", get(manifest).put(publish).delete(stop))
        .route(
            "/v1/shares/{link}/pieces/{piece}",
            get(piece).put(put_piece),
        )
        .layer(axum::middleware::map_response_with_state(
            ctx.clone(),
            guard,
        ))
        .with_state(ctx)
}
