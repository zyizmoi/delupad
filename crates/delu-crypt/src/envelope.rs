//! The sealed envelope (§7.3): one XChaCha20-Poly1305 object per stored blob.
//!
//! Format (28-byte header, then ciphertext):
//!
//! ```text
//! version u8 | kind u8 | epoch u16 BE | nonce 24 B | ciphertext + 16 B tag
//! ```
//!
//! The subkey is `HKDF-SHA256(master, info = domain_label || epoch_be)`, one
//! per epoch. The AAD is `domain_label || vault_id || blob_id || header[0..4]`,
//! so a transplanted, relabelled or cross-epoch blob fails authentication.
//! The plaintext fed to the cipher is `original_length u64 LE || content ||
//! zero padding`, to a multiple of 16 KiB, or of 1 KiB for a list of changes
//! ([`Kind::Manifest`]). A vault object is read at either length.
//!
//! Sealing is **seal-once**: [`seal`] draws a fresh nonce from the caller's
//! [`RandomSource`] and takes no nonce argument, so a nonce can never be
//! supplied twice through this API. Callers write the sealed bytes ahead
//! (§7.3) and resend them byte-for-byte after a failure; [`Sealer`] adds
//! in-process refusal of a repeated draw under one key.

use std::collections::HashSet;

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{AeadInOut, KeyInit};
use delu_ports::RandomSource;
use zeroize::Zeroizing;

use crate::error::Error;
use crate::hash::{hkdf32, x_nonce};
use crate::ids::{BlobId, VaultId};

/// Envelope format version written by this build.
pub const ENVELOPE_VERSION: u8 = 1;
/// Header length in bytes: version(1) + kind(1) + epoch(2) + nonce(24).
pub const HEADER_LEN: usize = 28;
/// Nonce length in bytes (`XChaCha20`).
pub const NONCE_LEN: usize = 24;
/// Poly1305 tag length appended to the ciphertext.
pub const TAG_LEN: usize = 16;
/// Plaintext padding bucket: padded plaintext is a multiple of this (§7.3),
/// except in a list of changes.
pub const PAD_BUCKET_LEN: usize = 16 * 1024;
/// The finer bucket. A list of changes ([`Kind::Manifest`]) is written in it:
/// one is written for every sync, holds well under 1 KiB and is kept by the
/// server for good. The other vault kinds are only read in it, so that a later
/// build can write them finer.
const FINE_BUCKET_LEN: usize = 1024;
/// AAD/domain label for vault objects (§7.3 registry).
pub const SYNC_LABEL: &[u8] = b"delu-sync-blob-v1";
/// AAD/domain label for share objects (§7.3 registry).
pub const SHARE_LABEL: &[u8] = b"delu-share-blob-v1";

/// The kind registry (§7.3): one registry covering vault and share objects so
/// the two can never be confused. New kinds are added here by extension;
/// a kind byte outside the registry is refused with [`Error::UnknownKind`]
/// and a registered byte other than the expected one with
/// [`Error::KindMismatch`], never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// Sync kind 1: a data blob (whole file or one 1 MiB chunk).
    DataBlob,
    /// Sync kind 2: a delta or merge manifest (§7.4).
    Manifest,
    /// Sync kind 3: a snapshot manifest, the full file map (§7.4).
    SnapshotManifest,
    /// Sync kind 4: a secret bundle, small synced secrets between a vault's
    /// devices. Never a vault file: git and folder sync must not carry these.
    SecretBundle,
    /// Sync kind 5: the root of the history a removal starts, a snapshot
    /// manifest. The header says what it is (and the seal binds the header),
    /// so a server can take one only as a root and nobody can relabel it.
    RootManifest,
    /// Share kind 1: share note data blob (sharing spec §2.6).
    ShareData,
    /// Share kind 2: share manifest (sharing spec §2.6).
    ShareManifest,
}

impl Kind {
    /// The kind's byte in the header.
    #[must_use]
    pub const fn byte(&self) -> u8 {
        match self {
            Self::DataBlob | Self::ShareData => 1,
            Self::Manifest | Self::ShareManifest => 2,
            Self::SnapshotManifest => 3,
            Self::SecretBundle => 4,
            Self::RootManifest => 5,
        }
    }

