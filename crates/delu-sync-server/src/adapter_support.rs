//! Shared adapter rules (slice-5 requirements): the
//! request-body cap, the per-source throttle classes for unauthenticated
//! routes, and the `challenge_secret` parsing both adapters share. The core
//! counts only authenticated buckets and per-pairing polls; everything a
//! caller reaches without a valid device signature is throttled here,
//! before any per-vault object or store is touched.

use hmac::{Hmac, Mac as _};
use sha2::Sha256;

/// Adapter body cap in bytes: a 16 MiB sealed manifest envelope plus slack
/// for the JSON control bodies. The core enforces the tighter per-route
/// caps (2 MiB data blobs, 16 MiB manifests) inside [`crate::handle`]; this
/// cap exists so an adapter never buffers an unbounded body first.
pub const ADAPTER_BODY_CAP: usize = 17 * 1024 * 1024;

/// Body cap for every route except blob PUT: control bodies (creation,
/// enrol, pairing, recovery) are a few hundred bytes to a few KiB of
/// JSON, so 64 KiB is generous headroom that still stops an adapter
/// buffering a manifest-sized body on a route that never carries one.
pub const SMALL_BODY_CAP: usize = 64 * 1024;

/// Bad signatures tolerated per source per minute before that
/// source's signed calls are refused at the adapter/object, before
/// the handler verifies anything (slice-5 verify V1). Counted per
/// source, never per vault: one holder of a vault id cannot lock the
/// vault out for its owner.
pub const BAD_SIG_PER_SOURCE_PER_MIN: u32 = 60;
/// The body cap for `POST …/epochs`: a key record for the most devices one
/// vault is expected to hold, in base64.
pub const EPOCH_BODY_CAP: usize = 256 * 1024;

/// The body cap for one route: `PUT …/blobs/{id}` may carry an envelope (up to
/// [`ADAPTER_BODY_CAP`]) and `POST …/epochs` a key record (up to
/// [`EPOCH_BODY_CAP`]); everything else is small.
#[must_use]
pub fn body_cap_for(method: &str, path: &str) -> usize {
    let segments: Vec<&str> = segments_of(path);
    if method == "PUT" && segments.len() == 6 && segments[4] == "blobs" {
        return ADAPTER_BODY_CAP;
    }
    if method == "POST" && segments.len() == 5 && segments[4] == "epochs" {
        return EPOCH_BODY_CAP;
    }
    SMALL_BODY_CAP
}

/// Path segments without the query string (`["", "v1", ...]`).
#[must_use]
pub fn segments_of(path: &str) -> Vec<&str> {
    path.split('?').next().unwrap_or(path).split('/').collect()
}

/// The vault id segment of an in-vault path, if the path has one.
#[must_use]
pub fn vault_segment(path: &str) -> Option<&str> {
    let segments = segments_of(path);
    if segments.len() >= 4 && segments[1] == "v1" && segments[2] == "vaults" {
        Some(segments[3])
    } else {
        None
    }
}

/// Parses a vault id segment and requires the canonical text form:
/// differently-cased spellings parse to the same id but must never name
/// a second store/object (slice-5 review I5).
#[must_use]
pub fn canonical_vault_id(text: &str) -> Option<delu_crypt::VaultId> {
    let parsed: delu_crypt::VaultId = text.parse().ok()?;
    if text == parsed.to_string() {
        Some(parsed)
    } else {
        None
    }
}

/// Whether a response body is the protocol's `bad_signature` refusal.
#[must_use]
pub fn is_bad_signature(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|value| value["error"]["code"].as_str() == Some("bad_signature"))
}

/// Whether this (method, path) is the vault-creation route.
#[must_use]
pub fn is_creation(method: &str, path: &str) -> bool {
    method == "POST" && segments_of(path).as_slice() == ["", "v1", "vaults"]
}

/// Whether this (method, path) asks if vault creation would be let in. No
/// signature: there is no device yet. Adapters throttle it as they do
/// creation.
#[must_use]
pub fn is_creation_check(method: &str, path: &str) -> bool {
    method == "GET" && segments_of(path).as_slice() == ["", "v1", "creation"]
}

