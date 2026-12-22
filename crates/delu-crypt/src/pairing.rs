//! Pairing seals and the signed wrap (§7.2 steps 2–5, QR path; step 6 manual
//! entry reuses these with a PAKE-derived key, see `pake`).
//!
//! The pairing secret (256 bits) travels screen-to-camera in the QR and never
//! through the server. Both devices derive
//! `pair_key = HKDF-SHA256(secret, "delu-sync-pair-v1" || vault_id || pairing_id)`.
//! The joiner seals its keys to the approver under `pair_key`; the approver
//! seals the wrap back under an X25519-derived key, MACs it under `pair_key`
//! and signs the whole thing with its device Ed25519 key, so a hostile server
//! cannot plant its own vault key. The QR also carries the approver's
//! fingerprint: the joiner checks the wrap's approver public key against it
//! before trusting the signature.
//!
//! Frozen layouts (all integers big-endian unless noted):
//!
//! - Join plaintext: `version u8(1) | ed_pub(32) | x25519_pub(32) | eph_pub(32) | name_len u16 | name`.
//!   Sealed form: `nonce(24) | ciphertext`, AAD `label || vault || pairing || 0x01`,
//!   cipher key `HKDF(pair_key, label || 0x01)` — the `pair_key` itself is never a
//!   cipher or MAC key directly (review M3).
//! - Wrap plaintext: `VK(32) | key_epoch u16 | head_manifest_id(16) | recovery_public(32)` (82 bytes).
//!   Wrap key: `HKDF(X25519(a_eph, joiner_eph) || X25519(a_eph, joiner_static), "delu-sync-pair-wrap-v1" || vault || pairing || joiner_eph_pub || joiner_x_pub || approver_eph_pub)`
//!   — both Diffie-Hellman results, so a recorded wrap is useless once the joiner
//!   drops its ephemeral secret (review I2).
//!   Sealed form (379 bytes): `version u8(2) | approver_ed(32) | approver_eph(32) | joiner_ed(32) | joiner_x(32) | joiner_eph(32) | nonce(24) | ciphertext(98) | mac(32) | sig(64)`.
//!   The joiner public keys ride in the signed prefix: MAC and signature cover
//!   exactly who was enrolled. MAC: `HMAC(HKDF(pair_key, wrap_label || 0x02), wrap_label || vault || pairing || prefix)`
//!   where `prefix` is everything before the MAC. Signature: Ed25519 over
//!   `label || vault || pairing || prefix || mac`. AAD for the inner AEAD:
//!   `label || vault || pairing || 0x02`.
//!
//! Manual entry (§7.2 step 6): the approver hello (`version | approver_ed |
//! approver_x25519 | head_manifest_id | pake_msg_b`) carries everything the
//! joiner needs besides the typed code. The join seals under
//! `pair_key(PAKE key)`; both sides derive the transcript key
//! [`manual_pair_key`] from the hello and the join payload, and
//! [`seal_wrap_manual`]/[`open_wrap_manual`] run the wrap under it. In the
//! manual path there is no out-of-band approver fingerprint: authentication
//! rests on the transcript MAC plus the approver signature against the
//! hello's Ed25519 key, and the opened payload's head must equal the hello's.

use core::cmp::Ordering;

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use delu_ports::RandomSource;
use ed25519_dalek::SigningKey;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use crate::error::Error;
use crate::hash::{ct_eq, hkdf32, hmac32, x_nonce};
use crate::ids::{BlobId, PairingId, VaultId};
use crate::keys::{
    VaultKey, device_fingerprint, generate_wrap_secret, sign_bytes, verify_bytes,
    wrap_public_bytes, x25519_shared,
};

/// HKDF info / AAD label for pairing seals (§7.3 registry).
pub const PAIR_LABEL: &[u8] = b"delu-sync-pair-v1";
/// Direction label for the wrap MAC, its HKDF info and AAD (§7.3 registry).
pub const PAIR_WRAP_LABEL: &[u8] = b"delu-sync-pair-wrap-v1";
/// Join payload version.
pub const JOIN_VERSION: u8 = 2;
/// A join message without the device name: version, three keys, the
/// signature and the name's length.
const JOIN_FIXED_LEN: usize = 1 + 32 + 32 + 64 + 32 + 2;
/// Wrap payload version.
pub const WRAP_VERSION: u8 = 2;
/// Longest device name a join message can carry, in bytes.
pub const MAX_DEVICE_NAME_LEN: usize = 128;
const WRAP_PLAINTEXT_LEN: usize = 32 + 2 + 16 + 32;
const WRAP_PREFIX_LEN: usize = 1 + 32 + 32 + 32 + 32 + 32 + 24 + WRAP_PLAINTEXT_LEN + 16;
const WRAP_TRANSPORT_LEN: usize = WRAP_PREFIX_LEN + 32 + 64;
/// Approver-hello version (manual entry, review M4).
pub const HELLO_VERSION: u8 = 1;

/// The pairing session a seal is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairContext {
    /// The vault being joined.
    pub vault_id: VaultId,
    /// The pairing session on the server.
    pub pairing_id: PairingId,
}

impl PairContext {
    fn info(&self) -> Vec<u8> {
        let mut info = Vec::with_capacity(PAIR_LABEL.len() + 32);
        info.extend_from_slice(PAIR_LABEL);
        info.extend_from_slice(&self.vault_id.as_bytes());
        info.extend_from_slice(&self.pairing_id.as_bytes());
        info
    }

    fn aad(&self, direction: u8) -> Vec<u8> {
        let mut out = self.info();
        out.push(direction);
        out
    }
}

/// Draws a fresh 256-bit pairing secret from `rng` (the QR payload secret, §7.2).
///
/// # Errors
/// [`Error::Random`] if the entropy source fails.
pub fn generate_pairing_secret<R: RandomSource>(rng: &mut R) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut secret = Zeroizing::new([0u8; 32]);
    rng.fill(&mut *secret)?;
    Ok(secret)
}

/// `pair_key = HKDF-SHA256(secret, "delu-sync-pair-v1" || vault || pairing)`.
///
/// In the manual-entry path the PAKE session key takes the secret's place
/// here for the join seal (see the module docs).
///
/// ```
/// use delu_crypt::{PairContext, PairingId, VaultId, pair_key};
///
/// let ctx = PairContext {
///     vault_id: VaultId::from_bytes([1; 16]),
///     pairing_id: PairingId::from_bytes([2; 16]),
/// };
/// let key = pair_key(&[11u8; 32], ctx)?;
/// assert_eq!(key.len(), 32);
/// let other = PairContext { pairing_id: PairingId::from_bytes([3; 16]), ..ctx };
/// assert_ne!(pair_key(&[11u8; 32], other)?, key);
/// # Ok::<(), delu_crypt::Error>(())
/// ```
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails (an internal-lengths error).
pub fn pair_key(secret: &[u8; 32], ctx: PairContext) -> Result<Zeroizing<[u8; 32]>, Error> {
    Ok(Zeroizing::new(hkdf32(secret, &ctx.info())?))
}

