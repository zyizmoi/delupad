//! Cloudflare Worker adapter (deploy doc §8–§9): a thin fetch entry
//! routes each request to the per-vault Durable Object (SQLite-backed,
//! [`sql_store::SqlStore`]) before any blob bytes are written or read
//! beyond routing; the object runs the core [`crate::handle`] in one
//! transaction, flushes staged blob bytes to R2 with a conditional put
//! (`etagDoesNotMatch *`) plus the `sha256` integrity check against the
//! client-declared hash, and drives `purge_if_due` from its alarm.
//!
//! Slice-5 requirements carried here (deploy doc §10): per-source
//! throttling of every unauthenticated route at the entry, before the
//! per-vault object is touched — the Workers Rate Limiting binding keyed
//! by source IP (per-location approximate by design; the binding's own
//! docs reserve strictness to a Durable Object, see the module note in
//! `fetch`); one stable `challenge_secret` from the secret binding;
//! the adapter body cap before buffering; one transaction per `handle`
//! call; the purge alarm.
//!
//! Nothing deploys from this module by itself: no resource is created
//! until the owner approves the first deploy (wrangler config in the
//! crate root, dry-run only in slice 5).
// Reason: the #[durable_object] macro generates undocumented shim methods
// (constructor glue) that warn at this module's lint level.
#![allow(missing_docs)]

mod sql_store;

use delu_crypt::{BlobId, VaultId};
use delu_ports::{PortError, RandomSource};
use worker::{
    Context, DurableObject, Env, Headers, Request, RequestInit, Response, Result, State,
    durable_object, event,
};

use crate::adapter_support::{ADAPTER_BODY_CAP, SourceClass, parse_challenge_secret, unauth_class};
use crate::{CreationGate, Limits, ServerConfig};

/// R2 binding name (wrangler config).
const BLOBS_BUCKET: &str = "BLOBS";
/// Durable Object namespace binding name (wrangler config).
const VAULTS_OBJECT: &str = "VAULTS";
/// Rate Limiting bindings (wrangler config): 60/min and 120/min, period 60.
const SLOT_LIMITER: &str = "SLOT_CHALLENGE_LIMITER";
const PAIRING_LIMITER: &str = "PAIRING_LIMITER";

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

fn json_error(status: u16, code: &str, message: &str) -> Result<Response> {
    Response::from_json(&serde_json::json!({
        "error": { "code": code, "message": message }
    }))
    .map(|response| response.with_status(status))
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
    // Response construction from JSON cannot fail for this literal; the
    // builder fallback keeps the config path panic-free regardless.
    json_error(
        500,
        "server_misconfigured",
        "Server secret binding is missing or invalid.",
    )
    .unwrap_or_else(|_| Response::builder().with_status(500).fixed(Vec::new()))
}

/// Entry fetch: throttle unauthenticated routes per source, enforce the
/// declared body cap, then route to the vault object. Routing needs the
/// vault id: the path segment for in-vault routes; for `POST /v1/vaults`
/// the body (the client-chosen id inside the signed creation payload —
/// routing only, the handler still validates everything). The body is
/// rebuilt into the forwarded request after the cap check, so the object
/// reads exactly the bytes that were measured.
#[event(fetch)]
async fn fetch(mut req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let method = req.method().to_string();
    let path = req.path();
    let source_ip = req
        .headers()
        .get("cf-connecting-ip")?
        .unwrap_or_else(|| "unknown".to_owned());
    if let Some(class) = unauth_class(&method, &path) {
        let limiter_name = match class {
            SourceClass::SlotChallenge => SLOT_LIMITER,
            SourceClass::Pairing => PAIRING_LIMITER,
        };
        // Per-location approximate by design (Workers Rate Limiting docs):
        // enough to stop single-source floods before the object; strict
        // global limits would need a per-source Durable Object (Later).
        if let Ok(limiter) = env.rate_limiter(limiter_name)
            && let Ok(outcome) = limiter.limit(format!("{}:{source_ip}", class.tag())).await
            && !outcome.success
        {
            let mut response = json_error(
                429,
                "rate_limited",
                "Too many unauthenticated requests from this source.",
            )?;
            response.headers_mut().set("Retry-After", "60")?;
            return Ok(response);
        }
    }
    if let Some(declared) = req
        .headers()
        .get("content-length")?
        .and_then(|v| v.parse::<usize>().ok())
        && declared > ADAPTER_BODY_CAP
    {
        return json_error(
            413,
            "body_too_large",
            "Request body exceeds the adapter cap.",
        );
    }
    let body = req.bytes().await?;
    if body.len() > ADAPTER_BODY_CAP {
        return json_error(
            413,
            "body_too_large",
            "Request body exceeds the adapter cap.",
        );
    }
    let object_name = vault_object_name(&method, &path, &body);
    let rebuilt = rebuild_request(&req, &body)?;
    let namespace = env.durable_object(VAULTS_OBJECT)?;
    let stub = namespace.id_from_name(&object_name)?.get_stub()?;
    stub.fetch_with_request(rebuilt).await
}

