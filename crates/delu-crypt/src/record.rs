//! The key record: what removing a device publishes (§7.2).
//!
//! Removing a device starts a new key epoch. The removing device makes a new
//! vault key and one signed record holding it: the old key sealed under the
//! new one, the new key wrapped to each device that stays and to the recovery
//! public key, who was removed, the last changes of those removed that were
//! there at the removal, the root of the history the removal starts, the hash
//! of the record before, and a confirmation tag that only a holder of the new
//! key can make. The server stores the record without reading it.
//! Bytes:
//!
//! ```text
//! version u8(2) | epoch u16 BE | signer_ed(32) | previous(32) | chain_link(75)
//! | recovery_wrap(203) | root_blob_id(16) | root_sha256(32)
//! | removed_count u16 BE | fingerprint(16)*
//! | tip_count u16 BE | (fingerprint(16) | blob_id(16) | sha256(32))*
//! | wrap_count u16 BE | (fingerprint(16) | wrap(203))* | confirm(32)
//! | signature(64)
//! ```
//!
//! The signature is Ed25519 over `"delu-sync-record-v2" || vault_id` and every
//! byte before it. The chain link and the wraps are [`seal_key_chain_link`]
//! and [`wrap_vault_key`], unchanged. `previous` is the SHA-256 of the whole
//! record that started the epoch before (zeros for epoch 2), so that a record
//! a reader believes pins every one before it: a removed device still holds
//! older keys and could otherwise write their records again. MLS binds each
//! epoch to the ones before in the same way (RFC 9420 §8.2, the confirmed
//! transcript hash). The confirmation tag is HMAC-SHA256 over
//! `vault_id` and every byte before it, under a key derived from the new vault
//! key: a removed device can sign a record again with other names in it, but
//! never confirm one for an epoch it was removed at. [`KeyRecord::open`] is the only way to
//! take the key out: it needs a signer the reader already trusts and the key
//! the reader already holds, so neither a server (which never holds a key)
//! nor a removed device (which is no longer a trusted signer) can make a
//! reader adopt a key.

use delu_ports::RandomSource;
use ed25519_dalek::SigningKey;
use x25519_dalek::StaticSecret;

use crate::change::ChangeRef;
use crate::error::Error;
use crate::hash::{ct_eq, hmac32};
use crate::ids::{BlobId, VaultId};
use crate::keychain::{
    KeyChainLink, LINK_LEN, ROTATION_WRAP_LEN, adopt_rotated_key, seal_key_chain_link,
    wrap_vault_key,
};
use crate::keys::{VaultKey, device_fingerprint, sign_bytes, signing_public_bytes, verify_bytes};

/// Record format version written by this build.
pub const KEY_RECORD_VERSION: u8 = 2;
/// Signature label for key records (§7.3 registry).
pub const KEY_RECORD_LABEL: &[u8] = b"delu-sync-record-v2";
/// HKDF info for the key behind a record's confirmation tag.
const CONFIRM_INFO: &[u8] = b"delu-sync-record-confirm-v1";
const CONFIRM_LEN: usize = 32;
/// Signature label for a device's own wrap key (§7.3 registry).
pub const WRAP_KEY_LABEL: &[u8] = b"delu-sync-wrap-key-v1";

const SIGNATURE_LEN: usize = 64;

/// A device that stays: the new key is wrapped to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recipient {
    /// The device fingerprint.
    pub fingerprint: [u8; 16],
    /// The device's X25519 public key.
    pub x25519_public: [u8; 32],
}

/// The first manifest of the history a removal starts, named by its id and the
/// hash of its envelope (as [`ChangeRef::hash`] is), so no other bytes can
/// stand in for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HistoryRoot {
    /// The manifest's blob id.
    pub blob_id: BlobId,
    /// SHA-256 of its envelope.
    pub hash: [u8; 32],
}

/// Which wrap in a record to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    /// The wrap made for this device.
    Device([u8; 16]),
    /// The wrap made for the recovery public key.
    Recovery,
}

fn wrap_key_message(x25519_public: &[u8; 32]) -> Vec<u8> {
    [WRAP_KEY_LABEL, x25519_public].concat()
}

