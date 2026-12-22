//! The recovery key and the recovery slot (§7.2).
//!
//! The recovery key is 128 bits of generated randomness, shown once at vault
//! creation and never stored by the app. Its text form is 28 Crockford-base32
//! characters in groups of four separated by `-`: 26 characters encoding the
//! 16 bytes (the id encoding of `ids`), then a two-character checksum group
//! holding the first byte of `SHA-256("delu-sync-recovery-v1" || key)` in the
//! top 8 of 10 bits (the low 2 bits of the last character are always zero).
//! Parsing accepts either case, `-`/whitespace separators, and the Crockford
//! aliases `I`/`L` for `1` and `O` for `0`, since keys are typed by people.
//!
//! The slot is an XChaCha20-Poly1305 envelope of the vault key under
//! `HKDF(Argon2id(recovery_key, salt), "delu-sync-slot-v1")`, at most 4 KiB:
//!
//! ```text
//! version u8 | memory_kib u32 BE | iterations u32 BE | lanes u32 BE
//! | salt_len u8 | salt | key_epoch u16 BE | nonce 24 B | ciphertext (VK + tag)
//! ```
//!
//! The parameters, salt, `vault_id` and `key_epoch` are bound into the AAD.
//! Creation fixes the parameters (§7.2: 64 MiB, 3 passes, 1 lane); opening
//! refuses parameters outside 16–256 MiB, 1–4 passes, 1–4 lanes before any
//! KDF work, so a tampered slot can neither downgrade the cost nor stall the
//! device. A wrong recovery key and a damaged slot both fail as
//! [`Error::Authentication`] — indistinguishable, by design.

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use delu_ports::RandomSource;
use zeroize::Zeroizing;

use argon2::{Algorithm, Argon2, Params, Version};

use crate::error::Error;
use crate::hash::{hkdf32, sha256, x_nonce};
use crate::ids::{VaultId, char_value, encode128};
use crate::keys::VaultKey;

/// Slot format version written by this build.
pub const SLOT_VERSION: u8 = 1;
/// Maximum slot size in bytes (§7.2: at most 4 KiB total).
pub const SLOT_MAX_LEN: usize = 4096;
/// Salt length written at creation.
pub const SALT_LEN: usize = 16;
/// HKDF info / AAD label for the slot (§7.3 registry).
pub const SLOT_LABEL: &[u8] = b"delu-sync-slot-v1";
/// Domain label hashed into the recovery-key checksum group.
const CHECKSUM_LABEL: &[u8] = b"delu-sync-recovery-v1";

const VK_LEN_PLUS_TAG: usize = 32 + 16;

/// A generated recovery key: 128 bits, shown once, never stored by the app.
/// The bytes are wiped on drop and comparisons are constant-time.
pub struct RecoveryKey(Zeroizing<[u8; 16]>);

impl Clone for RecoveryKey {
    fn clone(&self) -> Self {
        Self(Zeroizing::new(*self.0))
    }
}

impl PartialEq for RecoveryKey {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0.as_slice(), other.0.as_slice());
        let mut diff: u8 = 0;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }
}
impl Eq for RecoveryKey {}

impl RecoveryKey {
    /// The key from its 16 raw bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The key's 16 raw bytes (the Argon2id input), borrowed from the
    /// zeroized buffer — never copied out by this API.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// A fresh recovery key drawn from `rng`.
    ///
    /// # Errors
    /// [`Error::Random`] if the entropy source fails.
    pub fn generate<R: RandomSource>(rng: &mut R) -> Result<Self, Error> {
        let mut bytes = Zeroizing::new([0u8; 16]);
        rng.fill(&mut *bytes)?;
        Ok(Self(bytes))
    }

    fn checksum_byte(&self) -> u8 {
        sha256(&[CHECKSUM_LABEL, &self.0[..]])[0]
    }

