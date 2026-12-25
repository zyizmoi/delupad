//! Keys: the vault key, device key pairs, fingerprints and the enrolment key (§7.2).
//!
//! Three kinds of key plus the recovery key (see `slot`): the device Ed25519
//! signing key and X25519 wrap key live in the platform secret store; the
//! 256-bit vault key lives only wrapped, or in process memory after an unwrap.
//! Nothing here reads the OS RNG, the clock or the filesystem: seeds arrive
//! from a caller-supplied [`RandomSource`](delu_ports::RandomSource).

use core::fmt;

use delu_ports::RandomSource;
use ed25519_dalek::Signer;
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};
use x25519_dalek::{PublicKey as XPublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::error::Error;
use crate::hash::{b64_decode, b64_encode, hkdf32, sha256};
use crate::ids::VaultId;

/// HKDF info label for the enrolment key (§7.2).
pub const ENROL_LABEL: &[u8] = b"delu-enrol-v1";

/// HKDF info label for the recovery key pair (§7.2).
pub const RECOVERY_WRAP_LABEL: &[u8] = b"delu-sync-recovery-wrap-v1";

/// The vault key `VK`: 256 bits of randomness, one per key epoch (§7.2).
///
/// The key is zeroized on drop and never shown by `Debug`.
pub struct VaultKey(Zeroizing<[u8; 32]>);

impl VaultKey {
    /// The key from its 32 raw bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The key from a zeroized buffer, taking ownership so the copy is wiped
    /// with the key itself (review N3).
    #[must_use]
    pub fn from_zeroizing(bytes: Zeroizing<[u8; 32]>) -> Self {
        Self(bytes)
    }

    /// The key's 32 raw bytes. Callers must not log or persist these in the clear.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// A fresh vault key drawn from `rng`.
    ///
    /// # Errors
    /// [`Error::Random`] if the entropy source fails.
    pub fn generate<R: RandomSource>(rng: &mut R) -> Result<Self, Error> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        rng.fill(&mut *bytes)?;
        Ok(Self(bytes))
    }

    /// Derives a named 32-byte subkey: `HKDF-SHA256(VK, info)`.
    ///
    /// # Errors
    /// [`Error::Kdf`] if the derivation fails (an internal-lengths error).
    pub(crate) fn derive(&self, info: &[u8]) -> Result<[u8; 32], Error> {
        hkdf32(self.0.as_slice(), info)
    }
}

impl Clone for VaultKey {
    fn clone(&self) -> Self {
        Self(Zeroizing::new(*self.0))
    }
}

impl fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VaultKey(REDACTED)")
    }
}

impl PartialEq for VaultKey {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.0.as_slice(), other.0.as_slice());
        let mut diff: u8 = 0;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }
}
impl Eq for VaultKey {}

/// A fresh device Ed25519 signing key from a seed drawn from `rng`.
///
/// # Errors
/// [`Error::Random`] if the entropy source fails.
pub fn generate_signing_key<R: RandomSource>(rng: &mut R) -> Result<SigningKey, Error> {
    let seed = draw32(rng)?;
    Ok(SigningKey::from_bytes(&seed))
}

/// A fresh device X25519 wrap secret from bytes drawn from `rng`.
///
/// # Errors
/// [`Error::Random`] if the entropy source fails.
pub fn generate_wrap_secret<R: RandomSource>(rng: &mut R) -> Result<StaticSecret, Error> {
    Ok(StaticSecret::from(*draw32(rng)?))
}

fn draw32<R: RandomSource>(rng: &mut R) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    rng.fill(&mut *bytes)?;
    Ok(bytes)
}

/// The public half of an Ed25519 signing key.
#[must_use]
pub fn signing_public_bytes(key: &SigningKey) -> [u8; 32] {
    key.verifying_key().to_bytes()
}

/// Signs `message` and returns the 64-byte signature.
#[must_use]
pub fn sign_bytes(key: &SigningKey, message: &[u8]) -> [u8; 64] {
    key.sign(message).to_bytes()
}

