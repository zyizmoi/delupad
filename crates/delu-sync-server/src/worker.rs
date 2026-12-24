//! Cloudflare Worker adapter: a thin fetch entry
//! routes each request to the per-vault Durable Object (SQLite-backed,
//! [`crate::sql_store::SqlStore`]) before any blob bytes are written or
//! read beyond routing; the object runs the core [`crate::handle`] in
//! one `transactionSync` (roll­ing back on any recorded SQL error or a
//! 5xx core answer), stages blob bytes as pending rows, places them in
//! R2 with a conditional put (`etagDoesNotMatch *`) plus the `sha256`
//! integrity option over the bytes the object received, and only then
//! commits the blob (sequence number + change row) in a second
//! transaction. A blob GET is authorised by the handler first; only
//! then are R2 bytes streamed to the client.
//!
//! Slice-5 review fixes carried here: no request body is ever set on
//! GET/HEAD rebuilds (C1); transactions use `storage.transactionSync`,
//! never `BEGIN`/`COMMIT` through `exec` (C1); the entry answers
//! unroutable and non-canonical paths itself and shape-checks signed
//! routes, so unauthenticated traffic creates no Durable Object and
//! writes nothing (C3, I2, I5); per-source limiters fail closed, with a
//! second per-vault limiter bounding unauthenticated + creation load
//! (I2); the object creates its schema only on the creation path after
//! signature + gate pass, and sets an alarm only when a vault enters
//! `Deleting` (C3); purge deletes R2 objects, then rows, then releases
//! the object (`deleteAlarm` + `deleteAll`) (I1).
//!
//! Nothing deploys from this module by itself: no resource is created
//! until the maintainer approves the first deploy (wrangler config in the
//! crate root, dry-run only in slice 5).
// Reason: the #[durable_object] macro generates undocumented shim methods
// (constructor glue) that warn at this module's lint level.
#![allow(missing_docs)]

use std::cell::RefCell;
use std::rc::Rc;

use delu_crypt::{BlobId, VaultId};
use delu_ports::{PortError, RandomSource};
use futures::StreamExt as _;
use wasm_bindgen::JsCast;
use worker::{
    Context, DurableObject, Env, Headers, Request, RequestInit, Response, ResponseBody, Result,
    State, durable_object, event,
};

use crate::adapter_support::{
    BAD_SIG_PER_SOURCE_PER_MIN, CORS_ALLOW_HEADERS, CORS_ALLOW_METHODS, CORS_EXPOSE_HEADERS,
    SourceClass, body_cap_for, canonical_vault_id, cors_allowed_origin, default_cors_origins,
    header_value, is_creation, is_creation_check, known_route, parse_challenge_secret,
    parse_cors_origins, signature_shape_ok, signed_route, source_key, unauth_class, vault_segment,
};
use crate::handler::creation_refusal;
use crate::sql_store::{SqlExec, SqlExecError, SqlStore, SqlValue, StagedBlob};
use crate::{BlobState, CreationGate, Limits, ServerConfig, Store, VaultState, creation_allowed};

/// R2 binding name (wrangler config).
const BLOBS_BUCKET: &str = "BLOBS";
/// Durable Object namespace binding name (wrangler config).
const VAULTS_OBJECT: &str = "VAULTS";
/// Rate Limiting bindings (wrangler config): per-source slot/pairing,
/// per-source signed-shape failures, and the per-vault budget.
const SLOT_LIMITER: &str = "SLOT_CHALLENGE_LIMITER";
const PAIRING_LIMITER: &str = "PAIRING_LIMITER";
const SIGNED_LIMITER: &str = "SIGNED_LIMITER";
const VAULT_LIMITER: &str = "VAULT_LIMITER";
/// Soft-delete grace, mirroring the handler's (7 days): the alarm is
/// set for `since_ms + grace`, as an offset from scheduling time.
const DELETE_GRACE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Retry delay while an R2 purge is incomplete (alarm reschedules
/// itself until the prefix is empty, I1).
const PURGE_RETRY_MS: i64 = 60_000;
/// Pairing-sweep delay, mirroring the handler's pairing TTL (10 minutes)
/// plus slack: a created session arms the alarm for this long from now
/// so expired rows are pruned from an idle vault (C02-01 review).
const PAIRING_SWEEP_MS: i64 = 11 * 60 * 1000;

fn now_ms() -> i64 {
    i64::try_from(worker::Date::now().as_millis()).unwrap_or(i64::MAX)
}

/// Randomness for the core's rare draws (pairing ids, delivery batches)
/// from `crypto.getRandomValues`. Never used for key material.
struct CryptoRandomSource;

#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = ["crypto"], js_name = "getRandomValues")]
    fn crypto_get_random_values(buf: &js_sys::Uint8Array);
}

impl RandomSource for CryptoRandomSource {
    fn fill(&mut self, dest: &mut [u8]) -> std::result::Result<(), PortError> {
        for chunk in dest.chunks_mut(65_536) {
            let view =
                js_sys::Uint8Array::new_with_length(u32::try_from(chunk.len()).unwrap_or(u32::MAX));
            crypto_get_random_values(&view);
            view.copy_to(chunk);
        }
        Ok(())
    }
}

/// Infallible JSON error envelope (the shape the core answers with).
fn json_response(status: u16, code: &str, message: &str) -> Response {
    match Response::from_json(&serde_json::json!({
        "error": { "code": code, "message": message }
    })) {
        Ok(response) => response.with_status(status),
        Err(_) => plain_error(status),
    }
}