/// The transcript-bound key for manual entry (§7.2 step 6): HKDF over the
/// early pair key with both devices' public keys, the vault, the pairing id
/// and the head manifest id, in that order.
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails (an internal-lengths error).
// Reason: the arguments are the transcript (§7.2 step 6) in its fixed order;
// each is a distinct key or id, and the function is the format's one definition.
#[allow(clippy::too_many_arguments)]
pub fn manual_pair_key(
    early_pair_key: &[u8; 32],
    ctx: PairContext,
    head_manifest_id: BlobId,
    joiner_ed: &[u8; 32],
    joiner_x25519: &[u8; 32],
    approver_ed: &[u8; 32],
    approver_x25519: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut info = Vec::with_capacity(PAIR_LABEL.len() + 16 * 2 + 32 * 4);
    info.extend_from_slice(PAIR_LABEL);
    info.extend_from_slice(&ctx.vault_id.as_bytes());
    info.extend_from_slice(&ctx.pairing_id.as_bytes());
    info.extend_from_slice(&head_manifest_id.as_bytes());
    info.extend_from_slice(joiner_ed);
    info.extend_from_slice(joiner_x25519);
    info.extend_from_slice(approver_ed);
    info.extend_from_slice(approver_x25519);
    Ok(Zeroizing::new(hkdf32(early_pair_key, &info)?))
}

/// Characters a device name may not hold: controls (C0, DEL, C1), line and
/// paragraph separators, and the zero-width and bidi formatting characters
/// that could make the approval sheet or the roster show a spoofed label.
fn forbidden_in_device_name(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
        )
}

fn validate_device_name(name: &str) -> Result<(), Error> {
    if name.is_empty()
        || name.len() > MAX_DEVICE_NAME_LEN
        || name.chars().any(forbidden_in_device_name)
    {
        return Err(Error::BadPairingPayload);
    }
    Ok(())
}

/// What the joiner sends the approver (§7.2 step 2), plus the name the
/// approval sheet shows (§7.2 step 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinPayload {
    /// The joiner's Ed25519 public key.
    pub ed_public: [u8; 32],
    /// The joiner's X25519 public (wrap) key.
    pub x25519_public: [u8; 32],
    /// The joiner's signature over its wrap key
    /// ([`sign_wrap_key`](crate::sign_wrap_key)), for the device lists.
    pub wrap_signature: [u8; 64],
    /// The joiner's ephemeral X25519 public key.
    pub ephemeral_public: [u8; 32],
    /// The joiner's device name (1–128 bytes; no control, line-separator,
    /// zero-width or bidi formatting characters).
    pub device_name: String,
}

impl JoinPayload {
    fn to_plaintext(&self) -> Result<Vec<u8>, Error> {
        validate_device_name(&self.device_name)?;
        let name_len =
            u16::try_from(self.device_name.len()).map_err(|_| Error::BadPairingPayload)?;
        let mut out = Vec::with_capacity(JOIN_FIXED_LEN + self.device_name.len());
        out.push(JOIN_VERSION);
        out.extend_from_slice(&self.ed_public);
        out.extend_from_slice(&self.x25519_public);
        out.extend_from_slice(&self.wrap_signature);
        out.extend_from_slice(&self.ephemeral_public);
        out.extend_from_slice(&name_len.to_be_bytes());
        out.extend_from_slice(self.device_name.as_bytes());
        Ok(out)
    }

    fn from_plaintext(plaintext: &[u8]) -> Result<Self, Error> {
        if plaintext.len() < JOIN_FIXED_LEN {
            return Err(Error::BadPairingPayload);
        }
        let version = plaintext.first().copied().ok_or(Error::BadPairingPayload)?;
        if version != JOIN_VERSION {
            return Err(Error::UnknownVersion(version));
        }
        let mut ed_public = [0u8; 32];
        ed_public.copy_from_slice(plaintext.get(1..33).ok_or(Error::BadPairingPayload)?);
        let mut x25519_public = [0u8; 32];
        x25519_public.copy_from_slice(plaintext.get(33..65).ok_or(Error::BadPairingPayload)?);
        let mut wrap_signature = [0u8; 64];
        wrap_signature.copy_from_slice(plaintext.get(65..129).ok_or(Error::BadPairingPayload)?);
        let mut ephemeral_public = [0u8; 32];
        ephemeral_public.copy_from_slice(plaintext.get(129..161).ok_or(Error::BadPairingPayload)?);
        let mut len_bytes = [0u8; 2];
        len_bytes.copy_from_slice(
            plaintext
                .get(161..JOIN_FIXED_LEN)
                .ok_or(Error::BadPairingPayload)?,
        );
        let name_len = usize::from(u16::from_be_bytes(len_bytes));
        let name_bytes = plaintext
            .get(JOIN_FIXED_LEN..JOIN_FIXED_LEN + name_len)
            .ok_or(Error::BadPairingPayload)?;
        if plaintext.len() != JOIN_FIXED_LEN + name_len {
            return Err(Error::BadPairingPayload);
        }
        let device_name = core::str::from_utf8(name_bytes)
            .map_err(|_| Error::BadPairingPayload)?
            .to_owned();
        validate_device_name(&device_name)?;
        Ok(Self {
            ed_public,
            x25519_public,
            wrap_signature,
            ephemeral_public,
            device_name,
        })
    }
}

/// The AEAD key for the join seal: `HKDF(pair_key, "delu-sync-pair-v1" || 0x01)`.
/// The `pair_key` itself is never used directly as a cipher or MAC key (M3).
fn join_key(pair_key: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut info = Vec::with_capacity(PAIR_LABEL.len() + 1);
    info.extend_from_slice(PAIR_LABEL);
    info.push(0x01);
    Ok(Zeroizing::new(hkdf32(pair_key, &info)?))
}

/// The HMAC key for the wrap MAC: `HKDF(pair_key, "delu-sync-pair-wrap-v1" || 0x02)`.
fn wrap_mac_key(pair_key: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut info = Vec::with_capacity(PAIR_WRAP_LABEL.len() + 1);
    info.extend_from_slice(PAIR_WRAP_LABEL);
    info.push(0x02);
    Ok(Zeroizing::new(hkdf32(pair_key, &info)?))
}

