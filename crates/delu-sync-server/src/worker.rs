//! Cloudflare Worker adapter: a thin fetch entry
//! routes each request to the per-vault Durable Object (SQLite-backed,
//! [`crate::sql_store::SqlStore`]); the object runs the core
//! [`crate::handle`] in one `transactionSync` (rolling back on any recorded
//! SQL error or a 5xx core answer). File bytes are rows in the same database,
//! so a request's writes are all kept or none are.
//!
//! Slice-5 review fixes carried here: no request body is ever set on
//! GET/HEAD rebuilds (C1); transactions use `storage.transactionSync`,
//! never `BEGIN`/`COMMIT` through `exec` (C1); the entry answers
//! unroutable and non-canonical paths itself and shape-checks signed
//! routes, so unauthenticated traffic creates no Durable Object and
//! writes nothing (C3, I2, I5); per-source limiters fail closed, with a
//! no limiter shared by all sources of one library, which anyone with its id
//! could spend to shut the recovery key out; the object creates its schema only on the creation path after
//! signature + gate pass, and sets an alarm only when a vault enters
//! `Deleting` (C3); a purge releases the object (`deleteAlarm` +
//! `deleteAll`), which drops its whole database.
//!
//! A database at its size limit and a spent daily allowance are answered as
//! [`StorageRefusal`]s, not as a fault.
//!
//! Nothing deploys from this module by itself: no resource is created
//! until the maintainer approves the first deploy (wrangler config in the
//! crate root, dry-run only in slice 5).
// Reason: the #[durable_object] macro generates undocumented shim methods
// (constructor glue) that warn at this module's lint level.
#![allow(missing_docs)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use delu_crypt::VaultId;
use delu_ports::{PortError, RandomSource};
use futures::StreamExt as _;
use wasm_bindgen::JsCast;
use worker::{
    Context, DurableObject, Env, Headers, Request, RequestInit, Response, ResponseBody, Result,
    State, durable_object, event,
};

use crate::adapter_support::{
    BAD_SIG_PER_SOURCE_PER_MIN, CORS_ALLOW_HEADERS, CORS_ALLOW_METHODS, CORS_EXPOSE_HEADERS,
    SourceClass, StorageRefusal, body_cap_for, canonical_vault_id, challenge_secret_from_setup,
    cors_allowed_origin, default_cors_origins, header_value, is_bad_signature, is_creation,
    is_creation_check, known_route, parse_cors_origins, signature_shape_ok, signed_route,
    source_key, unauth_class, vault_segment,
};
use crate::handler::creation_refusal;
use crate::sql_store::{SqlExec, SqlExecError, SqlStore, SqlValue};
use crate::{
    CreationGate, Limits, SERVER_VERSION, ServerConfig, Store, VERSION_HEADER, VaultState,
    creation_allowed,
};

/// Durable Object namespace binding name (wrangler config).
const VAULTS_OBJECT: &str = "VAULTS";
/// Rate Limiting bindings (wrangler config): per-source slot/pairing,
/// and per-source signed-shape failures.
const SLOT_LIMITER: &str = "SLOT_CHALLENGE_LIMITER";
const PAIRING_LIMITER: &str = "PAIRING_LIMITER";
const SIGNED_LIMITER: &str = "SIGNED_LIMITER";
/// Soft-delete grace, mirroring the handler's (7 days): the alarm is
/// set for `since_ms + grace`, as an offset from scheduling time.
const DELETE_GRACE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Retry delay while releasing a purged vault's storage fails.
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

/// Builds the core config from bindings. The Worker has one secret,
/// `DELU_SYNC_CREATION_SECRET`: it lets a library be made, and the key that
/// signs recovery challenges is derived from it. A missing or weak one is a
/// loud 500, never a generated stand-in. The value is never logged.
fn server_config(env: &Env, origin: String) -> std::result::Result<ServerConfig, Response> {
    let secret = env
        .secret("DELU_SYNC_CREATION_SECRET")
        .map_err(|_| config_error())?
        .to_string();
    let challenge_secret = challenge_secret_from_setup(&secret).ok_or_else(config_error)?;
    Ok(ServerConfig {
        origin,
        creation_gate: CreationGate::Secret(secret),
        limits: Limits::default(),
        challenge_secret,
    })
}

fn config_error() -> Response {
    json_response(
        500,
        "internal_error",
        "The server's setup password has to be 32 or more of 0-9 and a-f, as openssl rand -hex 32 prints.",
    )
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
/// per-source limit. Only then is the object called.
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
        return Ok(stamp(response, allowed.as_deref()));
    }
    let response = match fetch_inner(req, &env).await {
        Ok(response) => response,
        Err(_) => json_response(500, "internal_error", "Something went wrong on the server."),
    };
    Ok(stamp(response, allowed.as_deref()))
}