/// Whether this route requires a device (or creator) signature in the
/// core — the mirror of the handler's signed route table. Adapters
/// shape-check these before any store/object is touched.
#[must_use]
pub fn signed_route(method: &str, path: &str) -> bool {
    if is_creation(method, path) {
        return true;
    }
    let segments = segments_of(path);
    if segments.len() < 4 || segments[1] != "v1" || segments[2] != "vaults" {
        return false;
    }
    let rest = &segments[4..];
    match rest {
        ["devices" | "epochs"] => method == "GET" || method == "POST",
        ["cancel-delete" | "pairings" | "blobs:get" | "unneeded"]
        | ["pairings", _, "approve" | "end"]
        | ["pairings", _, "join-status", "ack"] => method == "POST",
        ["pairings", _] | ["changes"] => method == "GET",
        [] => method == "DELETE",
        ["blobs", _] => method == "PUT" || method == "GET",
        _ => false,
    }
}
/// Whether this route exists in the v1 table at all (signed or
/// unauthenticated). The Worker entry answers unroutable paths itself.
#[must_use]
pub fn known_route(method: &str, path: &str) -> bool {
    signed_route(method, path) || unauth_class(method, path).is_some()
}

/// First value of a header, case-insensitively (adapter header lists).
#[must_use]
pub fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Shape check (not verification) for the four signature headers a
/// signed route carries: fingerprint, timestamp, nonce and signature
/// must all be present and well-formed. Anything else is refused at
/// the adapter with `401` before a store/object is touched; a
/// well-formed but invalid signature is the core's (and the per-vault
/// auth-failure budget's) business.
#[must_use]
pub fn signature_shape_ok(headers: &[(String, String)]) -> bool {
    use base64::Engine as _;
    let Some(fingerprint) = header_value(headers, "X-Delu-Device") else {
        return false;
    };
    if delu_crypt::parse_fingerprint_text(fingerprint).is_err() {
        return false;
    }
    let Some(timestamp) = header_value(headers, "X-Delu-Timestamp") else {
        return false;
    };
    if timestamp.trim().parse::<i64>().is_err() {
        return false;
    }
    let Some(nonce) = header_value(headers, "X-Delu-Nonce") else {
        return false;
    };
    if delu_crypt::parse_nonce_text(nonce).is_err() {
        return false;
    }
    let Some(signature) = header_value(headers, "X-Delu-Signature") else {
        return false;
    };
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(signature)
        .is_ok_and(|bytes| bytes.len() == 64)
}

/// Throttle key for a source address: IPv6 sources aggregate by /64
/// (one home connection normally holds a whole /64), IPv4 key by
/// address, anything unparseable keys by its raw text.
#[must_use]
pub fn source_key(source: &str) -> String {
    match source.trim().parse::<std::net::IpAddr>() {
        // to_canonical folds IPv4-mapped IPv6 (::ffff:a.b.c.d, as seen
        // on dual-stack sockets) back to IPv4, so mapped clients get
        // their own buckets instead of the shared "::" /64 (m1).
        Ok(ip) => match ip.to_canonical() {
            std::net::IpAddr::V6(addr) => {
                let masked = u128::from(addr) & (u128::MAX << 64);
                std::net::Ipv6Addr::from(masked).to_string()
            }
            std::net::IpAddr::V4(addr) => addr.to_string(),
        },
        Err(_) => source.trim().to_owned(),
    }
}

/// Per-source throttle classes for routes reachable without a valid device
/// signature. Limits are fixed windows per minute, keyed by source IP at
/// the adapter (axum: in-memory windows; Worker: the Rate Limiting binding,
/// per-location approximate by design — see the worker adapter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceClass {
    /// Slot fetch, recovery challenge issue/verify: 60/min/source.
    SlotChallenge,
    /// Pairing join/hello/join-status: 120/min/source.
    Pairing,
    /// Shape-failing calls on signed routes and creation attempts:
    /// 120/min/source. (Well-formed signed traffic is bounded by the
    /// core's authenticated buckets and the per-vault auth-failure
    /// budget, not here — legitimate first syncs burst well past this.)
    Signed,
}

