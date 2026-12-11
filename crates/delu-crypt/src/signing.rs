//! Signed requests (§7.5): the canonical string every authenticated call
//! signs, binding the server origin, the full path with query string and the
//! body hash, so a request cannot be replayed to another server or path.
//!
//! ```text
//! delu-sync-v1\n<METHOD>\n<server-origin>\n<path including query string>
//! \n<hex SHA-256(body)>\n<timestamp>\n<nonce>\n<fingerprint>
//! ```
//!
//! No trailing newline. The origin is normalised here: scheme and host are
//! lowercased, trailing slashes trimmed, and a default port (443 for
//! `https`, 80 for `http`) dropped, so `HTTPS://Sync.Example:443/` and
//! `https://sync.example` sign identically. The method must be uppercase
//! ASCII, the fingerprint exactly 22 base64url characters, and no field may
//! contain bytes below `0x20` or `0x7f` — a newline in any field would
//! shift the canonical boundaries. The path is the raw request target
//! (path plus query, never percent-decoded), because that is what both
//! sides put on the wire. The timestamp is Unix milliseconds in decimal;
//! the nonce is 16 random bytes in base64url without padding; the
//! fingerprint is [`device_fingerprint_text`](crate::device_fingerprint_text).
//!
//! A timestamp more than 5 minutes from server time is the server's
//! `clock_skew` answer (§7.5) — a protocol-level decision in the server
//! slice, not a signing concern here.

use base64::Engine as _;
use ed25519_dalek::SigningKey;

use crate::error::Error;
use crate::hash::sha256;
use crate::hash::to_hex;
use crate::keys::{sign_bytes, verify_bytes};

/// The nonce header value for 16 random bytes: base64url without padding.
#[must_use]
pub fn nonce_text(nonce: &[u8; 16]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(nonce)
}

/// Parses a nonce header value back to 16 bytes.
///
/// # Errors
/// [`Error::IdLength`] or [`Error::IdCharacter`] for malformed text.
pub fn parse_nonce_text(text: &str) -> Result<[u8; 16], Error> {
    if text.len() != 22 {
        return Err(Error::IdLength);
    }
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| Error::IdCharacter)?;
    let mut out = [0u8; 16];
    if decoded.len() != 16 {
        return Err(Error::IdLength);
    }
    out.copy_from_slice(&decoded);
    Ok(out)
}

fn check_field(text: &str) -> Result<(), Error> {
    if text.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(Error::InvalidCanonicalField);
    }
    Ok(())
}

fn normalize_origin(origin: &str) -> Result<String, Error> {
    check_field(origin)?;
    let trimmed = origin.trim_end_matches('/');
    let (scheme, rest) = trimmed
        .split_once("://")
        .ok_or(Error::InvalidCanonicalField)?;
    if scheme.is_empty()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return Err(Error::InvalidCanonicalField);
    }
    if rest.contains('/') {
        return Err(Error::InvalidCanonicalField);
    }
    let (host, port) = parse_host_port(rest)?;
    if host.is_empty() {
        return Err(Error::InvalidCanonicalField);
    }
    let scheme = scheme.to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    let is_default_port = matches!(
        (scheme.as_str(), port),
        ("https", Some(443)) | ("http", Some(80))
    );
    match port {
        Some(port) if !is_default_port => Ok(format!("{scheme}://{host}:{port}")),
        _ => Ok(format!("{scheme}://{host}")),
    }
}

fn parse_host_port(rest: &str) -> Result<(&str, Option<u32>), Error> {
    fn parse_port(text: &str) -> Result<u32, Error> {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::InvalidCanonicalField);
        }
        let port: u32 = text.parse().map_err(|_| Error::InvalidCanonicalField)?;
        if port > 65535 {
            return Err(Error::InvalidCanonicalField);
        }
        Ok(port)
    }
    if let Some(stripped) = rest.strip_prefix('[') {
        let end = stripped.find(']').ok_or(Error::InvalidCanonicalField)?;
        let host = &rest[..end + 2];
        let tail = &rest[end + 2..];
        if tail.is_empty() {
            return Ok((host, None));
        }
        let port = tail.strip_prefix(':').ok_or(Error::InvalidCanonicalField)?;
        return Ok((host, Some(parse_port(port)?)));
    }
    match rest.rsplit_once(':') {
        Some((host, port)) => Ok((host, Some(parse_port(port)?))),
        None => Ok((rest, None)),
    }
}

