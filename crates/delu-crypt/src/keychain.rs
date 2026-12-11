//! The key chain for rotation (§7.2, format fixed now, screens later).
//!
//! Each epoch stores the previous vault key encrypted under the new one, so
//! the current key opens every epoch: a device that joins or recovers after
//! a rotation can still read blobs sealed under older keys. A chain link is
//! `version u8 | epoch u16 BE | nonce 24 B | ciphertext(prev VK + tag)`,
//! where `epoch` is the *new* key's epoch (the key that sealed the link) and
//! the subkey is `HKDF(new VK, "delu-sync-keychain-v1" || epoch_be)` with AAD
//! `label || vault_id || epoch_be`.
//!
//! Rotation wraps the new vault key to roster device keys only (§7.2: wraps
//! go to roster keys inside the encrypted manifests, never to a server-side
//! device list a hostile server could extend). The wrap is sender-
//! authenticated (review C1): the rotating device signs it, and
//! [`adopt_rotated_key`] verifies the signature against the trusted roster
//! and chain continuity before adopting anything — there is deliberately no
//! unauthenticated unwrap entry point.

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use delu_ports::RandomSource;
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use crate::error::Error;
use crate::hash::{hkdf32, x_nonce};
use crate::ids::VaultId;
use crate::keys::{VaultKey, generate_wrap_secret, x25519_shared};
use ed25519_dalek::SigningKey;

use crate::keys::{sign_bytes, signing_public_bytes, verify_bytes};

/// Link format version written by this build.
pub const KEYCHAIN_VERSION: u8 = 1;
/// HKDF info / AAD label for chain links and rotation wraps (§7.3 registry).
pub const KEYCHAIN_LABEL: &[u8] = b"delu-sync-keychain-v1";
const LINK_LEN: usize = 1 + 2 + 24 + 32 + 16;
/// Rotation-wrap format version written by this build.
pub const ROTATION_WRAP_VERSION: u8 = 1;
const ROTATION_WRAP_LEN: usize = 1 + 32 + 32 + 24 + 50 + 64;

/// One link of the key chain: the epoch `e-1` vault key sealed under epoch `e`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChainLink {
    epoch: u16,
    sealed: Vec<u8>,
}

impl KeyChainLink {
    /// The epoch of the key that sealed this link (the newer epoch).
    #[must_use]
    pub const fn epoch(&self) -> u16 {
        self.epoch
    }

    /// The sealed link bytes (`version | epoch | nonce | ciphertext`).
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.sealed
    }

    /// Parses sealed link bytes.
    ///
    /// # Errors
    /// [`Error::TooShort`] or [`Error::LengthOutOfRange`] for the wrong size,
    /// [`Error::UnknownVersion`] for a version this build does not know.
    pub fn parse(bytes: Vec<u8>) -> Result<Self, Error> {
        if bytes.len() < LINK_LEN {
            return Err(Error::TooShort);
        }
        if bytes.len() > LINK_LEN {
            return Err(Error::LengthOutOfRange);
        }
        let version = bytes.first().copied().ok_or(Error::TooShort)?;
        if version != KEYCHAIN_VERSION {
            return Err(Error::UnknownVersion(version));
        }
        let mut epoch_bytes = [0u8; 2];
        epoch_bytes.copy_from_slice(bytes.get(1..3).ok_or(Error::TooShort)?);
        Ok(Self {
            epoch: u16::from_be_bytes(epoch_bytes),
            sealed: bytes,
        })
    }
}

fn link_subkey(new_key: &VaultKey, epoch: u16) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut info = Vec::with_capacity(KEYCHAIN_LABEL.len() + 2);
    info.extend_from_slice(KEYCHAIN_LABEL);
    info.extend_from_slice(&epoch.to_be_bytes());
    Ok(Zeroizing::new(new_key.derive(&info)?))
}

fn link_aad(vault_id: VaultId, epoch: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(KEYCHAIN_LABEL.len() + 16 + 2);
    out.extend_from_slice(KEYCHAIN_LABEL);
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.push(KEYCHAIN_VERSION);
    out
}