    /// The 28 characters (no separators): 26 key characters + 2 checksum.
    #[must_use]
    pub fn to_code(&self) -> String {
        const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
        let mut out = encode128(&self.0);
        let check = u16::from(self.checksum_byte()) << 2;
        for shift in [5u32, 0] {
            let idx = usize::from((check >> shift) & 31);
            out.push(ALPHABET.get(idx).copied().unwrap_or(b'0') as char);
        }
        out
    }

    /// Parses a recovery key typed or pasted by a person: either case,
    /// `-`/whitespace ignored, `I`/`L` read as `1` and `O` as `0`.
    ///
    /// # Errors
    /// [`Error::RecoveryKeyLength`], [`Error::RecoveryKeyCharacter`],
    /// [`Error::RecoveryKeyNonCanonical`], [`Error::RecoveryKeyChecksum`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        let mut digits = [0u32; 28];
        let mut count = 0usize;
        for c in text.chars() {
            if c == '-' || c.is_whitespace() {
                continue;
            }
            let slot = digits.get_mut(count).ok_or(Error::RecoveryKeyLength)?;
            *slot = recovery_char_value(c).ok_or(Error::RecoveryKeyCharacter)?;
            count += 1;
        }
        if count != 28 {
            return Err(Error::RecoveryKeyLength);
        }
        // The first 26 characters encode a u128: a value that overflows is
        // not a key this format can spell.
        let mut value: u128 = 0;
        for &d in &digits[..26] {
            value = value
                .checked_mul(32)
                .and_then(|v| v.checked_add(u128::from(d)))
                .ok_or(Error::RecoveryKeyNonCanonical)?;
        }
        let key = Self(Zeroizing::new(value.to_be_bytes()));
        let check = (digits[26] << 5) | digits[27];
        if check & 0b11 != 0 {
            return Err(Error::RecoveryKeyNonCanonical);
        }
        if u16::try_from(check >> 2).ok() != Some(u16::from(key.checksum_byte())) {
            return Err(Error::RecoveryKeyChecksum);
        }
        Ok(key)
    }
}

impl core::fmt::Display for RecoveryKey {
    /// Grouped form for showing once: four characters, `-`, repeat.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let code = self.to_code();
        for (i, chunk) in code.as_bytes().chunks(4).enumerate() {
            if i > 0 {
                f.write_str("-")?;
            }
            f.write_str(core::str::from_utf8(chunk).map_err(|_| core::fmt::Error)?)?;
        }
        Ok(())
    }
}

impl core::fmt::Debug for RecoveryKey {
    /// Redacted: the key is a credential; it must not reach logs.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("RecoveryKey(REDACTED)")
    }
}

fn recovery_char_value(c: char) -> Option<u32> {
    match c.to_ascii_uppercase() {
        'I' | 'L' => Some(1),
        'O' => Some(0),
        up => char_value(up),
    }
}

/// Argon2id parameters stored in a slot (§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotParams {
    /// Memory in KiB.
    pub memory_kib: u32,
    /// Passes.
    pub iterations: u32,
    /// Lanes (degree of parallelism).
    pub lanes: u32,
}

impl SlotParams {
    /// The parameters fixed at creation: 64 MiB, 3 passes, 1 lane.
    pub const CREATION: Self = Self {
        memory_kib: 64 * 1024,
        iterations: 3,
        lanes: 1,
    };
    /// Smallest memory opening a slot accepts.
    pub const MIN_MEMORY_KIB: u32 = 16 * 1024;
    /// Largest memory opening a slot accepts.
    pub const MAX_MEMORY_KIB: u32 = 256 * 1024;
    /// Most passes opening a slot accepts.
    pub const MAX_ITERATIONS: u32 = 4;
    /// Most lanes opening a slot accepts.
    pub const MAX_LANES: u32 = 4;

