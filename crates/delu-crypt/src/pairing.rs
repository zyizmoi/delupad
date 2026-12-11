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
//!   Sealed form: `nonce(24) | ciphertext`, AAD `label || vault || pairing || 0x01`.
//! - Wrap plaintext: `VK(32) | key_epoch u16 | head_manifest_id(16)` (50 bytes).
//!   Wrap key: `HKDF(X25519(eph, joiner_x) , "delu-sync-pair-wrap-v1" || vault || pairing)`.
//!   Sealed form (251 bytes): `version u8(1) | approver_ed(32) | eph_pub(32) | nonce(24) | ciphertext(66) | mac(32) | sig(64)`.
//!   MAC: `HMAC(pair_key, "delu-sync-pair-wrap-v1" || vault || pairing || prefix)`
//!   where `prefix` is everything before the MAC. Signature: Ed25519 over
//!   `label || vault || pairing || prefix || mac`. AAD for the inner AEAD:
//!   `label || vault || pairing || 0x02`.
//!
//! Manual entry (§7.2 step 6): the join message is sealed under
//! `pair_key(PAKE key)` as above; once both public keys are known, both sides
//! derive the transcript key [`manual_pair_key`], which binds both devices'
//! public keys, `vault_id`, `pairing_id` and `head_manifest_id`, and the wrap
//! is sealed under that key instead. The signature check is unchanged.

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
pub const JOIN_VERSION: u8 = 1;
/// Wrap payload version.
pub const WRAP_VERSION: u8 = 1;
/// Longest device name a join message can carry, in bytes.
pub const MAX_DEVICE_NAME_LEN: usize = 128;
const WRAP_TRANSPORT_LEN: usize = 1 + 32 + 32 + 24 + 66 + 32 + 64;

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

fn validate_device_name(name: &str) -> Result<(), Error> {
    if name.is_empty()
        || name.len() > MAX_DEVICE_NAME_LEN
        || name.bytes().any(|b| b < 0x20 || b == 0x7f)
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
    /// The joiner's ephemeral X25519 public key.
    pub ephemeral_public: [u8; 32],
    /// The joiner's device name (1–128 bytes, no control characters).
    pub device_name: String,
}

impl JoinPayload {
    fn to_plaintext(&self) -> Result<Vec<u8>, Error> {
        validate_device_name(&self.device_name)?;
        let name_len =
            u16::try_from(self.device_name.len()).map_err(|_| Error::BadPairingPayload)?;
        let mut out = Vec::with_capacity(99 + self.device_name.len());
        out.push(JOIN_VERSION);
        out.extend_from_slice(&self.ed_public);
        out.extend_from_slice(&self.x25519_public);
        out.extend_from_slice(&self.ephemeral_public);
        out.extend_from_slice(&name_len.to_be_bytes());
        out.extend_from_slice(self.device_name.as_bytes());
        Ok(out)
    }

    fn from_plaintext(plaintext: &[u8]) -> Result<Self, Error> {
        if plaintext.len() < 99 {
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
        let mut ephemeral_public = [0u8; 32];
        ephemeral_public.copy_from_slice(plaintext.get(65..97).ok_or(Error::BadPairingPayload)?);
        let mut len_bytes = [0u8; 2];
        len_bytes.copy_from_slice(plaintext.get(97..99).ok_or(Error::BadPairingPayload)?);
        let name_len = usize::from(u16::from_be_bytes(len_bytes));
        let name_bytes = plaintext
            .get(99..99 + name_len)
            .ok_or(Error::BadPairingPayload)?;
        if plaintext.len() != 99 + name_len {
            return Err(Error::BadPairingPayload);
        }
        let device_name = core::str::from_utf8(name_bytes)
            .map_err(|_| Error::BadPairingPayload)?
            .to_owned();
        validate_device_name(&device_name)?;
        Ok(Self {
            ed_public,
            x25519_public,
            ephemeral_public,
            device_name,
        })
    }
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
    let cipher = XChaCha20Poly1305::new_from_slice(pair_key.as_slice()).map_err(|_| Error::Kdf)?;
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
    if sealed.len() < 24 + 99 + 16 {
        return Err(Error::TooShort);
    }
    let cipher = XChaCha20Poly1305::new_from_slice(pair_key.as_slice()).map_err(|_| Error::Kdf)?;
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
}

impl WrapPayload {
    fn to_plaintext(&self) -> Zeroizing<Vec<u8>> {
        let mut out = Vec::with_capacity(50);
        out.extend_from_slice(self.vault_key.as_bytes().as_slice());
        out.extend_from_slice(&self.epoch.to_be_bytes());
        out.extend_from_slice(&self.head_manifest_id.as_bytes());
        Zeroizing::new(out)
    }