/// The Durable Object routing name for a request.
fn vault_object_name(method: &str, path: &str, body: &[u8]) -> String {
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() >= 4 && segments[1] == "v1" && segments[2] == "vaults" {
        return segments[3].to_owned();
    }
    if method == "POST" && path == "/v1/vaults" {
        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(body)
            && let Some(id) = value.get("vault_id").and_then(serde_json::Value::as_str)
            && !id.is_empty()
        {
            return id.to_owned();
        }
        return "unroutable-create".to_owned();
    }
    "unroutable".to_owned()
}

/// Rebuilds the (already measured) request for the stub fetch.
fn rebuild_request(req: &Request, body: &[u8]) -> Result<Request> {
    let url = req.url()?;
    let headers = Headers::new();
    for (name, value) in req.headers().entries() {
        headers.set(&name, &value)?;
    }
    let init = RequestInit {
        method: req.method(),
        headers,
        body: Some(js_sys::Uint8Array::from(body).into()),
        ..Default::default()
    };
    Request::new_with_init(url.as_ref(), &init)
}

/// One Durable Object per vault (SQLite storage, wrangler export
/// `VaultObject`): authorises every call, owns sequencing, stages blob
/// bytes to R2, and purges tombstones from its alarm.
#[allow(missing_docs)]
#[durable_object]
pub struct VaultObject {
    state: State,
    env: Env,
}

impl VaultObject {
    fn vault_id(&self) -> Option<VaultId> {
        self.state
            .id()
            .name()
            .and_then(|name| name.parse::<VaultId>().ok())
    }

    fn blob_key(vault_id: &VaultId, blob_id: &BlobId) -> String {
        format!("{vault_id}/{blob_id}")
    }

    /// Ensures a purge alarm exists (hourly until the first fire
    /// reschedules daily).
    async fn ensure_alarm(&self) {
        let storage = self.state.storage();
        let existing = storage.get_alarm().await.unwrap_or(None);
        if existing.is_none() {
            let _ = storage.set_alarm(3_600_000_i64).await;
        }
    }

    /// Flushes staged blob bytes to R2 (conditional put + `sha256`
    /// integrity). On any failure compensates every staged blob's
    /// metadata (in its own transaction each) and returns false, so SQL
    /// never points at bytes that do not exist; the client retries.
    async fn flush_staged(
        &self,
        store: &sql_store::SqlStore,
        sql: &worker::SqlStorage,
        vault_id: &VaultId,
    ) -> bool {
        if store.staged.is_empty() {
            return true;
        }
        let Ok(bucket) = self.env.bucket(BLOBS_BUCKET) else {
            return false;
        };
        for (blob_id, bytes, hash, _seq) in &store.staged {
            let key = Self::blob_key(vault_id, blob_id);
            let put = bucket
                .put(key, bytes.clone())
                .only_if(worker::Conditional {
                    etag_matches: None,
                    etag_does_not_match: Some("*".to_owned()),
                    ..Default::default()
                })
                .sha256(hash.to_vec())
                .execute()
                .await;
            if !matches!(put, Ok(Some(_))) {
                for (failed_id, _, _, failed_seq) in &store.staged {
                    let _ = sql.exec("BEGIN IMMEDIATE", None);
                    store.compensate_blob(vault_id, failed_id, *failed_seq);
                    let _ = sql.exec("COMMIT", None);
                }
                return false;
            }
        }
        true
    }
}