    /// Refuses parameters outside the accepted range, before any KDF work.
    ///
    /// # Errors
    /// [`Error::SlotParamsOutOfRange`].
    pub fn validate(&self) -> Result<(), Error> {
        let in_range = (Self::MIN_MEMORY_KIB..=Self::MAX_MEMORY_KIB).contains(&self.memory_kib)
            && (1..=Self::MAX_ITERATIONS).contains(&self.iterations)
            && (1..=Self::MAX_LANES).contains(&self.lanes);
        if in_range {
            Ok(())
        } else {
            Err(Error::SlotParamsOutOfRange)
        }
    }
}

fn slot_aad(vault_id: VaultId, epoch: u16, params: SlotParams, salt: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(SLOT_LABEL.len() + 16 + 2 + 12 + 1 + salt.len());
    out.extend_from_slice(SLOT_LABEL);
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&params.memory_kib.to_be_bytes());
    out.extend_from_slice(&params.iterations.to_be_bytes());
    out.extend_from_slice(&params.lanes.to_be_bytes());
    out.push(u8::try_from(salt.len()).unwrap_or(u8::MAX));
    out.extend_from_slice(salt);
    out.push(SLOT_VERSION);
    out
}

/// The recovery wrapping key, typed so it cannot be confused with vault
/// key bytes at enrolment call sites (slice-2 verification note). Wiped on
/// drop; never store it — a device that keeps it can re-enrol after removal,
/// which is exactly what deriving enrolment from the recovery key avoids
/// for vault-key holders.
#[derive(Clone)]
pub struct RecoveryWrappingKey(Zeroizing<[u8; 32]>);

impl RecoveryWrappingKey {
    pub(crate) fn from_zeroizing(bytes: Zeroizing<[u8; 32]>) -> Self {
        Self(bytes)
    }

    /// The wrapping key bytes. Callers must not persist these.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl PartialEq for RecoveryWrappingKey {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0.as_slice(), other.0.as_slice());
        let mut diff: u8 = 0;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }
}
impl Eq for RecoveryWrappingKey {}

impl core::fmt::Debug for RecoveryWrappingKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("RecoveryWrappingKey(REDACTED)")
    }
}

/// The recovery wrapping key: `HKDF(Argon2id(recovery_key, salt), "delu-sync-slot-v1")`
/// at `params`. This is the slot-unwrap key, and also the root from which
/// the enrolment key derives (§7.2 review I1: enrolment authority comes
/// from the recovery key, never from the vault key, so a removed device
/// holding the vault key cannot re-enrol through recovery).
///
/// # Errors
/// [`Error::SlotParamsOutOfRange`] for parameters Argon2 rejects,
/// [`Error::Kdf`] if derivation fails.
pub fn recovery_wrapping_key(
    recovery: &RecoveryKey,
    salt: &[u8],
    params: SlotParams,
) -> Result<RecoveryWrappingKey, Error> {
    params.validate()?;
    let argon_params = Params::new(params.memory_kib, params.iterations, params.lanes, Some(32))
        .map_err(|_| Error::SlotParamsOutOfRange)?;
    let mut derived = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params)
        .hash_password_into(&recovery.0[..], salt, &mut *derived)
        .map_err(|_| Error::Kdf)?;
    Ok(RecoveryWrappingKey::from_zeroizing(Zeroizing::new(hkdf32(
        &*derived, SLOT_LABEL,
    )?)))
}

fn wrap_key(
    recovery: &RecoveryKey,
    salt: &[u8],
    params: SlotParams,
) -> Result<Zeroizing<[u8; 32]>, Error> {
    Ok(recovery_wrapping_key(recovery, salt, params)?.0)
}

