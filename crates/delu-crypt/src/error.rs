//! The error type for `delu-crypt`. No message ever contains key material.

use delu_ports::PortError;

/// Why a `delu-crypt` call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The bytes ended before the format did (a truncated envelope, slot or message).
    #[error("input is too short")]
    TooShort,
    /// A format version this build does not know. Keep the bytes; stop pushing (§7.3).
    #[error("unknown format version {0}")]
    UnknownVersion(u8),
    /// An envelope kind outside the registry. Keep the bytes; stop pushing (§7.3).
    #[error("unknown envelope kind {0}")]
    UnknownKind(u8),
    /// An envelope whose kind byte is not the kind the caller expected:
    /// the header is unauthenticated, so this is decided before any key
    /// work and never falls through to another kind or domain (§7.3, I1).
    #[error("kind mismatch: expected {expected}, found {found}")]
    KindMismatch {
        /// The expected kind byte.
        expected: u8,
        /// The kind byte in the header.
        found: u8,
    },
    /// AEAD or MAC authentication failed: wrong key, wrong ids, or tampered bytes.
    /// These cases are deliberately indistinguishable.
    #[error("authentication failed")]
    Authentication,
    /// A request-signing field that cannot appear in a canonical string
    /// (control bytes, a non-uppercase method, a malformed fingerprint, or
    /// an origin that is not `scheme://host[:port]`) — see M1 in the review.
    #[error("invalid canonical request field")]
    InvalidCanonicalField,
    /// The padding after the content is not the zero padding the format requires,
    /// or the padded length is not the minimal bucket for the content length.
    #[error("bad padding")]
    BadPadding,
    /// A stored length does not fit the bytes that hold it.
    #[error("length out of range")]
    LengthOutOfRange,
    /// A public key that is not a valid point for its curve.
    #[error("bad public key")]
    BadPublicKey,
    /// An Ed25519 signature that does not verify, or a fingerprint that does not
    /// match the public key it was shown with.
    #[error("signature or fingerprint mismatch")]
    BadSignature,
    /// A nonce drawn twice under one key in this process. The second seal is refused;
    /// a fresh `RandomSource` draw is the caller's next step, never a retry with the
    /// same nonce (§7.3, seal-once).
    #[error("nonce reuse refused")]
    NonceReuseRefused,
    /// The platform entropy source failed.
    #[error(transparent)]
    Random(#[from] PortError),
    /// A derivation asked for more output than HKDF-SHA256 can produce. Internal
    /// lengths are fixed, so only a programming error reaches this.
    #[error("key derivation failed")]
    Kdf,
    /// An X25519 shared secret of all zeroes (a low-order public key).
    #[error("bad shared secret")]
    BadSharedSecret,
    /// Recovery slot parameters outside the accepted range (§7.2): the slot was
    /// refused before any expensive KDF ran.
    #[error("recovery slot parameters out of range")]
    SlotParamsOutOfRange,
    /// A recovery slot larger than the format allows.
    #[error("recovery slot too large")]
    SlotTooLarge,
    /// A recovery key string of the wrong length.
    #[error("recovery key has the wrong length")]
    RecoveryKeyLength,
    /// A recovery key string with a character outside the alphabet.
    #[error("recovery key has a bad character")]
    RecoveryKeyCharacter,
    /// A recovery key whose checksum group does not match its bytes.
    #[error("recovery key checksum mismatch")]
    RecoveryKeyChecksum,
    /// A recovery key whose last character carries bits the format requires to be zero.
    #[error("recovery key is not in canonical form")]
    RecoveryKeyNonCanonical,
    /// An id string of the wrong length.
    #[error("id has the wrong length")]
    IdLength,
    /// An id string with a character outside the alphabet.
    #[error("id has a bad character")]
    IdCharacter,
    /// An id string whose value does not fit in 128 bits.
    #[error("id out of range")]
    IdOutOfRange,
    /// A key record with no wrap for this device: it was not in the list of
    /// the device that made the new key.
    #[error("no key for this device")]
    NotWrapped,
    /// A pairing payload field that does not parse (a bad or oversized device name).
    #[error("bad pairing payload")]
    BadPairingPayload,
    /// A PAKE message of the wrong shape or from the wrong side.
    #[error("bad pairing message")]
    BadPakeMessage,
    /// No chain link for the epoch asked for.
    #[error("no key chain link for epoch {epoch}")]
    MissingChainLink {
        /// The epoch whose link is missing.
        epoch: u16,
    },
    /// Two chain links for one epoch: the chain is ambiguous and refused.
    #[error("duplicate key chain link for epoch {epoch}")]
    DuplicateChainLink {
        /// The epoch with two links.
        epoch: u16,
    },
    /// A base64url wire string that does not decode.
    #[error("bad base64url encoding")]
    BadEncoding,
}