/// Plain-text fallback used only if building the JSON envelope itself
/// fails (it cannot for our static shapes, but the helper is
/// infallible by construction through the response builder).
fn plain_error(status: u16) -> Response {
    Response::builder()
        .with_status(status)
        .body(ResponseBody::Body(b"Internal Server Error".to_vec()))
}

fn rate_limited_response() -> Response {
    let mut response = json_response(
        429,
        "rate_limited",
        "Too many unauthenticated requests from this source.",
    );
    let _ = response.headers_mut().set("Retry-After", "60");
    response
}

/// Builds the core config from bindings. The challenge secret is required,
/// 64 hex chars, non-zero (shared parser); a missing/invalid binding is a
/// loud 500, never a silently generated per-instance secret. The secret
/// value is never logged.
fn server_config(env: &Env, origin: String) -> std::result::Result<ServerConfig, Response> {
    let secret_hex = env
        .secret("DELU_SYNC_CHALLENGE_SECRET")
        .map_err(|_| config_error())?
        .to_string();
    let challenge_secret = parse_challenge_secret(&secret_hex).map_err(|_| config_error())?;
    let creation_gate = match env.secret("DELU_SYNC_CREATION_SECRET") {
        Ok(secret) => {
            let value = secret.to_string();
            if value.is_empty() {
                CreationGate::Closed
            } else {
                CreationGate::Secret(value)
            }
        }
        Err(_) => CreationGate::Closed,
    };
    Ok(ServerConfig {
        origin,
        creation_gate,
        limits: Limits::default(),
        challenge_secret,
    })
}

fn config_error() -> Response {
    json_response(500, "internal_error", "Server is misconfigured.")
}

/// One Rate Limiting binding call, fail-closed: a missing/misnamed
/// binding or a limiter error answers 503, never a silent pass (I2c).
/// The binding is per-location approximate by design (see the module
/// docs); the per-vault second call plus the object's auth-failure
/// budget bound what reaches one vault's object.
async fn limiter_allow(env: &Env, name: &str, key: &str) -> std::result::Result<bool, Response> {
    let limiter = env.rate_limiter(name).map_err(|_| limiter_unavailable())?;
    let outcome = limiter
        .limit(key.to_owned())
        .await
        .map_err(|_| limiter_unavailable())?;
    Ok(outcome.success)
}

/// What a limiter gate decided: proceed, or answer with this response
/// (429 over the limit, 503 when the limiter itself is unavailable).
enum LimiterGate {
    Allow,
    Answer(Response),
}

async fn limiter_gate(env: &Env, name: &str, key: &str) -> LimiterGate {
    match limiter_allow(env, name, key).await {
        Ok(true) => LimiterGate::Allow,
        Ok(false) => LimiterGate::Answer(rate_limited_response()),
        Err(response) => LimiterGate::Answer(response),
    }
}

fn limiter_unavailable() -> Response {
    json_response(503, "internal_error", "Rate limiter unavailable.")
}