    /// The domain label this kind belongs to (its subkey and AAD domain).
    #[must_use]
    pub const fn domain_label(&self) -> &'static [u8] {
        match self {
            Self::ShareData | Self::ShareManifest => SHARE_LABEL,
            _ => SYNC_LABEL,
        }
    }

    /// Whether this kind is a share-domain object.
    #[must_use]
    pub const fn is_share(&self) -> bool {
        matches!(self, Self::ShareData | Self::ShareManifest)
    }

    /// The kind for a header byte within a domain, or `None` outside the registry.
    #[must_use]
    pub const fn from_domain_byte(is_share: bool, byte: u8) -> Option<Self> {
        match (is_share, byte) {
            (false, 1) => Some(Self::DataBlob),
            (false, 2) => Some(Self::Manifest),
            (false, 3) => Some(Self::SnapshotManifest),
            (false, 4) => Some(Self::SecretBundle),
            (false, 5) => Some(Self::RootManifest),
            (true, 1) => Some(Self::ShareData),
            (true, 2) => Some(Self::ShareManifest),
            _ => None,
        }
    }
}

/// The parsed header of an envelope (everything before the ciphertext).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvelopeHeader {
    /// Format version byte.
    pub version: u8,
    /// Object kind. The header byte alone does not say which domain it is in;
    /// [`EnvelopeHeader::kind_for_domain`] resolves it.
    pub kind_byte: u8,
    /// Key epoch the subkey was derived for.
    pub epoch: u16,
    /// The 24-byte nonce.
    pub nonce: [u8; NONCE_LEN],
}

impl EnvelopeHeader {
    /// Resolves the kind byte in one domain.
    #[must_use]
    pub const fn kind_for_domain(&self, is_share: bool) -> Option<Kind> {
        Kind::from_domain_byte(is_share, self.kind_byte)
    }
}

/// Parses an envelope header without decrypting. Used to route or refuse
/// objects before any key work (unknown versions stop the push, §7.3).
///
/// # Errors
/// [`Error::TooShort`], [`Error::UnknownVersion`] if the version byte is not
/// this build's version.
pub fn parse_header(envelope: &[u8]) -> Result<EnvelopeHeader, Error> {
    if envelope.len() < HEADER_LEN {
        return Err(Error::TooShort);
    }
    let version = envelope.first().copied().ok_or(Error::TooShort)?;
    if version != ENVELOPE_VERSION {
        return Err(Error::UnknownVersion(version));
    }
    let kind_byte = envelope.get(1).copied().ok_or(Error::TooShort)?;
    let mut epoch_bytes = [0u8; 2];
    epoch_bytes.copy_from_slice(envelope.get(2..4).ok_or(Error::TooShort)?);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(envelope.get(4..HEADER_LEN).ok_or(Error::TooShort)?);
    Ok(EnvelopeHeader {
        version,
        kind_byte,
        epoch: u16::from_be_bytes(epoch_bytes),
        nonce,
    })
}

/// An opened envelope: its kind, epoch and unpadded plaintext.
///
/// `Debug` prints the plaintext's length, never its bytes (note text or
/// synced secrets).
#[derive(Clone, PartialEq, Eq)]
pub struct OpenedEnvelope {
    /// The object's kind.
    pub kind: Kind,
    /// The key epoch it was sealed under.
    pub epoch: u16,
    /// The original content (padding and length prefix removed), wiped on drop.
    pub plaintext: Zeroizing<Vec<u8>>,
}

impl core::fmt::Debug for OpenedEnvelope {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OpenedEnvelope")
            .field("kind", &self.kind)
            .field("epoch", &self.epoch)
            .field("plaintext_len", &self.plaintext.len())
            .finish()
    }
}

fn subkey(master_key: &[u8; 32], kind: Kind, epoch: u16) -> Result<Zeroizing<[u8; 32]>, Error> {
    let mut info = Vec::with_capacity(kind.domain_label().len() + 2);
    info.extend_from_slice(kind.domain_label());
    info.extend_from_slice(&epoch.to_be_bytes());
    Ok(Zeroizing::new(hkdf32(master_key, &info)?))
}

fn aad(kind: Kind, vault_id: VaultId, blob_id: BlobId, header_prefix: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(kind.domain_label().len() + 16 + 16 + 4);
    out.extend_from_slice(kind.domain_label());
    out.extend_from_slice(&vault_id.as_bytes());
    out.extend_from_slice(&blob_id.as_bytes());
    out.extend_from_slice(header_prefix);
    out
}

fn cipher(key: &[u8; 32]) -> Result<XChaCha20Poly1305, Error> {
    XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(|_| Error::Authentication)
}

/// The bucket a writer of `kind` pads to.
const fn bucket_len(kind: Kind) -> usize {
    match kind {
        Kind::Manifest => FINE_BUCKET_LEN,
        _ => PAD_BUCKET_LEN,
    }
}

fn padded_len(content_len: usize, bucket: usize) -> Option<usize> {
    let total = content_len.checked_add(8)?;
    total.div_ceil(bucket).checked_mul(bucket)
}

