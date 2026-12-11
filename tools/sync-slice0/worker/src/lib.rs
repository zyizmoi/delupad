//! Throwaway Delu Sync slice-0 measurement Worker. NOT shipped.
//!
//! Answers, on a real Free-plan account:
//! - (a) SHA-256 of a 1 MiB body + Ed25519 verify inside wasm vs the 10 ms CPU cap;
//! - (b) the same PUT with the client-declared hash checked by R2 (`sha256` option)
//!   and the signature verified before any body byte is consumed;
//! - (c) the effective CPU limit a Free Durable Object gets (burn ladder);
//! - (d) R2 conditional put (`onlyIf: etagDoesNotMatch "*"`) refuses an existing key;
//! - review issue 5: a bad-signature PUT must not overwrite an existing blob;
//! - review issue 16: clock-skew refusal returns the server time (`clock_skew`);
//! - review issue 22: invocation logs are disabled in the deploy config
//!   (see `worker.config.json`), so timings are measured in-worker and
//!   returned in the response, never scraped from log lines containing ids.
//!
//! Auth is the slice-0 subset of sync-protocol §7.5: one pinned device
//! Ed25519 public key (env `DEVICE_ED_PUB_HEX`), signature over
//! `delu-sync-v1\nMETHOD\npath?query\nHOST\nsha256hex(body)\nts\nnonce\nfingerprint`.
//! No nonce store: replay protection is the 5-minute window only (review 20).

/// Pure signing helpers (native-testable, no Worker runtime types).
pub mod auth {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::{Signature, VerifyingKey};
    use sha2::{Digest, Sha256};

    /// Maximum accepted envelope size (sync-protocol §7.5: 2 MiB data cap).
    pub const MAX_BODY: usize = 2 * 1024 * 1024;
    /// Request timestamp tolerance either way, ms (spec §7.5: 5 minutes).
    pub const SKEW_WINDOW_MS: i64 = 5 * 60 * 1000;

    pub fn sha256_hex(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    /// Device fingerprint: base64url-no-pad of SHA-256(ed_pub)[0..16] (spec §7.5).
    pub fn fingerprint(ed_pub: &[u8]) -> String {
        let digest = Sha256::digest(ed_pub);
        URL_SAFE_NO_PAD.encode(&digest[..16])
    }

    /// Canonical signed string. `path_and_query` includes the query string and
    /// `host` is the request host (review 21: bind the origin, not just path).
    pub fn canonical(
        method: &str,
        path_and_query: &str,
        host: &str,
        body_sha256_hex: &str,
        timestamp_ms: i64,
        nonce: &str,
        fingerprint: &str,
    ) -> String {
        format!(
            "delu-sync-v1\n{method}\n{path_and_query}\n{host}\n{body_sha256_hex}\n{timestamp_ms}\n{nonce}\n{fingerprint}"
        )
    }

    /// Ed25519 verification against the given public key.
    pub fn verify(ed_pub: &[u8; 32], canonical: &str, signature: &[u8]) -> bool {
        let Ok(key) = VerifyingKey::from_bytes(ed_pub) else {
            return false;
        };
        let Ok(sig) = Signature::from_slice(signature) else {
            return false;
        };
        key.verify_strict(canonical.as_bytes(), &sig).is_ok()
    }

    pub fn within_window(server_ms: i64, client_ms: i64) -> bool {
        server_ms.abs_diff(client_ms) <= u64::try_from(SKEW_WINDOW_MS).unwrap_or(u64::MAX)
    }
}

#[cfg(target_arch = "wasm32")]
mod worker_impl {
    use crate::auth;
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    use wasm_bindgen::JsCast as _;
    use worker::SqlStorageValue;
    use worker::*;

    fn server_now_ms() -> i64 {
        js_sys::Date::now() as i64
    }