impl SourceClass {
    /// Requests allowed per 60-second window.
    #[must_use]
    pub const fn limit(self) -> u32 {
        match self {
            SourceClass::SlotChallenge => 60,
            SourceClass::Pairing | SourceClass::Signed => 120,
        }
    }

    /// Stable namespace tag for the window key.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            SourceClass::SlotChallenge => "slot-challenge",
            SourceClass::Pairing => "pairing",
            SourceClass::Signed => "signed",
        }
    }
}
/// Classifies a request for the per-source throttle, or `None` when the
/// route requires a device signature (the core's own buckets apply there).
/// `path` may carry a query string; it is ignored.
#[must_use]
pub fn unauth_class(method: &str, path: &str) -> Option<SourceClass> {
    let path = path.split('?').next().unwrap_or(path);
    let segments: Vec<&str> = path.split('/').collect();
    // ["", "v1", "vaults", "{id}", ...rest]
    if segments.len() < 5 || segments[1] != "v1" || segments[2] != "vaults" {
        return None;
    }
    let rest = &segments[4..];
    match rest {
        ["slot" | "recovery-challenge"] if method == "GET" => Some(SourceClass::SlotChallenge),
        ["devices", "recovery"] | ["recovery-delete" | "recovery-cancel"] if method == "POST" => {
            Some(SourceClass::SlotChallenge)
        }
        // The join-status ack is signed by the joining device (C02-04
        // review), so it is a signed route below, not a Pairing-class one.
        ["pairings", _, "join"] | ["pairings", _, "join", "end"] if method == "POST" => {
            Some(SourceClass::Pairing)
        }
        ["pairings", _, "join-status"] if method == "GET" => Some(SourceClass::Pairing),
        ["pairings", _, "hello"] if method == "POST" || method == "GET" => {
            Some(SourceClass::Pairing)
        }
        _ => None,
    }
}

/// Parses the operator-supplied challenge secret: exactly 64 lowercase-or-
/// uppercase hex characters decoding to 32 non-zero bytes. Missing, short,
/// malformed or all-zero values are refused — adapters never generate one
/// at boot (a per-instance secret would break stateless recovery
/// challenges across instances) and never log the value.
///
/// # Errors
/// Returns `Err` with a static reason (never echoing the value) when the
/// input is not exactly 64 hex characters or decodes to all zero bytes.
pub fn parse_challenge_secret(hex_value: &str) -> Result<[u8; 32], String> {
    let trimmed = hex_value.trim();
    if trimmed.len() != 64 {
        return Err("challenge secret must be 64 hex characters".into());
    }
    let mut out = [0u8; 32];
    for (i, pair) in trimmed.as_bytes().chunks(2).enumerate() {
        let hi = char::from(pair[0])
            .to_digit(16)
            .ok_or("non-hex character")?;
        let lo = char::from(pair[1])
            .to_digit(16)
            .ok_or("non-hex character")?;
        out[i] = u8::try_from((hi << 4) | lo).unwrap_or_default();
    }
    if out == [0u8; 32] {
        return Err("challenge secret must not be all zero".into());
    }
    Ok(out)
}

/// The shortest secret the Worker takes: 128 random bits in hex.
const SETUP_SECRET_MIN_CHARS: usize = 32;
/// The fewest different characters it holds. Random hex of that length has
/// more; a filler like `0000…` or `121212…` has fewer.
const SETUP_SECRET_MIN_DISTINCT: usize = 8;

/// The Worker has one secret, the setup password. This is the key it signs
/// recovery challenges with: HMAC-SHA256 of a fixed label under that secret.
/// `None` for a secret the Worker will not serve with.
///
/// It takes only what a generator makes: 0-9 and a-f, as `openssl rand -hex 32`
/// prints. Anyone with a vault id can test guesses at a phrase a person thought
/// up, away from the server, against a recovery challenge, and a phrase is not
/// written in those letters.
#[must_use]
pub fn challenge_secret_from_setup(setup: &str) -> Option<[u8; 32]> {
    let distinct: std::collections::BTreeSet<char> = setup.chars().collect();
    if setup.len() < SETUP_SECRET_MIN_CHARS
        || distinct.len() < SETUP_SECRET_MIN_DISTINCT
        || !setup.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(setup.as_bytes()).ok()?;
    mac.update(b"delu-sync-challenge-key-v1");
    Some(mac.finalize().into_bytes().into())
}