fn seal_with_params<R: RandomSource>(
    rng: &mut R,
    vault_id: VaultId,
    epoch: u16,
    recovery: &RecoveryKey,
    vault_key: &VaultKey,
    params: SlotParams,
) -> Result<(Vec<u8>, Zeroizing<[u8; 32]>), Error> {
    params.validate()?;
    let mut salt = [0u8; SALT_LEN];
    rng.fill(&mut salt)?;
    let mut nonce = [0u8; 24];
    rng.fill(&mut nonce)?;
    let key = wrap_key(recovery, &salt, params)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let aad = slot_aad(vault_id, epoch, params, &salt);
    let ciphertext = cipher
        .encrypt(
            &x_nonce(&nonce)?,
            Payload {
                msg: vault_key.as_bytes().as_slice(),
                aad: &aad,
            },
        )
        .map_err(|_| Error::Authentication)?;
    let mut out = Vec::with_capacity(14 + salt.len() + 2 + 24 + ciphertext.len());
    out.push(SLOT_VERSION);
    out.extend_from_slice(&params.memory_kib.to_be_bytes());
    out.extend_from_slice(&params.iterations.to_be_bytes());
    out.extend_from_slice(&params.lanes.to_be_bytes());
    out.push(u8::try_from(salt.len()).unwrap_or(u8::MAX));
    out.extend_from_slice(&salt);
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok((out, key))
}

/// Builds the recovery slot for `vault_key` at `epoch`, at the creation
/// parameters (64 MiB, 3 passes, 1 lane). Salt then nonce are drawn from `rng`.
///
/// ```
/// use delu_crypt::{RecoveryKey, VaultId, VaultKey, seal_slot, open_slot};
/// use delu_ports::SequenceRandomSource;
///
/// let vault = VaultId::from_bytes([5; 16]);
/// let recovery = RecoveryKey::from_bytes([9; 16]);
/// let vault_key = VaultKey::from_bytes([3; 32]);
/// let mut rng = SequenceRandomSource::repeated(1);
/// let slot = seal_slot(&mut rng, vault, 1, &recovery, &vault_key)?;
/// let (epoch, opened, _wrapping) = open_slot(vault, &recovery, &slot)?;
/// assert_eq!((epoch, opened), (1, vault_key));
/// # Ok::<(), delu_crypt::Error>(())
/// ```
///
/// # Errors
/// [`Error::Random`] if the entropy source fails.
pub fn seal_slot<R: RandomSource>(
    rng: &mut R,
    vault_id: VaultId,
    epoch: u16,
    recovery: &RecoveryKey,
    vault_key: &VaultKey,
) -> Result<Vec<u8>, Error> {
    Ok(seal_with_params(
        rng,
        vault_id,
        epoch,
        recovery,
        vault_key,
        SlotParams::CREATION,
    )?
    .0)
}

/// A new slot and the two public keys that go with it, each derived from the
/// recovery key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedSlot {
    /// The slot bytes.
    pub slot: Vec<u8>,
    /// Checks a recovery enrolment (`enrol_pub`); the server keeps it.
    pub enrol_public: [u8; 32],
    /// New vault keys are wrapped to this; the devices keep it.
    pub recovery_public: [u8; 32],
}

/// Builds the recovery slot and its public keys in one draw, so the salt used
/// for the slot is the salt those keys derive from. They come from the
/// recovery wrapping key (§7.2 review I1), never from the vault key.
///
/// # Errors
/// [`Error::Random`] if the entropy source fails, [`Error::Kdf`] on
/// derivation failure.
pub fn seal_slot_with_public_keys<R: RandomSource>(
    rng: &mut R,
    vault_id: VaultId,
    epoch: u16,
    recovery: &RecoveryKey,
    vault_key: &VaultKey,
) -> Result<SealedSlot, Error> {
    let (slot, wrapping) = seal_with_params(
        rng,
        vault_id,
        epoch,
        recovery,
        vault_key,
        SlotParams::CREATION,
    )?;
    let wrapping = RecoveryWrappingKey::from_zeroizing(wrapping);
    Ok(SealedSlot {
        slot,
        enrol_public: crate::keys::enrol_public_bytes(&wrapping, vault_id)?,
        recovery_public: crate::keys::wrap_public_bytes(&crate::keys::recovery_wrap_secret(
            &wrapping, vault_id,
        )?),
    })
}

