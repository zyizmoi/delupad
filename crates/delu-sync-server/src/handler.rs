//! The protocol handler (§7.5): one pure `Request -> Response` function
//! over a [`Store`]. Adapters (axum later, the Worker in slice 5) translate
//! their native request into [`Request`], call [`handle`], and translate
//! [`Response`] back; sequencing, authorisation, rate limits, pairing state
//! machines and error codes exist only here.
//!
//! Frozen slice-2 details (also in spec §7.5):
//!
//! - Authorisation order per call: vault routing (unknown vault `404`, a
//!   soft-deleted vault `410 vault_deleting`, an expired deletion purged and
//!   then `404`) → enrolled-and-not-revoked → signature → scope → timestamp
//!   (`±5 min`, else `401 clock_skew` with `server_time_ms`) → replay for
//!   admin-class calls → rate limit → handler. A bad signature therefore
//!   writes nothing anywhere, including counters.
//! - Replay protection records the nonce of every accepted admin-class call
//!   (device enrol/revoke, pairing approve, vault delete) per device; a
//!   repeat answers `401 replay`. Blob reads/writes are not recorded.
//! - Recovery challenges are stateless (verification N2): the server
//!   stores nothing when issuing one — the challenge is an HMAC over
//!   (vault, expiry) under the single stable `challenge_secret` every
//!   instance shares (see [`ServerConfig`]) — so unauthenticated `GET`s
//!   cannot evict the owner's challenge. A used challenge is recorded
//!   once in the store and refused on replay; there is no per-vault
//!   recovery counter to exhaust.
//! - Creation gate secret arrives as `X-Delu-Creation-Secret` (base64url),
//!   compared in constant time. Codes added beyond §7.5's list: `bad_request`
//!   (400), `vault_not_found` (404), `device_exists` (409), `invalid_state`
//!   (409), `challenge_expired` (401), `internal_error` (500). Unmatched
//!   method+path combinations (including the later PATCH/DELETE-blob/nudge
//!   endpoints) answer `404 not_found` in v1.

use delu_crypt::{
    BlobId, Kind, MAX_DEVICES, PairContext, PairingId, VaultId, b64_decode as crypt_b64_decode,
    b64_encode, canonical_request, device_fingerprint, device_fingerprint_text,
    parse_fingerprint_text, parse_nonce_text, verify_recover, verify_recovery_cancel,
    verify_recovery_delete, verify_request, verify_wrap_signature,
};
use delu_ports::RandomSource;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::adapter_support::is_creation_check;
use crate::clearing::{self, MAX_UNNEEDED_IDS};
use crate::store::{
    BlobState, ChangeEntry, DeviceRecord, PairingEnd, PairingRecord, PairingState, PutOutcome,
    RateClass, Store, StoreError, VaultRecord, VaultState, is_manifest_kind,
};

type HmacSha256 = Hmac<Sha256>;

/// Domain label for stateless recovery challenges (verification N2).
const CHALLENGE_LABEL: &[u8] = b"delu-sync-recovery-challenge-v1";

fn challenge_mac(
    secret: &[u8; 32],
    vault_id: VaultId,
    expires_at_ms: i64,
) -> Result<[u8; 32], ApiError> {
    let mut mac = HmacSha256::new_from_slice(secret).map_err(|_| internal())?;
    mac.update(CHALLENGE_LABEL);
    mac.update(&vault_id.as_bytes());
    mac.update(&expires_at_ms.to_be_bytes());
    let tag = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&tag);
    Ok(out)
}

/// The version of this server, on every answer (`sync-protocol.md` §7.5). Raise
/// it with a change an app can tell apart. A server keeps serving the app
/// release before it.
pub const SERVER_VERSION: u32 = 1;

/// The response header that carries [`SERVER_VERSION`].
pub const VERSION_HEADER: &str = "x-delu-sync-version";

/// One parsed HTTP-shaped request. Adapters fill this from their native
/// request and pass the full path **including the query string**, because
/// the signature binds it (§7.5).
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    /// Uppercase HTTP method (`GET`, `PUT`, …), used exactly as supplied.
    pub method: String,
    /// Path including any query string.
    pub path: String,
    /// Headers as `(name, value)` pairs; lookup is case-insensitive.
    pub headers: Vec<(String, String)>,
    /// Whole request body (blob PUTs are chunk-bounded by the protocol).
    pub body: Vec<u8>,
}
impl core::fmt::Debug for Request {
    /// Redacting Debug (C02-03 review): a self-host adapter may log a
    /// rejected request with `{:?}`; the creation-gate secret and the
    /// request signature must never reach logs in clear, and a body of
    /// up to 16 MiB (blob PUT) prints as its length only.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                let shown = if name.eq_ignore_ascii_case("X-Delu-Creation-Secret")
                    || name.eq_ignore_ascii_case("X-Delu-Signature")
                {
                    "REDACTED"
                } else {
                    value.as_str()
                };
                (name.as_str(), shown)
            })
            .collect();
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("headers", &headers)
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl Request {
    /// The first value of a header, case-insensitively.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn path_only(&self) -> &str {
        self.path.split('?').next().unwrap_or(&self.path)
    }

    fn query_param(&self, key: &str) -> Option<String> {
        let query = self.path.split_once('?').map(|(_, q)| q)?;
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && k == key
            {
                return Some(v.to_owned());
            }
        }
        None
    }
}

/// One HTTP-shaped response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// HTTP status code.
    pub status: u16,
    /// Headers as `(name, value)` pairs.
    pub headers: Vec<(String, String)>,
    /// Response body (JSON for control calls, envelope bytes for blob GET).
    pub body: Vec<u8>,
}

impl Response {
    /// A JSON response.
    #[must_use]
    // Reason: callers build `json!` values inline; taking ownership is the ergonomic constructor shape for a one-shot response.
    #[allow(clippy::needless_pass_by_value)]
    pub fn json(status: u16, value: serde_json::Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: serde_json::to_vec(&value).unwrap_or_default(),
        }
    }

    /// A blob response carrying envelope bytes verbatim.
    #[must_use]
    pub fn bytes(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), "application/octet-stream".into())],
            body,
        }
    }

    /// Sets (replacing) one header and returns the response.
    #[must_use]
    pub fn with_header(mut self, name: &str, value: String) -> Self {
        self.headers
            .retain(|(key, _)| !key.eq_ignore_ascii_case(name));
        self.headers.push((name.into(), value));
        self
    }

    /// The first value of a response header, case-insensitively.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// The v1 vault-creation gate (§7.5).
#[derive(Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum CreationGate {
    /// Anyone with a valid creator signature may create (self-host "none").
    Open,
    /// Nobody may create. The one-person deploy default.
    #[default]
    Closed,
    /// Creation needs the operator's shared secret in the
    /// `X-Delu-Creation-Secret` header (base64url), constant-time compared.
    Secret(String),
}

impl core::fmt::Debug for CreationGate {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Open => f.write_str("Open"),
            Self::Closed => f.write_str("Closed"),
            Self::Secret(_) => f.write_str("Secret(REDACTED)"),
        }
    }
}

/// Rate and size limits (§7.5 abuse floor, hosted defaults).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Blob PUTs per device per minute. This and the limits below on signed
    /// calls count for the device that signed, so one that spends its own
    /// share leaves the others theirs.
    pub put_per_min: u32,
    /// Blob GETs per device per minute: high, as a new device reads one small
    /// blob for every change there is.
    pub get_blob_per_min: u32,
    /// Bytes those reads return per device per minute: what bounds the
    /// traffic. No more than 600 of the largest file blobs.
    pub get_blob_bytes_per_min: u32,
    /// Feed and key record reads per device per minute. A device reads the
    /// feed from its start to join and to remove a device, at most 500 rows
    /// a reply, so a long history has to pass.
    pub changes_per_min: u32,
    /// Status polls per pairing session per minute. Their callers are not
    /// signed in.
    pub pairing_polls_per_min: u32,
    /// Pairing-session creations per device per minute.
    pub pairings_per_min: u32,
    /// Calls per device per minute that change who is in, or delete the
    /// library or take that back. Each is taken once, so this also bounds the
    /// replay records.
    pub admin_per_min: u32,
    // Recovery has no core rate limit: unauthenticated callers cannot be
    // told apart in the core, so throttling is the adapter's per-source
    // job — verification N2. (A plain comment, not a field doc: it
    // documents the absence of a field, C02-02 review.)
    /// Largest data-kind envelope (bytes) accepted on PUT.
    pub data_envelope_max: usize,
    /// Largest manifest-kind envelope (bytes) accepted on PUT.
    pub manifest_envelope_max: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            put_per_min: 120,
            get_blob_per_min: 6_000,
            get_blob_bytes_per_min: 1 << 30,
            changes_per_min: 600,
            pairing_polls_per_min: 60,
            pairings_per_min: 10,
            admin_per_min: 30,
            data_envelope_max: 2 * 1024 * 1024,
            manifest_envelope_max: 16 * 1024 * 1024,
        }
    }
}

/// Server configuration. The origin is the server's own base URL as clients
/// see it (`scheme://host[:port]`, no trailing slash needed — one is trimmed
/// by the canonicalisation in `delu-crypt`).
#[derive(Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// This server's origin, bound into every signed request.
    pub origin: String,
    /// The vault-creation gate.
    pub creation_gate: CreationGate,
    /// Rate and size limits.
    pub limits: Limits,
    /// Operator secret keying stateless recovery challenges (verification
    /// N2): one stable value supplied by the operator to every adapter
    /// instance (secret binding / environment) — never generated at boot
    /// (a per-instance secret would break stateless challenges across
    /// instances) and never stored with vault data or logged. An all-zero
    /// secret refuses challenge issuance.
    pub challenge_secret: [u8; 32],
}

impl core::fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ServerConfig")
            .field("origin", &self.origin)
            .field("creation_gate", &self.creation_gate)
            .field("limits", &self.limits)
            .field("challenge_secret", &"REDACTED")
            .finish()
    }
}