/// Seals a join message under `pair_key` (§7.2 step 2). The server stores the
/// sealed bytes and cannot read them.
///
/// # Errors
/// [`Error::Random`], [`Error::BadPairingPayload`] for an invalid device name.
pub fn seal_join<R: RandomSource>(
    rng: &mut R,
    pair_key: &[u8; 32],
    ctx: PairContext,
    payload: &JoinPayload,
) -> Result<Vec<u8>, Error> {
    let mut nonce = [0u8; 24];
    rng.fill(&mut nonce)?;
    let key = join_key(pair_key)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let ciphertext = cipher
        .encrypt(
            &x_nonce(&nonce)?,
            Payload {
                msg: &payload.to_plaintext()?,
                aad: &ctx.aad(0x01),
            },
        )
        .map_err(|_| Error::Authentication)?;
    let mut out = Vec::with_capacity(24 + ciphertext.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Opens a join message. A wrong pairing secret fails authentication.
///
/// # Errors
/// [`Error::TooShort`], [`Error::Authentication`], [`Error::BadPairingPayload`],
/// [`Error::UnknownVersion`].
pub fn open_join(
    pair_key: &[u8; 32],
    ctx: PairContext,
    sealed: &[u8],
) -> Result<JoinPayload, Error> {
    if sealed.len() < 24 + JOIN_FIXED_LEN + 16 {
        return Err(Error::TooShort);
    }
    let key = join_key(pair_key)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let plaintext = cipher
        .decrypt(
            &x_nonce(sealed.get(..24).ok_or(Error::TooShort)?)?,
            Payload {
                msg: sealed.get(24..).ok_or(Error::TooShort)?,
                aad: &ctx.aad(0x01),
            },
        )
        .map_err(|_| Error::Authentication)?;
    JoinPayload::from_plaintext(&plaintext)
}

/// The wrap payload: everything the joiner needs to enrol (§7.2 step 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapPayload {
    /// The vault key.
    pub vault_key: VaultKey,
    /// Its key epoch.
    pub epoch: u16,
    /// The head manifest the approver had applied (the joiner's rollback anchor).
    pub head_manifest_id: BlobId,
    /// The recovery public key, which every later vault key is wrapped to.
    pub recovery_public: [u8; 32],
}

impl WrapPayload {
    fn to_plaintext(&self) -> Zeroizing<Vec<u8>> {
        let mut out = Vec::with_capacity(WRAP_PLAINTEXT_LEN);
        out.extend_from_slice(self.vault_key.as_bytes().as_slice());
        out.extend_from_slice(&self.epoch.to_be_bytes());
        out.extend_from_slice(&self.head_manifest_id.as_bytes());
        out.extend_from_slice(&self.recovery_public);
        Zeroizing::new(out)
    }

    fn from_plaintext(plaintext: &[u8]) -> Result<Self, Error> {
        if plaintext.len() != WRAP_PLAINTEXT_LEN {
            return Err(Error::BadPairingPayload);
        }
        let mut vk = Zeroizing::new([0u8; 32]);
        vk.copy_from_slice(plaintext.get(..32).ok_or(Error::BadPairingPayload)?);
        let mut epoch_bytes = [0u8; 2];
        epoch_bytes.copy_from_slice(plaintext.get(32..34).ok_or(Error::BadPairingPayload)?);
        let mut head = [0u8; 16];
        head.copy_from_slice(plaintext.get(34..50).ok_or(Error::BadPairingPayload)?);
        let mut recovery_public = [0u8; 32];
        recovery_public.copy_from_slice(plaintext.get(50..).ok_or(Error::BadPairingPayload)?);
        Ok(Self {
            vault_key: VaultKey::from_zeroizing(vk),
            epoch: u16::from_be_bytes(epoch_bytes),
            head_manifest_id: BlobId::from_bytes(head),
            recovery_public,
        })
    }
}

/// An opened wrap and the public keys it was verified against.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedWrap {
    /// The unwrapped payload.
    pub payload: WrapPayload,
    /// The approver's Ed25519 public key.
    pub approver_public: [u8; 32],
    /// The joiner Ed25519 public key the approver signature covers.
    pub joiner_ed_public: [u8; 32],
    /// The joiner static X25519 public key the signature covers.
    pub joiner_x25519_public: [u8; 32],
    /// The joiner ephemeral X25519 public key the signature covers.
    pub joiner_ephemeral_public: [u8; 32],
}

/// The pending device record carried in a wrap's signed prefix: the joiner
/// public keys the server enrols on approval (§7.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapPendingDevice {
    /// The joiner's Ed25519 public key.
    pub ed_public: [u8; 32],
    /// The joiner's static X25519 public key.
    pub x25519_public: [u8; 32],
    /// The joiner's ephemeral X25519 public key.
    pub ephemeral_public: [u8; 32],
}

/// The approver hello for manual entry (review M4): everything the joiner
/// needs besides the typed code — the approver's two public keys, the head
/// manifest id the transcript binds, and the approver's PAKE message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApproverHello {
    /// The approver's Ed25519 public key.
    pub approver_ed_public: [u8; 32],
    /// The approver's X25519 public key.
    pub approver_x25519_public: [u8; 32],
    /// The head manifest id at approval time (the rollback anchor).
    pub head_manifest_id: BlobId,
    /// The approver's PAKE (responder) message bytes.
    pub pake_message: Vec<u8>,
}

