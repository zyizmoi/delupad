//! Vault manifests (§7.4): the encrypted JSON objects that name file
//! contents by content hash. Slice 3 writes real snapshot manifests (for
//! roster enrolment after pairing/recovery); the graph fold and three-way
//! merge that consume delta manifests are slice 4.
//!
//! Unknown fields survive a decode→encode round-trip (`extra` flatten
//! maps), so an older client never erases a newer client's per-entry field
//! (§7.4 "unknown fields survive"). An unknown `"v"` is refused here; the
//! caller (slice 4) owns the stop-pushing banner.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::str::FromStr;

use delu_crypt::{BlobId, ContentHash};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Manifest format version written by this build.
pub const MANIFEST_VERSION: u32 = 2;

/// Why a manifest would not decode.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ManifestError {
    /// Not JSON, or JSON of the wrong shape.
    #[error("manifest is not valid JSON")]
    Json,
    /// A manifest version this build does not know; stop pushing (§7.3).
    #[error("unknown manifest version {0}")]
    UnknownVersion(u32),
}

/// Reads only `"v"` first (review M5): a newer format that drops a
/// required field must still report `UnknownVersion`, not `Json`.
fn check_version(bytes: &[u8]) -> Result<(), ManifestError> {
    #[derive(serde::Deserialize)]
    struct VersionOnly {
        v: u64,
    }
    let only: VersionOnly = serde_json::from_slice(bytes).map_err(|_| ManifestError::Json)?;
    if only.v != u64::from(MANIFEST_VERSION) {
        return Err(ManifestError::UnknownVersion(
            u32::try_from(only.v).unwrap_or(u32::MAX),
        ));
    }
    Ok(())
}

/// Which note a file of the shared list is: 64 random bits, written as 13 Crockford characters.
/// It says nothing about the name or the text.
///
/// ```
/// use delu_sync::manifest::NoteId;
/// let id = NoteId::from_bytes([0xff; 8]);
/// assert_eq!(id.to_string(), "FZZZZZZZZZZZZ");
/// assert_eq!("FZZZZZZZZZZZZ".parse(), Ok(id));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteId(u64);

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl NoteId {
    /// The id from 8 random bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 8]) -> Self {
        Self(u64::from_be_bytes(bytes))
    }
}

impl fmt::Display for NoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for place in (0..13).rev() {
            let digit = usize::try_from((self.0 >> (5 * place)) & 31).unwrap_or(0);
            f.write_char(char::from(ALPHABET.get(digit).copied().unwrap_or(b'0')))?;
        }
        Ok(())
    }
}

impl FromStr for NoteId {
    type Err = ManifestError;

    fn from_str(text: &str) -> Result<Self, ManifestError> {
        let mut value = 0u64;
        if text.len() != 13 {
            return Err(ManifestError::Json);
        }
        for byte in text.bytes() {
            let digit = ALPHABET
                .iter()
                .position(|held| *held == byte)
                .and_then(|digit| u64::try_from(digit).ok())
                .ok_or(ManifestError::Json)?;
            value = value
                .checked_mul(32)
                .and_then(|value| value.checked_add(digit))
                .ok_or(ManifestError::Json)?;
        }
        Ok(Self(value))
    }
}

impl Serialize for NoteId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for NoteId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// The versions left out of a shared list (§7.2): path to the content hashes
/// no device holding one has merged yet.
pub type LeftOut = BTreeMap<String, BTreeSet<String>>;

/// One file entry: chunk blob ids (Crockford text, in order), total
/// plaintext size, and the hex SHA-256 of the full plaintext (§7.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    /// Blob ids in chunk order.
    pub b: Vec<String>,
    /// Total plaintext bytes across all chunks.
    pub sz: u64,
    /// Lowercase hex SHA-256 of the full plaintext.
    pub h: String,
    /// The note this file is. More than one id only where two notes were joined; none in
    /// Delupad's own files.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub n: BTreeSet<NoteId>,
    /// Fields this build does not know, preserved verbatim.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl ManifestEntry {
    /// Builds an entry for `plaintext` stored as `chunks`.
    #[must_use]
    pub fn from_chunks(chunks: &[BlobId], plaintext: &[u8]) -> Self {
        Self {
            b: chunks.iter().map(ToString::to_string).collect(),
            sz: u64::try_from(plaintext.len()).unwrap_or(u64::MAX),
            h: delu_crypt::content_hash(plaintext).to_string(),
            n: BTreeSet::new(),
            extra: serde_json::Map::new(),
        }
    }

    /// Whether two entries of one path are one note: an id in common, or the same bytes.
    pub(crate) fn same_note(&self, other: &Self) -> bool {
        self.h == other.h || self.n.iter().any(|id| other.n.contains(id))
    }

    /// Keeps which note this is and forgets its text: an entry of the synced list that is no
    /// base any more, so that nothing is deleted or merged because of it.
    pub(crate) fn lose_text(&mut self) {
        self.b.clear();
        self.h.clear();
        self.sz = 0;
    }

    /// The entry's content hash, parsed.
    #[must_use]
    pub fn content_hash(&self) -> Option<ContentHash> {
        self.h.parse().ok()
    }
}