pub(crate) const CLOCK_WINDOW_MS: i64 = 5 * 60 * 1000;
const PAIRING_TTL_MS: i64 = 10 * 60 * 1000;
const CHALLENGE_TTL_MS: i64 = 10 * 60 * 1000;
const DELETE_GRACE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// How long an approved wrap stays collectable (§7.2: kept until delivery
/// or 24 hours), regardless of the session's original 10-minute expiry (M3).
const APPROVED_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// Largest legal join payload the unauthenticated join endpoint stores:
/// the biggest sealed join is well under 1 KiB (M5).
const MAX_JOIN_SEALED_LEN: usize = 1024;
const MAX_SLOT_LEN: usize = 4096;
const MAX_CHANGES_PAGE: usize = 500;
/// Cap on simultaneously open pairing sessions per vault (C02-01 review):
/// creation past this answers `429` until sessions expire or complete.
/// Expired rows are pruned before the count, so the cap bounds live rows.
const MAX_OPEN_PAIRINGS: usize = 16;
/// The most a vault's database holds and still takes files. Cloudflare's Free
/// plan stops a Durable Object's database at 1 GB, 10^9 bytes, and a full one
/// refuses every INSERT and UPDATE
/// (<https://developers.cloudflare.com/durable-objects/platform/limits/>): the
/// rows of a delete too, and of a removal. The 100 MB left is for those, so a
/// full vault can always be cleaned up.
pub const STORAGE_CEILING: u64 = 900_000_000;
/// The root of a removal, the removal itself, a new device and an invite are
/// taken up to here: room for the largest roots past the ceiling. The 20 MB
/// left are for getting out: delete, cancel and recovery.
pub const ROOT_CEILING: u64 = STORAGE_CEILING + 80_000_000;

#[derive(Debug, Clone)]
pub(crate) struct ApiError {
    status: u16,
    code: &'static str,
    message: &'static str,
    server_time_ms: Option<i64>,
    retry_after_secs: Option<i64>,
    /// When a deletion under way ends, and whether the recovery key asked.
    deleting: Option<(i64, bool)>,
}

impl ApiError {
    fn new(status: u16, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message,
            server_time_ms: None,
            retry_after_secs: None,
            deleting: None,
        }
    }

    fn rate_limited(retry_after_secs: i64) -> Self {
        Self {
            retry_after_secs: Some(retry_after_secs.max(1)),
            ..Self::new(429, "rate_limited", "Too many requests. Try again later.")
        }
    }

    fn clock_skew(now_ms: i64) -> Self {
        Self {
            server_time_ms: Some(now_ms),
            ..Self::new(
                401,
                "clock_skew",
                "This device clock looks wrong. Check the date and time, then sync again.",
            )
        }
    }

    fn into_response(self) -> Response {
        let mut error = serde_json::json!({ "code": self.code, "message": self.message });
        if let Some(t) = self.server_time_ms {
            error["server_time_ms"] = serde_json::json!(t);
        }
        if let Some((purge_after_ms, by_key)) = self.deleting {
            error["purge_after_ms"] = serde_json::json!(purge_after_ms);
            error["by_key"] = serde_json::json!(by_key);
        }
        let response = Response::json(self.status, serde_json::json!({ "error": error }));
        match self.retry_after_secs {
            Some(secs) => response.with_header("Retry-After", secs.to_string()),
            None => response,
        }
    }
}

pub(crate) type ApiResult<T> = Result<T, ApiError>;

fn bad_request() -> ApiError {
    ApiError::new(400, "bad_request", "The request was not understood.")
}
fn bad_signature() -> ApiError {
    ApiError::new(
        401,
        "bad_signature",
        "The request signature did not verify.",
    )
}
fn wrong_scope() -> ApiError {
    ApiError::new(403, "wrong_scope", "This device cannot do that.")
}
fn not_found() -> ApiError {
    ApiError::new(404, "not_found", "Not found.")
}
fn vault_not_found() -> ApiError {
    ApiError::new(404, "vault_not_found", "No such vault.")
}
fn vault_deleting(since_ms: i64, by_key: bool) -> ApiError {
    ApiError {
        deleting: Some((since_ms.saturating_add(DELETE_GRACE_MS), by_key)),
        ..ApiError::new(410, "vault_deleting", "This vault is being deleted.")
    }
}
fn internal() -> ApiError {
    ApiError::new(500, "internal_error", "Something went wrong on the server.")
}
fn storage_full() -> ApiError {
    ApiError::new(507, "storage_full", "The server has no room left.")
}
fn rate_limited(retry_after_secs: i64) -> Response {
    ApiError::rate_limited(retry_after_secs).into_response()
}

// URL-safe base64 without padding is the wire encoding everywhere (one
// definition in `delu-crypt`, shared with the client); this wrapper only
// maps its error to this crate's `bad_request`.
fn b64_decode(text: &str) -> ApiResult<Vec<u8>> {
    crypt_b64_decode(text).map_err(|_| bad_request())
}

fn decode32(text: &str) -> ApiResult<[u8; 32]> {
    let bytes = b64_decode(text)?;
    let mut out = [0u8; 32];
    if bytes.len() != 32 {
        return Err(bad_request());
    }
    out.copy_from_slice(&bytes);
    Ok(out)
}

pub(crate) fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Purges a soft-deleted vault whose 7-day grace has elapsed, if due.
/// Adapters call this from their alarm/sweep so deletion completes even
/// when no client calls the vault again (review M6). Returns whether a
/// purge happened.
pub fn purge_if_due<S: Store + ?Sized>(store: &mut S, vault_id: &VaultId, now_ms: i64) -> bool {
    match store.vault(vault_id) {
        Some(record) => match record.state {
            VaultState::Deleting { since_ms, .. }
                if now_ms.saturating_sub(since_ms) >= DELETE_GRACE_MS =>
            {
                store.purge_vault(vault_id);
                true
            }
            _ => false,
        },
        None => false,
    }
}

/// A vault in any state: unknown is `404 vault_not_found`, and so is a
/// deletion past its grace, which is purged here (via `purge_if_due`). What
/// the recovery key asks for starts here, so that no deletion shuts it out.
fn find_vault<S: Store>(store: &mut S, vault_id: VaultId, now_ms: i64) -> ApiResult<VaultRecord> {
    let record = store.vault(&vault_id).ok_or_else(vault_not_found)?;
    if purge_if_due(store, &vault_id, now_ms) {
        return Err(vault_not_found());
    }
    Ok(record)
}

/// A vault for everyone else: a deletion under way is `410`.
fn load_vault<S: Store>(store: &mut S, vault_id: VaultId, now_ms: i64) -> ApiResult<VaultRecord> {
    let record = find_vault(store, vault_id, now_ms)?;
    if let VaultState::Deleting { since_ms, by_key } = record.state {
        return Err(vault_deleting(since_ms, by_key));
    }
    Ok(record)
}

/// Whether the request names the recovery key as its signer, by the public
/// half the vault was made with. [`authenticate`] then checks the signature.
fn names_recovery_key(record: &VaultRecord, req: &Request) -> bool {
    req.header("X-Delu-Device")
        .and_then(|text| parse_fingerprint_text(text).ok())
        == Some(device_fingerprint(&record.enrol_pub))
}

struct Authed {
    record: DeviceRecord,
}
/// The four signature headers every signed call carries, parsed once for
/// both signed paths (device calls and vault creation, C02-06 review):
/// fingerprint text + bytes, timestamp, nonce text + bytes, signature.
/// Any malformed or missing header is `401 bad_signature` — callers must
/// not learn which part failed.
pub(crate) struct SignedHeaders<'a> {
    pub(crate) fingerprint_text: &'a str,
    fingerprint: [u8; 16],
    pub(crate) timestamp: i64,
    nonce_text: String,
    pub(crate) nonce: [u8; 16],
    pub(crate) signature: [u8; 64],
}

pub(crate) fn parse_signed_headers(req: &Request) -> ApiResult<SignedHeaders<'_>> {
    let fingerprint_text = req.header("X-Delu-Device").ok_or_else(bad_signature)?;
    let fingerprint = parse_fingerprint_text(fingerprint_text).map_err(|_| bad_signature())?;
    let timestamp: i64 = req
        .header("X-Delu-Timestamp")
        .ok_or_else(bad_signature)?
        .trim()
        .parse()
        .map_err(|_| bad_signature())?;
    let nonce_text = req
        .header("X-Delu-Nonce")
        .ok_or_else(bad_signature)?
        .to_owned();
    let nonce = parse_nonce_text(&nonce_text).map_err(|_| bad_signature())?;
    let signature_bytes = b64_decode(req.header("X-Delu-Signature").ok_or_else(bad_signature)?)
        .map_err(|_| bad_signature())?;
    let mut signature = [0u8; 64];
    if signature_bytes.len() != 64 {
        return Err(bad_signature());
    }
    signature.copy_from_slice(&signature_bytes);
    Ok(SignedHeaders {
        fingerprint_text,
        fingerprint,
        timestamp,
        nonce_text,
        nonce,
        signature,
    })
}

/// What a signed call may do, which decides what is checked before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    /// Reads, and writes that add nothing.
    Read,
    /// A file, whose room is known only from its bytes: [`room_for`] is asked
    /// once they are read.
    Upload,
    /// A message on an invite already open.
    Invite,
    /// Changes who is in, or names what may go: it needs room, is limited per
    /// device and is taken once.
    Change,
    /// Deletes the library or takes that back: never refused for room,
    /// limited per device and taken once.
    Leave,
}

