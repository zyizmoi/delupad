//! Shared adapter rules (slice-5 requirements, deploy doc §10): the
//! request-body cap, the per-source throttle classes for unauthenticated
//! routes, and the `challenge_secret` parsing both adapters share. The core
//! counts only authenticated buckets and per-pairing polls; everything a
//! caller reaches without a valid device signature is throttled here,
//! before any per-vault object or store is touched.

/// Adapter body cap in bytes: a 16 MiB sealed manifest envelope plus slack
/// for the JSON control bodies. The core enforces the tighter per-route
/// caps (2 MiB data blobs, 16 MiB manifests) inside [`crate::handle`]; this
/// cap exists so an adapter never buffers an unbounded body first.
pub const ADAPTER_BODY_CAP: usize = 17 * 1024 * 1024;

/// Per-source throttle classes for routes reachable without a valid device
/// signature. Limits are fixed windows per minute, keyed by source IP at
/// the adapter (axum: in-memory windows; Worker: the Rate Limiting binding,
/// per-location approximate by design — see the worker adapter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceClass {
    /// Slot fetch, recovery challenge issue/verify: 60/min/source.
    SlotChallenge,
    /// Pairing join/hello/join-status/ack: 120/min/source.
    Pairing,
}

impl SourceClass {
    /// Requests allowed per 60-second window.
    #[must_use]
    pub const fn limit(self) -> u32 {
        match self {
            SourceClass::SlotChallenge => 60,
            SourceClass::Pairing => 120,
        }
    }

    /// Stable namespace tag for the window key.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            SourceClass::SlotChallenge => "slot-challenge",
            SourceClass::Pairing => "pairing",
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
        ["devices", "recovery"] if method == "POST" => Some(SourceClass::SlotChallenge),
        ["pairings", _, "join"] | ["pairings", _, "join-status", "ack"] if method == "POST" => {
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
            unauth_class("POST", &format!("/v1/vaults/{v}/pairings/p1/join")),
            Some(SourceClass::Pairing)
        );
        assert_eq!(
            unauth_class("GET", &format!("/v1/vaults/{v}/pairings/p1/hello")),
            Some(SourceClass::Pairing)
        );
        assert_eq!(
            unauth_class(
                "POST",
                &format!("/v1/vaults/{v}/pairings/p1/join-status/ack")
            ),
            Some(SourceClass::Pairing)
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
    fn challenge_secret_parsing_refuses_bad_values() {
        let ok = "11".repeat(32);
        assert_eq!(parse_challenge_secret(&ok).unwrap(), [0x11u8; 32]);
        assert!(parse_challenge_secret(&"00".repeat(32)).is_err());
        assert!(parse_challenge_secret("abcd").is_err());
        assert!(parse_challenge_secret(&"zz".repeat(32)).is_err());
        assert!(parse_challenge_secret(&"11".repeat(33)).is_err());
        assert!(parse_challenge_secret("").is_err());
    }
}