/// A device's word that `x25519_public` is the key to wrap to it, signed with
/// its identity key. Without it a device list, and a server that agrees with
/// the list, could name another key under the device's fingerprint.
///
/// ```
/// use delu_crypt::{generate_signing_key, sign_wrap_key, signing_public_bytes, verify_wrap_key};
/// use delu_ports::SequenceRandomSource;
///
/// let mut rng = SequenceRandomSource::repeated(7);
/// let device = generate_signing_key(&mut rng)?;
/// let signature = sign_wrap_key(&device, &[3; 32]);
/// verify_wrap_key(&signing_public_bytes(&device), &[3; 32], &signature)?;
/// assert!(verify_wrap_key(&signing_public_bytes(&device), &[4; 32], &signature).is_err());
/// # Ok::<(), delu_crypt::Error>(())
/// ```
#[must_use]
pub fn sign_wrap_key(device: &SigningKey, x25519_public: &[u8; 32]) -> [u8; 64] {
    sign_bytes(device, &wrap_key_message(x25519_public))
}

/// Checks that the device `ed_public` signed for `x25519_public`.
///
/// # Errors
/// [`Error::BadPublicKey`] or [`Error::BadSignature`].
pub fn verify_wrap_key(
    ed_public: &[u8; 32],
    x25519_public: &[u8; 32],
    signature: &[u8; 64],
) -> Result<(), Error> {
    verify_bytes(ed_public, &wrap_key_message(x25519_public), signature)
}

/// Seals the record that starts `epoch` with `new_key`, signed by `signer`.
///
/// ```
/// use delu_crypt::{BlobId, HistoryRoot, KeyRecord, Reader, Recipient, VaultId, VaultKey,
///     generate_signing_key, generate_wrap_secret, seal_key_record, signing_public_bytes,
///     wrap_public_bytes};
/// use delu_ports::SequenceRandomSource;
///
/// let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(1024).collect());
/// let signer = generate_signing_key(&mut rng)?;
/// let stays = generate_wrap_secret(&mut rng)?;
/// let recovery = generate_wrap_secret(&mut rng)?;
/// let vault = VaultId::from_bytes([4; 16]);
/// let (old, new) = (VaultKey::from_bytes([1; 32]), VaultKey::from_bytes([2; 32]));
/// let root = HistoryRoot { blob_id: BlobId::from_bytes([5; 16]), hash: [6; 32] };
/// let recipient = Recipient { fingerprint: [7; 16], x25519_public: wrap_public_bytes(&stays) };
/// let bytes = seal_key_record(&mut rng, vault, &signer, &old, &new, 2, [0; 32],
///     &wrap_public_bytes(&recovery), root, &[recipient], &[[8; 16]], &[])?;
/// let record = KeyRecord::parse(&bytes)?;
/// let trusted = [signing_public_bytes(&signer)];
/// let opened = record.open(vault, 2, &trusted, &old, Reader::Device([7; 16]), &stays)?;
/// assert_eq!(opened, new);
/// # Ok::<(), delu_crypt::Error>(())
/// ```
///
/// # Errors
/// [`Error::Random`] if the entropy source fails, [`Error::BadSharedSecret`]
/// for a low-order recipient key, [`Error::LengthOutOfRange`] for more
/// entries than a record counts.
// Reason: the parts of the record, none of which has a default.
#[allow(clippy::too_many_arguments)]
pub fn seal_key_record<R: RandomSource>(
    rng: &mut R,
    vault_id: VaultId,
    signer: &SigningKey,
    previous_key: &VaultKey,
    new_key: &VaultKey,
    epoch: u16,
    previous: [u8; 32],
    recovery_public: &[u8; 32],
    root: HistoryRoot,
    recipients: &[Recipient],
    removed: &[[u8; 16]],
    tips: &[ChangeRef],
) -> Result<Vec<u8>, Error> {
    let count = |len: usize| u16::try_from(len).map_err(|_| Error::LengthOutOfRange);
    let link = seal_key_chain_link(rng, new_key, epoch, previous_key, vault_id)?;
    let recovery_wrap = wrap_vault_key(rng, signer, recovery_public, new_key, epoch, vault_id)?;
    let mut out = Vec::new();
    out.push(KEY_RECORD_VERSION);
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&signing_public_bytes(signer));
    out.extend_from_slice(&previous);
    out.extend_from_slice(link.as_bytes());
    out.extend_from_slice(&recovery_wrap);
    out.extend_from_slice(&root.blob_id.as_bytes());
    out.extend_from_slice(&root.hash);
    out.extend_from_slice(&count(removed.len())?.to_be_bytes());
    for fingerprint in removed {
        out.extend_from_slice(fingerprint);
    }
    out.extend_from_slice(&count(tips.len())?.to_be_bytes());
    for tip in tips {
        out.extend_from_slice(&tip.signer);
        out.extend_from_slice(&tip.blob_id.as_bytes());
        out.extend_from_slice(&tip.hash);
    }
    out.extend_from_slice(&count(recipients.len())?.to_be_bytes());
    for recipient in recipients {
        let wrap = wrap_vault_key(
            rng,
            signer,
            &recipient.x25519_public,
            new_key,
            epoch,
            vault_id,
        )?;
        out.extend_from_slice(&recipient.fingerprint);
        out.extend_from_slice(&wrap);
    }
    let confirm = confirmation(vault_id, new_key, &out)?;
    out.extend_from_slice(&confirm);
    let signature = sign_bytes(signer, &signed_message(vault_id, &out));
    out.extend_from_slice(&signature);
    Ok(out)
}

