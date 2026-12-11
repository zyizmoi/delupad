//! The [`Store`] port and its in-memory implementation.
//!
//! The handler core (see `handler`) holds all protocol logic — sequencing,
//! authorisation order, rate limits, pairing state machines, error codes —
//! and asks the store only for persistence-shaped operations. Adapters
//! (SQLite/filesystem for self-hosting, Durable Object + R2 for the hosted
//! Worker) implement the same trait later without touching the handler.
//!
//! Two store behaviours carry protocol weight and are worth naming:
//!
//! - **Authorise first, write second** (§7.5): the handler verifies the
//!   request signature before calling any mutating store method, and
//!   [`Store::put_blob`] is create-only — it refuses to overwrite an
//!   existing blob id whose bytes differ, and answers "exists, same bytes"
//!   for an idempotent re-PUT without appending a second change row.
//! - **The change log is append-only and unpruned in v1** (§7.4): sequence
//!   numbers start at 1 and never repeat for one vault.

use std::collections::{HashMap, HashSet};

use delu_crypt::{BlobId, PairingId, VaultId, content_hash};

/// Why a store operation failed. The handler maps these to protocol codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// A vault with this id already exists.
    #[error("vault exists")]
    VaultExists,
    /// No vault with this id.
    #[error("vault not found")]
    VaultNotFound,
    /// A device with this fingerprint is already enrolled.
    #[error("device exists")]
    DeviceExists,
    /// No enrolled device with this fingerprint.
    #[error("device not found")]
    DeviceNotFound,
    /// No pairing session in this state or at all.
    #[error("pairing not found")]
    PairingNotFound,
}

/// A vault's lifecycle state (§7.5 deletion: soft-delete, then purge).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultState {
    /// Accepting calls.
    Active,
    /// Soft-deleted at `since_ms`; all calls answer `410 vault_deleting`
    /// except a signed cancel, and the vault is purged 7 days later.
    Deleting {
        /// When the delete began, Unix milliseconds.
        since_ms: i64,
    },
}

/// What the server stores per vault: the recovery slot and enrolment public
/// key as opaque/public values (§7.2), never any vault key material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultRecord {
    /// The vault id.
    pub vault_id: VaultId,
    /// The recovery slot bytes (opaque to the server, at most 4 KiB).
    pub slot: Vec<u8>,
    /// The enrolment public key derived from the vault key (public half only).
    pub enrol_pub: [u8; 32],
    /// Lifecycle state.
    pub state: VaultState,
}

/// One enrolled device (§7.2). In v1 every device is `admin`; the scope field
/// stays so finer scopes need no format change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRecord {
    /// `SHA-256(ed_pub)[0..16]`.
    pub fingerprint: [u8; 16],
    /// Ed25519 public key.
    pub ed_pub: [u8; 32],
    /// X25519 public key.
    pub x25519_pub: [u8; 32],
    /// Scope (`"admin"` in v1).
    pub scope: String,
}

/// One row of the change feed (§7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeEntry {
    /// Per-vault sequence number, strictly increasing from 1.
    pub seq: u64,
    /// The committed blob.
    pub blob_id: BlobId,
    /// Stored envelope size in bytes.
    pub size: u64,
    /// Envelope kind byte (`header[1]`), or 0 for a body too short to have one.
    pub kind: u8,
}

/// Pairing session state machine (§7.2): open, joiner sealed in, approved
/// (wrap waiting to be collected once), then the record is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingState {
    /// Opened; no join message yet.
    Open,
    /// The joiner's sealed message is stored.
    Joined,
    /// The approver's sealed wrap is stored for one collection.
    Approved,
}

/// A pairing session as stored server-side. The server never sees the
/// pairing secret, the join message plaintext, or the vault key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingRecord {
    /// The vault being joined.
    pub vault_id: VaultId,
    /// The session id from the QR.
    pub pairing_id: PairingId,
    /// Expiry, Unix milliseconds (10 minutes after creation).
    pub expires_at_ms: i64,
    /// The sealed join message bytes, once submitted.
    pub join_sealed: Option<Vec<u8>>,
    /// The sealed, signed wrap bytes, once approved.
    pub wrap_sealed: Option<Vec<u8>>,
    /// Session state.
    pub state: PairingState,
}