/// The §7.5 check order for an authenticated call (see module docs). On
/// success for a call taken once, the nonce is recorded for replay refusal.
///
/// The recovery key signs reads too: it names the devices before it says which
/// stay. No removal list stands in its way, and its limits are its own.
fn authenticate<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    now_ms: i64,
    call: Call,
) -> ApiResult<Authed> {
    let SignedHeaders {
        fingerprint_text,
        fingerprint,
        timestamp,
        nonce_text,
        nonce,
        signature,
    } = parse_signed_headers(req)?;

    let recovery = store
        .vault(&vault_id)
        .filter(|vault| device_fingerprint(&vault.enrol_pub) == fingerprint)
        .map(|vault| DeviceRecord {
            fingerprint,
            ed_pub: vault.enrol_pub,
            x25519_pub: [0; 32],
            scope: "admin".into(),
            added_ms: 0,
        });
    if recovery.is_some() && call != Call::Read {
        return Err(wrong_scope());
    }
    let record = if let Some(record) = recovery {
        record
    } else {
        if store.is_revoked(&vault_id, &fingerprint) {
            return Err(ApiError::new(
                403,
                "revoked",
                "This device was removed from the vault.",
            ));
        }
        store
            .device(&vault_id, &fingerprint)
            .ok_or_else(bad_signature)?
    };
    if device_fingerprint(&record.ed_pub) != fingerprint {
        return Err(bad_signature());
    }
    let canonical = canonical_request(
        &req.method,
        &cfg.origin,
        &req.path,
        &req.body,
        timestamp,
        &nonce,
        fingerprint_text,
    )
    .map_err(|_| bad_signature())?;
    verify_request(&record.ed_pub, &canonical, &signature).map_err(|_| bad_signature())?;
    if record.scope != "admin" {
        return Err(wrong_scope());
    }
    check_clock_skew(timestamp, now_ms)?;
    if matches!(call, Call::Invite | Call::Change) {
        room_for(store, req.body.len(), ROOT_CEILING)?;
    }
    if matches!(call, Call::Change | Call::Leave) {
        if store.replay_seen(&vault_id, &fingerprint, &nonce_text, now_ms) {
            return Err(ApiError::new(
                401,
                "replay",
                "This request was already used.",
            ));
        }
        if !store.rate_allow(
            &vault_id,
            &fingerprint,
            RateClass::Admin,
            now_ms,
            1,
            cfg.limits.admin_per_min,
        ) {
            return Err(ApiError::rate_limited(retry_after_secs(now_ms)));
        }
        store.record_replay(&vault_id, &fingerprint, nonce_text, now_ms);
    }
    Ok(Authed { record })
}

/// Whether an upload is held back as the root of a new history: a root sealed
/// for the key after the current one, `epoch`'s. Only a removal that names it
/// lets it into the feed.
fn is_new_root(body: &[u8], epoch: u16) -> bool {
    delu_crypt::parse_header(body).is_ok_and(|header| {
        header.kind_byte == Kind::RootManifest.byte() && epoch.checked_add(1) == Some(header.epoch)
    })
}

fn check_clock_skew(timestamp: i64, now_ms: i64) -> ApiResult<()> {
    if now_ms.saturating_sub(timestamp).unsigned_abs()
        > u64::try_from(CLOCK_WINDOW_MS).unwrap_or(u64::MAX)
    {
        return Err(ApiError::clock_skew(now_ms));
    }
    Ok(())
}

fn retry_after_secs(now_ms: i64) -> i64 {
    let window_end = (now_ms.div_euclid(60_000) + 1) * 60_000;
    let remaining_ms = window_end.saturating_sub(now_ms);
    remaining_ms.div_euclid(1000) + i64::from(remaining_ms.rem_euclid(1000) > 0)
}

fn rate_check<S: Store>(
    store: &mut S,
    vault_id: VaultId,
    auth: &Authed,
    class: RateClass,
    cost: u32,
    limit: u32,
    now_ms: i64,
) -> Option<Response> {
    let device = &auth.record.fingerprint;
    if store.rate_allow(&vault_id, device, class, now_ms, cost, limit) {
        return None;
    }
    Some(rate_limited(retry_after_secs(now_ms)))
}

/// Most ids one `POST …/blobs:get` may ask for.
pub const MAX_BLOBS_PER_READ: usize = 256;

/// A batched reply is cut before it passes this, though never before its
/// first blob.
const BLOBS_REPLY_CAP: u64 = 8 << 20;

/// Adds one entry to the reply to a batched read: the 16-byte id, the length
/// as a little-endian `u32`, then the bytes. `None`, a blob that is not
/// there, is the length `u32::MAX` and no bytes.
fn push_blob(reply: &mut Vec<u8>, blob_id: BlobId, bytes: Option<&[u8]>) {
    // An envelope is capped far below `u32::MAX`.
    let len = bytes.map_or(u32::MAX, |b| u32::try_from(b.len()).unwrap_or(u32::MAX));
    reply.extend_from_slice(&blob_id.as_bytes());
    reply.extend_from_slice(&len.to_le_bytes());
    reply.extend_from_slice(bytes.unwrap_or_default());
}

fn stored_size<S: Store>(store: &S, vault_id: VaultId, blob_id: BlobId) -> Option<u64> {
    match store.blob_state(&vault_id, &blob_id) {
        Some(BlobState::Stored { size, .. }) => Some(size),
        _ => None,
    }
}

/// Counts one blob read against the minute's allowance, and what it reads, so
/// that many small reads are not the same as many large ones. The answer to
/// give instead, when the allowance is spent.
fn count_read<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    vault_id: VaultId,
    auth: &Authed,
    size: Option<u64>,
    now_ms: i64,
) -> Option<Response> {
    let limits = &cfg.limits;
    rate_check(
        store,
        vault_id,
        auth,
        RateClass::GetBlob,
        1,
        limits.get_blob_per_min,
        now_ms,
    )
    .or_else(|| {
        rate_check(
            store,
            vault_id,
            auth,
            RateClass::GetBytes,
            u32::try_from(size?).unwrap_or(u32::MAX),
            limits.get_blob_bytes_per_min,
            now_ms,
        )
    })
}

#[derive(Debug, Deserialize)]
struct ReadBlobsBody {
    ids: Vec<String>,
}

/// Several blobs in one reply, in the order asked. It stops early at the
/// reply cap or the end of the allowance, and the caller asks for the rest.
fn read_blobs<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    now_ms: i64,
) -> ApiResult<Response> {
    let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Read)?;
    let body: ReadBlobsBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    if body.ids.is_empty() || body.ids.len() > MAX_BLOBS_PER_READ {
        return Err(bad_request());
    }
    let ids: Vec<BlobId> = body
        .ids
        .iter()
        .map(|id| id.parse().map_err(|_| bad_request()))
        .collect::<ApiResult<_>>()?;
    let mut taken: Vec<(BlobId, bool)> = Vec::new();
    let mut total = 0;
    for blob_id in ids {
        let size = stored_size(store, vault_id, blob_id);
        total += size.unwrap_or(0);
        if !taken.is_empty() && total > BLOBS_REPLY_CAP {
            break;
        }
        if let Some(limited) = count_read(store, cfg, vault_id, &auth, size, now_ms) {
            if taken.is_empty() {
                return Ok(limited);
            }
            break;
        }
        taken.push((blob_id, size.is_some()));
    }
    let mut reply = Vec::new();
    for &(blob_id, stored) in &taken {
        let bytes = stored
            .then(|| store.get_blob(&vault_id, &blob_id))
            .flatten();
        push_blob(&mut reply, blob_id, bytes.as_deref());
    }
    Ok(Response::bytes(200, reply))
}

#[derive(Debug, Deserialize)]
struct CreateVaultBody {
    vault_id: String,
    ed_pub: String,
    x25519_pub: String,
    slot: String,
    enrol_pub: String,
    recovery_pub: String,
}

#[derive(Debug, Deserialize)]
struct EnrolBody {
    ed_pub: String,
    x25519_pub: String,
    #[serde(default)]
    scope: Option<String>,
}

fn parse_enrol_body(body: &[u8], now_ms: i64) -> ApiResult<(DeviceRecord, [u8; 32])> {
    let parsed: EnrolBody = serde_json::from_slice(body).map_err(|_| bad_request())?;
    if let Some(scope) = &parsed.scope
        && scope != "admin"
    {
        return Err(bad_request());
    }
    let ed_pub = decode32(&parsed.ed_pub)?;
    let x25519_pub = decode32(&parsed.x25519_pub)?;
    let record = DeviceRecord {
        fingerprint: device_fingerprint(&ed_pub),
        ed_pub,
        x25519_pub,
        scope: "admin".into(),
        added_ms: now_ms,
    };
    Ok((record, ed_pub))
}

fn device_json(record: &DeviceRecord) -> serde_json::Value {
    serde_json::json!({
        "fingerprint": device_fingerprint_text(&record.ed_pub),
        "ed_pub": b64_encode(&record.ed_pub),
        "x25519_pub": b64_encode(&record.x25519_pub),
        "scope": record.scope,
        "added_ms": record.added_ms,
    })
}

/// Whether `gate` lets a caller presenting `presented` (the
/// `X-Delu-Creation-Secret` header's value) create a vault.
#[must_use]
pub fn creation_allowed(gate: &CreationGate, presented: Option<&str>) -> bool {
    match gate {
        CreationGate::Open => true,
        CreationGate::Closed => false,
        // An empty configured secret is a misconfiguration, never an open
        // gate: refuse exactly like Closed (review M2).
        CreationGate::Secret(secret) if secret.is_empty() => false,
        CreationGate::Secret(secret) => {
            let presented_bytes = crypt_b64_decode(presented.unwrap_or("")).unwrap_or_default();
            // Compare SHA-256 digests of both secrets: the constant-time
            // compare then runs over equal-length inputs whatever was
            // presented, so its timing leaks no length (C02-03 review).
            let presented_digest = Sha256::digest(&presented_bytes);
            let secret_digest = Sha256::digest(secret.as_bytes());
            ct_eq_bytes(&presented_digest, &secret_digest)
        }
    }
}

/// The code and message of a refusal by `gate`. A server that takes no new
/// vault from anyone says so, so that no client asks for a password that does
/// not exist.
pub(crate) fn creation_refusal(gate: &CreationGate) -> (&'static str, &'static str) {
    match gate {
        CreationGate::Secret(secret) if !secret.is_empty() => (
            "creation_closed",
            "Vault creation is closed on this server.",
        ),
        _ => ("creation_off", "This server takes no new vaults."),
    }
}

/// The one refusal of vault creation and of the check before it.
fn check_creation_gate(cfg: &ServerConfig, req: &Request) -> ApiResult<()> {
    if creation_allowed(&cfg.creation_gate, req.header("X-Delu-Creation-Secret")) {
        return Ok(());
    }
    let (code, message) = creation_refusal(&cfg.creation_gate);
    Err(ApiError::new(403, code, message))
}