    /// Monotonic sub-ms clock. `Date::now()` is constant inside one
    /// synchronous segment in workerd (measured: hash/verify deltas all read
    /// 0.0, and a burn loop keyed on it never sees time pass), so all
    /// in-request CPU timing uses `performance.now()`. Wall-clock epoch
    /// time (skew checks, `/health`) still uses `Date::now()`.
    fn now_perf_ms() -> f64 {
        let global = js_sys::global();
        let perf = js_sys::Reflect::get(&global, &js_sys::JsString::from("performance"))
            .expect("performance global");
        let now_fn =
            js_sys::Reflect::get(&perf, &js_sys::JsString::from("now")).expect("performance.now");
        let now_fn: js_sys::Function = now_fn.dyn_into().expect("performance.now is fn");
        now_fn
            .call0(&perf)
            .expect("performance.now() ok")
            .as_f64()
            .unwrap_or(0.0)
    }

    fn json(status: u16, value: &serde_json::Value) -> Result<Response> {
        Response::builder().with_status(status).from_json(value)
    }

    fn json_err(status: u16, code: &str, extra: serde_json::Value) -> Result<Response> {
        let mut error = serde_json::json!({"code": code});
        if let serde_json::Value::Object(map) = extra {
            error.as_object_mut().expect("object").extend(map);
        }
        json(status, &serde_json::json!({"error": error}))
    }

    fn fail(status: u16, code: &str, extra: serde_json::Value) -> Response {
        json_err(status, code, extra).unwrap_or_else(|_| {
            Response::error("error", status).unwrap_or_else(|_| Response::empty().expect("empty"))
        })
    }

    struct Signed {
        fingerprint: String,
        timestamp_ms: i64,
        nonce: String,
        signature: String,
    }

    fn signed_headers(req: &Request) -> Result<Signed> {
        let h = req.headers();
        let get = |name: &str| -> Result<String> {
            h.get(name)?
                .ok_or_else(|| Error::from(format!("missing {name}")))
        };
        Ok(Signed {
            fingerprint: get("x-delu-device")?,
            timestamp_ms: get("x-delu-timestamp")?
                .parse::<i64>()
                .map_err(|e| Error::from(format!("bad timestamp: {e}")))?,
            nonce: get("x-delu-nonce")?,
            signature: get("x-delu-signature")?,
        })
    }

    /// Verify signature first (review 5/20), then the clock window (review 16).
    /// On success returns the measured verify_ms. On refusal, Err(response).
    fn verify_first(
        req: &Request,
        env: &Env,
        body_sha256_hex: &str,
    ) -> std::result::Result<f64, Response> {
        let signed =
            signed_headers(req).map_err(|_| fail(401, "bad_signature", serde_json::json!({})))?;
        let ed_pub_vec = hex::decode(
            env.var("DEVICE_ED_PUB_HEX")
                .map_err(|_| fail(500, "config", serde_json::json!({})))?
                .to_string(),
        )
        .map_err(|_| fail(500, "config", serde_json::json!({})))?;
        let ed_pub: [u8; 32] = ed_pub_vec
            .try_into()
            .map_err(|_| fail(500, "config", serde_json::json!({})))?;
        if signed.fingerprint != auth::fingerprint(&ed_pub) {
            return Err(fail(401, "bad_signature", serde_json::json!({})));
        }
        let url = req
            .url()
            .map_err(|_| fail(400, "bad_request", serde_json::json!({})))?;
        let path_and_query = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        };
        let host = url.host_str().unwrap_or_default().to_string();
        let canonical = auth::canonical(
            req.method().as_ref(),
            &path_and_query,
            &host,
            body_sha256_hex,
            signed.timestamp_ms,
            &signed.nonce,
            &signed.fingerprint,
        );
        let t0 = now_perf_ms();
        let sig_bytes = URL_SAFE_NO_PAD
            .decode(&signed.signature)
            .unwrap_or_default();
        let ok = auth::verify(&ed_pub, &canonical, &sig_bytes);
        let verify_ms = now_perf_ms() - t0;
        if !ok {
            return Err(fail(
                401,
                "bad_signature",
                serde_json::json!({"verify_ms": verify_ms}),
            ));
        }
        let now = server_now_ms();
        if !auth::within_window(now, signed.timestamp_ms) {
            let mut res = fail(
                401,
                "clock_skew",
                serde_json::json!({"server_time_ms": now, "verify_ms": verify_ms}),
            );
            let _ = res
                .headers_mut()
                .set("x-delu-server-time-ms", &now.to_string());
            return Err(res);
        }
        Ok(verify_ms)
    }