/// A single-use recovery challenge (§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChallengeRecord {
    /// Random challenge bytes the recovered device signs.
    pub challenge: [u8; 32],
    /// Expiry, Unix milliseconds (10 minutes after issue).
    pub expires_at_ms: i64,
}

/// Outcome of a create-only blob put (§7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutOutcome {
    /// Stored now; sequenced at `seq`.
    Created {
        /// The new sequence number.
        seq: u64,
    },
    /// The same id and same bytes were already stored; no new sequence row.
    ExistsSame {
        /// The sequence number from the first store.
        seq: u64,
    },
    /// The id exists with different bytes; nothing was overwritten.
    Conflict,
    /// No such vault.
    VaultNotFound,
}

/// Rate-limit classes with per-vault fixed windows (§7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateClass {
    /// Blob PUTs (120/min hosted default).
    Put,
    /// Blob GETs (600/min).
    GetBlob,
    /// Change-feed polls (60/min).
    Changes,
}

/// Persistence operations the handler needs, and nothing else.
///
/// All methods are synchronous and take `&mut self` where they write: the
/// Durable Object adapter is single-threaded per vault, and the self-host
/// adapter locks around one call, so the core never needs async or interior
/// mutability.
pub trait Store {
    /// The vault record, if it exists (any state).
    fn vault(&self, vault_id: &VaultId) -> Option<VaultRecord>;
    /// Creates a vault.
    ///
    /// # Errors
    /// [`StoreError::VaultExists`] if taken.
    fn create_vault(&mut self, record: VaultRecord) -> Result<(), StoreError>;
    /// Replaces a vault's lifecycle state.
    ///
    /// # Errors
    /// [`StoreError::VaultNotFound`] if there is no such vault.
    fn set_vault_state(&mut self, vault_id: &VaultId, state: VaultState) -> Result<(), StoreError>;
    /// Physically removes a vault and everything stored under it (purge).
    fn purge_vault(&mut self, vault_id: &VaultId);