impl ApproverHello {
    /// Encodes as `version u8(1) | approver_ed | approver_x | head(16) | pake_len u16 BE | pake_msg`.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + 32 + 32 + 16 + 2 + self.pake_message.len());
        out.push(HELLO_VERSION);
        out.extend_from_slice(&self.approver_ed_public);
        out.extend_from_slice(&self.approver_x25519_public);
        out.extend_from_slice(&self.head_manifest_id.as_bytes());
        out.extend_from_slice(
            &u16::try_from(self.pake_message.len())
                .unwrap_or(u16::MAX)
                .to_be_bytes(),
        );
        out.extend_from_slice(&self.pake_message);
        out
    }

    /// Decodes a hello produced by [`ApproverHello::encode`].
    ///
    /// # Errors
    /// [`Error::TooShort`], [`Error::UnknownVersion`], or
    /// [`Error::BadPairingPayload`] for trailing or missing bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < 1 + 32 + 32 + 16 + 2 {
            return Err(Error::TooShort);
        }
        let version = bytes.first().copied().ok_or(Error::TooShort)?;
        if version != HELLO_VERSION {
            return Err(Error::UnknownVersion(version));
        }
        let mut approver_ed_public = [0u8; 32];
        approver_ed_public.copy_from_slice(bytes.get(1..33).ok_or(Error::TooShort)?);
        let mut approver_x25519_public = [0u8; 32];
        approver_x25519_public.copy_from_slice(bytes.get(33..65).ok_or(Error::TooShort)?);
        let mut head = [0u8; 16];
        head.copy_from_slice(bytes.get(65..81).ok_or(Error::TooShort)?);
        let mut len_bytes = [0u8; 2];
        len_bytes.copy_from_slice(bytes.get(81..83).ok_or(Error::TooShort)?);
        let pake_len = usize::from(u16::from_be_bytes(len_bytes));
        let pake_message = bytes
            .get(83..83 + pake_len)
            .ok_or(Error::BadPairingPayload)?
            .to_vec();
        if bytes.len() != 83 + pake_len || pake_message.is_empty() {
            return Err(Error::BadPairingPayload);
        }
        Ok(Self {
            approver_ed_public,
            approver_x25519_public,
            head_manifest_id: BlobId::from_bytes(head),
            pake_message,
        })
    }
}

fn wrap_info(
    ctx: PairContext,
    joiner_eph: &[u8; 32],
    joiner_x: &[u8; 32],
    approver_eph: &[u8; 32],
) -> Vec<u8> {
    let mut info = Vec::with_capacity(PAIR_WRAP_LABEL.len() + 32 + 96);
    info.extend_from_slice(PAIR_WRAP_LABEL);
    info.extend_from_slice(&ctx.vault_id.as_bytes());
    info.extend_from_slice(&ctx.pairing_id.as_bytes());
    info.extend_from_slice(joiner_eph);
    info.extend_from_slice(joiner_x);
    info.extend_from_slice(approver_eph);
    info
}

fn wrap_mac(pair_key: &[u8; 32], ctx: PairContext, prefix: &[u8]) -> Result<[u8; 32], Error> {
    let mac_key = wrap_mac_key(pair_key)?;
    hmac32(
        &mac_key[..],
        &[
            PAIR_WRAP_LABEL,
            &ctx.vault_id.as_bytes(),
            &ctx.pairing_id.as_bytes(),
            prefix,
        ],
    )
}

fn wrap_signature_message(ctx: PairContext, prefix: &[u8], mac: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(PAIR_WRAP_LABEL.len() + 32 + prefix.len() + 32);
    out.extend_from_slice(PAIR_WRAP_LABEL);
    out.extend_from_slice(&ctx.vault_id.as_bytes());
    out.extend_from_slice(&ctx.pairing_id.as_bytes());
    out.extend_from_slice(prefix);
    out.extend_from_slice(mac);
    out
}

fn wrap_aad(ctx: PairContext) -> Vec<u8> {
    let mut aad = Vec::with_capacity(PAIR_WRAP_LABEL.len() + 32 + 1);
    aad.extend_from_slice(PAIR_WRAP_LABEL);
    aad.extend_from_slice(&ctx.vault_id.as_bytes());
    aad.extend_from_slice(&ctx.pairing_id.as_bytes());
    aad.push(0x02);
    aad
}

struct ParsedPrefix {
    approver_public: [u8; 32],
    eph_pub: [u8; 32],
    joiner_ed_public: [u8; 32],
    joiner_x25519_public: [u8; 32],
    joiner_ephemeral_public: [u8; 32],
    nonce: [u8; 24],
}

fn parse_wrap_prefix(prefix: &[u8]) -> Result<ParsedPrefix, Error> {
    let take32 = |range: std::ops::Range<usize>| -> Result<[u8; 32], Error> {
        let mut out = [0u8; 32];
        out.copy_from_slice(prefix.get(range).ok_or(Error::TooShort)?);
        Ok(out)
    };
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(prefix.get(161..185).ok_or(Error::TooShort)?);
    Ok(ParsedPrefix {
        approver_public: take32(1..33)?,
        eph_pub: take32(33..65)?,
        joiner_ed_public: take32(65..97)?,
        joiner_x25519_public: take32(97..129)?,
        joiner_ephemeral_public: take32(129..161)?,
        nonce,
    })
}

fn wrap_chain_key(
    shared_eph: &Zeroizing<[u8; 32]>,
    shared_static: &Zeroizing<[u8; 32]>,
    ctx: PairContext,
    parsed: &ParsedPrefix,
) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut ikm = Zeroizing::new(Vec::with_capacity(64));
    ikm.extend_from_slice(&shared_eph[..]);
    ikm.extend_from_slice(&shared_static[..]);
    let info = wrap_info(
        ctx,
        &parsed.joiner_ephemeral_public,
        &parsed.joiner_x25519_public,
        &parsed.eph_pub,
    );
    Ok(Zeroizing::new(hkdf32(&ikm, &info)?))
}

/// Seals and signs a wrap for the joiner (§7.2 step 4). Takes the whole
/// [`JoinPayload`]: the wrap key derives from both X25519 results against
/// the joiner's ephemeral and static keys, and all three joiner public keys
/// ride in the signed prefix (review I2). Draws the approver ephemeral
/// secret (32 bytes) then the nonce (24 bytes) from `rng`, in that order.
///
/// # Errors
/// [`Error::Random`], [`Error::BadSharedSecret`] for a low-order joiner key.
pub fn seal_wrap<R: RandomSource>(
    rng: &mut R,
    pair_key: &[u8; 32],
    ctx: PairContext,
    approver: &SigningKey,
    joiner: &JoinPayload,
    payload: &WrapPayload,
) -> Result<Vec<u8>, Error> {
    let ephemeral = generate_wrap_secret(rng)?;
    let eph_pub = wrap_public_bytes(&ephemeral);
    let shared_eph = x25519_shared(&ephemeral, &joiner.ephemeral_public)?;
    let shared_static = x25519_shared(&ephemeral, &joiner.x25519_public)?;
    let parsed = ParsedPrefix {
        approver_public: crate::keys::signing_public_bytes(approver),
        eph_pub,
        joiner_ed_public: joiner.ed_public,
        joiner_x25519_public: joiner.x25519_public,
        joiner_ephemeral_public: joiner.ephemeral_public,
        nonce: [0u8; 24],
    };
    let wrap_key = wrap_chain_key(&shared_eph, &shared_static, ctx, &parsed)?;
    let mut nonce = [0u8; 24];
    rng.fill(&mut nonce)?;
    let cipher = XChaCha20Poly1305::new_from_slice(wrap_key.as_slice()).map_err(|_| Error::Kdf)?;
    let ciphertext = cipher
        .encrypt(
            &x_nonce(&nonce)?,
            Payload {
                msg: &payload.to_plaintext(),
                aad: &wrap_aad(ctx),
            },
        )
        .map_err(|_| Error::Authentication)?;
    let mut prefix = Vec::with_capacity(WRAP_PREFIX_LEN);
    prefix.push(WRAP_VERSION);
    prefix.extend_from_slice(&parsed.approver_public);
    prefix.extend_from_slice(&eph_pub);
    prefix.extend_from_slice(&joiner.ed_public);
    prefix.extend_from_slice(&joiner.x25519_public);
    prefix.extend_from_slice(&joiner.ephemeral_public);
    prefix.extend_from_slice(&nonce);
    prefix.extend_from_slice(&ciphertext);
    let mac = wrap_mac(pair_key, ctx, &prefix)?;
    let signature = sign_bytes(approver, &wrap_signature_message(ctx, &prefix, &mac));
    let mut out = prefix;
    out.extend_from_slice(&mac);
    out.extend_from_slice(&signature);
    Ok(out)
}