fn create_vault_inner<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    now_ms: i64,
) -> ApiResult<Response> {
    let parsed: CreateVaultBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    let vault_id: VaultId = parsed.vault_id.parse().map_err(|_| bad_request())?;
    // Canonical text form only (slice-5 review I5): a differently-cased
    // spelling parses to the same id but must never name a second store.
    if parsed.vault_id != vault_id.to_string() {
        return Err(bad_request());
    }
    let ed_pub = decode32(&parsed.ed_pub)?;
    let x25519_pub = decode32(&parsed.x25519_pub)?;
    let enrol_pub = decode32(&parsed.enrol_pub)?;
    let recovery_pub = decode32(&parsed.recovery_pub)?;
    let slot = b64_decode(&parsed.slot)?;
    if slot.is_empty() || slot.len() > MAX_SLOT_LEN {
        return Err(bad_request());
    }
    // Creator signature over the body, verified with the body's own key; the
    // fingerprint header must be that key's fingerprint (§7.5 creation).
    let signed = parse_signed_headers(req)?;
    if signed.fingerprint != device_fingerprint(&ed_pub) {
        return Err(bad_signature());
    }
    let canonical = canonical_request(
        &req.method,
        &cfg.origin,
        &req.path,
        &req.body,
        signed.timestamp,
        &signed.nonce,
        signed.fingerprint_text,
    )
    .map_err(|_| bad_signature())?;
    verify_request(&ed_pub, &canonical, &signed.signature).map_err(|_| bad_signature())?;
    check_clock_skew(signed.timestamp, now_ms)?;
    check_creation_gate(cfg, req)?;
    let record = VaultRecord {
        vault_id,
        slot,
        enrol_pub,
        recovery_pub: Some(recovery_pub),
        state: VaultState::Active,
    };
    store.create_vault(record).map_err(|e| match e {
        StoreError::VaultExists => ApiError::new(409, "vault_exists", "That vault already exists."),
        _ => internal(),
    })?;
    let creator = DeviceRecord {
        fingerprint: device_fingerprint(&ed_pub),
        ed_pub,
        x25519_pub,
        scope: "admin".into(),
        added_ms: now_ms,
    };
    store
        .add_device(&vault_id, creator)
        .map_err(|_| internal())?;
    Ok(Response::json(
        201,
        serde_json::json!({ "vault_id": parsed.vault_id }),
    ))
}

#[derive(Debug, Serialize)]
struct ChangeJson {
    seq: u64,
    blob_id: String,
    size: u64,
    kind: u8,
    /// Who sent it, as a fingerprint: a device reading only the lists it
    /// needs picks the newest of each.
    sender: String,
}

/// Whether a new file of `len` bytes may be kept, the one rule for a full
/// vault. Every other write is a few small rows, and is never weighed.
fn room_for<S: Store>(store: &S, len: usize, most: u64) -> ApiResult<()> {
    let len = u64::try_from(len).unwrap_or(u64::MAX);
    if store.database_size().saturating_add(len) > most {
        return Err(storage_full());
    }
    Ok(())
}

/// Room for a new file. The root of a removal gets past the ceiling, but not
/// beside every root a device holds back: those go first.
fn room_for_file<S: Store>(
    store: &mut S,
    vault_id: VaultId,
    len: usize,
    root: bool,
) -> ApiResult<()> {
    let fits = room_for(store, len, STORAGE_CEILING);
    if !root || fits.is_ok() {
        return fits;
    }
    store
        .drop_unsent_manifests(&vault_id)
        .map_err(|_| internal())?;
    room_for(store, len, ROOT_CEILING)
}

/// Handles one request end to end. `now_ms` is the server clock (injected so
/// the core reads no clock itself) and `rng` supplies challenge and pairing
/// randomness; time and entropy are inputs, per the workspace rule.
/// The request is taken by value so a blob PUT body moves into the store
/// instead of being cloned (slice-5 review I4).
pub fn handle<S: Store, R: RandomSource>(
    store: &mut S,
    cfg: &ServerConfig,
    mut req: Request,
    now_ms: i64,
    rng: &mut R,
) -> Response {
    let mut response = match handle_inner(store, cfg, &mut req, now_ms, rng) {
        Ok(response) => response,
        Err(error) => error.into_response(),
    };
    response
        .headers
        .push((VERSION_HEADER.to_owned(), SERVER_VERSION.to_string()));
    response
}