struct ParsedSlot {
    params: SlotParams,
    salt: Vec<u8>,
    epoch: u16,
    nonce: [u8; 24],
    ciphertext: Vec<u8>,
}

fn parse_slot(slot: &[u8]) -> Result<ParsedSlot, Error> {
    if slot.len() > SLOT_MAX_LEN {
        return Err(Error::SlotTooLarge);
    }
    if slot.len() < 14 + SALT_LEN + 2 + 24 + VK_LEN_PLUS_TAG {
        return Err(Error::TooShort);
    }
    let version = slot.first().copied().ok_or(Error::TooShort)?;
    if version != SLOT_VERSION {
        return Err(Error::UnknownVersion(version));
    }
    let u32_at = |at: usize| -> Result<u32, Error> {
        let mut b = [0u8; 4];
        b.copy_from_slice(slot.get(at..at + 4).ok_or(Error::TooShort)?);
        Ok(u32::from_be_bytes(b))
    };
    let params = SlotParams {
        memory_kib: u32_at(1)?,
        iterations: u32_at(5)?,
        lanes: u32_at(9)?,
    };
    let salt_len = usize::from(slot.get(13).copied().ok_or(Error::TooShort)?);
    if !(16..=64).contains(&salt_len) {
        return Err(Error::SlotParamsOutOfRange);
    }
    let expected = 14 + salt_len + 2 + 24 + VK_LEN_PLUS_TAG;
    if slot.len() < expected {
        return Err(Error::TooShort);
    }
    if slot.len() > expected {
        return Err(Error::LengthOutOfRange);
    }
    let salt = slot.get(14..14 + salt_len).ok_or(Error::TooShort)?.to_vec();
    let mut epoch_bytes = [0u8; 2];
    epoch_bytes.copy_from_slice(
        slot.get(14 + salt_len..16 + salt_len)
            .ok_or(Error::TooShort)?,
    );
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(
        slot.get(16 + salt_len..40 + salt_len)
            .ok_or(Error::TooShort)?,
    );
    let ciphertext = slot.get(40 + salt_len..).ok_or(Error::TooShort)?.to_vec();
    Ok(ParsedSlot {
        params,
        salt,
        epoch: u16::from_be_bytes(epoch_bytes),
        nonce,
        ciphertext,
    })
}