/// Reads the request body through a counted stream, stopping at the
/// route cap (413) and surfacing a broken stream as 400 — never an
/// unbounded buffer, never an empty body on failure (I4).
async fn read_capped_stream(
    req: &mut Request,
    method: &str,
    cap: usize,
) -> std::result::Result<Vec<u8>, Response> {
    // A GET/HEAD request carries no body stream at all in the workers
    // runtime (stream() errors); that is an empty body, not a failure.
    let mut stream = match req.stream() {
        Ok(stream) => stream,
        Err(_) if matches!(method, "GET" | "HEAD") => return Ok(Vec::new()),
        Err(_) => {
            return Err(json_response(
                400,
                "bad_request",
                "The request body could not be read.",
            ));
        }
    };
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| {
            json_response(400, "bad_request", "The request body could not be read.")
        })?;
        if buf.len() + chunk.len() > cap {
            return Err(json_response(
                413,
                "body_too_large",
                "Request body exceeds the adapter cap.",
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

fn declared_too_large(req: &Request, cap: usize) -> bool {
    req.headers()
        .get("content-length")
        .ok()
        .flatten()
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|n| n > cap)
}

/// Entry fetch. Every refusal here happens before any Durable Object is
/// named: unroutable paths and non-canonical vault ids answer 404,
/// unsigned traffic on signed routes answers 401 after the per-source
/// limiter, and unauthenticated classes answer 429 over their
/// per-source or per-vault limit. Only then is the object called.
#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    // CORS for the web client (slice 6), answered at the entry before any
    // Durable Object is named: preflights short-circuit here, and every
    // other answer carries the allow headers when the origin is listed
    // (the local dev port defaults plus the `DELU_SYNC_CORS_ORIGINS` var).
    // No credentials; signed requests carry their own authority.
    let origin = req
        .headers()
        .get("origin")
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut allowlist = default_cors_origins().to_vec();
    if let Ok(extra) = env.var("DELU_SYNC_CORS_ORIGINS") {
        allowlist.extend(parse_cors_origins(&extra.to_string()));
    }
    let allowed = cors_allowed_origin((!origin.is_empty()).then_some(origin.as_str()), &allowlist)
        .map(ToOwned::to_owned);
    let is_preflight = req.method().to_string() == "OPTIONS"
        && allowed.is_some()
        && req
            .headers()
            .get("access-control-request-method")
            .is_ok_and(|value| value.is_some());
    if is_preflight {
        let response = Response::empty()?.with_status(204);
        return Ok(match &allowed {
            Some(origin) => apply_cors(response, origin),
            None => response,
        });
    }
    let response = match fetch_inner(req, &env).await {
        Ok(response) => response,
        Err(_) => json_response(500, "internal_error", "Something went wrong on the server."),
    };
    Ok(match &allowed {
        Some(origin) => apply_cors(response, origin),
        None => response,
    })
}

/// Stamps the CORS headers onto a response by rebuilding it with fresh
/// `Headers` (review H1): a response that came back from a Durable Object
/// stub fetch has immutable headers in workerd, so stamping it in place
/// throws and loses the answer. The body is carried over untouched; on
/// any rebuild failure the caller gets a plain 500 rather than losing
/// the CORS headers silently. Never fails the request on CORS itself.
fn apply_cors(response: Response, origin: &str) -> Response {
    let status = response.status_code();
    let headers = Headers::new();
    for (name, value) in response.headers().entries() {
        let _ = headers.set(&name, &value);
    }
    for (name, value) in [
        ("access-control-allow-origin", origin),
        ("access-control-allow-methods", CORS_ALLOW_METHODS),
        ("access-control-allow-headers", CORS_ALLOW_HEADERS),
        ("access-control-expose-headers", CORS_EXPOSE_HEADERS),
        ("access-control-max-age", "600"),
        ("vary", "Origin"),
    ] {
        let _ = headers.set(name, value);
    }
    let (_, body) = response.into_parts();
    Response::from_body(body).map_or_else(
        |_| plain_error(500),
        |rebuilt| rebuilt.with_status(status).with_headers(headers),
    )
}

async fn fetch_inner(mut req: Request, env: &Env) -> Result<Response> {
    let method = req.method().to_string();
    let path = req.path();
    let source = req
        .headers()
        .get("cf-connecting-ip")?
        .map_or_else(|| "unknown".to_owned(), |ip| source_key(&ip));

    if is_creation(&method, &path) {
        return dispatch_creation(&mut req, env, &method, &source).await;
    }
    if is_creation_check(&method, &path) {
        return creation_check(&req, env, &source).await;
    }
    let Some(segment) = vault_segment(&path) else {
        return Ok(json_response(404, "not_found", "Unknown route."));
    };
    let Some(vault_id) = canonical_vault_id(segment) else {
        return Ok(json_response(404, "not_found", "Unknown route."));
    };
    if !known_route(&method, &path) {
        return Ok(json_response(404, "not_found", "Unknown route."));
    }
    let vault_text = vault_id.to_string();
    if let Some(class) = unauth_class(&method, &path) {
        let (limiter, tag) = match class {
            SourceClass::SlotChallenge => (SLOT_LIMITER, class.tag()),
            SourceClass::Pairing => (PAIRING_LIMITER, class.tag()),
            SourceClass::Signed => (SIGNED_LIMITER, class.tag()),
        };
        if let LimiterGate::Answer(response) =
            limiter_gate(env, limiter, &format!("{tag}:{source}")).await
        {
            return Ok(response);
        }
        if let LimiterGate::Answer(response) =
            limiter_gate(env, VAULT_LIMITER, &format!("vault:{vault_text}")).await
        {
            return Ok(response);
        }
    }
    let headers: Vec<(String, String)> = req.headers().entries().collect();
    if signed_route(&method, &path) && !signature_shape_ok(&headers) {
        if let LimiterGate::Answer(response) =
            limiter_gate(env, SIGNED_LIMITER, &format!("signed:{source}")).await
        {
            return Ok(response);
        }
        return Ok(json_response(
            401,
            "bad_signature",
            "The request signature did not verify.",
        ));
    }
    let cap = body_cap_for(&method, &path);
    if declared_too_large(&req, cap) {
        return Ok(json_response(
            413,
            "body_too_large",
            "Request body exceeds the adapter cap.",
        ));
    }
    let body = match read_capped_stream(&mut req, &method, cap).await {
        Ok(body) => body,
        Err(response) => return Ok(response),
    };
    forward(&req, env, &vault_text, &body, &source).await
}

/// Vault creation at the entry: per-source throttle first, then the
/// counted small-cap body read, the canonical id peek (routing only —
/// the handler still validates everything), the per-vault limiter, and
/// the signature shape check. Nothing reaches an object before all of
/// that passes; a refused creation therefore writes nothing anywhere.
async fn dispatch_creation(
    req: &mut Request,
    env: &Env,
    method: &str,
    source: &str,
) -> Result<Response> {
    if let LimiterGate::Answer(response) =
        limiter_gate(env, SIGNED_LIMITER, &format!("signed:{source}")).await
    {
        return Ok(response);
    }
    let cap = body_cap_for(method, "/v1/vaults");
    if declared_too_large(req, cap) {
        return Ok(json_response(
            413,
            "body_too_large",
            "Request body exceeds the adapter cap.",
        ));
    }
    let body = match read_capped_stream(req, method, cap).await {
        Ok(body) => body,
        Err(response) => return Ok(response),
    };
    let peeked = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|value| {
            value
                .get("vault_id")
                .and_then(serde_json::Value::as_str)
                .and_then(canonical_vault_id)
        });
    let Some(vault_id) = peeked else {
        return Ok(json_response(404, "not_found", "Unknown route."));
    };
    let vault_text = vault_id.to_string();
    if let LimiterGate::Answer(response) =
        limiter_gate(env, VAULT_LIMITER, &format!("vault:{vault_text}")).await
    {
        return Ok(response);
    }
    let headers: Vec<(String, String)> = req.headers().entries().collect();
    if !signature_shape_ok(&headers) {
        return Ok(json_response(
            401,
            "bad_signature",
            "The request signature did not verify.",
        ));
    }
    forward(req, env, &vault_text, &body, source).await
}