#[allow(missing_docs)]
impl DurableObject for VaultObject {
    fn new(state: State, env: Env) -> Self {
        Self { state, env }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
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
            // Unroutable names ("unroutable*") and creation peeks that did
            // not parse: the core still answers (404 shape) through the
            // same path, against this object's empty database.
            return json_error(404, "not_found", "Unknown route.");
        };
        let body = req.bytes().await?;
        if body.len() > ADAPTER_BODY_CAP {
            return json_error(
                413,
                "body_too_large",
                "Request body exceeds the adapter cap.",
            );
        }
        let headers: Vec<(String, String)> = req.headers().entries().collect();
        let path_and_query = match url.query() {
            Some(query) if !query.is_empty() => format!("{}?{query}", url.path()),
            _ => url.path().to_owned(),
        };
        let core_request = crate::Request {
            method,
            path: path_and_query,
            headers,
            body,
        };
        // Pre-load the one blob this request may read (GET blob route).
        let sql = self.state.storage().sql();
        let mut store = sql_store::SqlStore::new(sql);
        if core_request.method == "GET"
            && let Some(blob_id) = blob_id_from_path(&core_request.path)
            && let Ok(bucket) = self.env.bucket(BLOBS_BUCKET)
            && let Ok(Some(object)) = bucket
                .get(Self::blob_key(&vault_id, &blob_id))
                .execute()
                .await
            && let Some(object_body) = object.body()
            && let Ok(bytes) = object_body.bytes().await
        {
            store.preload.insert(blob_id, bytes);
        }
        // One transaction per handle call: the handler segment is fully
        // synchronous (no await between BEGIN and COMMIT), so no other
        // event can interleave inside it.
        let sql = self.state.storage().sql();
        let _ = sql.exec("BEGIN IMMEDIATE", None);
        let mut rng = CryptoRandomSource;
        let response = crate::handle(&mut store, &config, &core_request, now_ms(), &mut rng);
        let committed = sql.exec("COMMIT", None).is_ok();
        if !committed {
            let _ = sql.exec("ROLLBACK", None);
            return json_error(500, "internal", "Transaction failed.");
        }
        // Flush staged blobs to R2 (see flush_staged).
        if !self.flush_staged(&store, &sql, &vault_id).await {
            return json_error(
                500,
                "internal",
                "Blob store unavailable; nothing was stored.",
            );
        }
        self.ensure_alarm().await;
        to_worker_response(response)
    }

    async fn alarm(&self) -> Result<Response> {
        if let Some(vault_id) = self.vault_id() {
            let sql = self.state.storage().sql();
            let mut store = sql_store::SqlStore::new(sql.clone());
            let _ = sql.exec("BEGIN IMMEDIATE", None);
            let _ = crate::purge_if_due(&mut store, &vault_id, now_ms());
            let _ = sql.exec("COMMIT", None);
        }
        let _ = self.state.storage().set_alarm(86_400_000_i64).await;
        Response::empty()
    }
}

/// Parses the blob id from a `…/blobs/{id}` path (query ignored).
fn blob_id_from_path(path: &str) -> Option<BlobId> {
    let path = path.split('?').next().unwrap_or(path);
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() == 6 && segments[4] == "blobs" {
        segments[5].parse().ok()
    } else {
        None
    }
}

/// Converts the core response to a Worker response (status, headers,
/// bytes verbatim — including any `Retry-After`).
fn to_worker_response(response: crate::Response) -> Result<Response> {
    let headers = Headers::new();
    for (name, value) in &response.headers {
        headers.set(name, value)?;
    }
    Ok(Response::from_bytes(response.body)?
        .with_status(response.status)
        .with_headers(headers))
}
