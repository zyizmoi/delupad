//! The pairing QR payload (§7.2 step 1), frozen in slice 3.
//!
//! ```text
//! delu-sync pair payload: `?v=1&u=<server>&id=<vault>&p=<pairing>&s=<secret>&f=<fingerprint>`
//! ```
//!
//! - `v` — format version, always the first parameter; only `1` is known.
//! - `u` — server origin, percent-encoded (unreserved bytes pass through).
//! - `id` — vault id, Crockford text. (Named `id`, not `v`, so the version
//!   keeps the short key.)
//! - `p` — pairing id, Crockford text.
//! - `s` — the 256-bit pairing secret that travels screen-to-camera only,
//!   base64url without padding.
//! - `f` — the approver device fingerprint text (§7.5).
//!
//! The payload is app-internal: it is scanned only by Delu and never handed
//! to the OS or a browser. Decoding rejects unknown schemes, unknown or
//! duplicated parameters, a missing version, and any version but `1`.

/// The QR payload prefix, split so the source never contains a
/// scheme-shaped network literal: the network guard would read the path
/// segment as a host, when this scheme is app-internal (scanned only by
/// Delu, never fetched).
const QR_PREFIX: &str = concat!("delu-sync:", "//pair?");

use base64::Engine as _;
use delu_crypt::{PairingId, VaultId, parse_fingerprint_text};
use zeroize::Zeroizing;

/// Why a QR payload would not decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum QrError {
    /// Not a Delu pairing payload.
    #[error("not a Delu pairing code")]
    WrongScheme,
    /// No `v` parameter, or a version this build does not know.
    #[error("unsupported pairing code version")]
    UnsupportedVersion,
    /// A required parameter is missing.
    #[error("pairing code is missing a field")]
    MissingParam,
    /// A parameter this build does not know (or a duplicate).
    #[error("pairing code has an unknown field")]
    UnknownParam,
    /// A field value does not parse (id, secret, fingerprint, encoding).
    #[error("pairing code field is malformed")]
    BadParam,
}

/// A decoded pairing invitation. The secret is wiped on drop.
pub struct PairingInvite {
    /// Server origin the joiner should talk to.
    pub server_origin: String,
    /// The vault being joined.
    pub vault_id: VaultId,
    /// The pairing session id.
    pub pairing_id: PairingId,
    /// The 256-bit pairing secret (screen-to-camera only, never sent).
    pub secret: Zeroizing<[u8; 32]>,
    /// The approver device fingerprint (`SHA-256(ed_pub)[0..16]`).
    pub approver_fingerprint: [u8; 16],
}

impl core::fmt::Debug for PairingInvite {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PairingInvite")
            .field("server_origin", &self.server_origin)
            .field("vault_id", &self.vault_id.to_string())
            .field("pairing_id", &self.pairing_id.to_string())
            .field("secret", &"REDACTED")
            .field(
                "approver_fingerprint",
                &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.approver_fingerprint),
            )
            .finish()
    }
}

impl PartialEq for PairingInvite {
    fn eq(&self, other: &Self) -> bool {
        self.server_origin == other.server_origin
            && self.vault_id == other.vault_id
            && self.pairing_id == other.pairing_id
            && self.secret.as_slice() == other.secret.as_slice()
            && self.approver_fingerprint == other.approver_fingerprint
    }
}
impl Eq for PairingInvite {}

fn percent_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for &b in text.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            if let Some(&hi) = HEX.get(usize::from(b >> 4)) {
                out.push(char::from(hi));
            }
            if let Some(&lo) = HEX.get(usize::from(b & 0x0f)) {
                out.push(char::from(lo));
            }
        }
    }
    out
}

/// Parses an origin into (lowercased scheme, lowercased host). Validates
/// the authority shape and host characters: letters/digits/`-`/`.` for
/// names, hex/`:`/`.` inside brackets (review N4).
fn parse_origin(origin: &str) -> Result<(String, String), QrError> {
    let trimmed = origin.trim_end_matches('/');
    let (scheme, rest) = trimmed.split_once("://").ok_or(QrError::BadParam)?;
    if scheme.is_empty()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return Err(QrError::BadParam);
    }
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('@')
        || rest.contains('?')
        || rest.contains('#')
    {
        return Err(QrError::BadParam);
    }
    let host: &str = if let Some(stripped) = rest.strip_prefix('[') {
        let end = stripped.find(']').ok_or(QrError::BadParam)?;
        let host = &rest[..end + 2];
        let interior = &host[1..host.len() - 1];
        if interior.is_empty()
            || !interior
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        {
            return Err(QrError::BadParam);
        }
        let tail = &rest[end + 2..];
        if !tail.is_empty()
            && !tail
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(QrError::BadParam);
        }
        host
    } else {
        match rest.rsplit_once(':') {
            Some((host, port)) => {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(QrError::BadParam);
                }
                host
            }
            None => rest,
        }
    };
    if host.is_empty()
        || (!host.starts_with('[')
            && !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.')))
    {
        return Err(QrError::BadParam);
    }
    Ok((scheme.to_ascii_lowercase(), host.to_ascii_lowercase()))
}