/// Seals `prev_key` under `new_key` as the chain link for `new_epoch`.
///
/// # Errors
/// [`Error::Random`] if the entropy source fails.
pub fn seal_key_chain_link<R: RandomSource>(
    rng: &mut R,
    new_key: &VaultKey,
    new_epoch: u16,
    prev_key: &VaultKey,
    vault_id: VaultId,
) -> Result<KeyChainLink, Error> {
    let mut nonce = [0u8; 24];
    rng.fill(&mut nonce)?;
    let key = link_subkey(new_key, new_epoch)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let aad = link_aad(vault_id, new_epoch);
    let ciphertext = cipher
        .encrypt(
            &x_nonce(&nonce)?,
            Payload {
                msg: prev_key.as_bytes().as_slice(),
                aad: &aad,
            },
        )
        .map_err(|_| Error::Authentication)?;
    let mut sealed = Vec::with_capacity(LINK_LEN);
    sealed.push(KEYCHAIN_VERSION);
    sealed.extend_from_slice(&new_epoch.to_be_bytes());
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&ciphertext);
    Ok(KeyChainLink {
        epoch: new_epoch,
        sealed,
    })
}

/// Opens one link with the newer epoch's key, returning the previous key.
///
/// # Errors
/// [`Error::Authentication`] for a wrong key, wrong vault or tampered bytes.
pub fn open_key_chain_link(
    new_key: &VaultKey,
    new_epoch: u16,
    link: &KeyChainLink,
    vault_id: VaultId,
) -> Result<VaultKey, Error> {
    if link.epoch != new_epoch {
        return Err(Error::Authentication);
    }
    let key = link_subkey(new_key, new_epoch)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let aad = link_aad(vault_id, new_epoch);
    let nonce = link.sealed.get(3..27).ok_or(Error::TooShort)?;
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                &x_nonce(nonce)?,
                Payload {
                    msg: &link.sealed[27..],
                    aad: &aad,
                },
            )
            .map_err(|_| Error::Authentication)?,
    );
    let mut prev = Zeroizing::new([0u8; 32]);
    prev.copy_from_slice(&plaintext);
    Ok(VaultKey::from_zeroizing(prev))
}

/// Walks the chain backwards from `current` at `current_epoch` to `target_epoch`.
///
/// # Errors
/// [`Error::DuplicateChainLink`] when two links claim one epoch,
/// [`Error::MissingChainLink`] when a needed link is absent (or the target is
/// ahead of the current epoch), [`Error::Authentication`] for a bad link.
pub fn open_vault_key_at_epoch(
    current: &VaultKey,
    current_epoch: u16,
    links: &[KeyChainLink],
    vault_id: VaultId,
    target_epoch: u16,
) -> Result<VaultKey, Error> {
    let mut epochs: Vec<u16> = links.iter().map(KeyChainLink::epoch).collect();
    epochs.sort_unstable();
    if epochs.windows(2).any(|pair| pair.first() == pair.get(1)) {
        let dup = epochs
            .windows(2)
            .find_map(|pair| {
                if pair.first() == pair.get(1) {
                    pair.first().copied()
                } else {
                    None
                }
            })
            .unwrap_or(current_epoch);
        return Err(Error::DuplicateChainLink { epoch: dup });
    }
    if target_epoch > current_epoch {
        return Err(Error::MissingChainLink {
            epoch: target_epoch,
        });
    }
    let mut key = current.clone();
    let mut epoch = current_epoch;
    while epoch > target_epoch {
        let link = links
            .iter()
            .find(|link| link.epoch == epoch)
            .ok_or(Error::MissingChainLink { epoch })?;
        key = open_key_chain_link(&key, epoch, link, vault_id)?;
        epoch = epoch.saturating_sub(1);
    }
    Ok(key)
}

fn rotation_signature_message(
    vault_id: VaultId,
    epoch: u16,
    recipient_public: &[u8; 32],
    prefix: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(KEYCHAIN_LABEL.len() + 16 + 2 + 32 + prefix.len());
    out.extend_from_slice(KEYCHAIN_LABEL);
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(recipient_public);
    out.extend_from_slice(prefix);
    out
}