/// One roster device in a snapshot manifest: fingerprint text, both public
/// keys (base64url), the name the writer knows (possibly empty for devices
/// whose name it has not seen), and scope (`"admin"` in v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterEntry {
    /// Device fingerprint (base64url text, §7.5).
    pub fingerprint: String,
    /// Ed25519 public key (base64url).
    pub ed_pub: String,
    /// X25519 public key (base64url).
    pub x25519_pub: String,
    /// Device name as the writer knows it (may be empty).
    pub name: String,
    /// Scope (`"admin"` in v1).
    pub scope: String,
    /// The device's signature over its own wrap key (base64url).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub wrap_sig: String,
    /// Fields this build does not know, preserved verbatim.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

/// The entry field saying when a device was added, in Unix milliseconds. It is
/// in `extra`, so a build that does not know it carries it on.
const ADDED: &str = "added";

impl RosterEntry {
    /// When the device was added to the vault, in Unix milliseconds; `None` in
    /// an entry written before this was kept.
    #[must_use]
    pub fn added_ms(&self) -> Option<u64> {
        self.extra.get(ADDED)?.as_u64()
    }

    /// Records when the device was added.
    #[must_use]
    pub(crate) fn added_at(mut self, now_ms: i64) -> Self {
        self.extra.insert(ADDED.to_owned(), now_ms.into());
        self
    }

    /// Takes `newer` in this entry's place. A device is added once, so the
    /// earliest time either copy gives stays.
    pub(crate) fn replace_with(&mut self, newer: Self) {
        let added = [self.added_ms(), newer.added_ms()]
            .into_iter()
            .flatten()
            .min();
        *self = newer;
        if let Some(added) = added {
            self.extra.insert(ADDED.to_owned(), added.into());
        }
    }
}

/// A snapshot manifest: the full file map plus the full device roster
/// (§7.4). Envelope kind 3. Snapshots reset the chain (no parents field).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    /// Format version (`v`).
    pub v: u32,
    /// Key epoch the manifest was written under.
    pub key_epoch: u16,
    /// Writer clock in Unix milliseconds (informational).
    pub at: i64,
    /// Writer device fingerprint (base64url text).
    pub device: String,
    /// Writer device name (shown in conflicts).
    pub device_name: String,
    /// Head manifest ids this snapshot replaces (empty only for the
    /// creation snapshot). Naming them keeps the graph single-headed at
    /// a snapshot instead of forking it (§7.4 revision).
    #[serde(default)]
    pub parents: Vec<String>,
    /// Each parent's id → the hex SHA-256 of its envelope, so no other bytes
    /// can take a parent's place.
    #[serde(default)]
    pub parent_hashes: BTreeMap<String, String>,
    /// Full path → entry map.
    pub files: BTreeMap<String, ManifestEntry>,
    /// Full device roster (the list rotation wraps go to, §7.2).
    pub roster: Vec<RosterEntry>,
    /// Every version left out of `files` (§7.2). Kept beside it, so that
    /// deleting a file does not delete the name.
    #[serde(default, skip_serializing_if = "LeftOut::is_empty")]
    pub left_out: LeftOut,
    /// Fields this build does not know, preserved verbatim.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl SnapshotManifest {
    /// Encodes to the JSON bytes sealed in an envelope.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Decodes a snapshot manifest, preserving unknown fields.
    ///
    /// # Errors
    /// [`ManifestError::Json`] for malformed JSON,
    /// [`ManifestError::UnknownVersion`] for a version this build lacks.
    pub fn decode(bytes: &[u8]) -> Result<Self, ManifestError> {
        check_version(bytes)?;
        let manifest: Self = serde_json::from_slice(bytes).map_err(|_| ManifestError::Json)?;
        Ok(manifest)
    }
}