fn confirmation(vault_id: VaultId, key: &VaultKey, body: &[u8]) -> Result<[u8; 32], Error> {
    hmac32(&key.derive(CONFIRM_INFO)?, &[&vault_id.as_bytes(), body])
}

fn signed_message(vault_id: VaultId, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(KEY_RECORD_LABEL.len() + 16 + body.len());
    out.extend_from_slice(KEY_RECORD_LABEL);
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(body);
    out
}

/// A parsed key record. Parsing checks the shape only; [`KeyRecord::open`]
/// checks who made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRecord {
    epoch: u16,
    signer: [u8; 32],
    previous: [u8; 32],
    link: KeyChainLink,
    recovery_wrap: Vec<u8>,
    root: HistoryRoot,
    removed: Vec<[u8; 16]>,
    tips: Vec<ChangeRef>,
    wraps: Vec<([u8; 16], Vec<u8>)>,
    body: Vec<u8>,
    signature: [u8; SIGNATURE_LEN],
}

/// Takes the next `len` bytes.
fn take<'a>(rest: &mut &'a [u8], len: usize) -> Result<&'a [u8], Error> {
    let (head, tail) = rest.split_at_checked(len).ok_or(Error::TooShort)?;
    *rest = tail;
    Ok(head)
}

fn take_array<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], Error> {
    <[u8; N]>::try_from(take(rest, N)?).map_err(|_| Error::TooShort)
}

