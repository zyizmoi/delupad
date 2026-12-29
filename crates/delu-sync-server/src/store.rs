//! The [`Store`] port and its in-memory implementation.
//!
//! The handler core (see `handler`) holds all protocol logic — sequencing,
//! authorisation order, rate limits, pairing state machines, error codes —
//! and asks the store only for persistence-shaped operations. Adapters
//! (SQLite and files for self-hosting, a Durable Object's database for the
//! Cloudflare Worker) implement the same trait without touching the handler.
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
//! - **A new history's root is held back** (§7.5): its bytes are placed, but
//!   it has no number and nothing reads it until the removal that names it
//!   lets it go ([`Store::release_root`]). A device holds one at a time.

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
    /// This fingerprint was removed from the vault and cannot be enrolled.
    #[error("device removed")]
    DeviceRemoved,
    /// No pairing session in this state or at all.
    #[error("pairing not found")]
    PairingNotFound,
    /// A pairing session with this id already exists in the vault.
    #[error("pairing exists")]
    PairingExists,
    /// The key record is not for the next epoch.
    #[error("key epoch taken")]
    EpochTaken,
}

/// A vault's lifecycle state (§7.5 deletion: soft-delete, then purge).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VaultState {
    /// Accepting calls.
    Active,
    /// Soft-deleted at `since_ms` and purged 7 days later. Devices' calls
    /// answer `410 vault_deleting`, but for the cancel of one a device asked
    /// for; the recovery key's calls are still taken.
    Deleting {
        /// When the delete began, Unix milliseconds.
        since_ms: i64,
        /// The recovery key asked for it, so no device can cancel it.
        by_key: bool,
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
    /// The recovery public key, as the creating device sent it: what a
    /// device handed its copy by another compares against. `None` for a
    /// vault made before it was sent.
    pub recovery_pub: Option<[u8; 32]>,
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
    /// When the server added it, Unix milliseconds: what a person has to know
    /// a device by when no device list names it.
    pub added_ms: i64,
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
    /// The device that sent it.
    pub sender: [u8; 16],
}

/// Why one of its two sides ended a pairing session. Nothing but the words a
/// screen says hangs on it: no route gives out a key because of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PairingEnd {
    /// The digits typed on the new device did not match.
    Digits,
    /// The adding device did not add the new one.
    Refused,
    /// The new device stopped waiting.
    Stopped,
}

impl PairingEnd {
    /// The word the wire carries.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            PairingEnd::Digits => "digits",
            PairingEnd::Refused => "refused",
            PairingEnd::Stopped => "stopped",
        }
    }
}

/// Pairing session state machine (§7.2): open, manual-PAKE message in,
/// joiner sealed in, approved (wrap waiting to be collected once), then
/// the record is deleted. Before approval either side may end it; an ended
/// session is kept until it expires, so the other side can be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PairingState {
    /// Opened; no join message yet.
    Open,
    /// The joiner's PAKE initiator message is stored (manual entry).
    PakeStarted,
    /// The joiner's sealed message is stored.
    Joined,
    /// The approver's sealed wrap is stored for one collection.
    Approved,
    /// One side ended it; it takes no more messages.
    Ended(PairingEnd),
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
    /// The approver hello bytes (manual entry), until fetched once.
    pub hello: Option<Vec<u8>>,
    /// The joiner's PAKE initiator message bytes (manual entry), once submitted.
    pub pake_msg_a: Option<Vec<u8>>,
    /// Session state.
    pub state: PairingState,
}

/// Outcome of a create-only blob put (§7.5). A new blob is **pending**
/// (`CreatedPending`/`ExistsPending`) until [`Store::commit_blob`], which
/// assigns the sequence number exactly once; the handler calls it in the
/// same request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PutOutcome {
    /// Kept as pending, to be committed.
    CreatedPending,
    /// The same id and bytes are already pending (a root held back).
    ExistsPending,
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

/// What the store holds for one blob id: kept but invisible, or
/// stored and sequenced. Pending rows answer nothing to readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlobState {
    /// Not in the feed yet; feed and GET ignore this blob.
    Pending {
        /// SHA-256 of the envelope bytes.
        sha256: [u8; 32],
        /// Envelope size in bytes.
        size: u64,
        /// Envelope kind byte (`header[1]`).
        kind: u8,
    },
    /// Sequenced in the change feed.
    Stored {
        /// The sequence number assigned at commit.
        seq: u64,
        /// SHA-256 of the envelope bytes.
        sha256: [u8; 32],
        /// Envelope size in bytes.
        size: u64,
        /// Envelope kind byte (`header[1]`).
        kind: u8,
    },
}