    /// An enrolled device by fingerprint.
    fn device(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<DeviceRecord>;
    /// All enrolled devices, sorted by fingerprint.
    fn devices(&self, vault_id: &VaultId) -> Vec<DeviceRecord>;
    /// Enrols a device (clearing any revoked tombstone for its fingerprint).
    ///
    /// # Errors
    /// [`StoreError::VaultNotFound`] or [`StoreError::DeviceExists`].
    fn add_device(&mut self, vault_id: &VaultId, record: DeviceRecord) -> Result<(), StoreError>;
    /// Revokes a device: deletes its keys and leaves a fingerprint tombstone
    /// so later calls answer `revoked`, not `bad_signature`.
    ///
    /// # Errors
    /// [`StoreError::DeviceNotFound`] if not enrolled.
    fn remove_device(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
    ) -> Result<(), StoreError>;
    /// Whether this fingerprint was revoked from this vault.
    fn is_revoked(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> bool;

    /// Create-only blob store (§7.5): never overwrites existing bytes.
    fn put_blob(
        &mut self,
        vault_id: &VaultId,
        blob_id: BlobId,
        bytes: Vec<u8>,
        kind_byte: u8,
    ) -> PutOutcome;
    /// Stored envelope bytes, if present.
    fn get_blob(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<Vec<u8>>;
    /// One page of the change feed after `since`, plus whether more follow.
    fn changes(&self, vault_id: &VaultId, since: u64, limit: usize) -> (Vec<ChangeEntry>, bool);

    /// A pairing session, if present.
    fn pairing(&self, vault_id: &VaultId, pairing_id: &PairingId) -> Option<PairingRecord>;
    /// Stores a new pairing session.
    ///
    /// # Errors
    /// [`StoreError::VaultNotFound`], or [`StoreError::PairingNotFound`] if the id is taken.
    fn put_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError>;
    /// Replaces a pairing session (same vault and id).
    ///
    /// # Errors
    /// [`StoreError::PairingNotFound`] if there is no such session.
    fn update_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError>;
    /// Deletes a pairing session (expiry, or after the wrap is collected).
    fn delete_pairing(&mut self, vault_id: &VaultId, pairing_id: &PairingId);

    /// Outstanding recovery challenges for this vault (a few at most; junk
    /// attempts never consume them — only a verified signature does, M1).
    fn challenges(&self, vault_id: &VaultId) -> Vec<ChallengeRecord>;
    /// Adds a challenge, keeping at most the newest four outstanding.
    fn set_challenge(&mut self, vault_id: &VaultId, record: ChallengeRecord);
    /// Consumes the matching outstanding challenge after a verified signature.
    fn consume_challenge(&mut self, vault_id: &VaultId, challenge: &[u8; 32]) -> bool;

    /// Whether this device already used `nonce_text` on an admin-class call
    /// within the retention window; expired records are pruned on access (M4).
    fn replay_seen(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        nonce_text: &str,
        now_ms: i64,
    ) -> bool;
    /// Records an accepted admin-class nonce (with its timestamp) for this device.
    fn record_replay(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        nonce_text: String,
        now_ms: i64,
    );

    /// Counts one hit in the current fixed window for `class`; returns false
    /// (and does not count further) when `limit` is already reached.
    fn rate_allow(&mut self, vault_id: &VaultId, class: RateClass, now_ms: i64, limit: u32)
    -> bool;
    /// Counts one recovery-enrolment attempt in the trailing hour; returns
    /// false when `limit` attempts already happened in that hour.
    fn recovery_allow(&mut self, vault_id: &VaultId, now_ms: i64, limit: u32) -> bool;
}

#[derive(Debug, Clone)]
struct BlobRecord {
    bytes: Vec<u8>,
    sha256: [u8; 32],
    seq: u64,
}

type ReplayLog = HashMap<(VaultId, [u8; 16]), Vec<(String, i64)>>;

/// [`Store`] over plain maps. This is the conformance-suite store and the
/// shape the SQL adapters mirror; it is never the shipped hosting backend.
#[derive(Debug, Default)]
pub struct MemoryStore {
    vaults: HashMap<VaultId, VaultRecord>,
    devices: HashMap<(VaultId, [u8; 16]), DeviceRecord>,
    revoked: HashSet<(VaultId, [u8; 16])>,
    blobs: HashMap<(VaultId, BlobId), BlobRecord>,
    last_seq: HashMap<VaultId, u64>,
    changes: HashMap<VaultId, Vec<ChangeEntry>>,
    pairings: HashMap<(VaultId, PairingId), PairingRecord>,
    challenges: HashMap<VaultId, Vec<ChallengeRecord>>,
    replay: ReplayLog,
    rate: HashMap<(VaultId, RateClass, i64), u32>,
    recovery_attempts: HashMap<VaultId, Vec<i64>>,
}

impl MemoryStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Test/diagnostic counts: stored blobs and change rows for a vault.
    /// Production adapters do not need these; conformance uses them to prove
    /// a refused request wrote nothing.
    #[must_use]
    pub fn blob_count(&self, vault_id: &VaultId) -> usize {
        self.blobs.keys().filter(|(v, _)| v == vault_id).count()
    }

    /// Rows in a vault's change log.
    #[must_use]
    pub fn change_count(&self, vault_id: &VaultId) -> usize {
        self.changes.get(vault_id).map_or(0, Vec::len)
    }
}

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
/// Newest recovery challenges kept outstanding per vault (M1).
pub const MAX_OUTSTANDING_CHALLENGES: usize = 4;
/// How long an admin-call nonce record is kept: twice the 5-minute clock
/// window, after which the same signed request is stale anyway (M4).
pub const REPLAY_RETENTION_MS: i64 = 600_000;

impl Store for MemoryStore {
    fn vault(&self, vault_id: &VaultId) -> Option<VaultRecord> {
        self.vaults.get(vault_id).cloned()
    }

    fn create_vault(&mut self, record: VaultRecord) -> Result<(), StoreError> {
        if self.vaults.contains_key(&record.vault_id) {
            return Err(StoreError::VaultExists);
        }
        self.vaults.insert(record.vault_id, record);
        Ok(())
    }

    fn set_vault_state(&mut self, vault_id: &VaultId, state: VaultState) -> Result<(), StoreError> {
        let record = self
            .vaults
            .get_mut(vault_id)
            .ok_or(StoreError::VaultNotFound)?;
        record.state = state;
        Ok(())
    }

    fn purge_vault(&mut self, vault_id: &VaultId) {
        self.vaults.remove(vault_id);
        self.devices.retain(|(v, _), _| v != vault_id);
        self.revoked.retain(|(v, _)| v != vault_id);
        self.blobs.retain(|(v, _), _| v != vault_id);
        self.last_seq.remove(vault_id);
        self.changes.remove(vault_id);
        self.pairings.retain(|(v, _), _| v != vault_id);
        self.challenges.remove(vault_id);
        self.replay.retain(|(v, _), _| v != vault_id);
        self.rate.retain(|(v, _, _), _| v != vault_id);
        self.recovery_attempts.remove(vault_id);
    }

    fn device(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<DeviceRecord> {
        self.devices.get(&(*vault_id, *fingerprint)).cloned()
    }

    fn devices(&self, vault_id: &VaultId) -> Vec<DeviceRecord> {
        let mut out: Vec<DeviceRecord> = self
            .devices
            .iter()
            .filter(|((v, _), _)| v == vault_id)
            .map(|(_, record)| record.clone())
            .collect();
        out.sort_by_key(|record| record.fingerprint);
        out
    }

    fn add_device(&mut self, vault_id: &VaultId, record: DeviceRecord) -> Result<(), StoreError> {
        if !self.vaults.contains_key(vault_id) {
            return Err(StoreError::VaultNotFound);
        }
        let key = (*vault_id, record.fingerprint);
        if self.devices.contains_key(&key) {
            return Err(StoreError::DeviceExists);
        }
        self.revoked.remove(&key);
        self.devices.insert(key, record);
        Ok(())
    }

    fn remove_device(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
    ) -> Result<(), StoreError> {
        if self.devices.remove(&(*vault_id, *fingerprint)).is_none() {
            return Err(StoreError::DeviceNotFound);
        }
        self.revoked.insert((*vault_id, *fingerprint));
        Ok(())
    }

    fn is_revoked(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> bool {
        self.revoked.contains(&(*vault_id, *fingerprint))
    }

    fn put_blob(
        &mut self,
        vault_id: &VaultId,
        blob_id: BlobId,
        bytes: Vec<u8>,
        kind_byte: u8,
    ) -> PutOutcome {
        if !self.vaults.contains_key(vault_id) {
            return PutOutcome::VaultNotFound;
        }
        let hash = content_hash(&bytes).as_bytes();
        let key = (*vault_id, blob_id);
        if let Some(existing) = self.blobs.get(&key) {
            return if existing.sha256 == hash {
                PutOutcome::ExistsSame { seq: existing.seq }
            } else {
                PutOutcome::Conflict
            };
        }
        let seq = self.last_seq.get(vault_id).copied().unwrap_or(0) + 1;
        self.last_seq.insert(*vault_id, seq);
        self.changes
            .entry(*vault_id)
            .or_default()
            .push(ChangeEntry {
                seq,
                blob_id,
                size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
                kind: kind_byte,
            });
        self.blobs.insert(
            key,
            BlobRecord {
                bytes,
                sha256: hash,
                seq,
            },
        );
        PutOutcome::Created { seq }
    }

    fn get_blob(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<Vec<u8>> {
        self.blobs
            .get(&(*vault_id, *blob_id))
            .map(|record| record.bytes.clone())
    }

    fn changes(&self, vault_id: &VaultId, since: u64, limit: usize) -> (Vec<ChangeEntry>, bool) {
        let Some(rows) = self.changes.get(vault_id) else {
            return (Vec::new(), false);
        };
        let page: Vec<ChangeEntry> = rows
            .iter()
            .filter(|row| row.seq > since)
            .take(limit)
            .copied()
            .collect();
        let has_more = rows.iter().filter(|row| row.seq > since).count() > page.len();
        (page, has_more)
    }

    fn pairing(&self, vault_id: &VaultId, pairing_id: &PairingId) -> Option<PairingRecord> {
        self.pairings.get(&(*vault_id, *pairing_id)).cloned()
    }

    fn put_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError> {
        if !self.vaults.contains_key(&record.vault_id) {
            return Err(StoreError::VaultNotFound);
        }
        let key = (record.vault_id, record.pairing_id);
        if self.pairings.contains_key(&key) {
            return Err(StoreError::PairingNotFound);
        }
        self.pairings.insert(key, record);
        Ok(())
    }

    fn update_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError> {
        let key = (record.vault_id, record.pairing_id);
        if !self.pairings.contains_key(&key) {
            return Err(StoreError::PairingNotFound);
        }
        self.pairings.insert(key, record);
        Ok(())
    }

    fn delete_pairing(&mut self, vault_id: &VaultId, pairing_id: &PairingId) {
        self.pairings.remove(&(*vault_id, *pairing_id));
    }

    fn challenges(&self, vault_id: &VaultId) -> Vec<ChallengeRecord> {
        self.challenges.get(vault_id).cloned().unwrap_or_default()
    }

    fn set_challenge(&mut self, vault_id: &VaultId, record: ChallengeRecord) {
        let outstanding = self.challenges.entry(*vault_id).or_default();
        outstanding.push(record);
        // Keep at most the newest four outstanding challenges (M1).
        let excess = outstanding.len().saturating_sub(MAX_OUTSTANDING_CHALLENGES);
        if excess > 0 {
            outstanding.drain(..excess);
        }
    }

    fn consume_challenge(&mut self, vault_id: &VaultId, challenge: &[u8; 32]) -> bool {
        let Some(outstanding) = self.challenges.get_mut(vault_id) else {
            return false;
        };
        if let Some(pos) = outstanding.iter().position(|c| &c.challenge == challenge) {
            outstanding.remove(pos);
            true
        } else {
            false
        }
    }

    fn replay_seen(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        nonce_text: &str,
        now_ms: i64,
    ) -> bool {
        let Some(entries) = self.replay.get_mut(&(*vault_id, *fingerprint)) else {
            return false;
        };
        entries.retain(|(_, at)| now_ms.saturating_sub(*at) <= REPLAY_RETENTION_MS);
        entries.iter().any(|(nonce, _)| nonce == nonce_text)
    }

    fn record_replay(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        nonce_text: String,
        now_ms: i64,
    ) {
        let entries = self.replay.entry((*vault_id, *fingerprint)).or_default();
        entries.retain(|(_, at)| now_ms.saturating_sub(*at) <= REPLAY_RETENTION_MS);
        entries.push((nonce_text, now_ms));
    }

    fn rate_allow(
        &mut self,
        vault_id: &VaultId,
        class: RateClass,
        now_ms: i64,
        limit: u32,
    ) -> bool {
        let bucket = now_ms.div_euclid(MINUTE_MS);
        // Keep the map bounded by the live windows plus the previous one.
        self.rate.retain(|(_, _, b), _| *b + 1 >= bucket);
        if limit == 0 {
            return false;
        }
        let key = (*vault_id, class, bucket);
        let count = self.rate.entry(key).or_insert(0);
        if *count >= limit {
            return false;
        }
        *count += 1;
        true
    }

    fn recovery_allow(&mut self, vault_id: &VaultId, now_ms: i64, limit: u32) -> bool {
        let attempts = self.recovery_attempts.entry(*vault_id).or_default();
        attempts.retain(|t| now_ms.saturating_sub(*t) < HOUR_MS);
        if u32::try_from(attempts.len()).unwrap_or(u32::MAX) >= limit {
            return false;
        }
        attempts.push(now_ms);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(id: u8) -> VaultRecord {
        VaultRecord {
            vault_id: VaultId::from_bytes([id; 16]),
            slot: vec![1, 2, 3],
            enrol_pub: [7; 32],
            state: VaultState::Active,
        }
    }

    #[test]
    fn blob_put_is_create_only_and_sequences_once() {
        let mut store = MemoryStore::new();
        let v = vault(1);
        let vid = v.vault_id;
        store.create_vault(v).expect("create");
        let blob = BlobId::from_bytes([3; 16]);
        assert_eq!(
            store.put_blob(&vid, blob, b"one".to_vec(), 1),
            PutOutcome::Created { seq: 1 }
        );
        assert_eq!(
            store.put_blob(&vid, blob, b"one".to_vec(), 1),
            PutOutcome::ExistsSame { seq: 1 }
        );
        assert_eq!(
            store.put_blob(&vid, blob, b"two".to_vec(), 1),
            PutOutcome::Conflict
        );
        assert_eq!(
            store.get_blob(&vid, &blob).as_deref(),
            Some(b"one".as_slice())
        );
        assert_eq!(store.change_count(&vid), 1);
        let blob2 = BlobId::from_bytes([4; 16]);
        assert_eq!(
            store.put_blob(&vid, blob2, b"x".to_vec(), 2),
            PutOutcome::Created { seq: 2 }
        );
    }

    #[test]
    fn purge_removes_everything_for_one_vault() {
        let mut store = MemoryStore::new();
        let (a, b) = (vault(1), vault(2));
        let (aid, bid) = (a.vault_id, b.vault_id);
        store.create_vault(a).expect("a");
        store.create_vault(b).expect("b");
        store.put_blob(&aid, BlobId::from_bytes([1; 16]), b"x".to_vec(), 1);
        store.put_blob(&bid, BlobId::from_bytes([1; 16]), b"y".to_vec(), 1);
        store.purge_vault(&aid);
        assert!(store.vault(&aid).is_none());
        assert!(store.vault(&bid).is_some());
        assert_eq!(store.change_count(&bid), 1);
    }

    #[test]
    fn rate_windows_roll_and_recovery_prunes() {
        let mut store = MemoryStore::new();
        let vid = VaultId::from_bytes([1; 16]);
        assert!(store.rate_allow(&vid, RateClass::Put, 0, 2));
        assert!(store.rate_allow(&vid, RateClass::Put, 1_000, 2));
        assert!(!store.rate_allow(&vid, RateClass::Put, 2_000, 2));
        assert!(store.rate_allow(&vid, RateClass::Put, 60_000, 2));
        assert!(store.recovery_allow(&vid, 0, 2));
        assert!(store.recovery_allow(&vid, 1, 2));
        assert!(!store.recovery_allow(&vid, 2, 2));
        assert!(store.recovery_allow(&vid, 3_600_001, 2));
    }

    #[test]
    fn replay_records_expire_after_twice_the_window() {
        let mut store = MemoryStore::new();
        let vid = VaultId::from_bytes([1; 16]);
        let fp = [9u8; 16];
        store.record_replay(&vid, &fp, "nonce-a".into(), 0);
        assert!(store.replay_seen(&vid, &fp, "nonce-a", 599_999));
        assert!(!store.replay_seen(&vid, &fp, "nonce-a", 600_001));
        // Recording prunes too: the old nonce stays gone at later times.
        store.record_replay(&vid, &fp, "nonce-b".into(), 600_002);
        assert!(!store.replay_seen(&vid, &fp, "nonce-a", 600_003));
        assert!(store.replay_seen(&vid, &fp, "nonce-b", 600_003));
    }

    #[test]
    fn challenges_cap_at_four_outstanding() {
        let mut store = MemoryStore::new();
        let vid = VaultId::from_bytes([1; 16]);
        for i in 0..6u8 {
            store.set_challenge(
                &vid,
                ChallengeRecord {
                    challenge: [i; 32],
                    expires_at_ms: 1000,
                },
            );
        }
        let outstanding = store.challenges(&vid);
        assert_eq!(outstanding.len(), MAX_OUTSTANDING_CHALLENGES);
        // The oldest two fell off; the newest four remain, consumable once.
        assert!(!store.consume_challenge(&vid, &[0u8; 32]));
        assert!(store.consume_challenge(&vid, &[5u8; 32]));
        assert!(!store.consume_challenge(&vid, &[5u8; 32]));
        assert_eq!(store.challenges(&vid).len(), 3);
    }
}