// Reason: one routing function over the whole v1 route table; splitting it
// would scatter the authorisation order this ordering exists to keep visible.
#[allow(clippy::too_many_lines)]
fn handle_inner<S: Store, R: RandomSource>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &mut Request,
    now_ms: i64,
    rng: &mut R,
) -> ApiResult<Response> {
    let path = req.path_only();
    let segments: Vec<&str> = path.split('/').collect();
    // Whether creation would be let in, asked before a recovery key is made.
    // It reads and writes nothing.
    if is_creation_check(&req.method, path) {
        check_creation_gate(cfg, req)?;
        return Ok(Response {
            status: 204,
            headers: Vec::new(),
            body: Vec::new(),
        });
    }
    // ["", "v1", "vaults", ...]
    if segments.len() < 3 || segments[1] != "v1" || segments[2] != "vaults" {
        return Err(not_found());
    }
    if segments.len() == 3 {
        if req.method == "POST" {
            return create_vault_inner(store, cfg, req, now_ms);
        }
        return Err(not_found());
    }
    let vault_id: VaultId = segments[3].parse().map_err(|_| bad_request())?;
    if segments[3] != vault_id.to_string() {
        return Err(bad_request());
    }
    let rest = &segments[4..];

    // The one signed call allowed while deleting (§7.5): cancel within grace.
    if rest == ["cancel-delete"] && req.method == "POST" {
        return cancel_delete(store, cfg, req, vault_id, now_ms);
    }

    // Public-to-vault-id-holder routes: slot and recovery challenge. These and
    // what the recovery key signs answer for a vault being deleted too.
    if rest == ["slot"] && req.method == "GET" {
        let record = find_vault(store, vault_id, now_ms)?;
        return Ok(Response::json(
            200,
            serde_json::json!({
                "slot": b64_encode(&record.slot),
                "enrol_pub": b64_encode(&record.enrol_pub),
                "recovery_pub": record.recovery_pub.map(|key| b64_encode(&key)),
            }),
        ));
    }
    if rest == ["recovery-challenge"] && req.method == "GET" {
        find_vault(store, vault_id, now_ms)?;
        if cfg.challenge_secret == [0u8; 32] {
            return Err(internal());
        }
        // Stateless (verification N2): the server stores nothing for a
        // challenge, so unauthenticated GETs cannot evict the owner's.
        let expires_at_ms = now_ms.saturating_add(CHALLENGE_TTL_MS);
        let challenge = challenge_mac(&cfg.challenge_secret, vault_id, expires_at_ms)?;
        return Ok(Response::json(
            200,
            serde_json::json!({
                "challenge": b64_encode(&challenge),
                "expires_at_ms": expires_at_ms,
            }),
        ));
    }
    if rest == ["devices", "recovery"] && req.method == "POST" {
        return recover(store, cfg, req, vault_id, now_ms);
    }
    if rest == ["recovery-delete"] && req.method == "POST" {
        return recovery_delete(store, cfg, req, vault_id, now_ms);
    }
    if rest == ["recovery-cancel"] && req.method == "POST" {
        return recovery_cancel(store, cfg, req, vault_id, now_ms);
    }
    if rest.len() == 3
        && rest[0] == "pairings"
        && (rest[2] == "join" && req.method == "POST"
            || rest[2] == "join-status" && req.method == "GET"
            || rest[2] == "hello" && (req.method == "POST" || req.method == "GET"))
    {
        let pairing_id: PairingId = rest[1].parse().map_err(|_| bad_request())?;
        return match rest[2] {
            "join" => pairing_join(store, req, vault_id, pairing_id, now_ms),
            "join-status" => pairing_join_status(store, cfg, req, vault_id, pairing_id, now_ms),
            "hello" if req.method == "POST" => {
                pairing_hello_post(store, cfg, req, vault_id, pairing_id, now_ms)
            }
            _ => pairing_hello_get(store, cfg, vault_id, pairing_id, now_ms),
        };
    }
    if rest.len() == 4
        && rest[0] == "pairings"
        && rest[2] == "join-status"
        && rest[3] == "ack"
        && req.method == "POST"
    {
        let pairing_id: PairingId = rest[1].parse().map_err(|_| bad_request())?;
        return pairing_ack(store, cfg, req, vault_id, pairing_id, now_ms);
    }
    if rest.len() == 4
        && rest[0] == "pairings"
        && rest[2] == "join"
        && rest[3] == "end"
        && req.method == "POST"
    {
        let pairing_id: PairingId = rest[1].parse().map_err(|_| bad_request())?;
        return pairing_leave(store, req, vault_id, pairing_id, now_ms);
    }

    // Everything else needs the vault to be live, then an enrolled device, or
    // the recovery key reading.
    let record = find_vault(store, vault_id, now_ms)?;
    if let VaultState::Deleting { since_ms, by_key } = record.state
        && !names_recovery_key(&record, req)
    {
        return Err(vault_deleting(since_ms, by_key));
    }

    match rest {
        ["devices"] if req.method == "GET" => {
            let _auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Read)?;
            let devices: Vec<serde_json::Value> =
                store.devices(&vault_id).iter().map(device_json).collect();
            // Only the recovery key reads a library being deleted.
            let deleting = match record.state {
                VaultState::Deleting { since_ms, by_key } => serde_json::json!({
                    "purge_after_ms": since_ms.saturating_add(DELETE_GRACE_MS),
                    "by_key": by_key,
                }),
                VaultState::Active => serde_json::Value::Null,
            };
            // The server's time: a delete confirmed now is dated by it.
            Ok(Response::json(
                200,
                serde_json::json!({ "devices": devices, "deleting": deleting, "now_ms": now_ms }),
            ))
        }
        ["devices"] if req.method == "POST" => {
            let _auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Change)?;
            no_recover_waiting(store, vault_id)?;
            let (record, _) = parse_enrol_body(&req.body, now_ms)?;
            let fingerprint = device_fingerprint_text(&record.ed_pub);
            place_for(store, vault_id, &record.fingerprint)?;
            store.add_device(&vault_id, record).map_err(enrol_error)?;
            Ok(Response::json(
                201,
                serde_json::json!({ "fingerprint": fingerprint }),
            ))
        }
        ["unneeded"] if req.method == "POST" => {
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Change)?;
            unneeded(store, req, vault_id, &auth, now_ms)
        }
        ["epochs"] if req.method == "POST" => {
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Change)?;
            start_epoch(store, req, vault_id, &auth)
        }
        ["epochs"] if req.method == "GET" => {
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Read)?;
            if let Some(limited) = rate_check(
                store,
                vault_id,
                &auth,
                RateClass::Changes,
                1,
                cfg.limits.changes_per_min,
                now_ms,
            ) {
                return Ok(limited);
            }
            let since: u16 = match req.query_param("since") {
                Some(text) => text.trim().parse().map_err(|_| bad_request())?,
                None => 0,
            };
            // One more than a page, to know whether there are more.
            let mut found = store.key_records(&vault_id, since, KEY_RECORD_PAGE + 1);
            let has_more = found.len() > KEY_RECORD_PAGE;
            found.truncate(KEY_RECORD_PAGE);
            let records: Vec<serde_json::Value> = found
                .into_iter()
                .map(|(epoch, record)| {
                    serde_json::json!({ "epoch": epoch, "record": b64_encode(&record) })
                })
                .collect();
            Ok(Response::json(
                200,
                serde_json::json!({
                    "epoch": store.epoch(&vault_id),
                    "records": records,
                    "has_more": has_more,
                }),
            ))
        }
        ["pairings"] if req.method == "POST" => {
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Change)?;
            no_recover_waiting(store, vault_id)?;
            // Bound abandoned sessions (C02-01 review): sweep this vault's
            // expired rows first, then the creation rate class, then the
            // open-session cap — an enrolled device looping here gets 429,
            // never unbounded rows.
            store.prune_expired_pairings(&vault_id, now_ms);
            if let Some(limited) = rate_check(
                store,
                vault_id,
                &auth,
                RateClass::Pairing,
                1,
                cfg.limits.pairings_per_min,
                now_ms,
            ) {
                return Ok(limited);
            }
            if store.open_pairing_count(&vault_id, now_ms) >= MAX_OPEN_PAIRINGS {
                return Ok(rate_limited(retry_after_secs(now_ms)));
            }
            let pairing_id = PairingId::generate(rng).map_err(|_| internal())?;
            let expires_at_ms = now_ms.saturating_add(PAIRING_TTL_MS);
            store
                .put_pairing(PairingRecord {
                    vault_id,
                    pairing_id,
                    expires_at_ms,
                    join_sealed: None,
                    wrap_sealed: None,
                    hello: None,
                    pake_msg_a: None,
                    state: PairingState::Open,
                })
                .map_err(|_| internal())?;
            Ok(Response::json(
                201,
                serde_json::json!({
                    "pairing_id": pairing_id.to_string(),
                    "expires_at_ms": expires_at_ms,
                }),
            ))
        }
        ["pairings", pairing_text] if req.method == "GET" => {
            let pairing_id: PairingId = pairing_text.parse().map_err(|_| bad_request())?;
            let _auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Read)?;
            // The adding device signs this, so it is told of an ended session.
            let record = known_pairing(store, vault_id, pairing_id, now_ms)?;
            let status = match record.state {
                PairingState::Open => "waiting",
                PairingState::PakeStarted => "pake-started",
                PairingState::Joined => "joined",
                PairingState::Approved => "approved",
                PairingState::Ended(why) => return Ok(ended_answer(why)),
            };
            Ok(Response::json(
                200,
                serde_json::json!({
                    "status": status,
                    "sealed": record.join_sealed.map(|b| b64_encode(&b)),
                    "pake_msg_a": record.pake_msg_a.map(|b| b64_encode(&b)),
                    "expires_at_ms": record.expires_at_ms,
                }),
            ))
        }
        ["pairings", pairing_text, "end"] if req.method == "POST" => {
            let pairing_id: PairingId = pairing_text.parse().map_err(|_| bad_request())?;
            let _auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Change)?;
            let parsed: EndBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
            let why = match parsed.reason.as_str() {
                "digits" => PairingEnd::Digits,
                "refused" => PairingEnd::Refused,
                _ => return Err(bad_request()),
            };
            let record = known_pairing(store, vault_id, pairing_id, now_ms)?;
            end_pairing(store, record, why)
        }
        ["pairings", pairing_text, "approve"] if req.method == "POST" => {
            let pairing_id: PairingId = pairing_text.parse().map_err(|_| bad_request())?;
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Change)?;
            no_recover_waiting(store, vault_id)?;
            pairing_approve(store, req, vault_id, pairing_id, &auth, now_ms)
        }
        ["blobs", blob_text] if req.method == "PUT" => {
            let blob_id: BlobId = blob_text.parse().map_err(|_| bad_request())?;
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Upload)?;
            if let Some(limited) = rate_check(
                store,
                vault_id,
                &auth,
                RateClass::Put,
                1,
                cfg.limits.put_per_min,
                now_ms,
            ) {
                return Ok(limited);
            }
            if req.body.is_empty() {
                return Err(bad_request());
            }
            let kind_byte = req.body.get(1).copied().unwrap_or(0);
            let limit = if is_manifest_kind(kind_byte) {
                cfg.limits.manifest_envelope_max
            } else {
                cfg.limits.data_envelope_max
            };
            if req.body.len() > limit {
                return Err(ApiError::new(413, "too_large", "That object is too large."));
            }
            // Once the key has changed, a new object is taken only under the
            // newest one, so no device can go on writing under a key a removed
            // device holds. A device list is taken only under the newest one
            // from the start: one naming a key that is not there would stop
            // whoever reads the lists. The one thing taken under the key to
            // come is a root, which is held back. Bytes already stored keep
            // answering as before.
            let epoch = store.epoch(&vault_id);
            let root = is_new_root(&req.body, epoch);
            // A root is only ever one to come. One whose removal another beat
            // says the epoch that is now current, under a key nobody has: it
            // must never reach the feed, however it is sent again.
            let out_of_date = kind_byte == Kind::RootManifest.byte()
                || (epoch > 1 || is_manifest_kind(kind_byte))
                    && !delu_crypt::parse_header(&req.body)
                        .is_ok_and(|header| header.epoch == epoch);
            if !root
                && out_of_date
                && !matches!(
                    store.blob_state(&vault_id, &blob_id),
                    Some(BlobState::Stored { .. })
                )
            {
                return Err(stale_epoch());
            }
            // Bytes the server has already keep answering on a full vault.
            if store.blob_state(&vault_id, &blob_id).is_none() {
                room_for_file(store, vault_id, req.body.len(), root)?;
            }
            let (status, seq) = match store.put_blob(
                &vault_id,
                blob_id,
                std::mem::take(&mut req.body),
                kind_byte,
            ) {
                PutOutcome::CreatedPending | PutOutcome::ExistsPending => {
                    if root {
                        store
                            .hold_root(&vault_id, &auth.record.fingerprint, blob_id)
                            .map_err(|_| internal())?;
                    }
                    // A root commits to number 0: it is not in the feed.
                    match store.commit_blob(&vault_id, &blob_id, &auth.record.fingerprint) {
                        Some(seq) => (201, seq),
                        None => return Err(internal()),
                    }
                }
                PutOutcome::ExistsSame { seq } => (200, seq),
                PutOutcome::Conflict => {
                    return Err(ApiError::new(
                        409,
                        "blob_conflict",
                        "That blob id already holds different bytes.",
                    ));
                }
                PutOutcome::VaultNotFound => return Err(vault_not_found()),
            };
            Ok(Response::json(
                status,
                serde_json::json!({ "blob_id": blob_id.to_string(), "seq": seq }),
            ))
        }
        ["blobs", blob_text] if req.method == "GET" => {
            let blob_id: BlobId = blob_text.parse().map_err(|_| bad_request())?;
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Read)?;
            let size = stored_size(store, vault_id, blob_id);
            if let Some(limited) = count_read(store, cfg, vault_id, &auth, size, now_ms) {
                return Ok(limited);
            }
            let bytes = store.get_blob(&vault_id, &blob_id).ok_or_else(not_found)?;
            Ok(Response::bytes(200, bytes))
        }
        ["blobs:get"] if req.method == "POST" => read_blobs(store, cfg, req, vault_id, now_ms),
        ["changes"] if req.method == "GET" => {
            let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Read)?;
            if let Some(limited) = rate_check(
                store,
                vault_id,
                &auth,
                RateClass::Changes,
                1,
                cfg.limits.changes_per_min,
                now_ms,
            ) {
                return Ok(limited);
            }
            let since_text = req.query_param("since").unwrap_or_else(|| "0".into());
            let since: u64 = since_text.trim().parse().map_err(|_| bad_request())?;
            let limit: usize = match req.query_param("limit") {
                Some(text) => text.trim().parse().map_err(|_| bad_request())?,
                None => MAX_CHANGES_PAGE,
            };
            let limit = limit.clamp(1, MAX_CHANGES_PAGE);
            // Who read, for clearing. The recovery key is no device, and a
            // read never fails for want of room.
            let device = &auth.record.fingerprint;
            if store.device(&vault_id, device).is_some() && room_for(store, 0, ROOT_CEILING).is_ok()
            {
                clearing::heard(store, vault_id, device, now_ms).map_err(|_| internal())?;
            }
            let (rows, has_more) = store.changes(&vault_id, since, limit);
            let next_cursor = rows.last().map_or(since, |row| row.seq);
            let changes: Vec<ChangeJson> = rows
                .iter()
                .map(|row: &ChangeEntry| ChangeJson {
                    seq: row.seq,
                    blob_id: row.blob_id.to_string(),
                    size: row.size,
                    kind: row.kind,
                    sender: b64_encode(&row.sender),
                })
                .collect();
            // The key epoch, and which record started it: a device sees from
            // these that the key changed, or that the server went back.
            let epoch = store.epoch(&vault_id);
            let record = store
                .key_records(&vault_id, epoch.saturating_sub(1), 1)
                .pop()
                .map(|(_, bytes)| delu_crypt::sha256_hex(&bytes));
            Ok(Response::json(
                200,
                serde_json::json!({
                    "changes": serde_json::to_value(&changes).unwrap_or(serde_json::Value::Null),
                    "next_cursor": next_cursor.to_string(),
                    "has_more": has_more,
                    "epoch": epoch,
                    "record": record,
                }),
            ))
        }
        [] if req.method == "DELETE" => {
            let _auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Leave)?;
            let purge_after_ms = now_ms.saturating_add(DELETE_GRACE_MS);
            store
                .set_vault_state(
                    &vault_id,
                    VaultState::Deleting {
                        since_ms: now_ms,
                        by_key: false,
                    },
                )
                .map_err(|_| internal())?;
            Ok(Response::json(
                200,
                serde_json::json!({ "status": "deleting", "purge_after_ms": purge_after_ms }),
            ))
        }
        _ => Err(not_found()),
    }
}