enum ApproverCheck<'a> {
    Fingerprint([u8; 16]),
    Public(&'a [u8; 32]),
}

fn open_wrap_checked(
    recipient_static: &StaticSecret,
    recipient_eph: &StaticSecret,
    own_ed_public: &[u8; 32],
    pair_key: &[u8; 32],
    ctx: PairContext,
    check: &ApproverCheck<'_>,
    sealed: &[u8],
) -> Result<OpenedWrap, Error> {
    check_wrap_shape(sealed)?;
    let prefix = sealed.get(..WRAP_PREFIX_LEN).ok_or(Error::TooShort)?;
    let mac_stored = sealed
        .get(WRAP_PREFIX_LEN..WRAP_PREFIX_LEN + 32)
        .ok_or(Error::TooShort)?;
    let sig_stored = sealed.get(WRAP_PREFIX_LEN + 32..).ok_or(Error::TooShort)?;
    if !ct_eq(&wrap_mac(pair_key, ctx, prefix)?, mac_stored) {
        return Err(Error::Authentication);
    }
    let parsed = parse_wrap_prefix(prefix)?;
    let approver_ok = match check {
        ApproverCheck::Fingerprint(expected) => {
            device_fingerprint(&parsed.approver_public) == *expected
        }
        ApproverCheck::Public(expected) => &parsed.approver_public == *expected,
    };
    if !approver_ok {
        return Err(Error::BadSignature);
    }
    let mut mac = [0u8; 32];
    mac.copy_from_slice(mac_stored);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(sig_stored);
    verify_bytes(
        &parsed.approver_public,
        &wrap_signature_message(ctx, prefix, &mac),
        &signature,
    )?;
    // The signed joiner Ed25519 key must be this joiner's own (review N2):
    // a wrap naming someone else's signing key enrols the wrong identity.
    if parsed.joiner_ed_public != *own_ed_public {
        return Err(Error::Authentication);
    }
    let shared_eph = x25519_shared(recipient_eph, &parsed.eph_pub)?;
    let shared_static = x25519_shared(recipient_static, &parsed.eph_pub)?;
    let wrap_key = wrap_chain_key(&shared_eph, &shared_static, ctx, &parsed)?;
    let cipher = XChaCha20Poly1305::new_from_slice(wrap_key.as_slice()).map_err(|_| Error::Kdf)?;
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                &x_nonce(&parsed.nonce)?,
                Payload {
                    msg: prefix.get(185..).ok_or(Error::TooShort)?,
                    aad: &wrap_aad(ctx),
                },
            )
            .map_err(|_| Error::Authentication)?,
    );
    Ok(OpenedWrap {
        payload: WrapPayload::from_plaintext(&plaintext)?,
        approver_public: parsed.approver_public,
        joiner_ed_public: parsed.joiner_ed_public,
        joiner_x25519_public: parsed.joiner_x25519_public,
        joiner_ephemeral_public: parsed.joiner_ephemeral_public,
    })
}

/// Verifies and unwraps a wrap (QR path), in the §7.2 step 5 order: MAC
/// under `pair_key`, then the approver signature against the fingerprint
/// the QR carried, then both X25519 unwraps (static and ephemeral).
///
/// # Errors
/// [`Error::TooShort`]/[`Error::LengthOutOfRange`]/[`Error::UnknownVersion`]
/// for a malformed transport, [`Error::Authentication`] for a MAC or AEAD
/// failure (wrong pairing secret, wrong recipient secret, tampering),
/// [`Error::BadSignature`] for a fingerprint or signature mismatch,
/// [`Error::BadSharedSecret`] for a low-order ephemeral key.
pub fn open_wrap(
    recipient_static: &StaticSecret,
    recipient_eph: &StaticSecret,
    own_ed_public: &[u8; 32],
    pair_key: &[u8; 32],
    ctx: PairContext,
    expected_approver_fingerprint: [u8; 16],
    sealed: &[u8],
) -> Result<OpenedWrap, Error> {
    open_wrap_checked(
        recipient_static,
        recipient_eph,
        own_ed_public,
        pair_key,
        ctx,
        &ApproverCheck::Fingerprint(expected_approver_fingerprint),
        sealed,
    )
}

/// The version first, so that a wrap in an older format says so rather than
/// reading as cut short; then the length.
fn check_wrap_shape(sealed: &[u8]) -> Result<(), Error> {
    let version = sealed.first().copied().ok_or(Error::TooShort)?;
    if version != WRAP_VERSION {
        return Err(Error::UnknownVersion(version));
    }
    match sealed.len().cmp(&WRAP_TRANSPORT_LEN) {
        Ordering::Less => Err(Error::TooShort),
        Ordering::Greater => Err(Error::LengthOutOfRange),
        Ordering::Equal => Ok(()),
    }
}

