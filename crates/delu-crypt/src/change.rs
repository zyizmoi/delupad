//! The signature on every synced change (§7.3): which device made a manifest.
//!
//! A manifest is stored as its sealed envelope followed by the Ed25519 public
//! key of the device that made it and that device's signature:
//!
//! ```text
//! envelope | signer_ed(32) | signature(64)
//! ```
//!
//! The signature covers `"delu-sync-change-v1" || vault_id || blob_id ||
//! kind || epoch || SHA-256(envelope)`, so it cannot be moved to other bytes,
//! another name or another vault. Every device holds the vault key, so sealing
//! alone says only that some device, past or present, made a change. A file's
//! pieces carry no signature: a signed manifest names their ids and the
//! SHA-256 of each file.
//!
//! As in MLS (RFC 9420 §6.1), where each message is signed with its sender's
//! key and not only sealed with the group's. A signature says who made a
//! change, never that they still may: the reader judges that.

use ed25519_dalek::SigningKey;

use crate::envelope::parse_header;
use crate::error::Error;
use crate::hash::sha256;
use crate::ids::{BlobId, VaultId};
use crate::keys::{sign_bytes, signing_public_bytes, verify_bytes};

/// Signature label for changes (§7.3 registry).
pub const CHANGE_LABEL: &[u8] = b"delu-sync-change-v1";

/// Bytes a signed manifest is longer than its envelope.
pub const CHANGE_TRAILER_LEN: usize = 32 + 64;

/// A change named by who signed it, its id and the hash of its envelope, so
/// no other bytes can stand in for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChangeRef {
    /// The fingerprint of the device that signed it.
    pub signer: [u8; 16],
    /// The manifest's blob id.
    pub blob_id: BlobId,
    /// SHA-256 of its envelope.
    pub hash: [u8; 32],
}

/// A stored manifest taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignedChange<'a> {
    /// The sealed envelope, without the signature.
    pub envelope: &'a [u8],
    /// The Ed25519 public key that signed it.
    pub signer: [u8; 32],
    /// SHA-256 of the envelope: what a later change names it by.
    pub hash: [u8; 32],
}

/// The key epoch and envelope hash are the parts not given by the caller.
fn change_message(
    envelope: &[u8],
    vault_id: VaultId,
    blob_id: BlobId,
) -> Result<(Vec<u8>, [u8; 32]), Error> {
    let header = parse_header(envelope)?;
    let hash = sha256(&[envelope]);
    let mut out = Vec::with_capacity(CHANGE_LABEL.len() + 16 + 16 + 1 + 2 + 32);
    out.extend_from_slice(CHANGE_LABEL);
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(&blob_id.as_bytes());
    out.push(header.kind_byte);
    out.extend_from_slice(&header.epoch.to_be_bytes());
    out.extend_from_slice(&hash);
    Ok((out, hash))
}

/// Signs a sealed manifest and returns the bytes to store, with the hash
/// later changes name it by.
///
/// ```
/// use delu_crypt::{BlobId, Kind, VaultId, generate_signing_key, seal, sign_change,
///     signing_public_bytes, verify_change};
/// use delu_ports::SequenceRandomSource;
///
/// let mut rng = SequenceRandomSource::repeated(7);
/// let device = generate_signing_key(&mut rng)?;
/// let (vault, blob) = (VaultId::from_bytes([1; 16]), BlobId::from_bytes([2; 16]));
/// let envelope = seal(&mut rng, &[3; 32], Kind::Manifest, 1, vault, blob, b"{}")?;
/// let (stored, hash) = sign_change(&device, vault, blob, envelope.clone())?;
/// let read = verify_change(&stored, vault, blob)?;
/// assert_eq!((read.envelope, read.hash), (envelope.as_slice(), hash));
/// assert_eq!(read.signer, signing_public_bytes(&device));
/// # Ok::<(), delu_crypt::Error>(())
/// ```
///
/// # Errors
/// [`Error::TooShort`] or [`Error::UnknownVersion`] when `envelope` is not one.
pub fn sign_change(
    signer: &SigningKey,
    vault_id: VaultId,
    blob_id: BlobId,
    mut envelope: Vec<u8>,
) -> Result<(Vec<u8>, [u8; 32]), Error> {
    let (message, hash) = change_message(&envelope, vault_id, blob_id)?;
    let signature = sign_bytes(signer, &message);
    envelope.extend_from_slice(&signing_public_bytes(signer));
    envelope.extend_from_slice(&signature);
    Ok((envelope, hash))
}