fn seal_with_nonce(
    master_key: &[u8; 32],
    kind: Kind,
    epoch: u16,
    vault_id: VaultId,
    blob_id: BlobId,
    plaintext: &[u8],
    nonce: [u8; NONCE_LEN],
) -> Result<Vec<u8>, Error> {
    let key = subkey(master_key, kind, epoch)?;
    let cipher = cipher(&key)?;
    drop(key);
    let orig_len = u64::try_from(plaintext.len()).map_err(|_| Error::LengthOutOfRange)?;
    let padded = padded_len(plaintext.len(), bucket_len(kind)).ok_or(Error::LengthOutOfRange)?;
    let total = HEADER_LEN
        .checked_add(padded)
        .and_then(|n| n.checked_add(TAG_LEN))
        .ok_or(Error::LengthOutOfRange)?;
    // One buffer: header, then the padded body encrypted in place, then the
    // tag. It holds plaintext until the encryption below, so it is wiped on
    // every early return.
    let mut out = Zeroizing::new(Vec::with_capacity(total));
    out.push(ENVELOPE_VERSION);
    out.push(kind.byte());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&orig_len.to_le_bytes());
    out.extend_from_slice(plaintext);
    out.resize(HEADER_LEN + padded, 0);
    let (header, body) = out.split_at_mut(HEADER_LEN);
    let aad = aad(
        kind,
        vault_id,
        blob_id,
        header.get(..4).ok_or(Error::TooShort)?,
    );
    let tag = cipher
        .encrypt_inout_detached(&x_nonce(&nonce)?, &aad, body.into())
        .map_err(|_| Error::Authentication)?;
    out.extend_from_slice(&tag);
    Ok(core::mem::take(&mut *out))
}

/// Seals `plaintext` into one envelope. The nonce is drawn from `rng` inside
/// this call — by design there is no nonce argument (§7.3 seal-once).
///
/// ```
/// use delu_crypt::{Kind, VaultId, BlobId, seal, open};
/// use delu_ports::RandomSource;
///
/// struct Counter(u8);
/// impl RandomSource for Counter {
///     fn fill(&mut self, dest: &mut [u8]) -> Result<(), delu_ports::PortError> {
///         for slot in dest.iter_mut() { *slot = self.0; self.0 = self.0.wrapping_add(1); }
///         Ok(())
///     }
/// }
///
/// let key = [7u8; 32];
/// let (vault, blob) = (VaultId::from_bytes([1; 16]), BlobId::from_bytes([2; 16]));
/// let mut rng = Counter(9);
/// let sealed = seal(&mut rng, &key, Kind::DataBlob, 1, vault, blob, b"note text")?;
/// let opened = open(&key, Kind::DataBlob, vault, blob, &sealed)?;
/// assert_eq!(opened.plaintext.as_slice(), b"note text");
/// assert_eq!((opened.kind, opened.epoch), (Kind::DataBlob, 1));
/// # Ok::<(), delu_crypt::Error>(())
/// ```
///
/// # Errors
/// [`Error::Random`] if the entropy source fails, [`Error::LengthOutOfRange`]
/// for a plaintext that cannot be length-prefixed.
pub fn seal<R: RandomSource>(
    rng: &mut R,
    master_key: &[u8; 32],
    kind: Kind,
    epoch: u16,
    vault_id: VaultId,
    blob_id: BlobId,
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    let mut nonce = [0u8; NONCE_LEN];
    rng.fill(&mut nonce)?;
    seal_with_nonce(master_key, kind, epoch, vault_id, blob_id, plaintext, nonce)
}

/// Opens an envelope the caller has already identified by kind and domain;
/// `expected` is the object's context (vault feed vs share, data vs
/// manifest), taken from the caller, never inferred by trying keys (§7.3).
/// Exactly one subkey is derived, and a header kind byte that differs from
/// `expected` is refused before any key work.
///
/// # Errors
/// [`Error::TooShort`] for a truncated envelope, [`Error::UnknownVersion`]
/// for a version this build does not know, [`Error::UnknownKind`] for a
/// kind byte outside `expected`'s domain registry (a newer client's kind:
/// keep the bytes, stop pushing), [`Error::KindMismatch`] when the header
/// kind byte is another registered kind, [`Error::Authentication`] for a
/// wrong key or any tampered byte (header, ids, nonce or ciphertext),
/// [`Error::BadPadding`] for non-canonical padding inside an authenticated
/// plaintext.
pub fn open(
    master_key: &[u8; 32],
    expected: Kind,
    vault_id: VaultId,
    blob_id: BlobId,
    envelope: &[u8],
) -> Result<OpenedEnvelope, Error> {
    let header = parse_header(envelope)?;
    if envelope.len() < HEADER_LEN + TAG_LEN {
        return Err(Error::TooShort);
    }
    if header.kind_byte != expected.byte() {
        if Kind::from_domain_byte(expected.is_share(), header.kind_byte).is_none() {
            return Err(Error::UnknownKind(header.kind_byte));
        }
        return Err(Error::KindMismatch {
            expected: expected.byte(),
            found: header.kind_byte,
        });
    }
    open_as(master_key, expected, vault_id, blob_id, envelope, &header)
}