/// Why Cloudflare's storage would not serve a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageRefusal {
    /// The database is at its size limit. It still reads and deletes.
    Full,
    /// The free plan's allowance for the day is used up.
    DailyLimit,
}

impl StorageRefusal {
    /// Read from the text of the error Cloudflare raised; `None` for any
    /// other failure.
    #[must_use]
    pub fn of(error: &str) -> Option<Self> {
        if error.contains("SQLITE_FULL") || error.contains("database or disk is full") {
            Some(Self::Full)
        } else if error.contains("free tier") {
            Some(Self::DailyLimit)
        } else {
            None
        }
    }

    /// The protocol's answer. A full database answers as the self-host
    /// server's full disk does; the day's allowance comes back at midnight
    /// UTC.
    #[must_use]
    pub fn response(self, now_ms: i64) -> crate::Response {
        let (status, code, message) = match self {
            Self::Full => (507, "storage_full", "The server has no room left."),
            Self::DailyLimit => (
                429,
                "daily_limit",
                "Cloudflare's free limit for today is used up.",
            ),
        };
        let response = crate::Response::json(
            status,
            serde_json::json!({ "error": { "code": code, "message": message } }),
        );
        match self {
            Self::Full => response,
            Self::DailyLimit => {
                const DAY_MS: i64 = 86_400_000;
                let secs = (DAY_MS - now_ms.rem_euclid(DAY_MS) + 999) / 1000;
                response.with_header("Retry-After", secs.to_string())
            }
        }
    }
}

/// Origins the adapters answer CORS for by default (slice 6): the local web
/// dev ports on both loopback names, for pages served from a developer's
/// machine. They are the ports of `just web` (8791) and `just web-demo`
/// (8792), and the range 8840–8860 for any other local page (`PORT=8840`).
/// Loopback only, plain http. Operators add their own origins through `cors_origins` (the
/// axum binary's `DELU_SYNC_CORS_ORIGINS`, the Worker's same-named var),
/// appended to these defaults. CORS is not the authorisation boundary — every data
/// call still needs a device signature — so this list only decides
/// which browsers may run the protocol code at all.
#[must_use]
pub fn default_cors_origins() -> &'static [String] {
    static ORIGINS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let mut origins = Vec::with_capacity(46);
        for port in [8791, 8792].into_iter().chain(8840..=8860_u16) {
            origins.push(format!("http://localhost:{port}"));
            origins.push(format!("http://127.0.0.1:{port}"));
        }
        origins
    });
    &ORIGINS
}

/// Parses an operator's comma-separated CORS origins (trimmed, empties
/// dropped, no other validation: an origin that never matches a browser
/// `Origin` simply never answers).
#[must_use]
pub fn parse_cors_origins(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// The origin to echo in `Access-Control-Allow-Origin`, when `origin`
/// is on the allowlist. Exact match only: no wildcards, no suffix rules.
#[must_use]
pub fn cors_allowed_origin<'a>(origin: Option<&'a str>, allowlist: &[String]) -> Option<&'a str> {
    let origin = origin?;
    allowlist
        .iter()
        .find(|allowed| allowed.as_str() == origin)
        .map(|_| origin)
}