/// The canonical signing string for one request (§7.5).
///
/// # Errors
/// [`Error::InvalidCanonicalField`] when a field cannot appear in a
/// canonical string (see the module docs).
pub fn canonical_request(
    method: &str,
    server_origin: &str,
    path_including_query: &str,
    body: &[u8],
    timestamp_ms: i64,
    nonce: &[u8; 16],
    fingerprint: &str,
) -> Result<String, Error> {
    check_field(method)?;
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase() || b == b'-') {
        return Err(Error::InvalidCanonicalField);
    }
    check_field(path_including_query)?;
    check_field(fingerprint)?;
    if fingerprint.len() != 22
        || !fingerprint
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Error::InvalidCanonicalField);
    }
    let origin = normalize_origin(server_origin)?;
    let body_hash = to_hex(&sha256(&[body]));
    Ok(format!(
        "delu-sync-v1\n{method}\n{origin}\n{path_including_query}\n{body_hash}\n{timestamp_ms}\n{}\n{fingerprint}",
        nonce_text(nonce)
    ))
}

/// Signs a canonical request string with a device signing key.
///
/// ```
/// use delu_crypt::{canonical_request, device_fingerprint_text, generate_signing_key, signing_public_bytes, sign_request, verify_request};
/// use delu_ports::SequenceRandomSource;
///
/// let mut rng = SequenceRandomSource::repeated(4);
/// let key = generate_signing_key(&mut rng)?;
/// let public = signing_public_bytes(&key);
/// let nonce = [9u8; 16];
/// let canonical = canonical_request(
///     "PUT", "https://sync.example", "/v1/vaults/v/blobs/b?x=1", b"body",
///     1_700_000_000_000, &nonce, &device_fingerprint_text(&public),
/// )?;
/// let signature = sign_request(&key, &canonical);
/// assert_eq!(verify_request(&public, &canonical, &signature), Ok(()));
/// # Ok::<(), delu_crypt::Error>(())
/// ```
#[must_use]
pub fn sign_request(key: &SigningKey, canonical: &str) -> [u8; 64] {
    sign_bytes(key, canonical.as_bytes())
}