/// Stamps what every answer carries, the server's version, and the CORS
/// headers for a listed origin, onto a response by rebuilding it with fresh
/// `Headers` (review H1): a response that came back from a Durable Object
/// stub fetch has immutable headers in workerd, so stamping it in place
/// throws and loses the answer. The body is carried over untouched; on
/// any rebuild failure the caller gets a plain 500 rather than losing
/// the headers silently. Never fails the request on CORS itself.
fn stamp(response: Response, origin: Option<&str>) -> Response {
    let status = response.status_code();
    let headers = Headers::new();
    for (name, value) in response.headers().entries() {
        let _ = headers.set(&name, &value);
    }
    let _ = headers.set(VERSION_HEADER, &SERVER_VERSION.to_string());
    if let Some(origin) = origin {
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

    // Before any route, unknown ones too: a server without its secret does
    // nothing for anyone.
    let config = match server_config(env, String::new()) {
        Ok(config) => config,
        Err(response) => return Ok(response),
    };
    if is_creation(&method, &path) {
        return dispatch_creation(&mut req, env, &method, &source).await;
    }
    if is_creation_check(&method, &path) {
        return creation_check(&req, env, &config.creation_gate, &source).await;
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
/// the handler still validates everything) and the signature shape check. Nothing reaches an object before all of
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
async fn creation_check(
    req: &Request,
    env: &Env,
    gate: &CreationGate,
    source: &str,
) -> Result<Response> {
    if let LimiterGate::Answer(response) =
        limiter_gate(env, SIGNED_LIMITER, &format!("signed:{source}")).await
    {
        return Ok(response);
    }
    let presented = req.headers().get("X-Delu-Creation-Secret")?;
    if creation_allowed(gate, presented.as_deref()) {
        return Ok(Response::empty()?.with_status(204));
    }
    let (code, message) = creation_refusal(gate);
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
    // With the day's allowance spent an object cannot even start.
    match stub.fetch_with_request(rebuilt).await {
        Ok(response) => Ok(response),
        Err(error) => match StorageRefusal::of(&error.to_string()) {
            Some(refusal) => Ok(to_worker_response(refusal.response(now_ms()))),
            None => Err(error),
        },
    }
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

/// Where a refusal by Cloudflare's storage is noted for the request under
/// way, so that it is answered as one.
type Refused = Rc<Cell<Option<StorageRefusal>>>;

/// `SqlExec` over the Durable Object SQLite storage API.
#[derive(Clone)]
struct WorkerdExec {
    sql: worker::SqlStorage,
    refused: Refused,
}

impl WorkerdExec {
    fn failed(&self, error: &worker::Error) -> SqlExecError {
        if let Some(refusal) = StorageRefusal::of(&error.to_string()) {
            self.refused.set(Some(refusal));
        }
        SqlExecError
    }
}

impl SqlExec for WorkerdExec {
    // Asked of the runtime itself (developers.cloudflare.com/durable-objects/api/sqlite-storage-api/#databasesize).
    fn database_size(&self) -> std::result::Result<u64, SqlExecError> {
        Ok(u64::try_from(self.sql.database_size()).unwrap_or(u64::MAX))
    }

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
        let cursor = self
            .sql
            .exec(query, Some(values))
            .map_err(|error| self.failed(&error))?;
        let mut rows = Vec::new();
        for row in cursor.raw() {
            let row = row.map_err(|error| self.failed(&error))?;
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
/// `VaultObject`): authorises every call, owns sequencing, keeps the file
/// bytes, and purges tombstones from its alarm.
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
    // Why the storage refused the request under way, if it did. The object
    // awaits nothing between a transaction and the read of this.
    refused: Refused,
}
impl VaultObject {
    fn vault_id(&self) -> Option<VaultId> {
        self.state
            .id()
            .name()
            .and_then(|name| canonical_vault_id(&name))
    }

    fn make_store(&self) -> SharedStore {
        Rc::new(RefCell::new(SqlStore::with_shared_counters(
            WorkerdExec {
                sql: self.state.storage().sql(),
                refused: self.refused.clone(),
            },
            self.counters.clone(),
        )))
    }

    /// Runs `f` inside `storage.transactionSync`: the runtime commits
    /// the synchronous stretch atomically and rolls everything back if
    /// the callback throws — which it does when the store recorded an
    /// SQL error or `fail` says the result is a failure (C1, M1).
    /// Returns `None` when the storage failed (the caller answers 500, or the
    /// storage's own refusal). A result only `fail` turned down is rolled
    /// back and still returned, as the self-hosted server does: the protocol's
    /// 507 reaches the device.
    fn run_tx<R, F, P>(&self, store: &SharedStore, f: F, fail: P) -> Option<R>
    where
        F: FnOnce(&mut SqlStore<WorkerdExec>) -> R + 'static,
        P: Fn(&R, &SqlStore<WorkerdExec>) -> bool + 'static,
        R: 'static,
    {
        let out: Rc<RefCell<Option<R>>> = Rc::new(RefCell::new(None));
        let out_clone = out.clone();
        let store_clone = store.clone();
        let declined = Rc::new(Cell::new(false));
        let declined_clone = declined.clone();
        let inner: Box<dyn FnOnce() -> std::result::Result<(), wasm_bindgen::JsValue>> =
            Box::new(move || {
                let mut store = store_clone.borrow_mut();
                let result = f(&mut store);
                let errored = store.has_error();
                declined_clone.set(!errored && fail(&result, &store));
                *out_clone.borrow_mut() = Some(result);
                if errored || declined_clone.get() {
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
        // The commit itself can be refused.
        if let Err(error) = &result
            && let Some(refusal) = StorageRefusal::of(&format!("{error:?}"))
        {
            self.refused.set(Some(refusal));
        }
        if !declined.get() {
            result.ok()?;
        }
        out.borrow_mut().take()
    }

    /// The answer to a request whose writes were rolled back.
    fn failure(&self) -> Response {
        match self.refused.take() {
            Some(refusal) => to_worker_response(refusal.response(now_ms())),
            None => json_response(500, "internal_error", "Something went wrong on the server."),
        }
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

    /// Sets the alarm to match the vault's state. A Deleting vault's fires at
    /// `since + grace` (C3). An Active one has no purge to wait for: its alarm
    /// comes no later than a pairing sweep, which a waiting pairing still needs
    /// and which drops it once run.
    async fn sync_alarm(&self, vault_id: &VaultId, store: &SharedStore) {
        // An unreadable row is not "no vault": leave the alarm alone
        // rather than clearing it on a transient SQL failure (m3).
        if store.borrow().has_error() {
            return;
        }
        let storage = self.state.storage();
        let state = store.borrow().vault(vault_id).map(|record| record.state);
        if let Some(VaultState::Deleting { since_ms, .. }) = state {
            if storage.get_alarm().await.unwrap_or(None).is_none() {
                let offset = (since_ms + DELETE_GRACE_MS - now_ms()).max(PURGE_RETRY_MS);
                let _ = storage.set_alarm(offset).await;
            }
        } else if matches!(state, Some(VaultState::Active)) {
            let sweep_at = now_ms().saturating_add(PAIRING_SWEEP_MS);
            if let Ok(Some(at)) = storage.get_alarm().await
                && at > sweep_at
            {
                let _ = storage.set_alarm(PAIRING_SWEEP_MS).await;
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
            refused: Refused::default(),
        }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        match self.fetch_inner(req).await {
            Ok(response) => Ok(response),
            Err(error) => Ok(StorageRefusal::of(&error.to_string()).map_or_else(
                || json_response(500, "internal_error", "Something went wrong on the server."),
                |refusal| to_worker_response(refusal.response(now_ms())),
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
        self.refused.set(None);
        let store = self.make_store();
        self.load_bad_sig(&store, &source, now_ms());
        if signed_route(&method, &path) && self.bad_sig_exceeded(&source, now_ms()) {
            return Ok(rate_limited_response());
        }
        let core_request = crate::Request {
            method: method.clone(),
            path: path_and_query.clone(),
            headers,
            body,
        };
        store.borrow_mut().set_defer_purge(true);
        let request_for_tx = core_request;
        let Some(response) = self.run_tx(
            &store,
            move |s| {
                let mut rng = CryptoRandomSource;
                crate::handle(s, &config, request_for_tx, now_ms(), &mut rng)
            },
            |response: &crate::Response, _| response.status >= 500,
        ) else {
            return Ok(self.failure());
        };
        self.note_bad_sig_and_persist(&store, &source, &response);
        // The handler purged this vault on access: nothing is left to keep.
        if store.borrow().purge_requested() {
            self.release().await;
            return Ok(to_worker_response(response));
        }
        // Only delete transitions change what sync_alarm decides (m4):
        // skip the extra vault read + getAlarm on every other request.
        let vault_root = format!("/v1/vaults/{vault_id}");
        if (method == "DELETE" && path == vault_root)
            || (method == "POST"
                && [
                    "/cancel-delete",
                    "/recovery-cancel",
                    "/recovery-delete",
                    "/devices/recovery",
                ]
                .iter()
                .any(|end| path.strip_prefix(&vault_root) == Some(*end)))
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

    /// Drops everything this object holds: the alarm and the whole database,
    /// the vault's rows and file pieces with it. A failure is tried again
    /// from the alarm.
    async fn release(&self) {
        let storage = self.state.storage();
        let _ = storage.delete_alarm().await;
        if storage.delete_all().await.is_err() {
            let _ = storage.set_alarm(PURGE_RETRY_MS).await;
        }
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
            self.release().await;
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
            VaultState::Deleting { since_ms, .. } => {
                if now_ms().saturating_sub(since_ms) >= DELETE_GRACE_MS {
                    self.release().await;
                } else {
                    let offset = (since_ms + DELETE_GRACE_MS - now_ms()).max(PURGE_RETRY_MS);
                    let _ = storage.set_alarm(offset).await;
                }
            }
        }
        Response::empty()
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