/// Says whether creation would be let in, at the entry: it names no vault, so
/// no object is made or called. It spends the same per-source budget as
/// creation.
async fn creation_check(req: &Request, env: &Env, source: &str) -> Result<Response> {
    if let LimiterGate::Answer(response) =
        limiter_gate(env, SIGNED_LIMITER, &format!("signed:{source}")).await
    {
        return Ok(response);
    }
    let config = match server_config(env, String::new()) {
        Ok(config) => config,
        Err(response) => return Ok(response),
    };
    let presented = req.headers().get("X-Delu-Creation-Secret")?;
    if creation_allowed(&config.creation_gate, presented.as_deref()) {
        return Ok(Response::empty()?.with_status(204));
    }
    let (code, message) = creation_refusal(&config.creation_gate);
    Ok(json_response(403, code, message))
}

/// Forwards the (measured) request to the vault object named by the
/// canonical vault id, stamping the caller's source key into an
/// internal header (overwriting any client copy) so the object can
/// charge bad signatures to that source alone (V1).
async fn forward(
    req: &Request,
    env: &Env,
    vault_text: &str,
    body: &[u8],
    source: &str,
) -> Result<Response> {
    let mut rebuilt = rebuild_request(req, body)?;
    rebuilt.headers_mut()?.set("x-delu-source", source)?;
    let namespace = env.durable_object(VAULTS_OBJECT)?;
    let stub = namespace.id_from_name(vault_text)?.get_stub()?;
    stub.fetch_with_request(rebuilt).await
}
/// Rebuilds the (already measured) request for the stub fetch. GET and
/// HEAD never carry a body — the runtime refuses one (C1).
fn rebuild_request(req: &Request, body: &[u8]) -> Result<Request> {
    let url = req.url()?;
    let headers = Headers::new();
    for (name, value) in req.headers().entries() {
        headers.set(&name, &value)?;
    }
    let method = req.method();
    let no_body = matches!(method.to_string().as_str(), "GET" | "HEAD");
    let init = RequestInit {
        method,
        headers,
        body: if no_body {
            None
        } else {
            Some(js_sys::Uint8Array::from(body).into())
        },
        ..Default::default()
    };
    Request::new_with_init(url.as_ref(), &init)
}

/// `SqlExec` over the Durable Object SQLite storage API.
#[derive(Clone)]
struct WorkerdExec(worker::SqlStorage);

impl SqlExec for WorkerdExec {
    fn exec(
        &self,
        query: &str,
        params: &[SqlValue],
    ) -> std::result::Result<Vec<Vec<SqlValue>>, SqlExecError> {
        let values: Vec<worker::SqlStorageValue> = params
            .iter()
            .map(|param| match param {
                SqlValue::Null => worker::SqlStorageValue::Null,
                SqlValue::Integer(i) => worker::SqlStorageValue::Integer(*i),
                SqlValue::Text(s) => worker::SqlStorageValue::String(s.clone()),
                SqlValue::Blob(b) => worker::SqlStorageValue::Blob(b.clone()),
            })
            .collect();
        let cursor = self.0.exec(query, Some(values)).map_err(|_| SqlExecError)?;
        let mut rows = Vec::new();
        for row in cursor.raw() {
            let row = row.map_err(|_| SqlExecError)?;
            rows.push(
                row.into_iter()
                    .map(|value| match value {
                        worker::SqlStorageValue::Null
                        | worker::SqlStorageValue::Boolean(_)
                        | worker::SqlStorageValue::Float(_) => SqlValue::Null,
                        worker::SqlStorageValue::Integer(i) => SqlValue::Integer(i),
                        worker::SqlStorageValue::String(s) => SqlValue::Text(s),
                        worker::SqlStorageValue::Blob(b) => SqlValue::Blob(b),
                    })
                    .collect(),
            );
        }
        Ok(rows)
    }
}

type SharedStore = Rc<RefCell<SqlStore<WorkerdExec>>>;

/// One Durable Object per vault (SQLite storage, wrangler export
/// `VaultObject`): authorises every call, owns sequencing, stages blob
/// bytes to R2, and purges tombstones from its alarm.
#[allow(missing_docs)]
#[durable_object]
pub struct VaultObject {
    state: State,
    env: Env,
    // Bad signatures per source this minute, keyed by the entry-set
    // `x-delu-source` header (V1): only the offending source is
    // refused, never the vault. Bounded (4096 sources, window-pruned).
    bad_sig: RefCell<std::collections::HashMap<String, (i64, u32)>>,
    // Sources whose persisted bad-signature count has been loaded
    // this window (R4 wake-up seeding), pruned by window.
    bad_loaded: RefCell<std::collections::HashSet<String>>,
    // Per-vault rate windows, owned by this instance and lent to each
    // request's store (N1); past a quarter of their limits they
    // persist lazily to SQL and reload on wake (V2).
    counters: crate::sql_store::SharedCounters,
}
impl VaultObject {
    fn vault_id(&self) -> Option<VaultId> {
        self.state
            .id()
            .name()
            .and_then(|name| canonical_vault_id(&name))
    }

    fn blob_key(vault_id: &VaultId, blob_id: &BlobId) -> String {
        format!("{vault_id}/{blob_id}")
    }

    fn make_store(&self) -> SharedStore {
        Rc::new(RefCell::new(SqlStore::with_shared_counters(
            WorkerdExec(self.state.storage().sql()),
            self.counters.clone(),
        )))
    }