impl KeyRecord {
    /// Parses record bytes.
    ///
    /// # Errors
    /// [`Error::TooShort`] or [`Error::LengthOutOfRange`] for the wrong size,
    /// [`Error::UnknownVersion`] for a version this build does not know.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let at = bytes
            .len()
            .checked_sub(SIGNATURE_LEN)
            .ok_or(Error::TooShort)?;
        let (body, signature) = bytes.split_at_checked(at).ok_or(Error::TooShort)?;
        let signature = <[u8; SIGNATURE_LEN]>::try_from(signature).map_err(|_| Error::TooShort)?;
        let mut rest = body;
        let [version] = take_array(&mut rest)?;
        if version != KEY_RECORD_VERSION {
            return Err(Error::UnknownVersion(version));
        }
        let epoch = u16::from_be_bytes(take_array(&mut rest)?);
        let signer = take_array(&mut rest)?;
        let previous = take_array(&mut rest)?;
        let link = KeyChainLink::parse(take(&mut rest, LINK_LEN)?.to_vec())?;
        let recovery_wrap = take(&mut rest, ROTATION_WRAP_LEN)?.to_vec();
        let root = HistoryRoot {
            blob_id: BlobId::from_bytes(take_array(&mut rest)?),
            hash: take_array(&mut rest)?,
        };
        let mut removed = Vec::new();
        for _ in 0..u16::from_be_bytes(take_array(&mut rest)?) {
            removed.push(take_array(&mut rest)?);
        }
        let mut tips = Vec::new();
        for _ in 0..u16::from_be_bytes(take_array(&mut rest)?) {
            tips.push(ChangeRef {
                signer: take_array(&mut rest)?,
                blob_id: BlobId::from_bytes(take_array(&mut rest)?),
                hash: take_array(&mut rest)?,
            });
        }
        let mut wraps = Vec::new();
        for _ in 0..u16::from_be_bytes(take_array(&mut rest)?) {
            let fingerprint = take_array(&mut rest)?;
            wraps.push((fingerprint, take(&mut rest, ROTATION_WRAP_LEN)?.to_vec()));
        }
        take(&mut rest, CONFIRM_LEN)?;
        if !rest.is_empty() || link.epoch() != epoch {
            return Err(Error::LengthOutOfRange);
        }
        Ok(Self {
            epoch,
            signer,
            previous,
            link,
            recovery_wrap,
            root,
            removed,
            tips,
            wraps,
            body: body.to_vec(),
            signature,
        })
    }

    /// The epoch this record starts.
    #[must_use]
    pub const fn epoch(&self) -> u16 {
        self.epoch
    }

    /// SHA-256 of the record that started the epoch before; zeros for epoch 2.
    #[must_use]
    pub const fn previous(&self) -> &[u8; 32] {
        &self.previous
    }

    /// The previous key sealed under this epoch's key.
    #[must_use]
    pub const fn link(&self) -> &KeyChainLink {
        &self.link
    }

    /// The root of the history this record starts. Believed only from a
    /// record that [`KeyRecord::open`] or [`KeyRecord::confirmed_by`] passed.
    #[must_use]
    pub const fn root(&self) -> &HistoryRoot {
        &self.root
    }

    /// The fingerprint of the device that signed the record: the one whose
    /// signature the root must carry.
    #[must_use]
    pub fn signer(&self) -> [u8; 16] {
        device_fingerprint(&self.signer)
    }

    /// The fingerprints of the devices this record removed.
    #[must_use]
    pub fn removed(&self) -> &[[u8; 16]] {
        &self.removed
    }

    /// The last changes of the removed devices that count: theirs built on
    /// by these, and these.
    #[must_use]
    pub fn tips(&self) -> &[ChangeRef] {
        &self.tips
    }

    /// The fingerprints the new key is wrapped to, and the signer's: the
    /// devices of the epoch this record starts.
    pub fn members(&self) -> impl Iterator<Item = [u8; 16]> + '_ {
        self.wraps
            .iter()
            .map(|(fingerprint, _)| *fingerprint)
            .chain(std::iter::once(device_fingerprint(&self.signer)))
    }

    /// Whether one of `trusted` signed this record for this vault. A record's
    /// list of removed devices means nothing without this: whoever holds the
    /// bytes can write another.
    #[must_use]
    pub fn signed_by(&self, vault_id: VaultId, trusted: &[[u8; 32]]) -> bool {
        trusted.contains(&self.signer)
            && verify_bytes(
                &self.signer,
                &signed_message(vault_id, &self.body),
                &self.signature,
            )
            .is_ok()
    }

    /// Whether the record was made by someone holding `key`, its epoch's key.
    /// A record read after that key is held is believed only with this: its
    /// signer alone may since have been removed.
    #[must_use]
    pub fn confirmed_by(&self, vault_id: VaultId, key: &VaultKey) -> bool {
        self.body
            .split_at_checked(self.body.len().wrapping_sub(CONFIRM_LEN))
            .is_some_and(|(body, tag)| {
                confirmation(vault_id, key, body).is_ok_and(|expected| ct_eq(&expected, tag))
            })
    }

    /// Takes the new key out, in one step so no check can be skipped:
    /// the record is for `epoch`; its signer is one of `trusted` and its
    /// signature verifies; `reader`'s wrap opens with `secret`; the chain link
    /// opens under the new key to `current`, the key already held; and the
    /// confirmation tag is the new key's.
    ///
    /// # Errors
    /// [`Error::BadSignature`] for an untrusted or forged signer,
    /// [`Error::NotWrapped`] if the record holds no wrap for `reader`,
    /// [`Error::Authentication`] for another epoch, key or recipient.
    pub fn open(
        &self,
        vault_id: VaultId,
        epoch: u16,
        trusted: &[[u8; 32]],
        current: &VaultKey,
        reader: Reader,
        secret: &StaticSecret,
    ) -> Result<VaultKey, Error> {
        if self.epoch != epoch {
            return Err(Error::Authentication);
        }
        if !self.signed_by(vault_id, trusted) {
            return Err(Error::BadSignature);
        }
        let wrap = match reader {
            Reader::Recovery => &self.recovery_wrap,
            Reader::Device(own) => self
                .wraps
                .iter()
                .find(|(fingerprint, _)| *fingerprint == own)
                .map(|(_, wrap)| wrap)
                .ok_or(Error::NotWrapped)?,
        };
        let key = adopt_rotated_key(secret, vault_id, epoch, trusted, current, &self.link, wrap)?;
        if !self.confirmed_by(vault_id, &key) {
            return Err(Error::Authentication);
        }
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{generate_signing_key, generate_wrap_secret, wrap_public_bytes};
    use delu_ports::SequenceRandomSource;

    #[test]
    fn a_record_opens_only_for_its_readers_and_a_trusted_signer() {
        let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(4096).collect());
        let vault = VaultId::from_bytes([4; 16]);
        let signer = generate_signing_key(&mut rng).expect("signer");
        let outsider = generate_signing_key(&mut rng).expect("outsider");
        let stays = generate_wrap_secret(&mut rng).expect("stays");
        let removed = generate_wrap_secret(&mut rng).expect("removed");
        let recovery = generate_wrap_secret(&mut rng).expect("recovery");
        let (old, new) = (VaultKey::from_bytes([1; 32]), VaultKey::from_bytes([2; 32]));
        let recipient = Recipient {
            fingerprint: [7; 16],
            x25519_public: wrap_public_bytes(&stays),
        };
        let bytes = seal_key_record(
            &mut rng,
            vault,
            &signer,
            &old,
            &new,
            2,
            [0; 32],
            &wrap_public_bytes(&recovery),
            HistoryRoot {
                blob_id: BlobId::from_bytes([11; 16]),
                hash: [12; 32],
            },
            &[recipient],
            &[[8; 16]],
            &[ChangeRef {
                signer: [8; 16],
                blob_id: BlobId::from_bytes([9; 16]),
                hash: [10; 32],
            }],
        )
        .expect("record");
        let record = KeyRecord::parse(&bytes).expect("parse");
        assert_eq!((record.epoch(), record.removed()), (2, &[[8u8; 16]][..]));
        assert_eq!(record.tips()[0].hash, [10; 32]);
        assert!(record.members().any(|member| member == [7; 16]));
        assert!(record.confirmed_by(vault, &new));
        assert!(
            !record.confirmed_by(vault, &old),
            "only the new key's holder"
        );
        assert!(!record.confirmed_by(VaultId::from_bytes([5; 16]), &new));
        let trusted = [signing_public_bytes(&signer)];
        let own = Reader::Device([7; 16]);
        assert_eq!(
            record.open(vault, 2, &trusted, &old, own, &stays),
            Ok(new.clone())
        );
        assert_eq!(
            record.open(vault, 2, &trusted, &old, Reader::Recovery, &recovery),
            Ok(new.clone())
        );
        // The removed device: no wrap of its own, and nobody else's opens.
        assert_eq!(
            record.open(vault, 2, &trusted, &old, Reader::Device([8; 16]), &removed),
            Err(Error::NotWrapped)
        );
        for reader in [own, Reader::Recovery] {
            assert!(
                record
                    .open(vault, 2, &trusted, &old, reader, &removed)
                    .is_err()
            );
        }
        assert_eq!(
            record.open(
                vault,
                2,
                &[signing_public_bytes(&outsider)],
                &old,
                own,
                &stays
            ),
            Err(Error::BadSignature)
        );
        assert_eq!(
            record.open(vault, 3, &trusted, &old, own, &stays),
            Err(Error::Authentication)
        );
        // A key the reader does not hold as the previous one.
        assert_eq!(
            record.open(vault, 2, &trusted, &new, own, &stays),
            Err(Error::Authentication)
        );
        assert_eq!(
            record.open(VaultId::from_bytes([5; 16]), 2, &trusted, &old, own, &stays),
            Err(Error::BadSignature)
        );
        // Every byte is signed.
        for at in [40, 400, bytes.len() - 70] {
            let mut tampered = bytes.clone();
            tampered[at] ^= 1;
            let refused = KeyRecord::parse(&tampered)
                .and_then(|r| r.open(vault, 2, &trusted, &old, own, &stays));
            assert!(refused.is_err(), "byte {at}");
        }
        assert!(KeyRecord::parse(&bytes[..bytes.len() - 1]).is_err());
        assert_eq!(KeyRecord::parse(&[1; 10]), Err(Error::TooShort));
    }
}