fn open_as(
    master_key: &[u8; 32],
    kind: Kind,
    vault_id: VaultId,
    blob_id: BlobId,
    envelope: &[u8],
    header: &EnvelopeHeader,
) -> Result<OpenedEnvelope, Error> {
    let key = subkey(master_key, kind, header.epoch)?;
    let cipher = cipher(&key)?;
    drop(key);
    let aad = aad(
        kind,
        vault_id,
        blob_id,
        envelope.get(..4).ok_or(Error::TooShort)?,
    );
    let tag_start = envelope
        .len()
        .checked_sub(TAG_LEN)
        .filter(|&n| n >= HEADER_LEN)
        .ok_or(Error::TooShort)?;
    let ciphertext = envelope.get(HEADER_LEN..tag_start).ok_or(Error::TooShort)?;
    let tag = chacha20poly1305::Tag::try_from(envelope.get(tag_start..).ok_or(Error::TooShort)?)
        .map_err(|_| Error::TooShort)?;
    // The one copy: the ciphertext, decrypted in place, then trimmed to the
    // content in place.
    let mut body = Zeroizing::new(ciphertext.to_vec());
    cipher
        .decrypt_inout_detached(
            &x_nonce(&header.nonce)?,
            &aad,
            body.as_mut_slice().into(),
            &tag,
        )
        .map_err(|_| Error::Authentication)?;
    let mut len_bytes = [0u8; 8];
    len_bytes.copy_from_slice(body.get(..8).ok_or(Error::BadPadding)?);
    let orig_len =
        usize::try_from(u64::from_le_bytes(len_bytes)).map_err(|_| Error::LengthOutOfRange)?;
    let content_end = 8usize
        .checked_add(orig_len)
        .ok_or(Error::LengthOutOfRange)?;
    if content_end > body.len() {
        return Err(Error::LengthOutOfRange);
    }
    // Two lengths for a content of a vault object: an app that is out refuses
    // any other for good, so the finer one is taken before it is written. Share
    // links are out already, and keep one.
    let finer = if kind.is_share() {
        PAD_BUCKET_LEN
    } else {
        FINE_BUCKET_LEN
    };
    if ![finer, PAD_BUCKET_LEN]
        .iter()
        .any(|&bucket| padded_len(orig_len, bucket) == Some(body.len()))
    {
        return Err(Error::BadPadding);
    }
    if body
        .get(content_end..)
        .is_none_or(|pad| pad.iter().any(|&b| b != 0))
    {
        return Err(Error::BadPadding);
    }
    body.truncate(content_end);
    body.drain(..8);
    Ok(OpenedEnvelope {
        kind,
        epoch: header.epoch,
        plaintext: body,
    })
}

/// A sealer that remembers every nonce it has drawn (per domain and epoch)
/// for its lifetime and refuses a repeat with [`Error::NonceReuseRefused`]
/// instead of sealing twice under one nonce.
///
/// One `Sealer` covers one sync round for one vault: the remembered set is
/// bounded by the seals in that round, and the sealed bytes (not the nonces)
/// are what the caller persists (§7.3 write-ahead).
#[derive(Debug, Default)]
pub struct Sealer {
    used: HashSet<(u8, u16, [u8; NONCE_LEN])>,
}

impl Sealer {
    /// A sealer with no nonces drawn yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many nonces this sealer has drawn.
    #[must_use]
    pub fn drawn(&self) -> usize {
        self.used.len()
    }