#[derive(Debug, Deserialize)]
struct UnneededBody {
    ids: Vec<String>,
}

/// What a device no longer needs, and a run of clearing if one is due.
fn unneeded<S: Store>(
    store: &mut S,
    req: &Request,
    vault_id: VaultId,
    auth: &Authed,
    now_ms: i64,
) -> ApiResult<Response> {
    let body: UnneededBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    if body.ids.len() > MAX_UNNEEDED_IDS {
        return Err(bad_request());
    }
    let ids = body
        .ids
        .iter()
        .map(|id| id.parse().map_err(|_| bad_request()))
        .collect::<ApiResult<Vec<BlobId>>>()?;
    let device = &auth.record.fingerprint;
    // Whoever asks is here, whether or not it names anything.
    clearing::heard(store, vault_id, device, now_ms).map_err(|_| internal())?;
    clearing::name(store, vault_id, device, ids, now_ms).map_err(|_| internal())?;
    let cleared = clearing::clear(store, vault_id, now_ms).map_err(|_| internal())?;
    Ok(Response::json(
        200,
        serde_json::json!({ "cleared": cleared }),
    ))
}

fn cancel_delete<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    now_ms: i64,
) -> ApiResult<Response> {
    let record = find_vault(store, vault_id, now_ms)?;
    // Replay-recorded like other admin-class calls (review M4).
    let _auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Leave)?;
    match record.state {
        VaultState::Deleting { by_key: false, .. } => {}
        VaultState::Deleting { by_key: true, .. } => {
            return Err(ApiError::new(
                409,
                "key_delete",
                "Only the recovery key can cancel this.",
            ));
        }
        VaultState::Active => {
            return Err(ApiError::new(
                409,
                "invalid_state",
                "This vault is not being deleted.",
            ));
        }
    }
    store
        .set_vault_state(&vault_id, VaultState::Active)
        .map_err(|_| internal())?;
    Ok(Response::json(
        200,
        serde_json::json!({ "status": "active" }),
    ))
}

#[derive(Debug, Deserialize)]
struct RecoveryBody {
    ed_pub: String,
    x25519_pub: String,
    signature: String,
    expires_at_ms: i64,
    /// The devices that stay, besides this one.
    keep: Vec<String>,
    /// `false` when no key change can follow: nothing to hold the others for.
    /// Not signed, as the hold is a courtesy and nothing depends on it.
    #[serde(default)]
    owes_change: Option<bool>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RecoveryDeleteBody {
    signature: String,
    expires_at_ms: i64,
}

fn challenge_expired() -> ApiError {
    ApiError::new(
        401,
        "challenge_expired",
        "The recovery challenge has expired. Ask for a new one.",
    )
}

/// The challenge a recovery request signed. Stateless (verification N2): the
/// MAC is recomputed for the claimed expiry, and consumed in the used-set only
/// once the signature holds. Junk attempts consume nothing.
fn issued_challenge(
    cfg: &ServerConfig,
    vault_id: VaultId,
    expires_at_ms: i64,
    now_ms: i64,
) -> ApiResult<[u8; 32]> {
    if cfg.challenge_secret == [0u8; 32] {
        return Err(internal());
    }
    if now_ms > expires_at_ms {
        return Err(challenge_expired());
    }
    challenge_mac(&cfg.challenge_secret, vault_id, expires_at_ms)
}

fn recovery_signature(text: &str) -> ApiResult<[u8; 64]> {
    b64_decode(text)
        .map_err(|_| bad_signature())?
        .try_into()
        .map_err(|_| bad_signature())
}

fn recover_waiting() -> ApiError {
    ApiError::new(
        409,
        "recover_waiting",
        "The recovery key was used and the library key is not changed yet.",
    )
}

/// Nobody is added while a Recover waits for its key change: the change goes to
/// the devices chosen at Recover and to no other.
fn no_recover_waiting<S: Store>(store: &S, vault_id: VaultId) -> ApiResult<()> {
    match store.recovering(&vault_id) {
        Some(_) => Err(recover_waiting()),
        None => Ok(()),
    }
}

/// Recovering (§7.2): in one request, every device not named goes, with every
/// open invite and held-back root, a deletion under way is taken back and this
/// device is added, which the library then waits on to change its key. A later
/// recovery takes the wait over. Nothing an added device did can refuse it: it is not
/// weighed for room, and it takes no place from the limit of devices. The same
/// device may send it again.
fn recover<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    now_ms: i64,
) -> ApiResult<Response> {
    let record = find_vault(store, vault_id, now_ms)?;
    let parsed: RecoveryBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    if let Some(scope) = &parsed.scope
        && scope != "admin"
    {
        return Err(bad_request());
    }
    let ed_pub = decode32(&parsed.ed_pub)?;
    let x25519_pub = decode32(&parsed.x25519_pub)?;
    if parsed.keep.len() > MAX_DEVICES {
        return Err(bad_request());
    }
    let kept = parsed
        .keep
        .iter()
        .map(|text| parse_fingerprint_text(text).map_err(|_| bad_request()))
        .collect::<ApiResult<Vec<_>>>()?;
    let signature = recovery_signature(&parsed.signature)?;
    let challenge = issued_challenge(cfg, vault_id, parsed.expires_at_ms, now_ms)?;
    verify_recover(
        vault_id,
        &record.enrol_pub,
        &challenge,
        &ed_pub,
        &x25519_pub,
        &kept,
        &signature,
    )
    .map_err(|_| bad_signature())?;
    if !store.record_used_challenge(&vault_id, &challenge, parsed.expires_at_ms, now_ms) {
        return Err(challenge_expired());
    }
    let device = DeviceRecord {
        fingerprint: device_fingerprint(&ed_pub),
        ed_pub,
        x25519_pub,
        scope: "admin".into(),
        added_ms: now_ms,
    };
    let fingerprint = device_fingerprint_text(&ed_pub);
    // Before anything is written: keys that were removed stay out.
    if store.is_revoked(&vault_id, &device.fingerprint) {
        return Err(enrol_error(StoreError::DeviceRemoved));
    }
    let mut keep = parsed.keep;
    keep.push(fingerprint.clone());
    let (_, going) = split_devices(store, vault_id, &keep, &[]);
    for gone in &going {
        store
            .remove_device(&vault_id, gone)
            .map_err(|_| internal())?;
    }
    store.delete_pairings(&vault_id);
    store
        .drop_unsent_manifests(&vault_id)
        .map_err(|_| internal())?;
    store
        .set_vault_state(&vault_id, VaultState::Active)
        .map_err(|_| internal())?;
    let recovered = device.fingerprint;
    if store.device(&vault_id, &recovered).is_none() {
        store.add_device(&vault_id, device).map_err(enrol_error)?;
    }
    let holds = parsed.owes_change != Some(false);
    store
        .set_recovering(&vault_id, holds.then_some(&recovered))
        .map_err(|_| internal())?;
    Ok(Response::json(
        201,
        serde_json::json!({
            "fingerprint": fingerprint,
            "removed": going.iter().map(|fp| b64_encode(fp)).collect::<Vec<_>>(),
        }),
    ))
}

/// Keeping the copy with the recovery key: a deletion under way is taken back,
/// whoever asked for it, and nothing else happens. No device is signed out.
fn recovery_cancel<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    now_ms: i64,
) -> ApiResult<Response> {
    let record = find_vault(store, vault_id, now_ms)?;
    let parsed: RecoveryDeleteBody =
        serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    let signature = recovery_signature(&parsed.signature)?;
    let challenge = issued_challenge(cfg, vault_id, parsed.expires_at_ms, now_ms)?;
    verify_recovery_cancel(vault_id, &record.enrol_pub, &challenge, &signature)
        .map_err(|_| bad_signature())?;
    if !store.record_used_challenge(&vault_id, &challenge, parsed.expires_at_ms, now_ms) {
        return Err(challenge_expired());
    }
    store
        .set_vault_state(&vault_id, VaultState::Active)
        .map_err(|_| internal())?;
    Ok(Response::json(
        200,
        serde_json::json!({ "status": "active" }),
    ))
}

/// Deleting with the recovery key: the same 7 days, and only the key takes it
/// back, by [`recover`]. It takes over a deletion a device asked for and keeps
/// its date, so that nothing already promised gone stays longer; sent again, it
/// keeps its own.
fn recovery_delete<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    now_ms: i64,
) -> ApiResult<Response> {
    let record = find_vault(store, vault_id, now_ms)?;
    let parsed: RecoveryDeleteBody =
        serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    let signature = recovery_signature(&parsed.signature)?;
    let challenge = issued_challenge(cfg, vault_id, parsed.expires_at_ms, now_ms)?;
    verify_recovery_delete(vault_id, &record.enrol_pub, &challenge, &signature)
        .map_err(|_| bad_signature())?;
    if !store.record_used_challenge(&vault_id, &challenge, parsed.expires_at_ms, now_ms) {
        return Err(challenge_expired());
    }
    let since_ms = match record.state {
        VaultState::Deleting { since_ms, .. } => since_ms,
        VaultState::Active => now_ms,
    };
    store
        .set_vault_state(
            &vault_id,
            VaultState::Deleting {
                since_ms,
                by_key: true,
            },
        )
        .map_err(|_| internal())?;
    Ok(Response::json(
        200,
        serde_json::json!({
            "status": "deleting",
            "purge_after_ms": since_ms.saturating_add(DELETE_GRACE_MS),
            "by_key": true,
        }),
    ))
}

