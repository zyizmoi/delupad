//! What the sharer sends the server, and its limits. The server holds sealed bytes only.

use delu_crypt::{
    Error as CryptError, b64_encode, canonical_request, device_fingerprint_text, nonce_text,
    sign_request, signing_public_bytes,
};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};

/// The most one link may hold: its manifest, record and pieces.
pub const LINK_BYTES: usize = 20 * 1024 * 1024;
/// The most one locked piece may be.
pub const PIECE_BYTES: usize = 2 * 1024 * 1024;
/// The most the locked manifest may be.
pub const MANIFEST_BYTES: usize = PIECE_BYTES;
/// The most the sharer's locked record of a link may be.
pub const RECORD_BYTES: usize = 64 * 1024;

/// `PUT /v1/shares/<link>`: makes a link, or swaps it to a new version in one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    /// The version this one replaces; 0 makes the link. An older copy cannot replace a newer one.
    pub replaces: u64,
    /// When the link ends, Unix milliseconds; none lasts until stopped.
    pub expires_at: Option<i64>,
    /// The locked manifest, base64url.
    pub manifest: String,
    /// The sharer's own note of the link, locked with a key the server never has, base64url.
    pub record: String,
    /// Every piece the manifest names. The server asks for those it lacks.
    pub pieces: Vec<String>,
}

/// The headers that sign one change with the sharing key, in the form Delu Sync signs requests.
/// `origin` is the server as it knows itself, `path` the request path.
///
/// # Errors
/// If a field cannot appear in a signed request, such as a malformed origin.
pub fn signed_headers(
    key: &SigningKey,
    method: &str,
    origin: &str,
    path: &str,
    body: &[u8],
    now_ms: i64,
    nonce: &[u8; 16],
) -> Result<[(&'static str, String); 4], CryptError> {
    let device = device_fingerprint_text(&signing_public_bytes(key));
    let canonical = canonical_request(method, origin, path, body, now_ms, nonce, &device)?;
    Ok([
        ("x-delu-device", device),
        ("x-delu-timestamp", now_ms.to_string()),
        ("x-delu-nonce", nonce_text(nonce)),
        (
            "x-delu-signature",
            b64_encode(&sign_request(key, &canonical)),
        ),
    ])
}