    /// Seals like [`seal`], refusing a nonce this sealer has already used for
    /// the same domain and epoch.
    ///
    /// # Errors
    /// [`Error::NonceReuseRefused`] on a repeated draw, or as [`seal`].
    // Reason: every seal input the free `seal` takes is required here too; the
    // nonce is the one input this wrapper-adds tracking for, never a caller value.
    #[allow(clippy::too_many_arguments)]
    pub fn seal<R: RandomSource>(
        &mut self,
        rng: &mut R,
        master_key: &[u8; 32],
        kind: Kind,
        epoch: u16,
        vault_id: VaultId,
        blob_id: BlobId,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, Error> {
        let mut nonce = [0u8; NONCE_LEN];
        rng.fill(&mut nonce)?;
        let is_share = u8::from(kind.is_share());
        if !self.used.insert((is_share, epoch, nonce)) {
            return Err(Error::NonceReuseRefused);
        }
        seal_with_nonce(master_key, kind, epoch, vault_id, blob_id, plaintext, nonce)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_ports::SequenceRandomSource;

    fn setup() -> ([u8; 32], VaultId, BlobId) {
        (
            [7u8; 32],
            VaultId::from_bytes([1; 16]),
            BlobId::from_bytes([2; 16]),
        )
    }

    fn sealed_note() -> Vec<u8> {
        let (key, vault, blob) = setup();
        let mut rng = SequenceRandomSource::repeated(9);
        seal(&mut rng, &key, Kind::DataBlob, 1, vault, blob, b"note text").expect("seal")
    }

    #[test]
    fn kind_registry_is_closed() {
        for (share, byte, expect) in [
            (false, 0u8, None),
            (false, 1, Some(Kind::DataBlob)),
            (false, 2, Some(Kind::Manifest)),
            (false, 3, Some(Kind::SnapshotManifest)),
            (false, 4, Some(Kind::SecretBundle)),
            (false, 5, Some(Kind::RootManifest)),
            (false, 6, None),
            (true, 1, Some(Kind::ShareData)),
            (true, 2, Some(Kind::ShareManifest)),
            (true, 3, None),
            (true, 4, None),
        ] {
            assert_eq!(Kind::from_domain_byte(share, byte), expect);
        }
        assert_eq!(SYNC_LABEL, b"delu-sync-blob-v1");
        assert_eq!(SHARE_LABEL, b"delu-share-blob-v1");
    }

    #[test]
    fn roundtrip_sizes() {
        let (key, vault, blob) = setup();
        for len in [
            0usize, 1, 100, 16_375, 16_376, 16_384, 16_385, 40_000, 1_048_576,
        ] {
            let content = vec![0x5Au8; len];
            let mut rng = SequenceRandomSource::new((0u8..=255).cycle().take(64).collect());
            let sealed =
                seal(&mut rng, &key, Kind::Manifest, 3, vault, blob, &content).expect("seal");
            let opened = open(&key, Kind::Manifest, vault, blob, &sealed).expect("open");
            assert_eq!(opened.plaintext.as_slice(), content.as_slice(), "len {len}");
            assert_eq!((opened.kind, opened.epoch), (Kind::Manifest, 3));
        }
    }

    #[test]
    fn share_kinds_open_in_share_domain() {
        let (key, vault, blob) = setup();
        let mut rng = SequenceRandomSource::repeated(3);
        let sealed = seal(
            &mut rng,
            &key,
            Kind::ShareManifest,
            1,
            vault,
            blob,
            b"share",
        )
        .expect("seal");
        assert_eq!(
            open(&key, Kind::ShareManifest, vault, blob, &sealed)
                .expect("open")
                .kind,
            Kind::ShareManifest
        );
        // The caller states the domain: the same key bytes under the sync
        // reading fail authentication, never fall through (I1).
        assert_eq!(
            open(&key, Kind::Manifest, vault, blob, &sealed),
            Err(Error::Authentication)
        );
        let mut rng = SequenceRandomSource::repeated(4);
        let sync = seal(&mut rng, &key, Kind::Manifest, 1, vault, blob, b"share").expect("seal");
        assert_eq!(
            open(&key, Kind::ShareManifest, vault, blob, &sync),
            Err(Error::Authentication)
        );
        assert_eq!(
            open(&key, Kind::Manifest, vault, blob, &sync)
                .expect("open")
                .kind,
            Kind::Manifest
        );
        // A sync-only kind byte (3) is outside the share registry: unknown
        // there, decided before any key work.
        let mut rng = SequenceRandomSource::repeated(5);
        let snapshot = seal(
            &mut rng,
            &key,
            Kind::SnapshotManifest,
            1,
            vault,
            blob,
            b"snap",
        )
        .expect("seal");
        assert_eq!(
            open(&key, Kind::ShareManifest, vault, blob, &snapshot),
            Err(Error::UnknownKind(3))
        );
        // A registered share kind other than the expected one is a mismatch.
        let mut rng = SequenceRandomSource::repeated(6);
        let data = seal(&mut rng, &key, Kind::ShareData, 1, vault, blob, b"d").expect("seal");
        assert_eq!(
            open(&key, Kind::ShareManifest, vault, blob, &data),
            Err(Error::KindMismatch {
                expected: 2,
                found: 1
            })
        );
    }

    #[test]
    fn tampering_any_declared_field_fails() {
        let (key, vault, blob) = setup();
        let sealed = sealed_note();
        // Version: an unknown version is refused by name.
        let mut v = sealed.clone();
        v[0] = 2;
        assert_eq!(
            open(&key, Kind::DataBlob, vault, blob, &v),
            Err(Error::UnknownVersion(2))
        );
        // Any other kind byte is a mismatch against the expected kind,
        // decided before authentication (I1).
        let mut k = sealed.clone();
        k[1] = 9;
        assert_eq!(
            open(&key, Kind::DataBlob, vault, blob, &k),
            Err(Error::UnknownKind(9))
        );
        let mut k3 = sealed.clone();
        k3[1] = 3;
        assert_eq!(
            open(&key, Kind::DataBlob, vault, blob, &k3),
            Err(Error::KindMismatch {
                expected: 1,
                found: 3
            })
        );
        // Epoch bytes are AAD-bound and subkey-bound.
        let mut e = sealed.clone();
        e[3] ^= 1;
        assert_eq!(
            open(&key, Kind::DataBlob, vault, blob, &e),
            Err(Error::Authentication)
        );
        // Nonce, first ciphertext byte, last tag byte.
        for pos in [4usize, HEADER_LEN, sealed.len() - 1] {
            let mut t = sealed.clone();
            t[pos] ^= 0x40;
            assert_eq!(
                open(&key, Kind::DataBlob, vault, blob, &t),
                Err(Error::Authentication),
                "pos {pos}"
            );
        }
        // Wrong vault, wrong blob, wrong key: all authentication failures.
        assert_eq!(
            open(
                &key,
                Kind::DataBlob,
                VaultId::from_bytes([9; 16]),
                blob,
                &sealed
            ),
            Err(Error::Authentication)
        );
        assert_eq!(
            open(
                &key,
                Kind::DataBlob,
                vault,
                BlobId::from_bytes([9; 16]),
                &sealed
            ),
            Err(Error::Authentication)
        );
        assert_eq!(
            open(&[8u8; 32], Kind::DataBlob, vault, blob, &sealed),
            Err(Error::Authentication)
        );
    }

    #[test]
    fn truncation_fails_at_every_length() {
        let (key, vault, blob) = setup();
        let sealed = sealed_note();
        for len in 0..sealed.len() {
            assert!(
                open(&key, Kind::DataBlob, vault, blob, &sealed[..len]).is_err(),
                "len {len} opened"
            );
        }
        assert!(open(&key, Kind::DataBlob, vault, blob, &sealed).is_ok());
    }

    /// Seals a hand-built padded body (length prefix included) the way
    /// `seal` would, so the checks after a successful AEAD open are reached.
    fn seal_raw_body(body: &[u8]) -> Vec<u8> {
        use chacha20poly1305::aead::{Aead, Payload};
        let (key, vault, blob) = setup();
        let nonce = [5u8; NONCE_LEN];
        let mut out = vec![ENVELOPE_VERSION, Kind::DataBlob.byte()];
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&nonce);
        let aad = aad(Kind::DataBlob, vault, blob, &out[..4]);
        let cipher = cipher(&subkey(&key, Kind::DataBlob, 1).expect("subkey")).expect("cipher");
        let ct = cipher
            .encrypt(
                &x_nonce(&nonce).expect("nonce"),
                Payload {
                    msg: body,
                    aad: &aad,
                },
            )
            .expect("encrypt");
        out.extend_from_slice(&ct);
        out
    }

    fn body_with(len_prefix: u64, content: &[u8], padded: usize) -> Vec<u8> {
        let mut body = vec![0u8; padded];
        body[..8].copy_from_slice(&len_prefix.to_le_bytes());
        body[8..8 + content.len()].copy_from_slice(content);
        body
    }

    #[test]
    fn authenticated_bodies_with_bad_padding_or_length_are_refused() {
        let (key, vault, blob) = setup();
        let open_raw = |body: &[u8]| open(&key, Kind::DataBlob, vault, blob, &seal_raw_body(body));
        // The canonical body opens: the helper matches `seal`.
        let good = body_with(3, b"abc", PAD_BUCKET_LEN);
        assert_eq!(open_raw(&good).expect("open").plaintext.as_slice(), b"abc");
        // A non-zero byte in the padding.
        let mut dirty = good.clone();
        dirty[PAD_BUCKET_LEN - 1] = 1;
        assert_eq!(open_raw(&dirty), Err(Error::BadPadding));
        // A length prefix past the end of the body.
        let oversized = body_with(PAD_BUCKET_LEN as u64, b"abc", PAD_BUCKET_LEN);
        assert_eq!(open_raw(&oversized), Err(Error::LengthOutOfRange));
        let huge = body_with(u64::MAX, b"abc", PAD_BUCKET_LEN);
        assert!(matches!(open_raw(&huge), Err(Error::LengthOutOfRange)));
        // Two buckets for three bytes: not the minimal bucket.
        let wide = body_with(3, b"abc", 2 * PAD_BUCKET_LEN);
        assert_eq!(open_raw(&wide), Err(Error::BadPadding));
        // Not a multiple of the bucket, and shorter than one bucket.
        let ragged = body_with(3, b"abc", PAD_BUCKET_LEN + 1);
        assert_eq!(open_raw(&ragged), Err(Error::BadPadding));
        let short = body_with(3, b"abc", 64);
        assert_eq!(open_raw(&short), Err(Error::BadPadding));
    }

    /// Seals `body` as `kind` by hand, with the inputs of `signed_change_vector`.
    fn seal_raw(kind: Kind, body: &[u8]) -> Vec<u8> {
        use chacha20poly1305::aead::{Aead, Payload};
        let (key, vault, blob) = setup();
        let nonce = [9u8; NONCE_LEN];
        let mut out = vec![ENVELOPE_VERSION, kind.byte()];
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&nonce);
        let aad = aad(kind, vault, blob, &out[..4]);
        let cipher = cipher(&subkey(&key, kind, 1).expect("subkey")).expect("cipher");
        let ct = cipher
            .encrypt(
                &x_nonce(&nonce).expect("nonce"),
                Payload {
                    msg: body,
                    aad: &aad,
                },
            )
            .expect("encrypt");
        out.extend_from_slice(&ct);
        out
    }