/// Verifies a request signature against the signer's public key and the
/// canonical string recomputed from the received request.
///
/// # Errors
/// [`Error::BadPublicKey`] or [`Error::BadSignature`] — any field of the
/// canonical string differs (origin, path, query, body, timestamp, nonce,
/// fingerprint) or the signature is forged.
pub fn verify_request(
    public: &[u8; 32],
    canonical: &str,
    signature: &[u8; 64],
) -> Result<(), Error> {
    verify_bytes(public, canonical.as_bytes(), signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{device_fingerprint_text, generate_signing_key, signing_public_bytes};
    use delu_ports::SequenceRandomSource;

    fn fixture() -> (SigningKey, [u8; 32], String) {
        let mut rng = SequenceRandomSource::repeated(4);
        let key = generate_signing_key(&mut rng).expect("key");
        let public = signing_public_bytes(&key);
        (key, public, device_fingerprint_text(&public))
    }

    #[test]
    fn canonical_string_is_exact() {
        let nonce = [9u8; 16];
        let text = canonical_request(
            "PUT",
            "https://sync.example/",
            "/v1/vaults/v/blobs/b?x=1",
            b"body",
            1_700_000_000_000,
            &nonce,
            "AAAAAAAAAAAAAAAAAAAAAA",
        )
        .expect("canonical");
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines.len(), 8);
        assert_eq!(lines[0], "delu-sync-v1");
        assert_eq!(lines[1], "PUT");
        assert_eq!(lines[2], "https://sync.example"); // trailing slash trimmed
        assert_eq!(lines[3], "/v1/vaults/v/blobs/b?x=1");
        assert_eq!(lines[4].len(), 64);
        assert_eq!(lines[5], "1700000000000");
        assert_eq!(lines[6], nonce_text(&nonce));
        assert_eq!(lines[7], "AAAAAAAAAAAAAAAAAAAAAA");
        assert!(!text.ends_with('\n'));
    }

    #[test]
    fn canonical_validation_and_origin_normalisation() {
        let nonce = [9u8; 16];
        let fp = "AAAAAAAAAAAAAAAAAAAAAA";
        let err = Error::InvalidCanonicalField;
        // A newline in any joined field would shift the boundaries.
        assert_eq!(
            canonical_request("GET", "https://sync.example", "/x\n/y", b"", 0, &nonce, fp),
            Err(err.clone())
        );
        assert_eq!(
            canonical_request(
                "GET\nPOST",
                "https://sync.example",
                "/x",
                b"",
                0,
                &nonce,
                fp
            ),
            Err(err.clone())
        );
        // Lowercase method and malformed fingerprints are refused.
        assert_eq!(
            canonical_request("get", "https://sync.example", "/x", b"", 0, &nonce, fp),
            Err(err.clone())
        );
        assert_eq!(
            canonical_request("GET", "https://sync.example", "/x", b"", 0, &nonce, "short"),
            Err(err.clone())
        );
        // An origin with a path is not an origin.
        assert_eq!(
            canonical_request("GET", "https://sync.example/api", "/x", b"", 0, &nonce, fp),
            Err(err.clone())
        );
        // Scheme/host case and the default port normalise away.
        let fancy = canonical_request("GET", "HTTPS://Sync.Example:443/", "/x", b"", 0, &nonce, fp)
            .expect("canonical");
        let plain = canonical_request("GET", "https://sync.example", "/x", b"", 0, &nonce, fp)
            .expect("canonical");
        assert_eq!(fancy, plain);
        // A non-default port is kept.
        let ported =
            canonical_request("GET", "https://sync.example:8443", "/x", b"", 0, &nonce, fp)
                .expect("canonical");
        assert!(ported.contains("\nhttps://sync.example:8443\n"));
        let _ = err;
    }

    #[test]
    fn every_field_is_bound() {
        let (key, public, fingerprint) = fixture();
        let nonce = [9u8; 16];
        let make =
            |method: &str,
             origin: &str,
             path: &str,
             body: &[u8],
             ts: i64,
             n: &[u8; 16],
             fp: &str| { canonical_request(method, origin, path, body, ts, n, fp) };
        let canonical = make(
            "GET",
            "https://sync.example",
            "/v1/vaults/v/changes?since=0",
            b"",
            1000,
            &nonce,
            &fingerprint,
        )
        .expect("canonical");
        let signature = sign_request(&key, &canonical);
        assert_eq!(verify_request(&public, &canonical, &signature), Ok(()));
        for changed in [
            make(
                "POST",
                "https://sync.example",
                "/v1/vaults/v/changes?since=0",
                b"",
                1000,
                &nonce,
                &fingerprint,
            ),
            make(
                "GET",
                "https://evil.example",
                "/v1/vaults/v/changes?since=0",
                b"",
                1000,
                &nonce,
                &fingerprint,
            ),
            make(
                "GET",
                "https://sync.example",
                "/v1/vaults/v/changes?since=9",
                b"",
                1000,
                &nonce,
                &fingerprint,
            ),
            make(
                "GET",
                "https://sync.example",
                "/v1/vaults/v/changes?since=0",
                b"x",
                1000,
                &nonce,
                &fingerprint,
            ),
            make(
                "GET",
                "https://sync.example",
                "/v1/vaults/v/changes?since=0",
                b"",
                1001,
                &nonce,
                &fingerprint,
            ),
            make(
                "GET",
                "https://sync.example",
                "/v1/vaults/v/changes?since=0",
                b"",
                1000,
                &[8u8; 16],
                &fingerprint,
            ),
            make(
                "GET",
                "https://sync.example",
                "/v1/vaults/v/changes?since=0",
                b"",
                1000,
                &nonce,
                "BBBBBBBBBBBBBBBBBBBBBB",
            ),
        ] {
            assert_eq!(
                verify_request(&public, &changed.expect("canonical"), &signature),
                Err(Error::BadSignature)
            );
        }
        assert_eq!(parse_nonce_text(&nonce_text(&nonce)), Ok(nonce));
        assert_eq!(parse_nonce_text("short"), Err(Error::IdLength));
    }
}