/// Wraps `vault_key` (at `epoch`) to a roster device's X25519 public key for
/// rotation delivery (§7.2), signed by the rotating device. Bytes (203):
/// `version u8(1) | rotator_ed(32) | eph_pub(32) | nonce(24) | ct(epoch||VK) | sig(64)`,
/// the signature over `label || vault || epoch || recipient_x_pub || prefix`.
/// The ephemeral secret is drawn from `rng` per wrap and discarded.
///
/// # Errors
/// [`Error::Random`] if the entropy source fails, [`Error::BadSharedSecret`]
/// for a low-order recipient key.
pub fn wrap_vault_key<R: RandomSource>(
    rng: &mut R,
    rotator: &SigningKey,
    recipient_public: &[u8; 32],
    vault_key: &VaultKey,
    epoch: u16,
    vault_id: VaultId,
) -> Result<Vec<u8>, Error> {
    let ephemeral = generate_wrap_secret(rng)?;
    let shared = x25519_shared(&ephemeral, recipient_public)?;
    let mut info = Vec::with_capacity(KEYCHAIN_LABEL.len() + 16);
    info.extend_from_slice(KEYCHAIN_LABEL);
    info.extend_from_slice(&vault_id.as_bytes());
    let key = Zeroizing::new(hkdf32(&*shared, &info)?);
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let mut nonce = [0u8; 24];
    rng.fill(&mut nonce)?;
    let eph_pub = crate::keys::wrap_public_bytes(&ephemeral);
    let mut aad = Vec::with_capacity(KEYCHAIN_LABEL.len() + 16 + 32);
    aad.extend_from_slice(KEYCHAIN_LABEL);
    aad.extend_from_slice(&vault_id.as_bytes());
    aad.extend_from_slice(&eph_pub);
    let mut payload = Zeroizing::new(Vec::with_capacity(34));
    payload.extend_from_slice(&epoch.to_be_bytes());
    payload.extend_from_slice(vault_key.as_bytes().as_slice());
    let ciphertext = cipher
        .encrypt(
            &x_nonce(&nonce)?,
            Payload {
                msg: &payload,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Authentication)?;
    let mut prefix = Vec::with_capacity(ROTATION_WRAP_LEN - 64);
    prefix.push(ROTATION_WRAP_VERSION);
    prefix.extend_from_slice(&signing_public_bytes(rotator));
    prefix.extend_from_slice(&eph_pub);
    prefix.extend_from_slice(&nonce);
    prefix.extend_from_slice(&ciphertext);
    let signature = sign_bytes(
        rotator,
        &rotation_signature_message(vault_id, epoch, recipient_public, &prefix),
    );
    prefix.extend_from_slice(&signature);
    Ok(prefix)
}

/// Adopts a rotated vault key from a sender-authenticated wrap (review C1),
/// in one step so a caller cannot skip a check:
///
/// 1. the embedded rotator key must be in `roster_ed_pubs` (the trusted
///    roster from the last manifest authenticated under the old key) and
///    the signature must verify strictly over the message binding vault,
///    expected epoch, this device's public key and the whole prefix;
/// 2. the wrap unwraps under this device's X25519 secret to `expected_epoch`;
/// 3. continuity: `chain_link` (for `expected_epoch`) must open under the
///    new key to `current_key`, the key the device already holds. Continuity
///    alone is not enough — a removed device knows the old key — which is
///    why step 1 also requires a roster signer.
///
/// # Errors
/// [`Error::TooShort`]/[`Error::LengthOutOfRange`]/[`Error::UnknownVersion`]
/// for a malformed wrap, [`Error::BadSignature`] for an untrusted or forged
/// rotator, [`Error::Authentication`] for a wrong recipient, epoch or
/// continuity failure, [`Error::BadSharedSecret`] for a low-order ephemeral.
#[allow(clippy::too_many_arguments)]
pub fn adopt_rotated_key(
    recipient_secret: &StaticSecret,
    vault_id: VaultId,
    expected_epoch: u16,
    roster_ed_pubs: &[[u8; 32]],
    current_key: &VaultKey,
    chain_link: &KeyChainLink,
    wrapped: &[u8],
) -> Result<VaultKey, Error> {
    if wrapped.len() < ROTATION_WRAP_LEN {
        return Err(Error::TooShort);
    }
    if wrapped.len() > ROTATION_WRAP_LEN {
        return Err(Error::LengthOutOfRange);
    }
    let version = wrapped.first().copied().ok_or(Error::TooShort)?;
    if version != ROTATION_WRAP_VERSION {
        return Err(Error::UnknownVersion(version));
    }
    let prefix = wrapped
        .get(..ROTATION_WRAP_LEN - 64)
        .ok_or(Error::TooShort)?;
    let mut rotator_pub = [0u8; 32];
    rotator_pub.copy_from_slice(prefix.get(1..33).ok_or(Error::TooShort)?);
    if !roster_ed_pubs.iter().any(|pubkey| pubkey == &rotator_pub) {
        return Err(Error::BadSignature);
    }
    let recipient_public = crate::keys::wrap_public_bytes(recipient_secret);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(
        wrapped
            .get(ROTATION_WRAP_LEN - 64..)
            .ok_or(Error::TooShort)?,
    );
    verify_bytes(
        &rotator_pub,
        &rotation_signature_message(vault_id, expected_epoch, &recipient_public, prefix),
        &signature,
    )?;
    let mut eph_pub = [0u8; 32];
    eph_pub.copy_from_slice(prefix.get(33..65).ok_or(Error::TooShort)?);
    let shared = x25519_shared(recipient_secret, &eph_pub)?;
    let mut info = Vec::with_capacity(KEYCHAIN_LABEL.len() + 16);
    info.extend_from_slice(KEYCHAIN_LABEL);
    info.extend_from_slice(&vault_id.as_bytes());
    let key = Zeroizing::new(hkdf32(&*shared, &info)?);
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Kdf)?;
    let mut aad = Vec::with_capacity(KEYCHAIN_LABEL.len() + 16 + 32);
    aad.extend_from_slice(KEYCHAIN_LABEL);
    aad.extend_from_slice(&vault_id.as_bytes());
    aad.extend_from_slice(&eph_pub);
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
    let mut epoch_bytes = [0u8; 2];
    epoch_bytes.copy_from_slice(plaintext.get(..2).ok_or(Error::TooShort)?);
    if u16::from_be_bytes(epoch_bytes) != expected_epoch {
        return Err(Error::Authentication);
    }
    let mut vk = Zeroizing::new([0u8; 32]);
    vk.copy_from_slice(plaintext.get(2..).ok_or(Error::TooShort)?);
    let new_key = VaultKey::from_zeroizing(vk);
    let previous = open_key_chain_link(&new_key, expected_epoch, chain_link, vault_id)?;
    if previous != *current_key {
        return Err(Error::Authentication);
    }
    Ok(new_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{
        generate_signing_key, generate_wrap_secret, signing_public_bytes, wrap_public_bytes,
    };
    use delu_ports::SequenceRandomSource;

    fn vault() -> VaultId {
        VaultId::from_bytes([4; 16])
    }

    #[test]
    fn chain_walks_back_three_epochs() {
        let v = vault();
        let (k1, k2, k3) = (
            VaultKey::from_bytes([1; 32]),
            VaultKey::from_bytes([2; 32]),
            VaultKey::from_bytes([3; 32]),
        );
        let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(128).collect());
        let link2 = seal_key_chain_link(&mut rng, &k2, 2, &k1, v).expect("link2");
        let link3 = seal_key_chain_link(&mut rng, &k3, 3, &k2, v).expect("link3");
        assert_eq!(link3.epoch(), 3);
        assert_eq!(
            open_vault_key_at_epoch(&k3, 3, &[link3.clone(), link2.clone()], v, 1),
            Ok(k1.clone())
        );
        assert_eq!(
            open_vault_key_at_epoch(&k3, 3, &[link3.clone(), link2.clone()], v, 2),
            Ok(k2.clone())
        );
        assert_eq!(open_vault_key_at_epoch(&k3, 3, &[], v, 3), Ok(k3.clone()));
        // Missing link and forward target fail by name.
        assert_eq!(
            open_vault_key_at_epoch(&k3, 3, &[link3], v, 1),
            Err(Error::MissingChainLink { epoch: 2 })
        );
        assert_eq!(
            open_vault_key_at_epoch(&k1, 1, &[], v, 2),
            Err(Error::MissingChainLink { epoch: 2 })
        );
    }

    #[test]
    fn duplicate_and_tampered_links_fail() {
        let v = vault();
        let (k1, k2) = (VaultKey::from_bytes([1; 32]), VaultKey::from_bytes([2; 32]));
        let mut rng = SequenceRandomSource::repeated(8);
        let a = seal_key_chain_link(&mut rng, &k2, 2, &k1, v).expect("a");
        let mut rng2 = SequenceRandomSource::repeated(9);
        let b = seal_key_chain_link(&mut rng2, &k2, 2, &k1, v).expect("b");
        assert_eq!(
            open_vault_key_at_epoch(&k2, 2, &[a.clone(), b], v, 1),
            Err(Error::DuplicateChainLink { epoch: 2 })
        );
        let mut tampered = a.as_bytes().to_vec();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        let tampered = KeyChainLink::parse(tampered).expect("shape");
        assert_eq!(
            open_key_chain_link(&k2, 2, &tampered, v),
            Err(Error::Authentication)
        );
        assert_eq!(
            open_key_chain_link(&k1, 2, &a, v),
            Err(Error::Authentication)
        );
        assert_eq!(
            open_key_chain_link(&k2, 3, &a, v),
            Err(Error::Authentication)
        );
    }

    #[test]
    fn rotation_wrap_roundtrip_and_forgeries() {
        let v = vault();
        let (current, vk) = (VaultKey::from_bytes([5; 32]), VaultKey::from_bytes([6; 32]));
        let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(256).collect());
        let rotator = generate_signing_key(&mut rng).expect("rotator");
        let device_secret = generate_wrap_secret(&mut rng).expect("device");
        let wrapped = wrap_vault_key(
            &mut rng,
            &rotator,
            &wrap_public_bytes(&device_secret),
            &vk,
            5,
            v,
        )
        .expect("wrap");
        assert_eq!(wrapped.len(), ROTATION_WRAP_LEN);
        let mut link_rng = SequenceRandomSource::repeated(8);
        let link = seal_key_chain_link(&mut link_rng, &vk, 5, &current, v).expect("link");
        let roster = [signing_public_bytes(&rotator)];
        assert_eq!(
            adopt_rotated_key(&device_secret, v, 5, &roster, &current, &link, &wrapped),
            Ok(vk.clone())
        );
        // A wrap signed by a key outside the roster is refused before unwrap.
        let impostor = generate_signing_key(&mut rng).expect("impostor");
        let forged = wrap_vault_key(
            &mut rng,
            &impostor,
            &wrap_public_bytes(&device_secret),
            &vk,
            5,
            v,
        )
        .expect("forged wrap");
        assert_eq!(
            adopt_rotated_key(&device_secret, v, 5, &roster, &current, &link, &forged),
            Err(Error::BadSignature)
        );
        assert_eq!(
            adopt_rotated_key(&device_secret, v, 5, &[], &current, &link, &wrapped),
            Err(Error::BadSignature)
        );
        // Continuity: a link to a different previous key is refused.
        let mut link_rng2 = SequenceRandomSource::repeated(9);
        let wrong_link =
            seal_key_chain_link(&mut link_rng2, &vk, 5, &VaultKey::from_bytes([7; 32]), v)
                .expect("wrong link");
        assert_eq!(
            adopt_rotated_key(
                &device_secret,
                v,
                5,
                &roster,
                &current,
                &wrong_link,
                &wrapped
            ),
            Err(Error::Authentication)
        );
        // Wrong recipient, wrong vault, wrong expected epoch: signature binds all.
        let stranger = generate_wrap_secret(&mut rng).expect("stranger");
        assert_eq!(
            adopt_rotated_key(&stranger, v, 5, &roster, &current, &link, &wrapped),
            Err(Error::BadSignature)
        );
        assert_eq!(
            adopt_rotated_key(
                &device_secret,
                VaultId::from_bytes([7; 16]),
                5,
                &roster,
                &current,
                &link,
                &wrapped,
            ),
            Err(Error::BadSignature)
        );
        assert_eq!(
            adopt_rotated_key(&device_secret, v, 6, &roster, &current, &link, &wrapped),
            Err(Error::BadSignature)
        );
        assert_eq!(
            adopt_rotated_key(
                &device_secret,
                v,
                5,
                &roster,
                &current,
                &link,
                &wrapped[..40]
            ),
            Err(Error::TooShort)
        );
    }

    #[test]
    fn link_parse_refuses_bad_shapes() {
        assert_eq!(KeyChainLink::parse(vec![1u8; 10]), Err(Error::TooShort));
        let mut long = vec![1u8; LINK_LEN + 1];
        long[0] = KEYCHAIN_VERSION;
        assert_eq!(KeyChainLink::parse(long), Err(Error::LengthOutOfRange));
        let mut v9 = vec![0u8; LINK_LEN];
        v9[0] = 9;
        assert_eq!(KeyChainLink::parse(v9), Err(Error::UnknownVersion(9)));
    }
}