    fn from_plaintext(plaintext: &[u8]) -> Result<Self, Error> {
        if plaintext.len() != 50 {
            return Err(Error::BadPairingPayload);
        }
        let mut vk = [0u8; 32];
        vk.copy_from_slice(plaintext.get(..32).ok_or(Error::BadPairingPayload)?);
        let mut epoch_bytes = [0u8; 2];
        epoch_bytes.copy_from_slice(plaintext.get(32..34).ok_or(Error::BadPairingPayload)?);
        let mut head = [0u8; 16];
        head.copy_from_slice(plaintext.get(34..50).ok_or(Error::BadPairingPayload)?);
        Ok(Self {
            vault_key: VaultKey::from_bytes(vk),
            epoch: u16::from_be_bytes(epoch_bytes),
            head_manifest_id: BlobId::from_bytes(head),
        })
    }
}

/// An opened wrap and the approver public key it was verified against.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedWrap {
    /// The unwrapped payload.
    pub payload: WrapPayload,
    /// The approver's Ed25519 public key (its fingerprint matched the QR's).
    pub approver_public: [u8; 32],
}

fn wrap_info(ctx: PairContext) -> Vec<u8> {
    let mut info = Vec::with_capacity(PAIR_WRAP_LABEL.len() + 32);
    info.extend_from_slice(PAIR_WRAP_LABEL);
    info.extend_from_slice(&ctx.vault_id.as_bytes());
    info.extend_from_slice(&ctx.pairing_id.as_bytes());
    info
}