/// Verifies a wrap's approver signature without the pairing secret or
/// either recipient secret — the check the server runs before recording an
/// approval (§7.5). `approver_public` is the enrolled approver's key from
/// the server's device record; the embedded approver key must equal it.
/// Returns the pending device record the signature covers.
///
/// # Errors
/// [`Error::TooShort`]/[`Error::LengthOutOfRange`]/[`Error::UnknownVersion`]
/// for a malformed transport, [`Error::BadSignature`] for a wrong approver
/// key or a signature that does not verify.
pub fn verify_wrap_signature(
    approver_public: &[u8; 32],
    ctx: PairContext,
    sealed: &[u8],
) -> Result<WrapPendingDevice, Error> {
    check_wrap_shape(sealed)?;
    let prefix = sealed.get(..WRAP_PREFIX_LEN).ok_or(Error::TooShort)?;
    let parsed = parse_wrap_prefix(prefix)?;
    if parsed.approver_public != *approver_public {
        return Err(Error::BadSignature);
    }
    let mut mac = [0u8; 32];
    mac.copy_from_slice(
        sealed
            .get(WRAP_PREFIX_LEN..WRAP_PREFIX_LEN + 32)
            .ok_or(Error::TooShort)?,
    );
    let mut signature = [0u8; 64];
    signature.copy_from_slice(sealed.get(WRAP_PREFIX_LEN + 32..).ok_or(Error::TooShort)?);
    verify_bytes(
        approver_public,
        &wrap_signature_message(ctx, prefix, &mac),
        &signature,
    )?;
    Ok(WrapPendingDevice {
        ed_public: parsed.joiner_ed_public,
        x25519_public: parsed.joiner_x25519_public,
        ephemeral_public: parsed.joiner_ephemeral_public,
    })
}

/// Seals and signs a wrap for the manual-entry path (§7.2 step 6): derives
/// the early pair key and the transcript key from the PAKE key internally
/// and seals under the transcript key. `payload.head_manifest_id` must be
/// the head the [`ApproverHello`] carries.
///
/// # Errors
/// As [`seal_wrap`], plus [`Error::Kdf`] from the transcript derivation.
// Reason: `seal_wrap`'s inputs plus the PAKE key and the approver's X25519
// secret the transcript needs; grouping them would only rename the list.
#[allow(clippy::too_many_arguments)]
pub fn seal_wrap_manual<R: RandomSource>(
    rng: &mut R,
    pake_key: &[u8; 32],
    ctx: PairContext,
    approver: &SigningKey,
    approver_x_secret: &StaticSecret,
    joiner: &JoinPayload,
    payload: &WrapPayload,
) -> Result<Vec<u8>, Error> {
    let early = pair_key(pake_key, ctx)?;
    let transcript = manual_pair_key(
        &early,
        ctx,
        payload.head_manifest_id,
        &joiner.ed_public,
        &joiner.x25519_public,
        &crate::keys::signing_public_bytes(approver),
        &wrap_public_bytes(approver_x_secret),
    )?;
    seal_wrap(rng, &transcript, ctx, approver, joiner, payload)
}