    fn sealed_len(kind: Kind, content_len: usize) -> usize {
        let (key, vault, blob) = setup();
        let mut rng = SequenceRandomSource::repeated(9);
        let content = vec![0x5Au8; content_len];
        let sealed = seal(&mut rng, &key, kind, 1, vault, blob, &content).expect("seal");
        sealed.len() - HEADER_LEN - TAG_LEN
    }

    #[test]
    fn a_list_of_changes_is_padded_to_1_kib() {
        for (content, padded) in [(0, 1024), (1016, 1024), (1017, 2048), (20_000, 20 * 1024)] {
            assert_eq!(sealed_len(Kind::Manifest, content), padded, "{content}");
        }
        for kind in [
            Kind::DataBlob,
            Kind::SnapshotManifest,
            Kind::SecretBundle,
            Kind::RootManifest,
            Kind::ShareData,
            Kind::ShareManifest,
        ] {
            assert_eq!(sealed_len(kind, 2), 16 * 1024, "{kind:?}");
        }
    }

    const VAULT_KINDS: [Kind; 5] = [
        Kind::DataBlob,
        Kind::Manifest,
        Kind::SnapshotManifest,
        Kind::SecretBundle,
        Kind::RootManifest,
    ];

    fn open_padded(kind: Kind, len: usize) -> Result<Vec<u8>, Error> {
        let (key, vault, blob) = setup();
        let body = body_with(3, b"abc", len);
        open(&key, kind, vault, blob, &seal_raw(kind, &body)).map(|o| o.plaintext.to_vec())
    }