    /// Runs `f` inside `storage.transactionSync`: the runtime commits
    /// the synchronous stretch atomically and rolls everything back if
    /// the callback throws — which it does when the store recorded an
    /// SQL error or `fail` says the result is a failure (C1, M1).
    /// Returns `None` on rollback (the caller answers 500).
    fn run_tx<R, F, P>(&self, store: &SharedStore, f: F, fail: P) -> Option<R>
    where
        F: FnOnce(&mut SqlStore<WorkerdExec>) -> R + 'static,
        P: Fn(&R, &SqlStore<WorkerdExec>) -> bool + 'static,
        R: 'static,
    {
        let out: Rc<RefCell<Option<R>>> = Rc::new(RefCell::new(None));
        let out_clone = out.clone();
        let store_clone = store.clone();
        let inner: Box<dyn FnOnce() -> std::result::Result<(), wasm_bindgen::JsValue>> =
            Box::new(move || {
                let mut store = store_clone.borrow_mut();
                let result = f(&mut store);
                let bad = store.has_error() || fail(&result, &store);
                *out_clone.borrow_mut() = Some(result);
                if bad {
                    Err(wasm_bindgen::JsValue::from_str("delu: rollback"))
                } else {
                    Ok(())
                }
            });
        let callback = wasm_bindgen::closure::Closure::once_assert_unwind_safe(inner);
        let storage_js = self.storage_js_value()?;
        let func_value = js_sys::Reflect::get(
            &storage_js,
            &wasm_bindgen::JsValue::from_str("transactionSync"),
        )
        .ok()?;
        let func: js_sys::Function = func_value.dyn_into().ok()?;
        let callback_js: &wasm_bindgen::JsValue = callback.as_ref();
        let result = func.call1(&storage_js, callback_js);
        drop(callback);
        result.ok()?;
        out.borrow_mut().take()
    }

    fn storage_js_value(&self) -> Option<wasm_bindgen::JsValue> {
        let storage = self.state.as_raw().storage().ok()?;
        Some(storage.unchecked_into())
    }

    fn bad_sig_exceeded(&self, source: &str, now: i64) -> bool {
        let window = now.div_euclid(60_000);
        self.bad_sig
            .borrow()
            .get(source)
            .is_some_and(|(w, count)| *w == window && *count >= BAD_SIG_PER_SOURCE_PER_MIN)
    }

    fn note_bad_sig(&self, source: &str, now: i64) -> u32 {
        let window = now.div_euclid(60_000);
        let mut map = self.bad_sig.borrow_mut();
        map.retain(|_, (w, _)| *w + 1 >= window);
        if !map.contains_key(source)
            && map.len() >= 4096
            && let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (w, _))| *w)
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
        let entry = map.entry(source.to_owned()).or_insert((window, 0));
        if entry.0 != window {
            *entry = (window, 0);
        }
        entry.1 += 1;
        entry.1
    }

    /// Seeds this source's count from SQL the first time it is seen
    /// in a window (R4 wake-up), pruned like the store's loaded set.
    fn load_bad_sig(&self, store: &SharedStore, source: &str, now: i64) {
        let window = now.div_euclid(60_000);
        self.bad_loaded
            .borrow_mut()
            .retain(|key| match key.rsplit_once('@') {
                Some((_, b)) => b.parse::<i64>().map_or(true, |b| b + 1 >= window),
                None => true,
            });
        if !self
            .bad_loaded
            .borrow_mut()
            .insert(format!("{source}@{window}"))
        {
            return;
        }
        let stored = store.borrow().bad_sig_count(source, window);
        if stored > 0 {
            let mut map = self.bad_sig.borrow_mut();
            let entry = map.entry(source.to_owned()).or_insert((window, 0));
            if entry.0 == window {
                entry.1 = entry.1.max(stored);
            } else {
                *entry = (window, stored);
            }
        }
    }

    /// Counts a `401 bad_signature` against its source and persists
    /// the count lazily (R4), in its own small transaction.
    fn note_bad_sig_and_persist(
        &self,
        store: &SharedStore,
        source: &str,
        response: &crate::Response,
    ) {
        if response.status != 401 || !is_bad_signature(&response.body) {
            return;
        }
        let bucket = now_ms().div_euclid(60_000);
        let count = self.note_bad_sig(source, now_ms());
        let source_for_tx = source.to_owned();
        let _ = self.run_tx(
            store,
            move |s| s.record_bad_sig(&source_for_tx, bucket, count),
            |&(), _| false,
        );
    }

    /// Places staged blob bytes in R2 (conditional put + `sha256` over
    /// the received bytes). A put that stored but whose answer was lost
    /// (`Ok(None)` on the retry) is accepted when a `head` shows the
    /// matching SHA-256 checksum (C2). Bytes move by value, once.
    async fn flush_blobs(
        &self,
        staged: Vec<StagedBlob>,
        vault_id: &VaultId,
    ) -> std::result::Result<(), ()> {
        if staged.is_empty() {
            return Ok(());
        }
        let bucket = self.env.bucket(BLOBS_BUCKET).map_err(|_| ())?;
        for blob in staged {
            let key = Self::blob_key(vault_id, &blob.blob_id);
            let put = bucket
                .put(key.clone(), blob.bytes)
                .only_if(worker::Conditional {
                    etag_matches: None,
                    etag_does_not_match: Some("*".to_owned()),
                    ..Default::default()
                })
                .sha256(blob.sha256.to_vec())
                .execute()
                .await;
            match put {
                Ok(Some(_)) => {}
                Ok(None) => {
                    let head = bucket.head(key).await.map_err(|_| ())?;
                    let Some(object) = head else {
                        return Err(());
                    };
                    if object.checksum().sha256.as_deref() != Some(&blob.sha256[..]) {
                        return Err(());
                    }
                }
                Err(_) => return Err(()),
            }
        }
        Ok(())
    }

    /// Deletes the R2 objects of rows the committed request dropped. A
    /// failure leaves them until the vault is deleted.
    async fn delete_blobs(&self, vault_id: &VaultId, dropped: &[BlobId]) {
        if dropped.is_empty() {
            return;
        }
        let keys: Vec<String> = dropped
            .iter()
            .map(|blob_id| Self::blob_key(vault_id, blob_id))
            .collect();
        if let Ok(bucket) = self.env.bucket(BLOBS_BUCKET) {
            // The most one call takes.
            for chunk in keys.chunks(1000) {
                let _ = bucket.delete_multiple(chunk.to_vec()).await;
            }
        }
    }

    /// Deletes every R2 object under the vault prefix, in pages,
    /// restarting the listing until a page comes back empty (I1).
    async fn purge_r2_prefix(&self, vault_id: &VaultId) -> std::result::Result<(), ()> {
        let bucket = self.env.bucket(BLOBS_BUCKET).map_err(|_| ())?;
        let prefix = format!("{vault_id}/");
        for _ in 0..10_000 {
            let page = bucket
                .list()
                .prefix(prefix.clone())
                .limit(1000)
                .execute()
                .await
                .map_err(|_| ())?;
            let keys: Vec<String> = page.objects().iter().map(worker::Object::key).collect();
            if keys.is_empty() {
                return Ok(());
            }
            bucket.delete_multiple(keys).await.map_err(|_| ())?;
        }
        Err(())
    }

    /// Sets/clears the purge alarm to match the vault's state. The
    /// alarm exists only while a deletion is pending (C3): an Active
    /// vault has none, a Deleting one fires at `since + grace`.
    async fn sync_alarm(&self, vault_id: &VaultId, store: &SharedStore) {
        // An unreadable row is not "no vault": leave the alarm alone
        // rather than clearing it on a transient SQL failure (m3).
        if store.borrow().has_error() {
            return;
        }
        let storage = self.state.storage();
        let state = store.borrow().vault(vault_id).map(|record| record.state);
        if let Some(VaultState::Deleting { since_ms }) = state {
            if storage.get_alarm().await.unwrap_or(None).is_none() {
                let offset = (since_ms + DELETE_GRACE_MS - now_ms()).max(PURGE_RETRY_MS);
                let _ = storage.set_alarm(offset).await;
            }
        } else if matches!(state, Some(VaultState::Active))
            && storage.get_alarm().await.unwrap_or(None).is_some()
        {
            let _ = storage.delete_alarm().await;
        }
    }

    /// Rewrites the placeholder seq (0) in a blob-PUT response with the
    /// committed sequence number (handler phase one cannot know it yet).
    fn rewrite_seq(response: &mut crate::Response, seq: u64) {
        if let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(&response.body)
            && value.get("seq").is_some()
        {
            value["seq"] = serde_json::json!(seq);
            if let Ok(bytes) = serde_json::to_vec(&value) {
                response.body = bytes;
            }
        }
    }
}