/// Takes a stored manifest apart and checks its signature. Whether the signer
/// may make changes is for the caller to judge.
///
/// # Errors
/// [`Error::BadSignature`] when there is no signature or it does not hold;
/// [`Error::UnknownVersion`] for an envelope from a newer version.
pub fn verify_change(
    bytes: &[u8],
    vault_id: VaultId,
    blob_id: BlobId,
) -> Result<SignedChange<'_>, Error> {
    let change = split_change(bytes)?;
    let unsigned = || Error::BadSignature;
    let signature = bytes.last_chunk::<64>().ok_or_else(unsigned)?;
    let (message, _) =
        change_message(change.envelope, vault_id, blob_id).map_err(|_| unsigned())?;
    verify_bytes(&change.signer, &message, signature).map_err(|_| unsigned())?;
    Ok(change)
}

/// Takes apart a stored manifest **without** checking its signature: for bytes
/// that [`verify_change`] passed when they arrived, kept where only this device
/// writes. A signature check on every read costs more than the read.
///
/// ```
/// use delu_crypt::{BlobId, Kind, VaultId, generate_signing_key, seal, sign_change, split_change};
/// use delu_ports::SequenceRandomSource;
///
/// let mut rng = SequenceRandomSource::repeated(7);
/// let device = generate_signing_key(&mut rng)?;
/// let (vault, blob) = (VaultId::from_bytes([1; 16]), BlobId::from_bytes([2; 16]));
/// let envelope = seal(&mut rng, &[3; 32], Kind::Manifest, 1, vault, blob, b"{}")?;
/// let (stored, hash) = sign_change(&device, vault, blob, envelope.clone())?;
/// let read = split_change(&stored)?;
/// assert_eq!((read.envelope, read.hash), (envelope.as_slice(), hash));
/// # Ok::<(), delu_crypt::Error>(())
/// ```
///
/// # Errors
/// As [`verify_change`], for bytes that are not a signed manifest at all.
pub fn split_change(bytes: &[u8]) -> Result<SignedChange<'_>, Error> {
    // The version first: a newer format may sign differently.
    parse_header(bytes)?;
    let unsigned = || Error::BadSignature;
    let (rest, _) = bytes.split_last_chunk::<64>().ok_or_else(unsigned)?;
    let (envelope, signer) = rest.split_last_chunk::<32>().ok_or_else(unsigned)?;
    parse_header(envelope).map_err(|_| unsigned())?;
    Ok(SignedChange {
        envelope,
        signer: *signer,
        hash: sha256(&[envelope]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::{Kind, seal};
    use crate::keys::generate_signing_key;
    use delu_ports::SequenceRandomSource;

    fn vault() -> VaultId {
        VaultId::from_bytes([4; 16])
    }

    #[test]
    fn a_signature_holds_only_for_its_bytes_name_vault_and_signer() {
        let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(4096).collect());
        let device = generate_signing_key(&mut rng).expect("device");
        let other = generate_signing_key(&mut rng).expect("other");
        let blob = BlobId::from_bytes([5; 16]);
        let envelope = seal(&mut rng, &[6; 32], Kind::Manifest, 3, vault(), blob, b"{}").unwrap();
        let (stored, _) = sign_change(&device, vault(), blob, envelope.clone()).unwrap();
        assert_eq!(stored.len(), envelope.len() + CHANGE_TRAILER_LEN);
        assert!(verify_change(&stored, vault(), blob).is_ok());
        let refused = |bytes: &[u8], vault, blob| {
            assert_eq!(
                verify_change(bytes, vault, blob),
                Err(Error::BadSignature),
                "{} bytes",
                bytes.len()
            );
        };
        refused(&stored, VaultId::from_bytes([9; 16]), blob);
        refused(&stored, vault(), BlobId::from_bytes([9; 16]));
        // The epoch, a body byte, the signer and the signature.
        let end = stored.len();
        for at in [3, envelope.len() - 1, end - 70, end - 1] {
            let mut bad = stored.clone();
            bad[at] ^= 1;
            refused(&bad, vault(), blob);
        }
        // Another device's key over this device's signature.
        let mut moved = stored.clone();
        moved[end - 96..end - 64].copy_from_slice(&signing_public_bytes(&other));
        refused(&moved, vault(), blob);
        refused(&envelope, vault(), blob);
        refused(&stored[..40], vault(), blob);
    }

    #[test]
    fn a_newer_envelope_is_named_as_such() {
        let mut bytes = vec![0u8; 200];
        bytes[0] = 250;
        assert!(matches!(
            verify_change(&bytes, vault(), BlobId::from_bytes([1; 16])),
            Err(Error::UnknownVersion(250))
        ));
    }
}