    #[test]
    fn every_vault_object_opens_at_either_length() {
        for kind in VAULT_KINDS {
            for len in [1024, 16 * 1024] {
                assert_eq!(
                    open_padded(kind, len),
                    Ok(b"abc".to_vec()),
                    "{kind:?} {len}"
                );
            }
        }
    }

    #[test]
    fn any_other_length_is_refused() {
        for kind in VAULT_KINDS {
            for len in [512, 1025, 2048, 15 * 1024, 17 * 1024, 32 * 1024] {
                assert_eq!(
                    open_padded(kind, len),
                    Err(Error::BadPadding),
                    "{kind:?} {len}"
                );
            }
            let (key, vault, blob) = setup();
            let mut dirty = body_with(3, b"abc", 1024);
            dirty[1023] = 1;
            assert_eq!(
                open(&key, kind, vault, blob, &seal_raw(kind, &dirty)),
                Err(Error::BadPadding),
                "{kind:?}"
            );
        }
    }

    /// Share links are out in apps that take 16 KiB only.
    #[test]
    fn a_share_object_of_1_kib_is_refused() {
        for kind in [Kind::ShareData, Kind::ShareManifest] {
            assert_eq!(open_padded(kind, 1024), Err(Error::BadPadding), "{kind:?}");
            assert_eq!(
                open_padded(kind, 16 * 1024),
                Ok(b"abc".to_vec()),
                "{kind:?}"
            );
        }
    }