#[allow(missing_docs)]
impl DurableObject for VaultObject {
    fn new(state: State, env: Env) -> Self {
        Self {
            state,
            env,
            bad_sig: RefCell::new(std::collections::HashMap::new()),
            bad_loaded: RefCell::new(std::collections::HashSet::new()),
            counters: crate::sql_store::SharedCounters::new(),
        }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        match self.fetch_inner(req).await {
            Ok(response) => Ok(response),
            Err(_) => Ok(json_response(
                500,
                "internal_error",
                "Something went wrong on the server.",
            )),
        }
    }

    async fn alarm(&self) -> Result<Response> {
        self.alarm_inner().await
    }
}

impl VaultObject {
    async fn fetch_inner(&self, mut req: Request) -> Result<Response> {
        let method = req.method().to_string();
        let url = req.url()?;
        let origin = match self.env.var("DELU_SYNC_ORIGIN") {
            Ok(value) => value.to_string(),
            Err(_) => format!("{}://{}", url.scheme(), url.host_str().unwrap_or_default()),
        };
        let config = match server_config(&self.env, origin) {
            Ok(config) => config,
            Err(response) => return Ok(response),
        };
        let Some(vault_id) = self.vault_id() else {
            return Ok(json_response(404, "not_found", "Unknown route."));
        };
        let path = url.path().to_owned();
        let cap = body_cap_for(&method, &path);
        if declared_too_large(&req, cap) {
            return Ok(json_response(
                413,
                "body_too_large",
                "Request body exceeds the adapter cap.",
            ));
        }
        let body = match read_capped_stream(&mut req, &method, cap).await {
            Ok(body) => body,
            Err(response) => return Ok(response),
        };
        let headers: Vec<(String, String)> = req.headers().entries().collect();
        let path_and_query = match url.query() {
            Some(query) if !query.is_empty() => format!("{path}?{query}"),
            _ => path.clone(),
        };
        // Per-source bad-signature budget (V1): past it, THIS source's
        // signed calls are refused before the handler runs; other
        // sources (the owner) are unaffected. The count reloads from
        // SQL on wake (R4), so hibernation cannot reset it past the
        // lazy-persistence threshold.
        let source = header_value(&headers, "x-delu-source")
            .unwrap_or("unknown")
            .to_owned();
        let store = self.make_store();
        self.load_bad_sig(&store, &source, now_ms());
        if signed_route(&method, &path) && self.bad_sig_exceeded(&source, now_ms()) {
            return Ok(rate_limited_response());
        }
        let is_blob_get = method == "GET" && blob_id_from_path(&path).is_some();
        let core_request = crate::Request {
            method: method.clone(),
            path: path_and_query.clone(),
            headers,
            body,
        };
        store.borrow_mut().set_defer_purge(true);
        let request_for_tx = core_request;
        let Some(mut response) = self.run_tx(
            &store,
            move |s| {
                let mut rng = CryptoRandomSource;
                crate::handle(s, &config, request_for_tx, now_ms(), &mut rng)
            },
            |response: &crate::Response, _| response.status >= 500,
        ) else {
            return Ok(json_response(
                500,
                "internal_error",
                "Something went wrong on the server.",
            ));
        };
        self.note_bad_sig_and_persist(&store, &source, &response);
        let dropped = store.borrow_mut().take_dropped();
        self.delete_blobs(&vault_id, &dropped).await;
        if let Some(read) = self
            .read_from_r2(&store, &vault_id, is_blob_get, &path, &response)
            .await
        {
            return Ok(read);
        }
        match self
            .finish_after_handle(&store, &vault_id, &mut response)
            .await
        {
            Ok(true) => return Ok(to_worker_response(response)),
            Ok(false) => {}
            Err(response) => return Ok(response),
        }
        // Only delete transitions change what sync_alarm decides (m4):
        // skip the extra vault read + getAlarm on every other request.
        let vault_root = format!("/v1/vaults/{vault_id}");
        if (method == "DELETE" && path == vault_root)
            || (method == "POST" && path == format!("{vault_root}/cancel-delete"))
        {
            self.sync_alarm(&vault_id, &store).await;
        }
        self.arm_pairing_sweep(&method, &path, &vault_root, response.status)
            .await;
        Ok(to_worker_response(response))
    }
    /// Arms the pairing-sweep alarm after a successful session creation
    /// (C02-01 review): expired rows are then pruned even if the vault
    /// goes idle. The handler also prunes on each creation and caps
    /// live sessions, so this only reclaims abandoned rows. An earlier
    /// alarm (a pending deletion) stays; `alarm_inner` prunes on every
    /// firing regardless of why the alarm was set.
    async fn arm_pairing_sweep(&self, method: &str, path: &str, vault_root: &str, status: u16) {
        if method != "POST" || path != format!("{vault_root}/pairings") || status != 201 {
            return;
        }
        let storage = self.state.storage();
        let sweep_at = now_ms().saturating_add(PAIRING_SWEEP_MS);
        match storage.get_alarm().await.unwrap_or(None) {
            Some(existing) if existing <= sweep_at => {}
            _ => {
                let _ = storage.set_alarm(PAIRING_SWEEP_MS).await;
            }
        }
    }

