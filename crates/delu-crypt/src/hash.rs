//! SHA-256 content hashes (§7.4 manifest entries) and the HKDF/HMAC plumbing
//! every format in this crate shares.

use core::fmt;
use core::str::FromStr;

use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::ids::BlobId;

type HmacSha256 = Hmac<Sha256>;

/// The SHA-256 of a file's full plaintext, as carried in a manifest entry (§7.4).
///
/// The hash lives inside the encrypted manifest, so it leaks nothing to the
/// server; clients compare hashes before any content merge.
///
/// ```
/// use delu_crypt::content_hash;
/// assert_eq!(
///     content_hash(b"abc").to_string(),
///     "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    /// The hash from its 32 raw bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The hash's 32 raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> [u8; 32] {
        self.0
    }

    /// Lowercase hex (64 characters), the form manifest entries carry.
    #[must_use]
    pub fn to_hex(&self) -> String {
        to_hex(&self.0)
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&to_hex(&self.0))
    }
}

impl FromStr for ContentHash {
    type Err = Error;

    /// Parses 64 hex characters (either case). Wrong length or a non-hex character
    /// is [`Error::IdLength`] or [`Error::IdCharacter`] respectively.
    fn from_str(text: &str) -> Result<Self, Error> {
        if text.len() != 64 {
            return Err(Error::IdLength);
        }
        let bytes = text.as_bytes();
        let mut out = [0u8; 32];
        for (i, pair) in bytes.chunks(2).enumerate() {
            let hi = hex_value(pair.first().copied().ok_or(Error::IdCharacter)?)?;
            let lo = hex_value(pair.get(1).copied().ok_or(Error::IdCharacter)?)?;
            if let Some(slot) = out.get_mut(i) {
                *slot = (hi << 4) | lo;
            }
        }
        Ok(Self(out))
    }
}

/// The content hash of `data` (§7.4).
#[must_use]
pub fn content_hash(data: &[u8]) -> ContentHash {
    ContentHash(sha256(&[data]))
}

/// The id of a share piece: the first 16 bytes of HMAC-SHA256 of its content under the link's
/// reading key. The same content keeps the same id, so an unchanged picture is not sent again,
/// and a server without the key cannot tell which picture it holds.
///
/// ```
/// let id = delu_crypt::share_piece_id(&[7u8; 32], b"picture")?;
/// assert_eq!(id, delu_crypt::share_piece_id(&[7u8; 32], b"picture")?);
/// assert_ne!(id, delu_crypt::share_piece_id(&[8u8; 32], b"picture")?);
/// # Ok::<(), delu_crypt::Error>(())
/// ```
///
/// # Errors
/// [`Error::Kdf`] if the keyed hash cannot be set up.
pub fn share_piece_id(key: &[u8; 32], data: &[u8]) -> Result<BlobId, Error> {
    let digest = hmac32(key, &[b"delu-share-piece-v1\0", data])?;
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest[..16]);
    Ok(BlobId::from_bytes(id))
}

/// Lowercase hex encoding, two characters per byte.
///
/// ```
/// assert_eq!(delu_crypt::hex_encode(&[0x00, 0xab, 0xff]), "00abff");
/// ```
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    to_hex(bytes)
}

/// Decodes hex (either case, an even number of characters).
///
/// ```
/// assert_eq!(delu_crypt::hex_decode("00ABff"), Ok(vec![0x00, 0xab, 0xff]));
/// assert!(delu_crypt::hex_decode("abc").is_err());
/// ```
///
/// # Errors
/// [`Error::IdLength`] for an odd length, [`Error::IdCharacter`] for a
/// character that is not a hex digit.
pub fn hex_decode(text: &str) -> Result<Vec<u8>, Error> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err(Error::IdLength);
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    pairs
        .iter()
        .map(|&[hi, lo]| Ok((hex_value(hi)? << 4) | hex_value(lo)?))
        .collect()
}

/// URL-safe base64 without padding: the one wire encoding of the sync
/// protocol, shared by client, server and tests so the alphabet and
/// padding can never drift between copies (B10 X03-05).
///
/// ```
/// assert_eq!(delu_crypt::b64_encode(&[0xfb, 0xff]), "-_8");
/// assert_eq!(delu_crypt::b64_decode("-_8"), Ok(vec![0xfb, 0xff]));
/// assert!(delu_crypt::b64_decode("+/8=").is_err());
/// ```
#[must_use]
pub fn b64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Decodes [`b64_encode`] output.
///
/// # Errors
/// [`Error::BadEncoding`] for any malformed input.
pub fn b64_decode(text: &str) -> Result<Vec<u8>, Error> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| Error::BadEncoding)
}