    /// The bytes written before the 1 KiB steps, which trial libraries hold:
    /// the hash and trailer are `signed_change_vector`'s as it was then.
    #[test]
    fn one_of_16_kib_still_opens() {
        const HASH: &str = "da67c04999c810e3f323315412505b65ce5b363304964f7fc5ffc6eb65bb44be";
        const TRAILER: &str = "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7ca9fa78984f98abb0c4ac3dc23954128a717f6839e504ad96b74b97175543b95b33cbbda388308903f3aed2267677a8489256944610da884a668a0dde59ab0800";
        let (key, vault, blob) = setup();
        let mut stored = seal_raw(Kind::Manifest, &body_with(2, b"{}", 16 * 1024));
        assert_eq!(crate::hash::content_hash(&stored).to_string(), HASH);
        let opened = open(&key, Kind::Manifest, vault, blob, &stored).expect("open");
        assert_eq!(opened.plaintext.as_slice(), b"{}");
        stored.extend(crate::hash::hex_decode(TRAILER).expect("hex"));
        crate::change::verify_change(&stored, vault, blob).expect("signature");
    }

    #[test]
    fn a_cut_or_lengthened_one_is_refused() {
        let (key, vault, blob) = setup();
        let mut rng = SequenceRandomSource::repeated(9);
        let content = vec![0x5Au8; 3000];
        let sealed = seal(&mut rng, &key, Kind::Manifest, 1, vault, blob, &content).expect("seal");
        assert_eq!(sealed.len(), HEADER_LEN + 3 * 1024 + TAG_LEN);
        let refused = |bytes: &[u8]| open(&key, Kind::Manifest, vault, blob, bytes).is_err();
        for len in 0..sealed.len() {
            assert!(refused(&sealed[..len]), "cut to {len} opened");
        }
        for extra in [1, 1024, 13 * 1024] {
            let mut longer = sealed.clone();
            longer.resize(sealed.len() + extra, 0);
            assert!(refused(&longer), "{extra} longer opened");
        }
        // An old one cut down to a length that would now be allowed.
        let old = seal_raw(Kind::Manifest, &body_with(2, b"{}", 16 * 1024));
        assert!(refused(&old[..HEADER_LEN + 1024 + TAG_LEN]));
    }

    #[test]
    fn opened_envelope_debug_hides_plaintext() {
        let (key, vault, blob) = setup();
        let opened = open(&key, Kind::DataBlob, vault, blob, &sealed_note()).expect("open");
        let shown = format!("{opened:?}");
        assert!(!shown.contains("note"), "{shown}");
        // "note text" as bytes would print as 110, 111, ...
        assert!(!shown.contains("110"), "{shown}");
        assert!(shown.contains("plaintext_len: 9"), "{shown}");
        assert!(shown.contains("DataBlob"), "{shown}");
    }

    #[test]
    fn nonce_reuse_is_refused_by_sealer() {
        let (key, vault, blob) = setup();
        let mut sealer = Sealer::new();
        let mut rng = SequenceRandomSource::repeated(0);
        sealer
            .seal(&mut rng, &key, Kind::DataBlob, 1, vault, blob, b"one")
            .expect("first");
        assert_eq!(
            sealer.seal(&mut rng, &key, Kind::DataBlob, 1, vault, blob, b"two"),
            Err(Error::NonceReuseRefused)
        );
        // The same nonce under a different epoch is a different subkey: allowed.
        assert!(
            sealer
                .seal(&mut rng, &key, Kind::DataBlob, 2, vault, blob, b"two")
                .is_ok()
        );
        assert_eq!(sealer.drawn(), 2);
    }

    #[test]
    fn resealing_draws_a_fresh_nonce_and_resending_is_identical() {
        let (key, vault, blob) = setup();
        let mut rng = SequenceRandomSource::new((0u8..=255).collect());
        let a = seal(&mut rng, &key, Kind::DataBlob, 1, vault, blob, b"same").expect("a");
        let b = seal(&mut rng, &key, Kind::DataBlob, 1, vault, blob, b"same").expect("b");
        assert_ne!(a, b);
        // Write-ahead: the stored bytes reopen identically, every time.
        assert_eq!(
            open(&key, Kind::DataBlob, vault, blob, &a),
            open(&key, Kind::DataBlob, vault, blob, &a)
        );
    }
}