    /// After a committed handler phase one: place staged bytes in R2
    /// and commit them (assigning sequence numbers), then — if the
    /// handler asked for a lazy purge — delete R2 objects, rows, and
    /// this object. `Ok(true)` means the object is gone and the caller
    /// must answer with the already-built response as-is.
    async fn finish_after_handle(
        &self,
        store: &SharedStore,
        vault_id: &VaultId,
        response: &mut crate::Response,
    ) -> std::result::Result<bool, Response> {
        let vault_id = *vault_id;
        let staged = store.borrow_mut().take_staged();
        if !staged.is_empty() {
            let single = (staged.len() == 1).then(|| staged[0].blob_id);
            if self.flush_blobs(staged, &vault_id).await.is_err() {
                return Err(json_response(
                    500,
                    "internal_error",
                    "Blob store unavailable; nothing was stored.",
                ));
            }
            if let Some(blob_id) = single {
                let seq = self.run_tx(
                    store,
                    move |s| s.commit_blob(&vault_id, &blob_id),
                    |_, _| false,
                );
                match seq {
                    Some(Some(seq)) => Self::rewrite_seq(response, seq),
                    _ => {
                        return Err(json_response(
                            500,
                            "internal_error",
                            "Something went wrong on the server.",
                        ));
                    }
                }
            }
        }
        if store.borrow().purge_requested() {
            match self.purge_r2_prefix(&vault_id).await {
                Ok(()) => {
                    let _ = self.run_tx(store, move |s| s.purge_now(&vault_id), |&(), _| false);
                    let storage = self.state.storage();
                    let _ = storage.delete_alarm().await;
                    if storage.delete_all().await.is_err() {
                        let _ = storage.set_alarm(PURGE_RETRY_MS).await;
                    }
                }
                Err(()) => {
                    let _ = self.state.storage().set_alarm(PURGE_RETRY_MS).await;
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// The answer to a read that phase one authorised and counted (every
    /// refusal is already answered, with its own code) but cannot serve: the
    /// bytes are in R2. `None` for any other request.
    async fn read_from_r2(
        &self,
        store: &SharedStore,
        vault_id: &VaultId,
        is_blob_get: bool,
        path: &str,
        response: &crate::Response,
    ) -> Option<Response> {
        let read = if response
            .headers
            .iter()
            .any(|(name, _)| name == crate::BLOBS_ELSEWHERE)
        {
            self.batch_blobs(vault_id, &response.body).await
        } else if is_blob_get
            && response.status == 404
            && is_error_code(&response.body, "not_found")
            && let Some(blob_id) = blob_id_from_path(path)
            && matches!(
                store.borrow().blob_state(vault_id, &blob_id),
                Some(BlobState::Stored { .. })
            )
        {
            // Only now touch R2, and stream it (I3).
            self.stream_blob(vault_id, &blob_id).await
        } else {
            return None;
        };
        Some(
            read.unwrap_or_else(|_| {
                json_response(503, "internal_error", "Blob store unavailable.")
            }),
        )
    }

    /// Builds the reply to an authorised batched read from R2, six at a time
    /// (the Workers limit on open connections). One object missing there is
    /// answered as not there, and the read of it alone says what is wrong.
    async fn batch_blobs(&self, vault_id: &VaultId, plan: &[u8]) -> Result<Response> {
        let plan: Vec<(String, bool)> = serde_json::from_slice(plan)?;
        let bucket = self.env.bucket(BLOBS_BUCKET)?;
        let reads = plan.into_iter().map(|(id, stored)| {
            let bucket = &bucket;
            async move {
                let blob_id: BlobId = id
                    .parse()
                    .map_err(|_| worker::Error::RustError("bad blob id".into()))?;
                let object = if stored {
                    bucket
                        .get(Self::blob_key(vault_id, &blob_id))
                        .execute()
                        .await?
                } else {
                    None
                };
                let bytes = match object.as_ref().and_then(worker::Object::body) {
                    Some(body) => Some(body.bytes().await?),
                    None => None,
                };
                Ok::<_, worker::Error>((blob_id, bytes))
            }
        });
        let mut reply = Vec::new();
        let mut reads = futures::stream::iter(reads).buffered(6);
        while let Some(read) = reads.next().await {
            let (blob_id, bytes) = read?;
            crate::push_blob(&mut reply, blob_id, bytes.as_deref());
        }
        let headers = Headers::new();
        headers.set("Content-Type", "application/octet-stream")?;
        Ok(Response::from_bytes(reply)?.with_headers(headers))
    }

    /// Streams one authorised blob from R2 (row already proven stored).
    async fn stream_blob(&self, vault_id: &VaultId, blob_id: &BlobId) -> Result<Response> {
        let bucket = self.env.bucket(BLOBS_BUCKET)?;
        let object = bucket
            .get(Self::blob_key(vault_id, blob_id))
            .execute()
            .await?
            .ok_or_else(|| worker::Error::RustError("blob missing in R2".into()))?;
        let body = object
            .body()
            .ok_or_else(|| worker::Error::RustError("blob missing in R2".into()))?;
        let stream = body.response_body()?;
        let headers = Headers::new();
        headers.set("Content-Type", "application/octet-stream")?;
        Ok(Response::from_body(stream)?
            .with_status(200)
            .with_headers(headers))
    }

    async fn alarm_inner(&self) -> Result<Response> {
        let storage = self.state.storage();
        let Some(vault_id) = self.vault_id() else {
            let _ = storage.delete_alarm().await;
            let _ = storage.delete_all().await;
            return Response::empty();
        };
        let store = self.make_store();
        let record = store.borrow().vault(&vault_id);
        if store.borrow().has_error() {
            // Unreadable is not "no vault": reschedule instead of
            // deleting everything on a transient read failure (m3).
            let _ = storage.set_alarm(PURGE_RETRY_MS).await;
            return Response::empty();
        }
        let Some(record) = record else {
            // No vault row (never created, or already purged): release.
            let _ = storage.delete_alarm().await;
            if storage.delete_all().await.is_err() {
                let _ = storage.set_alarm(PURGE_RETRY_MS).await;
            }
            return Response::empty();
        };
        // Every alarm firing sweeps expired pairing sessions first
        // (C02-01 review): deletion alarms and pairing-sweep alarms
        // share this path, and pruning is idempotent.
        let _ = self.run_tx(
            &store,
            move |s| s.prune_expired_pairings(&vault_id, now_ms()),
            |_, _| false,
        );
        match record.state {
            VaultState::Active => {
                let _ = storage.delete_alarm().await;
            }
            VaultState::Deleting { since_ms } => {
                if now_ms().saturating_sub(since_ms) >= DELETE_GRACE_MS {
                    match self.purge_r2_prefix(&vault_id).await {
                        Ok(()) => {
                            let _ = self.run_tx(
                                &store,
                                move |s| {
                                    s.set_defer_purge(false);
                                    crate::purge_if_due(s, &vault_id, now_ms())
                                },
                                |_, _| false,
                            );
                            let _ = storage.delete_alarm().await;
                            if storage.delete_all().await.is_err() {
                                // Rows are gone but storage remains:
                                // the retry alarm re-enters above and
                                // finishes the release (m3).
                                let _ = storage.set_alarm(PURGE_RETRY_MS).await;
                            }
                        }
                        Err(()) => {
                            let _ = storage.set_alarm(PURGE_RETRY_MS).await;
                        }
                    }
                } else {
                    let offset = (since_ms + DELETE_GRACE_MS - now_ms()).max(PURGE_RETRY_MS);
                    let _ = storage.set_alarm(offset).await;
                }
            }
        }
        Response::empty()
    }
}

fn is_bad_signature(body: &[u8]) -> bool {
    is_error_code(body, "bad_signature")
}

fn is_error_code(body: &[u8], code: &str) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|value| value["error"]["code"].as_str() == Some(code))
}

/// Parses the blob id from a `…/blobs/{id}` path (query ignored).
fn blob_id_from_path(path: &str) -> Option<BlobId> {
    let segments: Vec<&str> = path.split('?').next().unwrap_or(path).split('/').collect();
    if segments.len() == 6 && segments[4] == "blobs" {
        segments[5].parse().ok()
    } else {
        None
    }
}

/// Converts the core response to a Worker response (status, headers,
/// bytes verbatim — including any `Retry-After`).
fn to_worker_response(response: crate::Response) -> Response {
    let headers = Headers::new();
    for (name, value) in &response.headers {
        let _ = headers.set(name, value);
    }
    Response::from_bytes(response.body).map_or_else(
        |_| plain_error(500),
        |r| r.with_status(response.status).with_headers(headers),
    )
}