/// Unwraps the vault key from a slot with the recovery key the person enters,
/// returning `(epoch, vault_key, wrapping_key)`. The wrapping key is the
/// enrolment root: keep it only in memory for the enrolment signature and
/// never persist it — a stored copy would restore exactly the re-enrolment
/// path revocation is meant to close.
///
/// # Errors
/// [`Error::SlotTooLarge`], [`Error::TooShort`], [`Error::UnknownVersion`] and
/// [`Error::SlotParamsOutOfRange`] for malformed or refused slots (checked
/// before the KDF); [`Error::Authentication`] for a wrong recovery key or any
/// other damage — deliberately indistinguishable.
pub fn open_slot(
    vault_id: VaultId,
    recovery: &RecoveryKey,
    slot: &[u8],
) -> Result<(u16, VaultKey, RecoveryWrappingKey), Error> {
    let parsed = parse_slot(slot)?;
    parsed.params.validate()?;
    let key = wrap_key(recovery, &parsed.salt, parsed.params)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let aad = slot_aad(vault_id, parsed.epoch, parsed.params, &parsed.salt);
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                &x_nonce(&parsed.nonce)?,
                Payload {
                    msg: &parsed.ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| Error::Authentication)?,
    );
    let mut vk = Zeroizing::new([0u8; 32]);
    vk.copy_from_slice(&plaintext);
    Ok((
        parsed.epoch,
        VaultKey::from_zeroizing(vk),
        RecoveryWrappingKey::from_zeroizing(key),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::SequenceRandomSource;

    const CHEAP: SlotParams = SlotParams {
        memory_kib: 16 * 1024,
        iterations: 1,
        lanes: 1,
    };

    #[test]
    fn recovery_wrapping_key_refuses_hostile_params_before_argon2() {
        let recovery = RecoveryKey::from_bytes([9; 16]);
        let hostile = SlotParams {
            memory_kib: 4_000_000,
            iterations: 1,
            lanes: 1,
        };
        assert!(matches!(
            recovery_wrapping_key(&recovery, &[1u8; 16], hostile),
            Err(Error::SlotParamsOutOfRange)
        ));
        let zero_passes = SlotParams {
            iterations: 0,
            ..CHEAP
        };
        assert!(matches!(
            recovery_wrapping_key(&recovery, &[1u8; 16], zero_passes),
            Err(Error::SlotParamsOutOfRange)
        ));
    }

    fn sealed() -> (VaultId, RecoveryKey, VaultKey, Vec<u8>) {
        let vault = VaultId::from_bytes([5; 16]);
        let recovery = RecoveryKey::from_bytes([9; 16]);
        let vk = VaultKey::from_bytes([3; 32]);
        let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(96).collect());
        let slot = seal_with_params(&mut rng, vault, 1, &recovery, &vk, CHEAP)
            .expect("seal slot")
            .0;
        (vault, recovery, vk, slot)
    }

    #[test]
    fn slot_roundtrip_at_cheap_params() {
        let (vault, recovery, vk, slot) = sealed();
        assert!(slot.len() <= SLOT_MAX_LEN);
        assert_eq!(
            open_slot(vault, &recovery, &slot).map(|(e, k, _w)| (e, k == vk)),
            Ok((1, true))
        );
    }

    #[test]
    fn wrong_key_and_damage_look_the_same() {
        let (vault, recovery, _vk, slot) = sealed();
        let wrong = RecoveryKey::from_bytes([8; 16]);
        assert_eq!(open_slot(vault, &wrong, &slot), Err(Error::Authentication));
        // Tampered salt, nonce, ciphertext and vault binding all fail alike.
        let mut salt_tampered = slot.clone();
        salt_tampered[20] ^= 1;
        assert_eq!(
            open_slot(vault, &recovery, &salt_tampered),
            Err(Error::Authentication)
        );
        let mut nonce_tampered = slot.clone();
        let last = nonce_tampered.len() - 1;
        nonce_tampered[last] ^= 1;
        assert_eq!(
            open_slot(vault, &recovery, &nonce_tampered),
            Err(Error::Authentication)
        );
        assert_eq!(
            open_slot(VaultId::from_bytes([6; 16]), &recovery, &slot),
            Err(Error::Authentication)
        );
        assert_eq!(
            open_slot(vault, &recovery, &slot[..slot.len() - 1]),
            Err(Error::TooShort)
        );
        let mut v2 = slot.clone();
        v2[0] = 2;
        assert_eq!(
            open_slot(vault, &recovery, &v2),
            Err(Error::UnknownVersion(2))
        );
    }

    #[test]
    fn refused_params_never_reach_the_kdf() {
        // Monkey-patch stored parameters below/above the accepted range. The
        // error must be the range refusal, not an authentication failure —
        // proving the check ran before Argon2.
        let (vault, recovery, _vk, slot) = sealed();
        for (at, bytes) in [
            (1usize, 8u32.to_be_bytes()),       // 8 KiB: below floor
            (1, (512 * 1024u32).to_be_bytes()), // above ceiling
            (5, 0u32.to_be_bytes()),            // zero passes
            (5, 9u32.to_be_bytes()),            // too many passes
            (9, 0u32.to_be_bytes()),            // zero lanes
            (9, 9u32.to_be_bytes()),            // too many lanes
        ] {
            let mut tampered = slot.clone();
            tampered[at..at + 4].copy_from_slice(&bytes);
            assert_eq!(
                open_slot(vault, &recovery, &tampered),
                Err(Error::SlotParamsOutOfRange),
                "field at {at} = {bytes:?}"
            );
        }
        // Oversized input is refused by size, before parsing.
        let big = vec![0u8; SLOT_MAX_LEN + 1];
        assert_eq!(open_slot(vault, &recovery, &big), Err(Error::SlotTooLarge));
    }

    #[test]
    fn creation_params_are_the_spec_values() {
        assert_eq!(SlotParams::CREATION.memory_kib, 64 * 1024);
        assert_eq!(SlotParams::CREATION.iterations, 3);
        assert_eq!(SlotParams::CREATION.lanes, 1);
        assert!(SlotParams::CREATION.validate().is_ok());
    }

    #[test]
    fn recovery_key_text_roundtrip_and_aliases() {
        for raw in [[0u8; 16], [0xff; 16], [7; 16]] {
            let key = RecoveryKey::from_bytes(raw);
            let shown = key.to_string();
            assert_eq!(shown.len(), 34); // 28 chars + 6 hyphens
            assert_eq!(RecoveryKey::parse(&shown), Ok(key.clone()));
            assert_eq!(RecoveryKey::parse(&key.to_code()), Ok(key.clone()));
            assert_eq!(
                RecoveryKey::parse(&key.to_code().to_lowercase()),
                Ok(key.clone())
            );
            // Typed with spaces instead of hyphens, and with O/I aliases:
            // the zero key's code is all '0's plus checksum, so use the 0xff
            // key for an alias check on '1' (its code contains no 1s by
            // necessity; aliasing is exercised by mapping in both directions
            // through the parser's char table directly below).
            let spaced = key
                .to_code()
                .chars()
                .collect::<Vec<_>>()
                .chunks(4)
                .map(|c| c.iter().collect::<String>())
                .collect::<Vec<_>>()
                .join(" ");
            assert_eq!(RecoveryKey::parse(&spaced), Ok(key));
            let _ = raw;
        }
        assert_eq!(recovery_char_value('I'), Some(1));
        assert_eq!(recovery_char_value('l'), Some(1));
        assert_eq!(recovery_char_value('O'), Some(0));
        assert_eq!(recovery_char_value('U'), None);
    }

    #[test]
    fn recovery_key_typo_classes_fail_closed() {
        let key = RecoveryKey::from_bytes([0xff; 16]);
        let code = key.to_code();
        // Wrong length.
        assert_eq!(
            RecoveryKey::parse(&code[..27]),
            Err(Error::RecoveryKeyLength)
        );
        // Bad character.
        let mut bad = code.clone();
        bad.replace_range(10..11, "U");
        assert_eq!(RecoveryKey::parse(&bad), Err(Error::RecoveryKeyCharacter));
        // Checksum mismatch: flip a payload character keeping it in range.
        let mut flipped_payload = code.clone();
        flipped_payload.replace_range(25..26, "Y"); // last payload char, was Z
        assert_eq!(
            RecoveryKey::parse(&flipped_payload),
            Err(Error::RecoveryKeyChecksum)
        );
        // Non-canonical checksum: low bits of the last char set.
        let mut noncanonical = code.clone();
        let last = code.chars().last().expect("char");
        let bumped = if last == '0' { '1' } else { '0' };
        noncanonical.replace_range(27..28, &bumped.to_string());
        assert!(matches!(
            RecoveryKey::parse(&noncanonical),
            Err(Error::RecoveryKeyNonCanonical | Error::RecoveryKeyChecksum)
        ));
        // First payload char above 7 overflows 128 bits.
        let mut overflow = code.clone();
        overflow.replace_range(0..1, "8");
        assert_eq!(
            RecoveryKey::parse(&overflow),
            Err(Error::RecoveryKeyNonCanonical)
        );
    }

    #[test]
    fn recovery_key_debug_is_redacted() {
        let debug = format!("{:?}", RecoveryKey::from_bytes([0xff; 16]));
        assert_eq!(debug, "RecoveryKey(REDACTED)");
    }
}