impl BlobState {
    /// The content hash either way.
    #[must_use]
    pub const fn sha256(self) -> [u8; 32] {
        match self {
            BlobState::Pending { sha256, .. } | BlobState::Stored { sha256, .. } => sha256,
        }
    }
}
/// Rate-limit classes, each with a fixed window per device (§7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RateClass {
    /// Blob PUTs (120/min hosted default).
    Put,
    /// Blob GETs (6,000/min).
    GetBlob,
    /// Bytes read by blob GETs (1 GiB/min).
    GetBytes,
    /// Change-feed polls (600/min).
    Changes,
    /// Pairing-session creation (10/min hosted default).
    Pairing,
    /// Calls that change who is in, or delete the library or take that back
    /// (30/min).
    Admin,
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
    /// Enrols a device. A removed fingerprint stays out for good.
    ///
    /// # Errors
    /// [`StoreError::VaultNotFound`], [`StoreError::DeviceExists`] or
    /// [`StoreError::DeviceRemoved`].
    fn add_device(&mut self, vault_id: &VaultId, record: DeviceRecord) -> Result<(), StoreError>;
    /// Revokes a device: deletes its keys and leaves a fingerprint tombstone
    /// so later calls answer `revoked`, not `bad_signature`. A fingerprint
    /// that is not enrolled gets the tombstone alone: a server restored from
    /// a backup may never have heard of a device that holds its key.
    ///
    /// # Errors
    /// [`StoreError`] on a storage failure.
    fn remove_device(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
    ) -> Result<(), StoreError>;
    /// Whether this fingerprint was revoked from this vault.
    fn is_revoked(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> bool;

    /// The device that used the recovery key and has not changed the library
    /// key since. While there is one, no device is added and no other device
    /// removes (§7.2).
    fn recovering(&self, vault_id: &VaultId) -> Option<[u8; 16]>;
    /// Sets or clears the device [`Store::recovering`] names.
    ///
    /// # Errors
    /// [`StoreError`] on a storage failure.
    fn set_recovering(
        &mut self,
        vault_id: &VaultId,
        fingerprint: Option<&[u8; 16]>,
    ) -> Result<(), StoreError>;

    /// The current key epoch: 1, plus one for every key record.
    fn epoch(&self, vault_id: &VaultId) -> u16;
    /// The key records that start epochs after `since`, oldest first, as
    /// `(epoch, bytes)`, and no more than `limit` of them.
    fn key_records(&self, vault_id: &VaultId, since: u16, limit: usize) -> Vec<(u16, Vec<u8>)>;
    /// Stores the record that starts `epoch`, the one after the current.
    ///
    /// # Errors
    /// [`StoreError::VaultNotFound`], or [`StoreError::EpochTaken`] if
    /// `epoch` is not the next one.
    fn add_key_record(
        &mut self,
        vault_id: &VaultId,
        epoch: u16,
        record: Vec<u8>,
    ) -> Result<(), StoreError>;

    /// Who sent the manifests in the change feed after `after`.
    fn manifest_senders(&self, vault_id: &VaultId, after: u64) -> Vec<[u8; 16]>;
    /// Forgets every manifest not in the feed, uploads under way and roots
    /// held back, so that none sealed before a key change joins the feed
    /// after it.
    ///
    /// # Errors
    /// [`StoreError`] on a storage failure.
    fn drop_unsent_manifests(&mut self, vault_id: &VaultId) -> Result<(), StoreError>;

    /// Holds the blob just put back as the root of the history a removal by
    /// `fingerprint` starts: [`Store::commit_blob`] then only notes that its
    /// bytes are placed. A device has one root at a time, so the one it held
    /// before is dropped, bytes and all.
    ///
    /// # Errors
    /// [`StoreError`] on a storage failure.
    fn hold_root(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        blob_id: BlobId,
    ) -> Result<(), StoreError>;
    /// The root `fingerprint` holds back, once its bytes are placed.
    fn held_root(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<BlobId>;
    /// Lets `fingerprint`'s [`Store::held_root`] into the feed and returns its
    /// number; `None` when it holds none.
    fn release_root(&mut self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<u64>;

    /// Create-only blob store (§7.5): never overwrites existing bytes.
    fn put_blob(
        &mut self,
        vault_id: &VaultId,
        blob_id: BlobId,
        bytes: Vec<u8>,
        kind_byte: u8,
    ) -> PutOutcome;
    /// The bytes the vault's database has in use: what a new file is weighed
    /// against.
    fn database_size(&self) -> u64;
    /// Stored envelope bytes, if present.
    fn get_blob(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<Vec<u8>>;
    /// One page of the change feed after `since`, plus whether more follow.
    fn changes(&self, vault_id: &VaultId, since: u64, limit: usize) -> (Vec<ChangeEntry>, bool);
    /// The state of one blob (pending invisible to readers, or stored).
    fn blob_state(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<BlobState>;
    /// Marks a pending blob stored: assigns the next sequence number
    /// (exactly once) and appends its change row. Returns the sequence
    /// number; re-committing a stored blob returns its existing number.
    /// `sender` is the device that signed the request, kept with the row. A
    /// root held back ([`Store::hold_root`]) gets no number yet: 0.
    fn commit_blob(
        &mut self,
        vault_id: &VaultId,
        blob_id: &BlobId,
        sender: &[u8; 16],
    ) -> Option<u64>;
    // Clearing old versions. The rule is in `clearing.rs`; these keep and drop.

    /// Keeps that `device` named `ids` as no longer needed at `at_ms`.
    ///
    /// # Errors
    /// [`StoreError`] if it was not written.
    fn add_naming(
        &mut self,
        vault_id: &VaultId,
        device: &[u8; 16],
        at_ms: i64,
        ids: &[BlobId],
    ) -> Result<(), StoreError>;
    /// What every device named, oldest first.
    fn namings(&self, vault_id: &VaultId) -> Vec<Naming>;
    /// Forgets one naming by its key.
    ///
    /// # Errors
    /// [`StoreError`] if it was not written.
    fn delete_naming(&mut self, vault_id: &VaultId, key: i64) -> Result<(), StoreError>;
    /// Keeps `day` (days since 1970) as the last one `device` was heard from,
    /// writing only when it is later than the one kept.
    ///
    /// # Errors
    /// [`StoreError`] if it was not written.
    fn set_heard(
        &mut self,
        vault_id: &VaultId,
        device: &[u8; 16],
        day: i64,
    ) -> Result<(), StoreError>;
    /// The last day each device was heard from.
    fn heard_days(&self, vault_id: &VaultId) -> Vec<([u8; 16], i64)>;
    /// When clearing last ran.
    fn cleared_at(&self, vault_id: &VaultId) -> Option<i64>;
    /// Sets when clearing last ran.
    ///
    /// # Errors
    /// [`StoreError`] if it was not written.
    fn set_cleared_at(&mut self, vault_id: &VaultId, at_ms: i64) -> Result<(), StoreError>;
    /// The number of the feed's newest row, 0 before the first.
    fn last_seq(&self, vault_id: &VaultId) -> u64;
    /// Every object in the feed that still has its bytes, oldest first.
    fn stored_objects(&self, vault_id: &VaultId) -> Vec<StoredObject>;
    /// Deletes one stored object, and its feed row too when `from_feed`.
    ///
    /// # Errors
    /// [`StoreError`] if it was not written.
    fn drop_object(
        &mut self,
        vault_id: &VaultId,
        blob_id: BlobId,
        from_feed: bool,
    ) -> Result<(), StoreError>;

    /// Whether any store operation recorded a storage failure during
    /// this request. Adapters roll the whole request back and answer
    /// 500 when true — a storage fault must never read as a protocol
    /// answer (slice-5 review M1).
    fn has_error(&self) -> bool {
        false
    }
    /// Whether the handler asked to purge this vault during this
    /// request (lazy purge on access), so the adapter can give back what it
    /// holds for the vault.
    fn purge_requested(&self) -> bool {
        false
    }

    /// A pairing session, if present.
    fn pairing(&self, vault_id: &VaultId, pairing_id: &PairingId) -> Option<PairingRecord>;
    /// Stores a new pairing session.
    ///
    /// # Errors
    /// [`StoreError::VaultNotFound`], or [`StoreError::PairingExists`] if the id is taken.
    fn put_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError>;
    /// Replaces a pairing session (same vault and id).
    ///
    /// # Errors
    /// [`StoreError::PairingNotFound`] if there is no such session.
    fn update_pairing(&mut self, record: PairingRecord) -> Result<(), StoreError>;
    /// Deletes a pairing session (expiry, or after the wrap is collected).
    fn delete_pairing(&mut self, vault_id: &VaultId, pairing_id: &PairingId);
    /// Deletes the pairing sessions still open: not approved, and not ended.
    fn close_open_pairings(&mut self, vault_id: &VaultId);
    /// Deletes every pairing session of this vault, approved ones too: after
    /// a recovery nothing made before it lets a device in or counts against
    /// the person's sixteen.
    fn delete_pairings(&mut self, vault_id: &VaultId);
    /// Deletes this vault's pairing sessions whose expiry has passed
    /// (`now_ms > expires_at_ms`, the same boundary the handler's
    /// live-session check uses), including their poll counters.
    /// Returns how many were removed. Untouched sessions would
    /// otherwise persist forever: adapters call this from their
    /// alarm/sweep, and the handler calls it before creating a session.
    fn prune_expired_pairings(&mut self, vault_id: &VaultId, now_ms: i64) -> usize;
    /// How many live (unexpired at `now_ms`) pairing sessions this
    /// vault holds. The handler caps session creation on this count.
    fn open_pairing_count(&self, vault_id: &VaultId, now_ms: i64) -> usize;

    /// Records a stateless recovery challenge as used (verification N2).
    /// Returns true the first time a challenge is recorded, false on replay.
    /// Entries expire with their challenge and are pruned on access.
    fn record_used_challenge(
        &mut self,
        vault_id: &VaultId,
        challenge: &[u8; 32],
        expires_at_ms: i64,
        now_ms: i64,
    ) -> bool;

    /// Counts one unauthenticated pairing poll against that session's own
    /// fixed-window budget (verification N1) — never a vault budget.
    fn pairing_poll_allow(
        &mut self,
        vault_id: &VaultId,
        pairing_id: &PairingId,
        now_ms: i64,
        limit: u32,
    ) -> bool;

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

    /// Counts `cost` (one hit, or a number of bytes) in `device`'s current
    /// fixed window for `class`; returns false (and does not count further) when
    /// `limit` is already reached. The last cost allowed may pass it.
    fn rate_allow(
        &mut self,
        vault_id: &VaultId,
        device: &[u8; 16],
        class: RateClass,
        now_ms: i64,
        cost: u32,
        limit: u32,
    ) -> bool;
    // (Recovery attempts have no core counter: throttling unauthenticated
    // callers is the adapter's per-source job, verification N2.)
}

/// One request's worth of ids a device named as no longer needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    /// The store's own handle on this naming.
    pub key: i64,
    /// The device that named them.
    pub device: [u8; 16],
    /// The server's time then.
    pub at_ms: i64,
    /// What it named.
    pub ids: Vec<BlobId>,
}

/// An object in the feed whose bytes the server holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredObject {
    /// Its id.
    pub id: BlobId,
    /// Its envelope kind.
    pub kind: u8,
    /// Its number in the feed.
    pub seq: u64,
}

#[derive(Debug, Clone)]
struct BlobRecord {
    bytes: Vec<u8>,
    sha256: [u8; 32],
    /// Assigned at commit; 0 while pending.
    seq: u64,
    stored: bool,
    /// Committed while held back as a root: the bytes are all there.
    placed: bool,
    kind: u8,
}
type ReplayLog = HashMap<(VaultId, [u8; 16]), Vec<(String, i64)>>;

/// [`Store`] over plain maps. This is the conformance-suite store and the
/// shape the SQL adapters mirror; it is never the shipped hosting backend.
#[derive(Debug, Default, Clone)]
pub struct MemoryStore {
    vaults: HashMap<VaultId, VaultRecord>,
    devices: HashMap<(VaultId, [u8; 16]), DeviceRecord>,
    revoked: HashSet<(VaultId, [u8; 16])>,
    recovering: HashMap<VaultId, [u8; 16]>,
    /// The record of epoch `n` at index `n - 2`.
    key_records: HashMap<VaultId, Vec<Vec<u8>>>,
    blobs: HashMap<(VaultId, BlobId), BlobRecord>,
    last_seq: HashMap<VaultId, u64>,
    changes: HashMap<VaultId, Vec<ChangeEntry>>,
    pairings: HashMap<(VaultId, PairingId), PairingRecord>,
    used_challenges: HashMap<(VaultId, [u8; 32]), i64>,
    replay: ReplayLog,
    rate: HashMap<(VaultId, [u8; 16], RateClass, i64), u32>,
    /// The root each device holds back.
    roots: HashMap<(VaultId, [u8; 16]), BlobId>,
    pairing_polls: HashMap<(VaultId, PairingId, i64), u32>,
    namings: Vec<(VaultId, Naming)>,
    next_naming: i64,
    heard: HashMap<(VaultId, [u8; 16]), i64>,
    cleared: HashMap<VaultId, i64>,
}

/// Whether a blob of this envelope kind is a manifest: a delta, a snapshot or
/// the root of a history.
pub(crate) fn is_manifest_kind(kind: u8) -> bool {
    matches!(kind, 2 | 3 | 5)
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
        self.blobs
            .iter()
            .filter(|((v, _), record)| v == vault_id && record.stored)
            .count()
    }

    /// Rows in a vault's change log.
    #[must_use]
    pub fn change_count(&self, vault_id: &VaultId) -> usize {
        self.changes.get(vault_id).map_or(0, Vec::len)
    }
}

const MINUTE_MS: i64 = 60_000;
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
        self.recovering.remove(vault_id);
        self.key_records.remove(vault_id);
        self.blobs.retain(|(v, _), _| v != vault_id);
        self.last_seq.remove(vault_id);
        self.changes.remove(vault_id);
        self.pairings.retain(|(v, _), _| v != vault_id);
        self.used_challenges.retain(|(v, _), _| v != vault_id);
        self.replay.retain(|(v, _), _| v != vault_id);
        self.rate.retain(|(v, _, _, _), _| v != vault_id);
        self.roots.retain(|(v, _), _| v != vault_id);
        self.pairing_polls.retain(|(v, _, _), _| v != vault_id);
        self.namings.retain(|(v, _)| v != vault_id);
        self.heard.retain(|(v, _), _| v != vault_id);
        self.cleared.remove(vault_id);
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
        if self.revoked.contains(&key) {
            return Err(StoreError::DeviceRemoved);
        }
        self.devices.insert(key, record);
        Ok(())
    }

    fn remove_device(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
    ) -> Result<(), StoreError> {
        self.devices.remove(&(*vault_id, *fingerprint));
        self.revoked.insert((*vault_id, *fingerprint));
        self.namings
            .retain(|(vault, naming)| vault != vault_id || naming.device != *fingerprint);
        self.heard.remove(&(*vault_id, *fingerprint));
        Ok(())
    }

    fn is_revoked(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> bool {
        self.revoked.contains(&(*vault_id, *fingerprint))
    }

    fn recovering(&self, vault_id: &VaultId) -> Option<[u8; 16]> {
        self.recovering.get(vault_id).copied()
    }

    fn set_recovering(
        &mut self,
        vault_id: &VaultId,
        fingerprint: Option<&[u8; 16]>,
    ) -> Result<(), StoreError> {
        match fingerprint {
            Some(fingerprint) => self.recovering.insert(*vault_id, *fingerprint),
            None => self.recovering.remove(vault_id),
        };
        Ok(())
    }

    fn epoch(&self, vault_id: &VaultId) -> u16 {
        let records = self.key_records.get(vault_id).map_or(0, Vec::len);
        u16::try_from(records).map_or(u16::MAX, |n| n.saturating_add(1))
    }

    fn key_records(&self, vault_id: &VaultId, since: u16, limit: usize) -> Vec<(u16, Vec<u8>)> {
        let Some(records) = self.key_records.get(vault_id) else {
            return Vec::new();
        };
        (2u16..)
            .zip(records)
            .filter(|(epoch, _)| *epoch > since)
            .take(limit)
            .map(|(epoch, record)| (epoch, record.clone()))
            .collect()
    }

    fn add_key_record(
        &mut self,
        vault_id: &VaultId,
        epoch: u16,
        record: Vec<u8>,
    ) -> Result<(), StoreError> {
        if !self.vaults.contains_key(vault_id) {
            return Err(StoreError::VaultNotFound);
        }
        if self.epoch(vault_id).checked_add(1) != Some(epoch) {
            return Err(StoreError::EpochTaken);
        }
        self.key_records.entry(*vault_id).or_default().push(record);
        Ok(())
    }

    fn manifest_senders(&self, vault_id: &VaultId, after: u64) -> Vec<[u8; 16]> {
        let rows = self.changes.get(vault_id).into_iter().flatten();
        rows.filter(|row| row.seq > after && is_manifest_kind(row.kind))
            .map(|row| row.sender)
            .collect()
    }

    fn drop_unsent_manifests(&mut self, vault_id: &VaultId) -> Result<(), StoreError> {
        self.blobs.retain(|(vault, _), record| {
            vault != vault_id || record.stored || !is_manifest_kind(record.kind)
        });
        self.roots.retain(|(vault, _), _| vault != vault_id);
        Ok(())
    }

    fn hold_root(
        &mut self,
        vault_id: &VaultId,
        fingerprint: &[u8; 16],
        blob_id: BlobId,
    ) -> Result<(), StoreError> {
        let before = self.roots.insert((*vault_id, *fingerprint), blob_id);
        if let Some(before) = before.filter(|before| *before != blob_id) {
            let key = (*vault_id, before);
            if self.blobs.get(&key).is_some_and(|record| !record.stored) {
                self.blobs.remove(&key);
            }
        }
        Ok(())
    }

    fn held_root(&self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<BlobId> {
        let blob_id = *self.roots.get(&(*vault_id, *fingerprint))?;
        let record = self.blobs.get(&(*vault_id, blob_id))?;
        (record.placed && !record.stored).then_some(blob_id)
    }

    fn release_root(&mut self, vault_id: &VaultId, fingerprint: &[u8; 16]) -> Option<u64> {
        let blob_id = self.held_root(vault_id, fingerprint)?;
        self.roots.remove(&(*vault_id, *fingerprint));
        self.commit_blob(vault_id, &blob_id, fingerprint)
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
            if existing.sha256 != hash {
                return PutOutcome::Conflict;
            }
            return if existing.stored {
                PutOutcome::ExistsSame { seq: existing.seq }
            } else {
                PutOutcome::ExistsPending
            };
        }
        self.blobs.insert(
            key,
            BlobRecord {
                bytes,
                sha256: hash,
                seq: 0,
                stored: false,
                placed: false,
                kind: kind_byte,
            },
        );
        PutOutcome::CreatedPending
    }

    fn database_size(&self) -> u64 {
        self.blobs
            .values()
            .map(|record| u64::try_from(record.bytes.len()).unwrap_or(u64::MAX))
            .fold(0, u64::saturating_add)
    }

    fn blob_state(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<BlobState> {
        let record = self.blobs.get(&(*vault_id, *blob_id))?;
        let size = u64::try_from(record.bytes.len()).unwrap_or(u64::MAX);
        if record.stored {
            Some(BlobState::Stored {
                seq: record.seq,
                sha256: record.sha256,
                size,
                kind: record.kind,
            })
        } else {
            Some(BlobState::Pending {
                sha256: record.sha256,
                size,
                kind: record.kind,
            })
        }
    }

    fn commit_blob(
        &mut self,
        vault_id: &VaultId,
        blob_id: &BlobId,
        sender: &[u8; 16],
    ) -> Option<u64> {
        let key = (*vault_id, *blob_id);
        let root = self
            .roots
            .iter()
            .any(|((vault, _), root)| vault == vault_id && root == blob_id);
        let record = self.blobs.get_mut(&key)?;
        if record.stored {
            return Some(record.seq);
        }
        if root {
            record.placed = true;
            return Some(0);
        }
        let seq = self.last_seq.get(vault_id).copied().unwrap_or(0) + 1;
        self.last_seq.insert(*vault_id, seq);
        record.seq = seq;
        record.stored = true;
        let size = u64::try_from(record.bytes.len()).unwrap_or(u64::MAX);
        self.changes
            .entry(*vault_id)
            .or_default()
            .push(ChangeEntry {
                seq,
                blob_id: *blob_id,
                size,
                kind: record.kind,
                sender: *sender,
            });
        Some(seq)
    }

    fn get_blob(&self, vault_id: &VaultId, blob_id: &BlobId) -> Option<Vec<u8>> {
        self.blobs
            .get(&(*vault_id, *blob_id))
            .filter(|record| record.stored)
            .map(|record| record.bytes.clone())
    }

    fn changes(&self, vault_id: &VaultId, since: u64, limit: usize) -> (Vec<ChangeEntry>, bool) {
        let Some(rows) = self.changes.get(vault_id) else {
            return (Vec::new(), false);
        };
        // Ask for limit+1 rows: has_more without counting the feed (I7).
        let mut page: Vec<ChangeEntry> = rows
            .iter()
            .copied()
            .filter(|row| row.seq > since)
            .take(limit + 1)
            .collect();
        let has_more = page.len() > limit;
        page.truncate(limit);
        (page, has_more)
    }
    fn add_naming(
        &mut self,
        vault_id: &VaultId,
        device: &[u8; 16],
        at_ms: i64,
        ids: &[BlobId],
    ) -> Result<(), StoreError> {
        self.next_naming += 1;
        let naming = Naming {
            key: self.next_naming,
            device: *device,
            at_ms,
            ids: ids.to_vec(),
        };
        self.namings.push((*vault_id, naming));
        Ok(())
    }

    fn namings(&self, vault_id: &VaultId) -> Vec<Naming> {
        self.namings
            .iter()
            .filter(|(vault, _)| vault == vault_id)
            .map(|(_, naming)| naming.clone())
            .collect()
    }

    fn delete_naming(&mut self, vault_id: &VaultId, key: i64) -> Result<(), StoreError> {
        self.namings
            .retain(|(vault, naming)| vault != vault_id || naming.key != key);
        Ok(())
    }

    fn set_heard(
        &mut self,
        vault_id: &VaultId,
        device: &[u8; 16],
        day: i64,
    ) -> Result<(), StoreError> {
        let kept = self.heard.entry((*vault_id, *device)).or_insert(day);
        *kept = (*kept).max(day);
        Ok(())
    }

    fn heard_days(&self, vault_id: &VaultId) -> Vec<([u8; 16], i64)> {
        self.heard
            .iter()
            .filter(|((vault, _), _)| vault == vault_id)
            .map(|((_, device), day)| (*device, *day))
            .collect()
    }

    fn cleared_at(&self, vault_id: &VaultId) -> Option<i64> {
        self.cleared.get(vault_id).copied()
    }

    fn set_cleared_at(&mut self, vault_id: &VaultId, at_ms: i64) -> Result<(), StoreError> {
        self.cleared.insert(*vault_id, at_ms);
        Ok(())
    }

    fn last_seq(&self, vault_id: &VaultId) -> u64 {
        self.last_seq.get(vault_id).copied().unwrap_or(0)
    }

    fn stored_objects(&self, vault_id: &VaultId) -> Vec<StoredObject> {
        let mut out: Vec<StoredObject> = self
            .blobs
            .iter()
            .filter(|((vault, _), record)| vault == vault_id && record.stored)
            .map(|((_, id), record)| StoredObject {
                id: *id,
                kind: record.kind,
                seq: record.seq,
            })
            .collect();
        out.sort_by_key(|object| object.seq);
        out
    }

    fn drop_object(
        &mut self,
        vault_id: &VaultId,
        blob_id: BlobId,
        from_feed: bool,
    ) -> Result<(), StoreError> {
        self.blobs.remove(&(*vault_id, blob_id));
        if from_feed && let Some(rows) = self.changes.get_mut(vault_id) {
            rows.retain(|row| row.blob_id != blob_id);
        }
        Ok(())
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
            return Err(StoreError::PairingExists);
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
    fn delete_pairings(&mut self, vault_id: &VaultId) {
        self.pairings.retain(|(v, _), _| v != vault_id);
    }
    fn close_open_pairings(&mut self, vault_id: &VaultId) {
        self.pairings.retain(|(v, _), record| {
            v != vault_id
                || !matches!(
                    record.state,
                    PairingState::Open | PairingState::PakeStarted | PairingState::Joined
                )
        });
    }
    fn prune_expired_pairings(&mut self, vault_id: &VaultId, now_ms: i64) -> usize {
        let mut removed: Vec<PairingId> = Vec::new();
        self.pairings.retain(|(v, p), record| {
            let expired = v == vault_id && now_ms > record.expires_at_ms;
            if expired {
                removed.push(*p);
            }
            !expired
        });
        if !removed.is_empty() {
            self.pairing_polls
                .retain(|(v, p, _), _| !(v == vault_id && removed.contains(p)));
        }
        removed.len()
    }

    fn open_pairing_count(&self, vault_id: &VaultId, now_ms: i64) -> usize {
        self.pairings
            .values()
            .filter(|record| record.vault_id == *vault_id && now_ms <= record.expires_at_ms)
            .count()
    }

    fn record_used_challenge(
        &mut self,
        vault_id: &VaultId,
        challenge: &[u8; 32],
        expires_at_ms: i64,
        now_ms: i64,
    ) -> bool {
        self.used_challenges
            .retain(|(_, _), expiry| *expiry >= now_ms);
        let key = (*vault_id, *challenge);
        if self.used_challenges.contains_key(&key) {
            return false;
        }
        self.used_challenges.insert(key, expires_at_ms);
        true
    }

    fn pairing_poll_allow(
        &mut self,
        vault_id: &VaultId,
        pairing_id: &PairingId,
        now_ms: i64,
        limit: u32,
    ) -> bool {
        let bucket = now_ms.div_euclid(MINUTE_MS);
        self.pairing_polls.retain(|(_, _, b), _| *b + 1 >= bucket);
        if limit == 0 {
            return false;
        }
        let key = (*vault_id, *pairing_id, bucket);
        let count = self.pairing_polls.entry(key).or_insert(0);
        if *count >= limit {
            return false;
        }
        *count += 1;
        true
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
        device: &[u8; 16],
        class: RateClass,
        now_ms: i64,
        cost: u32,
        limit: u32,
    ) -> bool {
        let bucket = now_ms.div_euclid(MINUTE_MS);
        // Keep the map bounded by the live windows plus the previous one.
        self.rate.retain(|(_, _, _, b), _| *b + 1 >= bucket);
        if limit == 0 {
            return false;
        }
        let key = (*vault_id, *device, class, bucket);
        let count = self.rate.entry(key).or_insert(0);
        if *count >= limit {
            return false;
        }
        *count = count.saturating_add(cost);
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
            recovery_pub: Some([8; 32]),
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
            PutOutcome::CreatedPending
        );
        // Pending is invisible: no bytes, no feed row, one pending state.
        assert_eq!(store.get_blob(&vid, &blob), None);
        assert_eq!(store.change_count(&vid), 0);
        assert_eq!(store.blob_count(&vid), 0);
        assert!(matches!(
            store.blob_state(&vid, &blob),
            Some(BlobState::Pending { kind: 1, .. })
        ));
        assert_eq!(
            store.put_blob(&vid, blob, b"one".to_vec(), 1),
            PutOutcome::ExistsPending
        );
        assert_eq!(
            store.put_blob(&vid, blob, b"two".to_vec(), 1),
            PutOutcome::Conflict
        );
        // Commit assigns the sequence number exactly once.
        assert_eq!(store.commit_blob(&vid, &blob, &[0; 16]), Some(1));
        assert_eq!(store.commit_blob(&vid, &blob, &[0; 16]), Some(1));
        assert_eq!(store.change_count(&vid), 1);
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
        let blob2 = BlobId::from_bytes([4; 16]);
        assert_eq!(
            store.put_blob(&vid, blob2, b"x".to_vec(), 2),
            PutOutcome::CreatedPending
        );
        assert_eq!(store.commit_blob(&vid, &blob2, &[0; 16]), Some(2));
        // Feed paging via limit+1: has_more without counting.
        let (page, more) = store.changes(&vid, 0, 1);
        assert_eq!(page.len(), 1);
        assert!(more);
        let (page, more) = store.changes(&vid, 1, 1);
        assert_eq!(page.len(), 1);
        assert!(!more);
    }

    #[test]
    fn purge_removes_everything_for_one_vault() {
        let mut store = MemoryStore::new();
        let (a, b) = (vault(1), vault(2));
        let (aid, bid) = (a.vault_id, b.vault_id);
        store.create_vault(a).expect("a");
        store.create_vault(b).expect("b");
        let blob_a = BlobId::from_bytes([1; 16]);
        let blob_b = BlobId::from_bytes([1; 16]);
        store.put_blob(&aid, blob_a, b"x".to_vec(), 1);
        store.commit_blob(&aid, &blob_a, &[0; 16]);
        store.put_blob(&bid, blob_b, b"y".to_vec(), 1);
        store.commit_blob(&bid, &blob_b, &[0; 16]);
        // A pending (uncommitted) blob too: purge must not leave its bytes.
        let pending_a = BlobId::from_bytes([2; 16]);
        store.put_blob(&aid, pending_a, b"p".to_vec(), 1);
        let device_a = DeviceRecord {
            fingerprint: [1; 16],
            ed_pub: [1; 32],
            x25519_pub: [2; 32],
            scope: "admin".into(),
            added_ms: 0,
        };
        let device_b = DeviceRecord {
            fingerprint: [2; 16],
            ed_pub: [3; 32],
            x25519_pub: [4; 32],
            scope: "admin".into(),
            added_ms: 0,
        };
        store.add_device(&aid, device_a).expect("device a");
        store.add_device(&bid, device_b).expect("device b");
        let pairing = |vault_id: VaultId| PairingRecord {
            vault_id,
            pairing_id: PairingId::from_bytes([9; 16]),
            expires_at_ms: 10_000,
            join_sealed: None,
            wrap_sealed: None,
            hello: None,
            pake_msg_a: None,
            state: PairingState::Open,
        };
        store.put_pairing(pairing(aid)).expect("pairing a");
        store.put_pairing(pairing(bid)).expect("pairing b");
        store.record_replay(&aid, &[1; 16], "nonce-a".into(), 0);
        assert!(store.record_used_challenge(&aid, &[5u8; 32], 10_000, 0));
        store.purge_vault(&aid);
        // Everything the purge promises gone is gone (C02-08): stored and
        // pending blobs, the change log, devices, the pairing, and the
        // replay / used-challenge records.
        assert!(store.vault(&aid).is_none());
        assert_eq!(store.blob_count(&aid), 0);
        assert_eq!(store.get_blob(&aid, &blob_a), None);
        assert_eq!(store.blob_state(&aid, &blob_a), None);
        assert_eq!(store.blob_state(&aid, &pending_a), None);
        assert_eq!(store.change_count(&aid), 0);
        assert_eq!(store.devices(&aid).len(), 0);
        assert_eq!(store.pairing(&aid, &PairingId::from_bytes([9; 16])), None);
        assert!(!store.replay_seen(&aid, &[1; 16], "nonce-a", 1));
        assert!(store.record_used_challenge(&aid, &[5u8; 32], 10_000, 1));
        // The other vault is untouched.
        assert!(store.vault(&bid).is_some());
        assert_eq!(store.blob_count(&bid), 1);
        assert_eq!(store.change_count(&bid), 1);
        assert_eq!(store.devices(&bid).len(), 1);
        assert!(
            store
                .pairing(&bid, &PairingId::from_bytes([9; 16]))
                .is_some()
        );
    }

    #[test]
    fn prune_expired_pairings_removes_only_expired_for_one_vault() {
        let mut store = MemoryStore::new();
        let (a, b) = (vault(1), vault(2));
        let (aid, bid) = (a.vault_id, b.vault_id);
        store.create_vault(a).expect("a");
        store.create_vault(b).expect("b");
        let pairing = |vault_id: VaultId, id: u8, expires_at_ms: i64| PairingRecord {
            vault_id,
            pairing_id: PairingId::from_bytes([id; 16]),
            expires_at_ms,
            join_sealed: None,
            wrap_sealed: None,
            hello: None,
            pake_msg_a: None,
            state: PairingState::Open,
        };
        let (old, live) = (
            PairingId::from_bytes([1; 16]),
            PairingId::from_bytes([2; 16]),
        );
        store.put_pairing(pairing(aid, 1, 1_000)).expect("old");
        store.put_pairing(pairing(aid, 2, 5_000)).expect("live");
        store
            .put_pairing(pairing(bid, 1, 1_000))
            .expect("other vault old");
        assert_eq!(store.open_pairing_count(&aid, 1_001), 1);
        assert_eq!(store.prune_expired_pairings(&aid, 1_001), 1);
        assert_eq!(store.pairing(&aid, &old), None);
        assert!(store.pairing(&aid, &live).is_some());
        // Another vault's expired row is untouched by this vault's sweep.
        assert!(store.pairing(&bid, &old).is_some());
        // Pruning again is a no-op; past the live row's expiry it goes too.
        assert_eq!(store.prune_expired_pairings(&aid, 1_001), 0);
        assert_eq!(store.prune_expired_pairings(&aid, 5_001), 1);
        assert_eq!(store.open_pairing_count(&aid, 5_001), 0);
        // A session expiring exactly now is not yet expired (the handler
        // answers gone only when now > expires).
        store.put_pairing(pairing(aid, 3, 6_000)).expect("boundary");
        assert_eq!(store.prune_expired_pairings(&aid, 6_000), 0);
        assert_eq!(store.open_pairing_count(&aid, 6_000), 1);
    }
    #[test]
    fn rate_windows_roll() {
        let mut store = MemoryStore::new();
        let vid = VaultId::from_bytes([1; 16]);
        assert!(store.rate_allow(&vid, &[1; 16], RateClass::Put, 0, 1, 2));
        assert!(store.rate_allow(&vid, &[1; 16], RateClass::Put, 1_000, 1, 2));
        assert!(!store.rate_allow(&vid, &[1; 16], RateClass::Put, 2_000, 1, 2));
        // Another device has its own count in the same minute.
        assert!(store.rate_allow(&vid, &[2; 16], RateClass::Put, 2_000, 1, 2));
        assert!(store.rate_allow(&vid, &[1; 16], RateClass::Put, 60_000, 1, 2));
        // Per-pairing poll budgets are independent of the vault's (N1).
        let pairing = PairingId::from_bytes([3; 16]);
        assert!(store.pairing_poll_allow(&vid, &pairing, 0, 1));
        assert!(!store.pairing_poll_allow(&vid, &pairing, 1_000, 1));
        assert!(store.pairing_poll_allow(&vid, &PairingId::from_bytes([4; 16]), 1_000, 1));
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
    fn used_challenges_record_once_and_expire() {
        let mut store = MemoryStore::new();
        let vid = VaultId::from_bytes([1; 16]);
        assert!(store.record_used_challenge(&vid, &[5u8; 32], 1000, 0));
        assert!(!store.record_used_challenge(&vid, &[5u8; 32], 1000, 1));
        // After expiry the record is pruned and the same bytes record again.
        assert!(store.record_used_challenge(&vid, &[5u8; 32], 2000, 1001));
    }
}