/// Lowercase hex SHA-256 of `bytes` (64 characters).
///
/// ```
/// assert_eq!(
///     delu_crypt::sha256_hex(b"abc"),
///     "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
/// );
/// ```
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    to_hex(&sha256(&[bytes]))
}

/// Lowercase hex encoding.
pub(crate) fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        if let Some(&hi) = HEX.get(usize::from(b >> 4)) {
            out.push(hi as char);
        }
        if let Some(&lo) = HEX.get(usize::from(b & 0x0f)) {
            out.push(lo as char);
        }
    }
    out
}

fn hex_value(b: u8) -> Result<u8, Error> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(Error::IdCharacter),
    }
}

/// SHA-256 over concatenated parts.
pub(crate) fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// HKDF-SHA256 with no salt (a zero salt, per RFC 5869) deriving 32 bytes.
pub(crate) fn hkdf32(ikm: &[u8], info: &[u8]) -> Result<[u8; 32], Error> {
    let hk = Hkdf::<Sha256>::new(None, ikm);
    let mut out = [0u8; 32];
    hk.expand(info, &mut out).map_err(|_| Error::Kdf)?;
    Ok(out)
}

/// HMAC-SHA256 over concatenated parts. HMAC accepts a key of any length,
/// so the error branch is unreachable in practice; it is propagated rather
/// than ever failing open with a dummy tag.
pub(crate) fn hmac32(key: &[u8], parts: &[&[u8]]) -> Result<[u8; 32], Error> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| Error::Kdf)?;
    for part in parts {
        mac.update(part);
    }
    let tag = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&tag);
    Ok(out)
}

/// Constant-time equality for MACs and tags.
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Builds an `XChaCha20` nonce from exactly 24 bytes (callers slice-check first).
pub(crate) fn x_nonce(bytes: &[u8]) -> Result<chacha20poly1305::XNonce, Error> {
    chacha20poly1305::XNonce::try_from(bytes).map_err(|_| Error::TooShort)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors() {
        assert_eq!(
            content_hash(b"").to_string(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            content_hash(b"abc").to_string(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let h = content_hash(b"synced");
        assert_eq!(h.to_string().parse::<ContentHash>(), Ok(h));
        assert_eq!(h.to_string().to_uppercase().parse::<ContentHash>(), Ok(h));
        assert_eq!("abc".parse::<ContentHash>(), Err(Error::IdLength));
        assert_eq!(
            "zz7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                .parse::<ContentHash>(),
            Err(Error::IdCharacter)
        );
    }

    #[test]
    fn hex_roundtrips_and_refuses_bad_input() {
        let all: Vec<u8> = (0u8..=255).collect();
        assert_eq!(hex_decode(&hex_encode(&all)), Ok(all.clone()));
        assert_eq!(hex_decode(&hex_encode(&all).to_uppercase()), Ok(all));
        assert_eq!(hex_decode(""), Ok(Vec::new()));
        assert_eq!(hex_decode("a"), Err(Error::IdLength));
        assert_eq!(hex_decode("zz"), Err(Error::IdCharacter));
        assert_eq!(hex_decode("é"), Err(Error::IdCharacter));
        assert_eq!(sha256_hex(b""), content_hash(b"").to_hex());
    }

    #[test]
    fn hkdf_rfc5869_case1() {
        // RFC 5869 test case 1 (SHA-256): IKM 0x0b x22, salt 000102...0c,
        // info f0f1f2...f9, L=42. Ours has no salt and 32-byte output, so check
        // the expand against the RFC's PRK-less equivalent by hand instead:
        // derive with no salt and compare to a second, independent HKDF run
        // through the extract step with a zero salt.
        let ikm = [0x0bu8; 22];
        let zero_salt = [0u8; 32];
        let prk = hmac32(&zero_salt, &[&ikm]).expect("hmac");
        let mut expect = [0u8; 32];
        let mut block_input = Vec::from(&b"info"[..]);
        block_input.push(1);
        let first = hmac32(&prk, &[&block_input]).expect("hmac");
        expect.copy_from_slice(&first);
        assert_eq!(hkdf32(&ikm, b"info"), Ok(expect));
    }
}