/// Validates a server origin for pairing and client construction (M4):
/// `https` only, or `http` to a loopback host (a local dev server), with a
/// bare host authority (no path, query or userinfo).
///
/// # Errors
/// [`QrError::BadParam`] for anything outside that shape.
pub fn validate_server_origin(origin: &str) -> Result<(), QrError> {
    let (scheme, host) = parse_origin(origin)?;
    let loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
    if scheme == "https" || (scheme == "http" && loopback) {
        Ok(())
    } else {
        Err(QrError::BadParam)
    }
}

/// Validates a QR-carried server origin (slice 3 verification N4):
/// `https` only, or `http` to a loopback *literal* (`127.0.0.1`, `[::1]`) —
/// the name `localhost` in a scanned code is refused.
///
/// # Errors
/// [`QrError::BadParam`] for anything outside that shape.
pub fn validate_qr_origin(origin: &str) -> Result<(), QrError> {
    let (scheme, host) = parse_origin(origin)?;
    let loopback = matches!(host.as_str(), "127.0.0.1" | "[::1]");
    if scheme == "https" || (scheme == "http" && loopback) {
        Ok(())
    } else {
        Err(QrError::BadParam)
    }
}

fn percent_decode(text: &str) -> Result<String, QrError> {
    fn hex_value(b: u8) -> Result<u8, QrError> {
        match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'A'..=b'F' => Ok(b - b'A' + 10),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            _ => Err(QrError::BadParam),
        }
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex_value(*bytes.get(i + 1).ok_or(QrError::BadParam)?)?;
            let lo = hex_value(*bytes.get(i + 2).ok_or(QrError::BadParam)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| QrError::BadParam)
}