    /// Burn exactly `n` SHA-256 hashes of a 1 MiB chunk, synchronously.
    /// Iteration-counted, not clock-counted: both clocks are frozen inside
    /// one synchronous segment in workerd (see `now_perf_ms`), so a
    /// time-boxed loop never terminates there (measured: Worker 1102 at any
    /// target, DO killed at its limit after ~31 s). Survival vs the CPU cap
    /// as `n` grows is the measurement.
    fn burn_iters(n: u64) -> (f64, u64) {
        let start = now_perf_ms();
        let chunk = vec![0x5au8; 1 << 20];
        let mut acc: u64 = 0;
        for _ in 0..n {
            let digest = Sha256::digest(&chunk);
            acc ^= u64::from(digest[0]);
        }
        (now_perf_ms() - start, std::hint::black_box(acc))
    }

    /// Burn exactly `n` Ed25519 verifications of this request's own valid
    /// signature. Caller must have verified successfully first.
    fn verify_iters(req: &Request, env: &Env, n: u64) -> std::result::Result<f64, Response> {
        let signed =
            signed_headers(req).map_err(|_| fail(401, "bad_signature", serde_json::json!({})))?;
        let ed_pub_vec = hex::decode(
            env.var("DEVICE_ED_PUB_HEX")
                .map_err(|_| fail(500, "config", serde_json::json!({})))?
                .to_string(),
        )
        .map_err(|_| fail(500, "config", serde_json::json!({})))?;
        let ed_pub: [u8; 32] = ed_pub_vec
            .try_into()
            .map_err(|_| fail(500, "config", serde_json::json!({})))?;
        let url = req
            .url()
            .map_err(|_| fail(400, "bad_request", serde_json::json!({})))?;
        let path_and_query = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        };
        let host = url.host_str().unwrap_or_default().to_string();
        let canonical = auth::canonical(
            req.method().as_ref(),
            &path_and_query,
            &host,
            &auth::sha256_hex(&[]),
            signed.timestamp_ms,
            &signed.nonce,
            &signed.fingerprint,
        );
        let sig_bytes = URL_SAFE_NO_PAD
            .decode(&signed.signature)
            .unwrap_or_default();
        let start = now_perf_ms();
        let mut ok = false;
        for _ in 0..n {
            ok = auth::verify(&ed_pub, &canonical, &sig_bytes);
        }
        Ok(if ok { now_perf_ms() - start } else { -1.0 })
    }

    fn conditional_absent() -> Conditional {
        Conditional {
            etag_does_not_match: Some("*".to_string()),
            ..Default::default()
        }
    }

    async fn handle_put(mut req: Request, env: Env, blob_id: String) -> Result<Response> {
        let url = req.url()?;
        let mode = url
            .query_pairs()
            .find(|(k, _)| k == "mode")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_else(|| "r2".to_string());
        let bucket = env.bucket("BUCKET")?;
        let t_start = now_perf_ms();
        let mut timings = serde_json::json!({});

        let stored: Option<Object> = if mode == "wasm" {
            // Arm (a): hash in wasm, then verify, then conditional put.
            let t0 = now_perf_ms();
            let bytes = req.bytes().await?;
            timings["read_ms"] = serde_json::json!(now_perf_ms() - t0);
            if bytes.len() > auth::MAX_BODY {
                return json_err(413, "too_large", serde_json::json!({}));
            }
            let t1 = now_perf_ms();
            let digest_hex = auth::sha256_hex(&bytes);
            timings["hash_ms"] = serde_json::json!(now_perf_ms() - t1);
            match verify_first(&req, &env, &digest_hex) {
                Ok(verify_ms) => timings["verify_ms"] = serde_json::json!(verify_ms),
                Err(res) => return Ok(res),
            }
            let t2 = now_perf_ms();
            let result = bucket
                .put(&blob_id, bytes)
                .only_if(conditional_absent())
                .execute()
                .await;
            timings["r2_put_ms"] = serde_json::json!(now_perf_ms() - t2);
            match result {
                Ok(obj) => obj,
                Err(e) => {
                    return json_err(
                        400,
                        "r2_put_failed",
                        serde_json::json!({"detail": e.to_string()}),
                    );
                }
            }
        } else {
            // Arm (b): verify over the client-declared hash BEFORE touching the
            // body, stream the body to R2, let R2 check the sha256 itself.
            let declared = req
                .headers()
                .get("x-delu-body-sha256")?
                .ok_or_else(|| Error::from("missing x-delu-body-sha256"))?;
            match verify_first(&req, &env, &declared) {
                Ok(verify_ms) => timings["verify_ms"] = serde_json::json!(verify_ms),
                Err(res) => return Ok(res),
            }
            if let Ok(Some(len)) = req.headers().get("content-length") {
                if len.parse::<usize>().unwrap_or(0) > auth::MAX_BODY {
                    return json_err(413, "too_large", serde_json::json!({}));
                }
            }
            let declared_bytes =
                hex::decode(&declared).map_err(|_| Error::from("bad declared sha256"))?;
            let t2 = now_perf_ms();
            let stream = req
                .inner()
                .body()
                .ok_or_else(|| Error::from("no request body stream"))?;
            let result = bucket
                .put(&blob_id, Data::ReadableStream(stream))
                .only_if(conditional_absent())
                .sha256(declared_bytes)
                .execute()
                .await;
            timings["r2_put_ms"] = serde_json::json!(now_perf_ms() - t2);
            match result {
                Ok(obj) => obj,
                Err(e) => {
                    return json_err(
                        400,
                        "r2_put_failed",
                        serde_json::json!({"detail": e.to_string()}),
                    );
                }
            }
        };

        match stored {
            None => json_err(409, "blob_exists", serde_json::json!({"timings": timings})),
            Some(obj) => {
                timings["total_ms"] = serde_json::json!(now_perf_ms() - t_start);
                json(
                    200,
                    &serde_json::json!({
                        "stored": true, "mode": mode, "size": obj.size(),
                        "etag": obj.etag(), "timings": timings,
                    }),
                )
            }
        }
    }

    async fn handle_get(req: Request, env: Env, blob_id: String) -> Result<Response> {
        let empty_sha = auth::sha256_hex(&[]);
        if let Err(res) = verify_first(&req, &env, &empty_sha) {
            return Ok(res);
        }
        let bucket = env.bucket("BUCKET")?;
        match bucket.get(&blob_id).execute().await? {
            None => json_err(404, "not_found", serde_json::json!({})),
            Some(obj) => {
                let bytes = obj
                    .body()
                    .ok_or_else(|| Error::from("no body"))?
                    .bytes()
                    .await?;
                Response::from_bytes(bytes)
            }
        }
    }

    pub async fn dispatch(req: Request, env: Env) -> Result<Response> {
        let url = req.url()?;
        let path = url.path().to_string();
        let method = req.method().to_string();
        let t_start = now_perf_ms();

        if path == "/health" || path == "/time" {
            return json(
                200,
                &serde_json::json!({
                    "ok": true, "server_time_ms": server_now_ms(),
                }),
            );
        }

        if path == "/cpu/burn" && method == "POST" {
            let empty_sha = auth::sha256_hex(&[]);
            let verify_ms = match verify_first(&req, &env, &empty_sha) {
                Ok(ms) => ms,
                Err(res) => return Ok(res),
            };
            let n = url
                .query_pairs()
                .find(|(k, _)| k == "n")
                .and_then(|(_, v)| v.parse::<u64>().ok())
                .unwrap_or(0);
            let (spent, acc) = burn_iters(n);
            return json(
                200,
                &serde_json::json!({
                    "iters": n, "acc": acc, "perf_ms": spent, "verify_ms": verify_ms,
                    "total_ms": now_perf_ms() - t_start,
                }),
            );
        }

        if path == "/cpu/verifyburn" && method == "POST" {
            let empty_sha = auth::sha256_hex(&[]);
            if let Err(res) = verify_first(&req, &env, &empty_sha) {
                return Ok(res);
            }
            let n = url
                .query_pairs()
                .find(|(k, _)| k == "n")
                .and_then(|(_, v)| v.parse::<u64>().ok())
                .unwrap_or(0);
            return match verify_iters(&req, &env, n) {
                Ok(perf_ms) => json(200, &serde_json::json!({"iters": n, "perf_ms": perf_ms})),
                Err(res) => Ok(res),
            };
        }

        if path == "/do/burn" && method == "POST" {
            let empty_sha = auth::sha256_hex(&[]);
            if let Err(res) = verify_first(&req, &env, &empty_sha) {
                return Ok(res);
            }
            let target = url
                .query_pairs()
                .find(|(k, _)| k == "n")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_else(|| "0".to_string());
            let ns = env.durable_object("COUNTER")?;
            let stub = ns.id_from_name("probe")?.get_stub()?;
            let mut do_req = Request::new("https://do.invalid/burn", Method::Post)?;
            do_req.headers_mut()?.set("x-burn-n", &target)?;
            stub.fetch_with_request(do_req).await
        } else if let Some(blob_id) = path.strip_prefix("/v1/blobs/") {
            let blob_id = blob_id.to_string();
            match method.as_str() {
                "PUT" => handle_put(req, env, blob_id).await,
                "GET" => handle_get(req, env, blob_id).await,
                "DELETE" => {
                    let empty_sha = auth::sha256_hex(&[]);
                    if let Err(res) = verify_first(&req, &env, &empty_sha) {
                        return Ok(res);
                    }
                    env.bucket("BUCKET")?.delete(&blob_id).await?;
                    json(200, &serde_json::json!({"deleted": true}))
                }
                _ => json_err(405, "method_not_allowed", serde_json::json!({})),
            }
        } else {
            json_err(404, "not_found", serde_json::json!({}))
        }
    }

    #[durable_object]
    pub struct Probe {
        state: State,
        #[allow(dead_code)]
        env: Env,
    }

    impl DurableObject for Probe {
        fn new(state: State, env: Env) -> Self {
            let _ = state.storage().sql().exec(
                "CREATE TABLE IF NOT EXISTS burn (id INTEGER PRIMARY KEY, spent_ms REAL, at_ms INTEGER)",
                None,
            );
            Self { state, env }
        }

        async fn fetch(&self, req: Request) -> Result<Response> {
            let target = req
                .headers()
                .get("x-burn-n")?
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let (spent, acc) = burn_iters(target);
            let now = server_now_ms();
            self.state.storage().sql().exec(
                "INSERT INTO burn (spent_ms, at_ms) VALUES (?, ?)",
                Some(vec![
                    SqlStorageValue::Float(spent),
                    SqlStorageValue::Integer(now),
                ]),
            )?;
            json(
                200,
                &serde_json::json!({
                    "do": true, "iters": target, "perf_ms": spent,
                    "acc": acc, "at_ms": now,
                }),
            )
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[worker::event(fetch)]
pub async fn main(
    req: worker::Request,
    env: worker::Env,
    _ctx: worker::Context,
) -> worker::Result<worker::Response> {
    worker_impl::dispatch(req, env).await
}