/// A delta manifest against its `parents` (§7.4). Envelope kind 2. The
/// graph fold that consumes these is slice 4; the type is frozen here so
/// slice 3's snapshot writer and slice 4 share one format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaManifest {
    /// Format version (`v`).
    pub v: u32,
    /// Head manifest ids this delta applies on top of.
    pub parents: Vec<String>,
    /// Each parent's id → the hex SHA-256 of its envelope.
    #[serde(default)]
    pub parent_hashes: BTreeMap<String, String>,
    /// Key epoch the manifest was written under.
    pub key_epoch: u16,
    /// Writer clock in Unix milliseconds (informational).
    pub at: i64,
    /// Writer device fingerprint (base64url text).
    pub device: String,
    /// Writer device name (shown in conflicts).
    pub device_name: String,
    /// Path → entry upserts.
    pub upserts: BTreeMap<String, ManifestEntry>,
    /// Deleted paths.
    pub deletes: Vec<String>,
    /// The paths whose left-out versions change: each set replaces the
    /// path's, and an empty one clears it.
    #[serde(default, skip_serializing_if = "LeftOut::is_empty")]
    pub left_out: LeftOut,
    /// Fields this build does not know, preserved verbatim.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl DeltaManifest {
    /// Encodes to the JSON bytes sealed in an envelope.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Decodes a delta manifest, preserving unknown fields.
    ///
    /// # Errors
    /// [`ManifestError::Json`] or [`ManifestError::UnknownVersion`].
    pub fn decode(bytes: &[u8]) -> Result<Self, ManifestError> {
        check_version(bytes)?;
        let manifest: Self = serde_json::from_slice(bytes).map_err(|_| ManifestError::Json)?;
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> SnapshotManifest {
        SnapshotManifest {
            v: MANIFEST_VERSION,
            key_epoch: 1,
            at: 1_700_000_000_000,
            device: "AAAAAAAAAAAAAAAAAAAAAA".into(),
            device_name: "Laptop".into(),
            parents: Vec::new(),
            parent_hashes: BTreeMap::new(),
            files: BTreeMap::from([(
                "Essays/Plan.md".into(),
                ManifestEntry::from_chunks(&[BlobId::from_bytes([3; 16])], b"# Plan\n"),
            )]),
            roster: vec![RosterEntry {
                fingerprint: "AAAAAAAAAAAAAAAAAAAAAA".into(),
                ed_pub: "AA".into(),
                x25519_pub: "BB".into(),
                name: "Laptop".into(),
                wrap_sig: String::new(),
                scope: "admin".into(),
                extra: serde_json::Map::new(),
            }],
            left_out: LeftOut::new(),
            extra: serde_json::Map::new(),
        }
    }

    #[test]
    fn snapshot_roundtrip_and_unknown_fields_survive() {
        let mut manifest = snapshot();
        manifest
            .extra
            .insert("future_field".into(), serde_json::json!({"x": 1}));
        manifest
            .files
            .get_mut("Essays/Plan.md")
            .unwrap()
            .extra
            .insert("future_entry_field".into(), serde_json::json!("kept"));
        let decoded = SnapshotManifest::decode(&manifest.encode()).expect("decode");
        assert_eq!(decoded, manifest);
        assert_eq!(decoded.extra["future_field"]["x"], 1);
    }

    /// The versions a list left out are read back, and one with none is
    /// written without the field.
    #[test]
    fn left_out_versions_are_kept_and_not_written_when_empty() {
        let plain = snapshot();
        assert!(!String::from_utf8_lossy(&plain.encode()).contains("left_out"));
        let mut root = snapshot();
        root.left_out = LeftOut::from([("gone.md".into(), BTreeSet::from(["a".into()]))]);
        assert_eq!(SnapshotManifest::decode(&root.encode()), Ok(root));
    }

    #[test]
    fn unknown_version_and_junk_are_refused() {
        let mut future = snapshot();
        future.v = 99;
        assert_eq!(
            SnapshotManifest::decode(&future.encode()),
            Err(ManifestError::UnknownVersion(99))
        );
        assert_eq!(
            SnapshotManifest::decode(b"not json"),
            Err(ManifestError::Json)
        );
        assert_eq!(SnapshotManifest::decode(b"{}"), Err(ManifestError::Json));
    }

    #[test]
    fn entry_hash_matches_content() {
        let entry = ManifestEntry::from_chunks(&[BlobId::from_bytes([1; 16])], b"abc");
        assert_eq!(entry.h, delu_crypt::content_hash(b"abc").to_string());
        assert_eq!(entry.sz, 3);
        assert_eq!(entry.content_hash(), Some(delu_crypt::content_hash(b"abc")));
    }

    #[test]
    fn delta_roundtrip() {
        let delta = DeltaManifest {
            v: MANIFEST_VERSION,
            parents: vec!["AAAAAAAAAAAAAAAAAAAAAAAAAA".into()],
            parent_hashes: BTreeMap::from([("AAAAAAAAAAAAAAAAAAAAAAAAAA".into(), "0".repeat(64))]),
            key_epoch: 1,
            at: 42,
            device: "AAAAAAAAAAAAAAAAAAAAAA".into(),
            device_name: "Phone".into(),
            upserts: BTreeMap::new(),
            deletes: vec!["old.md".into()],
            left_out: LeftOut::from([("old.md".into(), BTreeSet::new())]),
            extra: serde_json::Map::new(),
        };
        assert_eq!(DeltaManifest::decode(&delta.encode()), Ok(delta));
    }

    #[test]
    fn newer_version_is_reported_before_shape() {
        assert_eq!(
            SnapshotManifest::decode(br#"{"v":3}"#),
            Err(ManifestError::UnknownVersion(3))
        );
        assert_eq!(
            DeltaManifest::decode(br#"{"v":99}"#),
            Err(ManifestError::UnknownVersion(99))
        );
        assert_eq!(SnapshotManifest::decode(br"{}"), Err(ManifestError::Json));
    }
}