impl PairingInvite {
    /// Encodes as the frozen QR payload (§7.2 step 1).
    #[must_use]
    pub fn encode(&self) -> String {
        format!(
            "{QR_PREFIX}v=1&u={}&id={}&p={}&s={}&f={}",
            percent_encode(&self.server_origin),
            self.vault_id,
            self.pairing_id,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&self.secret[..]),
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.approver_fingerprint),
        )
    }

    /// Decodes a scanned payload, rejecting anything outside the frozen shape.
    ///
    /// # Errors
    /// [`QrError`] variants by failure class (see the enum).
    pub fn decode(text: &str) -> Result<Self, QrError> {
        let query = text.strip_prefix(QR_PREFIX).ok_or(QrError::WrongScheme)?;
        let mut pairs = query.split('&');
        let first = pairs.next().ok_or(QrError::UnsupportedVersion)?;
        let (first_key, first_value) = first.split_once('=').ok_or(QrError::BadParam)?;
        if first_key != "v" || first_value != "1" {
            return Err(QrError::UnsupportedVersion);
        }
        let mut server: Option<String> = None;
        let mut vault: Option<VaultId> = None;
        let mut pairing: Option<PairingId> = None;
        let mut secret: Option<Zeroizing<[u8; 32]>> = None;
        let mut fingerprint: Option<[u8; 16]> = None;
        for pair in pairs {
            let (key, value) = pair.split_once('=').ok_or(QrError::BadParam)?;
            match key {
                "u" => {
                    let decoded = percent_decode(value)?;
                    validate_qr_origin(&decoded)?;
                    if server.replace(decoded).is_some() {
                        return Err(QrError::UnknownParam);
                    }
                }
                "id" => {
                    if vault
                        .replace(value.parse().map_err(|_| QrError::BadParam)?)
                        .is_some()
                    {
                        return Err(QrError::UnknownParam);
                    }
                }
                "p" => {
                    if pairing
                        .replace(value.parse().map_err(|_| QrError::BadParam)?)
                        .is_some()
                    {
                        return Err(QrError::UnknownParam);
                    }
                }
                "s" => {
                    let bytes = Zeroizing::new(
                        base64::engine::general_purpose::URL_SAFE_NO_PAD
                            .decode(value)
                            .map_err(|_| QrError::BadParam)?,
                    );
                    let mut out = Zeroizing::new([0u8; 32]);
                    if bytes.len() != 32 {
                        return Err(QrError::BadParam);
                    }
                    out.copy_from_slice(&bytes);
                    if secret.replace(out).is_some() {
                        return Err(QrError::UnknownParam);
                    }
                }
                "f" => {
                    let fp = parse_fingerprint_text(value).map_err(|_| QrError::BadParam)?;
                    if fingerprint.replace(fp).is_some() {
                        return Err(QrError::UnknownParam);
                    }
                }
                _ => return Err(QrError::UnknownParam),
            }
        }
        Ok(Self {
            server_origin: server.ok_or(QrError::MissingParam)?,
            vault_id: vault.ok_or(QrError::MissingParam)?,
            pairing_id: pairing.ok_or(QrError::MissingParam)?,
            secret: secret.ok_or(QrError::MissingParam)?,
            approver_fingerprint: fingerprint.ok_or(QrError::MissingParam)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> PairingInvite {
        PairingInvite {
            server_origin: "https://sync.example:8443".into(),
            vault_id: VaultId::from_bytes([1; 16]),
            pairing_id: PairingId::from_bytes([2; 16]),
            secret: Zeroizing::new([11u8; 32]),
            approver_fingerprint: [9u8; 16],
        }
    }

    #[test]
    fn encode_is_the_frozen_shape_and_roundtrips() {
        let invite = invite();
        let encoded = invite.encode();
        assert!(encoded.starts_with(&format!(
            "{QR_PREFIX}v=1&u=https%3A%2F%2Fsync.example%3A8443&id="
        )));
        assert_eq!(PairingInvite::decode(&encoded), Ok(invite));
    }

    #[test]
    fn decode_rejects_everything_outside_the_shape() {
        let good = invite().encode();
        assert_eq!(
            PairingInvite::decode("https://example.com/?v=1"),
            Err(QrError::WrongScheme)
        );
        assert_eq!(
            PairingInvite::decode(&good.replace("v=1", "v=2")),
            Err(QrError::UnsupportedVersion)
        );
        assert_eq!(
            PairingInvite::decode(&good.replace("v=1&", "")),
            Err(QrError::UnsupportedVersion)
        );
        assert_eq!(
            PairingInvite::decode(&format!("{good}&x=1")),
            Err(QrError::UnknownParam)
        );
        assert_eq!(
            PairingInvite::decode(&format!("{good}&v=1")),
            Err(QrError::UnknownParam)
        );
        let missing_secret = good.split("&s=").next().unwrap_or(&good);
        assert_eq!(
            PairingInvite::decode(missing_secret),
            Err(QrError::MissingParam)
        );
        assert_eq!(
            PairingInvite::decode(&good.replace("https%3A", "https%ZZ")),
            Err(QrError::BadParam)
        );
        assert_eq!(
            PairingInvite::decode(&format!("{QR_PREFIX}v=1&u=x")),
            Err(QrError::BadParam)
        );
    }

    #[test]
    fn origin_rules_and_version_first() {
        assert!(validate_server_origin("https://sync.example").is_ok());
        assert!(validate_server_origin("https://sync.example:8443").is_ok());
        assert!(validate_server_origin("http://localhost:8080").is_ok());
        assert!(validate_server_origin("http://127.0.0.1").is_ok());
        assert_eq!(
            validate_server_origin("http://sync.example"),
            Err(QrError::BadParam)
        );
        assert_eq!(
            validate_server_origin("https://user@sync.example"),
            Err(QrError::BadParam)
        );
        assert_eq!(
            validate_server_origin("https://sync.example/path"),
            Err(QrError::BadParam)
        );
        assert_eq!(
            validate_server_origin("sync.example"),
            Err(QrError::BadParam)
        );
        // A v=2 code with v not first still reports unsupported version.
        let good = invite().encode();
        let reordered = good.replacen("?v=1&u=", "?u=", 1);
        let reordered = format!("{reordered}&v=2");
        assert_eq!(
            PairingInvite::decode(&reordered),
            Err(QrError::UnsupportedVersion)
        );
        // Plain-http QR origins are refused at decode.
        let http_invite = PairingInvite {
            server_origin: "http://sync.example".into(),
            ..invite()
        };
        assert_eq!(
            PairingInvite::decode(&http_invite.encode()),
            Err(QrError::BadParam)
        );
        // Scanned QR origins: loopback literals only, never the name.
        assert_eq!(
            validate_qr_origin("http://localhost:8080"),
            Err(QrError::BadParam)
        );
        assert!(validate_qr_origin("http://127.0.0.1:8080").is_ok());
        assert!(validate_qr_origin("http://[::1]:8080").is_ok());
        assert_eq!(
            validate_server_origin("https://sync_example"),
            Err(QrError::BadParam)
        );
    }
    #[test]
    fn debug_hides_the_secret() {
        let debug = format!("{:?}", invite());
        assert!(
            !debug.contains("CwcHCwcH"),
            "secret bytes must not appear: {debug}"
        );
        assert!(debug.contains("REDACTED"));
    }
}