/// The CORS response headers both adapters send for an allowed origin:
/// the protocol's methods and `X-Delu-*` headers only, `Retry-After`
/// exposed for the client's backoff, and no credentials (signed
/// requests carry their own authority; cookies are never used).
pub const CORS_ALLOW_METHODS: &str = "GET, POST, PUT, PATCH, DELETE";
/// Request headers the protocol sends (see `cors_allowed_origin`).
pub const CORS_ALLOW_HEADERS: &str = "X-Delu-Device, X-Delu-Timestamp, X-Delu-Nonce, X-Delu-Signature, X-Delu-Creation-Secret, Content-Type";
/// Response headers the protocol reads across origins.
pub const CORS_EXPOSE_HEADERS: &str = "Retry-After, X-Delu-Sync-Version";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unauth_routes_classify_and_signed_routes_do_not() {
        let v = "11111111-1111-4111-8111-111111111111";
        assert_eq!(
            unauth_class("GET", &format!("/v1/vaults/{v}/slot")),
            Some(SourceClass::SlotChallenge)
        );
        assert_eq!(
            unauth_class("GET", &format!("/v1/vaults/{v}/recovery-challenge?x=1")),
            Some(SourceClass::SlotChallenge)
        );
        assert_eq!(
            unauth_class("POST", &format!("/v1/vaults/{v}/devices/recovery")),
            Some(SourceClass::SlotChallenge)
        );
        assert_eq!(
            unauth_class("POST", &format!("/v1/vaults/{v}/recovery-delete")),
            Some(SourceClass::SlotChallenge)
        );
        assert_eq!(
            unauth_class("POST", &format!("/v1/vaults/{v}/recovery-cancel")),
            Some(SourceClass::SlotChallenge)
        );
        assert_eq!(
            unauth_class("POST", &format!("/v1/vaults/{v}/pairings/p1/join")),
            Some(SourceClass::Pairing)
        );
        assert_eq!(
            unauth_class("GET", &format!("/v1/vaults/{v}/pairings/p1/hello")),
            Some(SourceClass::Pairing)
        );
        assert_eq!(
            unauth_class("POST", &format!("/v1/vaults/{v}/pairings/p1/join/end")),
            Some(SourceClass::Pairing)
        );
        // The ack is signed by the joining device now (C02-04 review):
        // no unauthenticated class, the core's signed buckets apply.
        assert_eq!(
            unauth_class(
                "POST",
                &format!("/v1/vaults/{v}/pairings/p1/join-status/ack")
            ),
            None
        );
        // Signed routes stay with the core buckets.
        assert_eq!(
            unauth_class("GET", &format!("/v1/vaults/{v}/changes")),
            None
        );
        assert_eq!(
            unauth_class("POST", &format!("/v1/vaults/{v}/pairings")),
            None
        );
        assert_eq!(unauth_class("POST", "/v1/vaults"), None);
        assert_eq!(unauth_class("GET", "/nope"), None);
    }

    #[test]
    fn a_weak_setup_secret_is_refused() {
        for weak in [
            "",
            "hunter2",
            "slice5-test-secret",
            "abcdefghij0123456789x",
            // Long enough, and made up by a person.
            "mydelusyncserverpassword",
            "correct horse battery staple, 42 times",
            "Tr0ub4dor&3Tr0ub4dor&3Tr0ub4dor&3",
            // Hex, and too short for 128 bits.
            "0123456789abcdef0123456789abcde",
            &"a".repeat(64),
            &"0".repeat(32),
            &"12".repeat(20),
        ] {
            assert_eq!(challenge_secret_from_setup(weak), None, "{weak:?}");
        }
    }

    #[test]
    fn the_challenge_key_follows_the_setup_secret() {
        // `openssl rand -hex 32`, and 128 bits in capitals.
        let made = "9f2c4e1ab07d5836c1e9f4a2d08b7365a4c10e9d3f6b8257d1a0c4e8b9f23716";
        let first = challenge_secret_from_setup(made).expect("strong");
        assert_eq!(challenge_secret_from_setup(made), Some(first));
        let other =
            challenge_secret_from_setup("9F2C4E1AB07D5836C1E9F4A2D08B7365").expect("strong");
        assert_ne!(first, other);
        assert_ne!(first, [0u8; 32]);
    }

    #[test]
    fn cloudflare_errors_become_refusals() {
        for full in [
            "Error: database or disk is full: SQLITE_FULL",
            "database or disk is full",
        ] {
            assert_eq!(
                StorageRefusal::of(full),
                Some(StorageRefusal::Full),
                "{full}"
            );
        }
        for spent in [
            "Error: Exceeded allowed rows written in Durable Objects free tier.",
            "Exceeded allowed rows read in Durable Objects free tier.",
            "Exceeded allowed duration in Durable Objects free tier.",
        ] {
            assert_eq!(
                StorageRefusal::of(spent),
                Some(StorageRefusal::DailyLimit),
                "{spent}"
            );
        }
        for other in [
            "",
            "Network connection lost.",
            "UNIQUE constraint failed: blobs.blob_id",
        ] {
            assert_eq!(StorageRefusal::of(other), None, "{other}");
        }
    }

    #[test]
    fn a_full_database_and_a_spent_day_say_which_they_are() {
        let full = StorageRefusal::Full.response(0);
        assert_eq!(full.status, 507);
        assert!(String::from_utf8_lossy(&full.body).contains("\"storage_full\""));
        let retry = |now_ms| {
            let spent = StorageRefusal::DailyLimit.response(now_ms);
            assert_eq!(spent.status, 429);
            assert!(String::from_utf8_lossy(&spent.body).contains("\"daily_limit\""));
            header_value(&spent.headers, "Retry-After").map(str::to_owned)
        };
        assert_eq!(retry(3 * 86_400_000).as_deref(), Some("86400"));
        assert_eq!(retry(4 * 86_400_000 - 1).as_deref(), Some("1"));
        assert_eq!(retry(3 * 86_400_000 + 3_600_000).as_deref(), Some("82800"));
    }

    #[test]
    fn challenge_secret_parsing_refuses_bad_values() {
        let ok = "11".repeat(32);
        assert_eq!(parse_challenge_secret(&ok).unwrap(), [0x11u8; 32]);
        assert!(parse_challenge_secret(&"00".repeat(32)).is_err());
        assert!(parse_challenge_secret("abcd").is_err());
        assert!(parse_challenge_secret(&"zz".repeat(32)).is_err());
        assert!(parse_challenge_secret(&"11".repeat(33)).is_err());
        assert!(parse_challenge_secret("").is_err());
    }

    #[test]
    fn route_caps_shape_and_segment_helpers() {
        use base64::Engine as _;
        let v = "11111111-1111-4111-8111-111111111111";
        let blob_put = format!("/v1/vaults/{v}/blobs/AAAAAAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(body_cap_for("PUT", &blob_put), ADAPTER_BODY_CAP);
        assert_eq!(
            body_cap_for("GET", &format!("/v1/vaults/{v}/changes?since=0")),
            SMALL_BODY_CAP
        );
        assert_eq!(body_cap_for("POST", "/v1/vaults"), SMALL_BODY_CAP);
        assert_eq!(body_cap_for("POST", "/v1/vaults/v/epochs"), EPOCH_BODY_CAP);
        for (method, suffix) in [
            ("GET", "changes"),
            ("PUT", "blobs/x"),
            ("GET", "blobs/x"),
            ("POST", "cancel-delete"),
            ("GET", "devices"),
            ("POST", "devices"),
            ("GET", "epochs"),
            ("POST", "epochs"),
            ("POST", "unneeded"),
            ("POST", "pairings"),
            ("GET", "pairings/p"),
            ("POST", "pairings/p/approve"),
            ("POST", "pairings/p/end"),
            ("POST", "pairings/p/join-status/ack"),
        ] {
            assert!(
                signed_route(method, &format!("/v1/vaults/{v}/{suffix}")),
                "{method} {suffix} must be signed"
            );
            assert!(known_route(method, &format!("/v1/vaults/{v}/{suffix}")));
        }
        assert!(signed_route("DELETE", &format!("/v1/vaults/{v}")));
        assert!(signed_route("POST", "/v1/vaults"));
        assert!(!signed_route("GET", &format!("/v1/vaults/{v}/slot")));
        assert!(known_route("GET", &format!("/v1/vaults/{v}/slot")));
        assert!(!known_route("GET", &format!("/v1/vaults/{v}/nope")));
        assert!(!known_route("PATCH", &format!("/v1/vaults/{v}/changes")));
        let canonical = delu_crypt::VaultId::from_bytes([1; 16]).to_string();
        assert_eq!(
            canonical_vault_id(&canonical),
            Some(delu_crypt::VaultId::from_bytes([1; 16]))
        );
        assert_eq!(canonical_vault_id(&canonical.to_lowercase()), None);
        assert_eq!(canonical_vault_id("nope"), None);
        assert_eq!(vault_segment(&format!("/v1/vaults/{v}/slot")), Some(v));
        assert_eq!(vault_segment("/v1/vaults"), None);
        let headers: Vec<(String, String)> = vec![
            (
                "X-Delu-Device".into(),
                delu_crypt::device_fingerprint_text(&[3u8; 32]),
            ),
            ("X-Delu-Timestamp".into(), "1700000000000".into()),
            ("X-Delu-Nonce".into(), delu_crypt::nonce_text(&[4u8; 16])),
            (
                "X-Delu-Signature".into(),
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0u8; 64]),
            ),
        ];
        assert!(signature_shape_ok(&headers));
        assert!(!signature_shape_ok(&headers[..3]));
        let mut bad = headers.clone();
        bad[3].1 = "short".into();
        assert!(!signature_shape_ok(&bad));
        let mut bad = headers;
        bad[1].1 = "soon".into();
        assert!(!signature_shape_ok(&bad));
    }

    #[test]
    fn ipv6_sources_aggregate_by_slash64() {
        assert_eq!(source_key("2001:db8:1:2::1"), "2001:db8:1:2::");
        assert_eq!(source_key("2001:db8:1:2:dead:0:0:1"), "2001:db8:1:2::");
        assert_eq!(source_key("2001:db8:1:3::1"), "2001:db8:1:3::");
        assert_eq!(source_key("192.0.2.7"), "192.0.2.7");
        assert_eq!(source_key("::ffff:192.0.2.7"), "192.0.2.7");
        assert_eq!(source_key("::ffff:198.51.100.9"), "198.51.100.9");
        assert_eq!(source_key("unknown"), "unknown");
    }

    #[test]
    fn cors_allowlist_is_exact_and_defaults_to_the_dev_ports() {
        let defaults = default_cors_origins();
        assert_eq!(defaults.len(), 46);
        // The pages of `just web` and `just web-demo`, on both loopback names.
        for origin in [
            "http://127.0.0.1:8791",
            "http://localhost:8791",
            "http://127.0.0.1:8792",
            "http://localhost:8792",
        ] {
            assert_eq!(cors_allowed_origin(Some(origin), defaults), Some(origin));
        }
        // Ports next to them and outside the range stay closed, and so do other
        // schemes and hosts.
        for origin in [
            "http://127.0.0.1:8790",
            "http://localhost:8793",
            "http://localhost:8839",
            "http://localhost:8080",
            "https://127.0.0.1:8791",
            "http://localhost:8791.evil.example",
            "http://192.168.1.5:8791",
        ] {
            assert_eq!(
                cors_allowed_origin(Some(origin), defaults),
                None,
                "{origin}"
            );
        }
        assert_eq!(
            cors_allowed_origin(Some("http://localhost:8840"), defaults),
            Some("http://localhost:8840")
        );
        assert_eq!(
            cors_allowed_origin(Some("http://127.0.0.1:8860"), defaults),
            Some("http://127.0.0.1:8860")
        );
        assert_eq!(
            cors_allowed_origin(Some("http://localhost:8861"), defaults),
            None
        );
        assert_eq!(
            cors_allowed_origin(Some("https://localhost:8840"), defaults),
            None
        );
        assert_eq!(
            cors_allowed_origin(Some("http://localhost:8840.evil.example"), defaults),
            None
        );
        assert_eq!(cors_allowed_origin(None, defaults), None);
        let custom = parse_cors_origins(" https://delu.example , ,http://localhost:9000 ");
        assert_eq!(custom, ["https://delu.example", "http://localhost:9000"]);
        assert_eq!(
            cors_allowed_origin(Some("https://delu.example"), &custom),
            Some("https://delu.example")
        );
    }
}