/// A session that still takes messages. An ended one answers like one that
/// never was.
fn live_pairing<S: Store>(
    store: &mut S,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<PairingRecord> {
    let record = known_pairing(store, vault_id, pairing_id, now_ms)?;
    if matches!(record.state, PairingState::Ended(_)) {
        return Err(not_found());
    }
    Ok(record)
}

/// A session the server still holds, ended or not. Only its two sides may
/// learn that it ended, so their routes alone read through this.
fn known_pairing<S: Store>(
    store: &mut S,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<PairingRecord> {
    let record = store
        .pairing(&vault_id, &pairing_id)
        .ok_or_else(not_found)?;
    // The first call that finds a session expired answers 410 gone and
    // deletes it; later calls answer 404 (review M5).
    if now_ms > record.expires_at_ms {
        store.delete_pairing(&vault_id, &pairing_id);
        if matches!(record.state, PairingState::Ended(_)) {
            return Err(not_found());
        }
        return Err(ApiError::new(
            410,
            "gone",
            "This pairing session has expired.",
        ));
    }
    Ok(record)
}

/// What only the new device and the adding one hold: the first message of the
/// digit exchange, as the new device sent it.
fn is_joiner(record: &PairingRecord, proof: Option<&[u8]>) -> bool {
    proof.is_some_and(|proof| !proof.is_empty() && record.pake_msg_a.as_deref() == Some(proof))
}

fn ended_answer(why: PairingEnd) -> Response {
    Response::json(
        200,
        serde_json::json!({ "status": "ended", "reason": why.name() }),
    )
}

/// Ends a session for one of its sides. Ending twice is harmless and the first
/// reason stands. A device already added is not taken back here.
fn end_pairing<S: Store>(
    store: &mut S,
    mut record: PairingRecord,
    why: PairingEnd,
) -> ApiResult<Response> {
    let why = match record.state {
        PairingState::Ended(first) => first,
        PairingState::Approved => {
            return Err(ApiError::new(
                409,
                "invalid_state",
                "This device was already added.",
            ));
        }
        PairingState::Open | PairingState::PakeStarted | PairingState::Joined => {
            record.state = PairingState::Ended(why);
            record.hello = None;
            record.join_sealed = None;
            store.update_pairing(record).map_err(|_| internal())?;
            why
        }
    };
    Ok(ended_answer(why))
}

/// The new device stops. It proves itself with what it sent; a stranger, a
/// wrong proof and a session that is unknown or out of time all read the same.
fn pairing_leave<S: Store>(
    store: &mut S,
    req: &Request,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<Response> {
    load_vault(store, vault_id, now_ms)?;
    let parsed: LeaveBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    let proof = b64_decode(&parsed.proof)?;
    let record = store
        .pairing(&vault_id, &pairing_id)
        .filter(|record| now_ms <= record.expires_at_ms && is_joiner(record, Some(&proof)))
        .ok_or_else(not_found)?;
    end_pairing(store, record, PairingEnd::Stopped)
}

#[derive(Debug, Deserialize)]
struct EndBody {
    reason: String,
}

#[derive(Debug, Deserialize)]
struct LeaveBody {
    proof: String,
}

#[derive(Debug, Deserialize)]
struct SealedBody {
    sealed: Option<String>,
    pake_msg_a: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HelloBody {
    hello: String,
}

#[derive(Debug, Deserialize)]
struct ApproveBody {
    sealed_wrap: String,
    /// The epoch of the key inside the wrap.
    #[serde(default = "first_epoch")]
    epoch: u16,
}

const fn first_epoch() -> u16 {
    1
}

#[derive(Debug, Deserialize)]
struct EpochBody {
    epoch: u16,
    remove: Vec<String>,
    record: String,
    /// The devices the record hands the new key to.
    keep: Vec<String>,
    /// The newest manifest the caller had read when it made the record.
    after: u64,
    /// The first manifest of the new history, which the caller uploaded and
    /// the server holds back.
    root: String,
}

/// The most bytes a key record may take: room for [`MAX_DEVICES`] devices
/// kept (219 bytes each) and [`MAX_REMOVED_AT_ONCE`] removed, with their last
/// changes.
const MAX_KEY_RECORD_LEN: usize = 16 * 1024;
/// The most devices one removal names.
const MAX_REMOVED_AT_ONCE: usize = 64;
/// The most key records one reply carries.
const KEY_RECORD_PAGE: usize = 16;

fn enrol_error(error: StoreError) -> ApiError {
    match error {
        StoreError::DeviceExists => {
            ApiError::new(409, "device_exists", "That device is already enrolled.")
        }
        StoreError::DeviceRemoved => ApiError::new(
            409,
            "device_removed",
            "That device was removed from this vault. Start adding it again.",
        ),
        _ => internal(),
    }
}

/// Refuses a device there is no place for. One already in keeps its own.
fn place_for<S: Store>(store: &S, vault_id: VaultId, fingerprint: &[u8; 16]) -> ApiResult<()> {
    if store.device(&vault_id, fingerprint).is_none()
        && store.devices(&vault_id).len() >= MAX_DEVICES
    {
        return Err(ApiError::new(
            409,
            "too_many_devices",
            "This library already has the most devices it can have. Remove one to add another.",
        ));
    }
    Ok(())
}

fn stale_epoch() -> ApiError {
    ApiError::new(409, "stale_epoch", "This vault has a newer key.")
}

/// Removes devices and starts the next key epoch with the record that carries
/// the new key, and lets the root of the new history into the feed: one call,
/// so none happens without the others. Every check comes before the first
/// write.
fn start_epoch<S: Store>(
    store: &mut S,
    req: &Request,
    vault_id: VaultId,
    auth: &Authed,
) -> ApiResult<Response> {
    let parsed: EpochBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    // Only the device that recovered changes the key it waits for.
    if store
        .recovering(&vault_id)
        .is_some_and(|device| device != auth.record.fingerprint)
    {
        return Err(recover_waiting());
    }
    if store.epoch(&vault_id).checked_add(1) != Some(parsed.epoch) {
        return Err(stale_epoch());
    }
    let record = b64_decode(&parsed.record)?;
    if record.is_empty()
        || record.len() > MAX_KEY_RECORD_LEN
        || parsed.remove.len() > MAX_REMOVED_AT_ONCE
    {
        return Err(bad_request());
    }
    let mut remove = Vec::with_capacity(parsed.remove.len());
    for text in &parsed.remove {
        let fingerprint = parse_fingerprint_text(text).map_err(|_| bad_request())?;
        if fingerprint == auth.record.fingerprint {
            return Err(self_remove());
        }
        if remove.contains(&fingerprint) {
            return Err(bad_request());
        }
        remove.push(fingerprint);
    }
    // The caller's own, so that no other device chooses what it starts with.
    let root: BlobId = parsed.root.parse().map_err(|_| bad_request())?;
    if store.held_root(&vault_id, &auth.record.fingerprint) != Some(root) {
        return Err(ApiError::new(
            409,
            "root_missing",
            "The new copy of the library is not on the server. Try again.",
        ));
    }
    if !parsed
        .keep
        .contains(&device_fingerprint_text(&auth.record.ed_pub))
    {
        return Err(self_remove());
    }
    // Every device that does not stay goes, named or not.
    let (staying, going) = split_devices(store, vault_id, &parsed.keep, &remove);
    // The caller has to have read what the devices that stay sent. What one
    // that goes sent does not count, so it cannot put its removal off. It
    // stays in that device's own files.
    if store
        .manifest_senders(&vault_id, parsed.after)
        .iter()
        .any(|sender| staying.contains(sender))
    {
        return Err(ApiError::new(
            409,
            "changes_arrived",
            "The vault changed while this was being made. Try again.",
        ));
    }
    // Those named go too, enrolled or not: a server restored from a backup
    // may never have heard of one that holds its key.
    for fingerprint in going.iter().chain(&remove) {
        store
            .remove_device(&vault_id, fingerprint)
            .map_err(|_| internal())?;
    }
    // An invite made while a device that goes was still in does not outlive it.
    store.close_open_pairings(&vault_id);
    // Before the rest are dropped, so that it is not one of them.
    store
        .release_root(&vault_id, &auth.record.fingerprint)
        .ok_or_else(internal)?;
    store
        .drop_unsent_manifests(&vault_id)
        .map_err(|_| internal())?;
    store
        .add_key_record(&vault_id, parsed.epoch, record)
        .map_err(|_| internal())?;
    // Whoever got this far was the one waited on, if anybody was.
    store
        .set_recovering(&vault_id, None)
        .map_err(|_| internal())?;
    Ok(Response::json(
        201,
        serde_json::json!({
            "epoch": parsed.epoch,
            "removed": going.iter().map(|fp| b64_encode(fp)).collect::<Vec<_>>(),
        }),
    ))
}

fn self_remove() -> ApiError {
    ApiError::new(409, "self_remove", "A device cannot remove itself.")
}

/// The enrolled devices, as those that stay and those that go: `keep` names
/// who stays, and one also in `named` goes all the same. Signing out every
/// device not kept is one rule, whoever asks for it.
fn split_devices<S: Store>(
    store: &S,
    vault_id: VaultId,
    keep: &[String],
    named: &[[u8; 16]],
) -> (Vec<[u8; 16]>, Vec<[u8; 16]>) {
    let (staying, going): (Vec<DeviceRecord>, Vec<DeviceRecord>) =
        store.devices(&vault_id).into_iter().partition(|device| {
            !named.contains(&device.fingerprint)
                && keep.contains(&device_fingerprint_text(&device.ed_pub))
        });
    let fingerprints = |devices: Vec<DeviceRecord>| devices.iter().map(|d| d.fingerprint).collect();
    (fingerprints(staying), fingerprints(going))
}

fn pairing_join<S: Store>(
    store: &mut S,
    req: &Request,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<Response> {
    load_vault(store, vault_id, now_ms)?;
    let mut record = live_pairing(store, vault_id, pairing_id, now_ms)?;
    let parsed: SealedBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    let sealed = match &parsed.sealed {
        Some(text) => Some(b64_decode(text)?),
        None => None,
    };
    let pake_msg_a = match &parsed.pake_msg_a {
        Some(text) => Some(b64_decode(text)?),
        None => None,
    };
    if sealed.as_ref().is_none_or(Vec::is_empty) && parsed.sealed.is_some() {
        return Err(bad_request());
    }
    if pake_msg_a.as_ref().is_none_or(Vec::is_empty) && parsed.pake_msg_a.is_some() {
        return Err(bad_request());
    }
    if sealed.is_none() && pake_msg_a.is_none() {
        return Err(bad_request());
    }
    let already = || {
        ApiError::new(
            429,
            "rate_limited",
            "This pairing session already has a join message.",
        )
    };
    if sealed
        .as_ref()
        .is_some_and(|b| b.len() > MAX_JOIN_SEALED_LEN)
    {
        return Err(ApiError::new(413, "too_large", "That object is too large."));
    }
    if pake_msg_a
        .as_ref()
        .is_some_and(|b| b.len() > MAX_JOIN_SEALED_LEN)
    {
        return Err(ApiError::new(413, "too_large", "That object is too large."));
    }
    let status = match record.state {
        PairingState::Open => {
            if let Some(msg) = pake_msg_a {
                if record.pake_msg_a.is_some() {
                    return Err(already());
                }
                record.pake_msg_a = Some(msg);
                record.hello = None;
            }
            if let Some(sealed) = sealed {
                record.join_sealed = Some(sealed);
                record.state = PairingState::Joined;
                "joined"
            } else {
                record.state = PairingState::PakeStarted;
                "pake-started"
            }
        }
        PairingState::PakeStarted => {
            let Some(sealed) = sealed else {
                return Err(already());
            };
            record.join_sealed = Some(sealed);
            record.state = PairingState::Joined;
            "joined"
        }
        PairingState::Joined | PairingState::Approved => return Err(already()),
        PairingState::Ended(_) => return Err(not_found()),
    };
    store.update_pairing(record).map_err(|_| internal())?;
    Ok(Response::json(200, serde_json::json!({ "status": status })))
}

fn pairing_join_status<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<Response> {
    load_vault(store, vault_id, now_ms)?;
    // Lookup first (verification N1): only a holder of a live pairing id
    // spends that session's poll budget, never the vault's changes budget.
    let record = known_pairing(store, vault_id, pairing_id, now_ms)?;
    if let PairingState::Ended(why) = record.state {
        let proof = req.query_param("proof").and_then(|p| b64_decode(&p).ok());
        if !is_joiner(&record, proof.as_deref()) {
            return Err(not_found());
        }
        return Ok(ended_answer(why));
    }
    if !store.pairing_poll_allow(
        &vault_id,
        &pairing_id,
        now_ms,
        cfg.limits.pairing_polls_per_min,
    ) {
        return Ok(rate_limited(retry_after_secs(now_ms)));
    }
    match record.state {
        // Reading does not delete (M3): the wrap stays collectable until
        // the joiner acknowledges or the approved lifetime runs out.
        PairingState::Approved => {
            let wrap = record.wrap_sealed.clone().ok_or_else(internal)?;
            Ok(Response::json(
                200,
                serde_json::json!({ "status": "ready", "sealed_wrap": b64_encode(&wrap) }),
            ))
        }
        _ => Ok(Response::json(
            200,
            serde_json::json!({ "status": "waiting" }),
        )),
    }
}

/// The pending (joiner) device a sealed wrap names, verified under the
/// approver key embedded in the wrap itself (the `pairing_approve` rule).
fn wrap_pending_device(wrap: &[u8], ctx: PairContext) -> ApiResult<delu_crypt::WrapPendingDevice> {
    let mut embedded_approver = [0u8; 32];
    embedded_approver.copy_from_slice(wrap.get(1..33).ok_or_else(internal)?);
    verify_wrap_signature(&embedded_approver, ctx, wrap).map_err(|_| internal())
}

fn pairing_ack<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<Response> {
    load_vault(store, vault_id, now_ms)?;
    // Signed by the joining device (C02-04 review): the pairing id alone
    // is visible to anyone who saw the QR, so an unsigned ack would let
    // an onlooker delete an approved wrap before the joiner collects it.
    // The joiner was enrolled at approval, so the ordinary signed-call
    // checks apply; the handler then pins the signer to the wrap's
    // pending device — any other enrolled device is refused too.
    let auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Read)?;
    let record = live_pairing(store, vault_id, pairing_id, now_ms)?;
    if record.state != PairingState::Approved {
        return Err(ApiError::new(
            409,
            "invalid_state",
            "This pairing session has no wrap to acknowledge.",
        ));
    }
    let wrap = record.wrap_sealed.clone().ok_or_else(internal)?;
    let ctx = PairContext {
        vault_id,
        pairing_id,
    };
    let pending = wrap_pending_device(&wrap, ctx)?;
    if device_fingerprint(&pending.ed_public) != auth.record.fingerprint {
        return Err(ApiError::new(
            403,
            "wrong_scope",
            "Only the joining device can acknowledge this pairing.",
        ));
    }
    store.delete_pairing(&vault_id, &pairing_id);
    Ok(Response::json(200, serde_json::json!({ "status": "done" })))
}

fn pairing_hello_post<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    req: &Request,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<Response> {
    load_vault(store, vault_id, now_ms)?;
    let _auth = authenticate(store, cfg, req, vault_id, now_ms, Call::Invite)?;
    let mut record = live_pairing(store, vault_id, pairing_id, now_ms)?;
    if record.state != PairingState::Open || record.hello.is_some() {
        return Err(ApiError::new(
            409,
            "invalid_state",
            "This pairing session cannot take a hello now.",
        ));
    }
    let parsed: HelloBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    let hello = b64_decode(&parsed.hello)?;
    if hello.is_empty() || hello.len() > 4096 {
        return Err(bad_request());
    }
    record.hello = Some(hello);
    store.update_pairing(record).map_err(|_| internal())?;
    Ok(Response::json(
        200,
        serde_json::json!({ "status": "hello-stored" }),
    ))
}

fn pairing_hello_get<S: Store>(
    store: &mut S,
    cfg: &ServerConfig,
    vault_id: VaultId,
    pairing_id: PairingId,
    now_ms: i64,
) -> ApiResult<Response> {
    load_vault(store, vault_id, now_ms)?;
    // Lookup first, then the session's own poll budget (verification N1,
    // same rule as join-status): never a vault budget, never before lookup.
    let record = live_pairing(store, vault_id, pairing_id, now_ms)?;
    if !store.pairing_poll_allow(
        &vault_id,
        &pairing_id,
        now_ms,
        cfg.limits.pairing_polls_per_min,
    ) {
        return Ok(rate_limited(retry_after_secs(now_ms)));
    }
    // Reading does not consume (review M3): the hello stays until a PAKE
    // message arrives or the session expires, so a lost response retries.
    match &record.hello {
        Some(hello) => Ok(Response::json(
            200,
            serde_json::json!({ "status": "ready", "hello": b64_encode(hello) }),
        )),
        None => Ok(Response::json(
            200,
            serde_json::json!({ "status": "waiting" }),
        )),
    }
}

fn pairing_approve<S: Store>(
    store: &mut S,
    req: &Request,
    vault_id: VaultId,
    pairing_id: PairingId,
    auth: &Authed,
    now_ms: i64,
) -> ApiResult<Response> {
    let mut record = live_pairing(store, vault_id, pairing_id, now_ms)?;
    if !matches!(record.state, PairingState::Joined | PairingState::Approved) {
        return Err(ApiError::new(
            409,
            "invalid_state",
            "This pairing session cannot be approved now.",
        ));
    }
    let parsed: ApproveBody = serde_json::from_slice(&req.body).map_err(|_| bad_request())?;
    // A wrap of an older key would let the joiner in with a key that no
    // longer writes.
    if parsed.epoch != store.epoch(&vault_id) {
        return Err(stale_epoch());
    }
    let wrap = b64_decode(&parsed.sealed_wrap)?;
    let ctx = PairContext {
        vault_id,
        pairing_id,
    };
    let pending = verify_wrap_signature(&auth.record.ed_pub, ctx, &wrap).map_err(|e| match e {
        delu_crypt::Error::TooShort
        | delu_crypt::Error::LengthOutOfRange
        | delu_crypt::Error::UnknownVersion(_) => bad_request(),
        _ => ApiError::new(403, "bad_signature", "The wrap signature did not verify."),
    })?;
    // In Approved state only the identical pending device may re-approve
    // (verification N3): a wrap for a different joiner must not replace
    // the stored wrap and strand the first joiner.
    if record.state == PairingState::Approved {
        let stored_wrap = record.wrap_sealed.clone().ok_or_else(internal)?;
        // Verify under the embedded approver key, not the caller's: a second
        // enrolled device re-approving must compare pending records, not
        // fail signature verification against its own key (verification N5).
        let mut embedded_approver = [0u8; 32];
        embedded_approver.copy_from_slice(stored_wrap.get(1..33).ok_or_else(internal)?);
        let stored =
            verify_wrap_signature(&embedded_approver, ctx, &stored_wrap).map_err(|_| internal())?;
        if stored != pending {
            return Err(ApiError::new(
                409,
                "invalid_state",
                "This pairing session was already approved for a different device.",
            ));
        }
    }
    let device = DeviceRecord {
        fingerprint: device_fingerprint(&pending.ed_public),
        ed_pub: pending.ed_public,
        x25519_pub: pending.x25519_public,
        scope: "admin".into(),
        added_ms: now_ms,
    };
    let fingerprint = device_fingerprint_text(&pending.ed_public);
    place_for(store, vault_id, &device.fingerprint)?;
    match store.add_device(&vault_id, device.clone()) {
        Ok(()) => {}
        Err(StoreError::DeviceExists) => {
            // Idempotent re-approval of the identical record (M3): a retried
            // approve after a lost response succeeds instead of trapping the
            // joiner at 409 with its wrap still uncollected.
            let existing = store
                .device(&vault_id, &device.fingerprint)
                .ok_or_else(internal)?;
            if existing.ed_pub != device.ed_pub || existing.x25519_pub != device.x25519_pub {
                return Err(ApiError::new(
                    409,
                    "device_exists",
                    "That device is already enrolled.",
                ));
            }
        }
        Err(error) => return Err(enrol_error(error)),
    }
    // Keep the first approver's wrap bytes: the joiner pinned that
    // approver's fingerprint from the QR, so a re-approval by another
    // enrolled device must not swap the wrap it collects (N5).
    if record.state != PairingState::Approved {
        record.wrap_sealed = Some(wrap);
    }
    record.state = PairingState::Approved;
    record.expires_at_ms = now_ms.saturating_add(APPROVED_TTL_MS);
    store.update_pairing(record).map_err(|_| internal())?;
    Ok(Response::json(
        200,
        serde_json::json!({ "status": "approved", "fingerprint": fingerprint }),
    ))
}