/// Verifies a 64-byte Ed25519 signature (strictly: canonical `A` and `R`).
///
/// # Errors
/// [`Error::BadPublicKey`] for a public key that is not a valid point,
/// [`Error::BadSignature`] if the signature does not verify.
pub fn verify_bytes(public: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> Result<(), Error> {
    let key = VerifyingKey::from_bytes(public).map_err(|_| Error::BadPublicKey)?;
    let sig = Signature::from_bytes(signature);
    key.verify_strict(message, &sig)
        .map_err(|_| Error::BadSignature)
}

/// The public half of an X25519 wrap secret.
#[must_use]
pub fn wrap_public_bytes(secret: &StaticSecret) -> [u8; 32] {
    XPublicKey::from(secret).to_bytes()
}

/// X25519 between `secret` and a peer's public bytes. The result is wiped
/// on drop; callers derive from it immediately and do not persist it.
///
/// # Errors
/// [`Error::BadSharedSecret`] if the shared secret is all zeroes (the peer
/// sent a low-order point).
pub fn x25519_shared(
    secret: &StaticSecret,
    peer_public: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, Error> {
    let shared = secret.diffie_hellman(&XPublicKey::from(*peer_public));
    let bytes = Zeroizing::new(shared.to_bytes());
    if bytes.iter().all(|&b| b == 0) {
        return Err(Error::BadSharedSecret);
    }
    Ok(bytes)
}

/// A device fingerprint: `SHA-256(ed_pub)[0..16]` (§7.5).
#[must_use]
pub fn device_fingerprint(public: &[u8; 32]) -> [u8; 16] {
    let digest = sha256(&[public]);
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

/// The fingerprint as header text: base64url without padding (22 characters).
#[must_use]
pub fn device_fingerprint_text(public: &[u8; 32]) -> String {
    b64_encode(&device_fingerprint(public))
}

/// Parses fingerprint header text back to 16 bytes.
///
/// # Errors
/// [`Error::IdLength`] or [`Error::IdCharacter`] for malformed text.
pub fn parse_fingerprint_text(text: &str) -> Result<[u8; 16], Error> {
    if text.len() != 22 {
        return Err(Error::IdLength);
    }
    let decoded = b64_decode(text).map_err(|_| Error::IdCharacter)?;
    let mut out = [0u8; 16];
    if decoded.len() != 16 {
        return Err(Error::IdLength);
    }
    out.copy_from_slice(&decoded);
    Ok(out)
}

/// The enrolment signing key derived from the recovery wrapping key:
/// `HKDF(wrapping_key, "delu-enrol-v1" || vault_id)` seeds an Ed25519
/// keypair (§7.2, slice-2 review I1). Only its public half is stored on
/// the server; recovery enrols by signing a challenge with the private
/// half, which only a client holding the recovery key can derive — a
/// removed device holding the vault key cannot, so revocation holds.
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails (an internal-lengths error).
pub fn enrol_signing_key(
    wrapping_key: &crate::slot::RecoveryWrappingKey,
    vault_id: VaultId,
) -> Result<SigningKey, Error> {
    let mut info = Vec::with_capacity(ENROL_LABEL.len() + 16);
    info.extend_from_slice(ENROL_LABEL);
    info.extend_from_slice(&vault_id.as_bytes());
    let seed = Zeroizing::new(hkdf32(wrapping_key.as_bytes(), &info)?);
    Ok(SigningKey::from_bytes(&seed))
}

/// The enrolment public key for a recovery wrapping key (`enrol_pub`, §7.2).
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails (an internal-lengths error).
pub fn enrol_public_bytes(
    wrapping_key: &crate::slot::RecoveryWrappingKey,
    vault_id: VaultId,
) -> Result<[u8; 32], Error> {
    Ok(signing_public_bytes(&enrol_signing_key(
        wrapping_key,
        vault_id,
    )?))
}

/// The recovery X25519 secret for a recovery wrapping key. Devices keep its
/// public half only, so that a new vault key can be wrapped to whoever holds
/// the recovery key without the key being typed again (§7.2).
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails (an internal-lengths error).
pub fn recovery_wrap_secret(
    wrapping_key: &crate::slot::RecoveryWrappingKey,
    vault_id: VaultId,
) -> Result<StaticSecret, Error> {
    let mut info = Vec::with_capacity(RECOVERY_WRAP_LABEL.len() + 16);
    info.extend_from_slice(RECOVERY_WRAP_LABEL);
    info.extend_from_slice(&vault_id.as_bytes());
    let seed = Zeroizing::new(hkdf32(wrapping_key.as_bytes(), &info)?);
    Ok(StaticSecret::from(*seed))
}

/// Domain label of the message that recovers a vault.
const RECOVER_LABEL: &[u8] = b"delu-recover-v1";

/// Domain label of the message that deletes a vault with the recovery key.
const RECOVERY_DELETE_LABEL: &[u8] = b"delu-recovery-delete-v1";

/// Domain label of the message that keeps a vault being deleted.
const RECOVERY_CANCEL_LABEL: &[u8] = b"delu-recovery-cancel-v1";

/// What the recovery key signs to sign a device in and every device not named
/// in `keep` out (§7.2): `"delu-recover-v1" || vault_id || challenge || ed_pub
/// || x25519_pub || keep`, one 16-byte fingerprint after another. The challenge
/// is exactly 32 bytes, issued by the server (§7.5).
#[must_use]
pub fn recover_message(
    vault_id: VaultId,
    challenge: &[u8; 32],
    ed_pub: &[u8; 32],
    x25519_pub: &[u8; 32],
    keep: &[[u8; 16]],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(RECOVER_LABEL.len() + 16 + 96 + keep.len() * 16);
    out.extend_from_slice(RECOVER_LABEL);
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(challenge);
    out.extend_from_slice(ed_pub);
    out.extend_from_slice(x25519_pub);
    for fingerprint in keep {
        out.extend_from_slice(fingerprint);
    }
    out
}

/// Signs a [`recover_message`] with the enrolment key derived from the recovery
/// wrapping key.
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails.
pub fn sign_recover(
    wrapping_key: &crate::slot::RecoveryWrappingKey,
    vault_id: VaultId,
    challenge: &[u8; 32],
    ed_pub: &[u8; 32],
    x25519_pub: &[u8; 32],
    keep: &[[u8; 16]],
) -> Result<[u8; 64], Error> {
    let key = enrol_signing_key(wrapping_key, vault_id)?;
    Ok(sign_bytes(
        &key,
        &recover_message(vault_id, challenge, ed_pub, x25519_pub, keep),
    ))
}

/// Verifies a recovery signature against `enrol_pub`, rebuilding the message
/// internally so callers cannot concatenate their own way.
///
/// # Errors
/// [`Error::BadPublicKey`] or [`Error::BadSignature`].
pub fn verify_recover(
    vault_id: VaultId,
    enrol_public: &[u8; 32],
    challenge: &[u8; 32],
    ed_pub: &[u8; 32],
    x25519_pub: &[u8; 32],
    keep: &[[u8; 16]],
    signature: &[u8; 64],
) -> Result<(), Error> {
    verify_bytes(
        enrol_public,
        &recover_message(vault_id, challenge, ed_pub, x25519_pub, keep),
        signature,
    )
}

/// `label || vault_id || challenge`.
fn challenge_message(label: &[u8], vault_id: VaultId, challenge: &[u8; 32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(label.len() + 16 + 32);
    out.extend_from_slice(label);
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(challenge);
    out
}

fn recovery_delete_message(vault_id: VaultId, challenge: &[u8; 32]) -> Vec<u8> {
    challenge_message(RECOVERY_DELETE_LABEL, vault_id, challenge)
}

/// Signs the request that takes a deletion back with the recovery key (§7.2),
/// signing no device out: `"delu-recovery-cancel-v1" || vault_id || challenge`.
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails.
pub fn sign_recovery_cancel(
    wrapping_key: &crate::slot::RecoveryWrappingKey,
    vault_id: VaultId,
    challenge: &[u8; 32],
) -> Result<[u8; 64], Error> {
    let key = enrol_signing_key(wrapping_key, vault_id)?;
    Ok(sign_bytes(
        &key,
        &challenge_message(RECOVERY_CANCEL_LABEL, vault_id, challenge),
    ))
}

/// Verifies a [`sign_recovery_cancel`] signature against `enrol_pub`.
///
/// # Errors
/// [`Error::BadPublicKey`] or [`Error::BadSignature`].
pub fn verify_recovery_cancel(
    vault_id: VaultId,
    enrol_public: &[u8; 32],
    challenge: &[u8; 32],
    signature: &[u8; 64],
) -> Result<(), Error> {
    verify_bytes(
        enrol_public,
        &challenge_message(RECOVERY_CANCEL_LABEL, vault_id, challenge),
        signature,
    )
}

/// Signs the request that deletes a vault with the recovery key (§7.2):
/// `"delu-recovery-delete-v1" || vault_id || challenge`.
///
/// # Errors
/// [`Error::Kdf`] if the derivation fails.
pub fn sign_recovery_delete(
    wrapping_key: &crate::slot::RecoveryWrappingKey,
    vault_id: VaultId,
    challenge: &[u8; 32],
) -> Result<[u8; 64], Error> {
    let key = enrol_signing_key(wrapping_key, vault_id)?;
    Ok(sign_bytes(
        &key,
        &recovery_delete_message(vault_id, challenge),
    ))
}

/// Verifies a [`sign_recovery_delete`] signature against `enrol_pub`.
///
/// # Errors
/// [`Error::BadPublicKey`] or [`Error::BadSignature`].
pub fn verify_recovery_delete(
    vault_id: VaultId,
    enrol_public: &[u8; 32],
    challenge: &[u8; 32],
    signature: &[u8; 64],
) -> Result<(), Error> {
    verify_bytes(
        enrol_public,
        &recovery_delete_message(vault_id, challenge),
        signature,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::SequenceRandomSource;

    #[test]
    fn device_keypair_roundtrip() {
        let mut rng = SequenceRandomSource::repeated(7);
        let signing = generate_signing_key(&mut rng).expect("seed");
        let public = signing_public_bytes(&signing);
        let sig = sign_bytes(&signing, b"hello");
        assert_eq!(verify_bytes(&public, b"hello", &sig), Ok(()));
        assert_eq!(
            verify_bytes(&public, b"other", &sig),
            Err(Error::BadSignature)
        );
        let mut bad = sig;
        bad[0] ^= 1;
        assert_eq!(
            verify_bytes(&public, b"hello", &bad),
            Err(Error::BadSignature)
        );
        // A public key of all zeroes is not a valid verifying key here; either
        // it parses and verification fails, or it is refused as a bad key.
        assert!(verify_bytes(&[0u8; 32], b"hello", &sig).is_err());
    }

    #[test]
    fn x25519_agrees_both_ways() {
        let mut rng = SequenceRandomSource::new((1u8..=64).collect::<Vec<u8>>());
        let a = generate_wrap_secret(&mut rng).expect("a");
        let b = generate_wrap_secret(&mut rng).expect("b");
        assert_eq!(
            x25519_shared(&a, &wrap_public_bytes(&b)),
            x25519_shared(&b, &wrap_public_bytes(&a))
        );
        // The all-zero public key is low-order: a zero shared secret is refused.
        assert_eq!(x25519_shared(&a, &[0u8; 32]), Err(Error::BadSharedSecret));
    }

    #[test]
    fn fingerprint_text_roundtrip() {
        let public = [9u8; 32];
        let text = device_fingerprint_text(&public);
        assert_eq!(text.len(), 22);
        assert!(!text.contains('='));
        assert_eq!(
            parse_fingerprint_text(&text),
            Ok(device_fingerprint(&public))
        );
        assert_eq!(parse_fingerprint_text("short"), Err(Error::IdLength));
        assert_eq!(
            parse_fingerprint_text(&"!".repeat(22)),
            Err(Error::IdCharacter)
        );
    }

    #[test]
    fn enrolment_key_is_stable_and_recovery_bound() {
        use crate::slot::{RecoveryKey, SlotParams, recovery_wrapping_key};
        let cheap = SlotParams {
            memory_kib: 16 * 1024,
            iterations: 1,
            lanes: 1,
        };
        let recovery = RecoveryKey::from_bytes([9; 16]);
        let salt = [0u8; 16];
        let wrapping = recovery_wrapping_key(&recovery, &salt, cheap).expect("wrapping");
        let vault = VaultId::from_bytes([1; 16]);
        let challenge = [9u8; 32];
        let (ed, x) = ([0xA1u8; 32], [0xB2u8; 32]);
        let pubkey = enrol_public_bytes(&wrapping, vault).expect("enrol pub");
        let keep = [[4u8; 16], [6u8; 16]];
        let sig = sign_recover(&wrapping, vault, &challenge, &ed, &x, &keep).expect("sign");
        let check =
            |vault, challenge: &[u8; 32], ed: &[u8; 32], x: &[u8; 32], keep: &[[u8; 16]]| {
                verify_recover(vault, &pubkey, challenge, ed, x, keep, &sig)
            };
        assert_eq!(check(vault, &challenge, &ed, &x, &keep), Ok(()));
        // Wrong challenge, wrong vault, swapped device keys and another list of
        // kept devices all fail.
        let refused = Err(Error::BadSignature);
        assert_eq!(check(vault, &[8u8; 32], &ed, &x, &keep), refused);
        let other = VaultId::from_bytes([2; 16]);
        assert_eq!(check(other, &challenge, &ed, &x, &keep), refused);
        assert_eq!(check(vault, &challenge, &x, &ed, &keep), refused);
        assert_eq!(check(vault, &challenge, &ed, &x, &keep[..1]), refused);
        assert_eq!(check(vault, &challenge, &ed, &x, &[]), refused);
        // A signature to delete does not sign a device in, nor the reverse.
        let delete = sign_recovery_delete(&wrapping, vault, &challenge).expect("sign");
        assert_eq!(
            verify_recovery_delete(vault, &pubkey, &challenge, &delete),
            Ok(())
        );
        assert_eq!(
            verify_recover(vault, &pubkey, &challenge, &ed, &x, &[], &delete),
            refused
        );
        assert_eq!(
            verify_recovery_delete(vault, &pubkey, &challenge, &sig),
            refused
        );
        // A signature to keep the copy is not one to delete it, nor the reverse.
        let cancel = sign_recovery_cancel(&wrapping, vault, &challenge).expect("sign");
        assert_eq!(
            verify_recovery_cancel(vault, &pubkey, &challenge, &cancel),
            Ok(())
        );
        assert_eq!(
            verify_recovery_delete(vault, &pubkey, &challenge, &cancel),
            refused
        );
        assert_eq!(
            verify_recovery_cancel(vault, &pubkey, &challenge, &delete),
            refused
        );
        // A different recovery key (or salt) derives a different enrolment key:
        // holding the vault key alone no longer suffices to re-enrol (I1).
        let other_recovery = RecoveryKey::from_bytes([8; 16]);
        let other_wrapping =
            recovery_wrapping_key(&other_recovery, &salt, cheap).expect("wrapping");
        assert_ne!(enrol_public_bytes(&other_wrapping, vault), Ok(pubkey));
        let other_salt_wrapping =
            recovery_wrapping_key(&recovery, &[1u8; 16], cheap).expect("wrapping");
        assert_ne!(enrol_public_bytes(&other_salt_wrapping, vault), Ok(pubkey));
    }

    #[test]
    fn vault_key_debug_hides_bytes() {
        let debug = format!("{:?}", VaultKey::from_bytes([0xAB; 32]));
        assert_eq!(debug, "VaultKey(REDACTED)");
        assert!(!debug.contains("171"));
    }
}