fn wrap_mac(pair_key: &[u8; 32], ctx: PairContext, prefix: &[u8]) -> Result<[u8; 32], Error> {
    hmac32(
        pair_key,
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

/// Seals and signs a wrap for the joiner (§7.2 step 4). Draws the ephemeral
/// secret (32 bytes) then the nonce (24 bytes) from `rng`, in that order.
///
/// # Errors
/// [`Error::Random`], [`Error::BadSharedSecret`] for a low-order joiner key.
pub fn seal_wrap<R: RandomSource>(
    rng: &mut R,
    pair_key: &[u8; 32],
    ctx: PairContext,
    approver: &SigningKey,
    joiner_x25519_public: &[u8; 32],
    payload: &WrapPayload,
) -> Result<Vec<u8>, Error> {
    let ephemeral = generate_wrap_secret(rng)?;
    let shared = x25519_shared(&ephemeral, joiner_x25519_public)?;
    let wrap_key = Zeroizing::new(hkdf32(&*shared, &wrap_info(ctx))?);
    let eph_pub = wrap_public_bytes(&ephemeral);
    let approver_public = crate::keys::signing_public_bytes(approver);
    let mut nonce = [0u8; 24];
    rng.fill(&mut nonce)?;
    let cipher = XChaCha20Poly1305::new_from_slice(wrap_key.as_slice()).map_err(|_| Error::Kdf)?;
    let mut aad = wrap_info(ctx);
    aad.push(0x02);
    let ciphertext = cipher
        .encrypt(
            &x_nonce(&nonce)?,
            Payload {
                msg: &payload.to_plaintext(),
                aad: &aad,
            },
        )
        .map_err(|_| Error::Authentication)?;
    let mut prefix = Vec::with_capacity(1 + 32 + 32 + 24 + ciphertext.len());
    prefix.push(WRAP_VERSION);
    prefix.extend_from_slice(&approver_public);
    prefix.extend_from_slice(&eph_pub);
    prefix.extend_from_slice(&nonce);
    prefix.extend_from_slice(&ciphertext);
    let mac = wrap_mac(pair_key, ctx, &prefix)?;
    let signature = sign_bytes(approver, &wrap_signature_message(ctx, &prefix, &mac));
    let mut out = prefix;
    out.extend_from_slice(&mac);
    out.extend_from_slice(&signature);
    Ok(out)
}

/// Verifies and unwraps a wrap, in the §7.2 step 5 order: MAC under
/// `pair_key`, then the approver signature against the fingerprint the QR
/// carried, then the X25519 unwrap.
///
/// # Errors
/// [`Error::TooShort`]/[`Error::LengthOutOfRange`]/[`Error::UnknownVersion`]
/// for a malformed transport, [`Error::Authentication`] for a MAC or AEAD
/// failure (wrong pairing secret, wrong recipient secret, tampering),
/// [`Error::BadSignature`] for a fingerprint or signature mismatch,
/// [`Error::BadSharedSecret`] for a low-order ephemeral key.
pub fn open_wrap(
    recipient_secret: &StaticSecret,
    pair_key: &[u8; 32],
    ctx: PairContext,
    expected_approver_fingerprint: [u8; 16],
    sealed: &[u8],
) -> Result<OpenedWrap, Error> {
    if sealed.len() < WRAP_TRANSPORT_LEN {
        return Err(Error::TooShort);
    }
    if sealed.len() > WRAP_TRANSPORT_LEN {
        return Err(Error::LengthOutOfRange);
    }
    let version = sealed.first().copied().ok_or(Error::TooShort)?;
    if version != WRAP_VERSION {
        return Err(Error::UnknownVersion(version));
    }
    let prefix = sealed.get(..155).ok_or(Error::TooShort)?;
    let mac_stored = sealed.get(155..187).ok_or(Error::TooShort)?;
    let sig_stored = sealed.get(187..).ok_or(Error::TooShort)?;
    if !ct_eq(&wrap_mac(pair_key, ctx, prefix)?, mac_stored) {
        return Err(Error::Authentication);
    }
    let mut approver_public = [0u8; 32];
    approver_public.copy_from_slice(prefix.get(1..33).ok_or(Error::TooShort)?);
    if device_fingerprint(&approver_public) != expected_approver_fingerprint {
        return Err(Error::BadSignature);
    }
    let mut mac = [0u8; 32];
    mac.copy_from_slice(mac_stored);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(sig_stored);
    verify_bytes(
        &approver_public,
        &wrap_signature_message(ctx, prefix, &mac),
        &signature,
    )?;
    let mut eph_pub = [0u8; 32];
    eph_pub.copy_from_slice(prefix.get(33..65).ok_or(Error::TooShort)?);
    let shared = x25519_shared(recipient_secret, &eph_pub)?;
    let wrap_key = Zeroizing::new(hkdf32(&*shared, &wrap_info(ctx))?);
    let cipher = XChaCha20Poly1305::new_from_slice(wrap_key.as_slice()).map_err(|_| Error::Kdf)?;
    let mut aad = wrap_info(ctx);
    aad.push(0x02);
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                &x_nonce(prefix.get(65..89).ok_or(Error::TooShort)?)?,
                Payload {
                    msg: prefix.get(89..).ok_or(Error::TooShort)?,
                    aad: &aad,
                },
            )
            .map_err(|_| Error::Authentication)?,
    );
    Ok(OpenedWrap {
        payload: WrapPayload::from_plaintext(&plaintext)?,
        approver_public,
    })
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
            ephemeral_public: wrap_public_bytes(&eph),
            device_name: "Phone".into(),
        };
        let payload = WrapPayload {
            vault_key: VaultKey::from_bytes([9; 32]),
            epoch: 4,
            head_manifest_id: BlobId::from_bytes([8; 16]),
        };
        Fixture {
            ctx,
            key,
            approver,
            joiner_secret,
            joiner,
            payload,
        }
    }

    fn sealed_wrap(f: &Fixture) -> Vec<u8> {
        let mut rng = SequenceRandomSource::new((100u8..=255).cycle().take(128).collect());
        seal_wrap(
            &mut rng,
            &f.key,
            f.ctx,
            &f.approver,
            &f.joiner.x25519_public,
            &f.payload,
        )
        .expect("seal wrap")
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
        let opened =
            open_wrap(&f.joiner_secret, &f.key, f.ctx, fingerprint, &sealed).expect("open wrap");
        assert_eq!(opened.payload, f.payload);
        assert_eq!(opened.approver_public, signing_public_bytes(&f.approver));
    }

    #[test]
    fn wrap_verification_order_and_forgeries() {
        let f = fixture();
        let sealed = sealed_wrap(&f);
        let fingerprint = device_fingerprint(&signing_public_bytes(&f.approver));
        // Wrong pairing secret: MAC fails first.
        let wrong = pair_key(&[12u8; 32], f.ctx).expect("wrong");
        assert_eq!(
            open_wrap(&f.joiner_secret, &wrong, f.ctx, fingerprint, &sealed),
            Err(Error::Authentication)
        );
        // QR fingerprint for a different device: signature stage refuses.
        assert_eq!(
            open_wrap(&f.joiner_secret, &f.key, f.ctx, [0u8; 16], &sealed),
            Err(Error::BadSignature)
        );
        // Tampering the ephemeral key, approver key, ciphertext or MAC breaks the MAC.
        for pos in [5usize, 40, 100, 160] {
            let mut t = sealed.clone();
            t[pos] ^= 1;
            assert_eq!(
                open_wrap(&f.joiner_secret, &f.key, f.ctx, fingerprint, &t),
                Err(Error::Authentication),
                "pos {pos}"
            );
        }
        // Forged signature: re-sign the same prefix+MAC with another key.
        let mut forged = sealed.clone();
        let mut rng = SequenceRandomSource::repeated(77);
        let impostor = generate_signing_key(&mut rng).expect("impostor");
        let prefix = &sealed[..155];
        let mut mac = [0u8; 32];
        mac.copy_from_slice(&sealed[155..187]);
        let fake_sig = sign_bytes(&impostor, &wrap_signature_message(f.ctx, prefix, &mac));
        forged[187..].copy_from_slice(&fake_sig);
        assert_eq!(
            open_wrap(&f.joiner_secret, &f.key, f.ctx, fingerprint, &forged),
            Err(Error::BadSignature)
        );
        // Wrong recipient secret passes MAC+signature, fails the unwrap.
        let mut rng = SequenceRandomSource::repeated(55);
        let stranger = generate_wrap_secret(&mut rng).expect("stranger");
        assert_eq!(
            open_wrap(&stranger, &f.key, f.ctx, fingerprint, &sealed),
            Err(Error::Authentication)
        );
        // Truncated and overlong transports.
        assert_eq!(
            open_wrap(&f.joiner_secret, &f.key, f.ctx, fingerprint, &sealed[..100]),
            Err(Error::TooShort)
        );
        let mut long = sealed.clone();
        long.push(0);
        assert_eq!(
            open_wrap(&f.joiner_secret, &f.key, f.ctx, fingerprint, &long),
            Err(Error::LengthOutOfRange)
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