/// Opens a manual-entry wrap. There is no out-of-band fingerprint in this
/// path: the embedded approver key must equal the hello's, the transcript
/// MAC (derived from `pake_key` and the hello) must verify, the signature
/// must verify, and the payload's head must equal the hello's head — any
/// mismatch is [`Error::Authentication`] or [`Error::BadSignature`]. A
/// wrong typed code derives a different PAKE key and fails the MAC.
///
/// # Errors
/// As [`open_wrap`], plus [`Error::Kdf`] from the transcript derivation.
// Reason: `open_wrap`'s inputs plus the PAKE key and the hello the
// transcript is bound to; each is a distinct key that must be checked.
#[allow(clippy::too_many_arguments)]
pub fn open_wrap_manual(
    recipient_static: &StaticSecret,
    recipient_eph: &StaticSecret,
    joiner_ed_public: &[u8; 32],
    joiner_x25519_public: &[u8; 32],
    pake_key: &[u8; 32],
    ctx: PairContext,
    hello: &ApproverHello,
    sealed: &[u8],
) -> Result<OpenedWrap, Error> {
    let early = pair_key(pake_key, ctx)?;
    let transcript = manual_pair_key(
        &early,
        ctx,
        hello.head_manifest_id,
        joiner_ed_public,
        joiner_x25519_public,
        &hello.approver_ed_public,
        &hello.approver_x25519_public,
    )?;
    let opened = open_wrap_checked(
        recipient_static,
        recipient_eph,
        joiner_ed_public,
        &transcript,
        ctx,
        &ApproverCheck::Public(&hello.approver_ed_public),
        sealed,
    )?;
    if opened.payload.head_manifest_id != hello.head_manifest_id {
        return Err(Error::Authentication);
    }
    if opened.joiner_ed_public != *joiner_ed_public
        || opened.joiner_x25519_public != *joiner_x25519_public
    {
        return Err(Error::Authentication);
    }
    Ok(opened)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{
        generate_signing_key, generate_wrap_secret, signing_public_bytes, wrap_public_bytes,
    };
    use delu_ports::SequenceRandomSource;

    struct Fixture {
        ctx: PairContext,
        key: [u8; 32],
        approver: SigningKey,
        joiner_secret: StaticSecret,
        eph_secret: StaticSecret,
        joiner: JoinPayload,
        payload: WrapPayload,
    }

    fn fixture() -> Fixture {
        let ctx = PairContext {
            vault_id: VaultId::from_bytes([1; 16]),
            pairing_id: PairingId::from_bytes([2; 16]),
        };
        let secret = [11u8; 32];
        let key = *pair_key(&secret, ctx).expect("pair key");
        let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(256).collect());
        let approver = generate_signing_key(&mut rng).expect("approver");
        let joiner_secret = generate_wrap_secret(&mut rng).expect("joiner x");
        let joiner_ed = generate_signing_key(&mut rng).expect("joiner ed");
        let mut rng2 = SequenceRandomSource::repeated(21);
        let eph = generate_wrap_secret(&mut rng2).expect("eph");
        let joiner = JoinPayload {
            ed_public: signing_public_bytes(&joiner_ed),
            x25519_public: wrap_public_bytes(&joiner_secret),
            wrap_signature: [5; 64],
            ephemeral_public: wrap_public_bytes(&eph),
            device_name: "Phone".into(),
        };
        let payload = WrapPayload {
            vault_key: VaultKey::from_bytes([9; 32]),
            epoch: 4,
            head_manifest_id: BlobId::from_bytes([8; 16]),
            recovery_public: [7; 32],
        };
        Fixture {
            ctx,
            key,
            approver,
            joiner_secret,
            eph_secret: eph,
            joiner,
            payload,
        }
    }

    fn sealed_wrap(f: &Fixture) -> Vec<u8> {
        let mut rng = SequenceRandomSource::new((100u8..=255).cycle().take(128).collect());
        seal_wrap(&mut rng, &f.key, f.ctx, &f.approver, &f.joiner, &f.payload).expect("seal wrap")
    }

    #[test]
    fn join_roundtrip_and_wrong_secret() {
        let f = fixture();
        let mut rng = SequenceRandomSource::repeated(31);
        let sealed = seal_join(&mut rng, &f.key, f.ctx, &f.joiner).expect("seal join");
        assert_eq!(open_join(&f.key, f.ctx, &sealed), Ok(f.joiner.clone()));
        let wrong = pair_key(&[12u8; 32], f.ctx).expect("wrong key");
        assert_eq!(
            open_join(&wrong, f.ctx, &sealed),
            Err(Error::Authentication)
        );
        let other_ctx = PairContext {
            pairing_id: PairingId::from_bytes([3; 16]),
            ..f.ctx
        };
        assert_eq!(
            open_join(&f.key, other_ctx, &sealed),
            Err(Error::Authentication)
        );
        assert_eq!(
            open_join(&f.key, f.ctx, &sealed[..20]),
            Err(Error::TooShort)
        );
        // Control, line-break, zero-width and bidi characters are refused at
        // seal time and on open.
        for name in [
            "Pho\u{202E}ne",
            "Phone\u{2028}",
            "\u{200B}Phone",
            "Ph\u{2066}one",
            "Phone\u{0085}",
            "Phone\u{009B}",
            "Phone\u{7F}",
            "Phone\u{FEFF}",
        ] {
            let mut bad = f.joiner.clone();
            bad.device_name = name.into();
            let mut rng = SequenceRandomSource::repeated(1);
            assert_eq!(
                seal_join(&mut rng, &f.key, f.ctx, &bad),
                Err(Error::BadPairingPayload),
                "{name:?}"
            );
            let mut raw = vec![JOIN_VERSION];
            raw.extend_from_slice(&[0u8; 96]);
            raw.extend_from_slice(&u16::try_from(name.len()).expect("len").to_be_bytes());
            raw.extend_from_slice(name.as_bytes());
            assert_eq!(
                JoinPayload::from_plaintext(&raw),
                Err(Error::BadPairingPayload),
                "{name:?}"
            );
        }
        // Non-ASCII printable names are still fine.
        let mut ok = f.joiner.clone();
        ok.device_name = "Zoë's Pixel 7 · 電話".into();
        let mut rng = SequenceRandomSource::repeated(1);
        assert!(seal_join(&mut rng, &f.key, f.ctx, &ok).is_ok());
        // Oversized device name refused at seal time.
        let mut bad = f.joiner.clone();
        bad.device_name = "x".repeat(129);
        let mut rng = SequenceRandomSource::repeated(1);
        assert_eq!(
            seal_join(&mut rng, &f.key, f.ctx, &bad),
            Err(Error::BadPairingPayload)
        );
    }

    #[test]
    fn wrap_roundtrip() {
        let f = fixture();
        let sealed = sealed_wrap(&f);
        assert_eq!(sealed.len(), WRAP_TRANSPORT_LEN);
        let fingerprint = device_fingerprint(&signing_public_bytes(&f.approver));
        let opened = open_wrap(
            &f.joiner_secret,
            &f.eph_secret,
            &f.joiner.ed_public,
            &f.key,
            f.ctx,
            fingerprint,
            &sealed,
        )
        .expect("open wrap");
        assert_eq!(opened.payload, f.payload);
        assert_eq!(opened.approver_public, signing_public_bytes(&f.approver));
        assert_eq!(opened.joiner_ed_public, f.joiner.ed_public);
        assert_eq!(opened.joiner_x25519_public, f.joiner.x25519_public);
        assert_eq!(opened.joiner_ephemeral_public, f.joiner.ephemeral_public);
        // A wrap naming someone else's Ed25519 key is refused even though
        // the X25519 unwraps would succeed (N2).
        assert_eq!(
            open_wrap(
                &f.joiner_secret,
                &f.eph_secret,
                &[9u8; 32],
                &f.key,
                f.ctx,
                fingerprint,
                &sealed
            ),
            Err(Error::Authentication)
        );
    }

    #[test]
    // Reason: one forgery sequence scripted in verification order; splitting it would scatter the order it pins.
    #[allow(clippy::too_many_lines)]
    fn wrap_verification_order_and_forgeries() {
        let f = fixture();
        let sealed = sealed_wrap(&f);
        let fingerprint = device_fingerprint(&signing_public_bytes(&f.approver));
        // Wrong pairing secret: MAC fails first.
        let wrong = pair_key(&[12u8; 32], f.ctx).expect("wrong");
        assert_eq!(
            open_wrap(
                &f.joiner_secret,
                &f.eph_secret,
                &f.joiner.ed_public,
                &wrong,
                f.ctx,
                fingerprint,
                &sealed
            ),
            Err(Error::Authentication)
        );
        // QR fingerprint for a different device: signature stage refuses.
        assert_eq!(
            open_wrap(
                &f.joiner_secret,
                &f.eph_secret,
                &f.joiner.ed_public,
                &f.key,
                f.ctx,
                [0u8; 16],
                &sealed
            ),
            Err(Error::BadSignature)
        );
        // Tampering the ephemeral key, approver key, ciphertext or MAC breaks the MAC.
        for pos in [5usize, 40, 100, 160] {
            let mut t = sealed.clone();
            t[pos] ^= 1;
            assert_eq!(
                open_wrap(
                    &f.joiner_secret,
                    &f.eph_secret,
                    &f.joiner.ed_public,
                    &f.key,
                    f.ctx,
                    fingerprint,
                    &t
                ),
                Err(Error::Authentication),
                "pos {pos}"
            );
        }
        // Forged signature: re-sign the same prefix+MAC with another key.
        let mut forged = sealed.clone();
        let mut rng = SequenceRandomSource::repeated(77);
        let impostor = generate_signing_key(&mut rng).expect("impostor");
        let prefix = &sealed[..WRAP_PREFIX_LEN];
        let mut mac = [0u8; 32];
        mac.copy_from_slice(&sealed[WRAP_PREFIX_LEN..WRAP_PREFIX_LEN + 32]);
        let fake_sig = sign_bytes(&impostor, &wrap_signature_message(f.ctx, prefix, &mac));
        forged[WRAP_PREFIX_LEN + 32..].copy_from_slice(&fake_sig);
        assert_eq!(
            open_wrap(
                &f.joiner_secret,
                &f.eph_secret,
                &f.joiner.ed_public,
                &f.key,
                f.ctx,
                fingerprint,
                &forged
            ),
            Err(Error::BadSignature)
        );
        // Wrong recipient secret passes MAC+signature, fails the unwrap.
        let mut rng = SequenceRandomSource::repeated(55);
        let stranger = generate_wrap_secret(&mut rng).expect("stranger");
        assert_eq!(
            open_wrap(
                &stranger,
                &f.eph_secret,
                &f.joiner.ed_public,
                &f.key,
                f.ctx,
                fingerprint,
                &sealed
            ),
            Err(Error::Authentication)
        );
        // Truncated and overlong transports.
        assert_eq!(
            open_wrap(
                &f.joiner_secret,
                &f.eph_secret,
                &f.joiner.ed_public,
                &f.key,
                f.ctx,
                fingerprint,
                &sealed[..100]
            ),
            Err(Error::TooShort)
        );
        let mut long = sealed.clone();
        long.push(0);
        assert_eq!(
            open_wrap(
                &f.joiner_secret,
                &f.eph_secret,
                &f.joiner.ed_public,
                &f.key,
                f.ctx,
                fingerprint,
                &long
            ),
            Err(Error::LengthOutOfRange)
        );
    }

    #[test]
    fn manual_entry_end_to_end() {
        use crate::pake::{ManualPake, Spake2Pake, generate_manual_code, normalize_manual_code};
        let f = fixture();
        // The approver (responder) starts the PAKE from the generated code and
        // publishes its hello; the joiner (initiator) finishes from the typed code.
        let mut code_rng = SequenceRandomSource::new(vec![7u8, 0, 0, 0]);
        let code = generate_manual_code(&mut code_rng).expect("code");
        let normalized = normalize_manual_code(&format!("{} {}", &code[..4], &code[4..]));
        assert_eq!(normalized, code.as_bytes());
        let approver_x =
            generate_wrap_secret(&mut SequenceRandomSource::repeated(31)).expect("approver x");
        let mut rng_b = SequenceRandomSource::new((0u8..=255).cycle().take(128).collect());
        let (state_b, msg_b) =
            Spake2Pake::start_responder(&mut rng_b, &normalized, f.ctx).expect("responder");
        let hello = ApproverHello {
            approver_ed_public: signing_public_bytes(&f.approver),
            approver_x25519_public: wrap_public_bytes(&approver_x),
            head_manifest_id: f.payload.head_manifest_id,
            pake_message: msg_b.clone(),
        };
        let hello = ApproverHello::decode(&hello.encode()).expect("hello roundtrip");
        let mut rng_a = SequenceRandomSource::new((0..128u8).map(|i| 255 - i).collect());
        let (state_a, msg_a) =
            Spake2Pake::start_initiator(&mut rng_a, &normalized, f.ctx).expect("initiator");
        let pake_a = Spake2Pake::finish_initiator(state_a, &hello.pake_message).expect("finish a");
        let pake_b = Spake2Pake::finish_responder(state_b, &msg_a).expect("finish b");
        assert_eq!(pake_a, pake_b);

        // Join sealed under the early (PAKE-derived) pair key.
        let early = pair_key(&pake_a, f.ctx).expect("early");
        let mut join_rng = SequenceRandomSource::repeated(41);
        let sealed_join = seal_join(&mut join_rng, &early, f.ctx, &f.joiner).expect("seal join");
        assert_eq!(open_join(&early, f.ctx, &sealed_join), Ok(f.joiner.clone()));

        // Wrap sealed under the transcript key; the joiner opens it manually.
        let mut wrap_rng = SequenceRandomSource::new((100u8..=255).cycle().take(128).collect());
        let sealed_wrap = seal_wrap_manual(
            &mut wrap_rng,
            &pake_b,
            f.ctx,
            &f.approver,
            &approver_x,
            &f.joiner,
            &f.payload,
        )
        .expect("seal wrap manual");
        // The server-side signature check recovers the pending device record.
        assert_eq!(
            verify_wrap_signature(&signing_public_bytes(&f.approver), f.ctx, &sealed_wrap),
            Ok(WrapPendingDevice {
                ed_public: f.joiner.ed_public,
                x25519_public: f.joiner.x25519_public,
                ephemeral_public: f.joiner.ephemeral_public,
            })
        );
        let opened = open_wrap_manual(
            &f.joiner_secret,
            &f.eph_secret,
            &f.joiner.ed_public,
            &f.joiner.x25519_public,
            &pake_a,
            f.ctx,
            &hello,
            &sealed_wrap,
        )
        .expect("open wrap manual");
        assert_eq!(opened.payload, f.payload);

        // A wrong typed code derives a different PAKE key and fails the join MAC.
        let mut rng_wrong = SequenceRandomSource::new((0..128u8).map(|i| 255 - i).collect());
        let (state_w, _msg_w) = Spake2Pake::start_initiator(&mut rng_wrong, b"99999999", f.ctx)
            .expect("wrong initiator");
        let pake_wrong =
            Spake2Pake::finish_initiator(state_w, &hello.pake_message).expect("finish wrong");
        let wrong_early = pair_key(&pake_wrong, f.ctx).expect("wrong early");
        assert!(open_join(&wrong_early, f.ctx, &sealed_join).is_err());
        assert!(
            open_wrap_manual(
                &f.joiner_secret,
                &f.eph_secret,
                &f.joiner.ed_public,
                &f.joiner.x25519_public,
                &pake_wrong,
                f.ctx,
                &hello,
                &sealed_wrap,
            )
            .is_err()
        );
    }

    #[test]
    fn manual_transcript_key_binds_every_field() {
        let f = fixture();
        let base = manual_pair_key(
            &f.key,
            f.ctx,
            f.payload.head_manifest_id,
            &f.joiner.ed_public,
            &f.joiner.x25519_public,
            &signing_public_bytes(&f.approver),
            &[6u8; 32],
        )
        .expect("manual key");
        // Changing any transcript field changes the key.
        let changed_head = manual_pair_key(
            &f.key,
            f.ctx,
            BlobId::from_bytes([7; 16]),
            &f.joiner.ed_public,
            &f.joiner.x25519_public,
            &signing_public_bytes(&f.approver),
            &[6u8; 32],
        )
        .expect("manual key 2");
        assert_ne!(base, changed_head);
        let changed_name_key = manual_pair_key(
            &f.key,
            f.ctx,
            f.payload.head_manifest_id,
            &f.joiner.ed_public,
            &f.joiner.x25519_public,
            &[5u8; 32],
            &[6u8; 32],
        )
        .expect("manual key 3");
        assert_ne!(base, changed_name_key);
    }
}
